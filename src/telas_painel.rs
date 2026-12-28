//! O PAINEL DAS TELAS, que abre no ícone de tela da barra (`barra_console`): o mapa delas e, da escolhida, a
//! resolução, a taxa, o HDR, o lado em que fica, se é a principal e se está ligada. Tudo pela API do Windows
//! (`monitors`, `monitor_activation`, `display_mode`).
//!
//! O QUE MUDA NA HORA são as chaves (HDR, principal, ligada). Resolução, taxa e posição são escolhidas primeiro
//! e só valem no botão de baixo: passar por seis modos não pode trocar a tela seis vezes. O modo novo tem a
//! pergunta de 15 segundos do supervisor, que não depende deste painel nem do Matrix.
//!
//! O WINDOWS DEMORA para mudar uma tela, e ler todas também custa: as duas coisas vão numa thread, e a barra
//! não para. Uma de cada vez.
//!
//! Aberto, ele tem a frente do Windows. Perdeu a frente, fechou. Fechado, não sobra nada.
use crate::barra_console::{Acao, Ancora};
use crate::barra_vidro::{compositor, escrever, movimento, Fontes, Gota, ALTURA};
use crate::display_mode::Mode;
use crate::monitors::{ao_lado, lado_de, Lado, Monitor};
use crate::smooth::cores::Color;
use crate::smooth::gfx::Layer;
use crate::smooth::pincel::Painter;
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Numerics::Vector3;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const SAIU: u32 = 0x02A3;
/// De outra thread: as telas foram lidas, ou o pedido acabou.
const CHEGOU: u32 = WM_APP + 0x51;
const RELOGIO_DO_FIM: usize = 0x5671;
/// O painel recém-aberto ainda pode estar esperando a frente.
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);

/// As medidas, nas unidades da barra.
const LARGURA: f32 = 430.;
const MARGEM: f32 = 16.;
const TITULO: f32 = 34.;
const MAPA: f32 = 122.;
const LINHA: f32 = 42.;
const RODAPE: f32 = 34.;
const RAIO: f32 = 24.;
const BORDA: f32 = 40.;
const LINHAS_MAX: usize = 7;

static ABERTO: AtomicUsize = AtomicUsize::new(0);
/// Uma mudança (ou leitura) por vez.
static OCUPADO: AtomicBool = AtomicBool::new(false);
static CHEGARAM: Mutex<Vec<Volta>> = Mutex::new(Vec::new());

type Recado = std::result::Result<String, String>;

enum Volta {
    Lidas(Vec<Tela>),
    Feito(Recado),
}

/* ---------------- o que há para mostrar ---------------- */

#[derive(Clone, Debug, Default, PartialEq)]
struct Tela {
    m: Monitor,
    modos: Vec<Mode>,
    /// `None`: não tem HDR.
    hdr: Option<bool>,
}

impl Tela {
    fn ligada(&self) -> bool {
        self.m.width() > 0
    }
    fn modo(&self) -> Mode {
        Mode { width: self.m.width() as u32, height: self.m.height() as u32, hz: self.m.hz }
    }
}

/// As telas ligadas e as que estão no cabo; as que o Windows não enxerga não têm o que mudar.
fn ler() -> Vec<Tela> {
    let hdr = crate::monitor_activation::hdr();
    crate::monitor_activation::available(&crate::monitors::list())
        .into_iter()
        .filter(|m| !m.ausente)
        .map(|m| Tela {
            modos: if m.width() > 0 { crate::display_mode::list_de(&m.gdi) } else { Vec::new() },
            hdr: hdr.iter().find(|h| h.1 && m.e_a(&h.0)).map(|h| h.2),
            m,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Linha {
    Resolucao,
    Taxa,
    Hdr,
    Posicao,
    Principal,
    Ligada,
    Aplicar,
}

#[derive(Clone, Debug, PartialEq)]
enum Valor {
    /// Esquerda e direita trocam.
    Escolha(String),
    Chave(bool),
    /// Aceso quando há o que fazer.
    Botao(bool),
}

/// O que se escolheu e ainda não vale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Querendo {
    modo: Option<Mode>,
    lado: Option<Lado>,
}

fn linhas(telas: &[Tela], i: usize, q: Querendo) -> Vec<(Linha, String, Valor)> {
    let Some(t) = telas.get(i) else { return Vec::new() };
    if !t.ligada() {
        return vec![(Linha::Ligada, "Tela ligada".into(), Valor::Chave(false))];
    }
    let ligadas = telas.iter().filter(|t| t.ligada()).count();
    let modo = q.modo.unwrap_or(t.modo());
    let mut v = vec![
        (Linha::Resolucao, "Resolução".to_string(), Valor::Escolha(format!("{} × {}", modo.width, modo.height))),
        (Linha::Taxa, "Taxa de atualização".into(), Valor::Escolha(format!("{} Hz", modo.hz))),
    ];
    if let Some(h) = t.hdr {
        v.push((Linha::Hdr, "HDR".into(), Valor::Chave(h)));
    }
    if ligadas > 1 {
        let lado = q.lado.or_else(|| lado_atual(telas, i));
        v.push((Linha::Posicao, "Posição".into(), Valor::Escolha(lado.map_or("No meio", Lado::nome).into())));
        v.push((Linha::Principal, "Tela principal".into(), Valor::Chave(t.m.primary)));
        v.push((Linha::Ligada, "Tela ligada".into(), Valor::Chave(true)));
    }
    // Sempre ali, apagado: se só aparecesse depois da escolha, as linhas subiriam debaixo do mouse e o
    // segundo clique na mesma seta cairia na linha de baixo.
    let botao = match (q.lado, q.modo) {
        (Some(l), _) => format!("Mover: {}", l.nome().to_lowercase()),
        (_, Some(m)) => format!("Testar {}", m.label()),
        _ => "Testar".into(),
    };
    v.push((Linha::Aplicar, botao, Valor::Botao(q != Querendo::default())));
    v
}

/// As ligadas, e onde a tela `i` está entre elas.
fn das_ligadas(telas: &[Tela], i: usize) -> (Vec<RECT>, usize) {
    let r = telas.iter().filter(|t| t.ligada()).map(|t| t.m.rect).collect();
    (r, telas.iter().take(i).filter(|t| t.ligada()).count())
}

fn lado_atual(telas: &[Tela], i: usize) -> Option<Lado> {
    let (r, i) = das_ligadas(telas, i);
    lado_de(&r, i)
}

/// O modo vizinho: outra resolução com a mesma taxa (ou a maior dela), ou outra taxa na mesma resolução.
fn vizinho(modos: &[Mode], de: Mode, linha: Linha, passo: i32) -> Mode {
    let anda = |n: usize, i: usize| (i as i32 + passo).clamp(0, n as i32 - 1) as usize;
    if linha == Linha::Taxa {
        // Da menor para a maior: a direita aumenta.
        let mut v: Vec<Mode> = modos.iter().copied().filter(|m| (m.width, m.height) == (de.width, de.height)).collect();
        v.sort_by_key(|m| m.hz);
        return v.iter().position(|m| m.hz == de.hz).map_or(de, |i| v[anda(v.len(), i)]);
    }
    let mut t: Vec<(u32, u32)> = modos.iter().map(|m| (m.width, m.height)).collect();
    t.sort_unstable();
    t.dedup();
    let Some(i) = t.iter().position(|t| *t == (de.width, de.height)) else { return de };
    let nova = t[anda(t.len(), i)];
    let dela = || modos.iter().copied().filter(|m| (m.width, m.height) == nova);
    dela().find(|m| m.hz == de.hz).or_else(|| dela().max_by_key(|m| m.hz)).unwrap_or(de)
}

/// As telas em miniatura: as ligadas como estão no Windows, e as desligadas numa coluna à direita.
fn mapa(telas: &[Tela], i: usize, lado: Option<Lado>, area: Rect) -> Vec<Rect> {
    let fora = telas.iter().filter(|t| !t.ligada()).count();
    let (mut r, dela) = das_ligadas(telas, i);
    if let (Some(l), true) = (lado, telas.get(i).is_some_and(Tela::ligada)) {
        r = ao_lado(&r, dela, l);
    }
    let vao = area.h * 0.06;
    let coluna = if fora > 0 { area.w * 0.24 } else { 0. };
    let a = rect(area.x, area.y, area.w - coluna, area.h);
    let lim = r.iter().fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |b, r| (b.0.min(r.left), b.1.min(r.top), b.2.max(r.right), b.3.max(r.bottom)));
    let (lw, lh) = ((lim.2.saturating_sub(lim.0)).max(1) as f32, (lim.3.saturating_sub(lim.1)).max(1) as f32);
    let e = (a.w / lw).min(a.h / lh);
    let (x0, y0) = (a.x + (a.w - lw * e) / 2., a.y + (a.h - lh * e) / 2.);
    let mut ligadas = r.into_iter();
    let (alto, mut n) = (((area.h + vao) / fora.max(1) as f32 - vao).min(area.h * 0.5), 0);
    telas
        .iter()
        .map(|t| {
            if t.ligada() {
                let r = ligadas.next().unwrap_or_default();
                let m = vao / 4.;
                return rect(x0 + (r.left - lim.0) as f32 * e, y0 + (r.top - lim.1) as f32 * e, (r.right - r.left) as f32 * e, (r.bottom - r.top) as f32 * e).inset(m, m);
            }
            n += 1;
            rect(area.right() - coluna + vao, area.y + (alto + vao) * (n - 1) as f32, coluna - vao, alto)
        })
        .collect()
}

/* ---------------- o painel ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Onde {
    Tela(usize),
    Linha(usize),
}

struct Painel {
    hwnd: HWND,
    _alvo: DesktopWindowTarget,
    vidro: Glass,
    folha: Layer,
    gota: Gota,
    anel: Gota,
    fontes: Fontes,
    ancora: Ancora,
    k: f32,
    /// Onde a janela está.
    janela: RECT,
    telas: Vec<Tela>,
    qual: usize,
    quer: Querendo,
    foco: Option<Onde>,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    controle: bool,
    recado: String,
    volta: usize,
    aberto_em: Instant,
}

thread_local! {
    static PAINEL: RefCell<Option<Painel>> = const { RefCell::new(None) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
}

fn com<T>(f: impl FnOnce(&mut Painel) -> T) -> Option<T> {
    PAINEL.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn aberto() -> bool {
    ABERTO.load(Ordering::Acquire) != 0
}

/// Esta janela é a do painel aberto? De qualquer thread.
pub fn e_ele(h: usize) -> bool {
    h != 0 && ABERTO.load(Ordering::Acquire) == h
}

/// Aberto pela barra desta tela?
pub fn na_tela(tela: isize) -> bool {
    aberto() && PAINEL.with(|p| p.try_borrow().is_ok_and(|p| p.as_ref().is_some_and(|p| p.ancora.tela == tela)))
}

fn avisar() {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), CHEGOU, WPARAM(0), LPARAM(0));
        }
    }
}

/// Faz `f` fora daqui e lê as telas de novo. `false`: ainda há outra coisa andando.
fn trabalhar(f: impl FnOnce() -> Option<Recado> + Send + 'static) -> bool {
    if OCUPADO.swap(true, Ordering::AcqRel) {
        return false;
    }
    let feito = std::thread::Builder::new().name("matrix-telas".into()).spawn(move || {
        let r = f();
        let lidas = ler();
        let mut v = CHEGARAM.lock().unwrap_or_else(|e| e.into_inner());
        v.push(Volta::Lidas(lidas));
        v.extend(r.map(Volta::Feito));
        drop(v);
        OCUPADO.store(false, Ordering::Release);
        avisar();
    });
    if feito.is_err() {
        OCUPADO.store(false, Ordering::Release);
    }
    feito.is_ok()
}

/// Abre o painel acima da barra; se estava aberto, fecha. `false`: sem o compositor não há painel.
pub fn abrir(ancora: Ancora) -> bool {
    if aberto() {
        fechar();
        return true;
    }
    encerrar();
    CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).clear();
    // As ligadas saem na hora; a lista de modos e as desligadas chegam em seguida.
    let telas = crate::monitors::list().into_iter().map(|m| Tela { m, ..Default::default() }).collect();
    let p = match unsafe { Painel::novo(ancora, telas) } {
        Ok(p) => p,
        Err(e) => {
            eprintln!("telas: o painel não montou ({e})");
            return false;
        }
    };
    let h = p.hwnd;
    PAINEL.with(|c| *c.borrow_mut() = Some(p));
    ABERTO.store(h.0 as usize, Ordering::Release);
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        com(Painel::entrar);
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            crate::barra_console::tomar_frente(h);
        }
    }
    crate::barra_console::repintar_todas();
    trabalhar(|| None);
    true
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
    let era = ABERTO.swap(0, Ordering::AcqRel);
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
        ABERTO.store(era, Ordering::Release);
    }
    crate::barra_console::repintar_todas();
    r
}

/// Solta tudo. A janela sai fora do empréstimo: o Windows a chama ao destruí-la.
fn encerrar() {
    if let Some(p) = PAINEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        let h = p.hwnd;
        drop(p);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// Algumas vezes por segundo: a frente foi para outro lugar sem a janela ser avisada?
pub fn vigiar() {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 && unsafe { GetForegroundWindow() }.0 as usize != h && com(|p| p.aberto_em.elapsed() > FOLGA_DA_FRENTE).unwrap_or(false) {
        fechar();
    }
}

pub fn destruir() {
    ABERTO.store(0, Ordering::Release);
    encerrar();
}

/// O pedido não pôde ser feito agora: o painel diz por quê.
pub fn dizer(recado: &str) {
    com(|p| {
        p.recado = recado.into();
        p.repintar();
    });
}

unsafe fn criar(janela: RECT) -> Result<HWND> {
    let instancia = GetModuleHandleW(None)?;
    let classe = w!("matrix-telas");
    if !CLASSE.replace(true) {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
    }
    let (w, h) = (janela.right - janela.left, janela.bottom - janela.top);
    let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    let j = CreateWindowExW(ex, classe, w!("Telas do Matrix"), WS_POPUP, janela.left, janela.top, w, h, None, None, instancia, None)?;
    crate::iniciar::enfeitar(j);
    Ok(j)
}

fn altura(linhas: usize, k: f32) -> f32 {
    (TITULO + MAPA + 16. + LINHA * linhas as f32 + RODAPE) * k
}

fn dentro(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom()
}

impl Painel {
    unsafe fn novo(ancora: Ancora, telas: Vec<Tela>) -> Result<Painel> {
        let gfx = compositor().ok_or(Error::from(E_FAIL))?;
        let k = (ancora.faixa.bottom - ancora.faixa.top) as f32 / ALTURA;
        let b = (BORDA * k).round() as i32;
        let (w, h) = ((LARGURA * k).round() as i32, altura(LINHAS_MAX, k).round() as i32);
        let folga = (10. * k).round() as i32;
        let esquerda = ancora.tudo.left + folga;
        let x = (ancora.botao - w / 2).clamp(esquerda, (ancora.tudo.right - folga - w).max(esquerda));
        let baixo = ancora.faixa.top - folga;
        let janela = RECT { left: x - b, top: baixo - h - b, right: x + w + b, bottom: baixo + b };
        let hwnd = criar(janela)?;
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
            Ok((alvo, vidro, folha, gota, anel))
        })();
        let (_alvo, vidro, folha, gota, anel) = feito.inspect_err(|_: &Error| {
            let _ = DestroyWindow(hwnd);
        })?;
        let mut fontes = Fontes::default();
        fontes.acertar((k * ALTURA).round() as i32);
        // Começa na tela em que a pessoa está.
        let qual = telas.iter().position(|t| t.m.rect == ancora.tudo).unwrap_or(0);
        let controle = crate::mouse_controle::controle_em_uso();
        let mut p = Painel {
            hwnd,
            _alvo,
            vidro,
            folha,
            gota,
            anel,
            fontes,
            k,
            janela,
            telas,
            qual,
            quer: Querendo::default(),
            foco: controle.then_some(Onde::Linha(0)),
            sobre: None,
            apertou: None,
            controle,
            recado: String::new(),
            volta: ancora.volta,
            aberto_em: Instant::now(),
            ancora,
        };
        p.repintar();
        Ok(p)
    }

    /// Nasce do ícone da barra.
    fn entrar(&mut self) {
        let de = ((self.ancora.botao - self.janela.left) as f32, (self.ancora.faixa.top - self.janela.top) as f32);
        let _ = self.vidro.pop_in(de, movimento().popover());
    }

    fn linhas(&self) -> Vec<(Linha, String, Valor)> {
        linhas(&self.telas, self.qual, self.quer)
    }

    /// O painel na janela: encostado embaixo, e tão alto quanto as linhas pedem.
    fn lugar(&self) -> Rect {
        let k = self.k;
        let b = (BORDA * k).round();
        let (w, h) = ((LARGURA * k).round(), altura(self.linhas().len(), k).round());
        rect(b, (self.janela.bottom - self.janela.top) as f32 - b - h, w, h)
    }

    /// Onde fica cada tela do mapa, na janela.
    fn mapa(&self) -> Vec<Rect> {
        let (l, k) = (self.lugar(), self.k);
        mapa(&self.telas, self.qual, self.quer.lado, rect(l.x + MARGEM * k, l.y + (TITULO + 6.) * k, l.w - 2. * MARGEM * k, MAPA * k))
    }

    fn linha(&self, i: usize) -> Rect {
        let (l, k) = (self.lugar(), self.k);
        rect(l.x + 8. * k, l.y + (TITULO + MAPA + 16. + LINHA * i as f32) * k, l.w - 16. * k, LINHA * k)
    }

    /// A parte da linha em que se escolhe: a metade esquerda dela volta, a direita avança.
    fn escolha(&self, i: usize) -> Rect {
        let r = self.linha(i);
        let w = 200. * self.k;
        rect(r.right() - w - 6. * self.k, r.y, w, r.h)
    }

    fn em(&self, p: (f32, f32)) -> Option<Onde> {
        if let Some(i) = self.mapa().iter().position(|r| dentro(r, p)) {
            return Some(Onde::Tela(i));
        }
        (0..self.linhas().len()).find(|i| dentro(&self.linha(*i), p)).map(Onde::Linha)
    }

    fn quadro(&self, o: Onde) -> Option<Rect> {
        match o {
            Onde::Tela(i) => self.mapa().get(i).map(|r| r.inset(-3. * self.k, -3. * self.k)),
            Onde::Linha(i) => (i < self.linhas().len()).then(|| self.linha(i)),
        }
    }

    /// O mouse acende onde está; o controle e o teclado, onde o foco está.
    fn acender(&mut self) {
        let m = movimento();
        let sobre = self.sobre.filter(|_| !self.controle).and_then(|o| self.quadro(o));
        let foco = self.foco.filter(|_| self.controle).and_then(|o| self.quadro(o));
        for (g, r) in [(&mut self.gota, sobre), (&mut self.anel, foco)] {
            let _ = match r {
                Some(r) => g.ir(r, &m),
                None => g.sumir(&m),
            };
        }
    }

    fn repintar(&mut self) {
        let ultima = self.linhas().len().saturating_sub(1);
        if let Some(Onde::Linha(i)) = &mut self.foco {
            *i = (*i).min(ultima);
        }
        let l = self.lugar();
        let era = self.vidro.target().rect;
        if era != l {
            let _ = self.vidro.move_to(Shape { rect: l, radius: RAIO * self.k }, movimento().follow().filter(|_| era.w > 0.));
        }
        if let Err(e) = self.pintar(l) {
            eprintln!("telas: não pintou ({e})");
        }
        self.acender();
    }

    fn pintar(&self, l: Rect) -> Result<()> {
        let k = self.k;
        let cores = self.ancora.cores;
        let (mapa, linhas) = (self.mapa(), self.linhas());
        let na_folha = |r: Rect| rect(r.x - l.x, r.y - l.y, r.w, r.h);
        let letra = |p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color, meio: bool| {
            if let Some(b) = escrever(f, s, r.w as i32, r.h as i32, cor, meio) {
                p.image_at(&b, r.x.round(), r.y.round());
            }
        };
        self.folha.visual.SetOffset(Vector3 { X: l.x, Y: l.y, Z: 0. })?;
        self.folha.paint(l.w, l.h, 1., |p| {
            let nome = self.telas.get(self.qual).map_or("Telas", |t| t.m.name.as_str());
            letra(p, self.fontes.normal, nome, rect(MARGEM * k, 6. * k, l.w - 2. * MARGEM * k, TITULO * k), cores.texto, false);
            for (i, (t, r)) in self.telas.iter().zip(&mapa).enumerate() {
                let r = na_folha(*r);
                let (dela, raio) = (i == self.qual, 6. * k);
                p.fill(r, raio, if dela { cores.acento.alpha(0.34) } else { Color::WHITE.alpha(if t.ligada() { 0.16 } else { 0.05 }) });
                p.stroke(r, raio, if dela { 2. * k } else { 1. }, if dela { cores.acento } else { Color::WHITE.alpha(0.3) });
                let numero = rect(r.x, r.y + r.h * 0.5 - 20. * k, r.w, 22. * k);
                letra(p, self.fontes.normal, &(i + 1).to_string(), numero, cores.texto, true);
                let baixo = if !t.ligada() { "Desligada" } else if t.m.primary { "Principal" } else { "" };
                letra(p, self.fontes.pequena, baixo, rect(r.x + 2. * k, r.y + r.h * 0.5 + 2. * k, r.w - 4. * k, 18. * k), cores.texto.alpha(0.75), true);
            }
            for (i, (linha, titulo, valor)) in linhas.iter().enumerate() {
                let r = na_folha(self.linha(i));
                let x = r.x + (MARGEM - 8.) * k;
                match valor {
                    Valor::Botao(aceso) => {
                        let r = r.inset(4. * k, 4. * k);
                        p.fill(r, 10. * k, if *aceso { cores.acento.alpha(0.85) } else { Color::WHITE.alpha(0.08) });
                        letra(p, self.fontes.normal, titulo, r, if *aceso { Color::BLACK.alpha(0.9) } else { cores.fraco }, true);
                    }
                    Valor::Escolha(v) => {
                        letra(p, self.fontes.normal, titulo, rect(x, r.y, r.w * 0.5, r.h), cores.texto, false);
                        let e = na_folha(self.escolha(i));
                        let agora = self.telas.get(self.qual).map(Tela::modo);
                        let outro = |f: fn(Mode) -> (u32, u32)| self.quer.modo.is_some_and(|m| Some(f(m)) != agora.map(f));
                        let mudou = match linha {
                            Linha::Posicao => self.quer.lado.is_some(),
                            Linha::Taxa => outro(|m| (m.hz, 0)),
                            _ => outro(|m| (m.width, m.height)),
                        };
                        letra(p, self.fontes.normal, v, e, if mudou { cores.acento } else { cores.texto }, true);
                        let seta = 26. * k;
                        // As setas do Windows: ChevronLeft e ChevronRight.
                        letra(p, self.fontes.sinal, "\u{E76B}", rect(e.x, e.y, seta, e.h), cores.fraco, true);
                        letra(p, self.fontes.sinal, "\u{E76C}", rect(e.right() - seta, e.y, seta, e.h), cores.fraco, true);
                    }
                    Valor::Chave(ligada) => {
                        letra(p, self.fontes.normal, titulo, rect(x, r.y, r.w * 0.6, r.h), cores.texto, false);
                        let (w, h) = (42. * k, 22. * k);
                        let c = rect(r.right() - w - 14. * k, r.y + (r.h - h) / 2., w, h);
                        p.fill(c, h / 2., if *ligada { cores.acento } else { Color::WHITE.alpha(0.18) });
                        let d = h - 6. * k;
                        let bola = rect(if *ligada { c.right() - d - 3. * k } else { c.x + 3. * k }, c.y + 3. * k, d, d);
                        p.fill(bola, d / 2., if *ligada { Color::BLACK.alpha(0.85) } else { Color::WHITE.alpha(0.85) });
                    }
                }
            }
            let pe = match self.recado.as_str() {
                "" if self.controle => "Direcional: escolher   A: mudar   B: voltar",
                r => r,
            };
            letra(p, self.fontes.pequena, pe, rect(MARGEM * k, l.h - RODAPE * k, l.w - 2. * MARGEM * k, (RODAPE - 6.) * k), cores.texto.alpha(0.7), false);
        })
    }

    fn escolher_tela(&mut self, i: usize) {
        if i < self.telas.len() && i != self.qual {
            self.qual = i;
            self.quer = Querendo::default();
            self.recado.clear();
        }
    }

    /// Esquerda e direita numa linha.
    fn passar(&mut self, i: usize, passo: i32) {
        let Some((linha, _, Valor::Escolha(_))) = self.linhas().get(i).cloned() else { return };
        let Some(t) = self.telas.get(self.qual) else { return };
        self.recado.clear();
        match linha {
            Linha::Posicao => {
                let agora = lado_atual(&self.telas, self.qual);
                let de = self.quer.lado.or(agora).and_then(|l| Lado::TODOS.iter().position(|x| *x == l));
                let para = de.map_or(if passo > 0 { 0 } else { 3 }, |d| d as i32 + passo).rem_euclid(4) as usize;
                self.quer.lado = Some(Lado::TODOS[para]).filter(|p| Some(*p) != agora);
            }
            _ if t.modos.is_empty() => self.recado = "Lendo os modos desta tela…".into(),
            _ => {
                let novo = vizinho(&t.modos, self.quer.modo.unwrap_or(t.modo()), linha, passo);
                self.quer.modo = Some(novo).filter(|m| *m != t.modo());
            }
        }
        self.repintar();
    }

    /// O A, o Enter ou o clique numa linha. Devolve o que é do laço fazer.
    fn usar(&mut self, i: usize) -> Option<Acao> {
        let (linha, _, _) = self.linhas().get(i)?.clone();
        let t = self.telas.get(self.qual)?.clone();
        let id = t.m.id.clone();
        self.recado.clear();
        let pedido: Box<dyn FnOnce() -> Recado + Send> = match linha {
            Linha::Posicao | Linha::Aplicar if self.quer.lado.is_some() => {
                let lado = self.quer.lado?;
                Box::new(move || crate::monitors::posicionar(&id, lado, false).map(|_| "Posição trocada".into()))
            }
            Linha::Resolucao | Linha::Taxa | Linha::Aplicar if self.quer.modo.is_some() => {
                return self.quer.modo.map(|modo| Acao::TrocarModo { tela: t.m.gdi.clone(), modo });
            }
            Linha::Aplicar => {
                self.recado = "Escolha antes outra resolução ou taxa".into();
                self.repintar();
                return None;
            }
            Linha::Resolucao | Linha::Taxa | Linha::Posicao => {
                self.passar(i, 1);
                return None;
            }
            Linha::Hdr => {
                let quer = !t.hdr?;
                Box::new(move || crate::monitor_activation::mudar_hdr(&t.m, quer, false).map(|_| if quer { "HDR ligado" } else { "HDR desligado" }.into()))
            }
            Linha::Principal if t.m.primary => {
                self.recado = "Esta já é a principal. Para mudar, escolha outra tela".into();
                self.repintar();
                return None;
            }
            Linha::Principal => Box::new(move || crate::monitors::make_primary(&t.m).map(|_| format!("{} é a principal", t.m.name))),
            Linha::Ligada if t.ligada() => Box::new(move || {
                let console = crate::settings::load().monitor;
                let console = crate::monitors::chosen(&crate::monitors::list(), &console).map(|m| m.id).unwrap_or_default();
                crate::monitor_activation::disable(&id, &console, false).map(|_| format!("{} desligada", t.m.name))
            }),
            Linha::Ligada => Box::new(move || crate::monitor_activation::enable(&id, false).map(|_| format!("{} ligada", t.m.name))),
        };
        self.recado = if trabalhar(move || Some(pedido())) { "Mudando…" } else { "Espere um instante" }.into();
        self.repintar();
        None
    }

    fn andar(&mut self, dx: i32, dy: i32) {
        self.controle = true;
        let n = self.linhas().len() as i32;
        match self.foco {
            None => self.foco = Some(Onde::Linha(0)),
            Some(Onde::Tela(_)) if dy > 0 => self.foco = Some(Onde::Linha(0)),
            Some(Onde::Tela(i)) => {
                let i = (i as i32 + dx).clamp(0, (self.telas.len() as i32 - 1).max(0)) as usize;
                self.escolher_tela(i);
                self.foco = Some(Onde::Tela(i));
            }
            Some(Onde::Linha(i)) if dx != 0 => return self.passar(i, dx),
            Some(Onde::Linha(0)) if dy < 0 && self.telas.len() > 1 => self.foco = Some(Onde::Tela(self.qual)),
            Some(Onde::Linha(i)) => self.foco = Some(Onde::Linha((i as i32 + dy).clamp(0, (n - 1).max(0)) as usize)),
        }
        self.repintar();
    }

    fn aceitar(&mut self) -> Option<Acao> {
        match self.foco? {
            Onde::Tela(_) => {
                self.andar(0, 1);
                None
            }
            Onde::Linha(i) => self.usar(i),
        }
    }

    /// O B e o Esc: primeiro desfazem a escolha que ainda não vale. `true`: fechar.
    fn voltar(&mut self) -> bool {
        if self.quer == Querendo::default() {
            return true;
        }
        self.quer = Querendo::default();
        self.repintar();
        false
    }

    /// As telas chegaram. `true`: a deste painel mudou de lugar ou sumiu, e ele fecha.
    fn chegou(&mut self) -> bool {
        let id = self.telas.get(self.qual).map(|t| t.m.id.clone()).unwrap_or_default();
        for v in std::mem::take(&mut *CHEGARAM.lock().unwrap_or_else(|e| e.into_inner())) {
            match v {
                Volta::Lidas(t) if !t.is_empty() => {
                    self.telas = t;
                    self.qual = self.telas.iter().position(|t| t.m.e_a(&id)).unwrap_or(0);
                }
                Volta::Lidas(_) => {}
                Volta::Feito(r) => {
                    if r.is_ok() {
                        self.quer.lado = None;
                    }
                    self.recado = r.unwrap_or_else(|e| e);
                }
            }
        }
        if !self.telas.iter().any(|t| t.m.rect == self.ancora.tudo) {
            return true;
        }
        self.repintar();
        false
    }
}

impl Drop for Painel {
    fn drop(&mut self) {
        unsafe { self.fontes.soltar() };
    }
}

/* ---------------- o controle ---------------- */

/// Um botão do controle com o painel aberto. Devolve o que o laço deve fazer.
pub fn entrada(kind: crate::input::Kind) -> Option<Acao> {
    use crate::input::{Direction, Kind};
    crate::mouse_controle::anotar_uso();
    crate::barra_console::marcar_controle();
    let (acao, fecha) = com(|p| {
        p.controle = true;
        match kind {
            Kind::Move(Direction::Left) => p.andar(-1, 0),
            Kind::Move(Direction::Right) => p.andar(1, 0),
            Kind::Move(Direction::Up) => p.andar(0, -1),
            Kind::Move(Direction::Down) => p.andar(0, 1),
            Kind::TabPrev | Kind::TabNext if p.telas.len() > 1 => {
                let n = p.telas.len();
                p.escolher_tela((p.qual + if kind == Kind::TabNext { 1 } else { n - 1 }) % n);
                p.repintar();
            }
            Kind::Accept => return (p.aceitar(), false),
            Kind::Back => return (None, p.voltar()),
            _ => {}
        }
        (None, false)
    })?;
    if fecha {
        fechar();
    }
    acao
}

/* ---------------- o mouse e o teclado ---------------- */

fn ponto(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32)
}

/// O botão do mouse subiu em `onde`. Devolve o que o laço deve fazer, e se o clique foi fora do painel.
fn clicou(p: &mut Painel, onde: (f32, f32)) -> (Option<Acao>, bool) {
    let apertou = p.apertou.take();
    p.controle = false;
    // Só vale o que desceu e subiu no mesmo lugar.
    let Some(o) = p.em(onde).filter(|o| Some(*o) == apertou) else {
        // A sombra do painel também é da janela dele.
        return (None, apertou.is_none() && !dentro(&p.lugar(), onde));
    };
    match o {
        Onde::Tela(i) => {
            p.escolher_tela(i);
            p.repintar();
            (None, false)
        }
        Onde::Linha(i) if matches!(p.linhas().get(i), Some((_, _, Valor::Escolha(_)))) => {
            let e = p.escolha(i);
            p.passar(i, if onde.0 >= e.x && onde.0 < e.x + e.w / 2. { -1 } else { 1 });
            (None, false)
        }
        Onde::Linha(i) => (p.usar(i), false),
    }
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
            let mut fecha = false;
            let acao = com(|p| {
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_LEFT => p.andar(-1, 0),
                    VK_RIGHT => p.andar(1, 0),
                    VK_UP => p.andar(0, -1),
                    VK_DOWN => p.andar(0, 1),
                    VK_RETURN | VK_SPACE => return p.aceitar(),
                    VK_ESCAPE => fecha = p.voltar(),
                    _ => {}
                }
                None
            });
            if fecha {
                fechar();
            }
            acao.flatten().into_iter().for_each(crate::barra_console::pedir_acao);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let onde = ponto(lp);
            com(|p| {
                let sobre = p.em(onde);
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
        WM_LBUTTONUP => {
            let (acao, fora) = com(|p| clicou(p, ponto(lp))).unwrap_or_default();
            if fora {
                fechar();
            }
            acao.into_iter().for_each(crate::barra_console::pedir_acao);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let passo = ((wp.0 >> 16) as u16 as i16 as i32).signum();
            com(|p| {
                if let Some(Onde::Linha(i)) = p.sobre {
                    p.passar(i, passo);
                }
            });
            return LRESULT(0);
        }
        CHEGOU => {
            if com(Painel::chegou) == Some(true) {
                fechar();
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == RELOGIO_DO_FIM => {
            let _ = KillTimer(h, RELOGIO_DO_FIM);
            if !aberto() {
                encerrar();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tela(x: i32, y: i32, w: i32, h: i32, hz: u32) -> Tela {
        let m = Monitor { id: format!("{x},{y}"), rect: RECT { left: x, top: y, right: x + w, bottom: y + h }, hz, primary: w > 0 && (x, y) == (0, 0), ..Default::default() };
        Tela { m, modos: Vec::new(), hdr: None }
    }
    fn quais(t: &[Tela], i: usize, q: Querendo) -> Vec<Linha> {
        linhas(t, i, q).into_iter().map(|l| l.0).collect()
    }

    #[test]
    fn cada_tela_so_mostra_o_que_da_para_mudar_nela() {
        use Linha::*;
        let mut uma = vec![tela(0, 0, 3840, 2160, 240)];
        assert_eq!(quais(&uma, 0, Querendo::default()), [Resolucao, Taxa, Aplicar], "sozinha, não se desliga nem se move");
        uma[0].hdr = Some(true);
        assert_eq!(quais(&uma, 0, Querendo::default()), [Resolucao, Taxa, Hdr, Aplicar]);
        // Escolher não pode mudar o tamanho do painel: as linhas andariam debaixo do mouse.
        let escolhido = Querendo { modo: Some(Mode { width: 2560, height: 1440, hz: 240 }), lado: None };
        assert_eq!(quais(&uma, 0, escolhido), quais(&uma, 0, Querendo::default()));
        assert_eq!(linhas(&uma, 0, Querendo::default()).last().unwrap().2, Valor::Botao(false));
        assert_eq!(linhas(&uma, 0, escolhido).last().unwrap().2, Valor::Botao(true));
        let duas = vec![uma[0].clone(), tela(3840, 0, 1920, 1080, 60), Tela::default()];
        let q = Querendo { modo: Some(Mode { width: 1920, height: 1080, hz: 120 }), lado: Some(Lado::Cima) };
        assert_eq!(quais(&duas, 0, q), [Resolucao, Taxa, Hdr, Posicao, Principal, Ligada, Aplicar]);
        assert!(quais(&duas, 0, q).len() <= LINHAS_MAX, "não cabe no painel");
        assert_eq!(quais(&duas, 2, Querendo::default()), [Ligada], "a desligada só se liga");
        assert_eq!(quais(&duas, 9, q), []);
        // Os dois escolhidos: primeiro o lugar, depois o modo.
        assert_eq!(linhas(&duas, 1, q).last().unwrap().1, "Mover: em cima");
        assert_eq!(linhas(&duas, 1, Querendo { lado: None, ..q }).last().unwrap().1, "Testar 1920 × 1080 · 120 Hz");
    }

    #[test]
    fn a_resolucao_leva_a_taxa_e_para_nas_pontas() {
        let m = |width, height, hz| Mode { width, height, hz };
        let modos = [m(3840, 2160, 240), m(3840, 2160, 60), m(2560, 1440, 240), m(2560, 1440, 120), m(1920, 1080, 120)];
        let v = |de, l, p| vizinho(&modos, de, l, p);
        assert_eq!(v(m(3840, 2160, 240), Linha::Resolucao, -1), m(2560, 1440, 240), "a mesma taxa");
        assert_eq!(v(m(2560, 1440, 240), Linha::Resolucao, -1), m(1920, 1080, 120), "sem ela, a maior");
        assert_eq!(v(m(1920, 1080, 120), Linha::Resolucao, -1), m(1920, 1080, 120));
        assert_eq!(v(m(3840, 2160, 240), Linha::Taxa, -1), m(3840, 2160, 60));
        assert_eq!(v(m(3840, 2160, 240), Linha::Taxa, 1), m(3840, 2160, 240));
        // Um modo que a lista não tem (a tela girada, uma taxa de fora): fica onde está.
        assert_eq!(v(m(999, 999, 60), Linha::Resolucao, 1), m(999, 999, 60));
    }

    #[test]
    fn o_mapa_cabe_e_nada_fica_por_cima_de_nada() {
        let area = rect(20., 40., 800., 240.);
        let telas = [tela(0, 0, 3840, 2160, 240), tela(-1080, -400, 1080, 1920, 60), tela(3840, 500, 1920, 1080, 60), Tela::default(), Tela::default()];
        for n in 1..=5 {
            for lado in [None, Some(Lado::Cima), Some(Lado::Esquerda)] {
                let v = mapa(&telas[..n], 0, lado, area);
                assert_eq!(v.len(), n);
                for (i, r) in v.iter().enumerate() {
                    let cabe = r.x >= area.x - 0.1 && r.y >= area.y - 0.1 && r.right() <= area.right() + 0.1 && r.bottom() <= area.bottom() + 0.1;
                    assert!(cabe && r.w > 8. && r.h > 8., "{n} {lado:?} {r:?}");
                    for o in &v[..i] {
                        assert!(r.x >= o.right() || o.x >= r.right() || r.y >= o.bottom() || o.y >= r.bottom(), "{n} {lado:?}: {r:?} em cima de {o:?}");
                    }
                }
            }
        }
        assert!(mapa(&[], 0, None, area).is_empty());
    }

    /// Só lê: nenhuma tela muda.
    #[test]
    #[ignore = "lê as telas deste PC"]
    fn as_telas_deste_pc() {
        let t = Instant::now();
        let v = ler();
        println!("{:?} para ler", t.elapsed());
        for t in &v {
            println!("{} {} modos={} hdr={:?} principal={}", t.m.name, t.modo().label(), t.modos.len(), t.hdr, t.m.primary);
            if t.ligada() {
                assert!(t.modos.contains(&t.modo()), "o modo de agora não está na lista");
            }
        }
        assert!(v.iter().any(Tela::ligada));
    }
}
