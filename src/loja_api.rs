//! A Loja do Windows chamada direto, sem abrir o PowerShell.
//!
//! O `windows` 0.58 deixa de fora o `Windows.ApplicationModel.Store.Preview.InstallControl`, que é
//! o que o app Xbox usa para instalar. Aqui estão só as partes dele que o Matrix chama, na ordem
//! em que o `Windows.ApplicationModel.winmd` as declara: a posição de cada função é o contrato, e
//! as que não se usa ficam como `_n` para guardar o lugar.
#![allow(clippy::too_many_arguments)]

use core::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{Error, IInspectable, IUnknown, Interface, Result, GUID, HRESULT, HSTRING};
use windows_core::IUnknown_Vtbl;
use windows::Foundation::{Collections::IVectorView, AsyncStatus, IAsyncInfo, IAsyncOperation};
use windows::Management::Deployment::{PackageManager, PackageVolume};
use windows::Win32::System::WinRT::RoActivateInstance;

/// Um ponteiro que a API recebe ou preenche.
type P = *mut c_void;

#[windows_core::interface("9353e170-8441-4b45-bd72-7c2fa925beee")]
unsafe trait IGerente: IUnknown {
    fn _iids(&self, n: *mut u32, v: *mut *mut GUID) -> HRESULT;
    fn _classe(&self, v: *mut P) -> HRESULT;
    fn _confianca(&self, v: *mut i32) -> HRESULT;
    fn itens(&self, v: *mut P) -> HRESULT;
    fn _cancelar(&self, produto: P) -> HRESULT;
    fn _pausar(&self, produto: P) -> HRESULT;
    fn _seguir(&self, produto: P) -> HRESULT;
    fn _5(&self) -> HRESULT;
    fn _6(&self) -> HRESULT;
    fn _7(&self) -> HRESULT;
    fn _8(&self) -> HRESULT;
    fn _9(&self) -> HRESULT;
    fn _10(&self) -> HRESULT;
    fn _11(&self) -> HRESULT;
    fn _12(&self) -> HRESULT;
    fn _13(&self) -> HRESULT;
    fn instalar(&self, produto: P, sku: P, reparar: bool, disco_fixo: bool, v: *mut P) -> HRESULT;
    fn atualizar(&self, familia: P, v: *mut P) -> HRESULT;
    fn _16(&self) -> HRESULT;
    fn _17(&self) -> HRESULT;
    fn _18(&self) -> HRESULT;
    fn permitido(&self, produto: P, v: *mut P) -> HRESULT;
}

#[windows_core::interface("c9e7d408-f27a-4471-b2f4-e76efcbebcca")]
unsafe trait IGerente6: IUnknown {
    fn _iids(&self, n: *mut u32, v: *mut *mut GUID) -> HRESULT;
    fn _classe(&self, v: *mut P) -> HRESULT;
    fn _confianca(&self, v: *mut i32) -> HRESULT;
    fn _1(&self) -> HRESULT;
    fn _2(&self) -> HRESULT;
    fn _3(&self) -> HRESULT;
    fn _4(&self) -> HRESULT;
    fn instalar_com(&self, produto: P, voo: P, cliente: P, correlacao: P, opcoes: P, v: *mut P) -> HRESULT;
}

#[windows_core::interface("49d3dfab-168a-4cbf-a93a-9e448c82737d")]
unsafe trait IItem: IUnknown {
    fn _iids(&self, n: *mut u32, v: *mut *mut GUID) -> HRESULT;
    fn _classe(&self, v: *mut P) -> HRESULT;
    fn _confianca(&self, v: *mut i32) -> HRESULT;
    fn produto(&self, v: *mut HSTRING) -> HRESULT;
    fn familia(&self, v: *mut HSTRING) -> HRESULT;
    fn tipo(&self, v: *mut i32) -> HRESULT;
    fn _da_pessoa(&self, v: *mut bool) -> HRESULT;
    fn estado(&self, v: *mut P) -> HRESULT;
    fn cancelar(&self) -> HRESULT;
    fn pausar(&self) -> HRESULT;
    fn seguir(&self) -> HRESULT;
}

#[windows_core::interface("936dccfa-2450-4126-88b1-6127a644dd5c")]
unsafe trait IEstado: IUnknown {
    fn _iids(&self, n: *mut u32, v: *mut *mut GUID) -> HRESULT;
    fn _classe(&self, v: *mut P) -> HRESULT;
    fn _confianca(&self, v: *mut i32) -> HRESULT;
    fn estado(&self, v: *mut i32) -> HRESULT;
    fn total(&self, v: *mut u64) -> HRESULT;
    fn feito(&self, v: *mut u64) -> HRESULT;
    fn pct(&self, v: *mut f64) -> HRESULT;
    fn erro(&self, v: *mut HRESULT) -> HRESULT;
}

#[windows_core::interface("c9808300-1cb8-4eb6-8c9f-6a30c64a5b51")]
unsafe trait IOpcoes: IUnknown {
    fn _iids(&self, n: *mut u32, v: *mut *mut GUID) -> HRESULT;
    fn _classe(&self, v: *mut P) -> HRESULT;
    fn _confianca(&self, v: *mut i32) -> HRESULT;
    fn _1(&self) -> HRESULT;
    fn _2(&self) -> HRESULT;
    fn _3(&self) -> HRESULT;
    fn _4(&self) -> HRESULT;
    fn _5(&self) -> HRESULT;
    fn _6(&self) -> HRESULT;
    fn _7(&self) -> HRESULT;
    fn _8(&self) -> HRESULT;
    fn _9(&self) -> HRESULT;
    fn disco(&self, volume: P) -> HRESULT;
}

/// Os nomes do `AppInstallState`, pela ordem dos números dele.
const ESTADOS: [&str; 14] = ["Pending", "Starting", "AcquiringLicense", "Downloading", "RestoringData", "Installing", "Completed",
    "Canceled", "Paused", "Error", "PausedLowBattery", "PausedWiFiRecommended", "PausedWiFiRequired", "ReadyToDownload"];

const GERENTE: &str = "Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallManager";
const OPCOES: &str = "Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallOptions";

/// Ela não respondeu: quase sempre um login que ninguém vê.
pub const SEM_RESPOSTA: HRESULT = HRESULT(0x8007_05B4u32 as i32);

fn txt(s: &HSTRING) -> P { unsafe { core::mem::transmute_copy(s) } }

/// Chama uma função que devolve um objeto. `None`: ela respondeu "nenhum".
unsafe fn objeto<T: Interface>(f: impl FnOnce(*mut P) -> HRESULT) -> Result<Option<T>> {
    let mut v: P = std::ptr::null_mut();
    f(&mut v).ok()?;
    Ok((!v.is_null()).then(|| T::from_raw(v)))
}

fn criar<T: Interface>(classe: &str) -> Result<T> {
    crate::elevacao::mta();
    unsafe { RoActivateInstance(&HSTRING::from(classe))?.cast() }
}

/// Espera um pedido à Loja acabar, no máximo dois minutos.
fn esperar<T: windows::core::RuntimeType + 'static>(op: Option<IAsyncOperation<T>>) -> Result<IAsyncOperation<T>> {
    let op = op.ok_or_else(Error::empty)?;
    let info: IAsyncInfo = op.cast()?;
    let ate = Instant::now() + Duration::from_secs(120);
    while info.Status()? == AsyncStatus::Started {
        if Instant::now() >= ate { let _ = info.Cancel(); return Err(SEM_RESPOSTA.into()); }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(op)
}

/// O objeto que o pedido trouxe. `None`: ele acabou bem e não há nenhum.
fn trazido<T: windows::core::RuntimeType + 'static>(op: &IAsyncOperation<T>) -> Result<Option<T>> {
    match op.GetResults() {
        Ok(v) => Ok(Some(v)),
        // O resultado vazio vira um "erro" sem código.
        Err(e) if e.code().is_ok() => Ok(None),
        Err(e) => Err(e),
    }
}

/// Onde um item da fila está.
#[derive(Clone, Debug, Default)]
pub struct Andamento { pub estado: &'static str, pub pct: f64, pub feito: u64, pub erro: i32 }

pub struct Item(IItem);
impl Item {
    fn de(v: IInspectable) -> Result<Self> { Ok(Self(v.cast()?)) }
    pub fn produto(&self) -> String { self.texto(|i, v| unsafe { i.produto(v) }) }
    pub fn familia(&self) -> String { self.texto(|i, v| unsafe { i.familia(v) }) }
    fn texto(&self, f: impl Fn(&IItem, *mut HSTRING) -> HRESULT) -> String {
        let mut v = HSTRING::new();
        if f(&self.0, &mut v).is_ok() { v.to_string_lossy() } else { String::new() }
    }
    /// É uma versão nova de algo já instalado.
    pub fn atualiza(&self) -> bool { let mut t = 0; unsafe { self.0.tipo(&mut t) }.is_ok() && t == 1 }
    pub fn agora(&self) -> Result<Andamento> {
        unsafe {
            let e: IEstado = objeto::<IEstado>(|v| self.0.estado(v))?.ok_or_else(Error::empty)?;
            let (mut n, mut feito, mut pct, mut erro) = (0, 0, 0.0, HRESULT(0));
            e.estado(&mut n).ok()?;
            e.feito(&mut feito).ok()?;
            e.pct(&mut pct).ok()?;
            // Sem erro nenhum, há versões do Windows que recusam a pergunta.
            let _ = e.erro(&mut erro);
            Ok(Andamento { estado: ESTADOS.get(n as usize).copied().unwrap_or(""), pct, feito, erro: erro.0 })
        }
    }
    pub fn seguir(&self) -> bool { unsafe { self.0.seguir() }.is_ok() }
    pub fn pausar(&self) -> bool { unsafe { self.0.pausar() }.is_ok() }
    pub fn cancelar(&self) -> bool { unsafe { self.0.cancelar() }.is_ok() }
}

pub struct Loja(IGerente);
impl Loja {
    pub fn nova() -> Result<Self> { criar(GERENTE).map(Self) }

    pub fn itens(&self) -> Result<Vec<Item>> {
        let Some(v) = (unsafe { objeto::<IVectorView<IInspectable>>(|v| self.0.itens(v)) })? else { return Ok(Vec::new()) };
        // A fila muda enquanto se lê: o que saiu no meio não conta.
        Ok((0..v.Size()?).filter_map(|i| v.GetAt(i).and_then(Item::de).ok()).collect())
    }

    pub fn item(&self, produto: &str) -> Result<Option<Item>> {
        Ok(self.itens()?.into_iter().find(|i| i.produto().eq_ignore_ascii_case(produto)))
    }

    pub fn permitido(&self, produto: &str) -> Result<bool> {
        let p = HSTRING::from(produto);
        esperar::<bool>(unsafe { objeto(|v| self.0.permitido(txt(&p), v)) }?)?.GetResults()
    }

    /// `None`: não há versão nova.
    pub fn atualizar(&self, familia: &str) -> Result<Option<Item>> {
        let f = HSTRING::from(familia);
        let op = esperar::<IInspectable>(unsafe { objeto(|v| self.0.atualizar(txt(&f), v)) }?)?;
        trazido(&op)?.map(Item::de).transpose()
    }

    /// Pede o produto. `disco` ("D:"): em outro disco que não o do Windows.
    pub fn instalar(&self, produto: &str, disco: Option<&str>) -> std::result::Result<Item, Recusa> {
        let (p, vazio) = (HSTRING::from(produto), HSTRING::new());
        let Some(disco) = disco else {
            let op = esperar::<IInspectable>(unsafe { objeto(|v| self.0.instalar(txt(&p), txt(&vazio), false, false, v)) }?)?;
            return Ok(trazido(&op)?.map(Item::de).ok_or_else(Error::empty)??);
        };
        let volume = volume(disco)?;
        let opcoes: IOpcoes = criar(OPCOES)?;
        unsafe { opcoes.disco(volume.as_raw()) }.ok()?;
        let g: IGerente6 = self.0.cast()?;
        let op = esperar::<IVectorView<IInspectable>>(unsafe {
            objeto(|v| g.instalar_com(txt(&p), txt(&vazio), txt(&vazio), txt(&vazio), opcoes.as_raw(), v))
        }?)?;
        // O jogo e os extras dele vêm juntos: a barra segue o jogo.
        if let Some(i) = self.item(produto)? { return Ok(i); }
        let primeiro = trazido(&op)?.ok_or_else(Error::empty)?.GetAt(0)?;
        Ok(Item::de(primeiro)?)
    }
}

/// Por que o pedido não foi aceito: um motivo nosso, ou o do Windows.
pub enum Recusa { Nossa(String), Dela(Error) }
impl From<Error> for Recusa { fn from(e: Error) -> Self { Recusa::Dela(e) } }

/// O volume de pacotes do disco ("D:"), criado se o Windows ainda não guarda jogos lá: é o que as
/// Configurações do Windows e o app Xbox fazem quando se escolhe outro disco.
fn volume(disco: &str) -> std::result::Result<PackageVolume, Recusa> {
    let pm = PackageManager::new()?;
    let dele = |v: &PackageVolume| v.MountPoint().is_ok_and(|m| m.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(disco));
    let v = match pm.FindPackageVolumes()?.into_iter().find(dele) {
        Some(v) => v,
        None => pm.AddPackageVolumeAsync(&HSTRING::from(format!("{disco}\\"))).and_then(|op| esperar(Some(op))).and_then(|op| op.GetResults())
            .map_err(|_| Recusa::Nossa(format!("o Windows não aceita jogos no disco {disco}; escolha a pasta de jogos em outro disco, em Downloads")))?,
    };
    if v.IsOffline()? { return Err(Recusa::Nossa(format!("o disco {disco} está desligado para os jogos do Windows"))); }
    Ok(v)
}

/// Desinstala um pacote, pelo nome completo dele.
pub fn remover(pacote: &str) -> Result<()> {
    crate::elevacao::mta();
    let op = PackageManager::new()?.RemovePackageAsync(&HSTRING::from(pacote))?;
    let fim = op.get();
    if op.Status()? == AsyncStatus::Completed {
        // Pode acabar "bem" e trazer um erro dentro.
        return match fim?.ExtendedErrorCode()? { HRESULT(0) => Ok(()), e => Err(e.into()) };
    }
    Err(fim.err().unwrap_or_else(|| op.ErrorCode().unwrap_or(HRESULT(0x8000_4005u32 as i32)).into()))
}
