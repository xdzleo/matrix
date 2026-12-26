//! A PRÉVIA AO VIVO: o cursor num ícone da barra (ou o foco do controle) mostra as janelas do
//! programa, com a imagem de cada uma se mexendo.
//!
//! A IMAGEM É DO WINDOWS (a miniatura do DWM): nenhum ponto passa por aqui, e ela só existe
//! enquanto a prévia está aberta. Quem a põe na tela, com os cantos redondos e sem piscar ao
//! mudar de lugar, é o código do Smooth (`smooth::miniaturas`). Aqui se pinta só o cartão em volta.
//!
//! O MOUSE: clique traz, o X (ou o botão do meio) fecha, o direito manda para a próxima tela, e
//! ARRASTAR o cartão leva a janela para onde ele for solto, em qualquer monitor, com o lugar
//! dela marcado na tela (`smooth::janelas`). A prévia nunca toma a frente: quem está digitando
//! continua digitando.
use crate::smooth::{janelas::{self, Landing}, miniaturas::Thumbs, rect, Rect};
use crate::barra_console::Acao;
use std::cell::{Cell, RefCell};
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Quanto o cursor para no ícone antes de a prévia abrir. Aberta, a do vizinho é na hora.
pub const ABRIR: Duration = Duration::from_millis(280);
/// A folga para o cursor atravessar da barra até ela.
const FECHAR: Duration = Duration::from_millis(220);
const RELOGIO: usize = 0x5657;
const SAIU: u32 = 0x02A3;

/// O que mostrar: o ícone da barra e as janelas dele.
#[derive(Clone, Debug, PartialEq)]
pub struct Pedido {
    pub barra: usize,
    /// O meio do ícone e o topo da barra, na tela.
    pub meio: i32,
    pub topo: i32,
    pub tela: RECT,
    /// A altura da barra: é ela que dá o tamanho de tudo.
    pub altura: i32,
    pub icone: String,
    pub janelas: Vec<(usize, String)>,
    /// A janela escolhida pelo controle.
    pub escolhida: Option<usize>,
}

/// Um cartão, em pixels da janela da prévia.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cartao {
    tudo: RECT,
    foto: RECT,
    x: RECT,
}

struct Previa {
    hwnd: HWND,
    pedido: Pedido,
    cartoes: Vec<Cartao>,
    minis: Thumbs,
    /// O lugar marcado na tela durante o arrasto.
    marca: HWND,
    pouso: Option<Landing>,
    /// O cartão com o cursor, e se ele está no X.
    sobre: Option<(usize, bool)>,
    apertou: Option<(usize, bool, POINT)>,
    /// O cartão arrastado e de onde o cursor o segura.
    arrasto: Option<(usize, POINT)>,
    fonte: HFONT,
    altura_fonte: i32,
}

thread_local! {
    static PREVIA: RefCell<Option<Previa>> = const { RefCell::new(None) };
    static ABERTA: Cell<bool> = const { Cell::new(false) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
}

/// O lugar da prévia na tela e o de cada cartão nela. Os que não cabem ficam de fora.
fn arrumar(n: usize, meio: i32, topo: i32, tela: RECT, altura: i32) -> (RECT, Vec<Cartao>) {
    let u = |v: f32| (altura as f32 / 48. * v).round() as i32;
    let (margem, titulo) = (u(8.), u(30.));
    let cabe = tela.right - tela.left - margem * 2;
    // O cartão encolhe para caberem todos, até o mínimo que ainda se reconhece.
    let largura = ((cabe - margem) / n.max(1) as i32 - margem).clamp(u(130.), u(270.));
    let n = n.min(((cabe - margem) / (largura + margem)).max(1) as usize);
    let foto = largura * 9 / 16;
    let (w, h) = (margem + (largura + margem) * n as i32, margem + titulo + foto + margem);
    let left = (meio - w / 2).min(tela.right - margem - w).max(tela.left + margem);
    let bottom = topo - margem;
    let cartoes = (0..n as i32)
        .map(|i| {
            let x = margem + (largura + margem) * i;
            let tudo = RECT { left: x, top: margem, right: x + largura, bottom: h - margem };
            let borda = u(4.);
            Cartao {
                tudo,
                foto: RECT { left: x + borda, top: margem + titulo, right: x + largura - borda, bottom: h - margem - borda },
                x: RECT { left: tudo.right - titulo, top: margem, right: tudo.right, bottom: margem + titulo },
            }
        })
        .collect();
    (RECT { left, top: bottom - h, right: left + w, bottom }, cartoes)
}

fn dentro(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// O cartão neste ponto, e se é no X dele.
fn em(cartoes: &[Cartao], x: i32, y: i32) -> Option<(usize, bool)> {
    cartoes.iter().position(|c| dentro(&c.tudo, x, y)).map(|i| (i, dentro(&cartoes[i].x, x, y)))
}

pub fn aberta() -> bool {
    ABERTA.get()
}

/// A prévia é desta barra?
pub fn da_barra(barra: usize) -> bool {
    aberta() && PREVIA.with(|p| p.try_borrow().is_ok_and(|p| p.as_ref().is_some_and(|p| p.pedido.barra == barra)))
}

/// O ícone do programa que ela mostra.
pub fn icone() -> Option<String> {
    PREVIA.with(|p| p.try_borrow().ok()?.as_ref().filter(|_| ABERTA.get()).map(|p| p.pedido.icone.clone()))
}

/// Mostra estas janelas, e fica. Sem janela nenhuma, fecha.
pub fn mostrar(pedido: Pedido) {
    abrir(pedido, true);
}

/// A lista mudou com ela aberta. Se o cursor já saiu, ela continua indo embora.
pub fn acertar(pedido: Pedido) {
    abrir(pedido, false);
}

pub fn repintar() {
    if ABERTA.get() {
        PREVIA.with(|p| {
            if let Some(p) = p.try_borrow().ok().as_ref().and_then(|p| p.as_ref()) {
                unsafe {
                    let _ = InvalidateRect(p.hwnd, None, false);
                }
            }
        });
    }
}

fn abrir(pedido: Pedido, fica: bool) {
    if pedido.janelas.is_empty() {
        return fechar();
    }
    PREVIA.with(|p| {
        let Ok(mut p) = p.try_borrow_mut() else { return };
        unsafe {
            if p.is_none() {
                let Some(hwnd) = criar() else { return };
                *p = Some(Previa { hwnd, pedido: pedido.clone(), cartoes: Vec::new(), minis: Thumbs::new(hwnd.0 as isize), marca: HWND::default(), pouso: None, sobre: None, apertou: None, arrasto: None, fonte: HFONT::default(), altura_fonte: 0 });
            }
            let p = p.as_mut().unwrap();
            if fica {
                let _ = KillTimer(p.hwnd, RELOGIO);
            }
            // No meio de um arrasto, a janela é do cursor.
            if p.arrasto.is_some() {
                return;
            }
            if ABERTA.get() && p.pedido == pedido {
                // Uma pode ter sido minimizada, ou mudado de tamanho.
                return fotos(p);
            }
            crate::barra_icones::pedir(&pedido.icone, &[pedido.altura]);
            if p.altura_fonte != pedido.altura {
                if !p.fonte.is_invalid() {
                    let _ = DeleteObject(p.fonte);
                }
                p.fonte = crate::barra_console::criar_fonte((pedido.altura as f32 * 0.27) as i32, 500);
                p.altura_fonte = pedido.altura;
            }
            p.pedido = pedido;
            p.apertou = None;
            let (r, cartoes) = arrumar(p.pedido.janelas.len(), p.pedido.meio, p.pedido.topo, p.pedido.tela, p.pedido.altura);
            p.cartoes = cartoes;
            p.sobre = p.sobre.filter(|(i, _)| *i < p.cartoes.len());
            let _ = SetWindowPos(p.hwnd, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            ABERTA.set(true);
            fotos(p);
            let _ = InvalidateRect(p.hwnd, None, false);
        }
    });
}

/// As imagens nos lugares delas. A minimizada não tem imagem: fica o ícone.
unsafe fn fotos(p: &mut Previa) {
    let lista: Vec<(isize, Rect)> = p
        .cartoes
        .iter()
        .zip(&p.pedido.janelas)
        .filter(|(c, (h, _))| c.foto.right > c.foto.left && !IsIconic(HWND(*h as *mut _)).as_bool())
        .map(|(c, (h, _))| (*h as isize, rect(c.foto.left as f32, c.foto.top as f32, (c.foto.right - c.foto.left) as f32, (c.foto.bottom - c.foto.top) as f32)))
        .collect();
    p.minis.show(&lista, p.pedido.altura as f32 / 10.);
}

/// Marca na tela o lugar onde a janela vai cair; sem lugar, a marca some.
unsafe fn marcar(p: &mut Previa) {
    let Some(l) = p.pouso else {
        if !p.marca.0.is_null() {
            let _ = ShowWindow(p.marca, SW_HIDE);
        }
        return;
    };
    if p.marca.0.is_null() {
        let Ok(instancia) = GetModuleHandleW(None) else { return };
        let nome = w!("matrix-marca-da-previa");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento_da_marca), hInstance: instancia.into(), lpszClassName: nome, ..Default::default() });
        let estilo = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let Ok(h) = CreateWindowExW(estilo, nome, w!("Onde a janela vai cair"), WS_POPUP, 0, 0, 10, 10, None, None, instancia, None) else { return };
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 96, LWA_ALPHA);
        let canto = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &canto as *const _ as *const _, std::mem::size_of_val(&canto) as u32);
        p.marca = h;
    }
    // Logo abaixo do cartão, que segue o cursor.
    let r = l.seen;
    let _ = SetWindowPos(p.marca, p.hwnd, r.x as i32, r.y as i32, r.w as i32, r.h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW);
}

unsafe extern "system" fn procedimento_da_marca(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m != WM_ERASEBKGND {
        return DefWindowProcW(h, m, wp, lp);
    }
    let mut r = RECT::default();
    let _ = GetClientRect(h, &mut r);
    let pincel = CreateSolidBrush(acento());
    FillRect(HDC(wp.0 as *mut _), &r, pincel);
    let _ = DeleteObject(pincel);
    LRESULT(1)
}

fn acento() -> COLORREF {
    if crate::temas::no_xbox() { crate::barra_console::cor(90, 209, 104) } else { crate::barra_console::cor(255, 160, 46) }
}

pub fn fechar() {
    if !ABERTA.get() {
        return;
    }
    PREVIA.with(|p| {
        let Ok(mut p) = p.try_borrow_mut() else { return };
        let Some(p) = p.as_mut() else { return };
        ABERTA.set(false);
        unsafe {
            p.minis.clear();
            p.pouso = None;
            marcar(p);
            let _ = KillTimer(p.hwnd, RELOGIO);
            let _ = ShowWindow(p.hwnd, SW_HIDE);
        }
        (p.sobre, p.apertou, p.arrasto) = (None, None, None);
    });
}

/// O cursor saiu do ícone: ela fecha, a não ser que ele venha para cá.
pub fn largar() {
    if !ABERTA.get() {
        return;
    }
    PREVIA.with(|p| {
        if let Ok(p) = p.try_borrow() {
            if let Some(p) = p.as_ref().filter(|p| p.arrasto.is_none()) {
                unsafe { SetTimer(p.hwnd, RELOGIO, FECHAR.as_millis() as u32, None) };
            }
        }
    });
}

pub fn destruir() {
    fechar();
    if let Some(p) = PREVIA.with(|p| p.borrow_mut().take()) {
        unsafe {
            if !p.fonte.is_invalid() {
                let _ = DeleteObject(p.fonte);
            }
            if !p.marca.0.is_null() {
                let _ = DestroyWindow(p.marca);
            }
            drop(p.minis);
            let _ = DestroyWindow(p.hwnd);
        }
    }
}

unsafe fn criar() -> Option<HWND> {
    let instancia = GetModuleHandleW(None).ok()?;
    let nome = w!("matrix-previa-da-barra");
    if !CLASSE.get() {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: nome, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        CLASSE.set(true);
    }
    let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, nome, w!("Janelas do programa"), WS_POPUP, 0, 0, 10, 10, None, None, instancia, None).ok()?;
    let escuro = BOOL(1);
    let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &escuro as *const _ as *const _, 4);
    let canto = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &canto as *const _ as *const _, std::mem::size_of_val(&canto) as u32);
    Some(h)
}

fn ponto(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32)
}

fn com<T>(h: HWND, f: impl FnOnce(&mut Previa) -> T) -> Option<T> {
    PREVIA.with(|p| p.try_borrow_mut().ok()?.as_mut().filter(|p| p.hwnd == h).map(f))
}

/// O que o botão que subiu faz. O direito e o arrasto agem na hora.
unsafe fn soltou(p: &mut Previa, botao: u32, x: i32, y: i32) -> Option<Acao> {
    let apertou = p.apertou.take();
    if let Some((i, _)) = p.arrasto.take() {
        let _ = ReleaseCapture();
        let alvo = p.pedido.janelas.get(i)?.0;
        if let Some(l) = p.pouso.take() {
            marcar(p);
            // Um jogo em tela cheia tem regras próprias para mudar de tela.
            if crate::monitors::rect_of_id(l.monitor).is_some_and(|m| l.seen == rect(m.left as f32, m.top as f32, (m.right - m.left) as f32, (m.bottom - m.top) as f32)) {
                crate::encaixe::levar_para(alvo, l.monitor);
            } else {
                janelas::move_to(alvo as isize, &l);
            }
        }
        return None;
    }
    let (i, no_x) = em(&p.cartoes, x, y)?;
    let alvo = p.pedido.janelas.get(i)?.0;
    match botao {
        WM_MBUTTONUP => Some(Acao::Fechar(alvo)),
        WM_RBUTTONUP => {
            crate::encaixe::adiante(alvo);
            None
        }
        // Só vale o que desceu e subiu no mesmo lugar.
        _ if apertou.map(|a| (a.0, a.1)) != Some((i, no_x)) => None,
        _ if no_x => Some(Acao::Fechar(alvo)),
        _ => Some(Acao::Trazer(alvo)),
    }
}

/// Passou da folga de um clique: o cartão sai do lugar e segue o cursor, sozinho.
unsafe fn arrastar(p: &mut Previa, x: i32, y: i32) {
    if p.arrasto.is_none() {
        let Some((i, false, de)) = p.apertou else { return };
        let folga = GetSystemMetrics(SM_CXDRAG).max(4) * 2;
        if (x - de.x).abs() < folga && (y - de.y).abs() < folga {
            return;
        }
        let c = p.cartoes[i];
        let margem = c.tudo.top;
        p.arrasto = Some((i, POINT { x: de.x - c.tudo.left + margem, y: de.y }));
        SetCapture(p.hwnd);
        let anda = |r: RECT| RECT { left: r.left - c.tudo.left + margem, right: r.right - c.tudo.left + margem, ..r };
        for (k, c) in p.cartoes.iter_mut().enumerate() {
            *c = if k == i { Cartao { tudo: anda(c.tudo), foto: anda(c.foto), x: anda(c.x) } } else { Cartao { tudo: RECT::default(), foto: RECT::default(), x: RECT::default() } };
        }
        fotos(p);
        let c = p.cartoes[i].tudo;
        let _ = SetWindowPos(p.hwnd, None, 0, 0, c.right - c.left + margem * 2, c.bottom + margem, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = InvalidateRect(p.hwnd, None, false);
    }
    if let Some((i, segura)) = p.arrasto {
        let mut c = POINT::default();
        if GetCursorPos(&mut c).is_ok() {
            // De volta em cima da barra, desiste.
            let volta = dentro(&RECT { top: p.pedido.topo, bottom: p.pedido.topo + p.pedido.altura, ..p.pedido.tela }, c.x, c.y);
            let pouso = p.pedido.janelas.get(i).filter(|_| !volta).and_then(|j| janelas::landing(j.0 as isize, c.x, c.y));
            if p.pouso != pouso {
                p.pouso = pouso;
                marcar(p);
            }
            let _ = SetWindowPos(p.hwnd, None, c.x - segura.x, c.y - segura.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            let (x, y) = ponto(lp);
            com(h, |p| {
                let _ = KillTimer(h, RELOGIO);
                if wp.0 & 1 != 0 {
                    arrastar(p, x, y);
                }
                let sobre = if p.arrasto.is_some() { p.sobre } else { em(&p.cartoes, x, y) };
                if p.sobre != sobre {
                    p.sobre = sobre;
                    let _ = InvalidateRect(h, None, false);
                }
                let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut aviso);
            });
        }
        SAIU => {
            com(h, |p| {
                p.sobre = None;
                let _ = InvalidateRect(h, None, false);
            });
            largar();
        }
        WM_TIMER if wp.0 == RELOGIO => {
            let _ = KillTimer(h, RELOGIO);
            fechar();
        }
        WM_LBUTTONDOWN => {
            let (x, y) = ponto(lp);
            com(h, |p| p.apertou = em(&p.cartoes, x, y).map(|(i, no_x)| (i, no_x, POINT { x, y })));
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let (x, y) = ponto(lp);
            let (acao, arrastou) = com(h, |p| {
                let arrastou = p.arrasto.is_some();
                (soltou(p, m, x, y), arrastou)
            })
            .unwrap_or_default();
            // Fechar uma de várias deixa as outras à vista.
            if arrastou || matches!(acao, Some(Acao::Trazer(_))) {
                fechar();
            }
            if let Some(a) = acao {
                crate::barra_console::pedir_acao(a);
            }
        }
        // O arrasto interrompido (Esc, outra janela na frente): nada se move.
        WM_CAPTURECHANGED => {
            if com(h, |p| p.arrasto.is_some()).unwrap_or(false) {
                fechar();
            }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            com(h, |p| pintar(dc, p));
            let _ = EndPaint(h, &ps);
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

unsafe fn pintar(dc: HDC, p: &Previa) {
    use crate::barra_console::{caixa, cor, texto};
    let mut r = RECT::default();
    if GetClientRect(p.hwnd, &mut r).is_err() || r.right <= 0 || r.bottom <= 0 {
        return;
    }
    let xbox = crate::temas::no_xbox();
    let tom = |casa: COLORREF, console: COLORREF| if xbox { console } else { casa };
    let mem = CreateCompatibleDC(dc);
    let bmp = CreateCompatibleBitmap(dc, r.right, r.bottom);
    let antes = SelectObject(mem, bmp);
    let fundo = CreateSolidBrush(tom(cor(24, 22, 21), cor(30, 30, 30)));
    FillRect(mem, &r, fundo);
    let _ = DeleteObject(fundo);
    SetBkMode(mem, TRANSPARENT);
    let caneta = SelectObject(mem, GetStockObject(NULL_PEN));
    let fonte = SelectObject(mem, p.fonte);
    let claro = tom(cor(246, 243, 238), cor(255, 255, 255));
    let laranja = acento();
    let raio = p.pedido.altura / 6;
    for (i, (c, (h, titulo))) in p.cartoes.iter().zip(&p.pedido.janelas).enumerate() {
        if c.tudo.right <= c.tudo.left {
            continue;
        }
        let sobre = p.sobre.filter(|s| s.0 == i);
        let escolhida = p.pedido.escolhida == Some(*h);
        if escolhida {
            let g = (p.pedido.altura / 24).max(2);
            caixa(mem, RECT { left: c.tudo.left - g, top: c.tudo.top - g, right: c.tudo.right + g, bottom: c.tudo.bottom + g }, raio + g, laranja);
        }
        let f = if sobre.is_some() || escolhida { tom(cor(66, 62, 57), cor(74, 74, 74)) } else { tom(cor(38, 35, 33), cor(46, 46, 46)) };
        caixa(mem, c.tudo, raio, f);
        let folga = p.pedido.altura / 6;
        let mut t = RECT { left: c.tudo.left + folga, top: c.x.top, right: c.tudo.right - folga, bottom: c.x.bottom };
        if let Some((_, no_x)) = sobre {
            t.right = c.x.left;
            if no_x {
                caixa(mem, c.x, raio, cor(196, 43, 28));
            }
            // O X em duas linhas, que nenhuma fonte precisa ter.
            let traco = CreatePen(PS_SOLID, (p.pedido.altura / 32).max(1), claro);
            let velha = SelectObject(mem, traco);
            let (cx, cy, d) = ((c.x.left + c.x.right) / 2, (c.x.top + c.x.bottom) / 2, (c.x.bottom - c.x.top) / 6);
            for (a, b) in [((-d, -d), (d + 1, d + 1)), ((-d, d), (d + 1, -d - 1))] {
                let _ = MoveToEx(mem, cx + a.0, cy + a.1, None);
                let _ = LineTo(mem, cx + b.0, cy + b.1);
            }
            SelectObject(mem, velha);
            let _ = DeleteObject(traco);
        }
        texto(mem, titulo, t, claro, DT_LEFT);
        if IsIconic(HWND(*h as *mut _)).as_bool() {
            let lado = p.pedido.altura;
            crate::barra_console::desenhar_icone(mem, &p.pedido.icone, (c.foto.left + c.foto.right - lado) / 2, (c.foto.top + c.foto.bottom - lado) / 2, lado);
        }
    }
    SelectObject(mem, fonte);
    SelectObject(mem, caneta);
    let _ = BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
    SelectObject(mem, antes);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(mem);
}

#[cfg(test)]
mod tests {
    use super::*;
    const TELA: RECT = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };

    #[test]
    fn a_previa_fica_em_cima_do_icone_e_dentro_da_tela() {
        let (r, c) = arrumar(2, 2880, 1032, TELA, 48);
        assert_eq!(c.len(), 2);
        assert!((r.left + r.right) / 2 - 2880 <= 1 && r.bottom < 1032);
        assert!(c[0].tudo.right < c[1].tudo.left, "sem sobrepor");
        for meio in [1920, 3840] {
            let (r, _) = arrumar(3, meio, 1032, TELA, 48);
            assert!(r.left >= TELA.left && r.right <= TELA.right, "{r:?}");
        }
        for (n, altura) in [(1, 48), (7, 48), (12, 48), (40, 48), (30, 96)] {
            let (r, c) = arrumar(n, 2880, 1032, TELA, altura);
            assert!(!c.is_empty() && r.left >= TELA.left && r.right <= TELA.right, "{n}: {r:?}");
            assert!(c.iter().all(|c| c.tudo.right <= r.right - r.left && c.foto.bottom < c.tudo.bottom && c.foto.right > c.foto.left));
        }
        assert_eq!(arrumar(7, 2880, 1032, TELA, 48).1.len(), 7, "encolhe antes de esconder");
    }

    #[test]
    fn o_ponto_acha_o_cartao_e_o_x() {
        let (_, c) = arrumar(2, 2880, 1032, TELA, 48);
        assert_eq!(em(&c, c[1].tudo.left + 2, c[1].tudo.top + 2), Some((1, false)));
        assert_eq!(em(&c, c[0].x.left + 1, c[0].x.top + 1), Some((0, true)));
        assert_eq!(em(&c, 0, 0), None);
    }

    /// As mensagens do mouse na janela de verdade, escondida: nada aparece na tela.
    #[test]
    fn o_clique_vale_onde_desceu_e_subiu() {
        unsafe {
            let h = criar().expect("janela");
            let pedido = Pedido { barra: 1, meio: 2880, topo: 1032, tela: TELA, altura: 48, icone: String::new(), janelas: vec![(0x7ff0_0001, "a".into()), (0x7ff0_0002, "b".into())], escolhida: None };
            let (_, cartoes) = arrumar(2, 2880, 1032, TELA, 48);
            let c = cartoes.clone();
            PREVIA.with(|p| *p.borrow_mut() = Some(Previa { hwnd: h, pedido, cartoes, minis: Thumbs::new(h.0 as isize), marca: HWND::default(), pouso: None, sobre: None, apertou: None, arrasto: None, fonte: HFONT::default(), altura_fonte: 0 }));
            let mandar = |m: u32, x: i32, y: i32| { SendMessageW(h, m, WPARAM(0), LPARAM((x | y << 16) as isize)); };
            let tomar = || crate::barra_console::cliques().pop();
            let no = |r: &RECT| (r.left + 3, r.top + 3);
            let (x, y) = no(&c[1].foto);
            mandar(WM_LBUTTONDOWN, x, y);
            mandar(WM_LBUTTONUP, x, y);
            assert_eq!(tomar(), Some(Acao::Trazer(0x7ff0_0002)));
            let (fx, fy) = no(&c[0].x);
            mandar(WM_LBUTTONDOWN, x, y);
            mandar(WM_LBUTTONUP, fx, fy);
            assert_eq!(tomar(), None, "desceu num e subiu no outro");
            mandar(WM_LBUTTONDOWN, fx, fy);
            mandar(WM_LBUTTONUP, fx, fy);
            assert_eq!(tomar(), Some(Acao::Fechar(0x7ff0_0001)));
            mandar(WM_MBUTTONUP, x, y);
            assert_eq!(tomar(), Some(Acao::Fechar(0x7ff0_0002)));
            destruir();
        }
    }

    /// A prévia de verdade, com as janelas abertas nesta máquina, FORA da área de todas as telas:
    /// nada aparece. O retrato é o que o Windows compôs. `-- --ignored foto_da_previa --nocapture`.
    #[test]
    #[ignore = "lê as janelas abertas de quem usa a máquina"]
    fn foto_da_previa() {
        #[link(name = "user32")]
        extern "system" {
            fn PrintWindow(h: HWND, dc: HDC, como: u32) -> BOOL;
        }
        unsafe {
            let janelas: Vec<(usize, String)> = crate::alternar::listar_barra().into_iter().filter(|j| !IsIconic(HWND(j.hwnd as *mut _)).as_bool()).take(3).map(|j| (j.hwnd, j.titulo)).collect();
            let tela = RECT { left: -32000, top: -32000, right: -30080, bottom: -30920 };
            let escolhida = janelas.get(1).map(|j| j.0);
            std::thread::spawn(|| { crate::covers::init_com(); crate::smooth::miniaturas::warm(); }).join().unwrap();
            let t = std::time::Instant::now();
            mostrar(Pedido { barra: 1, meio: -31040, topo: -30968, tela, altura: 48, icone: String::new(), janelas: janelas.clone(), escolhida });
            eprintln!("abrir pela primeira vez: {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
            for vez in 0..3 {
                fechar();
                let t = std::time::Instant::now();
                mostrar(Pedido { barra: 1, meio: -31040, topo: -30968, tela, altura: 48, icone: String::new(), janelas: janelas.clone(), escolhida });
                eprintln!("abrir de novo ({vez}): {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
            }
            let ate = std::time::Instant::now() + Duration::from_millis(1200);
            while std::time::Instant::now() < ate {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); }
                std::thread::sleep(Duration::from_millis(10));
            }
            let h = PREVIA.with(|p| p.borrow().as_ref().unwrap().hwnd);
            let mut r = RECT::default();
            GetWindowRect(h, &mut r).unwrap();
            let (w, a) = (r.right - r.left, r.bottom - r.top);
            let dc = GetDC(None);
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, w, a);
            SelectObject(mem, bmp);
            let ok = PrintWindow(h, mem, 2).as_bool();
            let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: a, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut px = vec![0u8; (w * a * 4) as usize];
            GetDIBits(mem, bmp, 0, a as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
            // Fora das telas o Windows não pede o desenho do cartão: ele é feito aqui, e as imagens entram nele.
            let cru = std::mem::take(&mut px);
            let fotos: Vec<RECT> = PREVIA.with(|p| {
                let p = p.borrow();
                pintar(mem, p.as_ref().unwrap());
                p.as_ref().unwrap().cartoes.iter().map(|c| c.foto).collect()
            });
            px = vec![0u8; cru.len()];
            GetDIBits(mem, bmp, 0, a as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
            for y in 0..a {
                for x in 0..w {
                    let o = (((a - 1 - y) * w + x) * 4) as usize;
                    if fotos.iter().any(|f| dentro(f, x, y)) && cru[o..o + 3] != [0, 0, 0] { px[o..o + 4].copy_from_slice(&cru[o..o + 4]); }
                }
            }
            let mut arq = b"BM".to_vec();
            for v in [54 + px.len() as u32, 0, 54, 40, w as u32, a as u32, 1 | 32 << 16, 0, px.len() as u32, 0, 0, 0, 0] { arq.extend(v.to_le_bytes()); }
            arq.extend(px);
            std::fs::write(r"E:\vtmp\previa.bmp", arq).unwrap();
            eprintln!("retrato {ok}: {w}x{a}, {} janelas", janelas.len());
            destruir();
        }
    }
}
