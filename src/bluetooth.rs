//! O BLUETOOTH DO PC: o rádio, os aparelhos pareados e o que o Windows deixa conectar e desconectar.
//!
//! O QUE CADA API FAZ, e o que nenhuma faz:
//! - o rádio liga e desliga por `Windows.Devices.Radios`, a única pública para isso;
//! - os pareados comuns vêm de `BluetoothFindFirstDevice`, e os de baixo consumo (o controle do Xbox, muito
//!   mouse) da lista de aparelhos do Windows, que é onde eles aparecem;
//! - CONECTAR só existe para som (fone, caixa): é um pedido ao driver de áudio, `KSPROPERTY_ONESHOT_RECONNECT`.
//!   Para mouse, teclado e controle não há API: quem chama é o próprio aparelho, ao ser ligado;
//! - DESCONECTAR vale para os comuns, pelo driver do Bluetooth (`IOCTL_BTH_DISCONNECT_DEVICE`). Para os de baixo
//!   consumo não há. O painel diz isso, em vez de desinstalar o aparelho para fingir.
//!
//! TUDO AQUI DEMORA, e às vezes segundos: nunca na thread da tela.
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::{AsyncStatus, IAsyncOperation, IReference};
use windows::Win32::Devices::Bluetooth::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::IO::DeviceIoControl;

type Feito<T = ()> = std::result::Result<T, String>;

/// `CTL_CODE(FILE_DEVICE_BLUETOOTH, 3, METHOD_BUFFERED, FILE_ANY_ACCESS)`, de `bthioctl.h`: o crate não a traz.
const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x41 << 16 | 3 << 2;
/// Quanto se espera por uma resposta do Windows.
const PRAZO: Duration = Duration::from_secs(12);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tipo {
    #[default]
    Outro,
    Som,
    Teclado,
    Mouse,
    Controle,
    Telefone,
    Computador,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aparelho {
    /// Os doze dígitos do endereço, em minúsculas.
    pub id: String,
    pub nome: String,
    pub tipo: Tipo,
    pub conectado: bool,
    /// De baixo consumo.
    pub economico: bool,
    /// O driver de áudio o conhece: dá para chamar.
    pub com_som: bool,
}

/// O que dá para fazer com um aparelho agora, ou por que não dá.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pode {
    Conectar,
    Desconectar,
    Nada(&'static str),
}

impl Aparelho {
    pub fn pode(&self) -> Pode {
        match (self.conectado, self.com_som, self.economico) {
            (true, _, false) => Pode::Desconectar,
            (true, true, true) => Pode::Desconectar,
            (true, false, true) => Pode::Nada("O Windows não deixa desconectar este daqui. Desligue no próprio aparelho"),
            (false, true, _) => Pode::Conectar,
            (false, false, _) => Pode::Nada("O Windows não chama este aparelho. Ligue-o, e ele se conecta sozinho"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Estado {
    /// `None`: este PC não tem Bluetooth, ou o Windows não consegue usá-lo.
    pub ligado: Option<bool>,
    pub aparelhos: Vec<Aparelho>,
}

fn recusa(e: Error) -> String {
    format!("O Windows não deixou ({})", e.code())
}

/// Espera com prazo: um rádio travado não prende a thread para sempre.
fn esperar<T: RuntimeType + 'static>(o: IAsyncOperation<T>) -> Result<T> {
    let ate = Instant::now() + PRAZO;
    while o.Status()? == AsyncStatus::Started {
        if Instant::now() > ate {
            let _ = o.Cancel();
            return Err(Error::new(HRESULT::from_win32(WAIT_TIMEOUT.0), "o Bluetooth não respondeu"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    o.GetResults()
}

fn radio() -> Result<Option<Radio>> {
    for r in esperar(Radio::GetRadiosAsync()?)? {
        if r.Kind()? == RadioKind::Bluetooth {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

pub fn ligar(quer: bool) -> Feito {
    let r = radio().map_err(recusa)?.ok_or("Este PC não tem Bluetooth")?;
    let pedido = || -> Result<RadioAccessStatus> {
        let deixa = esperar(Radio::RequestAccessAsync()?)?;
        if deixa != RadioAccessStatus::Allowed {
            return Ok(deixa);
        }
        esperar(r.SetStateAsync(if quer { RadioState::On } else { RadioState::Off })?)
    };
    match pedido().map_err(recusa)? {
        RadioAccessStatus::Allowed => Ok(()),
        RadioAccessStatus::DeniedByUser => Err("O acesso aos rádios está desligado em Privacidade, nas Configurações do Windows".into()),
        _ => Err("O Windows não deixou mudar o Bluetooth".into()),
    }
}

pub fn ler() -> Estado {
    let ligado = match radio() {
        Ok(Some(r)) => match r.State() {
            Ok(RadioState::On) => Some(true),
            // `Disabled` é desligado por uma chave do próprio PC.
            Ok(RadioState::Off | RadioState::Disabled) => Some(false),
            _ => None,
        },
        _ => None,
    };
    if ligado.is_none() {
        return Estado::default();
    }
    let mut aparelhos = unsafe { comuns() };
    let sons = if aparelhos.is_empty() { Vec::new() } else { unsafe { filtros_de_som() }.unwrap_or_default() };
    for a in &mut aparelhos {
        a.com_som = sons.iter().any(|(id, _)| id.contains(&a.id));
    }
    for e in economicos().unwrap_or_default() {
        // O que fala dos dois jeitos aparece nas duas listas.
        match aparelhos.iter_mut().find(|a| a.id == e.id) {
            Some(a) => a.conectado |= e.conectado,
            None => aparelhos.push(e),
        }
    }
    aparelhos.sort_by_key(|a| (!a.conectado, a.nome.to_lowercase()));
    Estado { ligado, aparelhos }
}

/// A classe que o aparelho diz ter: a maior nos bits 8 a 12, e o que ela é nos de baixo.
fn tipo_da_classe(c: u32) -> Tipo {
    match (c >> 8 & 0x1f, c >> 2 & 0x3f) {
        (1, _) => Tipo::Computador,
        (2, _) => Tipo::Telefone,
        (4, _) => Tipo::Som,
        (5, m) if matches!(m & 0xf, 1 | 2) => Tipo::Controle,
        (5, m) if m & 0x10 != 0 => Tipo::Teclado,
        (5, m) if m & 0x20 != 0 => Tipo::Mouse,
        _ => Tipo::Outro,
    }
}

fn nome_ou(nome: String) -> String {
    if nome.trim().is_empty() { "Aparelho sem nome".into() } else { nome }
}

unsafe fn comuns() -> Vec<Aparelho> {
    let quais = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: TRUE,
        fReturnRemembered: TRUE,
        // Sem procurar em volta: só os que o Windows já conhece.
        fIssueInquiry: FALSE,
        ..Default::default()
    };
    let mut d = BLUETOOTH_DEVICE_INFO { dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
    let mut v = Vec::new();
    let Ok(busca) = BluetoothFindFirstDevice(&quais, &mut d) else { return v };
    loop {
        let n = d.szName.iter().position(|c| *c == 0).unwrap_or(d.szName.len());
        v.push(Aparelho {
            id: format!("{:012x}", d.Address.Anonymous.ullLong),
            nome: nome_ou(String::from_utf16_lossy(&d.szName[..n])),
            tipo: tipo_da_classe(d.ulClassofDevice),
            conectado: d.fConnected.as_bool(),
            ..Default::default()
        });
        if v.len() >= 256 || BluetoothFindNextDevice(busca, &mut d).is_err() {
            break;
        }
    }
    let _ = BluetoothFindDeviceClose(busca);
    v
}

/// Os pareados de baixo consumo, com o endereço e se estão conectados.
fn economicos() -> Result<Vec<Aparelho>> {
    const BAIXO_CONSUMO: &str = "System.Devices.Aep.ProtocolId:=\"{bb7bb05e-5972-42b5-94fc-76eaa7084d49}\" AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True";
    let (endereco, conectado) = (h!("System.Devices.Aep.DeviceAddress"), h!("System.Devices.Aep.IsConnected"));
    let quero: windows::Foundation::Collections::IIterable<HSTRING> = vec![endereco.clone(), conectado.clone()].try_into()?;
    let achados = esperar(DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&HSTRING::from(BAIXO_CONSUMO), &quero, DeviceInformationKind::AssociationEndpoint)?)?;
    let mut v = Vec::new();
    for d in achados {
        let p = d.Properties()?;
        let id = p.Lookup(endereco).and_then(|o| o.cast::<IReference<HSTRING>>()?.Value()).unwrap_or_default().to_string();
        let id: String = id.chars().filter(char::is_ascii_hexdigit).collect::<String>().to_lowercase();
        if id.len() != 12 {
            continue;
        }
        v.push(Aparelho {
            id,
            nome: nome_ou(d.Name()?.to_string()),
            conectado: p.Lookup(conectado).and_then(|o| o.cast::<IReference<bool>>()?.Value()).unwrap_or(false),
            economico: true,
            ..Default::default()
        });
    }
    Ok(v)
}

/// O filtro do driver de cada saída e microfone Bluetooth, com o endereço do aparelho no nome dele. Também os
/// desconectados: o Windows os guarda como "desplugados".
unsafe fn filtros_de_som() -> Result<Vec<(String, IKsControl)>> {
    let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let todos = e.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0))?;
    let mut v: Vec<(String, IKsControl)> = Vec::new();
    for i in 0..todos.GetCount()?.min(256) {
        let um = || -> Result<Option<(String, IKsControl)>> {
            let partes: IDeviceTopology = todos.Item(i)?.Activate(CLSCTX_ALL, None)?;
            // Do outro lado do conector está o filtro do driver.
            let id = partes.GetConnector(0)?.GetDeviceIdConnectedTo()?;
            let nome = id.to_string().unwrap_or_default().to_lowercase();
            CoTaskMemFree(Some(id.0.cast()));
            if !nome.contains("bth") {
                return Ok(None);
            }
            Ok(Some((nome.clone(), e.GetDevice(&HSTRING::from(nome))?.Activate(CLSCTX_ALL, None)?)))
        };
        if let Ok(Some(f)) = um() {
            if !v.iter().any(|a| a.0 == f.0) {
                v.push(f);
            }
        }
    }
    Ok(v)
}

unsafe fn pedir_ao_som(id: &str, o_que: KSPROPERTY_BTAUDIO) -> Feito {
    let filtros = filtros_de_som().map_err(recusa)?;
    let (mut aceitou, mut erro) = (false, None);
    for (_, k) in filtros.iter().filter(|f| f.0.contains(id)) {
        let p = KSIDENTIFIER { Anonymous: KSIDENTIFIER_0 { Anonymous: KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: o_que.0 as u32, Flags: KSPROPERTY_TYPE_GET } } };
        let mut n = 0;
        match k.KsProperty(&p, std::mem::size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut n) {
            Ok(()) => aceitou = true,
            Err(e) => erro = Some(e),
        }
    }
    match erro {
        _ if aceitou => Ok(()),
        Some(e) => Err(recusa(e)),
        None => Err("O driver de som não conhece este aparelho".into()),
    }
}

/// Derruba a ligação de um aparelho comum, em cada rádio do PC.
unsafe fn derrubar(id: &str) -> Feito {
    let endereco = u64::from_str_radix(id, 16).map_err(|_| "Endereço inválido")?;
    let quais = BLUETOOTH_FIND_RADIO_PARAMS { dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 };
    let mut r = HANDLE::default();
    let busca = BluetoothFindFirstRadio(&quais, &mut r).map_err(recusa)?;
    let mut feito = Err(String::new());
    loop {
        let mut n = 0;
        let f = DeviceIoControl(r, IOCTL_BTH_DISCONNECT_DEVICE, Some(&endereco as *const _ as *const _), 8, None, 0, Some(&mut n), None);
        let _ = CloseHandle(r);
        if feito.is_err() {
            feito = f.map_err(recusa);
        }
        if BluetoothFindNextRadio(busca, &mut r).is_err() {
            break;
        }
    }
    let _ = BluetoothFindRadioClose(busca);
    feito
}

pub fn conectar(a: &Aparelho, quer: bool) -> Feito {
    match (a.pode(), quer) {
        (Pode::Conectar, true) => unsafe { pedir_ao_som(&a.id, KSPROPERTY_ONESHOT_RECONNECT) },
        (Pode::Desconectar, false) => unsafe {
            // O fone, primeiro pelo som: assim o Windows não o chama de volta na mesma hora.
            let pelo_som = if a.com_som { pedir_ao_som(&a.id, KSPROPERTY_ONESHOT_DISCONNECT) } else { Err(String::new()) };
            if a.economico { pelo_som } else { derrubar(&a.id).or(pelo_som) }
        },
        (Pode::Nada(por_que), _) => Err(por_que.into()),
        // Já está como se queria.
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_se_oferece_o_que_o_windows_faz() {
        let a = |conectado, com_som, economico| Aparelho { conectado, com_som, economico, ..Default::default() }.pode();
        assert_eq!(a(true, false, false), Pode::Desconectar);
        assert_eq!(a(false, true, false), Pode::Conectar);
        assert!(matches!(a(false, false, false), Pode::Nada(p) if p.contains("Ligue-o")), "o controle comum se liga sozinho");
        assert!(matches!(a(true, false, true), Pode::Nada(p) if p.contains("não deixa desconectar")));
        assert!(matches!(a(false, false, true), Pode::Nada(_)));
        // O que não se pode é recusado antes de falar com o Windows.
        let mouse = Aparelho { conectado: true, economico: true, ..Default::default() };
        assert!(conectar(&mouse, false).is_err() && conectar(&mouse, true).is_err());
    }

    #[test]
    fn a_classe_diz_o_que_o_aparelho_e() {
        for (classe, tipo) in [(0x240404, Tipo::Som), (0x002540, Tipo::Teclado), (0x002580, Tipo::Mouse), (0x002508, Tipo::Controle), (0x5a020c, Tipo::Telefone), (0x2a010c, Tipo::Computador), (0, Tipo::Outro)] {
            assert_eq!(tipo_da_classe(classe), tipo, "{classe:#x}");
        }
        assert_eq!(IOCTL_BTH_DISCONNECT_DEVICE, 0x41000c);
    }

    /// Só lê: nenhum rádio muda, nada se conecta. Os nomes dos aparelhos são da pessoa, e não saem daqui.
    #[test]
    #[ignore = "lê o Bluetooth deste PC"]
    fn o_bluetooth_deste_pc() {
        crate::agendador::mta();
        for _ in 0..3 {
            let t = Instant::now();
            let e = ler();
            println!("{:.1} ms: ligado={:?}, {} aparelhos, {} conectados", t.elapsed().as_secs_f64() * 1e3, e.ligado, e.aparelhos.len(), e.aparelhos.iter().filter(|a| a.conectado).count());
        }
        let t = Instant::now();
        println!("pareados de baixo consumo: {:?} em {:.1} ms", economicos().map(|v| v.len()), t.elapsed().as_secs_f64() * 1e3);
        let t = Instant::now();
        println!("filtros de som Bluetooth: {:?} em {:.1} ms", unsafe { filtros_de_som() }.map(|v| v.len()), t.elapsed().as_secs_f64() * 1e3);
    }
}
