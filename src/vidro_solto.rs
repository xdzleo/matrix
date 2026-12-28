//! UM VIDRO QUE NÃO SAI DA BARRA: o que o Alt+Tab, o que foi copiado e o Executar têm em comum. A janela, o
//! vidro, uma folha pintada, o destaque do cursor e o anel do foco. Os painéis da barra nascem do ícone deles;
//! estes nascem no meio da tela, com ou sem barra à vista.
use crate::barra_vidro::{compositor, do_icone, escrever, escrever_assim, movimento, sem_transparencia, Cores, Fontes, Gota, ALTURA};
use crate::smooth::cores::Color;
use crate::smooth::gfx::Layer;
use crate::smooth::pincel::Painter;
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use windows::core::*;
use windows::Foundation::Numerics::Vector3;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

/// O que há em volta do vidro para a sombra dele caber.
const BORDA: f32 = 40.;
const RAIO: f32 = 24.;
/// O cursor saiu da janela (`WM_MOUSELEAVE`).
pub const SAIU: u32 = 0x02A3;
/// Quanto um painel recém-aberto tem para a frente chegar.
pub const FOLGA_DA_FRENTE: std::time::Duration = std::time::Duration::from_millis(900);

pub struct Solto {
    pub hwnd: HWND,
    _alvo: DesktopWindowTarget,
    #[cfg_attr(not(test), allow(dead_code))]
    pub raiz: ContainerVisual,
    pub vidro: Glass,
    pub folha: Layer,
    pub gota: Gota,
    pub anel: Gota,
    pub fontes: Fontes,
    pub cores: Cores,
    /// O tamanho de tudo nesta tela, na régua da barra.
    pub k: f32,
    pub tela: RECT,
    pub janela: RECT,
}

/// Como a janela é.
pub struct Feitio {
    pub classe: PCWSTR,
    pub titulo: PCWSTR,
    pub procedimento: WNDPROC,
    /// Nunca toma a frente, nem com um clique.
    pub sem_frente: bool,
}

/// A régua da barra nesta tela: a dela tem 48 pontos do Windows.
pub fn regua(tela: isize) -> f32 {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut x, mut y) = (96u32, 96u32);
    unsafe {
        let _ = GetDpiForMonitor(HMONITOR(tela as *mut _), MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x.max(48) as f32 / 96. * 48. / ALTURA
}

pub fn dentro(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom()
}

pub fn ponto(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32)
}

/// O texto numa linha, com reticências no que não couber.
pub fn letra(p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color) {
    if let Some(b) = escrever(f, s, r.w as i32, r.h as i32, cor, false) {
        p.image_at(&b, r.x.round(), r.y.round());
    }
}

pub fn letra_assim(p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color, formato: DRAW_TEXT_FORMAT) {
    if let Some(b) = escrever_assim(f, s, r.w as i32, r.h as i32, cor, formato) {
        p.image_at(&b, r.x.round(), r.y.round());
    }
}

/// Quanto este texto ocupa nesta letra.
pub fn largura(f: HFONT, s: &str) -> f32 {
    thread_local! {
        static DC: HDC = unsafe { CreateCompatibleDC(None) };
    }
    let u: Vec<u16> = s.encode_utf16().collect();
    let mut t = SIZE::default();
    DC.with(|dc| unsafe {
        let antes = SelectObject(*dc, f);
        let _ = GetTextExtentPoint32W(*dc, &u, &mut t);
        SelectObject(*dc, antes);
    });
    t.cx as f32
}

/// O ícone do programa ou, enquanto ele não chega, a inicial do nome.
pub fn icone(p: &Painter, fonte: HFONT, bitmap: isize, nome: &str, r: Rect, texto: Color) {
    match do_icone(bitmap) {
        Some(b) => p.image_fit(&b, r, 1.),
        None => {
            p.fill(r, r.w / 4., Color::WHITE.alpha(0.14));
            let inicial: String = nome.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            if let Some(b) = escrever(fonte, &inicial, r.w as i32, r.h as i32, texto, true) {
                p.image_at(&b, r.x, r.y);
            }
        }
    }
}

/// Onde o vidro de `w` por `h` fica: no meio da tela, `alto` dela acima do meio.
fn no_meio(tela: RECT, (w, h): (f32, f32), alto: f32, b: i32) -> RECT {
    let (w, h) = (w.round() as i32, h.round() as i32);
    let x = tela.left + (tela.right - tela.left - w) / 2;
    let y = tela.top + (tela.bottom - tela.top - h) / 2 - ((tela.bottom - tela.top) as f32 * alto) as i32;
    RECT { left: x - b, top: y.max(tela.top) - b, right: x + w + b, bottom: y.max(tela.top) + h + b }
}

impl Solto {
    /// A janela pronta e escondida. `alto`: quanto da tela ela sobe a partir do meio.
    pub unsafe fn novo(f: &Feitio, tela: isize, tamanho: (f32, f32), alto: f32) -> Result<Solto> {
        let gfx = compositor().ok_or(Error::from(E_FAIL))?;
        let k = regua(tela);
        let na_tela = crate::monitors::rect_of_id(tela).ok_or(Error::from(E_INVALIDARG))?;
        let janela = no_meio(na_tela, tamanho, alto, (BORDA * k).round() as i32);
        let i = GetModuleHandleW(None)?;
        // A segunda vez falha, e não faz falta.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: f.procedimento, hInstance: i.into(), lpszClassName: f.classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | if f.sem_frente { WS_EX_NOACTIVATE } else { WINDOW_EX_STYLE(0) };
        let hwnd = CreateWindowExW(ex, f.classe, f.titulo, WS_POPUP, janela.left, janela.top, janela.right - janela.left, janela.bottom - janela.top, None, None, i, None)?;
        crate::iniciar::enfeitar(hwnd);
        let cores = crate::barra_console::cores_do_vidro(crate::temas::no_xbox());
        let feito = (|| {
            let c = &gfx.compositor;
            // Embaixo das miniaturas ao vivo, que têm a camada de cima da janela.
            let alvo = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
            let raiz = c.CreateContainerVisual()?;
            alvo.SetRoot(&raiz)?;
            let area = ((janela.right - janela.left) as f32, (janela.bottom - janela.top) as f32);
            let vidro = Glass::new(&gfx, area)?;
            let v = cores.vidro;
            let paleta = Palette { tint: (v.tint.0.alpha(0.5), v.tint.1.alpha(0.66)), ..v };
            vidro.style(&GlassStyle::new(&gfx, if sem_transparencia() { Backdrop::Solid } else { Backdrop::Live }, k, 0.8)?, &paleta)?;
            vidro.set_anchor(0.5, 0.5)?;
            raiz.Children()?.InsertAtTop(&vidro.root)?;
            let filhos = vidro.content.Children()?;
            let gota = Gota::nova(&gfx, area, 12. * k, Color::WHITE.alpha(0.1), Color::WHITE.alpha(0.26), 1.)?;
            let anel = Gota::nova(&gfx, area, 12. * k, cores.acento.alpha(0.22), cores.acento, (2. * k).round().max(1.))?;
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
        let s = Solto { hwnd, _alvo, raiz, vidro, folha, gota, anel, fontes, cores, k, tela: na_tela, janela };
        let _ = s.vidro.move_to(Shape { rect: s.lugar(), radius: RAIO * k }, None);
        Ok(s)
    }

    /// O vidro na janela.
    pub fn lugar(&self) -> Rect {
        let b = (BORDA * self.k).round();
        rect(b, b, (self.janela.right - self.janela.left) as f32 - 2. * b, (self.janela.bottom - self.janela.top) as f32 - 2. * b)
    }

    /// Um lugar da folha, na janela.
    pub fn na_janela(&self, r: Rect) -> Rect {
        let l = self.lugar();
        r.offset(l.x, l.y)
    }

    /// Um ponto da janela, na folha.
    pub fn na_folha(&self, p: (f32, f32)) -> (f32, f32) {
        let l = self.lugar();
        (p.0 - l.x, p.1 - l.y)
    }

    pub fn pintar(&self, f: impl FnOnce(&mut Painter)) -> Result<()> {
        let l = self.lugar();
        self.folha.visual.SetOffset(Vector3 { X: l.x, Y: l.y, Z: 0. })?;
        self.folha.paint(l.w, l.h, 1., f)
    }

    /// Outro tamanho, no mesmo meio.
    pub unsafe fn medir(&mut self, tamanho: (f32, f32), alto: f32) {
        let r = no_meio(self.tela, tamanho, alto, (BORDA * self.k).round() as i32);
        if r == self.janela {
            return;
        }
        self.janela = r;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let _ = SetWindowPos(self.hwnd, None, r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        let area = windows::Foundation::Numerics::Vector2 { X: w as f32, Y: h as f32 };
        let _ = self.vidro.resize_overlay(area.X, area.Y);
        for g in [&self.gota, &self.anel] {
            let _ = g.visual.SetSize(area);
        }
        let _ = self.vidro.move_to(Shape { rect: self.lugar(), radius: RAIO * self.k }, None);
    }

    pub fn acender(&mut self, sobre: Option<Rect>, foco: Option<Rect>) {
        let m = movimento();
        let (sobre, foco) = (sobre.map(|r| self.na_janela(r)), foco.map(|r| self.na_janela(r)));
        for (g, r) in [(&mut self.gota, sobre), (&mut self.anel, foco)] {
            let _ = match r {
                Some(r) => g.ir(r, &m),
                None => g.sumir(&m),
            };
        }
    }

    pub fn entrar(&self) {
        let l = self.lugar();
        let _ = self.vidro.pop_in((l.cx(), l.cy()), movimento().popover());
    }

    /// Começa a sumir; `relogio` toca quando acabar.
    pub fn sair(&self, relogio: usize) {
        let t = movimento().popover();
        let _ = self.vidro.pop_out(t);
        unsafe { SetTimer(self.hwnd, relogio, t.as_millis() as u32 + 20, None) };
    }

    /// Quer saber quando o cursor sair.
    pub fn avisar_saida(&self) {
        let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
        let _ = unsafe { TrackMouseEvent(&mut aviso) };
    }
}

impl Drop for Solto {
    fn drop(&mut self) {
        unsafe { self.fontes.soltar() };
    }
}

/// Some tempo depois de um destes fechar: o compositor já soltou as folhas, e a memória delas volta ao Windows.
pub fn devolver_memoria() {
    unsafe extern "system" fn agora(_: HWND, _: u32, relogio: usize, _: u32) {
        let _ = KillTimer(None, relogio);
        if let Some(g) = compositor() {
            g.trim();
        }
    }
    unsafe { SetTimer(None, 0, crate::smooth::vidro::SEGUROU_MS + 200, Some(agora)) };
}

const ATALHO: i32 = 0x5657;

/// A frente para um painel que a pessoa pediu por um atalho. O Windows a recusa a quem não recebeu a última
/// tecla, e a do atalho foi segurada pelo gancho: um F24, registrado para esta janela com as mesmas teclas que
/// ainda estão apertadas, é essa última tecla.
pub unsafe fn tomar_frente(h: HWND) {
    // Na área separada dos testes ninguém pode ter a frente, e pedir trava.
    if cfg!(test) || SetForegroundWindow(h).as_bool() && GetForegroundWindow() == h {
        return;
    }
    let baixa = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
    let mut com = MOD_NOREPEAT;
    for (sim, m) in [(baixa(VK_CONTROL), MOD_CONTROL), (baixa(VK_MENU), MOD_ALT), (baixa(VK_SHIFT), MOD_SHIFT), (baixa(VK_LWIN) || baixa(VK_RWIN), MOD_WIN)] {
        if sim {
            com |= m;
        }
    }
    let _ = UnregisterHotKey(h, ATALHO);
    if RegisterHotKey(h, ATALHO, com, VK_F24.0 as u32).is_ok() {
        let teclas = [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP].map(|flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_F24, dwFlags: flags, ..Default::default() } } });
        if SendInput(&teclas, std::mem::size_of::<INPUT>() as i32) != 2 {
            let _ = UnregisterHotKey(h, ATALHO);
        }
    }
}

/// O `WM_HOTKEY` de `tomar_frente`. `true`: era ele.
pub unsafe fn atalho(h: HWND, qual: usize) -> bool {
    let sim = qual == ATALHO as usize;
    if sim {
        let _ = UnregisterHotKey(h, ATALHO);
        let _ = SetForegroundWindow(h);
    }
    sim
}

/// A frente volta para quem estava com ela, se ainda serve.
pub unsafe fn devolver_frente(de: HWND, volta: usize) {
    if GetForegroundWindow() == de {
        let v = HWND(volta as *mut _);
        let serve = volta != 0 && IsWindow(v).as_bool() && IsWindowVisible(v).as_bool() && !crate::monitors::encoberta(v) && !crate::barra_console::e_barra(volta);
        let _ = SetForegroundWindow(if serve { v } else { GetShellWindow() });
    }
}

#[cfg(test)]
#[path = "vidro_solto_prova.rs"]
pub mod prova;
