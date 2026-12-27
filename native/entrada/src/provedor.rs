//! As duas peças que o LogonUI enxerga: o provedor e a credencial.
//!
//! A credencial só existe no instante em que há o que entregar: o PIN bateu, o provedor avisa o
//! Windows, ele pergunta quantas há, ouve "uma, e pode usar", e a leva. No resto do tempo a resposta é
//! zero, e a lista de entradas do Windows fica como era.
use crate::cortina::Cortina;
use crate::fio::{vale_tentar, Fio, Pedido};
use crate::pacote::{montar, negociador, Conta};
use crate::{cofre, seguro, VIVAS};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::System::Com::CoTaskMemAlloc;
use windows::Win32::System::RemoteDesktop::{WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};
use zeroize::Zeroizing;

/// Quem ouve os avisos do provedor. O Windows aceita o aviso de qualquer thread, como nos exemplos dele.
#[derive(Clone)]
struct Ouvinte(ICredentialProviderEvents, usize);
unsafe impl Send for Ouvinte {}

impl Ouvinte {
    fn avisar(self) {
        let _ = unsafe { self.0.CredentialsChanged(self.1) };
    }
}

#[derive(Default)]
struct Miolo {
    destrancar: bool,
    serve: bool,
    dono: cofre::Dono,
    ouvinte: Option<Ouvinte>,
    fio: Option<Arc<Fio>>,
    /// Cobre a do Windows desde já; passa para `fio` quando a nossa tela abre.
    cortina: Option<Cortina>,
    /// A senha à espera de o Windows vir buscar. Sai uma vez só: uma senha recusada que ficasse aqui
    /// seria tentada de novo até a conta ser bloqueada.
    pronta: Option<Zeroizing<String>>,
    /// A que foi entregue e escrita à mão: aceita, vira a guardada.
    escrita: Option<Zeroizing<String>>,
}

type Comum = Arc<Mutex<Miolo>>;

fn pegar(m: &Comum) -> MutexGuard<'_, Miolo> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Quem está nesta sessão trancada.
fn da_sessao() -> Option<String> {
    unsafe {
        let (mut p, mut n) = (PWSTR::null(), 0);
        WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSUserName, &mut p, &mut n).ok()?;
        let s = p.to_string().ok();
        WTSFreeMemory(p.0 as _);
        s
    }
}

/// Um texto na memória que o Windows solta sozinho.
fn dado(s: &str) -> Result<PWSTR> {
    unsafe { SHStrDupW(&HSTRING::from(s)) }
}

#[implement(ICredentialProvider)]
pub struct Provedor(Comum);

impl Provedor {
    pub fn novo() -> Self {
        VIVAS.fetch_add(1, Ordering::SeqCst);
        Self(Default::default())
    }
}

impl Drop for Provedor {
    fn drop(&mut self) {
        if let Some(f) = pegar(&self.0).fio.take() {
            f.fechar();
        }
        VIVAS.fetch_sub(1, Ordering::SeqCst);
    }
}

const TEXTO: u32 = 0;
const BOTAO: u32 = 1;

impl ICredentialProvider_Impl for Provedor_Impl {
    fn SetUsageScenario(&self, c: CREDENTIAL_PROVIDER_USAGE_SCENARIO, _: u32) -> Result<()> {
        // Trocar a senha e as janelas de administrador continuam só do Windows.
        if c != CPUS_LOGON && c != CPUS_UNLOCK_WORKSTATION {
            return Err(E_NOTIMPL.into());
        }
        seguro(|| {
            let mut m = pegar(&self.0);
            m.destrancar = c == CPUS_UNLOCK_WORKSTATION;
            m.dono = cofre::dono().unwrap_or_default();
            let deste = !m.destrancar || da_sessao().is_some_and(|q| q.eq_ignore_ascii_case(&m.dono.usuario));
            let remoto = unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0;
            let shift = unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } < 0;
            m.serve = !m.dono.usuario.is_empty() && deste && !remoto && !shift;
            m.cortina = if m.serve && vale_tentar() { Cortina::nova() } else { None };
            Ok(())
        })
    }

    fn SetSerialization(&self, _: *const CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Advise(&self, e: Option<&ICredentialProviderEvents>, contexto: usize) -> Result<()> {
        seguro(|| {
            let mut m = pegar(&self.0);
            m.ouvinte = e.map(|e| Ouvinte(e.clone(), contexto));
            if m.serve && m.fio.is_none() {
                let fraco = Arc::downgrade(&self.0);
                let cortina = m.cortina.take();
                m.fio = Fio::abrir(cortina, move |p| {
                    let Some(m) = fraco.upgrade() else { return };
                    let ouvinte = {
                        let mut m = pegar(&m);
                        let (s, escrita) = match p {
                            Pedido::Pin(s) => (s, None),
                            Pedido::Senha(s) => (s.clone(), Some(s)),
                        };
                        (m.pronta, m.escrita) = (Some(s), escrita);
                        m.ouvinte.clone()
                    };
                    // Fora da trava: o Windows pode perguntar de volta antes de isto voltar.
                    if let Some(o) = ouvinte {
                        o.avisar();
                    }
                });
            }
            Ok(())
        })
    }

    fn UnAdvise(&self) -> Result<()> {
        seguro(|| {
            let mut m = pegar(&self.0);
            m.ouvinte = None;
            if let Some(f) = m.fio.take() {
                f.fechar();
            }
            Ok(())
        })
    }

    fn GetFieldDescriptorCount(&self) -> Result<u32> {
        Ok(2)
    }

    fn GetFieldDescriptorAt(&self, i: u32) -> Result<*mut CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR> {
        let (tipo, nome) = match i {
            TEXTO => (CPFT_LARGE_TEXT, "Matrix"),
            BOTAO => (CPFT_SUBMIT_BUTTON, "Entrar"),
            _ => return Err(E_INVALIDARG.into()),
        };
        unsafe {
            let p = CoTaskMemAlloc(std::mem::size_of::<CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR>()) as *mut CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR;
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            p.write(CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR { dwFieldID: i, cpft: tipo, pszLabel: dado(nome)?, guidFieldType: GUID::zeroed() });
            Ok(p)
        }
    }

    fn GetCredentialCount(&self, quantas: *mut u32, padrao: *mut u32, sozinha: *mut BOOL) -> Result<()> {
        let tem = pegar(&self.0).pronta.is_some();
        unsafe {
            quantas.write(tem as u32);
            padrao.write(if tem { 0 } else { CREDENTIAL_PROVIDER_NO_DEFAULT });
            sozinha.write(tem.into());
        }
        Ok(())
    }

    fn GetCredentialAt(&self, i: u32) -> Result<ICredentialProviderCredential> {
        if i != 0 {
            return Err(E_INVALIDARG.into());
        }
        VIVAS.fetch_add(1, Ordering::SeqCst);
        let c: ICredentialProviderCredential2 = Credencial(self.0.clone()).into();
        c.cast()
    }
}

#[implement(ICredentialProviderCredential2, ICredentialProviderCredential)]
struct Credencial(Comum);

impl Drop for Credencial {
    fn drop(&mut self) {
        VIVAS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl ICredentialProviderCredential2_Impl for Credencial_Impl {
    fn GetUserSid(&self) -> Result<PWSTR> {
        dado(&pegar(&self.0).dono.sid)
    }
}

impl ICredentialProviderCredential_Impl for Credencial_Impl {
    fn Advise(&self, _: Option<&ICredentialProviderCredentialEvents>) -> Result<()> {
        Ok(())
    }
    fn UnAdvise(&self) -> Result<()> {
        Ok(())
    }
    fn SetSelected(&self) -> Result<BOOL> {
        Ok(pegar(&self.0).pronta.is_some().into())
    }
    fn SetDeselected(&self) -> Result<()> {
        Ok(())
    }
    fn GetFieldState(&self, i: u32, estado: *mut CREDENTIAL_PROVIDER_FIELD_STATE, uso: *mut CREDENTIAL_PROVIDER_FIELD_INTERACTIVE_STATE) -> Result<()> {
        if i > BOTAO {
            return Err(E_INVALIDARG.into());
        }
        unsafe {
            estado.write(if i == TEXTO { CPFS_DISPLAY_IN_BOTH } else { CPFS_DISPLAY_IN_SELECTED_TILE });
            uso.write(CPFIS_NONE);
        }
        Ok(())
    }
    fn GetStringValue(&self, _: u32) -> Result<PWSTR> {
        dado("Matrix")
    }
    fn GetBitmapValue(&self, _: u32) -> Result<HBITMAP> {
        Err(E_NOTIMPL.into())
    }
    fn GetCheckboxValue(&self, _: u32, _: *mut BOOL, _: *mut PWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetSubmitButtonValue(&self, _: u32) -> Result<u32> {
        Ok(TEXTO)
    }
    fn GetComboBoxValueCount(&self, _: u32, _: *mut u32, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetComboBoxValueAt(&self, _: u32, _: u32) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }
    fn SetStringValue(&self, _: u32, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn SetCheckboxValue(&self, _: u32, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetComboBoxSelectedValue(&self, _: u32, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn CommandLinkClicked(&self, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetSerialization(&self, resposta: *mut CREDENTIAL_PROVIDER_GET_SERIALIZATION_RESPONSE, para: *mut CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION, _: *mut PWSTR, _: *mut CREDENTIAL_PROVIDER_STATUS_ICON) -> Result<()> {
        seguro(|| unsafe {
            let (conta, destrancar) = {
                let mut m = pegar(&self.0);
                let Some(senha) = m.pronta.take() else {
                    resposta.write(CPGSR_NO_CREDENTIAL_NOT_FINISHED);
                    return Ok(());
                };
                if let Some(f) = m.fio.as_ref().filter(|_| !m.destrancar) {
                    f.entrando(true);
                }
                (Conta { usuario: m.dono.usuario.clone(), dominio: m.dono.dominio.clone(), senha }, m.destrancar)
            };
            let (b, pacote) = (montar(&conta, destrancar), negociador()?);
            let p = CoTaskMemAlloc(b.len()) as *mut u8;
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
            para.write(CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION { ulAuthenticationPackage: pacote, clsidCredentialProvider: cofre::CLSID, cbSerialization: b.len() as u32, rgbSerialization: p });
            resposta.write(CPGSR_RETURN_CREDENTIAL_FINISHED);
            Ok(())
        })
    }

    fn ReportResult(&self, r: NTSTATUS, sub: NTSTATUS, _: *mut PWSTR, _: *mut CREDENTIAL_PROVIDER_STATUS_ICON) -> Result<()> {
        seguro(|| {
            let mut m = pegar(&self.0);
            let escrita = m.escrita.take();
            let fio = m.fio.clone();
            drop(m);
            if r.is_ok() {
                // A senha mudou desde a instalação, e a pessoa escreveu a nova: o PIN volta a servir.
                if let Some(s) = escrita {
                    #[cfg(not(feature = "bancada_da_entrada"))]
                    let _ = cofre::guardar(Some(&s));
                    #[cfg(feature = "bancada_da_entrada")]
                    let _ = std::fs::write(cofre::pasta().join("senha-de-teste.txt"), &*s);
                }
            }
            if r.is_err() {
                match &fio {
                    Some(f) => f.entrando(false),
                    None => Cortina::tirar_a_segurada(),
                }
            }
            if let Some(f) = fio {
                if r.is_ok() { f.abriu() } else { f.dizer(&format!("recusou {}", if sub.is_err() { sub.0 } else { r.0 } as u32)) }
            }
            Ok(())
        })
    }
}
