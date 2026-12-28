//! O GERENCIADOR DE TAREFAS EM VIDRO, que abre no ícone de pulso da barra (`barra_console`): cada programa numa
//! linha, com o processador, a memória e a placa de vídeo dele, na ordem da coluna escolhida.
//!
//! SÓ LÊ ENQUANTO ESTÁ ABERTO. Uma thread nasce com ele, pergunta ao Windows uma vez por segundo
//! (`processos_nt`, `placa_processos`) e acaba com ele. A barra não espera por ela, e só se pinta de novo quando
//! algo que se vê mudou.
//!
//! FECHAR EM DOIS TEMPOS. O primeiro aperto é o X das janelas: o programa ainda pergunta se salva. O segundo, no
//! mesmo programa, encerra os processos que estavam na lista no primeiro, conferidos pelo PID e pela hora em que
//! nasceram. O que é do Windows, dos anti-cheat ou do Matrix não se encerra (`processos::intocavel`).
//!
//! AS LINHAS NÃO FOGEM DO DEDO. Os números mudam a cada segundo e a ordem com eles; enquanto alguém aponta para
//! uma linha, cada uma fica onde está. O foco é do programa, e não do lugar.
use crate::barra_console::Ancora;
use crate::barra_vidro::{compositor, do_icone, escrever, escrever_assim, movimento, Fontes, Gota, ALTURA};
use crate::painel_pc::memoria;
use crate::placa_processos::{Placas, Uso};
use crate::processos::{encerrar_vistos, Medidor, Programa, Resumo};
use crate::processos_nt::{abrir as abrir_processo, Leitor, Quem};
use crate::smooth::cores::Color;
use crate::smooth::gfx::Layer;
use crate::smooth::pincel::Painter;
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Numerics::Vector3;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::ContainerVisual;

const SAIU: u32 = 0x02A3;
/// Da thread que lê: há uma leitura nova, ou o recado do que se pediu.
const CHEGOU: u32 = WM_APP + 0x52;
/// Da thread dos ícones.
const CHEGOU_ICONE: u32 = WM_APP + 0x53;
const RELOGIO_DO_FIM: usize = 0x5672;
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);
/// Uma leitura por segundo, como no do Windows; a segunda vem logo, porque a primeira não tem com o que comparar.
const CADA: Duration = Duration::from_secs(1);
const LOGO: Duration = Duration::from_millis(300);
/// Quanto a ordem espera depois do último toque no controle.
const PARADA: Duration = Duration::from_secs(3);
/// O segundo aperto: nem o mesmo dedo batendo duas vezes, nem um de muito depois.
const SEM_QUERER: Duration = Duration::from_millis(500);
const ESQUECE: Duration = Duration::from_secs(10);

/// As medidas, nas unidades da barra.
const LARGURA: f32 = 660.;
const MARGEM: f32 = 16.;
const TITULO: f32 = 34.;
const COLUNAS: f32 = 34.;
const LINHA: f32 = 46.;
const RODAPE: f32 = 36.;
const RAIO: f32 = 24.;
const BORDA: f32 = 40.;
const LARGA: f32 = 92.;
const ICONE: f32 = 26.;
const LINHAS: usize = 9;

static ABERTO: AtomicUsize = AtomicUsize::new(0);
static CHEGARAM: Mutex<Vec<Volta>> = Mutex::new(Vec::new());

/* ---------------- o que há para mostrar ---------------- */

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Ordem {
    #[default]
    Processador,
    Memoria,
    Placa,
}

impl Ordem {
    const TODAS: [Ordem; 3] = [Ordem::Processador, Ordem::Memoria, Ordem::Placa];
    fn nome(self) -> &'static str {
        ["Processador", "Memória", "Placa"][self as usize]
    }
    fn vizinha(self, passo: i32) -> Ordem {
        Self::TODAS[(self as i32 + passo).rem_euclid(3) as usize]
    }
}

/// Um programa: o que `processos` sabe dele, a placa de vídeo e as janelas.
#[derive(Clone, Debug, Default, PartialEq)]
struct Linha {
    p: Programa,
    /// De 0 a 100.
    placa: f32,
    na_placa: u64,
    /// Cada janela, e de quem ela é.
    janelas: Vec<(usize, Quem)>,
}

impl Linha {
    fn chave(&self) -> String {
        self.p.exe.to_lowercase()
    }
    /// O segundo aperto encerra? O Explorer é a área de trabalho: dele, só as janelas.
    fn encerra(&self) -> bool {
        !self.p.protegido && crate::alternar::pode_forcar(&self.p.exe)
    }
    fn detalhe(&self, ordem: Ordem) -> String {
        let mut v = Vec::new();
        if !self.p.titulo.is_empty() {
            v.push(self.p.titulo.clone());
        }
        if self.p.pids.len() > 1 {
            v.push(format!("{} processos", self.p.pids.len()));
        }
        if ordem == Ordem::Placa && self.na_placa >= 1 << 20 {
            v.push(format!("{} na placa", memoria(self.na_placa)));
        }
        if self.p.disco >= 100_000 {
            v.push(format!("disco {:.1} MB/s", self.p.disco as f64 / 1e6).replace('.', ","));
        }
        if v.is_empty() {
            v.push(if self.p.protegido { "Do sistema" } else { "Em segundo plano" }.into());
        }
        v.join("  ·  ")
    }
}

/// Junta a placa e as janelas de cada processo no programa dele.
fn juntar(r: &mut Resumo, usos: &HashMap<Quem, Uso>, janelas: &HashMap<u32, Vec<(usize, String)>>) -> Vec<Linha> {
    std::mem::take(&mut r.programas)
        .into_iter()
        .map(|p| {
            let mut motores: Vec<f32> = Vec::new();
            let mut na_placa = 0;
            for u in p.quem.iter().filter_map(|q| usos.get(q)) {
                motores.resize(motores.len().max(u.motores.len()), 0.);
                motores.iter_mut().zip(&u.motores).for_each(|(a, b)| *a += b);
                na_placa += u.memoria;
            }
            let janelas = p.quem.iter().flat_map(|q| janelas.get(&q.pid).into_iter().flatten().map(|j| (j.0, *q))).collect();
            Linha { placa: (Uso::do_mais_ocupado(&motores) * 1000.).round() / 10., na_placa, janelas, p }
        })
        .collect()
}

/// O mais pesado no alto. `parada`: a ordem de antes, enquanto alguém aponta para uma linha; quem nasceu vai para o fim.
fn ordenar(v: &mut [Linha], ordem: Ordem, parada: Option<&[String]>) {
    v.sort_by(|a, b| {
        let do_uso = match ordem {
            Ordem::Processador => b.p.cpu.total_cmp(&a.p.cpu),
            Ordem::Memoria => b.p.memoria.cmp(&a.p.memoria),
            Ordem::Placa => b.placa.total_cmp(&a.placa).then(b.na_placa.cmp(&a.na_placa)),
        };
        do_uso.then(b.p.memoria.cmp(&a.p.memoria)).then_with(|| a.p.exe.cmp(&b.p.exe))
    });
    if let Some(antes) = parada {
        let lugar: HashMap<&str, usize> = antes.iter().enumerate().map(|(i, c)| (c.as_str(), i)).collect();
        v.sort_by_cached_key(|l| lugar.get(l.chave().as_str()).copied().unwrap_or(usize::MAX));
    }
}

fn por_cento(v: f32) -> String {
    if v < 0.05 { "0%".into() } else { format!("{v:.1}%").replace('.', ",") }
}

/* ---------------- quem lê e quem fecha ---------------- */

enum Pedido {
    Fechar { nome: String, janelas: Vec<(usize, Quem)> },
    Encerrar { nome: String, quem: Vec<Quem> },
}

enum Volta {
    Lidas(Resumo, Vec<Linha>),
    Recado(String),
}

fn avisar(m: u32) {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), m, WPARAM(0), LPARAM(0));
        }
    }
}

/// Um ícone lido chegou (de outra thread).
pub fn chegou_icone() {
    avisar(CHEGOU_ICONE);
}

fn entregar(v: Volta) {
    let mut c = CHEGARAM.lock().unwrap_or_else(|e| e.into_inner());
    // Duas leituras à espera: só a nova interessa.
    if matches!(v, Volta::Lidas(..)) {
        c.retain(|v| !matches!(v, Volta::Lidas(..)));
    }
    c.push(v);
    drop(c);
    avisar(CHEGOU);
}

struct Leituras {
    medidor: Medidor,
    placas: Placas,
}

impl Leituras {
    fn nova() -> Leituras {
        Leituras { medidor: Medidor::novo(Leitor::default()), placas: Placas::default() }
    }
    fn ler(&mut self) -> (Resumo, Vec<Linha>) {
        let janelas = unsafe { crate::alternar::janelas_por_processo() };
        let titulos = janelas.iter().filter_map(|(p, v)| Some((*p, v.first()?.1.clone()))).collect();
        let (mut r, procs) = self.medidor.ler(&titulos);
        let usos = self.placas.ler(&procs);
        let v = juntar(&mut r, &usos, &janelas);
        (r, v)
    }
}

/// O X em cada janela que ainda é de quem era.
fn pedir_para_fechar(janelas: &[(usize, Quem)]) -> usize {
    janelas
        .iter()
        .filter(|(h, q)| unsafe {
            let sim = crate::alternar::dono_de_verdade(HWND(*h as *mut _)) == q.pid && abrir_processo(*q, PROCESS_QUERY_LIMITED_INFORMATION).is_some();
            if sim {
                crate::alternar::fechar(*h);
            }
            sim
        })
        .count()
}

fn atender(p: Pedido) -> String {
    match p {
        Pedido::Fechar { nome, janelas } => match pedir_para_fechar(&janelas) {
            0 => format!("{nome}: a janela já não está aberta"),
            _ => format!("Pedi para {nome} fechar. De novo: encerrar sem salvar"),
        },
        Pedido::Encerrar { nome, quem } => match encerrar_vistos(&quem) {
            (0, 0) => format!("{nome} já tinha fechado"),
            (n, 0) if n > 1 => format!("{nome} encerrado ({n} processos)"),
            (_, 0) => format!("{nome} encerrado"),
            (0, _) => format!("O Windows não deixou encerrar {nome}"),
            (n, f) => format!("{nome}: {n} encerrados, {f} não deixaram"),
        },
    }
}

/// Vive enquanto o painel guardar a ponta dela.
fn ligar_leitura() -> Option<Sender<Pedido>> {
    let (tx, rx) = mpsc::channel::<Pedido>();
    std::thread::Builder::new()
        .name("matrix-tarefas".into())
        .spawn(move || {
            let mut l = Leituras::nova();
            let mut espera = LOGO;
            loop {
                let (r, v) = l.ler();
                entregar(Volta::Lidas(r, v));
                match rx.recv_timeout(espera) {
                    Ok(p) => {
                        entregar(Volta::Recado(atender(p)));
                        // O Windows leva um instante para soltar o processo.
                        std::thread::sleep(LOGO);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                espera = CADA;
            }
        })
        .ok()?;
    Some(tx)
}

/* ---------------- o painel ---------------- */

#[derive(Clone, Debug, PartialEq, Eq)]
enum Onde {
    Coluna(Ordem),
    /// O programa, e não o lugar: a lista anda.
    Programa(String),
}

struct Armado {
    chave: String,
    quem: Vec<Quem>,
    em: Instant,
}

/// Uma linha como se vê.
#[derive(Clone, Debug, PartialEq)]
struct Vista {
    chave: String,
    nome: String,
    detalhe: String,
    icone: isize,
    /// Processador, memória e placa.
    valores: [String; 3],
    protegido: bool,
    armado: bool,
}

/// Tudo o que se vê. O painel só se pinta de novo quando ela muda.
#[derive(Clone, Debug, Default, PartialEq)]
struct Cena {
    resumo: String,
    ordem: Ordem,
    linhas: Vec<Vista>,
    pe: String,
    /// Onde a lista está, para a rolagem: a primeira à vista e quantas há.
    topo: usize,
    quantas: usize,
}

struct Painel {
    hwnd: HWND,
    _alvo: DesktopWindowTarget,
    #[cfg_attr(not(test), allow(dead_code))]
    raiz: ContainerVisual,
    vidro: Glass,
    folha: Layer,
    gota: Gota,
    anel: Gota,
    fontes: Fontes,
    ancora: Ancora,
    k: f32,
    janela: RECT,
    pedidos: Option<Sender<Pedido>>,
    resumo: Resumo,
    lista: Vec<Linha>,
    ordem: Ordem,
    /// O programa em foco; `None` é o primeiro da lista, seja quem for.
    foco: Option<String>,
    topo: usize,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    armado: Option<Armado>,
    controle: bool,
    mexeu: Instant,
    recado: String,
    pintada: Option<Cena>,
    pinturas: usize,
    volta: usize,
    aberto_em: Instant,
}

thread_local! {
    static PAINEL: RefCell<Option<Painel>> = const { RefCell::new(None) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
    /// A coluna escolhida vale para a próxima vez.
    static ORDEM: Cell<Ordem> = const { Cell::new(Ordem::Processador) };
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

/// Abre o painel acima da barra; se estava aberto, fecha. `false`: sem o compositor não há painel.
pub fn abrir(ancora: Ancora) -> bool {
    if aberto() {
        fechar();
        return true;
    }
    encerrar();
    CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let p = match unsafe { Painel::novo(ancora) } {
        Ok(p) => p,
        Err(e) => {
            eprintln!("tarefas: o painel não montou ({e})");
            return false;
        }
    };
    let h = p.hwnd;
    PAINEL.with(|c| *c.borrow_mut() = Some(p));
    ABERTO.store(h.0 as usize, Ordering::Release);
    let tx = ligar_leitura();
    com(|p| p.pedidos = tx);
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        com(Painel::entrar);
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            crate::barra_console::tomar_frente(h);
        }
    }
    crate::barra_console::repintar_todas();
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
        // Sem a ponta, a thread que lê acaba.
        p.pedidos = None;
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

unsafe fn criar(janela: RECT) -> Result<HWND> {
    let instancia = GetModuleHandleW(None)?;
    let classe = w!("matrix-tarefas");
    if !CLASSE.replace(true) {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
    }
    let (w, h) = (janela.right - janela.left, janela.bottom - janela.top);
    let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    let j = CreateWindowExW(ex, classe, w!("Tarefas do Matrix"), WS_POPUP, janela.left, janela.top, w, h, None, None, instancia, None)?;
    crate::iniciar::enfeitar(j);
    Ok(j)
}

fn altura(k: f32) -> f32 {
    (TITULO + COLUNAS + 8. + LINHA * LINHAS as f32 + RODAPE) * k
}

fn dentro(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom()
}

/// O texto encostado à direita: os números de uma coluna ficam alinhados.
fn a_direita(p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color) {
    if let Some(b) = escrever_assim(f, s, r.w as i32, r.h as i32, cor, DT_VCENTER | DT_SINGLELINE | DT_RIGHT) {
        p.image_at(&b, r.x.round(), r.y.round());
    }
}

/// A coluna `i` numa faixa: (x, largura).
fn coluna(r: Rect, i: usize, k: f32) -> (f32, f32) {
    let w = LARGA * k;
    (r.right() - 14. * k - w * (3 - i) as f32, w)
}

fn pintar(p: &Painter, c: &Cena, l: Rect, k: f32, fontes: &Fontes, cores: &crate::barra_vidro::Cores) {
    let letra = |f: HFONT, s: &str, r: Rect, cor: Color| {
        if let Some(b) = escrever(f, s, r.w as i32, r.h as i32, cor, false) {
            p.image_at(&b, r.x.round(), r.y.round());
        }
    };
    let x = MARGEM * k;
    letra(fontes.normal, "Gerenciador de tarefas", rect(x, 6. * k, l.w * 0.4, TITULO * k), cores.texto);
    a_direita(p, fontes.pequena, &c.resumo, rect(l.w * 0.4, 6. * k, l.w * 0.6 - x, TITULO * k), cores.fraco);
    let faixa = rect(8. * k, TITULO * k + 4. * k, l.w - 16. * k, COLUNAS * k);
    for (i, o) in Ordem::TODAS.into_iter().enumerate() {
        let (cx, cw) = coluna(faixa, i, k);
        let dela = o == c.ordem;
        if dela {
            p.fill(rect(cx + 6. * k, faixa.y + 3. * k, cw - 2. * k, faixa.h - 6. * k), 9. * k, cores.acento.alpha(0.24));
        }
        a_direita(p, fontes.pequena, o.nome(), rect(cx, faixa.y, cw - 4. * k, faixa.h), if dela { cores.texto } else { cores.fraco });
    }
    for (n, v) in c.linhas.iter().enumerate() {
        let r = na_lista(l.w, n, k);
        if v.armado {
            p.fill(r.inset(0., 2. * k), 12. * k, crate::smooth::cores::rgb(0xff4d45).alpha(0.24));
        }
        let forca = if v.protegido { 0.6 } else { 1. };
        let i = ICONE * k;
        let ic = rect((r.x + 8. * k).round(), (r.y + (r.h - i) / 2.).round(), i, i);
        match do_icone(v.icone) {
            Some(b) => p.image_fit(&b, ic, forca),
            None => {
                p.fill(ic, i / 4., Color::WHITE.alpha(0.14));
                let inicial: String = v.nome.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                if let Some(b) = escrever(fontes.normal, &inicial, i as i32, i as i32, cores.texto, true) {
                    p.image_at(&b, ic.x, ic.y);
                }
            }
        }
        let tx = ic.right() + 10. * k;
        let max = coluna(r, 0, k).0 - tx;
        letra(fontes.normal, &v.nome, rect(tx, r.y + 4. * k, max, 21. * k), cores.texto.alpha(forca));
        letra(fontes.pequena, &v.detalhe, rect(tx, r.y + 23. * k, max, 18. * k), cores.fraco.alpha(cores.fraco.a * forca));
        for (i, s) in v.valores.iter().enumerate() {
            let (cx, cw) = coluna(r, i, k);
            let cor = if c.ordem as usize == i { cores.texto } else { cores.fraco };
            a_direita(p, fontes.normal, s, rect(cx, r.y, cw - 4. * k, r.h), cor.alpha(cor.a * forca));
        }
    }
    if c.linhas.is_empty() {
        letra(fontes.normal, "Lendo os programas abertos…", na_lista(l.w, 0, k).inset(8. * k, 0.), cores.fraco);
    }
    // Onde a lista está, quando não cabe inteira.
    if c.quantas > LINHAS {
        let r = na_lista(l.w, 0, k);
        let alto = LINHA * k * LINHAS as f32;
        let pega = (alto * LINHAS as f32 / c.quantas as f32).max(24. * k);
        let y = r.y + (alto - pega) * c.topo as f32 / (c.quantas - LINHAS) as f32;
        p.fill(rect(l.w - 7. * k, y, 3. * k, pega), 1.5 * k, Color::WHITE.alpha(0.3));
    }
    letra(fontes.pequena, &c.pe, rect(x, l.h - RODAPE * k, l.w - 2. * x, (RODAPE - 8.) * k), cores.texto.alpha(0.75));
}

/// A linha `n` à vista, na folha.
fn na_lista(w: f32, n: usize, k: f32) -> Rect {
    rect(8. * k, (TITULO + COLUNAS + 8. + LINHA * n as f32) * k, w - 16. * k, LINHA * k)
}

impl Painel {
    unsafe fn novo(ancora: Ancora) -> Result<Painel> {
        let gfx = compositor().ok_or(Error::from(E_FAIL))?;
        let k = (ancora.faixa.bottom - ancora.faixa.top) as f32 / ALTURA;
        let b = (BORDA * k).round() as i32;
        let (w, h) = ((LARGURA * k).round() as i32, altura(k).round() as i32);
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
            Ok((alvo, raiz, vidro, folha, gota, anel))
        })();
        let (_alvo, raiz, vidro, folha, gota, anel) = feito.inspect_err(|_: &Error| {
            let _ = DestroyWindow(hwnd);
        })?;
        let mut fontes = Fontes::default();
        fontes.acertar((k * ALTURA).round() as i32);
        let mut p = Painel {
            hwnd,
            _alvo,
            raiz,
            vidro,
            folha,
            gota,
            anel,
            fontes,
            k,
            janela,
            pedidos: None,
            resumo: Resumo::default(),
            lista: Vec::new(),
            ordem: ORDEM.get(),
            foco: None,
            topo: 0,
            sobre: None,
            apertou: None,
            armado: None,
            controle: crate::mouse_controle::controle_em_uso(),
            mexeu: Instant::now() - PARADA,
            recado: String::new(),
            pintada: None,
            pinturas: 0,
            volta: ancora.volta,
            aberto_em: Instant::now(),
            ancora,
        };
        let l = p.lugar();
        let _ = p.vidro.move_to(Shape { rect: l, radius: RAIO * k }, None);
        p.repintar();
        Ok(p)
    }

    /// Nasce do ícone da barra.
    fn entrar(&mut self) {
        let de = ((self.ancora.botao - self.janela.left) as f32, (self.ancora.faixa.top - self.janela.top) as f32);
        let _ = self.vidro.pop_in(de, movimento().popover());
    }

    /// O painel na janela.
    fn lugar(&self) -> Rect {
        let b = (BORDA * self.k).round();
        rect(b, b, (self.janela.right - self.janela.left) as f32 - 2. * b, (self.janela.bottom - self.janela.top) as f32 - 2. * b)
    }

    fn na_janela(&self, r: Rect) -> Rect {
        let l = self.lugar();
        rect(r.x + l.x, r.y + l.y, r.w, r.h)
    }

    fn indice(&self, chave: &str) -> Option<usize> {
        self.lista.iter().position(|l| l.chave() == chave)
    }

    fn em_foco(&self) -> usize {
        self.foco.as_ref().and_then(|c| self.indice(c)).unwrap_or(0)
    }

    fn a_vista(&self) -> std::ops::Range<usize> {
        self.topo..(self.topo + LINHAS).min(self.lista.len())
    }

    fn em(&self, p: (f32, f32)) -> Option<Onde> {
        let l = self.lugar();
        let faixa = self.na_janela(rect(8. * self.k, (TITULO + 4.) * self.k, l.w - 16. * self.k, COLUNAS * self.k));
        for (i, o) in Ordem::TODAS.into_iter().enumerate() {
            let (x, w) = coluna(faixa, i, self.k);
            if dentro(&rect(x, faixa.y, w, faixa.h), p) {
                return Some(Onde::Coluna(o));
            }
        }
        self.a_vista().find(|i| dentro(&self.na_janela(na_lista(l.w, i - self.topo, self.k)), p)).map(|i| Onde::Programa(self.lista[i].chave()))
    }

    fn quadro(&self, o: &Onde) -> Option<Rect> {
        let l = self.lugar();
        match o {
            Onde::Coluna(o) => {
                let faixa = self.na_janela(rect(8. * self.k, (TITULO + 4.) * self.k, l.w - 16. * self.k, COLUNAS * self.k));
                let (x, w) = coluna(faixa, *o as usize, self.k);
                Some(rect(x + 6. * self.k, faixa.y + 3. * self.k, w - 2. * self.k, faixa.h - 6. * self.k))
            }
            Onde::Programa(c) => {
                let i = self.indice(c).filter(|i| self.a_vista().contains(i))?;
                Some(self.na_janela(na_lista(l.w, i - self.topo, self.k)).inset(0., 2. * self.k))
            }
        }
    }

    /// O mouse acende onde está; o controle e o teclado, onde o foco está.
    fn acender(&mut self) {
        let m = movimento();
        let sobre = self.sobre.as_ref().filter(|_| !self.controle).and_then(|o| self.quadro(o));
        let foco = self.lista.get(self.em_foco()).filter(|_| self.controle).and_then(|l| self.quadro(&Onde::Programa(l.chave())));
        for (g, r) in [(&mut self.gota, sobre), (&mut self.anel, foco)] {
            let _ = match r {
                Some(r) => g.ir(r, &m),
                None => g.sumir(&m),
            };
        }
    }

    fn cena(&self) -> Cena {
        let lado = (ICONE * self.k).round() as i32;
        let r = &self.resumo;
        let armado = self.armado.as_ref().map(|a| a.chave.as_str());
        Cena {
            resumo: if r.memoria_total == 0 {
                String::new()
            } else {
                format!("Processador {:.0}%   ·   Memória {} de {}   ·   {} processos", r.cpu, memoria(r.memoria_usada), memoria(r.memoria_total), r.quantos)
            },
            ordem: self.ordem,
            linhas: self.lista[self.a_vista()]
                .iter()
                .map(|l| {
                    let armado = armado == Some(l.chave().as_str());
                    crate::barra_icones::pedir(&l.p.caminho.to_lowercase(), &[lado]);
                    Vista {
                        nome: l.p.nome.clone(),
                        detalhe: if armado { "De novo: encerrar sem salvar".into() } else { l.detalhe(self.ordem) },
                        icone: crate::barra_icones::pegar(&l.p.caminho.to_lowercase(), lado).map_or(0, |b| b.0 as isize),
                        valores: [por_cento(l.p.cpu), memoria(l.p.memoria), por_cento(l.placa)],
                        protegido: l.p.protegido,
                        armado,
                        chave: l.chave(),
                    }
                })
                .collect(),
            pe: match self.recado.as_str() {
                "" if self.controle => "Direcional: escolher   A: fechar   LB/RB: ordem   B: voltar".into(),
                r => r.into(),
            },
            topo: self.topo,
            quantas: self.lista.len(),
        }
    }

    fn repintar(&mut self) {
        let c = self.cena();
        if self.pintada.as_ref() != Some(&c) || self.folha.stale() {
            let l = self.lugar();
            let feito = self
                .folha
                .visual
                .SetOffset(Vector3 { X: l.x, Y: l.y, Z: 0. })
                .and_then(|_| self.folha.paint(l.w, l.h, 1., |p| pintar(p, &c, l, self.k, &self.fontes, &self.ancora.cores)));
            match feito {
                Ok(()) => {
                    self.pintada = Some(c);
                    self.pinturas += 1;
                }
                Err(e) => eprintln!("tarefas: não pintou ({e})"),
            }
        }
        self.acender();
    }

    /// Alguém aponta para uma linha, ou acabou de andar pela lista?
    fn apontando(&self) -> bool {
        self.armado.is_some() || !self.controle && matches!(self.sobre, Some(Onde::Programa(_))) || self.foco.is_some() && self.mexeu.elapsed() < PARADA
    }

    fn reordenar(&mut self, parada: bool) {
        let antes: Vec<String> = if parada { self.lista.iter().map(Linha::chave).collect() } else { Vec::new() };
        ordenar(&mut self.lista, self.ordem, Some(&antes[..]).filter(|_| parada));
    }

    /// A rolagem não passa do fim e, com o controle, não perde o foco de vista.
    fn acertar_rolagem(&mut self) {
        let fim = self.lista.len().saturating_sub(LINHAS);
        if self.controle {
            let f = self.em_foco();
            self.topo = self.topo.clamp((f + 1).saturating_sub(LINHAS), f);
        }
        self.topo = self.topo.min(fim);
    }

    fn trocar_ordem(&mut self, o: Ordem) {
        self.ordem = o;
        ORDEM.set(o);
        self.desarmar();
        // Outra ordem, outra lista: o alto dela é o que se quer ver.
        (self.foco, self.topo) = (None, 0);
        self.reordenar(false);
        self.repintar();
    }

    fn desarmar(&mut self) {
        if self.armado.take().is_some() {
            self.recado.clear();
        }
    }

    fn andar(&mut self, dy: i32) {
        let vinha = std::mem::replace(&mut self.controle, true);
        self.mexeu = Instant::now();
        if self.lista.is_empty() {
            return;
        }
        let ultima = self.lista.len() as i32 - 1;
        // Vindo do mouse, o foco começa no que está à vista.
        let de = if vinha { self.em_foco() } else { self.em_foco().clamp(self.topo, self.a_vista().end - 1) };
        let i = if vinha || self.foco.is_some() { (de as i32 + dy).clamp(0, ultima) as usize } else { de };
        self.foco = Some(self.lista[i].chave());
        self.desarmar();
        self.recado.clear();
        self.acertar_rolagem();
        self.repintar();
    }

    /// O A, o Enter ou o clique num programa: o primeiro pede, o segundo encerra.
    fn usar(&mut self, chave: &str) {
        let Some(l) = self.indice(chave).map(|i| self.lista[i].clone()) else { return };
        self.mexeu = Instant::now();
        self.foco = Some(chave.into());
        let nome = l.p.nome.clone();
        match self.armado.take().filter(|a| a.chave == chave && a.em.elapsed() < ESQUECE) {
            Some(a) if a.em.elapsed() < SEM_QUERER => self.armado = Some(a),
            Some(a) => {
                self.recado = format!("Encerrando {nome}…");
                self.pedir(Pedido::Encerrar { nome, quem: a.quem });
            }
            None if l.p.protegido => self.recado = format!("{nome} é do Windows, do Matrix ou de um anti-cheat: não se encerra daqui"),
            None => {
                if l.encerra() {
                    self.armado = Some(Armado { chave: chave.into(), quem: l.p.quem.clone(), em: Instant::now() });
                }
                if !l.janelas.is_empty() {
                    self.recado = format!("Pedindo para {nome} fechar…");
                    self.pedir(Pedido::Fechar { nome, janelas: l.janelas });
                } else if l.encerra() {
                    self.recado = format!("{nome} não tem janela para fechar. De novo: encerrar");
                } else {
                    self.recado = format!("{nome} é a área de trabalho do Windows: não se encerra daqui");
                }
            }
        }
        self.repintar();
    }

    fn pedir(&mut self, p: Pedido) {
        if self.pedidos.as_ref().is_none_or(|t| t.send(p).is_err()) {
            self.recado = "Não deu para pedir agora".into();
        }
    }

    /// O B e o Esc: primeiro desistem de encerrar. `true`: fechar o painel.
    fn voltar(&mut self) -> bool {
        if self.armado.is_none() {
            return true;
        }
        self.desarmar();
        self.repintar();
        false
    }

    fn rolar(&mut self, passo: i32) {
        let fim = self.lista.len().saturating_sub(LINHAS) as i32;
        self.controle = false;
        self.desarmar();
        self.topo = (self.topo as i32 + passo).clamp(0, fim) as usize;
    }

    fn chegou(&mut self) {
        for v in std::mem::take(&mut *CHEGARAM.lock().unwrap_or_else(|e| e.into_inner())) {
            match v {
                Volta::Lidas(r, mut linhas) => {
                    if self.armado.as_ref().is_some_and(|a| a.em.elapsed() > ESQUECE) {
                        self.desarmar();
                    }
                    let parada = self.apontando();
                    let lugar = self.em_foco();
                    let antes: Vec<String> = if parada { self.lista.iter().map(Linha::chave).collect() } else { Vec::new() };
                    ordenar(&mut linhas, self.ordem, Some(&antes[..]).filter(|_| parada));
                    (self.resumo, self.lista) = (r, linhas);
                    // O programa em foco fechou: fica no lugar dele o que veio depois.
                    if self.foco.as_ref().is_some_and(|c| self.indice(c).is_none()) {
                        self.foco = self.lista.get(lugar.min(self.lista.len().saturating_sub(1))).map(Linha::chave);
                    }
                    if self.armado.as_ref().is_some_and(|a| self.indice(&a.chave).is_none()) {
                        self.armado = None;
                        self.recado = "Fechou".into();
                    }
                    self.acertar_rolagem();
                }
                Volta::Recado(r) => self.recado = r,
            }
        }
        self.repintar();
    }
}

impl Drop for Painel {
    fn drop(&mut self) {
        unsafe { self.fontes.soltar() };
    }
}

/* ---------------- o controle ---------------- */

/// Um botão do controle com o painel aberto.
pub fn entrada(kind: crate::input::Kind) {
    use crate::input::{Direction, Kind};
    crate::mouse_controle::anotar_uso();
    crate::barra_console::marcar_controle();
    let fecha = com(|p| {
        match kind {
            Kind::Move(Direction::Up) => p.andar(-1),
            Kind::Move(Direction::Down) => p.andar(1),
            Kind::Pagina(baixo) => p.andar(if baixo { LINHAS as i32 } else { -(LINHAS as i32) }),
            Kind::TabPrev | Kind::Move(Direction::Left) => {
                p.controle = true;
                p.trocar_ordem(p.ordem.vizinha(-1));
            }
            Kind::TabNext | Kind::Move(Direction::Right) => {
                p.controle = true;
                p.trocar_ordem(p.ordem.vizinha(1));
            }
            Kind::Accept => {
                p.controle = true;
                if let Some(c) = p.lista.get(p.em_foco()).map(Linha::chave) {
                    p.usar(&c);
                }
            }
            Kind::Back => return p.voltar(),
            _ => {}
        }
        false
    });
    if fecha == Some(true) {
        fechar();
    }
}

/* ---------------- o mouse e o teclado ---------------- */

fn ponto(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32)
}

/// O botão do mouse subiu em `onde`. `true`: o clique foi fora do painel.
fn clicou(p: &mut Painel, onde: (f32, f32)) -> bool {
    let apertou = p.apertou.take();
    p.controle = false;
    // Só vale o que desceu e subiu no mesmo programa.
    let Some(o) = p.em(onde).filter(|o| Some(o) == apertou.as_ref()) else {
        // A sombra do painel também é da janela dele.
        return apertou.is_none() && !dentro(&p.lugar(), onde);
    };
    match o {
        Onde::Coluna(o) => p.trocar_ordem(o),
        Onde::Programa(c) => p.usar(&c),
    }
    false
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY => {
            crate::barra_console::atalho_da_frente(h, wp.0);
            return LRESULT(0);
        }
        // Um clique fora, um Alt+Tab, a tecla Windows: a frente já é de outro. O programa que pergunta "salvar?"
        // também a toma, e aí é ele que interessa.
        WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => {
            sumir();
        }
        WM_CLOSE => {
            fechar();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let repetida = lp.0 >> 30 & 1 == 1;
            let fecha = com(|p| {
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_UP => p.andar(-1),
                    VK_DOWN => p.andar(1),
                    VK_PRIOR => p.andar(-(LINHAS as i32)),
                    VK_NEXT => p.andar(LINHAS as i32),
                    VK_LEFT => p.trocar_ordem(p.ordem.vizinha(-1)),
                    VK_RIGHT => p.trocar_ordem(p.ordem.vizinha(1)),
                    // A tecla presa não vira o segundo aperto.
                    VK_RETURN | VK_DELETE if !repetida => {
                        p.controle = true;
                        if let Some(c) = p.lista.get(p.em_foco()).map(Linha::chave) {
                            p.usar(&c);
                        }
                    }
                    VK_ESCAPE => return p.voltar(),
                    _ => {}
                }
                false
            });
            if fecha == Some(true) {
                fechar();
            }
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
                p.controle = false;
                p.repintar();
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
            if com(|p| clicou(p, ponto(lp))) == Some(true) {
                fechar();
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let passo = -((wp.0 >> 16) as u16 as i16 as i32).signum() * 3;
            // O lugar vem na tela, e não na janela.
            let mut onde = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: (lp.0 >> 16 & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(h, &mut onde);
            com(|p| {
                p.rolar(passo);
                p.sobre = p.em((onde.x as f32, onde.y as f32));
                p.repintar();
            });
            return LRESULT(0);
        }
        CHEGOU => {
            com(Painel::chegou);
            return LRESULT(0);
        }
        CHEGOU_ICONE => {
            com(Painel::repintar);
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
#[path = "tarefas_painel_testes.rs"]
mod tests;
