//! O QUE SE VÊ ao arrastar uma janela para o alto da tela: a paleta de arranjos, no mesmo vidro da barra,
//! e o lugar onde a janela vai cair, marcado na tela.
//!
//! DUAS JANELAS QUE NINGUÉM TOCA (o clique passa por elas): a paleta fica por cima de tudo, e a marca logo
//! atrás da janela arrastada. Quem mexe é o compositor do Windows: daqui só sai o destino de cada coisa.
//! As duas vivem na thread do arrasto, e só existem entre o começo dele e um tempo depois do fim.
use crate::arranjo::{Alvo, Paleta};
use crate::barra_vidro::Cores;
use crate::smooth::cores::Color;
use crate::smooth::gfx::{Gfx, Layer};
use crate::smooth::pecas::Frame;
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

unsafe extern "system" fn so_mostra(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Uma janela do compositor, sem nada do Windows nela.
struct Vitrine {
    h: HWND,
    _alvo: DesktopWindowTarget,
    vidro: Glass,
}

impl Vitrine {
    unsafe fn nova(gfx: &Rc<Gfx>, nome: PCWSTR, em_cima: bool, r: RECT, estilo: &GlassStyle, cores: &Palette) -> Result<Vitrine> {
        let instancia = GetModuleHandleW(None)?;
        let classe = w!("matrix-arranjo");
        // De novo não faz mal: a classe já registrada fica como está.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(so_mostra), hInstance: instancia.into(), lpszClassName: classe, ..Default::default() });
        let mut ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        if em_cima {
            ex |= WS_EX_TOPMOST;
        }
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let janela = CreateWindowExW(ex, classe, nome, WS_POPUP, r.left, r.top, w, h, None, None, instancia, None)?;
        let feita = (|| {
            SetLayeredWindowAttributes(janela, COLORREF(0), 255, LWA_ALPHA)?;
            crate::iniciar::enfeitar(janela);
            let c = &gfx.compositor;
            let alvo = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(janela, em_cima)?;
            let raiz = c.CreateContainerVisual()?;
            alvo.SetRoot(&raiz)?;
            let vidro = Glass::new(gfx, (w as f32, h as f32))?;
            vidro.style(estilo, cores)?;
            raiz.Children()?.InsertAtTop(&vidro.root)?;
            Ok(Vitrine { h: janela, _alvo: alvo, vidro })
        })();
        if feita.is_err() {
            let _ = DestroyWindow(janela);
        }
        feita
    }
}

impl Drop for Vitrine {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.h);
        }
    }
}

pub struct Tela {
    livre: RECT,
    k: f32,
    cores: Cores,
    canto: (i32, i32),
    paleta: Vitrine,
    foco: Frame,
    _desenho: Layer,
    marca: Vitrine,
    na_mira: Option<Alvo>,
    /// O lugar marcado por o cursor estar numa beira da tela, sem a paleta.
    na_borda: Option<RECT>,
    a_vista: bool,
}

/// A sombra cabe dentro da janela da paleta.
fn borda(k: f32) -> i32 {
    (40. * k).round() as i32
}

fn em(r: RECT, canto: (i32, i32)) -> Rect {
    rect((r.left - canto.0) as f32, (r.top - canto.1) as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

impl Tela {
    /// Monta as duas janelas, ainda escondidas.
    pub fn nova(gfx: &Rc<Gfx>, livre: RECT, k: f32, p: &Paleta, cores: Cores) -> Result<Tela> {
        let b = borda(k);
        let janela = RECT { left: p.tudo.left - b, top: p.tudo.top - b, right: p.tudo.right + b, bottom: p.tudo.bottom + b };
        let canto = (janela.left, janela.top);
        let fundo = if crate::barra_vidro::sem_transparencia() { Backdrop::Solid } else { Backdrop::Live };
        let v = cores.vidro;
        // Por cima de qualquer programa, um pouco mais escuro que a barra: as miniaturas são claras.
        let escuro = Palette { tint: (v.tint.0.alpha(0.55), v.tint.1.alpha(0.7)), ..v };
        let a = cores.acento;
        let marca = Palette { tint: (a.alpha(0.3), a.alpha(0.2)), rim: a.alpha(0.95), ..v };
        unsafe {
            let paleta = Vitrine::nova(gfx, w!("Arranjos de janela"), true, janela, &GlassStyle::new(gfx, fundo, k, 0.8)?, &escuro)?;
            paleta.vidro.move_to(Shape { rect: em(p.tudo, canto), radius: 18. * k }, None)?;
            let (w, h) = ((janela.right - janela.left) as f32, (janela.bottom - janela.top) as f32);
            let desenho = gfx.layer()?;
            desenho.paint(w, h, 1., |t| {
                for alvo in &p.alvos {
                    t.fill(em(alvo.r, canto), 5. * k, Color::WHITE.alpha(0.2));
                    t.stroke(em(alvo.r, canto), 5. * k, (k * 1.).round().max(1.), Color::WHITE.alpha(0.16));
                }
            })?;
            paleta.vidro.content.Children()?.InsertAtTop(&desenho.visual)?;
            let foco = Frame::new(gfx, (w, h), 0., a)?;
            paleta.vidro.content.Children()?.InsertAtTop(&foco.visual)?;
            // Uma película, e não vidro: borrar meia tela custaria caro, e assim se vê o que ela vai cobrir. Vale
            // também com a transparência desligada no Windows.
            let nada = Backdrop::Wallpaper(gfx.compositor.CreateColorBrushWithColor(crate::smooth::vidro::ui_color(a.alpha(0.)))?.cast()?);
            let m = Vitrine::nova(gfx, w!("Onde a janela vai cair"), false, livre, &GlassStyle::new(gfx, nada, k, 0.5)?, &marca)?;
            Ok(Tela { livre, k, cores, canto, paleta, foco, _desenho: desenho, marca: m, na_mira: None, na_borda: None, a_vista: false })
        }
    }

    pub fn serve(&self, livre: RECT, k: f32, cores: &Cores) -> bool {
        self.livre == livre && self.k == k && self.cores == *cores
    }

    pub fn a_vista(&self) -> bool {
        self.a_vista
    }

    pub fn mostrar(&mut self) {
        if self.a_vista {
            return;
        }
        self.a_vista = true;
        let motor = crate::barra_vidro::movimento();
        unsafe {
            let _ = SetWindowPos(self.paleta.h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        let r = self.paleta.vidro.target().rect;
        let _ = self.paleta.vidro.pop_in((r.cx(), r.y), motor.popover());
    }

    /// Acende o pedaço debaixo do cursor e marca na tela onde a janela `arrastada` vai cair em `lugar`.
    pub fn mirar(&mut self, alvo: Option<(Alvo, RECT)>, arrastada: HWND) {
        if self.na_mira == alvo.map(|a| a.0) {
            return;
        }
        let era = std::mem::replace(&mut self.na_mira, alvo.map(|a| a.0));
        let motor = crate::barra_vidro::movimento();
        let Some((a, lugar)) = alvo else {
            let _ = self.foco.hide(motor.content_out());
            let _ = self.marca.vidro.pop_out(motor.content_out());
            return;
        };
        let _ = self.foco.go(em(a.r, self.canto), 5. * self.k, motor.follow(), Duration::from_millis(80));
        self.por_a_marca(lugar, arrastada, era.is_some());
    }

    /// Marca onde a janela vai cair por causa da beira da tela; `None` a apaga.
    pub fn marcar(&mut self, lugar: Option<RECT>, arrastada: HWND) {
        if self.na_borda == lugar {
            return;
        }
        let era = std::mem::replace(&mut self.na_borda, lugar);
        match lugar {
            Some(l) => self.por_a_marca(l, arrastada, era.is_some()),
            // A paleta pode já tê-la tomado para ela.
            None if self.na_mira.is_none() => drop(self.marca.vidro.pop_out(crate::barra_vidro::movimento().content_out())),
            None => {}
        }
    }
    pub fn marcando(&self) -> bool {
        self.na_borda.is_some()
    }

    fn por_a_marca(&mut self, lugar: RECT, arrastada: HWND, ja: bool) {
        let motor = crate::barra_vidro::movimento();
        let f = (6. * self.k).round();
        let r = em(lugar, (self.livre.left, self.livre.top)).inset(f, f);
        let _ = self.marca.vidro.move_to(Shape { rect: r, radius: 12. * self.k }, motor.follow().filter(|_| ja));
        if !ja {
            unsafe {
                // Logo atrás da que está na mão: ela continua à vista por cima do lugar marcado.
                let _ = SetWindowPos(self.marca.h, arrastada, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            let _ = self.marca.vidro.pop_in((r.cx(), r.cy()), motor.popover());
        }
    }

    pub fn esconder(&mut self) {
        if self.a_vista {
            self.a_vista = false;
            self.mirar(None, HWND::default());
            let _ = self.paleta.vidro.pop_out(crate::barra_vidro::movimento().content_out());
        }
    }

    /// Tira as janelas da tela depois que o vidro sumiu.
    pub fn guardar(&mut self) {
        if !self.a_vista && self.na_borda.is_none() {
            unsafe {
                for v in [&self.paleta, &self.marca] {
                    let _ = v.vidro.hide();
                    let _ = ShowWindow(v.h, SW_HIDE);
                }
            }
        }
    }
}
