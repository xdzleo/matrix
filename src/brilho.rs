//! O BRILHO DAS TELAS: o do monitor pelo cabo de vídeo (DDC/CI, o controle 0x10) e o da tela do notebook pelo WMI,
//! que é por onde o Windows a acende.
//!
//! O DDC É LENTO E TRAVA. Cada pergunta leva dezenas de milissegundos, e um monitor dormindo pode segurar a
//! resposta por segundos: nada aqui roda na thread da tela (`rapido_pc` tem uma só para isto). Dois pedidos ao
//! mesmo tempo no mesmo cabo se atrapalham, e por isso há a trava.
//!
//! O MONITOR QUE NÃO RESPONDE NÃO APARECE: sem leitura não se escreve.
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Wmi::*;

type Feito<T = ()> = std::result::Result<T, String>;

const LUMINOSIDADE: u8 = 0x10;
/// Com ruído no cabo a pergunta se perde: vale repetir uma vez.
const TENTATIVAS: usize = 2;
const PRAZO_DO_WMI_MS: i32 = 10_000;

static UM_POR_VEZ: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tela {
    pub id: String,
    pub nome: String,
    /// De 0 a 100.
    pub brilho: u8,
}

pub trait Telas: Send + 'static {
    fn ler(&mut self) -> Vec<Tela>;
    fn mudar(&mut self, id: &str, brilho: u8) -> Feito;
}

/// O que o monitor conta não vai sempre até 100.
fn em_cento(v: u32, max: u32) -> u8 {
    ((v.min(max) * 100 + max / 2) / max.max(1)) as u8
}
fn do_cento(c: u8, max: u32) -> u32 {
    (c.min(100) as u32 * max + 50) / 100
}

/// Um monitor que respondeu.
struct Fisico {
    id: String,
    alca: isize,
    max: u32,
}

impl DeVerdade {
    pub fn novo(ensaio: bool) -> DeVerdade {
        DeVerdade { ensaio, fisicos: Vec::new() }
    }
}

impl Drop for Fisico {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyPhysicalMonitor(HANDLE(self.alca as *mut _));
        }
    }
}

/// `ensaio`: lê de verdade e não escreve.
#[derive(Default)]
pub struct DeVerdade {
    ensaio: bool,
    fisicos: Vec<Fisico>,
}

/// O id da tela do notebook: há uma só.
const NOTEBOOK: &str = "notebook";

unsafe fn perguntar(alca: isize) -> Option<(u32, u32)> {
    let (mut v, mut max) = (0, 0);
    (0..TENTATIVAS).find_map(|_| (GetVCPFeatureAndVCPFeatureReply(HANDLE(alca as *mut _), LUMINOSIDADE, None, &mut v, Some(&mut max)) != 0 && max > 0).then_some((v, max)))
}

impl Telas for DeVerdade {
    fn ler(&mut self) -> Vec<Tela> {
        let _so_eu = UM_POR_VEZ.lock().unwrap_or_else(|e| e.into_inner());
        self.fisicos.clear();
        let mut v = Vec::new();
        for m in crate::monitors::list() {
            unsafe {
                let meio = POINT { x: (m.rect.left + m.rect.right) / 2, y: (m.rect.top + m.rect.bottom) / 2 };
                let tela = MonitorFromPoint(meio, MONITOR_DEFAULTTONULL);
                let mut n = 0;
                if tela.is_invalid() || GetNumberOfPhysicalMonitorsFromHMONITOR(tela, &mut n).is_err() || n == 0 {
                    continue;
                }
                let mut alcas = vec![PHYSICAL_MONITOR::default(); n.min(16) as usize];
                if GetPhysicalMonitorsFromHMONITOR(tela, &mut alcas).is_err() {
                    continue;
                }
                // Com "Duplicar", dois monitores mostram a mesma tela, cada um com o brilho dele.
                for (i, a) in alcas.iter().enumerate() {
                    let mut f = Fisico { id: format!("{}#{i}", m.id), alca: a.hPhysicalMonitor.0 as isize, max: 0 };
                    let Some((agora, max)) = perguntar(f.alca) else { continue };
                    f.max = max;
                    let nome = if i == 0 { m.name.clone() } else { format!("{} ({})", m.name, i + 1) };
                    v.push(Tela { id: f.id.clone(), nome, brilho: em_cento(agora, max) });
                    self.fisicos.push(f);
                }
            }
        }
        // O WMI sobe um serviço e carrega peças: só onde há uma tela presa ao PC.
        if tem_tela_presa() {
            match unsafe { Wmi::novo().and_then(|w| w.brilho()) } {
                Ok(b) => v.insert(0, Tela { id: NOTEBOOK.into(), nome: "Tela do notebook".into(), brilho: b }),
                Err(e) => eprintln!("brilho: a tela do notebook não respondeu ({})", e.code()),
            }
        }
        v
    }

    fn mudar(&mut self, id: &str, brilho: u8) -> Feito {
        if self.ensaio {
            return Ok(());
        }
        let _so_eu = UM_POR_VEZ.lock().unwrap_or_else(|e| e.into_inner());
        if id == NOTEBOOK {
            return unsafe { Wmi::novo().and_then(|w| w.acender(brilho)) }.map_err(|e| format!("O Windows não mudou o brilho ({})", e.code()));
        }
        let f = self.fisicos.iter().find(|f| f.id == id).ok_or("Esta tela não está mais ligada")?;
        let foi = (0..TENTATIVAS).any(|_| unsafe { SetVCPFeature(HANDLE(f.alca as *mut _), LUMINOSIDADE, do_cento(brilho, f.max)) } != 0);
        if foi { Ok(()) } else { Err("O monitor não aceitou o brilho".into()) }
    }
}

/// Há uma tela que é parte do PC (a do notebook)?
fn tem_tela_presa() -> bool {
    let presa = |t: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY| {
        [DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED].contains(&t)
    };
    unsafe {
        let (mut n, mut o) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut o) != ERROR_SUCCESS {
            return false;
        }
        let (mut v, mut modos) = (vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); o as usize]);
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut n, v.as_mut_ptr(), &mut o, modos.as_mut_ptr(), None) == ERROR_SUCCESS && v.iter().take(n as usize).any(|p| presa(p.targetInfo.outputTechnology))
    }
}

/// A tela do notebook, em `root\wmi`.
struct Wmi(IWbemServices);

impl Wmi {
    unsafe fn novo() -> Result<Wmi> {
        crate::agendador::mta();
        let l: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let nada = BSTR::new();
        let s = l.ConnectServer(&BSTR::from("ROOT\\WMI"), &nada, &nada, &nada, WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &nada, None)?;
        como_eu(&s.clone().into())?;
        Ok(Wmi(s))
    }

    /// A primeira tela em uso da classe, com o campo `campo` dela.
    unsafe fn da_tela(&self, classe: &str, campo: PCWSTR) -> Result<VARIANT> {
        let achadas = self.0.ExecQuery(&BSTR::from("WQL"), &BSTR::from(format!("SELECT * FROM {classe} WHERE Active=TRUE")), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
        como_eu(&achadas.clone().into())?;
        let (mut item, mut n) = ([None], 0);
        achadas.Next(PRAZO_DO_WMI_MS, &mut item, &mut n).ok()?;
        let item = item[0].take().ok_or(Error::from(E_FAIL))?;
        let mut v = VARIANT::default();
        item.Get(campo, 0, &mut v, None, None)?;
        Ok(v)
    }

    unsafe fn brilho(&self) -> Result<u8> {
        Ok(i32::try_from(&self.da_tela("WmiMonitorBrightness", w!("CurrentBrightness"))?)?.clamp(0, 100) as u8)
    }

    /// O pedido pronto para `WmiSetBrightness`: em quantos segundos (já) e quanto.
    unsafe fn pedido(&self, brilho: u8) -> Result<IWbemClassObject> {
        let (mut classe, mut entra) = (None, None);
        self.0.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut classe), None)?;
        classe.ok_or(Error::from(E_FAIL))?.GetMethod(w!("WmiSetBrightness"), 0, &mut entra, std::ptr::null_mut())?;
        let p = entra.ok_or(Error::from(E_FAIL))?.SpawnInstance(0)?;
        // O WMI recebe o número de 32 bits como inteiro com sinal.
        p.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
        p.Put(w!("Brightness"), 0, &VARIANT::from(brilho.min(100)), 0)?;
        Ok(p)
    }

    unsafe fn acender(&self, brilho: u8) -> Result<()> {
        let alvo = BSTR::try_from(&self.da_tela("WmiMonitorBrightnessMethods", w!("__PATH"))?)?;
        self.0.ExecMethod(&alvo, &BSTR::from("WmiSetBrightness"), WBEM_GENERIC_FLAG_TYPE(0), None, &self.pedido(brilho)?, None, None)
    }
}

unsafe fn como_eu(p: &IUnknown) -> Result<()> {
    CoSetProxyBlanket(p, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn o_brilho_vai_e_volta_no_que_o_monitor_conta() {
        for max in [100, 255, 80, 65535] {
            for c in 0..=100u8 {
                assert!(em_cento(do_cento(c, max), max).abs_diff(c) <= 1, "{c}% de {max}");
            }
            assert_eq!((do_cento(100, max), do_cento(200, max), do_cento(0, max), em_cento(max + 9, max)), (max, max, 0, 100));
        }
        assert_eq!(em_cento(0, 0), 0);
        assert!(DeVerdade::default().mudar("não existe", 50).is_err());
        assert!(DeVerdade { ensaio: true, ..Default::default() }.mudar("não existe", 50).is_ok(), "no ensaio nada é escrito");
    }

    /// Lê, grava o MESMO número que o monitor acabou de dizer, e lê de novo.
    #[test]
    #[ignore = "fala com os monitores deste PC, sem mudar nada"]
    fn os_monitores_deste_pc() {
        let mut d = DeVerdade::default();
        for _ in 0..3 {
            let t = Instant::now();
            let v = d.ler();
            println!("{:.1} ms: {:?}", t.elapsed().as_secs_f64() * 1e3, v.iter().map(|t| (&t.nome, t.brilho)).collect::<Vec<_>>());
        }
        for f in &d.fisicos {
            let (era, max) = unsafe { perguntar(f.alca) }.expect("respondeu há pouco");
            let t = Instant::now();
            let foi = unsafe { SetVCPFeature(HANDLE(f.alca as *mut _), LUMINOSIDADE, era) } != 0;
            println!("gravar o mesmo {era} de {max}: {foi} em {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert_eq!(unsafe { perguntar(f.alca) }.map(|a| a.0), Some(era), "o brilho não pode mudar");
        }
    }

    /// Monta o pedido do notebook sem mandar: os tipos são conferidos pelo próprio WMI.
    #[test]
    #[ignore = "pergunta ao WMI deste PC"]
    fn o_pedido_do_notebook_monta() {
        println!("tela presa ao PC: {}", tem_tela_presa());
        unsafe {
            let w = Wmi::novo().unwrap();
            let p = w.pedido(70).unwrap();
            let mut v = VARIANT::default();
            p.Get(w!("Brightness"), 0, &mut v, None, None).unwrap();
            assert_eq!(i32::try_from(&v).unwrap(), 70);
            println!("brilho pelo WMI: {:?}", w.brilho().map_err(|e| e.code()));
        }
    }
}
