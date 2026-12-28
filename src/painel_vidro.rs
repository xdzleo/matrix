//! A CASCA DOS PAINÉIS DE VIDRO que nascem da barra: a janela, o vidro, a folha em que se escreve e os dois
//! destaques (o do mouse e o do controle). Cada painel diz só o tamanho dele, o que pinta e o que faz
//! (`rapido`, `calendario`).
use crate::barra_console::Ancora;
use crate::barra_vidro::{compositor, escrever, movimento, Fontes, Gota, ALTURA};
use crate::smooth::cores::Color;
use crate::smooth::gfx::Layer;
use crate::smooth::pincel::Painter;
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use windows::core::*;
use windows::Foundation::Numerics::Vector3;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const RAIO: f32 = 24.;
/// O espaço da sombra em volta do vidro, que também é da janela.
const BORDA: f32 = 40.;
/// Quanto o compositor leva para soltar as folhas, depois de largar o que se mexia.
const DESCANSO_MS: u32 = 300;

/// O que muda de um painel para o outro. As medidas, nas unidades da barra.
pub struct Planta {
    pub largura: f32,
    /// A maior altura que ele chega a ter.
    pub altura: f32,
    pub classe: PCWSTR,
    pub titulo: PCWSTR,
    pub ouvir: WNDPROC,
}

pub struct Casca {
    pub hwnd: HWND,
    _alvo: DesktopWindowTarget,
    #[cfg_attr(not(test), allow(dead_code))]
    pub raiz: ContainerVisual,
    vidro: Glass,
    pub folha: Layer,
    gota: Gota,
    anel: Gota,
    pub fontes: Fontes,
    pub ancora: Ancora,
    pub k: f32,
    /// Onde a janela está.
    pub janela: RECT,
    largura: f32,
}

impl Casca {
    pub unsafe fn nova(ancora: Ancora, planta: &Planta) -> Result<Casca> {
        let gfx = compositor().ok_or(Error::from(E_FAIL))?;
        let k = (ancora.faixa.bottom - ancora.faixa.top) as f32 / ALTURA;
        let b = (BORDA * k).round() as i32;
        let (w, h) = ((planta.largura * k).round() as i32, (planta.altura * k).round() as i32);
        let folga = (10. * k).round() as i32;
        let esquerda = ancora.tudo.left + folga;
        let x = (ancora.botao - w / 2).clamp(esquerda, (ancora.tudo.right - folga - w).max(esquerda));
        let baixo = ancora.faixa.top - folga;
        let janela = RECT { left: x - b, top: baixo - h - b, right: x + w + b, bottom: baixo + b };
        let hwnd = criar(janela, planta)?;
        let feito = (|| {
            let c = &gfx.compositor;
            let alvo = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
            let raiz = c.CreateContainerVisual()?;
            alvo.SetRoot(&raiz)?;
            let area = ((janela.right - janela.left) as f32, (janela.bottom - janela.top) as f32);
            let vidro = Glass::new(&gfx, area)?;
            let v = ancora.cores.vidro;
            let paleta = Palette { tint: (v.tint.0.alpha(0.5), v.tint.1.alpha(0.66)), ..v };
            vidro.style(&GlassStyle::new(&gfx, if ancora.fechado { Backdrop::Solid } else { Backdrop::Live }, k, 0.8)?, &paleta)?;
            vidro.set_anchor(0.5, 1.)?;
            raiz.Children()?.InsertAtTop(&vidro.root)?;
            let filhos = vidro.content.Children()?;
            let branco = Color::WHITE;
            let gota = Gota::nova(&gfx, area, 12. * k, branco.alpha(0.1), branco.alpha(0.26), 1.)?;
            let a = ancora.cores.acento;
            let anel = Gota::nova(&gfx, area, 12. * k, a.alpha(0.22), a, (2. * k).round().max(1.))?;
            let folha = gfx.layer()?;
            filhos.InsertAtTop(&gota.visual)?;
            filhos.InsertAtTop(&anel.visual)?;
            filhos.InsertAtTop(&folha.visual)?;
            Ok((alvo, raiz, vidro, folha, gota, anel))
        })();
        let (_alvo, raiz, vidro, folha, gota, anel) = feito.inspect_err(|_: &Error| {
            let _ = DestroyWindow(hwnd);
        })?;
        let mut fontes = Fontes::default();
        fontes.acertar((k * ALTURA).round() as i32);
        Ok(Casca { hwnd, _alvo, raiz, vidro, folha, gota, anel, fontes, k, janela, largura: planta.largura, ancora })
    }

    /// Nasce do botão da barra.
    pub fn entrar(&self) {
        let de = ((self.ancora.botao - self.janela.left) as f32, (self.ancora.faixa.top - self.janela.top) as f32);
        let _ = self.vidro.pop_in(de, movimento().popover());
    }

    /// Começa a sumir, e o relógio `fim` avisa a janela quando acabou.
    pub fn sair(&self, fim: usize) {
        let t = movimento().popover();
        let _ = self.vidro.pop_out(t);
        unsafe { SetTimer(self.hwnd, fim, t.as_millis() as u32 + 20, None) };
    }

    /// O painel na janela, com esta altura: encostado embaixo, e o que cresce, cresce para cima.
    pub fn lugar(&self, altura: f32) -> Rect {
        let b = (BORDA * self.k).round();
        let h = (altura * self.k).round();
        rect(b, (self.janela.bottom - self.janela.top) as f32 - b - h, (self.largura * self.k).round(), h)
    }

    /// Leva o vidro para `l` e pinta a folha nele.
    pub fn pintar(&self, l: Rect, f: impl FnOnce(&mut Painter)) -> Result<()> {
        let era = self.vidro.target().rect;
        if era != l {
            self.vidro.move_to(Shape { rect: l, radius: RAIO * self.k }, movimento().follow().filter(|_| era.w > 0.))?;
        }
        self.folha.visual.SetOffset(Vector3 { X: l.x, Y: l.y, Z: 0. })?;
        self.folha.paint(l.w, l.h, 1., f)
    }

    /// O mouse acende onde está; o controle e o teclado, onde o foco está. Os lugares são os da janela.
    pub fn acender(&mut self, sobre: Option<Rect>, foco: Option<Rect>) {
        let m = movimento();
        for (g, r) in [(&mut self.gota, sobre), (&mut self.anel, foco)] {
            let _ = match r {
                Some(r) => g.ir(r, &m),
                None => g.sumir(&m),
            };
        }
    }

    /// O texto numa linha da folha.
    pub fn letra(&self, p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color, meio: bool) {
        if let Some(b) = escrever(f, s, r.w as i32, r.h as i32, cor, meio) {
            p.image_at(&b, r.x.round(), r.y.round());
        }
    }
}

impl Drop for Casca {
    fn drop(&mut self) {
        unsafe { self.fontes.soltar() };
    }
}

unsafe fn criar(janela: RECT, planta: &Planta) -> Result<HWND> {
    let instancia = GetModuleHandleW(None)?;
    // A segunda vez falha, e não faz falta.
    RegisterClassW(&WNDCLASSW { lpfnWndProc: planta.ouvir, hInstance: instancia.into(), lpszClassName: planta.classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
    let (w, h) = (janela.right - janela.left, janela.bottom - janela.top);
    let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    let j = CreateWindowExW(ex, planta.classe, planta.titulo, WS_POPUP, janela.left, janela.top, w, h, None, None, instancia, None)?;
    crate::iniciar::enfeitar(j);
    Ok(j)
}

/// A frente do Windows para o painel que acabou de aparecer.
pub unsafe fn tomar(h: HWND) {
    if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
        crate::barra_console::tomar_frente(h);
    }
}

/// O painel fechou com a frente: ela volta a quem estava com ela.
pub unsafe fn devolver(h: HWND, volta: usize) {
    if GetForegroundWindow() == h {
        let v = HWND(volta as *mut _);
        let serve = volta != 0 && IsWindow(v).as_bool() && IsWindowVisible(v).as_bool() && !crate::monitors::encoberta(v) && !crate::barra_console::e_barra(volta);
        let _ = SetForegroundWindow(if serve { v } else { GetShellWindow() });
    }
}

/// A janela sai, e o que o desenho guardava por causa dela volta ao Windows daqui a um instante.
pub unsafe fn desfazer(h: HWND) {
    let _ = DestroyWindow(h);
    SetTimer(None, 0, crate::smooth::vidro::SEGUROU_MS + DESCANSO_MS, Some(largar));
}

unsafe extern "system" fn largar(_: HWND, _: u32, relogio: usize, _: u32) {
    let _ = KillTimer(None, relogio);
    if crate::rapido::aberto() || crate::calendario::aberto() {
        return;
    }
    crate::barra_vidro::soltar_rascunho();
    if let Some(g) = compositor() {
        g.trim();
    }
}

pub fn dentro(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom()
}

pub fn ponto(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32)
}

/// O Windows avisa uma vez quando o cursor deixa a janela (`WM_MOUSELEAVE`).
pub unsafe fn avisar_ao_sair(h: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
    let _ = TrackMouseEvent(&mut aviso);
}
