//! MOVER E ESTICAR DE QUALQUER PONTO: com a tecla Windows apertada, o botão esquerdo leva a janela debaixo do cursor e
//! o direito a estica pelo canto mais perto. Sem acertar barra de título nem beira, e sem o programa saber: quem
//! move é o Matrix.
//!
//! O GANCHO DO MOUSE SÓ EXISTE COM A TECLA APERTADA. Cada movimento do mouse do PC inteiro passaria por ele, e um
//! mouse de jogo manda milhares por segundo. Quem avisa que ela desceu é o gancho do teclado (`teclas`), que já há.
//!
//! O QUE SE VÊ ao chegar no alto, nos cantos e nos lados é de `arrasto`, o mesmo do arrasto pela barra de título.
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static THREAD: AtomicU32 = AtomicU32::new(0);
const DESCEU: u32 = WM_APP + 51;
const SUBIU: u32 = WM_APP + 52;
const ANDOU: u32 = WM_APP + 53;
const PEGOU: u32 = WM_APP + 54;
const SOLTOU: u32 = WM_APP + 55;

/// Que beiras seguem o cursor: (esquerda, topo, direita, pé).
type Beiras = (bool, bool, bool, bool);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pega {
    h: isize,
    /// `None`: leva a janela.
    estica: Option<Beiras>,
    /// Onde se pegou, em fração da janela, e o retângulo e o cursor de então.
    fracao: (f32, f32),
    r: RECT,
    c: (i32, i32),
}

/// O canto mais perto do cursor. No terço do meio de um lado, só esse lado.
fn beiras(r: RECT, c: (i32, i32)) -> Beiras {
    let terco = |a: i32, b: i32, p: i32| ((p - a) * 3).div_euclid((b - a).max(1)).clamp(0, 2);
    match (terco(r.left, r.right, c.0), terco(r.top, r.bottom, c.1)) {
        // No meio de tudo, o canto de baixo à direita.
        (1, 1) => (false, false, true, true),
        (x, y) => (x == 0, y == 0, x == 2, y == 2),
    }
}

impl Pega {
    /// Onde a janela fica com o cursor em `c`. `tamanho`: o de agora, que muda ao passar para uma tela de outra escala.
    fn em(&self, c: (i32, i32), tamanho: (i32, i32)) -> RECT {
        let Some((e, t, d, p)) = self.estica else {
            let (x, y) = (c.0 - (tamanho.0 as f32 * self.fracao.0).round() as i32, c.1 - (tamanho.1 as f32 * self.fracao.1).round() as i32);
            return RECT { left: x, top: y, right: x + tamanho.0, bottom: y + tamanho.1 };
        };
        let (dx, dy) = (c.0 - self.c.0, c.1 - self.c.1);
        let mut r = self.r;
        const MENOR: i32 = 80;
        if e { r.left = (r.left + dx).min(r.right - MENOR) }
        if d { r.right = (r.right + dx).max(r.left + MENOR) }
        if t { r.top = (r.top + dy).min(r.bottom - MENOR) }
        if p { r.bottom = (r.bottom + dy).max(r.top + MENOR) }
        r
    }
}

thread_local! {
    static GANCHO: Cell<HHOOK> = const { Cell::new(HHOOK(std::ptr::null_mut())) };
    static PEGA: Cell<Option<Pega>> = const { Cell::new(None) };
    static CURSOR: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    /// Há um `ANDOU` na fila: os movimentos se juntam nele.
    static PEDIDO: Cell<bool> = const { Cell::new(false) };
    static APERTADA: Cell<bool> = const { Cell::new(false) };
    static BOTAO: RefCell<u32> = const { RefCell::new(0) };
}

/// A janela debaixo do cursor, se é de um programa que se pode mover.
unsafe fn debaixo(c: POINT, esticar: bool) -> Option<HWND> {
    let h = GetAncestor(WindowFromPoint(c), GA_ROOT);
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    let estilo = GetWindowLongW(h, GWL_STYLE) as u32;
    let serve = pid != 0 && pid != std::process::id() && estilo & WS_CAPTION.0 == WS_CAPTION.0 && (!esticar || estilo & WS_THICKFRAME.0 != 0) && !crate::monitors::is_shell(h) && !IsHungAppWindow(h).as_bool();
    serve.then_some(h)
}

unsafe extern "system" fn rato(codigo: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if codigo >= 0 {
        let m = &*(l.0 as *const MSLLHOOKSTRUCT);
        let eu = GetCurrentThreadId();
        match w.0 as u32 {
            WM_MOUSEMOVE if PEGA.get().is_some() => {
                CURSOR.set((m.pt.x, m.pt.y));
                if !PEDIDO.replace(true) {
                    let _ = PostThreadMessageW(eu, ANDOU, WPARAM(0), LPARAM(0));
                }
            }
            b @ (WM_LBUTTONDOWN | WM_RBUTTONDOWN) if PEGA.get().is_none() && APERTADA.get() => {
                if let Some(h) = debaixo(m.pt, b == WM_RBUTTONDOWN) {
                    let mut r = RECT::default();
                    if GetWindowRect(h, &mut r).is_ok() {
                        let c = (m.pt.x, m.pt.y);
                        let f = |a: i32, b: i32, p: i32| (p - a) as f32 / (b - a).max(1) as f32;
                        CURSOR.set(c);
                        BOTAO.set(if b == WM_LBUTTONDOWN { WM_LBUTTONUP } else { WM_RBUTTONUP });
                        PEGA.set(Some(Pega { h: h.0 as isize, estica: (b == WM_RBUTTONDOWN).then(|| beiras(r, c)), fracao: (f(r.left, r.right, c.0), f(r.top, r.bottom, c.1)), r, c }));
                        // Sem uma tecla no meio, soltar a tecla Windows abriria o menu Iniciar.
                        crate::teclas::sem_funcao();
                        let _ = PostThreadMessageW(eu, PEGOU, WPARAM(0), LPARAM(0));
                        return LRESULT(1);
                    }
                }
            }
            s if PEGA.get().is_some() && s == BOTAO.with(|b| *b.borrow()) => {
                CURSOR.set((m.pt.x, m.pt.y));
                let _ = PostThreadMessageW(eu, SOLTOU, WPARAM(0), LPARAM(0));
                return LRESULT(1);
            }
            _ => {}
        }
    }
    CallNextHookEx(HHOOK::default(), codigo, w, l)
}

unsafe fn aplicar() {
    PEDIDO.set(false);
    let Some(mut p) = PEGA.get() else { return };
    let (h, c) = (HWND(p.h as *mut _), CURSOR.get());
    // Um clique sem andar não desencaixa nada.
    if (c.0 - p.c.0).abs() + (c.1 - p.c.1).abs() < 4 && !IsZoomed(h).as_bool() && p.estica.is_none() {
        return;
    }
    if IsZoomed(h).as_bool() {
        // Sai do máximo na mão, com o cursor no mesmo ponto dela.
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        if let Some(b) = p.estica {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            p = Pega { r, c, estica: Some(b), ..p };
            PEGA.set(Some(p));
        }
    }
    let mut r = RECT::default();
    if GetWindowRect(h, &mut r).is_err() {
        return PEGA.set(None);
    }
    let n = p.em(c, (r.right - r.left, r.bottom - r.top));
    // Sem esperar o programa: um que demora a se desenhar não prende o mouse.
    let jeito = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS | if p.estica.is_none() { SWP_NOSIZE } else { SET_WINDOW_POS_FLAGS(0) };
    let _ = SetWindowPos(h, None, n.left, n.top, n.right - n.left, n.bottom - n.top, jeito);
}

unsafe fn soltar_gancho() {
    let g = GANCHO.replace(HHOOK::default());
    if !g.is_invalid() {
        let _ = UnhookWindowsHookEx(g);
    }
}

unsafe fn laco(pronta: std::sync::mpsc::Sender<()>) {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let mut m = MSG::default();
    let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
    THREAD.store(GetCurrentThreadId(), Ordering::Release);
    let _ = pronta.send(());
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        match m.message {
            DESCEU => {
                APERTADA.set(true);
                if GANCHO.get().is_invalid() {
                    if let Ok(g) = SetWindowsHookExW(WH_MOUSE_LL, Some(rato), HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0), 0) {
                        GANCHO.set(g);
                    }
                }
            }
            // Com uma janela na mão, ele fica até o botão subir.
            SUBIU => {
                APERTADA.set(false);
                if PEGA.get().is_none() {
                    soltar_gancho();
                }
            }
            PEGOU => {
                if let Some(p) = PEGA.get() {
                    crate::saida_da_pessoa::arrumou(p.h as usize);
                    crate::saida_da_pessoa::gesto();
                    if !cfg!(test) {
                        crate::alternar::trazer(p.h as usize, HWND::default());
                    }
                    if p.estica.is_none() {
                        crate::arrasto::pegar(p.h);
                    }
                }
            }
            ANDOU => aplicar(),
            SOLTOU => {
                aplicar();
                if let Some(p) = PEGA.take() {
                    if p.estica.is_none() {
                        crate::arrasto::largar(p.h);
                    }
                }
                if !APERTADA.get() {
                    soltar_gancho();
                }
            }
            _ => {
                DispatchMessageW(&m);
            }
        }
    }
}

/// A tecla Windows desceu ou subiu (do gancho do teclado). A thread nasce na primeira vez.
pub fn tecla_windows(desce: bool) {
    if THREAD.load(Ordering::Acquire) == 0 {
        static UMA: std::sync::Once = std::sync::Once::new();
        if !desce {
            return;
        }
        UMA.call_once(|| {
            let (tx, _rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new().name("matrix-mao-livre".into()).spawn(move || unsafe { laco(tx) });
        });
        // Nesta primeira ela ainda está nascendo: vale da próxima em diante, sem segurar o teclado.
        return;
    }
    unsafe {
        let _ = PostThreadMessageW(THREAD.load(Ordering::Acquire), if desce { DESCEU } else { SUBIU }, WPARAM(0), LPARAM(0));
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_janela_segue_o_cursor() {
        let r = RECT { left: 100, top: 100, right: 1000, bottom: 700 };
        let p = Pega { h: 1, estica: None, fracao: (0.5, 0.1), r, c: (550, 160) };
        assert_eq!(p.em((560, 170), (900, 600)), RECT { left: 110, top: 110, right: 1010, bottom: 710 });
        // Numa tela de outra escala ela dobra, e o cursor continua no mesmo ponto dela.
        assert_eq!(p.em((3000, 400), (1800, 1200)).left, 2100);
        // Esticar: o canto mais perto, e nunca do avesso.
        assert_eq!([(110, 110), (990, 690), (550, 105), (990, 400), (550, 400)].map(|c| beiras(r, c)), [(true, true, false, false), (false, false, true, true), (false, true, false, false), (false, false, true, false), (false, false, true, true)]);
        let e = Pega { estica: Some((true, true, false, false)), c: (110, 110), ..p };
        assert_eq!(e.em((60, 130), (0, 0)), RECT { left: 50, top: 120, right: 1000, bottom: 700 });
        assert_eq!(e.em((5000, 5000), (0, 0)), RECT { left: 920, top: 620, right: 1000, bottom: 700 });
    }
}
