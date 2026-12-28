//! A TECLA WINDOWS ABRE O MENU INICIAR DO MATRIX (`iniciar`) enquanto a barra dele está à vista. Sem a
//! barra (na dashboard, no jogo, com um vídeo em tela cheia), a tecla é do Windows, e nenhum gancho existe,
//! a não ser que a pessoa tenha ligado um dos atalhos de `teclas`, que usam este mesmo gancho.
//!
//! SÓ O TOQUE SOZINHO. Win+E, Win+R, Win+setas e as outras passam como sempre: a descida nunca é
//! segurada. Na subida, uma tecla sem função entra no meio, e quem mais estiver ouvindo (o Windows, o
//! Smooth) deixa de ver um toque sozinho. É o que o `guarda_tv` já faz no monitor ao lado da TV.
//!
//! O ÚLTIMO GANCHO A ENTRAR OUVE PRIMEIRO, e o Smooth também ouve esta tecla: o nosso é refeito de tempos em
//! tempos, para um programa aberto depois não ficar na frente. Serve também se o Windows o tirar.
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const REFAZER_MS: u32 = 15_000;

/// A tecla desceu, e nenhuma outra desceu depois dela.
static SOZINHA: AtomicBool = AtomicBool::new(false);

/// Win+E abre os arquivos do Matrix: uma opção, desligada de fábrica.
pub static WIN_E: AtomicBool = AtomicBool::new(false);
/// Win+A abre o painel rápido, igual.
pub static WIN_A: AtomicBool = AtomicBool::new(false);
/// O E desceu para nós: a repetição e a subida dele também não passam. E o A.
static E_NOSSO: AtomicBool = AtomicBool::new(false);
static A_NOSSO: AtomicBool = AtomicBool::new(false);

#[derive(Debug, PartialEq)]
enum ComE {
    Passa,
    Abre,
    /// Continua do que já abriu.
    Engole,
}

/// O E, ou o A, com a tecla Windows apertada. `so_win`: ela, sem Ctrl, Alt nem Shift.
fn com_e(nosso: bool, desta: bool, desce: bool, so_win: bool) -> ComE {
    match (desta, nosso, desce) {
        (true, true, _) => ComE::Engole,
        (true, false, true) if so_win => ComE::Abre,
        _ => ComE::Passa,
    }
}

/// Uma tecla desceu ou subiu. Devolve se foi o fim de um toque sozinho na tecla Windows.
fn passo(sozinha: &AtomicBool, vk: u32, desce: bool) -> bool {
    let win = vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32;
    if desce {
        sozinha.store(win, Ordering::Relaxed);
        return false;
    }
    win && sozinha.swap(false, Ordering::Relaxed)
}

unsafe extern "system" fn teclado(codigo: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if codigo >= 0 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        // A de um programa não conta: é a que o próprio Matrix aperta quando quer o menu do Windows.
        let injetada = k.flags.0 & LLKHF_INJECTED.0 != 0;
        // Alt+Tab, Win+V e Win+R do Matrix, cada um com a sua opção.
        if !injetada && crate::teclas::gancho(k, matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) {
            SOZINHA.store(false, Ordering::Relaxed);
            return LRESULT(1);
        }
        let (nosso, opcao, abrir): (_, _, fn() -> bool) = if k.vkCode == VK_A.0 as u32 { (&A_NOSSO, &WIN_A, crate::barra_console::tecla_do_rapido) } else { (&E_NOSSO, &WIN_E, crate::barra_console::tecla_dos_arquivos) };
        if !injetada && [VK_E, VK_A].iter().any(|v| v.0 as u32 == k.vkCode) && (nosso.load(Ordering::Relaxed) || opcao.load(Ordering::Relaxed)) {
            let desce = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let baixa = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
            let so_win = (baixa(VK_LWIN) || baixa(VK_RWIN)) && ![VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(baixa);
            let e = com_e(nosso.load(Ordering::Relaxed), true, desce, so_win);
            if e == ComE::Engole || e == ComE::Abre && !crate::guarda_tv::armada() && abrir() {
                nosso.store(desce, Ordering::Relaxed);
                SOZINHA.store(false, Ordering::Relaxed);
                if e == ComE::Abre {
                    // Sem ver a letra, o Windows tomaria a subida da tecla Windows por um toque sozinho.
                    let tecla = |sobe: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: if sobe { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } };
                    SendInput(&[tecla(false), tecla(true)], std::mem::size_of::<INPUT>() as i32);
                }
                return LRESULT(1);
            }
        }
        if !injetada && passo(&SOZINHA, k.vkCode, matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) && !crate::guarda_tv::armada() && crate::barra_console::tecla_windows() {
            let tecla = |vk: u16, sobe: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk), dwFlags: if sobe { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } };
            SendInput(&[tecla(0xE8, false), tecla(0xE8, true), tecla(k.vkCode as u16, true)], std::mem::size_of::<INPUT>() as i32);
            return LRESULT(1);
        }
    }
    CallNextHookEx(HHOOK::default(), codigo, w, l)
}

/// O gancho no ar, numa thread só dele: o teclado do sistema inteiro espera por ela, e o laço do Matrix
/// pode estar ocupado. Largado, sai.
struct Gancho(u32, Option<std::thread::JoinHandle<()>>);

impl Gancho {
    fn novo() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name("matrix-tecla-windows".into()).spawn(move || unsafe { ouvir(tx) }).ok();
        Self(rx.recv().unwrap_or(0), thread)
    }
}

impl Drop for Gancho {
    fn drop(&mut self) {
        if self.0 != 0 {
            let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
    }
}

unsafe fn ouvir(pronta: std::sync::mpsc::Sender<u32>) {
    let mut msg = MSG::default();
    // A fila de mensagens existe a partir daqui: o pedido de saída já não se perde.
    let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    let _ = pronta.send(GetCurrentThreadId());
    SOZINHA.store(false, Ordering::Relaxed);
    let modulo = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
    let novo = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(teclado), modulo, 0).inspect_err(|e| eprintln!("tecla Windows: sem o gancho ({e})")).ok();
    let mut gancho = novo();
    let relogio = SetTimer(HWND::default(), 0, REFAZER_MS, None);
    while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
        if msg.message == WM_TIMER && !SOZINHA.load(Ordering::Relaxed) {
            // O novo entra antes de o velho sair; os dois na mesma thread, nenhuma tecla passa no meio.
            if let Some(g) = novo() {
                if let Some(velho) = gancho.replace(g) {
                    let _ = UnhookWindowsHookEx(velho);
                }
            }
        }
    }
    let _ = KillTimer(HWND::default(), relogio);
    if let Some(g) = gancho {
        let _ = UnhookWindowsHookEx(g);
    }
}

/// A barra está à vista (`true`) ou não. Do laço, a cada volta: só a mudança custa.
pub fn armar(quer: bool) {
    thread_local! {
        static NO_AR: RefCell<Option<Gancho>> = const { RefCell::new(None) };
    }
    NO_AR.with(|g| {
        let mut g = g.borrow_mut();
        if quer != g.is_some() {
            *g = quer.then(Gancho::novo);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_o_toque_sozinho_conta() {
        let (win, direita, e, ctrl) = (0x5B, 0x5C, 0x45, 0x11);
        let toca = |teclas: &[(u32, bool)]| {
            let s = AtomicBool::new(false);
            teclas.iter().filter(|(vk, desce)| passo(&s, *vk, *desce)).count()
        };
        assert_eq!(toca(&[(win, true), (win, false)]), 1);
        assert_eq!(toca(&[(direita, true), (direita, false)]), 1);
        // Segurada, o teclado repete a descida: continua sendo um toque.
        assert_eq!(toca(&[(win, true), (win, true), (win, true), (win, false)]), 1);
        // Win+E, com a tecla solta antes ou depois.
        assert_eq!(toca(&[(win, true), (e, true), (e, false), (win, false)]), 0);
        assert_eq!(toca(&[(win, true), (e, true), (win, false), (e, false)]), 0);
        // Win+Ctrl+seta e o que vem depois não deixam resto.
        assert_eq!(toca(&[(ctrl, true), (win, true), (0x25, true), (0x25, false), (win, false), (ctrl, false), (win, false)]), 0);
        assert_eq!(toca(&[(win, true), (win, false), (win, true), (win, false)]), 2);
    }

    #[test]
    fn so_win_e_sozinhas_abre_os_arquivos() {
        let e = true;
        assert_eq!(com_e(false, e, true, true), ComE::Abre);
        assert_eq!(com_e(true, e, true, true), ComE::Engole, "segurada, não abre de novo");
        assert_eq!(com_e(true, e, false, false), ComE::Engole, "a subida é de quem engoliu a descida");
        assert_eq!(com_e(false, e, true, false), ComE::Passa, "a letra e, e Ctrl+Win+E");
        assert_eq!(com_e(false, e, false, true), ComE::Passa);
        assert_eq!(com_e(false, false, true, true), ComE::Passa);
        assert!(!WIN_E.load(Ordering::Relaxed) && !WIN_A.load(Ordering::Relaxed), "desligado de fábrica");
    }

    #[test]
    fn o_gancho_entra_e_sai() {
        armar(false);
        armar(true);
        armar(true);
        armar(false);
    }
}
