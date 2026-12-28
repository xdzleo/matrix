//! A CENTRAL DE AVISOS, que abre na hora da barra (`barra_console`): o que os outros programas disseram
//! (`avisos_de_fora`), do mais novo para o mais velho. Abrir, dispensar um e limpar tudo, com o mouse, o
//! teclado e o controle.
//!
//! Aberta, ela tem a frente do Windows. Perdeu a frente, fechou. Fechada, não sobra nada dela.
use crate::avisos_de_fora::{self as fora, DeFora, Estado};
use crate::avisos_vidro::{hora, icone, letra, pedir_icone};
use crate::barra_console::{Acao, Ancora};
use crate::barra_vidro::{compositor, movimento, Fontes, Gota, ALTURA};
use crate::smooth::cores::Color;
use crate::smooth::gfx::Layer;
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Numerics::Vector3;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const SAIU: u32 = 0x02A3;
/// De outra thread: o ícone de um app foi lido.
const CHEGOU: u32 = WM_APP + 0x52;
const RELOGIO_DO_FIM: usize = 0x5691;
/// Recém-aberta, ela ainda pode estar esperando a frente.
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);

/// As medidas, nas unidades da barra.
const LARGURA: f32 = 430.;
const MARGEM: f32 = 16.;
const TITULO: f32 = 46.;
const LINHA: f32 = 72.;
const RODAPE: f32 = 34.;
const VAZIA: f32 = 110.;
const RAIO: f32 = 24.;
const BORDA: f32 = 40.;
const CABEM: usize = 7;

static ABERTA: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Onde {
    /// O aviso, contado do começo da lista.
    Aviso(usize),
    X(usize),
    Limpar,
}

struct Central {
    hwnd: HWND,
    _alvo: DesktopWindowTarget,
    vidro: Glass,
    folha: Layer,
    gota: Gota,
    anel: Gota,
    fontes: Fontes,
    ancora: Ancora,
    k: f32,
    janela: RECT,
    avisos: Vec<DeFora>,
    /// O primeiro à vista.
    de: usize,
    /// Quantos cabem de uma vez nesta tela.
    cabem: usize,
    foco: usize,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    controle: bool,
    volta: usize,
    aberta_em: Instant,
}

thread_local! {
    static CENTRAL: RefCell<Option<Central>> = const { RefCell::new(None) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
}

fn com<T>(f: impl FnOnce(&mut Central) -> T) -> Option<T> {
    CENTRAL.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn aberta() -> bool {
    ABERTA.load(Ordering::Acquire) != 0
}

/// Esta janela é a dela? De qualquer thread.
pub fn e_ela(h: usize) -> bool {
    h != 0 && ABERTA.load(Ordering::Acquire) == h
}

/// O ícone de um app foi lido, em outra thread.
pub fn chegou_icone() {
    let h = ABERTA.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), CHEGOU, WPARAM(0), LPARAM(0));
        }
    }
}

/// Abre acima da hora; se estava aberta, fecha. `false`: sem o compositor não há central.
pub fn abrir(ancora: Ancora) -> bool {
    if aberta() {
        fechar();
        return true;
    }
    let Some(h) = mostrar(ancora) else { return false };
    unsafe {
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            crate::barra_console::tomar_frente(h);
        }
    }
    fora::vistos();
    fora::reler();
    crate::barra_console::repintar_todas();
    true
}

/// Monta e mostra, sem pedir a frente.
fn mostrar(ancora: Ancora) -> Option<HWND> {
    encerrar();
    crate::avisos_vidro::largar_cartoes();
    let p = match unsafe { Central::nova(ancora, fora::todos()) } {
        Ok(p) => p,
        Err(e) => {
            eprintln!("avisos: a central não montou ({e})");
            return None;
        }
    };
    let h = p.hwnd;
    CENTRAL.with(|c| *c.borrow_mut() = Some(p));
    ABERTA.store(h.0 as usize, Ordering::Release);
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        com(Central::entrar);
    }
    Some(h)
}

/// Fecha e devolve a frente a quem estava com ela.
pub fn fechar() {
    let Some((h, volta)) = sumir() else { return };
    unsafe {
        if GetForegroundWindow() == h {
            let v = HWND(volta as *mut _);
            let serve = volta != 0 && IsWindow(v).as_bool() && IsWindowVisible(v).as_bool() && !crate::monitors::encoberta(v) && !crate::barra_console::e_barra(volta);
            let _ = SetForegroundWindow(if serve { v } else { GetShellWindow() });
        }
    }
}

fn sumir() -> Option<(HWND, usize)> {
    let era = ABERTA.swap(0, Ordering::AcqRel);
    if era == 0 {
        return None;
    }
    let r = com(|p| {
        let t = movimento().popover();
        let _ = p.vidro.pop_out(t);
        unsafe { SetTimer(p.hwnd, RELOGIO_DO_FIM, t.as_millis() as u32 + 20, None) };
        (p.hwnd, p.volta)
    });
    if r.is_none() {
        // No meio de outra coisa: `vigiar` fecha na próxima volta.
        ABERTA.store(era, Ordering::Release);
    }
    crate::barra_console::repintar_todas();
    r
}

/// Solta tudo. A janela sai fora do empréstimo: o Windows a chama ao destruí-la.
fn encerrar() {
    if let Some(p) = CENTRAL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        let h = p.hwnd;
        drop(p);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// Algumas vezes por segundo: a frente foi para outro lugar sem a janela ser avisada?
pub fn vigiar() {
    let h = ABERTA.load(Ordering::Acquire);
    if h != 0 && unsafe { GetForegroundWindow() }.0 as usize != h && com(|p| p.aberta_em.elapsed() > FOLGA_DA_FRENTE).unwrap_or(false) {
        fechar();
    }
}

pub fn destruir() {
    ABERTA.store(0, Ordering::Release);
    encerrar();
}

/// A lista mudou com ela aberta.
pub fn acertar() {
    let v = fora::todos();
    com(|p| p.trocar(v));
    fora::vistos();
}

fn altura(n: usize, k: f32) -> f32 {
    (TITULO + if n == 0 { VAZIA } else { LINHA * n as f32 } + RODAPE) * k
}

fn dentro(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom()
}

/// O primeiro à vista para o foco aparecer, mexendo o mínimo.
fn rolar(de: usize, foco: usize, cabem: usize, n: usize) -> usize {
    let de = if foco < de { foco } else if foco >= de + cabem { foco + 1 - cabem } else { de };
    de.min(n.saturating_sub(cabem))
}

/// O que dizer da lista vazia, ou do que falta nela.
fn recado(e: Estado) -> &'static str {
    match e {
        Estado::Desligadas => "As notificações do Windows estão desligadas nas Configurações dele",
        Estado::SemPermissao => "O Windows não deixa o Matrix ler as notificações (Privacidade)",
        Estado::NaoDeu => "Não deu para ler as notificações do Windows",
        Estado::Lendo | Estado::Ligadas => "",
    }
}

impl Central {
    unsafe fn nova(ancora: Ancora, avisos: Vec<DeFora>) -> Result<Central> {
        let gfx = compositor().ok_or(Error::from(E_FAIL))?;
        let k = (ancora.faixa.bottom - ancora.faixa.top) as f32 / ALTURA;
        let b = (BORDA * k).round() as i32;
        let folga = (10. * k).round() as i32;
        let baixo = ancora.faixa.top - folga;
        // Numa tela baixa cabem menos, e o resto rola.
        let livre = (baixo - ancora.tudo.top - folga) as f32 / k - TITULO - RODAPE;
        let cabem = ((livre / LINHA) as usize).clamp(1, CABEM);
        let (w, h) = ((LARGURA * k).round() as i32, altura(cabem.max(2), k).round() as i32);
        let x = (ancora.tudo.right - folga - w).max(ancora.tudo.left + folga);
        let janela = RECT { left: x - b, top: baixo - h - b, right: x + w + b, bottom: baixo + b };
        let instancia = GetModuleHandleW(None)?;
        let classe = w!("matrix-avisos");
        if !CLASSE.replace(true) {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        }
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let area = ((janela.right - janela.left) as f32, (janela.bottom - janela.top) as f32);
        let hwnd = CreateWindowExW(ex, classe, w!("Avisos do Matrix"), WS_POPUP, janela.left, janela.top, area.0 as i32, area.1 as i32, None, None, instancia, None)?;
        crate::iniciar::enfeitar(hwnd);
        let feito = (|| {
            let c = &gfx.compositor;
            let alvo = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
            let raiz = c.CreateContainerVisual()?;
            alvo.SetRoot(&raiz)?;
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
            Ok((alvo, vidro, folha, gota, anel))
        })();
        let (_alvo, vidro, folha, gota, anel) = feito.inspect_err(|_: &Error| {
            let _ = DestroyWindow(hwnd);
        })?;
        let mut fontes = Fontes::default();
        fontes.acertar((k * ALTURA).round() as i32);
        let mut p = Central {
            hwnd,
            _alvo,
            vidro,
            folha,
            gota,
            anel,
            fontes,
            k,
            janela,
            avisos: Vec::new(),
            de: 0,
            cabem,
            foco: 0,
            sobre: None,
            apertou: None,
            controle: crate::mouse_controle::controle_em_uso(),
            volta: ancora.volta,
            aberta_em: Instant::now(),
            ancora,
        };
        p.trocar(avisos);
        Ok(p)
    }

    /// Nasce da hora.
    fn entrar(&mut self) {
        let l = self.lugar();
        let _ = self.vidro.pop_in((l.right() - 40. * self.k, l.bottom()), movimento().popover());
    }

    /// Outra lista: o foco fica no mesmo aviso, se ele ainda existe.
    fn trocar(&mut self, v: Vec<DeFora>) {
        let era = self.avisos.get(self.foco).map(|a| a.id);
        for a in &v {
            pedir_icone(a, (26. * self.k).round());
        }
        self.avisos = v;
        if let Some(i) = era.and_then(|id| self.avisos.iter().position(|a| a.id == id)) {
            self.foco = i;
        }
        self.foco = self.foco.min(self.avisos.len().saturating_sub(1));
        self.de = self.de.min(self.avisos.len().saturating_sub(self.cabem));
        if self.controle {
            self.de = rolar(self.de, self.foco, self.cabem, self.avisos.len());
        }
        // O que estava debaixo do cursor pode ter andado.
        (self.sobre, self.apertou) = (None, None);
        self.repintar();
    }

    /// Ela na janela: encostada embaixo, e tão alta quanto os avisos pedem.
    fn lugar(&self) -> Rect {
        let b = (BORDA * self.k).round();
        let (w, h) = ((LARGURA * self.k).round(), altura(self.avisos.len().min(self.cabem), self.k).round());
        rect(b, (self.janela.bottom - self.janela.top) as f32 - b - h, w, h)
    }

    /// O lugar do aviso `i`, se está à vista.
    fn linha(&self, i: usize) -> Option<Rect> {
        let (l, k) = (self.lugar(), self.k);
        (i >= self.de && i < self.avisos.len().min(self.de + self.cabem)).then(|| rect(l.x + 8. * k, l.y + (TITULO + LINHA * (i - self.de) as f32) * k, l.w - 16. * k, LINHA * k))
    }

    fn x(&self, i: usize) -> Option<Rect> {
        let lado = 36. * self.k;
        self.linha(i).map(|r| rect(r.right() - lado - 4. * self.k, r.y + (r.h - lado) / 2., lado, lado))
    }

    fn limpar(&self) -> Rect {
        let (l, k) = (self.lugar(), self.k);
        rect(l.right() - (96. + MARGEM - 6.) * k, l.y + 9. * k, 96. * k, 30. * k)
    }

    fn em(&self, p: (f32, f32)) -> Option<Onde> {
        if self.avisos.is_empty() {
            return None;
        }
        if dentro(&self.limpar(), p) {
            return Some(Onde::Limpar);
        }
        let i = (self.de..self.avisos.len()).take(self.cabem).find(|i| self.linha(*i).is_some_and(|r| dentro(&r, p)))?;
        Some(if self.x(i).is_some_and(|r| dentro(&r, p)) { Onde::X(i) } else { Onde::Aviso(i) })
    }

    fn quadro(&self, o: Onde) -> Option<Rect> {
        match o {
            Onde::Aviso(i) => self.linha(i).map(|r| r.inset(0., 2. * self.k)),
            Onde::X(i) => self.x(i),
            Onde::Limpar => Some(self.limpar()),
        }
    }

    /// O mouse acende onde está; o controle e o teclado, onde o foco está.
    fn acender(&mut self) {
        let m = movimento();
        let sobre = self.sobre.filter(|_| !self.controle).and_then(|o| self.quadro(o));
        let foco = Some(Onde::Aviso(self.foco)).filter(|_| self.controle).and_then(|o| self.quadro(o));
        for (g, r) in [(&mut self.gota, sobre), (&mut self.anel, foco)] {
            let _ = match r {
                Some(r) => g.ir(r, &m),
                None => g.sumir(&m),
            };
        }
    }

    fn repintar(&mut self) {
        let l = self.lugar();
        let era = self.vidro.target().rect;
        if era != l {
            let _ = self.vidro.move_to(Shape { rect: l, radius: RAIO * self.k }, movimento().follow().filter(|_| era.w > 0.));
        }
        if let Err(e) = self.pintar(l) {
            eprintln!("avisos: a central não pintou ({e})");
        }
        self.acender();
    }

    fn pintar(&self, l: Rect) -> Result<()> {
        let k = self.k;
        let (cores, f) = (self.ancora.cores, &self.fontes);
        let na_folha = |r: Rect| rect(r.x - l.x, r.y - l.y, r.w, r.h);
        self.folha.visual.SetOffset(Vector3 { X: l.x, Y: l.y, Z: 0. })?;
        self.folha.paint(l.w, l.h, 1., |p| {
            letra(p, f.normal, "Avisos", rect(MARGEM * k, 0., l.w * 0.5, TITULO * k), cores.texto, false);
            let aviso = recado(fora::estado());
            if self.avisos.is_empty() {
                let r = rect(MARGEM * k, TITULO * k, l.w - 2. * MARGEM * k, VAZIA * k);
                letra(p, f.sinal_maior, "\u{EA8F}", rect(r.x, r.y + 14. * k, r.w, 30. * k), cores.fraco, true);
                letra(p, f.normal, "Nenhum aviso", rect(r.x, r.y + 46. * k, r.w, 24. * k), cores.texto, true);
            } else {
                letra(p, f.pequena, "Limpar tudo", na_folha(self.limpar()), cores.acento, true);
            }
            for (i, a) in self.avisos.iter().enumerate().skip(self.de).take(self.cabem) {
                let Some(r) = self.linha(i).map(na_folha) else { continue };
                icone(p, a, rect((r.x + 12. * k).round(), (r.y + 23. * k).round(), (26. * k).round(), (26. * k).round()), f.sinal_maior, cores.acento);
                let (x, w) = (r.x + 50. * k, r.w - 98. * k);
                let de = if a.de.is_empty() { hora(a.minuto) } else { format!("{} · {}", a.de, hora(a.minuto)) };
                letra(p, f.pequena, &de, rect(x, r.y + 6. * k, w, 18. * k), cores.texto.alpha(0.6), false);
                letra(p, f.normal, &a.titulo, rect(x, r.y + 24. * k, w, 22. * k), cores.texto, false);
                letra(p, f.pequena, &a.texto, rect(x, r.y + 46. * k, w, 18. * k), cores.texto.alpha(0.8), false);
                if let Some(x) = self.x(i) {
                    letra(p, f.sinal, "\u{E8BB}", na_folha(x), cores.fraco, true);
                }
            }
            let fora_da_vista = self.avisos.len().saturating_sub(self.cabem);
            let pe = match () {
                _ if !aviso.is_empty() => aviso.to_string(),
                _ if self.controle && !self.avisos.is_empty() => "A: abrir   X: dispensar   Y: limpar tudo   B: voltar".into(),
                _ if fora_da_vista > 0 => format!("{} a {} de {}", self.de + 1, self.de + self.cabem, self.avisos.len()),
                _ => String::new(),
            };
            letra(p, f.pequena, &pe, rect(MARGEM * k, l.h - RODAPE * k, l.w - 2. * MARGEM * k, (RODAPE - 6.) * k), cores.texto.alpha(0.7), false);
        })
    }

    fn andar(&mut self, passo: i32) {
        self.controle = true;
        self.foco = (self.foco as i32 + passo).clamp(0, (self.avisos.len() as i32 - 1).max(0)) as usize;
        self.de = rolar(self.de, self.foco, self.cabem, self.avisos.len());
        self.repintar();
    }

    /// A roda do mouse.
    fn rolar(&mut self, passo: i32) {
        let de = (self.de as i32 + passo).clamp(0, self.avisos.len().saturating_sub(self.cabem) as i32) as usize;
        if de != self.de {
            self.de = de;
            (self.sobre, self.controle) = (None, false);
            self.repintar();
        }
    }

    fn id(&self, i: usize) -> Option<u64> {
        self.avisos.get(i).map(|a| a.id)
    }
}

impl Drop for Central {
    fn drop(&mut self) {
        unsafe { self.fontes.soltar() };
    }
}

/* ---------------- o que cada coisa faz ---------------- */

enum Feito {
    Abrir(u64, isize),
    Dispensar(u64),
    Limpar,
    Fechar,
}

/// Fora do empréstimo: daqui se chama a barra, os avisos e esta mesma lista.
fn fazer(f: Option<Feito>) -> Option<Acao> {
    match f? {
        Feito::Abrir(id, tela) => {
            // Ainda com a frente, que é o que permite cedê-la ao programa. E ela não volta a quem a tinha.
            let acao = fora::abrir(id, tela);
            sumir();
            return acao;
        }
        Feito::Dispensar(id) => {
            fora::dispensar(id);
            acertar();
        }
        Feito::Limpar => {
            fora::dispensar_todos();
            fechar();
        }
        Feito::Fechar => fechar(),
    }
    None
}

/// Um botão do controle com ela aberta. Devolve o que o laço deve fazer.
pub fn entrada(kind: crate::input::Kind) -> Option<Acao> {
    use crate::input::{Direction, Kind};
    crate::mouse_controle::anotar_uso();
    crate::barra_console::marcar_controle();
    let f = com(|p| {
        // O primeiro toque de quem vinha do mouse só mostra onde o foco está.
        let era = std::mem::replace(&mut p.controle, true);
        match kind {
            Kind::Move(Direction::Up) => p.andar(if era { -1 } else { 0 }),
            Kind::Move(Direction::Down) => p.andar(if era { 1 } else { 0 }),
            Kind::TabPrev => p.andar(-(p.cabem as i32)),
            Kind::TabNext => p.andar(p.cabem as i32),
            Kind::Accept => return p.id(p.foco).map(|id| Feito::Abrir(id, p.ancora.tela)),
            Kind::Alternate => return p.id(p.foco).map(Feito::Dispensar),
            Kind::Search if !p.avisos.is_empty() => return Some(Feito::Limpar),
            Kind::Back => return Some(Feito::Fechar),
            _ => {}
        }
        None
    });
    fazer(f.flatten())
}

fn ponto(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32)
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY => {
            crate::barra_console::atalho_da_frente(h, wp.0);
            return LRESULT(0);
        }
        // Um clique fora, um Alt+Tab, a tecla Windows: a frente já é de outro.
        WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => {
            sumir();
        }
        WM_CLOSE => {
            fechar();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let f = com(|p| {
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_UP => p.andar(-1),
                    VK_DOWN => p.andar(1),
                    VK_PRIOR => p.andar(-(p.cabem as i32)),
                    VK_NEXT => p.andar(p.cabem as i32),
                    VK_HOME => p.andar(i32::MIN / 2),
                    VK_END => p.andar(i32::MAX / 2),
                    VK_RETURN | VK_SPACE => return p.id(p.foco).map(|id| Feito::Abrir(id, p.ancora.tela)),
                    VK_DELETE | VK_BACK => return p.id(p.foco).map(Feito::Dispensar),
                    VK_ESCAPE => return Some(Feito::Fechar),
                    _ => {}
                }
                None
            });
            fazer(f.flatten()).into_iter().for_each(crate::barra_console::pedir_acao);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            com(|p| {
                let sobre = p.em(ponto(lp));
                if sobre == p.sobre {
                    return;
                }
                p.sobre = sobre;
                // Voltou para o mouse: as dicas do controle saem.
                if std::mem::take(&mut p.controle) {
                    p.repintar();
                } else {
                    p.acender();
                }
                let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut aviso);
            });
            return LRESULT(0);
        }
        SAIU => {
            com(|p| {
                p.sobre = None;
                p.acender();
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            com(|p| p.apertou = p.em(ponto(lp)));
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            let f = com(|p| {
                let (apertou, onde) = (p.apertou.take(), ponto(lp));
                p.controle = false;
                let em = p.em(onde);
                if m == WM_MBUTTONUP {
                    return match em? {
                        Onde::Aviso(i) | Onde::X(i) => p.id(i).map(Feito::Dispensar),
                        Onde::Limpar => None,
                    };
                }
                // Só vale o que desceu e subiu no mesmo lugar. A sombra também é da janela dela.
                match em.filter(|o| Some(*o) == apertou) {
                    Some(Onde::Aviso(i)) => p.id(i).map(|id| Feito::Abrir(id, p.ancora.tela)),
                    Some(Onde::X(i)) => p.id(i).map(Feito::Dispensar),
                    Some(Onde::Limpar) => Some(Feito::Limpar),
                    None => (apertou.is_none() && !dentro(&p.lugar(), onde)).then_some(Feito::Fechar),
                }
            });
            fazer(f.flatten()).into_iter().for_each(crate::barra_console::pedir_acao);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let passo = ((wp.0 >> 16) as u16 as i16 as i32).signum();
            com(|p| p.rolar(-passo));
            return LRESULT(0);
        }
        CHEGOU => {
            com(Central::repintar);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == RELOGIO_DO_FIM => {
            let _ = KillTimer(h, RELOGIO_DO_FIM);
            if !aberta() {
                encerrar();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

#[cfg(test)]
#[path = "avisos_testes.rs"]
mod testes;
