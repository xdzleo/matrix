//! A ENTRADA DO MATRIX NO LOGIN DO WINDOWS.
//!
//! O QUE É: um "credential provider", a peça que o Windows aceita de fora para a tela de entrada. O
//! LogonUI a carrega ao ligar o PC, no Win+L e ao acordar.
//!
//! O QUE FAZ: abre a tela do Matrix (`matrix_bloqueio.exe --login`) por cima da do Windows, confere o
//! PIN que ela manda e entrega ao Windows a conta e a senha. QUEM ABRE A SESSÃO É O WINDOWS: aqui
//! ninguém "destranca", só se responde à pergunta dele.
//!
//! NINGUÉM FICA DO LADO DE FORA. A entrada do Windows continua inteira atrás da nossa, e aparece quando:
//! * a pessoa pede ("Abrir o login do Windows");
//! * a tela trava (5 s sem dar sinal) ou cai; na terceira queda seguida ela nem tenta mais;
//! * alguém segura o Shift;
//! * o PC liga no modo seguro, em que o Windows não carrega peças de fora.
mod cortina;
mod fio;
mod pacote;
mod provedor;

#[path = "../../../src/bloqueio/cofre.rs"]
pub mod cofre;
#[path = "../../../src/bloqueio/senha.rs"]
#[allow(dead_code)]
pub mod senha;

/// A pasta do PIN, para `senha`.
mod ajustes {
    pub fn pasta() -> std::path::PathBuf {
        crate::cofre::pasta()
    }
    pub fn gravar_json<T>(_: &std::path::Path, _: &T) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Aqui o arquivo não vai cifrado pela conta da pessoa, que o sistema não abre: quem o protege é a
/// pasta, em que só o sistema e um administrador entram.
mod secrets {
    use std::path::Path;
    pub fn load_large(p: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(p)
    }
    pub fn save_large(p: &Path, b: &[u8]) -> std::io::Result<()> {
        let novo = p.with_extension("novo");
        std::fs::write(&novo, b)?;
        std::fs::rename(novo, p)
    }
}

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::UI::Shell::ICredentialProvider;

/// Quantas peças nossas estão vivas: com alguma, a DLL não pode sair da memória.
pub(crate) static VIVAS: AtomicIsize = AtomicIsize::new(0);

/// Um pânico vira um erro comum. Atravessar para dentro do LogonUI o derrubaria.
pub(crate) fn seguro<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(E_FAIL.into()))
}

#[implement(IClassFactory)]
struct Fabrica;

impl IClassFactory_Impl for Fabrica_Impl {
    fn CreateInstance(&self, fora: Option<&IUnknown>, iid: *const GUID, para: *mut *mut c_void) -> Result<()> {
        if fora.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        seguro(|| {
            let p: ICredentialProvider = provedor::Provedor::novo().into();
            unsafe { p.query(iid, para) }.ok()
        })
    }
    fn LockServer(&self, sim: BOOL) -> Result<()> {
        VIVAS.fetch_add(if sim.as_bool() { 1 } else { -1 }, Ordering::SeqCst);
        Ok(())
    }
}

/// # Safety
/// Chamada pelo COM, com ponteiros dele.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(classe: *const GUID, iid: *const GUID, para: *mut *mut c_void) -> HRESULT {
    if classe.is_null() || iid.is_null() || para.is_null() {
        return E_POINTER;
    }
    *para = std::ptr::null_mut();
    if *classe != cofre::CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let f: IClassFactory = Fabrica.into();
    f.query(iid, para)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if VIVAS.load(Ordering::SeqCst) == 0 { S_OK } else { S_FALSE }
}
