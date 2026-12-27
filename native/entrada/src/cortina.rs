//! O preto que cobre a tela de entrada do Windows enquanto a nossa não chega, e enquanto ela sai.
//!
//! Nunca fica sozinho: some junto com a nossa tela, e, se ela nem chegar a abrir, em `PRAZO`.
//!
//! AO LIGAR O PC ele continua depois dela: entre a pessoa entrar e a área de trabalho aparecer o
//! Windows mostraria o "Bem-vindo". Ali ele vai embora com o LogonUI, ou em `PRAZO_DA_TROCA`.
use std::sync::mpsc::channel;
use std::sync::Once;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

const PRAZO: u32 = 4000;
const CLASSE: PCWSTR = w!("Matrix.Entrada.Cortina");
/// A nossa tela abriu: daqui em diante quem tira o preto é o fim dela.
const FIRMAR: u32 = WM_APP + 1;
/// A pessoa entrou: fica até o Windows trocar de tela.
const SEGURAR: u32 = WM_APP + 2;
const PRAZO_DA_TROCA: u32 = 8000;

pub struct Cortina(isize);

impl Cortina {
    /// Já na tela quando volta, para o Windows não aparecer nem um quadro.
    pub fn nova() -> Option<Self> {
        let modulo = crate::fio::prender()?;
        let modulo = modulo.0 as isize;
        let (manda, recebe) = channel();
        std::thread::spawn(move || {
            let _ = crate::seguro(|| unsafe { viver(HMODULE(modulo as _), |h| manda.send(h.0 as isize).is_ok()) });
        });
        recebe.recv_timeout(Duration::from_millis(300)).ok().map(Self)
    }

    fn mandar(&self, m: u32) {
        let _ = unsafe { PostMessageW(HWND(self.0 as _), m, WPARAM(0), LPARAM(0)) };
    }

    pub fn firmar(&self) {
        self.mandar(FIRMAR);
    }

    pub fn segurar(self) {
        self.mandar(SEGURAR);
        std::mem::forget(self);
    }

    /// O Windows recusou a entrada depois de a nossa tela já ter saído: a dele precisa aparecer.
    pub fn tirar_a_segurada() {
        unsafe {
            if let Ok(h) = FindWindowW(CLASSE, None) {
                let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for Cortina {
    fn drop(&mut self) {
        self.mandar(WM_CLOSE);
    }
}

unsafe fn viver(modulo: HMODULE, pronta: impl FnOnce(HWND) -> bool) -> Result<()> {
    static UMA: Once = Once::new();
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    UMA.call_once(|| {
        let c = WNDCLASSW { lpfnWndProc: Some(janela), hInstance: modulo.into(), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: CLASSE, ..Default::default() };
        RegisterClassW(&c);
    });
    let m = |i| GetSystemMetrics(i);
    let (x, y, l, a) = (m(SM_XVIRTUALSCREEN), m(SM_YVIRTUALSCREEN), m(SM_CXVIRTUALSCREEN), m(SM_CYVIRTUALSCREEN));
    let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASSE, None, WS_POPUP, x, y, l, a, None, None, modulo, None)?;
    SetTimer(h, 1, PRAZO, None);
    let _ = ShowWindow(h, SW_SHOWNA);
    let _ = windows::Win32::Graphics::Gdi::UpdateWindow(h);
    // Quem pediu já desistiu de esperar: ninguém mais a fecharia.
    if !pronta(h) {
        return DestroyWindow(h);
    }
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        DispatchMessageW(&msg);
    }
    Ok(())
}

unsafe extern "system" fn janela(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        FIRMAR => drop(KillTimer(h, 1)),
        SEGURAR => drop(SetTimer(h, 1, PRAZO_DA_TROCA, None)),
        WM_TIMER | WM_CLOSE => drop(DestroyWindow(h)),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "cobre a tela: só na área separada"]
    fn cobre_e_vai_embora_com_quem_a_abriu() {
        let existe = |c: &Cortina| unsafe { IsWindowVisible(HWND(c.0 as _)) }.as_bool();
        let c = Cortina::nova().unwrap();
        assert!(existe(&c));
        std::thread::sleep(Duration::from_millis(PRAZO as u64 + 500));
        assert!(!existe(&c), "sem a nossa tela, some no prazo");
        let c = Cortina::nova().unwrap();
        c.firmar();
        std::thread::sleep(Duration::from_millis(PRAZO as u64 + 500));
        assert!(existe(&c), "com a nossa tela no ar, fica");
        let h = c.0;
        c.segurar();
        std::thread::sleep(Duration::from_millis(PRAZO as u64));
        assert!(unsafe { IsWindowVisible(HWND(h as _)) }.as_bool(), "ao ligar, cobre o Bem-vindo");
        std::thread::sleep(Duration::from_millis((PRAZO_DA_TROCA - PRAZO) as u64 + 500));
        assert!(!unsafe { IsWindow(HWND(h as _)) }.as_bool(), "mas não para sempre");
        let c = Cortina::nova().unwrap();
        let h = c.0;
        c.segurar();
        Cortina::tirar_a_segurada();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!unsafe { IsWindow(HWND(h as _)) }.as_bool(), "recusada a entrada, sai na hora");
        let c = Cortina::nova().unwrap();
        let h = c.0;
        drop(c);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!unsafe { IsWindow(HWND(h as _)) }.as_bool());
    }
}
