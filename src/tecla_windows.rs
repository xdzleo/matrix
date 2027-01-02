//! A TECLA WINDOWS ABRE O MENU INICIAR DO MATRIX (`iniciar`), e o Ctrl+Esc também. Com a barra dele à vista, é
//! ela que abre. Sem a barra (na dashboard, no jogo, com um vídeo em tela cheia), quem abre é o laço, por cima
//! do que estiver na frente (`sem_barra`): era ali que o menu do Windows ainda aparecia. Com o Matrix fechado
//! ou travado, ou num jogo com anti-cheat sem a opção dos atalhos, a tecla é do Windows.
//!
//! SÓ O TOQUE SOZINHO. Win+E, Win+R, Win+setas e as outras passam como sempre: a descida nunca é
//! segurada. Na subida, uma tecla sem função entra no meio, e quem mais estiver ouvindo (o Windows, o
//! Smooth) deixa de ver um toque sozinho. É o que o `guarda_tv` já faz no monitor ao lado da TV.
//!
//! WIN+G É O BOTÃO HOME DO CONTROLE: abre o menu rápido por cima do jogo, e outro toque o fecha. No Windows ele é o
//! da barra de jogos do Xbox, que não abre com o Matrix no ar.
//!
//! O ÚLTIMO GANCHO A ENTRAR OUVE PRIMEIRO, e o Smooth também ouve esta tecla: o nosso é refeito de tempos em
//! tempos, para um programa aberto depois não ficar na frente. Serve também se o Windows o tirar.
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const REFAZER_MS: u32 = 15_000;

/// A janela do Matrix, quando o Iniciar é dele também sem a barra; 0, a tecla ali é do Windows.
static MATRIX: AtomicUsize = AtomicUsize::new(0);
/// O pedido, à espera do laço.
static PEDIDO: AtomicBool = AtomicBool::new(false);
/// O Esc do Ctrl+Esc desceu para nós: a repetição e a subida dele também não passam.
static ESC_NOSSO: AtomicBool = AtomicBool::new(false);

/// A janela do Matrix, para o Win+G; 0, ele é do Windows.
static DO_MENU: AtomicUsize = AtomicUsize::new(0);
/// O G do Win+G desceu para nós: a repetição e a subida dele também não passam.
static G_NOSSO: AtomicBool = AtomicBool::new(false);
/// O Win+G foi apertado, e a tecla Windows ainda está embaixo.
static MENU_VEM: AtomicBool = AtomicBool::new(false);
/// O pedido do menu rápido, à espera do laço.
static MENU: AtomicBool = AtomicBool::new(false);

/// Do laço: a janela do Matrix que atende o Win+G, ou 0.
pub fn menu_no_win_g(janela: usize) {
    DO_MENU.store(janela, Ordering::Release);
}

/// Para o laço: pediram o menu rápido? Cada Win+G vale uma vez.
pub fn pediu_o_menu() -> bool {
    if !MENU.swap(false, Ordering::AcqRel) {
        return false;
    }
    // O gancho avisa da subida um instante antes de o Windows a contar, e com a tecla embaixo o Matrix não toma a frente.
    for _ in 0..20 {
        if ![VK_LWIN, VK_RWIN].iter().any(|v| unsafe { GetAsyncKeyState(v.0 as i32) } < 0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    true
}

/// O Matrix está de pé para abrir o menu? Se não, ou com o teclado na tela de outra pessoa, o Win+G é do Windows.
fn abre_o_menu() -> bool {
    let h = DO_MENU.load(Ordering::Acquire);
    h != 0 && !crate::guarda_tv::armada() && !unsafe { IsHungAppWindow(HWND(h as *mut _)) }.as_bool()
}

/// A tecla Windows desceu ou subiu, com um Win+G feito ou não. O menu só vem na subida: com ela embaixo, o Windows
/// não deixa trocar a janela da frente. Devolve se é a hora dele.
fn solta_o_menu(vem: &AtomicBool, vk: u32, desce: bool) -> bool {
    let win = vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32;
    // Outra descida: a subida anterior se perdeu, e o pedido é velho.
    win && vem.swap(false, Ordering::AcqRel) && !desce
}

/// Do laço: a janela do Matrix, ou 0.
pub fn sempre_nosso(janela: usize) {
    MATRIX.store(janela, Ordering::Release);
}

/// Para o laço: pediram o Iniciar sem a barra à vista? Cada toque vale uma vez.
pub fn pediu() -> bool {
    PEDIDO.swap(false, Ordering::AcqRel)
}

/// Sem barra que responda, o laço abre o menu. Se ele não estiver respondendo, a tecla é do Windows.
fn sem_barra() -> bool {
    let h = MATRIX.load(Ordering::Acquire);
    let foi = h != 0 && !unsafe { IsHungAppWindow(HWND(h as *mut _)) }.as_bool();
    if foi {
        PEDIDO.store(true, Ordering::Release);
        crate::wake::notify();
    }
    foi
}

fn abre_o_iniciar() -> bool {
    !crate::guarda_tv::armada() && (crate::barra_console::tecla_windows() || sem_barra())
}

/* O ESC É O B DA DASHBOARD, TAMBÉM QUANDO O WINDOWS NÃO LHE DEU A FRENTE. Depois do menu ou da Pesquisa do
 * Windows, a frente fica com a janela deles já invisível, ou com a área de trabalho: a dashboard está na tela, e o
 * Esc ia para ninguém. O controle já tinha essa saída (o laço o lê sem a frente); o teclado, não. Só com ela à
 * vista de verdade, no meio da tela, e ninguém mais usando a frente. */
unsafe fn esc_da_dashboard() -> bool {
    use crate::monitors::{encoberta, is_shell};
    let h = HWND(MATRIX.load(Ordering::Acquire) as *mut _);
    if h.is_invalid() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || crate::barra_console::EM_FOCO.load(Ordering::Acquire) {
        return false;
    }
    let frente = GetAncestor(GetForegroundWindow(), GA_ROOT);
    if frente == h || !(frente.is_invalid() || is_shell(frente) || encoberta(frente) || crate::barra_console::e_barra(frente.0 as usize)) {
        return false;
    }
    let mut r = RECT::default();
    let meio = GetWindowRect(h, &mut r).map(|()| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 });
    meio.is_ok_and(|p| GetAncestor(WindowFromPoint(p), GA_ROOT) == h) && !IsHungAppWindow(h).as_bool() && PostMessageW(h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(1)).is_ok()
}

/// O Esc chegou. `so_ctrl`: com o Ctrl, sem Alt, Shift nem a tecla Windows.
fn com_esc(nosso: bool, desce: bool, so_ctrl: bool) -> ComE {
    match (nosso, desce) {
        // A subida se perdeu, e este é outro toque do Esc: não é mais nosso.
        (true, true) if !so_ctrl => ComE::Passa,
        (true, _) => ComE::Engole,
        (false, true) if so_ctrl => ComE::Abre,
        _ => ComE::Passa,
    }
}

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

/// O E, o A ou o G, com a tecla Windows apertada. `so_win`: ela, sem Ctrl, Alt nem Shift.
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
        if !injetada && k.vkCode == VK_ESCAPE.0 as u32 {
            let desce = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let baixa = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
            let so_ctrl = desce && baixa(VK_CONTROL) && ![VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].into_iter().any(baixa);
            let e = com_esc(ESC_NOSSO.load(Ordering::Relaxed), desce, so_ctrl);
            let sozinho = desce && e == ComE::Passa && ![VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].into_iter().any(baixa);
            let engole = e == ComE::Engole || e == ComE::Abre && abre_o_iniciar() || sozinho && esc_da_dashboard();
            ESC_NOSSO.store(engole && desce, Ordering::Relaxed);
            if engole {
                return LRESULT(1);
            }
        }
        if !injetada && solta_o_menu(&MENU_VEM, k.vkCode, matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) {
            MENU.store(true, Ordering::Release);
            crate::wake::notify();
        }
        let (nosso, opcao, abrir): (_, _, fn() -> bool) = match VIRTUAL_KEY(k.vkCode as u16) {
            VK_G => (&G_NOSSO, DO_MENU.load(Ordering::Relaxed) != 0, abre_o_menu),
            VK_A => (&A_NOSSO, WIN_A.load(Ordering::Relaxed), crate::barra_console::tecla_do_rapido),
            _ => (&E_NOSSO, WIN_E.load(Ordering::Relaxed), crate::barra_console::tecla_dos_arquivos),
        };
        if !injetada && [VK_E, VK_A, VK_G].iter().any(|v| v.0 as u32 == k.vkCode) && (nosso.load(Ordering::Relaxed) || opcao) {
            let desce = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let baixa = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
            let so_win = (baixa(VK_LWIN) || baixa(VK_RWIN)) && ![VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(baixa);
            let e = com_e(nosso.load(Ordering::Relaxed), true, desce, so_win);
            if e == ComE::Engole || e == ComE::Abre && !crate::guarda_tv::armada() && abrir() {
                nosso.store(desce, Ordering::Relaxed);
                SOZINHA.store(false, Ordering::Relaxed);
                if e == ComE::Abre {
                    MENU_VEM.store(k.vkCode == VK_G.0 as u32, Ordering::Release);
                    // Sem ver a letra, o Windows tomaria a subida da tecla Windows por um toque sozinho.
                    let tecla = |sobe: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: if sobe { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } };
                    SendInput(&[tecla(false), tecla(true)], std::mem::size_of::<INPUT>() as i32);
                }
                return LRESULT(1);
            }
        }
        if !injetada && passo(&SOZINHA, k.vkCode, matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN)) && abre_o_iniciar() {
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
            crate::fio_que_acaba::esperar(t);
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
    fn o_menu_do_win_g_vem_quando_a_tecla_windows_sobe() {
        let (win, direita, g) = (0x5B, 0x5C, 0x47);
        let vem = AtomicBool::new(false);
        assert!(!solta_o_menu(&vem, win, false), "sem Win+G, a subida não abre nada");
        vem.store(true, Ordering::Release);
        assert!(!solta_o_menu(&vem, g, false), "o G sobe antes: ainda não");
        assert!(solta_o_menu(&vem, win, false));
        assert!(!solta_o_menu(&vem, win, false), "cada Win+G vale uma vez");
        vem.store(true, Ordering::Release);
        assert!(solta_o_menu(&vem, direita, false), "a da direita também");
        vem.store(true, Ordering::Release);
        assert!(!solta_o_menu(&vem, win, true) && !solta_o_menu(&vem, win, false), "a subida se perdeu: o pedido velho não abre nada");
        menu_no_win_g(0);
        assert!(!abre_o_menu(), "sem o Matrix, o Win+G é do Windows");
        MENU.store(true, Ordering::Release);
        assert!(pediu_o_menu() && !pediu_o_menu());
    }

    #[test]
    fn sem_o_matrix_a_tecla_e_do_windows() {
        sempre_nosso(0);
        assert!(!sem_barra() && !pediu() && !unsafe { esc_da_dashboard() });
        PEDIDO.store(true, Ordering::Release);
        assert!(pediu() && !pediu(), "cada toque vale uma vez");
    }

    #[test]
    fn ctrl_esc_e_so_ele() {
        assert_eq!(com_esc(false, true, true), ComE::Abre);
        assert_eq!(com_esc(true, true, true), ComE::Engole, "segurado, não abre de novo");
        assert_eq!(com_esc(true, false, false), ComE::Engole, "a subida é de quem engoliu a descida");
        assert_eq!(com_esc(false, true, false), ComE::Passa, "o Esc sozinho, e Ctrl+Shift+Esc");
        assert_eq!(com_esc(true, true, false), ComE::Passa, "a subida se perdeu, e este é outro Esc");
        assert_eq!(com_esc(false, false, false), ComE::Passa);
    }

    #[test]
    fn o_gancho_entra_e_sai() {
        armar(false);
        armar(true);
        armar(true);
        armar(false);
    }
}
