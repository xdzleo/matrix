//! ARRUMAR AS JANELAS DOS OUTROS PROGRAMAS: encaixar em metade, quarto ou tela cheia, e
//! passar de um monitor para o outro, pelo direcional.
//!
//! SEM BRIGAR COM O WINDOWS: nada aqui vigia janela nem a empurra de volta. Cada gesto é um
//! pedido só, os mesmos que o próprio Windows faz (mover, maximizar, restaurar), dentro da
//! área que ele diz estar livre. Depois a janela é da pessoa: arrastar, Win+seta e o resto
//! continuam como sempre.
//!
//! NUMA THREAD PRÓPRIA: mover janela de outro programa espera esse programa responder. Um
//! app travado seguraria a Tungsten inteira. A barra reservada (`Reservar`) vai pela mesma
//! fila, porque quem responde é o Explorer.
//!
//! A BORDA INVISÍVEL: a janela do Windows 10/11 tem uns 7 px de cada lado que não se veem.
//! Encaixada pelo retângulo cru, sobra uma fresta entre duas metades. A conta é feita com a
//! moldura que se vê, e a borda é posta para fora. Ela muda com a escala do monitor, então é
//! medida de novo já na tela de destino.
use crate::input::Direction;
use std::sync::{mpsc, Mutex, OnceLock};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lugar {
    Livre,
    Cheia,
    Esquerda,
    Direita,
    CimaEsquerda,
    CimaDireita,
    BaixoEsquerda,
    BaixoDireita,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passo {
    /// Outro lugar na mesma tela.
    Aqui(Lugar),
    /// A tela vizinha nessa direção, neste lugar dela. Sem vizinha, a janela fica.
    Vizinha(Lugar),
}

/// O que o direcional faz com uma janela que está em `de`.
pub fn passo(de: Lugar, para: Direction) -> Passo {
    use Lugar::*;
    use Passo::*;
    match (para, de) {
        (Direction::Left, Livre | Cheia | Direita) => Aqui(Esquerda),
        (Direction::Left, CimaDireita) => Aqui(CimaEsquerda),
        (Direction::Left, BaixoDireita) => Aqui(BaixoEsquerda),
        (Direction::Left, Esquerda) => Vizinha(Direita),
        (Direction::Left, CimaEsquerda) => Vizinha(CimaDireita),
        (Direction::Left, BaixoEsquerda) => Vizinha(BaixoDireita),
        (Direction::Right, Livre | Cheia | Esquerda) => Aqui(Direita),
        (Direction::Right, CimaEsquerda) => Aqui(CimaDireita),
        (Direction::Right, BaixoEsquerda) => Aqui(BaixoDireita),
        (Direction::Right, Direita) => Vizinha(Esquerda),
        (Direction::Right, CimaDireita) => Vizinha(CimaEsquerda),
        (Direction::Right, BaixoDireita) => Vizinha(BaixoEsquerda),
        (Direction::Up, Livre | CimaEsquerda | CimaDireita) => Aqui(Cheia),
        (Direction::Up, Esquerda) => Aqui(CimaEsquerda),
        (Direction::Up, Direita) => Aqui(CimaDireita),
        (Direction::Up, BaixoEsquerda) => Aqui(Esquerda),
        (Direction::Up, BaixoDireita) => Aqui(Direita),
        (Direction::Up, Cheia) => Vizinha(Cheia),
        (Direction::Down, Cheia) => Aqui(Livre),
        (Direction::Down, Esquerda) => Aqui(BaixoEsquerda),
        (Direction::Down, Direita) => Aqui(BaixoDireita),
        (Direction::Down, CimaEsquerda) => Aqui(Esquerda),
        (Direction::Down, CimaDireita) => Aqui(Direita),
        (Direction::Down, BaixoEsquerda) => Vizinha(CimaEsquerda),
        (Direction::Down, BaixoDireita) => Vizinha(CimaDireita),
        (Direction::Down, Livre) => Vizinha(Livre),
    }
}

/// O que uma seta com a tecla Windows faz: como o direcional, menos onde o Windows sempre fez outra coisa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seta {
    Anda(Passo),
    Minimiza,
    Nada,
}
pub fn seta_em(de: Lugar, para: Direction) -> Seta {
    match (para, de) {
        (Direction::Down, Lugar::Livre | Lugar::BaixoEsquerda | Lugar::BaixoDireita) => Seta::Minimiza,
        (Direction::Up, Lugar::Cheia) => Seta::Nada,
        _ => Seta::Anda(passo(de, para)),
    }
}

/// Os outros atalhos de janela.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Atalho {
    /// Win+D: some tudo, e de novo, volta tudo.
    AreaDeTrabalho,
    MinimizarTudo,
    DevolverTudo,
    /// Win+Home: as outras somem, e voltam.
    SoEsta,
    /// Win+Z: o arranjo seguinte com as janelas desta tela.
    Arranjar,
    /// Win+Shift+seta.
    Tela(i32),
    /// Win+Enter: a tela toda, sem moldura nem barra, e de volta.
    TelaCheia,
}
impl Atalho {
    pub fn numa_so(self) -> bool {
        matches!(self, Atalho::SoEsta | Atalho::Arranjar | Atalho::Tela(_) | Atalho::TelaCheia)
    }
}

/// O arranjo de que este lugar é um pedaço, e qual. Pela área: numa tela em pé as metades do arranjo são em cima
/// e embaixo, e a da esquerda não é nenhuma delas.
pub fn arranjo_do_lugar(livre: RECT, lugar: Lugar) -> Option<(crate::arranjo::Arranjo, usize)> {
    use crate::arranjo::{zonas, Arranjo};
    if matches!(lugar, Lugar::Livre | Lugar::Cheia) {
        return None;
    }
    let r = retangulo(livre, lugar);
    let perto = |z: &RECT| [z.left - r.left, z.top - r.top, z.right - r.right, z.bottom - r.bottom].iter().all(|d| d.abs() <= 3);
    [Arranjo::Duas, Arranjo::Grade].into_iter().find_map(|a| zonas(livre, a).iter().position(perto).map(|i| (a, i)))
}

/// O pedaço da área livre `t` que o lugar ocupa. As metades somam a área inteira, sem
/// perder o pixel do meio numa largura ímpar.
pub fn retangulo(t: RECT, lugar: Lugar) -> RECT {
    let (mx, my) = (t.left + (t.right - t.left) / 2, t.top + (t.bottom - t.top) / 2);
    let (mut r, esq, dir, cima, baixo) = (
        t,
        matches!(lugar, Lugar::Esquerda | Lugar::CimaEsquerda | Lugar::BaixoEsquerda),
        matches!(lugar, Lugar::Direita | Lugar::CimaDireita | Lugar::BaixoDireita),
        matches!(lugar, Lugar::CimaEsquerda | Lugar::CimaDireita),
        matches!(lugar, Lugar::BaixoEsquerda | Lugar::BaixoDireita),
    );
    if esq { r.right = mx }
    if dir { r.left = mx }
    if cima { r.bottom = my }
    if baixo { r.top = my }
    r
}

/// Em que lugar está uma janela cuja moldura visível é `r` (com a folga de um encaixe feito
/// pelo próprio Windows, que arredonda diferente).
pub fn lugar_de(r: RECT, t: RECT) -> Lugar {
    use Lugar::*;
    let perto = |a: RECT| (a.left - r.left).abs() <= 3 && (a.top - r.top).abs() <= 3 && (a.right - r.right).abs() <= 3 && (a.bottom - r.bottom).abs() <= 3;
    [Cheia, Esquerda, Direita, CimaEsquerda, CimaDireita, BaixoEsquerda, BaixoDireita].into_iter().find(|l| perto(retangulo(t, *l))).unwrap_or(Livre)
}

/// A tela vizinha nessa direção: a mais perto das que estão desse lado, com preferência
/// pelas que ficam na mesma altura (ou na mesma coluna).
pub fn vizinha(telas: &[RECT], de: usize, para: Direction) -> Option<usize> {
    let a = *telas.get(de)?;
    telas
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != de)
        .filter_map(|(i, b)| {
            let (distancia, desvio) = match para {
                Direction::Left => (a.left - b.right, (a.top.max(b.top) - a.bottom.min(b.bottom)).max(0)),
                Direction::Right => (b.left - a.right, (a.top.max(b.top) - a.bottom.min(b.bottom)).max(0)),
                Direction::Up => (a.top - b.bottom, (a.left.max(b.left) - a.right.min(b.right)).max(0)),
                Direction::Down => (b.top - a.bottom, (a.left.max(b.left) - a.right.min(b.right)).max(0)),
            };
            (distancia >= 0).then_some((desvio, distancia, i))
        })
        .min()
        .map(|v| v.2)
}

/// Uma janela solta, levada da área livre `de` para a `para`: na mesma posição relativa, do
/// mesmo tamanho aos olhos (`escala`: a escala da nova sobre a da antiga), sempre inteira.
pub fn solta_em(r: RECT, de: RECT, para: RECT, escala: f32) -> RECT {
    let (lw, lh) = (r.right - r.left, r.bottom - r.top);
    let w = ((lw as f32 * escala).round() as i32).clamp(1, (para.right - para.left).max(1));
    let h = ((lh as f32 * escala).round() as i32).clamp(1, (para.bottom - para.top).max(1));
    let fracao = |pos: i32, sobra: i32| if sobra > 0 { (pos as f32 / sobra as f32).clamp(0., 1.) } else { 0.5 };
    let fx = fracao(r.left - de.left, (de.right - de.left) - lw);
    let fy = fracao(r.top - de.top, (de.bottom - de.top) - lh);
    let left = para.left + ((para.right - para.left - w) as f32 * fx).round() as i32;
    let top = para.top + ((para.bottom - para.top - h) as f32 * fy).round() as i32;
    RECT { left, top, right: left + w, bottom: top + h }
}

/// Uma tela ligada agora.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tela {
    pub alca: isize,
    pub tudo: RECT,
    /// A área sem as barras.
    pub livre: RECT,
}
impl Tela {
    pub fn monitor(&self) -> HMONITOR {
        HMONITOR(self.alca as *mut _)
    }
}

/// As telas ligadas, da esquerda para a direita (e de cima para baixo): a ordem em que a
/// pessoa as conta olhando para a mesa.
pub fn telas() -> Vec<Tela> {
    unsafe extern "system" fn junta(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(m, &mut info).as_bool() {
            (*(l.0 as *mut Vec<Tela>)).push(Tela { alca: m.0 as isize, tudo: info.rcMonitor, livre: info.rcWork });
        }
        true.into()
    }
    let mut v: Vec<Tela> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(junta), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|t| (t.tudo.left, t.tudo.top));
    v
}

enum Pedido {
    /// Começa a arrumar: guarda como a janela está e a mostra por cima, sem dar o foco.
    Comecar(isize),
    Andar(Direction),
    /// Win+seta: esta janela, um passo.
    Seta { janela: isize, para: Direction },
    Atalho { janela: isize, qual: Atalho },
    /// Acabou de nascer: para onde a pessoa deixou a última deste programa, nesta tela.
    Renascer { janela: isize, tela: isize },
    /// Solta na beira desta tela.
    Por { janela: isize, tela: isize, lugar: Lugar },
    /// A tecla Windows subiu depois das setas: os outros pedaços perguntam quem vai para eles.
    Perguntar,
    /// A próxima tela (+1) ou a anterior (-1), dando a volta.
    Tela(i32),
    Desfazer,
    /// A outra metade da tela para outra janela; de novo, a seguinte da lista.
    Dividir,
    /// Uma janela qualquer para esta tela, sem mexer no que está sendo arrumado.
    Levar { janela: isize, tela: isize, cursor: bool },
    /// A janela para a próxima tela.
    Adiante(isize),
    /// Todas as janelas para esta tela; de novo, cada uma volta para a dela.
    Juntar(isize),
    /// A janela nova, com o controle na mão: para esta tela, maximizada.
    Assumir { janela: isize, tela: isize, frente: bool },
    /// Uma olhada nas telas e nas janelas (ver `memoria_telas`).
    Lembrar,
    /// A janela solta num pedaço da paleta de arranjos.
    Encaixar { janela: isize, alvo: RECT, mostrar: bool },
    /// A primeira foi esticada pela beira: as outras acompanham a divisa.
    Acompanhar(Vec<(isize, RECT)>),
    /// A janela sendo arrumada e as outras desta tela, no arranjo seguinte.
    Arranjar,
    Reservar { barra: isize, faixa: RECT },
    Devolver(isize),
    Aviso(mpsc::Sender<()>),
}

static FILA: OnceLock<Mutex<mpsc::Sender<Pedido>>> = OnceLock::new();

fn pedir(p: Pedido) {
    let fila = FILA.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("tungsten-encaixe".into()).spawn(move || unsafe { trabalhar(rx) });
        Mutex::new(tx)
    });
    let _ = fila.lock().unwrap_or_else(|e| e.into_inner()).send(p);
}

pub fn comecar(janela: usize) {
    pedir(Pedido::Comecar(janela as isize));
}
pub fn andar(d: Direction) {
    pedir(Pedido::Andar(d));
}
pub fn seta(janela: usize, para: Direction) {
    pedir(Pedido::Seta { janela: janela as isize, para });
}
pub fn atalho(janela: usize, qual: Atalho) {
    pedir(Pedido::Atalho { janela: janela as isize, qual });
}
pub fn renascer(janela: usize, tela: isize) {
    pedir(Pedido::Renascer { janela: janela as isize, tela });
}
pub fn por_no_lugar(janela: usize, tela: isize, lugar: Lugar) {
    pedir(Pedido::Por { janela: janela as isize, tela, lugar });
}
pub fn perguntar() {
    pedir(Pedido::Perguntar);
}
pub fn outra_tela(passo: i32) {
    pedir(Pedido::Tela(passo));
}
/// CONTROLE TOTAL DAS JANELAS (Configurações > Tela): do sofá, janela pequena num canto não
/// serve. Com o controle em uso, a janela nova nasce maximizada; a frente é tomada mesmo que
/// o Windows recuse; e o segundo X na barra mata o programa. Com mouse e teclado, nada disso.
pub static AGRESSIVO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// A tela onde o app que o controle abriu deve nascer, e até quando isso vale.
static DESTINO: Mutex<Option<(isize, std::time::Instant)>> = Mutex::new(None);

/// Uma janela nova apareceu com o controle em uso (uma vez por janela).
pub fn assumir(janela: usize) {
    let destino = DESTINO.lock().unwrap_or_else(|e| e.into_inner()).filter(|(_, ate)| std::time::Instant::now() < *ate).map(|d| d.0);
    let tela = destino.unwrap_or_else(|| unsafe {
        let mut c = POINT::default();
        let _ = GetCursorPos(&mut c);
        MonitorFromPoint(c, MONITOR_DEFAULTTONEAREST).0 as isize
    });
    pedir(Pedido::Assumir { janela: janela as isize, tela, frente: destino.is_some() });
}

/// O Matrix acabou de abrir um app para uma tela: quem escolhe onde ele nasce é `nascer_em`.
pub fn destino_em_vigor() -> bool {
    DESTINO.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|(_, ate)| std::time::Instant::now() < ate)
}

static LEMBRANDO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Chamada de vez em quando pelo laço: devolve à tela que voltou as janelas que eram dela.
/// Com um pedido ainda na fila (um app que não responde), não empilha outro.
pub fn lembrar() {
    if !LEMBRANDO.swap(true, std::sync::atomic::Ordering::AcqRel) {
        pedir(Pedido::Lembrar);
    }
}
/// As janelas que estão onde o Matrix as pôs, e a moldura que se via de cada uma.
static ENCAIXADAS: Mutex<Vec<(isize, RECT)>> = Mutex::new(Vec::new());

fn anotar_encaixe(h: HWND, lugar: Option<RECT>) {
    let mut v = ENCAIXADAS.lock().unwrap_or_else(|e| e.into_inner());
    v.retain(|(j, _)| *j != h.0 as isize && unsafe { IsWindow(HWND(*j as *mut _)) }.as_bool());
    v.extend(lugar.map(|r| (h.0 as isize, r)));
}

/// A janela ainda está onde o Matrix a pôs, nesta tela?
unsafe fn no_lugar(h: HWND, r: RECT, t: &Tela) -> bool {
    let perto = |a: RECT| (a.left - r.left).abs() <= 3 && (a.top - r.top).abs() <= 3 && (a.right - r.right).abs() <= 3 && (a.bottom - r.bottom).abs() <= 3;
    IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && !IsZoomed(h).as_bool() && crate::monitors::of_window(h).0 as isize == t.alca && molduras(h).is_some_and(|m| perto(m.1))
}

/// `h` e as outras janelas encaixadas na mesma tela, que ainda estão no lugar. Vazio se `h` não é uma delas.
pub unsafe fn encaixadas(h: HWND, t: &Tela) -> Vec<(isize, RECT)> {
    let mut v = ENCAIXADAS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    v.retain(|(j, r)| no_lugar(HWND(*j as *mut _), *r, t));
    match v.iter().position(|(j, _)| *j == h.0 as isize) {
        Some(i) => v.swap(0, i),
        None => v.clear(),
    }
    v
}

/// As janelas encaixadas nesta tela que se veem de verdade (uma maximizada por cima esconde as de baixo).
pub unsafe fn ocupadas(t: &Tela, menos: HWND) -> Vec<(isize, RECT)> {
    let mut v = ENCAIXADAS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    v.retain(|(j, r)| {
        let h = HWND(*j as *mut _);
        let meio = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        h != menos && no_lugar(h, *r, t) && GetAncestor(WindowFromPoint(meio), GA_ROOT) == h
    });
    v
}

/// As outras janelas que cabem num pedaço da tela, da mais recente para a mais antiga; as minimizadas, no fim.
pub unsafe fn que_encaixam(fora: &[isize]) -> Vec<crate::alternar::Janela> {
    let telas = telas();
    let mut v: Vec<_> = crate::alternar::listar(HWND::default())
        .into_iter()
        .filter(|j| {
            let h = HWND(j.hwnd as *mut _);
            let estica = GetWindowLongW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
            !fora.contains(&(j.hwnd as isize)) && estica && responde(h) && !telas.get(onde(&telas, h)).is_none_or(|t| !IsIconic(h).as_bool() && tela_cheia(h, t))
        })
        .collect();
    v.sort_by_key(|j| IsIconic(HWND(j.hwnd as *mut _)).as_bool());
    v
}

pub fn encaixar_em(janela: usize, alvo: RECT) {
    pedir(Pedido::Encaixar { janela: janela as isize, alvo, mostrar: false });
}
/// O mesmo, para uma janela que podia estar escondida: vem para cima das outras, sem pedir a frente.
pub fn encaixar_atras(janela: usize, alvo: RECT) {
    pedir(Pedido::Encaixar { janela: janela as isize, alvo, mostrar: true });
}
pub fn acompanhar(janelas: Vec<(isize, RECT)>) {
    pedir(Pedido::Acompanhar(janelas));
}
pub fn arranjar() {
    pedir(Pedido::Arranjar);
}
pub fn dividir() {
    pedir(Pedido::Dividir);
}
pub fn adiante(janela: usize) {
    pedir(Pedido::Adiante(janela as isize));
}
/// A janela para esta tela, no mesmo lugar que ocupa na dela (o cartão arrastado da prévia).
pub fn levar_para(janela: usize, tela: isize) {
    pedir(Pedido::Levar { janela: janela as isize, tela, cursor: false });
}
pub fn juntar(tela: isize) {
    pedir(Pedido::Juntar(tela));
}

/// Há janelas juntadas numa tela, que o próximo pedido devolve?
pub static JUNTOU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// O cursor vai para o meio da janela, se está em outra tela: com o analógico, atravessar
/// duas telas até o app que acabou de vir para a frente é longo.
pub unsafe fn cursor_junto(janela: usize) {
    let h = HWND(janela as *mut _);
    let mut c = POINT::default();
    let Some((_, v)) = molduras(h) else { return };
    let m = crate::monitors::of_window(h);
    if GetCursorPos(&mut c).is_err() || MonitorFromPoint(c, MONITOR_DEFAULTTONEAREST) == m {
        return;
    }
    let Some(t) = crate::monitors::rect_of(m) else { return };
    let x = ((v.left + v.right) / 2).clamp(t.left, t.right - 1);
    let y = ((v.top + v.bottom) / 2).clamp(t.top, t.bottom - 1);
    crate::mouse_controle::mover_para(x, y);
}

/// O APP ABERTO PELA BARRA NASCE NA TELA DELA. O Windows abre cada programa onde ele estava
/// da última vez, e quem abriu pelo controle, olhando a TV, via nada acontecer. As janelas
/// novas do programa vêm para a tela uma vez cada (a de abertura e a de verdade); depois
/// disso, nenhuma é tocada. `exe` vazio (app da Loja): só a primeira janela que aparecer.
pub fn nascer_em(exe: String, tela: isize, cursor: bool) {
    use std::time::{Duration, Instant};
    *DESTINO.lock().unwrap_or_else(|e| e.into_inner()) = cursor.then(|| (tela, Instant::now() + Duration::from_secs(20)));
    if telas().len() < 2 {
        return;
    }
    let havia: std::collections::HashSet<usize> = unsafe { crate::alternar::listar(HWND::default()) }.iter().map(|j| j.hwnd).collect();
    let _ = std::thread::Builder::new().name("tungsten-nascer".into()).spawn(move || unsafe {
        vigiar_novas(exe, havia, Duration::from_secs(20), |janela| pedir(Pedido::Levar { janela: janela as isize, tela, cursor }));
    });
}

thread_local! {
    /// As janelas que apareceram e ainda não foram olhadas, e até quando se insiste em cada uma.
    static APARECERAM: std::cell::RefCell<Vec<(isize, std::time::Instant)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// As janelas novas do programa, uma vez cada, assim que o Windows avisa que apareceram. Muita janela nasce
/// sem título nem jeito de app, e só vira uma logo depois: nela se insiste por um segundo. A olhada geral,
/// de meio em meio segundo, é só para o aviso que se perdeu.
unsafe fn vigiar_novas(exe: String, mut vistas: std::collections::HashSet<usize>, limite: std::time::Duration, mut achou: impl FnMut(usize)) {
    use std::time::{Duration, Instant};
    use windows::Win32::UI::Accessibility::*;
    unsafe extern "system" fn evento(_: HWINEVENTHOOK, _: u32, h: HWND, objeto: i32, filho: i32, _: u32, _: u32) {
        if !h.0.is_null() && objeto == OBJID_WINDOW.0 && filho == 0 && GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD.0 == 0 {
            APARECERAM.with(|a| a.borrow_mut().push((h.0 as isize, std::time::Instant::now() + std::time::Duration::from_secs(1))));
        }
    }
    let fora = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    // O app da Loja aparece escondido e só depois é descoberto: é o segundo aviso.
    let ganchos = [EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED].map(|e| SetWinEventHook(e, e, None, Some(evento), 0, 0, fora));
    let mut fim = Instant::now() + limite;
    let mut geral = Instant::now();
    let mut primeira = true;
    'tudo: while Instant::now() < fim {
        let agora = Instant::now();
        let pendente = APARECERAM.with(|a| {
            let mut a = a.borrow_mut();
            a.retain(|(h, ate)| *ate > agora && !vistas.contains(&(*h as usize)) && IsWindow(HWND(*h as *mut _)).as_bool());
            (!a.is_empty(), a.iter().any(|(h, _)| crate::alternar::e_de_app(HWND(*h as *mut _))))
        });
        if pendente.1 || agora >= geral {
            geral = agora + Duration::from_millis(500);
            for j in crate::alternar::listar(HWND::default()) {
                // A de outro programa fica na conta: a do app da Loja só diz de quem é um instante depois.
                if vistas.contains(&j.hwnd) || !do_programa(&j.icone, &exe) {
                    continue;
                }
                vistas.insert(j.hwnd);
                achou(j.hwnd);
                if exe.is_empty() {
                    break 'tudo;
                }
                if std::mem::take(&mut primeira) {
                    fim = Instant::now() + Duration::from_secs(6);
                }
            }
        }
        let espera = if pendente.0 { Duration::from_millis(30) } else { geral.saturating_duration_since(Instant::now()) };
        MsgWaitForMultipleObjectsEx(None, espera.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
    for g in ganchos {
        let _ = UnhookWinEvent(g);
    }
}

/// A janela (pela chave do ícone, que traz o executável) é do programa aberto?
fn do_programa(icone: &str, exe: &str) -> bool {
    exe.is_empty() || icone.strip_prefix("app-icone:").is_some_and(|e| e == exe)
}

/// A outra metade. Janela em quarto conta pelo lado; solta ou maximizada vai para a esquerda.
pub fn metades(de: Lugar) -> (Lugar, Lugar) {
    match de {
        Lugar::Direita | Lugar::CimaDireita | Lugar::BaixoDireita => (Lugar::Direita, Lugar::Esquerda),
        _ => (Lugar::Esquerda, Lugar::Direita),
    }
}

/// A próxima da lista depois de `atual`, dando a volta.
fn seguinte(lista: &[usize], atual: Option<usize>) -> Option<usize> {
    let i = atual.and_then(|a| lista.iter().position(|h| *h == a)).map_or(0, |i| (i + 1) % lista.len());
    lista.get(i).copied()
}
pub fn desfazer() {
    pedir(Pedido::Desfazer);
}
/// Reserva a faixa da barra como a do Windows faz (appbar): janela maximizada para em cima
/// dela. Só para tela onde o Windows não tem barra.
pub fn reservar(barra: HWND, faixa: RECT) {
    pedir(Pedido::Reservar { barra: barra.0 as isize, faixa });
}
pub fn devolver(barra: HWND) {
    pedir(Pedido::Devolver(barra.0 as isize));
}
/// Espera a fila esvaziar, com limite: a Tungsten está fechando, e a faixa reservada tem de
/// ser devolvida antes, mas um Explorer travado não segura a saída.
pub fn esperar(limite: std::time::Duration) {
    if FILA.get().is_none() {
        return;
    }
    let (tx, rx) = mpsc::channel();
    pedir(Pedido::Aviso(tx));
    let _ = rx.recv_timeout(limite);
}

/// A janela sendo arrumada.
struct Arrumando {
    h: HWND,
    antes: WINDOWPLACEMENT,
    /// O último lugar pedido. A janela com tamanho mínimo (ou fixo) não cabe no lugar, e
    /// medida ela pareceria solta: o próximo passo sairia errado.
    lugar: Option<Lugar>,
    /// A janela posta na outra metade, e como ela estava.
    par: Option<(HWND, WINDOWPLACEMENT)>,
    /// O arranjo em vigor e todas as janelas que podem entrar nele, com o jeito de antes. A primeira é ela.
    arranjo: Option<crate::arranjo::Arranjo>,
    grupo: Vec<(HWND, WINDOWPLACEMENT)>,
}
impl Arrumando {
    fn nova(h: HWND, antes: WINDOWPLACEMENT) -> Self {
        Self { h, antes, lugar: None, par: None, arranjo: None, grupo: Vec::new() }
    }
}

unsafe fn como_esta(h: HWND) -> Option<WINDOWPLACEMENT> {
    let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    GetWindowPlacement(h, &mut p).ok().map(|_| p)
}

unsafe fn voltar_para(h: HWND, mut p: WINDOWPLACEMENT) {
    if !responde(h) {
        return;
    }
    p.showCmd = match SHOW_WINDOW_CMD(p.showCmd as i32) {
        SW_SHOWMINIMIZED => SW_SHOWMINNOACTIVE.0 as u32,
        SW_SHOWMAXIMIZED => SW_SHOWMAXIMIZED.0 as u32,
        _ => SW_SHOWNOACTIVATE.0 as u32,
    };
    // Duas vezes: a primeira pode trocar a escala da janela no caminho.
    let _ = SetWindowPlacement(h, &p);
    let _ = SetWindowPlacement(h, &p);
}

/// Leva uma janela para a tela, no mesmo lugar que ocupa na dela. Diz se ela andou.
unsafe fn levar(h: HWND, para: isize) -> bool {
    let telas = telas();
    let de = onde(&telas, h);
    let Some(destino) = telas.iter().find(|t| t.alca == para) else { return false };
    if !responde(h) || telas[de].alca == para {
        return false;
    }
    let Some(antes) = como_esta(h) else { return false };
    let mut a = Arrumando::nova(h, antes);
    let lugar = medir(h, &telas[de]);
    mudar_de_tela(&mut a, &telas[de], destino, lugar);
    true
}

unsafe fn dividir_a_tela(a: &mut Arrumando) {
    let telas = telas();
    let i = onde(&telas, a.h);
    let Some(t) = telas.get(i) else { return };
    if tela_cheia(a.h, t) {
        return;
    }
    // Primeiro as desta tela, depois as das outras, por fim as minimizadas; jogo em tela
    // cheia não entra.
    let mut lista: Vec<(bool, bool, usize)> = crate::alternar::listar(HWND::default())
        .iter()
        .map(|j| j.hwnd)
        .filter(|j| *j != a.h.0 as usize)
        .filter_map(|j| {
            let h = HWND(j as *mut _);
            let dela = onde(&telas, h);
            (responde(h) && !tela_cheia(h, &telas[dela])).then(|| (IsIconic(h).as_bool(), dela != i, j))
        })
        .collect();
    let atual = a.par.take();
    if let Some((h, antes)) = atual {
        // A anterior volta para onde estava; a ordem da lista não pode depender de ela ter
        // vindo para cima, senão só duas janelas se alternariam.
        voltar_para(h, antes);
        lista.sort_by_key(|l| l.2);
    } else {
        lista.sort_by_key(|l| (l.0, l.1));
    }
    let lista: Vec<usize> = lista.into_iter().map(|l| l.2).collect();
    let Some(outra) = seguinte(&lista, atual.map(|(h, _)| h.0 as usize)) else { return };
    let (minha, dela) = metades(a.lugar.unwrap_or_else(|| medir(a.h, t)));
    if a.lugar != Some(minha) {
        colocar(a, t, minha);
    }
    let outra = HWND(outra as *mut _);
    let Some(antes) = como_esta(outra) else { return };
    let mut par = Arrumando::nova(outra, antes);
    soltar_do_maximo(outra);
    let de = onde(&telas, outra);
    if de != i {
        mudar_de_tela(&mut par, &telas[de], t, dela);
    } else {
        colocar(&mut par, t, dela);
    }
    logo_atras(outra, a.h);
    a.par = Some((outra, antes));
}

/// O arranjo seguinte: a janela arrumada no lugar principal, e as outras desta tela, da mais recente para a
/// mais antiga, nos demais. Quem sobra volta para onde estava.
unsafe fn arranjar_a_tela(a: &mut Arrumando) {
    let telas = telas();
    let i = onde(&telas, a.h);
    let Some(t) = telas.get(i) else { return };
    let estica = |h: HWND| GetWindowLongW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
    if tela_cheia(a.h, t) || !estica(a.h) {
        return;
    }
    if let Some((h, antes)) = a.par.take() {
        voltar_para(h, antes);
    }
    if a.grupo.is_empty() {
        a.grupo = std::iter::once(a.h)
            .chain(das_outras().into_iter().filter(|h| {
                *h != a.h && responde(*h) && estica(*h) && !IsIconic(*h).as_bool() && onde(&telas, *h) == i && !tela_cheia(*h, t)
            }))
            .filter_map(|h| como_esta(h).map(|p| (h, p)))
            .collect();
    }
    a.grupo.retain(|(h, _)| responde(*h));
    let novo = crate::arranjo::seguinte(a.arranjo, a.grupo.len());
    let zonas = crate::arranjo::zonas(t.livre, novo);
    if a.arranjo.is_some_and(|era| era.quantas() > zonas.len()) {
        for (h, antes) in a.grupo.iter().skip(zonas.len()) {
            anotar_encaixe(*h, None);
            voltar_para(*h, *antes);
        }
    }
    let postas: Vec<(HWND, RECT)> = a.grupo.iter().map(|g| g.0).zip(zonas).collect();
    por_varias(&postas);
    // Só depois de estarem no lugar: antes disso elas apareceriam por cima ainda no lugar velho.
    for par in postas.windows(2) {
        logo_atras(par[1].0, par[0].0);
    }
    (a.arranjo, a.lugar) = (Some(novo), None);
}

/// Põe a janela logo atrás de outra que já está à vista. "Por cima de todas" sem ativar o Windows ignora
/// quando o pedido vem de quem não está na frente, e a vizinha ficava no lugar certo, mas atrás do Matrix.
unsafe fn logo_atras(h: HWND, da: HWND) {
    let sempre_acima = |h: HWND| GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
    // Atrás de uma "sempre acima" ela viraria "sempre acima" também.
    let depois = if sempre_acima(da) && !sempre_acima(h) { HWND_TOP } else { da };
    let _ = SetWindowPos(h, depois, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
}

/// Traz a janela para cima das outras sem ativá-la. O Windows ignora "por cima de todas" vindo de quem não
/// está na frente, mas aceita que ela passe pela faixa das "sempre acima" e volte.
unsafe fn por_cima(h: HWND) {
    if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
        return;
    }
    for onde in [HWND_TOPMOST, HWND_NOTOPMOST] {
        let _ = SetWindowPos(h, onde, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

/// Várias janelas de uma vez: o Windows as move num pedido só, e a tela não mostra o meio do caminho.
unsafe fn por_varias(janelas: &[(HWND, RECT)]) {
    for (h, _) in janelas {
        soltar_do_maximo(*h);
    }
    if let Ok(mut lote) = BeginDeferWindowPos(janelas.len() as i32) {
        let inteiro = janelas.iter().all(|(h, alvo)| {
            let Some((cru, visto)) = molduras(*h) else { return true };
            let r = com_borda(*alvo, cru, visto);
            match DeferWindowPos(lote, *h, HWND::default(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER) {
                Ok(l) => {
                    lote = l;
                    true
                }
                Err(_) => false,
            }
        });
        if inteiro {
            let _ = EndDeferWindowPos(lote);
        }
    }
    // Quem não foi (o lote recusado, a borda que mudou com a escala) vai agora, sozinha.
    for (h, alvo) in janelas {
        por(*h, *alvo);
        anotar_encaixe(*h, molduras(*h).map(|m| m.1).filter(|v| v == alvo));
    }
}

unsafe fn acompanhar_a_divisa(janelas: Vec<(isize, RECT)>) {
    let Some(&(h, _)) = janelas.first() else { return };
    let h = HWND(h as *mut _);
    let Some((_, depois)) = molduras(h).filter(|_| responde(h)) else { return };
    let telas = telas();
    let Some(t) = telas.get(onde(&telas, h)) else { return };
    let lugares: Vec<RECT> = janelas.iter().map(|j| j.1).collect();
    anotar_encaixe(h, Some(depois));
    let mudam: Vec<(HWND, RECT)> = crate::arranjo::acompanhar(&lugares, 0, depois, (200. * escala(t)) as i32)
        .into_iter()
        .map(|(i, r)| (HWND(janelas[i].0 as *mut _), r))
        .filter(|(h, _)| responde(*h))
        .collect();
    if !mudam.is_empty() {
        por_varias(&mudam);
    }
}

/// As janelas dos outros programas, da de cima para a de baixo.
unsafe fn das_outras() -> Vec<HWND> {
    if cfg!(test) {
        // Numa prova, as janelas são do próprio processo.
        return crate::alternar::do_teclado();
    }
    crate::alternar::listar(HWND::default()).iter().map(|j| HWND(j.hwnd as *mut _)).collect()
}

#[derive(Default)]
struct DasSetas {
    /// A última janela das setas, onde ela ficou e quando.
    ultima: Option<(Arrumando, RECT, std::time::Instant)>,
    /// Cada uma como estava solta. Encaixar muda o que o Windows guarda como o tamanho normal dela, e sair do
    /// máximo a devolveria para o pedaço, e não para como a pessoa a deixou.
    soltas: Vec<(isize, RECT)>,
    /// As que o Win+D (ou o M, ou o Home) escondeu, da de baixo para a de cima, e como estavam.
    escondidas: Vec<(HWND, WINDOWPLACEMENT)>,
    /// A janela do Win+Z e o arranjo dela.
    arranjo: Option<Arrumando>,
}

/// As que o Matrix pôs em tela cheia: a janela, o processo, o estilo e o lugar de antes. Num arquivo também, para o
/// Matrix que cair devolver a moldura delas quando voltar.
static CHEIAS: Mutex<Vec<Cheia>> = Mutex::new(Vec::new());
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cheia {
    h: isize,
    pid: u32,
    estilo: i32,
    maxima: bool,
    r: [i32; 4],
}
impl Cheia {
    fn escrever(&self) -> String {
        let [a, b, c, d] = self.r;
        format!("{} {} {} {} {a} {b} {c} {d}", self.h, self.pid, self.estilo, self.maxima as i32)
    }
    fn ler(l: &str) -> Option<Cheia> {
        let v: Vec<i64> = l.split(' ').map(|n| n.parse().ok()).collect::<Option<_>>()?;
        let [h, pid, estilo, maxima, a, b, c, d] = v[..] else { return None };
        Some(Cheia { h: h as isize, pid: pid as u32, estilo: estilo as i32, maxima: maxima != 0, r: [a, b, c, d].map(|n| n as i32) })
    }
}
/// NUNCA PRESA ENQUANTO SE MEXE NUMA JANELA: o gancho do teclado também a lê, e um programa lento pararia o teclado
/// do PC inteiro.
fn cheias() -> std::sync::MutexGuard<'static, Vec<Cheia>> {
    CHEIAS.lock().unwrap_or_else(|e| e.into_inner())
}
fn anotar_cheias(v: &[Cheia]) {
    if cfg!(test) {
        return;
    }
    let p = crate::session_store::directory().join("telas-cheias.txt");
    let _ = if v.is_empty() { std::fs::remove_file(&p) } else { std::fs::write(&p, v.iter().map(Cheia::escrever).collect::<Vec<_>>().join("\n")) };
}
pub fn em_tela_cheia_nossa(h: HWND) -> bool {
    cheias().iter().any(|c| c.h == h.0 as isize)
}
unsafe fn com_moldura(c: &Cheia) {
    let h = HWND(c.h as *mut _);
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    // O número da janela é reaproveitado: com outro dono, é outra.
    if pid != c.pid || !responde(h) {
        return;
    }
    SetWindowLongW(h, GWL_STYLE, c.estilo & !(WS_MAXIMIZE.0 as i32));
    let [x, y, x2, y2] = c.r;
    let _ = SetWindowPos(h, None, x, y, x2 - x, y2 - y, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
    if c.maxima {
        let _ = ShowWindow(h, SW_SHOWMAXIMIZED);
    }
}
unsafe fn tela_cheia_nossa(h: HWND) {
    let era = cheias().iter().find(|c| c.h == h.0 as isize).copied();
    if let Some(c) = era {
        com_moldura(&c);
        let v = {
            let mut v = cheias();
            v.retain(|x| x.h != c.h);
            v.clone()
        };
        return anotar_cheias(&v);
    }
    let telas = telas();
    let Some(t) = telas.get(onde(&telas, h)).filter(|t| responde(h) && !tela_cheia(h, t)) else { return };
    let estilo = GetWindowLongW(h, GWL_STYLE);
    let maxima = IsZoomed(h).as_bool();
    if maxima {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    let mut r = RECT::default();
    let _ = GetWindowRect(h, &mut r);
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    let v = {
        let mut v = cheias();
        v.retain(|c| IsWindow(HWND(c.h as *mut _)).as_bool());
        v.push(Cheia { h: h.0 as isize, pid, estilo, maxima, r: [r.left, r.top, r.right, r.bottom] });
        v.clone()
    };
    // Primeiro anota: se o Matrix cair no meio, a moldura volta do mesmo jeito.
    anotar_cheias(&v);
    SetWindowLongW(h, GWL_STYLE, estilo & !((WS_CAPTION.0 | WS_THICKFRAME.0 | WS_MAXIMIZE.0) as i32));
    let (w, a) = (t.tudo.right - t.tudo.left, t.tudo.bottom - t.tudo.top);
    let _ = SetWindowPos(h, HWND_TOP, t.tudo.left, t.tudo.top, w, a, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
}
/// Todas com a moldura de antes: o Matrix está fechando, ou voltou depois de cair.
pub fn devolver_molduras() {
    let mut v = std::mem::take(&mut *cheias());
    if !cfg!(test) {
        if let Ok(t) = std::fs::read_to_string(crate::session_store::directory().join("telas-cheias.txt")) {
            v.extend(t.lines().filter_map(Cheia::ler));
        }
    }
    v.dedup_by_key(|c| c.h);
    for c in &v {
        unsafe { com_moldura(c) };
    }
    if !v.is_empty() {
        anotar_cheias(&[]);
    }
}

unsafe fn atalho_de_janela(d: &mut DasSetas, h: HWND, qual: Atalho) {
    match qual {
        Atalho::TelaCheia => tela_cheia_nossa(h),
        Atalho::Tela(n) => {
            let telas = telas();
            let de = onde(&telas, h);
            if telas.len() > 1 && responde(h) {
                levar(h, telas[(de as i32 + n).rem_euclid(telas.len() as i32) as usize].alca);
            }
        }
        Atalho::Arranjar => {
            if !d.arranjo.as_ref().is_some_and(|a| a.h == h) {
                d.arranjo = como_esta(h).map(|p| Arrumando::nova(h, p));
            }
            if let Some(a) = d.arranjo.as_mut().filter(|a| responde(a.h)) {
                arranjar_a_tela(a);
            }
        }
        _ => {
            let menos = if qual == Atalho::SoEsta { h } else { HWND::default() };
            let a_vista: Vec<HWND> = das_outras().into_iter().filter(|j| *j != menos && responde(*j) && !IsIconic(*j).as_bool()).collect();
            d.escondidas.retain(|(j, _)| IsIconic(*j).as_bool());
            let devolve = match qual {
                Atalho::DevolverTudo => true,
                Atalho::MinimizarTudo => false,
                // Abriu outra depois: some ela também, em vez de voltarem todas.
                _ => a_vista.is_empty() && !d.escondidas.is_empty(),
            };
            if devolve {
                for (j, antes) in d.escondidas.drain(..) {
                    voltar_para(j, antes);
                }
            } else {
                // Da de baixo para a de cima: voltando nessa ordem, a pilha fica como era.
                for j in a_vista.into_iter().rev() {
                    if let Some(antes) = como_esta(j) {
                        d.escondidas.push((j, antes));
                        let _ = ShowWindowAsync(j, SW_SHOWMINNOACTIVE);
                    }
                }
            }
        }
    }
}

unsafe fn andar_pela_seta(d: &mut DasSetas, h: HWND, para: Direction) {
    let telas = telas();
    let i = onde(&telas, h);
    let (Some(t), true) = (telas.get(i), responde(h) && !IsIconic(h).as_bool()) else { return };
    if tela_cheia(h, t) {
        return;
    }
    // A que tem tamanho mínimo não coube no lugar, e medida pareceria solta: vale o pedido, se ninguém a moveu.
    let visto = molduras(h).map(|m| m.1);
    let de = d.ultima.as_ref().filter(|u| u.0.h == h && Some(u.1) == visto).and_then(|u| u.0.lugar).unwrap_or_else(|| medir(h, t));
    if let (Lugar::Livre, Some(r)) = (de, visto) {
        d.soltas.retain(|s| s.0 != h.0 as isize && IsWindow(HWND(s.0 as *mut _)).as_bool());
        d.soltas.push((h.0 as isize, r));
    }
    let Some(mut a) = como_esta(h).map(|p| Arrumando::nova(h, p)) else { return };
    match seta_em(de, para) {
        Seta::Nada => return,
        Seta::Minimiza => {
            d.ultima = None;
            anotar_encaixe(h, None);
            let _ = ShowWindowAsync(h, SW_MINIMIZE);
            return;
        }
        Seta::Anda(Passo::Aqui(l)) => {
            if matches!(l, Lugar::Livre | Lugar::Cheia) {
                anotar_encaixe(h, None);
            }
            colocar(&mut a, t, l);
            // Só na tela em que ela estava solta: noutra, a posição não diz nada.
            let meio = |r: &RECT| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
            if let Some(r) = d.soltas.iter().find(|s| l == Lugar::Livre && s.0 == h.0 as isize).map(|s| s.1).filter(|r| PtInRect(&t.tudo, meio(r)).as_bool()) {
                por(h, r);
            }
        }
        Seta::Anda(Passo::Vizinha(l)) => {
            let rs: Vec<RECT> = telas.iter().map(|t| t.tudo).collect();
            match vizinha(&rs, i, para) {
                Some(v) => mudar_de_tela(&mut a, t, &telas[v], l),
                // Sem tela daquele lado, dá a volta nesta.
                None => colocar(&mut a, t, l),
            }
        }
    }
    d.ultima = molduras(h).map(|m| (a, m.1, std::time::Instant::now()));
}

/// A última que as setas puseram num pedaço da tela, se foi agora: quem vai para os outros?
unsafe fn perguntar_pelos_outros(d: &DasSetas) {
    let Some((a, r, quando)) = &d.ultima else { return };
    if quando.elapsed() > std::time::Duration::from_secs(5) || molduras(a.h).map(|m| m.1) != Some(*r) {
        return;
    }
    let telas = telas();
    let Some(t) = telas.get(onde(&telas, a.h)) else { return };
    if let Some((arranjo, zona)) = a.lugar.and_then(|l| arranjo_do_lugar(t.livre, l)) {
        crate::arrasto::perguntar(a.h.0 as isize, t.alca, arranjo, zona);
    }
}

unsafe fn trabalhar(rx: mpsc::Receiver<Pedido>) {
    let mut das_setas = DasSetas::default();
    let mut agora: Option<Arrumando> = None;
    let mut reservadas: Vec<isize> = Vec::new();
    let mut juntadas: Vec<(HWND, isize, WINDOWPLACEMENT)> = Vec::new();
    let mut memoria = crate::memoria_telas::Memoria::default();
    let mut nomes: Nomes = (Vec::new(), Default::default());
    let mut lugares = if cfg!(test) { Default::default() } else { crate::lugar_dos_apps::Lugares::abrir(crate::session_store::directory().join("lugares-dos-apps.txt")) };
    while let Ok(p) = rx.recv() {
        match p {
            Pedido::Lembrar => {
                LEMBRANDO.store(false, std::sync::atomic::Ordering::Release);
                lembrar_agora(&mut memoria, &mut nomes, &mut lugares);
                continue; // nada mudou para a tela: não acorda o laço
            }
            Pedido::Comecar(h) => {
                let h = HWND(h as *mut _);
                agora = None;
                if !responde(h) {
                    continue;
                }
                let Some(antes) = como_esta(h) else { continue };
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                }
                let _ = SetWindowPos(h, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                agora = Some(Arrumando::nova(h, antes));
            }
            Pedido::Andar(d) => {
                if let Some(a) = agora.as_mut().filter(|a| responde(a.h)) {
                    andar_um(a, d);
                }
            }
            Pedido::Seta { janela, para } => andar_pela_seta(&mut das_setas, HWND(janela as *mut _), para),
            Pedido::Perguntar => perguntar_pelos_outros(&das_setas),
            Pedido::Renascer { janela, tela } => renascer_agora(&mut lugares, HWND(janela as *mut _), tela),
            Pedido::Por { janela, tela, lugar } => {
                let h = HWND(janela as *mut _);
                let telas = telas();
                if let (true, Some(t), Some(mut a)) = (responde(h), telas.iter().find(|t| t.alca == tela), como_esta(h).map(|p| Arrumando::nova(h, p))) {
                    let de = &telas[onde(&telas, h)];
                    if de.alca == tela { colocar(&mut a, t, lugar) } else { mudar_de_tela(&mut a, de, t, lugar) }
                    das_setas.ultima = molduras(h).map(|m| (a, m.1, std::time::Instant::now()));
                }
            }
            Pedido::Atalho { janela, qual } => atalho_de_janela(&mut das_setas, HWND(janela as *mut _), qual),
            Pedido::Tela(n) => {
                if let Some(a) = agora.as_mut().filter(|a| responde(a.h)) {
                    let telas = telas();
                    let de = onde(&telas, a.h);
                    if telas.len() > 1 {
                        let para = (de as i32 + n).rem_euclid(telas.len() as i32) as usize;
                        let lugar = a.lugar.unwrap_or_else(|| medir(a.h, &telas[de]));
                        mudar_de_tela(a, &telas[de], &telas[para], lugar);
                    }
                }
            }
            Pedido::Desfazer => {
                if let Some(a) = agora.take() {
                    for (h, antes) in a.par.into_iter().chain(a.grupo.into_iter().filter(|g| g.0 != a.h)) {
                        anotar_encaixe(h, None);
                        voltar_para(h, antes);
                    }
                    anotar_encaixe(a.h, None);
                    voltar_para(a.h, a.antes);
                }
            }
            Pedido::Dividir => {
                if let Some(a) = agora.as_mut().filter(|a| responde(a.h)) {
                    dividir_a_tela(a);
                }
            }
            Pedido::Arranjar => {
                if let Some(a) = agora.as_mut().filter(|a| responde(a.h)) {
                    arranjar_a_tela(a);
                }
            }
            Pedido::Encaixar { janela, alvo, mostrar } => {
                let h = HWND(janela as *mut _);
                if responde(h) {
                    por_varias(&[(h, alvo)]);
                    if mostrar {
                        por_cima(h);
                    }
                }
            }
            Pedido::Acompanhar(janelas) => acompanhar_a_divisa(janelas),
            Pedido::Levar { janela, tela, cursor } => {
                let h = HWND(janela as *mut _);
                levar(h, tela);
                if cursor {
                    cursor_junto(janela as usize);
                }
            }
            Pedido::Assumir { janela, tela, frente } => {
                let h = HWND(janela as *mut _);
                if responde(h) {
                    levar(h, tela);
                    let telas = telas();
                    let estilo = GetWindowLongW(h, GWL_STYLE) as u32;
                    // Aviso, instalador e janela de abertura têm tamanho fixo: só mudam de tela.
                    if estilo & WS_MAXIMIZEBOX.0 != 0 && estilo & WS_THICKFRAME.0 != 0 && !IsIconic(h).as_bool() && !telas.get(onde(&telas, h)).is_some_and(|t| tela_cheia(h, t)) && !IsZoomed(h).as_bool() {
                        let mut r = 0usize;
                        let _ = SendMessageTimeoutW(h, WM_SYSCOMMAND, WPARAM(SC_MAXIMIZE as usize), LPARAM(0), SMTO_ABORTIFHUNG, 800, Some(&mut r));
                    }
                    if frente {
                        SwitchToThisWindow(h, true);
                    }
                }
            }
            Pedido::Adiante(janela) => {
                let h = HWND(janela as *mut _);
                let telas = telas();
                if telas.len() > 1 && IsWindow(h).as_bool() {
                    levar(h, telas[(onde(&telas, h) + 1) % telas.len()].alca);
                }
            }
            Pedido::Juntar(tela) => {
                if juntadas.is_empty() {
                    let telas = telas();
                    // De baixo para cima não importa: ninguém muda de ordem, só de tela.
                    for j in crate::alternar::listar(HWND::default()) {
                        let h = HWND(j.hwnd as *mut _);
                        // Sem tela lida (no meio de uma troca de monitores), nada se move: o
                        // índice cru derrubaria a Tungsten inteira (panic = abort).
                        if !responde(h) || IsIconic(h).as_bool() || telas.get(onde(&telas, h)).map_or(true, |t| tela_cheia(h, t)) {
                            continue;
                        }
                        if let Some(antes) = como_esta(h) {
                            if levar(h, tela) {
                                juntadas.push((h, tela, antes));
                            }
                        }
                    }
                } else {
                    for (h, tela, antes) in juntadas.drain(..) {
                        // A que a pessoa já levou para outro lugar fica onde ela pôs.
                        if IsWindow(h).as_bool() && crate::monitors::of_window(h).0 as isize == tela {
                            voltar_para(h, antes);
                        }
                    }
                }
                JUNTOU.store(!juntadas.is_empty(), std::sync::atomic::Ordering::Release);
            }
            Pedido::Reservar { barra, faixa } => {
                let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: HWND(barra as *mut _), uEdge: ABE_BOTTOM, rc: faixa, ..Default::default() };
                // De novo do zero: o Explorer pode ter reiniciado e esquecido dela.
                SHAppBarMessage(ABM_REMOVE, &mut d);
                if IsWindow(d.hWnd).as_bool() && SHAppBarMessage(ABM_NEW, &mut d) != 0 {
                    d.uEdge = ABE_BOTTOM;
                    d.rc = faixa;
                    SHAppBarMessage(ABM_SETPOS, &mut d);
                    if !reservadas.contains(&barra) {
                        reservadas.push(barra);
                    }
                }
            }
            Pedido::Devolver(barra) => {
                if let Some(i) = reservadas.iter().position(|b| *b == barra) {
                    reservadas.swap_remove(i);
                    let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: HWND(barra as *mut _), ..Default::default() };
                    SHAppBarMessage(ABM_REMOVE, &mut d);
                }
            }
            Pedido::Aviso(tx) => {
                let _ = tx.send(());
            }
        }
        crate::wake::notify();
    }
}

/// As telas da última leitura e o aparelho de cada uma. O nome custa uma consulta ao driver:
/// só é lido de novo quando o arranjo muda.
type Nomes = (Vec<(isize, RECT)>, std::collections::HashMap<isize, String>);

/// O programa e o tipo da janela: a de configurações de um programa não toma o lugar da principal dele.
unsafe fn chave_do_app(h: HWND, icone: &str) -> Option<String> {
    let exe = icone.strip_prefix("app-icone:").filter(|e| !e.is_empty())?;
    let mut c = [0u16; 128];
    let n = GetClassNameW(h, &mut c) as usize;
    // Há classe com um número novo a cada vez que o programa abre.
    let classe: String = String::from_utf16_lossy(&c[..n]).chars().filter(|c| !c.is_ascii_digit()).collect();
    Some(format!("{}|{classe}", exe.to_lowercase()))
}
/// O lugar solto dela na tela em que está. `None`: minimizada, em tela cheia ou de tamanho fixo.
unsafe fn lugar_do_app(h: HWND, t: &Tela) -> Option<crate::lugar_dos_apps::Lugar> {
    if IsIconic(h).as_bool() || tela_cheia(h, t) || em_tela_cheia_nossa(h) || GetWindowLongW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 == 0 {
        return None;
    }
    let maxima = IsZoomed(h).as_bool();
    // O retângulo solto de uma maximizada vem contado da área livre da tela principal: serve pelo tamanho e pela
    // distância até o canto da tela dela.
    let r = if maxima { como_esta(h)?.rcNormalPosition } else { molduras(h)?.1 };
    Some(crate::lugar_dos_apps::Lugar { r: [r.left - t.livre.left, r.top - t.livre.top, r.right - r.left, r.bottom - r.top], maxima, escala: escala(t) })
}
unsafe fn renascer_agora(lugares: &mut crate::lugar_dos_apps::Lugares, h: HWND, tela: isize) {
    let telas = telas();
    let i = onde(&telas, h);
    let (Some(de), Some(t)) = (telas.get(i), telas.iter().find(|t| t.alca == tela)) else { return };
    if !responde(h) {
        return;
    }
    let (Some(agora), Some(chave)) = (lugar_do_app(h, de), chave_do_app(h, &crate::alternar::detalhes(h).icone)) else { return };
    let Some(l) = lugares.de_quem_nasce(h.0 as usize, &chave) else { return };
    let [x, y, w, a] = crate::lugar_dos_apps::cabe(l, (t.livre.right - t.livre.left, t.livre.bottom - t.livre.top), escala(t));
    let alvo = RECT { left: t.livre.left + x, top: t.livre.top + y, right: t.livre.left + x + w, bottom: t.livre.top + y + a };
    if agora.maxima != l.maxima || !l.maxima && molduras(h).map(|m| m.1) != Some(alvo) || de.alca != t.alca {
        soltar_do_maximo(h);
        por(h, alvo);
        if l.maxima {
            colocar(&mut Arrumando::nova(h, WINDOWPLACEMENT::default()), t, Lugar::Cheia);
        }
    }
}

unsafe fn lembrar_agora(memoria: &mut crate::memoria_telas::Memoria, nomes: &mut Nomes, lugares: &mut crate::lugar_dos_apps::Lugares) {
    let telas = telas();
    let arranjo: Vec<_> = telas.iter().map(|t| (t.alca, t.tudo)).collect();
    if arranjo != nomes.0 {
        let lista = crate::monitors::list();
        let achadas: std::collections::HashMap<isize, String> =
            telas.iter().filter_map(|t| lista.iter().find(|m| m.rect == t.tudo && !m.id.is_empty()).map(|m| (t.alca, m.id.clone()))).collect();
        // No meio da troca as duas leituras não batem: fica para a próxima olhada.
        if achadas.len() != telas.len() {
            return;
        }
        *nomes = (arranjo, achadas);
    }
    let abertas = crate::alternar::listar(HWND::default());
    let v = abertas.iter().filter_map(|j| {
        let h = HWND(j.hwnd as *mut _);
        Some((j.hwnd, chave_do_app(h, &j.icone)?, lugar_do_app(h, telas.get(onde(&telas, h))?)?))
    }).collect();
    lugares.olhar(v, |h| IsWindow(HWND(h as *mut _)).as_bool());
    lugares.guardar();
    let janelas: Vec<crate::memoria_telas::Janela> = abertas
        .iter()
        .filter_map(|j| {
            let h = HWND(j.hwnd as *mut _);
            let t = &telas.get(onde(&telas, h))?;
            if tela_cheia(h, t) {
                return None;
            }
            let p = como_esta(h)?;
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let r = p.rcNormalPosition;
            Some(crate::memoria_telas::Janela { h: j.hwnd, pid, tela: nomes.1.get(&t.alca)?.clone(), posicao: [r.left, r.top, r.right, r.bottom, p.showCmd as i32] })
        })
        .collect();
    let ids: Vec<String> = nomes.1.values().cloned().collect();
    for v in memoria.olhar(std::time::Instant::now(), &ids, &janelas) {
        let h = HWND(v.h as *mut _);
        let (Some(mut p), Some(alca)) = (como_esta(h), nomes.1.iter().find(|(_, id)| **id == v.tela).map(|(a, _)| *a)) else { continue };
        let [left, top, right, bottom, estado] = v.posicao;
        p.rcNormalPosition = RECT { left, top, right, bottom };
        p.showCmd = estado as u32;
        voltar_para(h, p);
        // A tela voltou em outro ponto do arranjo: a posição antiga cai fora dela.
        // Minimizada não: levá-la a abriria sozinha.
        if !IsIconic(h).as_bool() {
            levar(h, alca);
        }
    }
}

unsafe fn responde(h: HWND) -> bool {
    IsWindow(h).as_bool() && !IsHungAppWindow(h).as_bool()
}

unsafe fn onde(telas: &[Tela], h: HWND) -> usize {
    let m = crate::monitors::of_window(h).0 as isize;
    telas.iter().position(|t| t.alca == m).unwrap_or(0)
}

/// O retângulo da janela e o da moldura que se vê.
unsafe fn molduras(h: HWND) -> Option<(RECT, RECT)> {
    let (mut cru, mut visto) = (RECT::default(), RECT::default());
    GetWindowRect(h, &mut cru).ok()?;
    if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut visto as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).is_err() {
        visto = cru;
    }
    Some((cru, visto))
}

unsafe fn medir(h: HWND, t: &Tela) -> Lugar {
    if IsZoomed(h).as_bool() {
        return Lugar::Cheia;
    }
    molduras(h).map_or(Lugar::Livre, |(_, v)| lugar_de(v, t.livre))
}

/// Jogo ou vídeo em tela cheia: não se encaixa (sairia da tela cheia com a janela torta).
unsafe fn tela_cheia(h: HWND, t: &Tela) -> bool {
    let mut r = RECT::default();
    !IsZoomed(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && crate::monitors::covers(r, crate::monitors::client_on_screen(h), t.tudo)
}

unsafe fn andar_um(a: &mut Arrumando, d: Direction) {
    let telas = telas();
    let i = onde(&telas, a.h);
    let Some(t) = telas.get(i) else { return };
    if tela_cheia(a.h, t) {
        return;
    }
    match passo(a.lugar.unwrap_or_else(|| medir(a.h, t)), d) {
        Passo::Aqui(l) => colocar(a, t, l),
        Passo::Vizinha(l) => {
            let rs: Vec<RECT> = telas.iter().map(|t| t.tudo).collect();
            if let Some(v) = vizinha(&rs, i, d) {
                mudar_de_tela(a, t, &telas[v], l);
            }
        }
    }
}

/// Quanto o Windows aumenta tudo nesta tela: 1 em 100%.
pub unsafe fn escala(t: &Tela) -> f32 {
    let (mut x, mut y) = (96u32, 96u32);
    let _ = GetDpiForMonitor(t.monitor(), MDT_EFFECTIVE_DPI, &mut x, &mut y);
    x.max(48) as f32 / 96.
}

unsafe fn mudar_de_tela(a: &mut Arrumando, de: &Tela, para: &Tela, lugar: Lugar) {
    if tela_cheia(a.h, de) {
        // A regra dos jogos: sem bordas anda e cobre a tela nova; exclusiva fica.
        let _ = crate::monitors::levar_jogo(a.h, para.monitor());
        return;
    }
    soltar_do_maximo(a.h);
    if let Some((_, visto)) = molduras(a.h) {
        por(a.h, solta_em(visto, de.livre, para.livre, escala(para) / escala(de)));
    }
    if lugar == Lugar::Livre {
        a.lugar = Some(Lugar::Livre);
    } else {
        colocar(a, para, lugar);
    }
}

unsafe fn soltar_do_maximo(h: HWND) {
    if IsZoomed(h).as_bool() || IsIconic(h).as_bool() {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}

unsafe fn colocar(a: &mut Arrumando, t: &Tela, lugar: Lugar) {
    match lugar {
        Lugar::Livre => soltar_do_maximo(a.h),
        Lugar::Cheia => {
            // Pelo comando do menu da janela: quem maximiza é o próprio programa, e o foco
            // não sai da barra. Janela sem o botão de maximizar fica como está.
            if GetWindowLongW(a.h, GWL_STYLE) as u32 & WS_MAXIMIZEBOX.0 == 0 {
                return;
            }
            let mut r = 0usize;
            let _ = SendMessageTimeoutW(a.h, WM_SYSCOMMAND, WPARAM(SC_MAXIMIZE as usize), LPARAM(0), SMTO_ABORTIFHUNG, 800, Some(&mut r));
        }
        _ => {
            soltar_do_maximo(a.h);
            let mut alvo = retangulo(t.livre, lugar);
            if GetWindowLongW(a.h, GWL_STYLE) as u32 & WS_THICKFRAME.0 == 0 {
                // Tamanho fixo: no meio do lugar, sem esticar.
                if let Some((_, v)) = molduras(a.h) {
                    let (w, h) = (v.right - v.left, v.bottom - v.top);
                    let left = alvo.left + ((alvo.right - alvo.left - w) / 2).max(0);
                    let top = alvo.top + ((alvo.bottom - alvo.top - h) / 2).max(0);
                    alvo = RECT { left, top, right: left + w, bottom: top + h };
                }
            }
            por(a.h, alvo);
            anotar_encaixe(a.h, molduras(a.h).map(|m| m.1));
        }
    }
    a.lugar = Some(lugar);
}

/// Põe a moldura VISÍVEL da janela em `alvo`. Em até duas vezes: ao entrar numa tela de
/// outra escala a borda invisível muda de tamanho, e o programa pode se redimensionar.
unsafe fn por(h: HWND, alvo: RECT) {
    for _ in 0..2 {
        let Some((cru, visto)) = molduras(h) else { return };
        if visto == alvo {
            return;
        }
        let r = com_borda(alvo, cru, visto);
        let _ = SetWindowPos(h, HWND::default(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

/// O retângulo a pedir para que a parte visível fique em `alvo`.
pub fn com_borda(alvo: RECT, cru: RECT, visto: RECT) -> RECT {
    RECT {
        left: alvo.left - (visto.left - cru.left),
        top: alvo.top - (visto.top - cru.top),
        right: alvo.right + (cru.right - visto.right),
        bottom: alvo.bottom + (cru.bottom - visto.bottom),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn a_beira_da_tela_encaixa() {
        use Lugar::*;
        let t = r(1920, 0, 1920 + 3840, 2160);
        let em = |x, y| crate::arranjo::na_borda(t, POINT { x, y }, 2.);
        assert_eq!([em(1920, 1000), em(5759, 1000), em(1921, 10), em(5759, 2100), em(3000, 0)], [Some(Esquerda), Some(Direita), Some(CimaEsquerda), Some(BaixoDireita), Some(Cheia)]);
        // Longe das beiras, embaixo, e na tela ao lado.
        assert_eq!([em(1940, 1000), em(3000, 2159), em(3000, 40), em(1919, 1000)], [None; 4]);
    }

    #[test]
    fn as_setas_do_teclado() {
        use Direction::*;
        use Lugar::*;
        assert_eq!([seta_em(Livre, Left), seta_em(Esquerda, Up), seta_em(Cheia, Down)], [Seta::Anda(Passo::Aqui(Esquerda)), Seta::Anda(Passo::Aqui(CimaEsquerda)), Seta::Anda(Passo::Aqui(Livre))]);
        assert_eq!([seta_em(Livre, Down), seta_em(BaixoDireita, Down), seta_em(Cheia, Up)], [Seta::Minimiza, Seta::Minimiza, Seta::Nada]);
        use crate::arranjo::Arranjo;
        let deitada = r(0, 0, 1921, 1040);
        assert_eq!([Esquerda, Direita, CimaDireita, BaixoEsquerda, Livre, Cheia].map(|l| arranjo_do_lugar(deitada, l)), [Some((Arranjo::Duas, 0)), Some((Arranjo::Duas, 1)), Some((Arranjo::Grade, 1)), Some((Arranjo::Grade, 2)), None, None]);
        // Em pé, meia tela ao lado não é pedaço de arranjo nenhum: não se pergunta.
        assert_eq!(arranjo_do_lugar(r(0, 0, 1080, 1880), Esquerda), None);
        assert!(arranjo_do_lugar(r(0, 0, 1080, 1880), CimaDireita).is_some());
    }

    /// As setas numa janela de verdade, uma tela só ou várias. Roda na área separada (`scripts/area-separada.py`).
    #[test]
    #[ignore = "só na área de trabalho separada"]
    fn as_setas_numa_janela() {
        use windows::core::w;
        assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
        unsafe {
            // O processo inteiro, como o Matrix: a fila das janelas tem a thread dela.
            windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).unwrap();
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("setas"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 200, 200, 700, 500, None, None, None, None).unwrap();
            let bombear = |ms: u64| {
                let ate = std::time::Instant::now() + std::time::Duration::from_millis(ms);
                while std::time::Instant::now() < ate {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            };
            bombear(100);
            let lugar = || {
                let t = telas();
                let i = onde(&t, h);
                (i, medir(h, &t[i]))
            };
            let (tela, solta) = (lugar().0, molduras(h).unwrap().1);
            assert_eq!(lugar().1, Lugar::Livre);
            for (d, quer) in [(Direction::Left, Lugar::Esquerda), (Direction::Up, Lugar::CimaEsquerda), (Direction::Right, Lugar::CimaDireita), (Direction::Down, Lugar::Direita), (Direction::Down, Lugar::BaixoDireita), (Direction::Up, Lugar::Direita), (Direction::Up, Lugar::CimaDireita), (Direction::Up, Lugar::Cheia), (Direction::Up, Lugar::Cheia), (Direction::Down, Lugar::Livre)] {
                let t = std::time::Instant::now();
                seta(h.0 as usize, d);
                while lugar() != (tela, quer) {
                    assert!(t.elapsed().as_secs() < 3, "{d:?} não levou a {quer:?}: {:?}", lugar());
                    bombear(2);
                }
                eprintln!("{d:?} -> {quer:?}: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
                bombear(60);
                assert_eq!(lugar(), (tela, quer));
            }
            assert_eq!(molduras(h).unwrap().1, solta, "de volta ao tamanho e ao lugar de antes");
            seta(h.0 as usize, Direction::Down);
            bombear(400);
            assert!(IsIconic(h).as_bool(), "de solta, minimiza");
            // Win+D: somem as duas, e voltam como estavam (a maximizada, maximizada).
            let _ = ShowWindow(h, SW_SHOWMAXIMIZED);
            let g = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("outra"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 300, 300, 600, 400, None, None, None, None).unwrap();
            bombear(200);
            let solta = molduras(g).unwrap().1;
            let some = || (IsIconic(h).as_bool(), IsIconic(g).as_bool());
            for (qual, quer) in [(Atalho::AreaDeTrabalho, (true, true)), (Atalho::AreaDeTrabalho, (false, false)), (Atalho::SoEsta, (true, false)), (Atalho::SoEsta, (false, false)), (Atalho::MinimizarTudo, (true, true)), (Atalho::DevolverTudo, (false, false))] {
                atalho(g.0 as usize, qual);
                let t = std::time::Instant::now();
                while some() != quer {
                    assert!(t.elapsed().as_secs() < 3, "{qual:?}: {:?}", some());
                    bombear(2);
                }
                bombear(120);
                assert!(some() == quer && (quer.0 || IsZoomed(h).as_bool()) && (quer.1 || molduras(g).unwrap().1 == solta), "{qual:?}");
            }
            // Win+Enter: a tela toda sem moldura, e de volta ao que era.
            let (cru, estilo) = (molduras(g).unwrap().0, GetWindowLongW(g, GWL_STYLE));
            let tudo = telas()[tela].tudo;
            for (quer, cheia) in [(tudo, true), (cru, false)] {
                atalho(g.0 as usize, Atalho::TelaCheia);
                let t = std::time::Instant::now();
                while molduras(g).unwrap().0 != quer || em_tela_cheia_nossa(g) != cheia {
                    assert!(t.elapsed().as_secs() < 3, "{:?} {quer:?}", molduras(g).unwrap().0);
                    bombear(2);
                }
                bombear(60);
                assert_eq!(GetWindowLongW(g, GWL_STYLE) as u32 & WS_CAPTION.0 == 0, cheia);
            }
            assert_eq!((GetWindowLongW(g, GWL_STYLE), molduras(g).unwrap().0), (estilo, cru));
            let c = Cheia { h: 5, pid: 9, estilo: -7, maxima: true, r: [-1, 2, 3, 4] };
            assert_eq!((Cheia::ler(&c.escrever()), Cheia::ler("1 2 x")), (Some(c), None));
            // Win+Z: as duas lado a lado.
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            bombear(150);
            atalho(g.0 as usize, Atalho::Arranjar);
            let t = std::time::Instant::now();
            let lado = |j: HWND| { let t = telas(); medir(j, &t[onde(&t, j)]) };
            while (lado(g), lado(h)) != (Lugar::Esquerda, Lugar::Direita) {
                assert!(t.elapsed().as_secs() < 3, "{:?} {:?}", lado(g), lado(h));
                bombear(2);
            }
            let _ = DestroyWindow(g);
            let _ = DestroyWindow(h);
        }
    }

    /// Quanto demora entre a janela de outro programa aparecer e o Matrix saber dela: o jeito de antes, de
    /// olhar a cada 80 ms, contra o aviso do Windows. Roda na área separada (`scripts/area-separada.py`).
    #[test]
    #[ignore = "abre janelas de outro processo"]
    fn a_janela_nova_e_percebida_na_hora() {
        use std::time::{Duration, Instant};
        unsafe {
            // Sem nome de programa, o vigia sai na primeira: o de uma rodada não pesa na seguinte.
            let eu = String::new();
            let medir = |novo: bool| -> f64 {
                let havia: std::collections::HashSet<usize> = crate::alternar::listar(HWND::default()).iter().map(|j| j.hwnd).collect();
                let (tx, rx) = mpsc::channel();
                let (exe, vistas) = (eu.clone(), havia.clone());
                std::thread::spawn(move || {
                    if novo {
                        return vigiar_novas(exe, vistas, Duration::from_secs(8), |h| drop(tx.send((Instant::now(), h))));
                    }
                    let fim = Instant::now() + Duration::from_secs(8);
                    while Instant::now() < fim {
                        std::thread::sleep(Duration::from_millis(80));
                        for j in crate::alternar::listar(HWND::default()) {
                            if !vistas.contains(&j.hwnd) && do_programa(&j.icone, &exe) {
                                return drop(tx.send((Instant::now(), j.hwnd)));
                            }
                        }
                    }
                });
                let visto = std::thread::spawn(move || {
                    let fim = Instant::now() + Duration::from_secs(8);
                    while Instant::now() < fim {
                        if FindWindowW(windows::core::w!("tungsten-ajudante"), None).is_ok_and(|h| IsWindowVisible(h).as_bool()) {
                            return Instant::now();
                        }
                        std::hint::spin_loop();
                    }
                    panic!("o ajudante não abriu");
                });
                let filho = crate::teste_duas_telas::Filho::nascer("nasce");
                let t0 = visto.join().unwrap();
                let (t, h) = rx.recv_timeout(Duration::from_secs(8)).expect("não percebeu a janela");
                assert_eq!(h, filho.1 .0 as usize, "percebeu outra janela");
                drop(filho);
                std::thread::sleep(Duration::from_millis(60));
                t.saturating_duration_since(t0).as_secs_f64() * 1000.
            };
            let (mut antes, mut depois) = (Vec::new(), Vec::new());
            for _ in 0..30 {
                antes.push(medir(false));
                depois.push(medir(true));
            }
            for (nome, v) in [("antes", &mut antes), ("depois", &mut depois)] {
                v.sort_by(f64::total_cmp);
                println!("{nome}: mediana {:.1} ms, pior {:.1} ms", v[v.len() / 2], v[v.len() - 1]);
            }
            assert!(depois[depois.len() / 2] < antes[antes.len() / 2]);
        }
    }

    #[test]
    fn metades_e_quartos_cobrem_a_area_sem_fresta() {
        let t = r(-1921, 0, 0, 1041);
        let (e, d) = (retangulo(t, Lugar::Esquerda), retangulo(t, Lugar::Direita));
        assert_eq!((e.left, e.right, d.right), (t.left, d.left, t.right));
        let (c, b) = (retangulo(t, Lugar::CimaEsquerda), retangulo(t, Lugar::BaixoEsquerda));
        assert_eq!((c.top, c.bottom, b.bottom), (t.top, b.top, t.bottom));
        for l in [Lugar::Cheia, Lugar::Esquerda, Lugar::Direita, Lugar::CimaEsquerda, Lugar::CimaDireita, Lugar::BaixoEsquerda, Lugar::BaixoDireita] {
            assert_eq!(lugar_de(retangulo(t, l), t), l);
        }
        assert_eq!(lugar_de(r(-1500, 100, -700, 800), t), Lugar::Livre);
    }

    #[test]
    fn a_direita_repetida_atravessa_para_a_outra_tela() {
        assert_eq!(passo(Lugar::Livre, Direction::Right), Passo::Aqui(Lugar::Direita));
        assert_eq!(passo(Lugar::Direita, Direction::Right), Passo::Vizinha(Lugar::Esquerda));
        assert_eq!(passo(Lugar::Esquerda, Direction::Right), Passo::Aqui(Lugar::Direita));
        // Ida e volta no mesmo lugar.
        assert_eq!(passo(Lugar::Esquerda, Direction::Left), Passo::Vizinha(Lugar::Direita));
        assert_eq!(passo(Lugar::Cheia, Direction::Down), Passo::Aqui(Lugar::Livre));
    }

    #[test]
    fn a_vizinha_certa_com_telas_de_tamanhos_e_alturas_diferentes() {
        // Uma TV à esquerda, o monitor no meio, outro à direita e um em cima.
        let t = [r(-3840, -500, 0, 1660), r(0, 0, 2560, 1440), r(2560, 200, 4480, 1280), r(300, -1080, 2220, 0)];
        assert_eq!(vizinha(&t, 1, Direction::Left), Some(0));
        assert_eq!(vizinha(&t, 1, Direction::Right), Some(2));
        assert_eq!(vizinha(&t, 1, Direction::Up), Some(3));
        assert_eq!(vizinha(&t, 1, Direction::Down), None);
        assert_eq!(vizinha(&t, 0, Direction::Right), Some(1), "a mais perto, não a última");
        assert_eq!(vizinha(&t, 0, Direction::Left), None);
        assert_eq!(vizinha(&t[..1], 0, Direction::Right), None);
    }

    #[test]
    fn solta_vai_proporcional_e_cabe_inteira() {
        let (de, para) = (r(0, 0, 2560, 1392), r(2560, 0, 6400, 2064));
        let v = solta_em(r(0, 0, 1280, 696), de, para, 1.5);
        assert_eq!(v, r(2560, 0, 4480, 1044), "no canto continua no canto, do mesmo tamanho aos olhos");
        let v = solta_em(r(640, 348, 1920, 1044), de, para, 1.5);
        assert_eq!((v.left - para.left, para.right - v.right), (960, 960), "no meio continua no meio");
        let v = solta_em(r(0, 0, 2400, 1300), de, r(-1280, 0, 0, 680), 1.);
        assert_eq!(v, r(-1280, 0, 0, 680), "maior que a tela nova é cortada a ela");
    }

    #[test]
    fn dividir_usa_a_metade_que_sobra_e_passa_por_todas() {
        assert_eq!(metades(Lugar::Cheia), (Lugar::Esquerda, Lugar::Direita));
        assert_eq!(metades(Lugar::BaixoDireita), (Lugar::Direita, Lugar::Esquerda));
        assert_eq!(seguinte(&[3, 5, 8], None), Some(3));
        assert_eq!(seguinte(&[3, 5, 8], Some(5)), Some(8));
        assert_eq!(seguinte(&[3, 5, 8], Some(8)), Some(3));
        assert_eq!(seguinte(&[3, 5], Some(99)), Some(3), "a anterior fechou");
        assert_eq!(seguinte(&[], Some(1)), None);
    }

    #[test]
    fn so_as_janelas_do_programa_aberto_mudam_de_tela() {
        assert!(do_programa("app-icone:c:\\ff\\firefox.exe", "c:\\ff\\firefox.exe"));
        assert!(!do_programa("app-icone:c:\\d\\discord.exe", "c:\\ff\\firefox.exe"));
        assert!(!do_programa("", "c:\\ff\\firefox.exe"));
        assert!(do_programa("", ""));
    }

    #[test]
    fn a_borda_invisivel_vai_para_fora() {
        let v = com_borda(r(0, 0, 1280, 1392), r(100, 100, 914, 707), r(107, 100, 907, 700));
        assert_eq!(v, r(-7, 0, 1287, 1399));
    }

    /// Os arranjos com janelas de outros programas (`JANELAS`: os títulos, separados por `|`; três ou mais).
    /// Feito para a área separada (`scripts/area-separada.py`): não usa mouse nem foco.
    #[test]
    #[ignore = "move janelas de outros programas"]
    fn arranjos_de_verdade() {
        use crate::arranjo::{zonas, Arranjo};
        use windows::Win32::UI::HiDpi::*;
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let v: Vec<HWND> = std::env::var("JANELAS").unwrap().split('|').map(|t| FindWindowW(None, &windows::core::HSTRING::from(t)).unwrap()).collect();
            let visto = |h: HWND| molduras(h).unwrap().1;
            let todas = || v.iter().map(|h| visto(*h)).collect::<Vec<_>>();
            let pronto = || { esperar(std::time::Duration::from_secs(3)); std::thread::sleep(std::time::Duration::from_millis(150)) };
            let t = telas()[onde(&telas(), v[0])];
            let antes = todas();
            comecar(v[0].0 as usize);
            for (vez, quero) in (0..6).zip([Arranjo::Duas, Arranjo::Principal, Arranjo::Tres, Arranjo::UmaEDuas, Arranjo::Centro, Arranjo::Duas]) {
                let t0 = std::time::Instant::now();
                arranjar();
                esperar(std::time::Duration::from_secs(3));
                let ms = t0.elapsed().as_secs_f32() * 1000.;
                pronto();
                let (z, agora) = (zonas(t.livre, quero), todas());
                eprintln!("{vez} {quero:?}: {ms:.1} ms");
                assert_eq!(agora[0], z[0], "{quero:?}: a principal");
                assert!(z.iter().all(|z| agora.contains(z)), "{quero:?}: {agora:?}");
                if z.len() < v.len() {
                    assert_eq!(agora.iter().filter(|a| antes.contains(a)).count(), v.len() - z.len(), "quem sobra volta");
                }
            }
            desfazer();
            pronto();
            assert_eq!(todas(), antes, "o desfazer");
            // Encaixadas pela paleta, e a divisa.
            let z = zonas(t.livre, Arranjo::UmaEDuas);
            for (h, z) in v.iter().zip(&z) {
                encaixar_em(h.0 as usize, *z);
            }
            pronto();
            assert_eq!(todas(), z);
            let presas = encaixadas(v[0], &t);
            assert_eq!(presas.len(), 3);
            let menor = RECT { right: z[0].right - 300, ..z[0] };
            por(v[0], menor);
            acompanhar(presas);
            pronto();
            assert_eq!(todas(), [menor, RECT { left: menor.right, ..z[1] }, RECT { left: menor.right, ..z[2] }]);
            // Tirada do lugar, ela deixa de ser vizinha.
            por(v[1], RECT { left: 100, top: 100, right: 900, bottom: 700 });
            assert_eq!(encaixadas(v[0], &t).len(), 2);
            assert!(encaixadas(v[1], &t).is_empty());
            eprintln!("divisa: ok");
        }
    }

    /// O caminho inteiro numa janela de verdade, transparente e sem foco (ninguém a vê):
    /// metade, quarto, metade, maximizada, solta, e o desfazer. `-- --ignored encaixe_de_verdade --nocapture`.
    #[test]
    #[ignore = "cria uma janela transparente"]
    fn encaixe_de_verdade() {
        use windows::core::w;
        use windows::Win32::UI::HiDpi::*;
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            DefWindowProcW(h, m, w, l)
        }
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("tungsten-teste-encaixe"), ..Default::default() });
            let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("tungsten-teste-encaixe"), w!("teste"), WS_OVERLAPPEDWINDOW, 300, 200, 900, 600, None, None, None, None).unwrap();
            SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let bombear = || {
                let fim = std::time::Instant::now() + std::time::Duration::from_millis(400);
                while std::time::Instant::now() < fim {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            bombear();
            let frente = GetForegroundWindow();
            let antes = molduras(h).unwrap();
            let t = telas()[onde(&telas(), h)];
            comecar(h.0 as usize);
            let mut saiu = Vec::new();
            for (d, quero) in [(Direction::Left, Lugar::Esquerda), (Direction::Up, Lugar::CimaEsquerda), (Direction::Right, Lugar::CimaDireita), (Direction::Down, Lugar::Direita)] {
                andar(d);
                bombear();
                saiu.push((quero, molduras(h).unwrap().1, retangulo(t.livre, quero)));
            }
            andar(Direction::Up);
            andar(Direction::Up);
            bombear();
            let maxima = IsZoomed(h).as_bool();
            andar(Direction::Down);
            bombear();
            let solta = !IsZoomed(h).as_bool();
            desfazer();
            bombear();
            let depois = molduras(h).unwrap();
            let mesma_frente = GetForegroundWindow() == frente;
            let _ = DestroyWindow(h);
            eprintln!("{saiu:#?}\nmaxima={maxima} solta={solta} antes={antes:?} depois={depois:?} frente igual={mesma_frente}");
            assert!(saiu.iter().all(|(_, a, b)| a == b));
            assert!(maxima && solta);
            assert_eq!(antes, depois);
        }
    }
}
