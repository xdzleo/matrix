//! Falar com o bloqueio de fora dele: saber se o PC está trancado e pedir para trancar.
use super::ajustes::Ajustes;
use super::energia::{self, Acao};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::*;

/// A área de trabalho da pessoa.
pub const PADRAO: &str = "Default";
/// A janela de quem fica no ar (`residente`).
pub const CLASSE: PCWSTR = w!("Matrix.Bloqueio.Residente");
/// Trancar já, e o que fazer depois: um `Depois`.
pub const TRANCAR: u32 = WM_APP + 1;
/// Existe enquanto há uma tela nossa por cima da área de trabalho (criar o PIN) ou do login.
pub const TELA: PCWSTR = w!("Local\\Matrix.Bloqueio.Tela");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Depois {
    Nada = 0,
    Suspender = 1,
    Hibernar = 2,
}

impl Depois {
    pub fn de(n: usize) -> Self {
        match n {
            1 => Self::Suspender,
            2 => Self::Hibernar,
            _ => Self::Nada,
        }
    }
}

/// A área que recebe o teclado agora. `None`: é a do Windows (bloqueio, Ctrl+Alt+Del, administrador),
/// que ninguém de fora abre.
pub fn area_na_frente() -> Option<String> {
    unsafe {
        let a = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS).ok()?;
        let (mut nome, mut n) = ([0u16; 128], 0);
        let r = GetUserObjectInformationW(HANDLE(a.0), UOI_NAME, Some(nome.as_mut_ptr() as _), std::mem::size_of_val(&nome) as u32, Some(&mut n));
        let _ = CloseDesktop(a);
        r.ok()?;
        Some(String::from_utf16_lossy(&nome[..(n as usize / 2).saturating_sub(1).min(127)]))
    }
}

/// O Windows está trancado? A cortina dele (a do relógio) aparece na área de trabalho comum, então a
/// área na frente não basta para saber.
pub fn windows_trancado() -> bool {
    use windows::Win32::System::RemoteDesktop::*;
    unsafe {
        let (mut p, mut n) = (PWSTR::null(), 0u32);
        if WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut p, &mut n).is_err() || p.is_null() {
            return false;
        }
        let i = p.0 as *const WTSINFOEXW;
        let r = n as usize >= std::mem::size_of::<WTSINFOEXW>() && (*i).Level == 1 && (*i).Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
        WTSFreeMemory(p.0 as _);
        r
    }
}

/// Alguma tela de fora da área de trabalho está com a pessoa: o controle não é de quem está atrás.
pub fn coberto() -> bool {
    if area_na_frente().as_deref() != Some(PADRAO) {
        return true;
    }
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, TELA) } {
        Ok(h) => {
            let _ = unsafe { CloseHandle(h) };
            true
        }
        // A do login é do sistema: existe, mas não é nossa para abrir.
        Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult() || windows_trancado(),
    }
}

pub fn residente() -> Option<HWND> {
    unsafe { FindWindowW(CLASSE, PCWSTR::null()).ok().filter(|h| !h.0.is_null()) }
}

/// Pede a quem está no ar. `false`: não há ninguém.
pub fn trancar(depois: Depois) -> bool {
    residente().is_some_and(|h| unsafe { PostMessageW(h, TRANCAR, WPARAM(depois as usize), LPARAM(0)) }.is_ok())
}

/// O que roda quando a pessoa entra no Windows, sem administrador. `None` tira.
pub fn com_o_windows(linha: Option<&str>) {
    use windows::Win32::System::Registry::*;
    let (chave, nome) = (w!(r"Software\Microsoft\Windows\CurrentVersion\Run"), w!("MatrixBloqueio"));
    unsafe {
        let _ = match linha {
            Some(l) => {
                let b: Vec<u16> = l.encode_utf16().chain(Some(0)).collect();
                RegSetKeyValueW(HKEY_CURRENT_USER, chave, nome, REG_SZ.0, Some(b.as_ptr() as _), std::mem::size_of_val(&b[..]) as u32)
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, chave, nome),
        };
    }
}

/// Fecha quem está no ar; espera até 5 s ele sair.
pub fn fechar() {
    let Some(h) = residente() else { return };
    let _ = unsafe { PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    for _ in 0..50 {
        if residente().is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Desligado, ou desinstalando: fecha, e não abre mais com o Windows.
pub fn tirar_do_ar() {
    com_o_windows(None);
    fechar();
}

/// Trancar já: com a nossa tela, se há quem a abra, ou com a do Windows.
pub fn bloquear() {
    if !trancar(Depois::Nada) {
        let _ = unsafe { windows::Win32::System::Shutdown::LockWorkStation() };
    }
}

/// Suspender ou hibernar, trancado se a pessoa pediu: quem está no ar tranca e, com a tela já na
/// frente, dorme.
pub fn dormir(a: Acao) -> Result<()> {
    let b = Ajustes::ler();
    if b.ligado && b.ao_dormir && trancar(if a == Acao::Hibernar { Depois::Hibernar } else { Depois::Suspender }) {
        return Ok(());
    }
    energia::fazer(a, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uma_tela_nossa_cobre_a_area_de_trabalho() {
        assert_eq!([0, 1, 2, 9].map(Depois::de), [Depois::Nada, Depois::Suspender, Depois::Hibernar, Depois::Nada]);
        let h = unsafe { windows::Win32::System::Threading::CreateMutexW(None, false, TELA) }.unwrap();
        assert!(coberto());
        let _ = unsafe { CloseHandle(h) };
    }
}
