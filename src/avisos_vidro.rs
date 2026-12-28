//! O VIDRO PEQUENO EM CIMA DA BARRA: o nome do ícone de perto do relógio em que o cursor parou, e o cartão
//! de um aviso que chegou (`avisos_de_fora`). Nenhum dos dois toma a frente: quem está digitando continua.
//!
//! O CARTÃO é um por vez, os outros esperam, e com o cursor nele o tempo para. Clicar abre, o X dispensa, o
//! botão direito só o tira da tela (fica na lista). Fora da tela, nada disto existe: a janela e os desenhos
//! são soltos.
use crate::avisos_de_fora::{self, DeFora, Origem};
use crate::bandeja_dados::Imagem;
use crate::barra_console::Ancora;
use crate::barra_vidro::{compositor, do_icone, escrever, escrever_assim, largura, movimento, Fontes, ALTURA};
use crate::smooth::cores::Color;
use crate::smooth::gfx::Layer;
use crate::smooth::pincel::Painter;
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;
use windows::core::*;
use windows::Foundation::Numerics::Vector3;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const SAIU: u32 = 0x02A3;
const RELOGIO_DO_FIM: usize = 0x5681;
const RELOGIO_DO_CARTAO: usize = 0x5682;
/// Quanto um cartão fica.
const FICA: Duration = Duration::from_secs(6);
/// Mais que isto esperando, só na lista.
const FILA: usize = 5;

/// As medidas, nas unidades da barra.
const BORDA: f32 = 36.;
const LARGURA: f32 = 380.;
const ALTO: f32 = 92.;
const DICA_MAIOR: f32 = 360.;
const LINHA_DA_DICA: f32 = 18.;
const LINHAS_DA_DICA: usize = 4;

/// Uma janela de vidro com uma folha pintada.
pub struct Placa {
    pub hwnd: HWND,
    _alvo: DesktopWindowTarget,
    pub vidro: Glass,
    pub folha: Layer,
    pub fontes: Fontes,
    pub k: f32,
}

impl Placa {
    /// `quer`: o tamanho da janela, com a sombra em volta. `clica`: ela ouve o mouse.
    unsafe fn nova(a: &Ancora, quer: (i32, i32), clica: bool) -> Result<Placa> {
        let gfx = compositor().ok_or(Error::from(E_FAIL))?;
        let instancia = GetModuleHandleW(None)?;
        let classe = if clica { w!("matrix-cartao") } else { w!("matrix-dica") };
        // A segunda vez falha, e não faz falta.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(if clica { do_cartao } else { da_dica }), hInstance: instancia.into(), lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let ex = if clica { ex } else { ex | WS_EX_TRANSPARENT | WS_EX_LAYERED };
        let hwnd = CreateWindowExW(ex, classe, w!("Aviso do Matrix"), WS_POPUP, 0, 0, quer.0, quer.1, None, None, instancia, None)?;
        let feito = (|| {
            if !clica {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            }
            crate::iniciar::enfeitar(hwnd);
            let c = &gfx.compositor;
            let alvo = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
            let raiz = c.CreateContainerVisual()?;
            alvo.SetRoot(&raiz)?;
            let k = (a.faixa.bottom - a.faixa.top) as f32 / ALTURA;
            let vidro = Glass::new(&gfx, (quer.0 as f32, quer.1 as f32))?;
            let v = a.cores.vidro;
            let paleta = Palette { tint: (v.tint.0.alpha(0.55), v.tint.1.alpha(0.72)), ..v };
            vidro.style(&GlassStyle::new(&gfx, if a.fechado { Backdrop::Solid } else { Backdrop::Live }, k, 0.7)?, &paleta)?;
            vidro.set_anchor(0.5, 1.)?;
            raiz.Children()?.InsertAtTop(&vidro.root)?;
            let folha = gfx.layer()?;
            vidro.content.Children()?.InsertAtTop(&folha.visual)?;
            Ok((alvo, vidro, folha, k))
        })();
        let (_alvo, vidro, folha, k) = feito.inspect_err(|_: &Error| {
            let _ = DestroyWindow(hwnd);
        })?;
        let mut fontes = Fontes::default();
        fontes.acertar(a.faixa.bottom - a.faixa.top);
        Ok(Placa { hwnd, _alvo, vidro, folha, fontes, k })
    }

    #[cfg(test)]
    pub fn raiz(&self) -> windows::UI::Composition::Visual {
        self._alvo.Root().unwrap()
    }

    /// Some aos poucos; a janela é destruída quando o relógio dela tocar.
    fn sair(&self) {
        let t = movimento().popover();
        let _ = self.vidro.pop_out(t);
        unsafe { SetTimer(self.hwnd, RELOGIO_DO_FIM, t.as_millis() as u32 + 20, None) };
    }
}

impl Drop for Placa {
    fn drop(&mut self) {
        unsafe { self.fontes.soltar() };
    }
}

/// Fora de qualquer empréstimo: o Windows chama a janela ao destruí-la.
fn destruir_placa(p: Option<Placa>) {
    if let Some(p) = p {
        let h = p.hwnd;
        drop(p);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

pub fn letra(p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color, meio: bool) {
    if let Some(b) = escrever(f, s, r.w as i32, r.h as i32, cor, meio) {
        p.image_at(&b, r.x.round(), r.y.round());
    }
}

/// A chave do ícone de um aviso do Windows, em `barra_icones`.
fn chave_do_app(a: &DeFora) -> Option<String> {
    match &a.origem {
        Origem::Windows { app, .. } if !app.is_empty() => Some(crate::barra_icones::do_app(app)),
        _ => None,
    }
}

/// O ícone de quem avisou; sem ele, o sino do Windows.
pub fn icone(p: &Painter, a: &DeFora, r: Rect, sinal: HFONT, cor: Color) {
    if let Some(Imagem { w, h, bgra }) = a.imagem.as_deref() {
        return p.points_fit((*w, *h, bgra), r, 1.);
    }
    if let Some(b) = chave_do_app(a).and_then(|c| crate::barra_icones::pegar(&c, r.w as i32)).and_then(|b| do_icone(b.0 as isize)) {
        return p.image_fit(&b, r, 1.);
    }
    letra(p, sinal, "\u{EA8F}", r, cor, true);
}

pub fn pedir_icone(a: &DeFora, lado: f32) {
    if let Some(c) = chave_do_app(a) {
        crate::barra_icones::pedir(&c, &[lado as i32]);
    }
}

pub fn hora(minuto: u16) -> String {
    format!("{:02}:{:02}", minuto / 60, minuto % 60)
}

/* ---------------- o nome do ícone ---------------- */

struct Dica {
    placa: Placa,
    texto: String,
    x: i32,
    saindo: bool,
}

thread_local! {
    static DICA: RefCell<Option<Dica>> = const { RefCell::new(None) };
    static CARTAO: RefCell<Option<Cartao>> = const { RefCell::new(None) };
    static ESPERAM: RefCell<VecDeque<DeFora>> = const { RefCell::new(VecDeque::new()) };
}

/// As linhas do nome, como o programa as mandou.
fn linhas_da_dica(s: &str) -> Vec<&str> {
    s.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).take(LINHAS_DA_DICA).collect()
}

/// Mostra `texto` acima da barra, com o meio em `x` (da tela).
pub fn dica(texto: &str, x: i32, a: &Ancora) {
    let linhas = linhas_da_dica(texto);
    if linhas.is_empty() {
        return largar_dica();
    }
    let igual = DICA.with(|d| d.borrow().as_ref().is_some_and(|d| !d.saindo && d.texto == texto && d.x == x));
    if igual {
        return;
    }
    let k = (a.faixa.bottom - a.faixa.top) as f32 / ALTURA;
    let u = |v: f32| (v * k).round();
    let (b, maior) = (u(BORDA), (u(DICA_MAIOR), u(LINHA_DA_DICA) * LINHAS_DA_DICA as f32 + u(14.)));
    let janela = ((maior.0 + b * 2.) as i32, (maior.1 + b * 2.) as i32);
    // De outro tamanho de barra (outra tela), a de antes não serve.
    destruir_placa(DICA.with(|d| d.borrow_mut().take_if(|d| d.placa.k != k)).map(|d| d.placa));
    let feito = DICA.with(|d| -> Result<()> {
        let mut d = d.borrow_mut();
        if d.is_none() {
            *d = Some(Dica { placa: unsafe { Placa::nova(a, janela, false)? }, texto: String::new(), x: 0, saindo: true });
        }
        let d = d.as_mut().unwrap();
        (d.texto, d.x) = (texto.into(), x);
        let nascendo = std::mem::replace(&mut d.saindo, false);
        let (p, f) = (&d.placa, d.placa.fontes.pequena);
        let w = (linhas.iter().map(|l| largura(f, l)).max().unwrap_or(0) as f32 + 1. + u(12.) * 2.).min(maior.0);
        let alto = u(LINHA_DA_DICA) * linhas.len() as f32 + u(14.);
        let folga = u(10.);
        // A janela tem a dica encostada embaixo e no meio.
        let esquerda = (x - (w / 2.) as i32).min(a.tudo.right - folga as i32 - w as i32).max(a.tudo.left + folga as i32);
        let na_janela = rect(((janela.0 as f32 - w) / 2.).round(), janela.1 as f32 - b - alto, w, alto);
        p.folha.visual.SetOffset(Vector3 { X: na_janela.x, Y: na_janela.y, Z: 0. })?;
        p.folha.paint(w, alto, 1., |t| {
            for (i, l) in linhas.iter().enumerate() {
                letra(t, f, l, rect(u(12.), u(7.) + u(LINHA_DA_DICA) * i as f32, w - u(12.) * 2., u(LINHA_DA_DICA)), a.cores.texto, linhas.len() == 1);
            }
        })?;
        p.vidro.move_to(Shape { rect: na_janela, radius: u(12.) }, None)?;
        unsafe {
            let _ = KillTimer(p.hwnd, RELOGIO_DO_FIM);
            let y = a.faixa.top - folga as i32 - (na_janela.bottom()) as i32;
            let _ = SetWindowPos(p.hwnd, HWND_TOPMOST, esquerda - na_janela.x as i32, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        if nascendo { p.vidro.pop_in((na_janela.cx(), na_janela.bottom()), movimento().popover()) } else { p.vidro.show() }
    });
    if let Err(e) = feito {
        eprintln!("avisos: a dica não montou ({e})");
        destruir_placa(DICA.with(|d| d.borrow_mut().take()).map(|d| d.placa));
    }
}

pub fn largar_dica() {
    DICA.with(|d| {
        if let Some(d) = d.borrow_mut().as_mut().filter(|d| !d.saindo) {
            d.saindo = true;
            d.placa.sair();
        }
    });
}

unsafe extern "system" fn da_dica(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER if wp.0 == RELOGIO_DO_FIM => {
            let _ = KillTimer(h, RELOGIO_DO_FIM);
            destruir_placa(DICA.with(|d| d.try_borrow_mut().ok()?.take_if(|d| d.saindo && d.placa.hwnd == h)).map(|d| d.placa));
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

/* ---------------- o cartão ---------------- */

struct Cartao {
    placa: Placa,
    aviso: DeFora,
    ancora: Ancora,
    lugar: Rect,
    /// O cursor está nele, e se é no X.
    sobre: Option<bool>,
    apertou: Option<bool>,
    saindo: bool,
}

#[cfg(test)]
thread_local!(pub static ANCORA: RefCell<Option<Ancora>> = const { RefCell::new(None) });

fn ancora() -> Option<Ancora> {
    #[cfg(test)]
    if let Some(a) = ANCORA.with(|a| a.borrow().clone()) {
        return Some(a);
    }
    crate::barra_console::ancora_do_console()
}

/// Um aviso chegou. Sem a barra à vista não há de onde ele nascer, e ele fica só na lista.
pub fn cartao(a: DeFora) {
    let cabe = ancora().is_some() && ESPERAM.with(|e| e.borrow().len()) < FILA;
    if !cabe {
        return avisos_de_fora::acabou(&a);
    }
    ESPERAM.with(|e| e.borrow_mut().push_back(a));
    proximo();
}

/// Se não há nenhum na tela, o próximo da fila.
fn proximo() {
    if CARTAO.with(|c| c.borrow().is_some()) {
        return;
    }
    let Some(a) = ESPERAM.with(|e| e.borrow_mut().pop_front()) else { return };
    let montado = ancora().ok_or(Error::from(E_FAIL)).and_then(|n| unsafe { montar(a.clone(), n) });
    match montado {
        Ok(c) => {
            CARTAO.with(|v| *v.borrow_mut() = Some(c));
            avisos_de_fora::apareceu(&a);
        }
        Err(e) => {
            eprintln!("avisos: o cartão não montou ({e})");
            avisos_de_fora::acabou(&a);
        }
    }
}

unsafe fn montar(aviso: DeFora, ancora: Ancora) -> Result<Cartao> {
    let k = (ancora.faixa.bottom - ancora.faixa.top) as f32 / ALTURA;
    let u = |v: f32| (v * k).round();
    let (b, folga) = (u(BORDA), u(12.) as i32);
    let quer = ((u(LARGURA) + b * 2.) as i32, (u(ALTO) + b * 2.) as i32);
    let placa = Placa::nova(&ancora, quer, true)?;
    let lugar = rect(b, b, u(LARGURA), u(ALTO));
    let c = Cartao { placa, aviso, ancora, lugar, sobre: None, apertou: None, saindo: false };
    pedir_icone(&c.aviso, u(28.));
    let montado = c.pintar().and_then(|_| {
        c.placa.vidro.move_to(Shape { rect: lugar, radius: u(20.) }, None)?;
        let h = c.placa.hwnd;
        let _ = SetWindowPos(h, HWND_TOPMOST, c.ancora.tudo.right - folga - lugar.right() as i32, c.ancora.faixa.top - folga - lugar.bottom() as i32, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        SetTimer(h, RELOGIO_DO_CARTAO, FICA.as_millis() as u32, None);
        c.placa.vidro.pop_in((lugar.right() - u(40.), lugar.bottom()), movimento().popover())
    });
    match montado {
        Ok(()) => Ok(c),
        Err(e) => {
            destruir_placa(Some(c.placa));
            Err(e)
        }
    }
}

impl Cartao {
    fn x(&self) -> Rect {
        let lado = (34. * self.placa.k).round();
        rect(self.lugar.right() - lado, self.lugar.y, lado, lado)
    }

    /// Está nele, e se é no X.
    fn em(&self, l: LPARAM) -> Option<bool> {
        let p = ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32);
        let dentro = |r: Rect| p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom();
        dentro(self.lugar).then(|| dentro(self.x()))
    }

    fn pintar(&self) -> Result<()> {
        let (p, a, l, cores) = (&self.placa, &self.aviso, self.lugar, self.ancora.cores);
        let u = |v: f32| (v * p.k).round();
        p.folha.visual.SetOffset(Vector3 { X: l.x, Y: l.y, Z: 0. })?;
        p.folha.paint(l.w, l.h, 1., |t| {
            icone(t, a, rect(u(16.), u(16.), u(28.), u(28.)), p.fontes.sinal_maior, cores.acento);
            let (x, w) = (u(58.), l.w - u(58.) - u(16.));
            let de = if a.de.is_empty() { hora(a.minuto) } else { format!("{} · {}", a.de, hora(a.minuto)) };
            letra(t, p.fontes.pequena, &de, rect(x, u(9.), w - u(22.), u(18.)), cores.texto.alpha(0.65), false);
            letra(t, p.fontes.normal, &a.titulo, rect(x, u(27.), w, u(22.)), cores.texto, false);
            // Duas linhas, com reticências no que não couber.
            if let Some(b) = escrever_assim(p.fontes.pequena, &a.texto, w as i32, u(34.) as i32, cores.texto.alpha(0.85), DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL) {
                t.image_at(&b, x, u(50.));
            }
            if self.sobre == Some(true) {
                let x = self.x();
                t.fill(rect(x.x - l.x, x.y - l.y, x.w, x.h).inset(u(6.), u(6.)), u(8.), Color::WHITE.alpha(0.16));
            }
            // O X do Windows (ChromeClose).
            letra(t, p.fontes.sinal, "\u{E8BB}", rect(l.w - u(34.), 0., u(34.), u(34.)), cores.fraco, true);
        })
    }
}

/// Tira o cartão da tela. `true`: havia um.
fn tirar() -> Option<DeFora> {
    CARTAO.with(|c| {
        let mut c = c.borrow_mut();
        let c = c.as_mut().filter(|c| !c.saindo)?;
        c.saindo = true;
        unsafe {
            let _ = KillTimer(c.placa.hwnd, RELOGIO_DO_CARTAO);
        }
        c.placa.sair();
        Some(c.aviso.clone())
    })
}

/// O programa retirou o balão deste ícone: o cartão dele não tem mais o que dizer.
pub fn calar(icone: u32) {
    ESPERAM.with(|e| e.borrow_mut().retain(|a| a.origem != Origem::Balao(icone)));
    if CARTAO.with(|c| c.borrow().as_ref().is_some_and(|c| c.aviso.origem == Origem::Balao(icone))) {
        tirar();
    }
}

/// Um jogo abriu, a lista abriu, ou a opção foi desligada.
pub fn largar_cartoes() {
    let fila = ESPERAM.with(|e| std::mem::take(&mut *e.borrow_mut()));
    tirar().into_iter().chain(fila).for_each(|a| avisos_de_fora::acabou(&a));
}

pub fn destruir() {
    ESPERAM.with(|e| e.borrow_mut().clear());
    destruir_placa(DICA.with(|d| d.borrow_mut().take()).map(|d| d.placa));
    destruir_placa(CARTAO.with(|c| c.borrow_mut().take()).map(|c| c.placa));
}

unsafe extern "system" fn do_cartao(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let com = |f: &mut dyn FnMut(&mut Cartao)| {
        CARTAO.with(|c| {
            if let Some(c) = c.try_borrow_mut().ok().as_mut().and_then(|c| c.as_mut()).filter(|c| c.placa.hwnd == h && !c.saindo) {
                f(c);
            }
        })
    };
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            com(&mut |c| {
                let em = c.em(lp);
                if std::mem::replace(&mut c.sobre, em) != em {
                    let _ = c.pintar();
                }
                if em.is_some() {
                    let _ = KillTimer(h, RELOGIO_DO_CARTAO);
                }
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            });
            return LRESULT(0);
        }
        SAIU => {
            com(&mut |c| {
                c.sobre = None;
                let _ = c.pintar();
                SetTimer(h, RELOGIO_DO_CARTAO, FICA.as_millis() as u32 / 2, None);
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            com(&mut |c| c.apertou = c.em(lp));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let mut clique = None;
            com(&mut |c| {
                // Só vale o que desceu e subiu no mesmo lugar.
                let em = c.em(lp);
                clique = em.filter(|_| c.apertou.take() == em).map(|x| (x, c.ancora.tela));
            });
            if let Some((no_x, tela)) = clique {
                if let Some(a) = tirar() {
                    if no_x {
                        avisos_de_fora::acabou(&a);
                        avisos_de_fora::dispensar(a.id);
                    } else {
                        avisos_de_fora::abrir(a.id, tela).into_iter().for_each(crate::barra_console::pedir_acao);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            tirar().iter().for_each(avisos_de_fora::acabou);
            return LRESULT(0);
        }
        WM_TIMER => {
            let _ = KillTimer(h, wp.0);
            match wp.0 {
                RELOGIO_DO_CARTAO => tirar().iter().for_each(avisos_de_fora::acabou),
                RELOGIO_DO_FIM => {
                    destruir_placa(CARTAO.with(|c| c.try_borrow_mut().ok()?.take_if(|c| c.saindo && c.placa.hwnd == h)).map(|c| c.placa));
                    proximo();
                }
                _ => {}
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

#[cfg(test)]
pub fn do_cartao_na_tela<T>(f: impl FnOnce(&Placa, bool) -> T) -> Option<T> {
    CARTAO.with(|c| c.borrow().as_ref().map(|c| f(&c.placa, c.saindo)))
}
#[cfg(test)]
pub fn da_dica_na_tela<T>(f: impl FnOnce(&Placa, bool) -> T) -> Option<T> {
    DICA.with(|c| c.borrow().as_ref().map(|c| f(&c.placa, c.saindo)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_nome_de_varias_linhas() {
        assert_eq!(linhas_da_dica("Rede\r\n\r\n  Conectado \n3\n4\n5"), ["Rede", "Conectado", "3", "4"]);
        assert!(linhas_da_dica(" \n ").is_empty());
        assert_eq!((hora(65), hora(0)), ("01:05".into(), "00:00".into()));
    }
}
