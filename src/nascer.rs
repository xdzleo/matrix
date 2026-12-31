//! O APP NASCE NA TELA EM QUE FOI ABERTO, e só nela. O Windows abre cada programa onde ele estava da última vez:
//! quem clica numa tela via o app aparecer na outra.
//!
//! COM PEDIDO (a barra, o Iniciar, o Executar, a área de trabalho, a dashboard): a tela é a do clique, sem palpite.
//! A janela é do pedido quando o programa é o que se abriu, ou descende dele (o iniciador do Discord e o da Steam
//! abrem outro), ou nasceu logo depois dele sem outro pai. O programa que só abre uma vez responde trazendo a janela
//! que já tinha: ela vem também.
//!
//! SEM PEDIDO (um atalho do Explorer, um link): a tela é a do cursor na hora em que o programa começou, e só se a
//! pessoa tinha acabado de mexer em algo. O que abre sozinho fica onde nasceu.
//!
//! POR EVENTOS DO WINDOWS, numa thread que dorme. `EVENT_OBJECT_CREATE`, com um pedido em vigor: a janela ainda
//! escondida já vai para a tela certa, e aparece lá. `SHOW` e `UNCLOAKED` (o app da Loja): confere, e corrige quem se
//! pôs em outro lugar ao abrir. `SYSTEM_FOREGROUND`: a janela que já existia.
//!
//! NEM PISCA NA OUTRA. De fora sempre se chega uns milésimos depois. Por isso o app que o Matrix abre recebe o aviso de
//! criação EM CONTEXTO (`native/barra/nascer.h`): a janela é posta na tela pela própria thread que a cria, antes
//! de aparecer. Vale só para os processos desse app, só enquanto ele abre, e nunca em jogo, loja de jogos ou pasta
//! com anti-cheat (`pode_entrar`).
//!
//! NO JOGO, NA LOJA DE JOGOS E NO DE 32 BITS, TUDO POR FORA, e antes de a tela ser redesenhada. A thread daqui passa à
//! frente de tudo enquanto há pedido, e a mudança de lugar vai com `SWP_NOSENDCHANGING`: o Windows a aplica na hora, sem
//! perguntar ao programa, que está carregando e não responde (`mover_ja`). Quem cuida da própria escala, com telas de escalas
//! diferentes, o Windows consulta de qualquer jeito: essa janela sai da vista na hora e chega à tela certa quando ele responder. Só no instante em que a janela nasce: mover
//! um jogo já em tela cheia exclusiva derrubou um deles (ver `monitors::levar_jogo`).
//!
//! CADA JANELA É LEVADA AO NASCER, e depois é da pessoa. Quem a move de fato é `encaixe`.
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK, WINEVENTPROC};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;

/* ---------------- a decisão, sem chamar o Windows ---------------- */

/// Um segundo, na unidade em que o Windows conta a hora dos processos.
const SEGUNDO: u64 = 10_000_000;
/// Quanto antes do programa a pessoa tem de ter apertado algo para ele ser dela.
const MEXEU: u64 = 3 * SEGUNDO;
/// Até quando a janela de um programa ainda é a de abertura.
const NOVO: u64 = 60 * SEGUNDO;
/// Quanto um pedido espera pela primeira janela.
const ESPERA: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Passo {
    quando: u64,
    tela: isize,
    /// A hora do último toque no mouse, no teclado ou no controle.
    toque: u64,
}

/// Por onde o cursor andou no último minuto.
#[derive(Default)]
struct Rastro(VecDeque<Passo>);

impl Rastro {
    fn anotar(&mut self, quando: u64, tela: isize, toque: u64) {
        if self.0.back().is_some_and(|p| p.quando > quando) {
            // O relógio do PC foi acertado para trás.
            self.0.clear();
        }
        while self.0.len() > 1 && self.0[1].quando + NOVO < quando {
            self.0.pop_front();
        }
        self.0.push_back(Passo { quando, tela, toque });
    }
    /// Em que tela a pessoa estava em `quando`, se tinha acabado de mexer em algo.
    fn tela_em(&self, quando: u64) -> Option<isize> {
        let i = self.0.iter().rposition(|p| p.quando <= quando)?;
        // O toque que abriu o programa pode só ter sido visto na olhada seguinte.
        let perto = [self.0.get(i), self.0.get(i + 1)];
        perto.iter().flatten().any(|p| p.toque <= quando + SEGUNDO && p.toque + MEXEU >= quando).then_some(self.0[i].tela)
    }
}

/// O processo de uma janela: ele, quando começou, e quem o abriu (o pai, o avô...), do mais perto ao mais longe.
#[derive(Clone, Debug, Default)]
struct Dela {
    exe: String,
    pid: u32,
    nasceu: u64,
    pais: Vec<(u32, String)>,
    /// A linha de quem o abriu acaba num processo que já saiu, ou no Explorer: ninguém mais responde por ele.
    sem_pai: bool,
}

/// O que a pessoa pediu para abrir.
#[derive(Clone, Debug)]
struct Pedido {
    /// Em minúsculas; vazio num app da Loja ou num arquivo: vale a primeira janela que nascer.
    exe: String,
    tela: isize,
    cursor: bool,
    quando: u64,
    em: Instant,
    ate: Instant,
    /// As janelas que já existiam, e a que estava na frente.
    havia: HashSet<isize>,
    frente: isize,
    frente_nossa: bool,
    /// Os processos que já se sabe que são dele.
    pids: Vec<u32>,
    achou: bool,
    /// A janela que já existia, na frente desde quando, e se veio por causa do pedido.
    antiga: Option<(isize, Instant, bool)>,
}

impl Pedido {
    fn dele(&self, d: &Dela) -> bool {
        if self.exe.is_empty() {
            return false;
        }
        d.exe == self.exe || self.pids.contains(&d.pid) || d.nasceu + SEGUNDO >= self.quando && d.pais.iter().any(|(p, e)| self.pids.contains(p) || *e == self.exe)
            || !self.achou && d.sem_pai && d.nasceu >= self.quando && d.nasceu <= self.quando + 20 * SEGUNDO
    }

    /// Esta janela, que acabou de aparecer, é a que se pediu?
    fn serve(&self, h: isize, d: &Dela) -> bool {
        // Sem nome de programa, só a que não existia: qualquer outra seria palpite.
        if self.exe.is_empty() { !self.achou && !self.havia.contains(&h) } else { self.dele(d) }
    }

    fn achei(&mut self, d: &Dela, agora: Instant) {
        self.achou = true;
        self.antiga = None;
        if !self.pids.contains(&d.pid) {
            self.pids.push(d.pid);
        }
        // A janela de abertura some e vem a de verdade. No programa que já estava aberto, logo depois quem abre
        // outra janela é a pessoa.
        self.ate = agora + if d.nasceu + SEGUNDO >= self.quando { ESPERA } else { Duration::from_secs(3) };
    }

    /// O programa respondeu com a janela que já tinha? Se ela veio para a frente por causa do pedido, basta um
    /// instante; se já estava lá, ou se foi o Windows que a pôs ao fechar uma janela nossa, espera-se a nova.
    fn quando_a_antiga(&self) -> Option<Instant> {
        let (_, desde, veio) = self.antiga.filter(|_| !self.achou)?;
        Some(if veio { desde + Duration::from_millis(250) } else { (self.em + Duration::from_millis(2500)).max(desde + Duration::from_millis(250)) })
    }
}

/// O que se sabe de uma janela que apareceu sem pedido.
#[derive(Clone, Copy, Debug)]
struct Nova {
    tela: isize,
    agora: u64,
    /// Quando o programa dela começou.
    nasceu: u64,
    /// Quem estava na frente era o mesmo programa.
    do_mesmo: bool,
}

/// Para que tela a janela vai; `None`: fica onde nasceu.
fn destino(n: Nova, rastro: &Rastro) -> Option<isize> {
    let novo = n.nasceu + NOVO >= n.agora;
    let tela = if novo {
        rastro.tela_em(n.nasceu)
    } else if n.do_mesmo {
        None
    } else {
        // O programa já estava aberto e foi chamado de fora (um atalho, um link): vale agora.
        rastro.tela_em(n.agora)
    }?;
    (tela != n.tela).then_some(tela)
}

/* ---------------- quem pede ---------------- */

static LIGADO: AtomicBool = AtomicBool::new(false);
static TELAS: AtomicU32 = AtomicU32::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// A janela na mão da pessoa (`arrasto`): essa ninguém leva.
pub static NA_MAO: AtomicIsize = AtomicIsize::new(0);
static CHEGARAM: Mutex<Vec<(Pedido, Option<String>)>> = Mutex::new(Vec::new());
static FILHOS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// Quem abre espera o combinado estar pronto antes de deixar o programa andar.
static ESPERAM: Mutex<Vec<std::sync::mpsc::Sender<()>>> = Mutex::new(Vec::new());
/// Há pedido em vigor.
static VALENDO: AtomicBool = AtomicBool::new(false);
/// O jogo que a pessoa abriu por uma tela: o processo, quando nasceu, e a tela.
static JOGO: Mutex<Option<(u32, u64, isize)>> = Mutex::new(None);
/// As mudanças de lugar pedidas por fora. Uma pode ficar presa num programa que não responde: há mais de uma mão.
static MOVER: Mutex<Option<(std::sync::mpsc::Sender<Mudanca>, std::sync::Arc<Mutex<std::sync::mpsc::Receiver<Mudanca>>>)>> = Mutex::new(None);
static LIVRES: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// Acima de toda tela, e ainda perto da de antes: a escala não muda, e o Windows não tem o que perguntar.
const FORA_DA_VISTA: i32 = -20_000;

#[derive(Clone, Copy)]
struct Mudanca {
    h: isize,
    alvo: RECT,
    /// O tamanho vai junto: é a que cobre a tela.
    tamanho: bool,
    /// Sai da vista antes.
    fora: bool,
}
/// As pastas dos jogos da pessoa, em minúsculas.
static JOGOS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// A tela onde o app que o controle abriu deve nascer, e até quando isso vale.
static DO_CONTROLE: Mutex<Option<(isize, Instant)>> = Mutex::new(None);

const MUDOU: u32 = WM_APP + 61;
const PEDIU: u32 = WM_APP + 62;
/// Não é aviso do Windows: a primeira janela de um processo.
const PROCESSO: u32 = 0;
const CLASSE: PCWSTR = w!("matrix-nascer");
/// A área de trabalho é outro processo: o pedido dela vem numa mensagem com esta marca.
const DA_AREA: usize = 0x4d4e_4153;

fn sem_veneno<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Chamada pelo laço a cada volta: barata quando nada mudou.
pub fn acertar(ligado: bool, jogos: &[std::path::PathBuf]) {
    {
        let mut j = sem_veneno(&JOGOS);
        if j.len() != jogos.len() || j.iter().zip(jogos).any(|(a, b)| !b.as_os_str().eq_ignore_ascii_case(a.as_str())) {
            *j = jogos.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
        }
    }
    let telas = unsafe { GetSystemMetrics(SM_CMONITORS) }.max(0) as u32;
    let mudou = LIGADO.swap(ligado, Ordering::AcqRel) != ligado;
    if TELAS.swap(telas, Ordering::AcqRel) != telas || mudou {
        if ligado && THREAD.load(Ordering::Acquire) == 0 {
            comecar();
        } else {
            dizer(MUDOU);
        }
    }
}

/// O programa mora com os jogos? Esse tem a tela dele, escolhida nas Configurações. `exe` em minúsculas.
fn de_jogo(exe: &str) -> bool {
    exe.contains(r"\steamapps\common\") || exe.contains(r"\xboxgames\") || crate::jogo_sem_foco::protegido(exe) || crate::processos::anti_cheat(exe.rsplit('\\').next().unwrap_or(""))
        || sem_veneno(&JOGOS).iter().any(|p| p.len() > 3 && exe.strip_prefix(p.trim_end_matches('\\')).is_some_and(|r| r.starts_with('\\')))
}

/// As lojas de jogos têm guardas próprios, que podem estranhar código de outro programa.
const LOJAS: &[&str] = &["steam", "epic", "ea", "origin", "battle.net", "riot", "league", "valorant", "ubisoft", "upc", "uplay", "rockstar", "galaxy", "gog", "faceit", "esea", "bethesda", "wargaming", "xbox", "gaming"];

/// Dá para pôr a janela na tela por dentro deste programa?
fn pode_entrar(exe: &str) -> bool {
    #[cfg(test)]
    if testes::SO_POR_FORA.load(Ordering::Acquire) {
        return false;
    }
    // Olhar a pasta custa alguns milésimos: cada programa, uma vez.
    static VISTOS: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());
    if let Some(v) = sem_veneno(&VISTOS).iter().find(|v| v.0 == exe) {
        return v.1;
    }
    let nome = exe.rsplit('\\').next().unwrap_or("");
    let pasta = Path::new(exe).parent();
    let pode = !exe.is_empty() && !de_jogo(exe) && !LOJAS.iter().any(|l| nome.starts_with(l)) && !crate::processos::protegido(nome) && nome != "explorer.exe"
        && crate::jogo_sem_foco::arquitetura(Path::new(exe)) == Some("x64") && crate::dlss5_ficha::anti_cheat(&[pasta]).is_none();
    let mut v = sem_veneno(&VISTOS);
    if v.len() > 200 {
        v.clear();
    }
    v.push((exe.into(), pode));
    pode
}

/// A tela que a pessoa escolheu para o jogo aberto, ao clicar nele: vale mais que "jogos sempre nesta tela".
pub fn tela_do_jogo() -> Option<isize> {
    let (pid, nasceu, tela) = (*sem_veneno(&JOGO))?;
    let vive = unsafe { crate::bridge_win::nascido(pid) } == Some(nasceu);
    (vive && crate::monitors::rect_of_id(tela).is_some()).then_some(tela)
}

/// Muda a janela de lugar sem esperar pelo programa dela.
fn mover_ja(m: Mudanca) {
    use windows::Win32::System::Threading::*;
    unsafe fn mao(rx: std::sync::Arc<Mutex<std::sync::mpsc::Receiver<Mudanca>>>) {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        // Sem o aviso de antes o lugar muda já; o de depois é que espera o programa atender.
        const COMO: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0 | SWP_NOSENDCHANGING.0);
        loop {
            let Ok(m) = sem_veneno(&rx).recv() else { return };
            LIVRES.fetch_sub(1, Ordering::AcqRel);
            let (h, r) = (HWND(m.h as *mut _), m.alvo);
            let mut a = RECT::default();
            if m.fora && GetWindowRect(h, &mut a).is_ok() {
                let _ = SetWindowPos(h, HWND::default(), a.left, FORA_DA_VISTA, 0, 0, COMO | SWP_NOSIZE);
            }
            let _ = SetWindowPos(h, HWND::default(), r.left, r.top, r.right - r.left, r.bottom - r.top, if m.tamanho { COMO } else { COMO | SWP_NOSIZE });
            LIVRES.fetch_add(1, Ordering::AcqRel);
        }
    }
    let mut fila = sem_veneno(&MOVER);
    let (tx, rx) = fila.get_or_insert_with(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        (tx, std::sync::Arc::new(Mutex::new(rx)))
    });
    // Uma mão pode estar presa num programa que não responde: sempre há outra pronta.
    while LIVRES.load(Ordering::Acquire) < 2 {
        let rx = rx.clone();
        LIVRES.fetch_add(1, Ordering::AcqRel);
        if std::thread::Builder::new().name("matrix-mover".into()).spawn(move || unsafe { mao(rx) }).is_err() {
            LIVRES.fetch_sub(1, Ordering::AcqRel);
            break;
        }
    }
    let _ = tx.send(m);
}

/// A janela está esperando fora da vista?
unsafe fn fora_da_vista(h: HWND) -> bool {
    let mut r = RECT::default();
    GetWindowRect(h, &mut r).is_ok() && r.top <= FORA_DA_VISTA / 2 && !IsIconic(h).as_bool()
}

/// Espera a thread daqui atender o que se acabou de deixar para ela, sem prender quem abre.
fn esperar(m: u32) {
    let (tx, rx) = std::sync::mpsc::channel();
    sem_veneno(&ESPERAM).push(tx);
    dizer(m);
    let _ = rx.recv_timeout(Duration::from_millis(250));
}

fn dizer(m: u32) {
    let t = THREAD.load(Ordering::Acquire);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, m, WPARAM(0), LPARAM(0));
        }
    }
}

fn comecar() {
    static UM: Mutex<()> = Mutex::new(());
    let _um = sem_veneno(&UM);
    if THREAD.load(Ordering::Acquire) != 0 {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if std::thread::Builder::new().name("matrix-nascer".into()).spawn(move || unsafe { laco(tx) }).is_ok() {
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}

/// O QUE SE ABRE AGORA NASCE NESTA TELA. Chamar ANTES de abrir: as janelas de agora são as que já existiam.
/// `exe` vazio: não se sabe o programa. `cursor`: quem abre é o controle, e o cursor vai junto.
pub fn pedir(exe: &str, tela: isize, cursor: bool) {
    *sem_veneno(&DO_CONTROLE) = cursor.then(|| (tela, Instant::now() + ESPERA));
    if crate::encaixe::telas().len() < 2 {
        return;
    }
    comecar();
    chegou(exe.to_lowercase(), tela, cursor, None);
    esperar(PEDIU);
}

/// O pedido de agora criou este processo, que ainda não andou.
pub fn e_este(pid: u32) {
    if VALENDO.load(Ordering::Acquire) {
        sem_veneno(&FILHOS).push(pid);
        esperar(PEDIU);
    }
}

/// O mesmo, de dentro do processo da área de trabalho. O Matrix pode não estar ouvindo: aí o Windows escolhe.
pub fn pedir_da_area(arquivo: &Path, tela: isize) {
    let texto: Vec<u16> = arquivo.to_string_lossy().encode_utf16().collect();
    let mut b: Vec<u8> = (tela as i64).to_le_bytes().to_vec();
    b.extend(texto.iter().flat_map(|c| c.to_le_bytes()));
    let c = COPYDATASTRUCT { dwData: DA_AREA, cbData: b.len() as u32, lpData: b.as_mut_ptr().cast() };
    unsafe {
        if let Ok(h) = FindWindowExW(HWND_MESSAGE, None, CLASSE, None) {
            let mut r = 0usize;
            let _ = SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&c as *const _ as isize), SMTO_ABORTIFHUNG, 200, Some(&mut r));
        }
    }
}

fn chegou(exe: String, tela: isize, cursor: bool, arquivo: Option<String>) {
    unsafe {
        let frente = GetAncestor(GetForegroundWindow(), GA_ROOT);
        let em = Instant::now();
        let p = Pedido {
            exe, tela, cursor, quando: hora(), em, ate: em + ESPERA,
            havia: crate::alternar::listar(HWND::default()).iter().map(|j| j.hwnd as isize).collect(),
            frente: frente.0 as isize,
            frente_nossa: crate::bridge_win::dono(frente) == std::process::id() || crate::monitors::is_shell(frente),
            pids: Vec::new(), achou: false, antiga: None,
        };
        sem_veneno(&CHEGARAM).push((p, arquivo));
        VALENDO.store(true, Ordering::Release);
    }
    dizer(PEDIU);
}

/// Onde o app que o controle abriu há pouco deve nascer.
pub fn destino_do_controle() -> Option<isize> {
    sem_veneno(&DO_CONTROLE).filter(|(_, ate)| Instant::now() < *ate).map(|d| d.0)
}

/* ---------------- quem ouve ---------------- */

/// Uma janela que apareceu e ainda não foi resolvida: o título e o tamanho podem vir depois, e a levada é conferida.
struct Espera {
    h: isize,
    do_mesmo: bool,
    /// Já tinha sido vista: só um pedido mexe nela.
    conhecida: bool,
    ate: Instant,
    olhar_em: Instant,
    levada: Option<isize>,
    vezes: u8,
}

#[derive(Default)]
struct Estado {
    pedidos: Vec<Pedido>,
    esperando: Vec<Espera>,
    vistas: HashSet<(isize, u32)>,
    rastro: Rastro,
    passo_em: Option<Instant>,
    aparecem: Vec<HWINEVENTHOOK>,
    criadas: Vec<HWINEVENTHOOK>,
    dentro: Vec<(u32, HWINEVENTHOOK)>,
    dll: Option<Option<Dll>>,
}

/// O que se usa de `native/barra/nascer.h`.
#[derive(Clone, Copy)]
struct Dll {
    modulo: HMODULE,
    evento: WINEVENTPROC,
    por: unsafe extern "system" fn(u32, i64, u32) -> BOOL,
}
unsafe fn carregar() -> Option<Dll> {
    use windows::Win32::System::LibraryLoader::GetProcAddress;
    let modulo = crate::barra_tarefas::dll()?;
    let (evento, por) = (GetProcAddress(modulo, windows::core::s!("MatrixNascerEvento"))?, GetProcAddress(modulo, windows::core::s!("MatrixNascerPor"))?);
    Some(Dll { modulo, evento: Some(std::mem::transmute(evento)), por: std::mem::transmute(por) })
}

/// De quanto em quanto se anota em que tela o cursor está, com duas ou mais.
const PASSO: Duration = Duration::from_millis(400);

thread_local! {
    /// Os processos que já criaram alguma janela desde o pedido: o novo é olhado na primeira, mesmo que seja só uma peça.
    static PIDS: RefCell<HashSet<u32>> = RefCell::new(HashSet::new());
    /// O aviso, a janela, e a hora dele (`GetTickCount`).
    static AVISOS: RefCell<Vec<(u32, isize, u32)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn evento(_: HWINEVENTHOOK, qual: u32, h: HWND, objeto: i32, filho: i32, _: u32, quando: u32) {
    if h.0.is_null() || objeto != OBJID_WINDOW.0 || filho != 0 || !matches!(qual, EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED | EVENT_SYSTEM_FOREGROUND | EVENT_OBJECT_LOCATIONCHANGE) {
        return;
    }
    if qual == EVENT_OBJECT_CREATE {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if PIDS.with(|p| p.borrow_mut().insert(pid)) {
            AVISOS.with(|a| a.borrow_mut().push((PROCESSO, h.0 as isize, quando)));
        }
    }
    // Do Windows chega cada botão, menu e dica: o que não é janela de programa para aqui.
    let (estilo, ex) = (GetWindowLongW(h, GWL_STYLE) as u32, GetWindowLongW(h, GWL_EXSTYLE) as u32);
    if estilo & WS_CHILD.0 != 0 || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
        return;
    }
    // Sem barra de título, só a que tem tamanho de janela: o jogo sem borda e a de abertura. As outras são peças do programa.
    if qual == EVENT_OBJECT_CREATE && estilo & WS_CAPTION.0 != WS_CAPTION.0 {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() || r.right - r.left < 200 || r.bottom - r.top < 100 {
            return;
        }
    }
    AVISOS.with(|a| a.borrow_mut().push((qual, h.0 as isize, quando)));
}

unsafe extern "system" fn janela(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m != WM_COPYDATA {
        return DefWindowProcW(h, m, w, l);
    }
    let Some(c) = (l.0 as *const COPYDATASTRUCT).as_ref() else { return LRESULT(0) };
    if c.dwData != DA_AREA || c.lpData.is_null() || !(10..=65_600).contains(&c.cbData) {
        return LRESULT(0);
    }
    let b = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
    let tela = i64::from_le_bytes(b[..8].try_into().unwrap_or_default()) as isize;
    let texto: Vec<u16> = b[8..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    if crate::encaixe::telas().iter().any(|t| t.alca == tela) {
        // Ler o atalho fica para depois: quem mandou está esperando.
        chegou(String::new(), tela, false, Some(String::from_utf16_lossy(&texto)));
    }
    LRESULT(1)
}

unsafe fn laco(pronta: std::sync::mpsc::Sender<()>) {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let mut m = MSG::default();
    let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(janela), lpszClassName: CLASSE, ..Default::default() });
    if let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), CLASSE, None, WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, None, None) {
        // A área de trabalho tem os direitos da pessoa, e o Matrix os de administrador.
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
    }
    THREAD.store(GetCurrentThreadId(), Ordering::Release);
    let mut e = Estado::default();
    e.ligar();
    let _ = pronta.send(());
    loop {
        let agora = Instant::now();
        let espera = e.proxima().map_or(u32::MAX, |t| t.saturating_duration_since(agora).as_millis() as u32);
        MsgWaitForMultipleObjectsEx(None, espera, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            match m.message {
                WM_QUIT => return,
                MUDOU if m.hwnd.0.is_null() => e.ligar(),
                PEDIU if m.hwnd.0.is_null() => e.receber(),
                _ => {
                    DispatchMessageW(&m);
                }
            }
        }
        // Os pedidos antes das janelas: a do programa rápido chega junto com ele.
        e.receber();
        for (qual, h, quando) in AVISOS.with(|a| std::mem::take(&mut *a.borrow_mut())) {
            match qual {
                PROCESSO => e.processo(HWND(h as *mut _)),
                EVENT_OBJECT_CREATE => e.criada(HWND(h as *mut _), GetTickCount().wrapping_sub(quando)),
                EVENT_SYSTEM_FOREGROUND => e.na_frente(h),
                EVENT_OBJECT_LOCATIONCHANGE => e.mexeu(h),
                _ => e.apareceu(HWND(h as *mut _)),
            }
        }
        e.volta(Instant::now());
    }
}

fn hora() -> u64 {
    let t = unsafe { GetSystemTimeAsFileTime() };
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// A hora em que alguém mexeu em algo por último.
unsafe fn ultimo_toque(agora: u64) -> u64 {
    let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !GetLastInputInfo(&mut i).as_bool() {
        return 0;
    }
    agora.saturating_sub(GetTickCount().wrapping_sub(i.dwTime) as u64 * 10_000)
}

/// De quem é a janela. Os pais só interessam a quem não tem o nome do programa pedido.
unsafe fn dela(h: HWND, pais: bool) -> Option<Dela> {
    let pid = crate::bridge_win::dono(h);
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    let mut d = Dela { exe: crate::alternar::exe_de(pid).to_lowercase(), pid, nasceu: crate::bridge_win::nascido(pid)?, ..Default::default() };
    if pais {
        (d.pais, d.sem_pai) = quem_abriu(pid, d.nasceu);
    }
    Some(d)
}

unsafe fn quem_abriu(pid: u32, nasceu: u64) -> (Vec<(u32, String)>, bool) {
    let Ok(foto) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return (Vec::new(), false) };
    let mut todos = std::collections::HashMap::new();
    let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut ha = Process32FirstW(foto, &mut e).is_ok();
    while ha {
        todos.insert(e.th32ProcessID, e.th32ParentProcessID);
        ha = Process32NextW(foto, &mut e).is_ok();
    }
    let _ = CloseHandle(foto);
    let (mut v, mut de, mut antes) = (Vec::new(), pid, nasceu);
    while let Some(pai) = todos.get(&de).copied().filter(|p| *p != 0 && v.len() < 8) {
        // O número de quem já saiu o Windows dá a outro: pai mais novo que o filho não é pai.
        let Some(n) = crate::bridge_win::nascido(pai).filter(|n| *n <= antes) else {
            // Já saiu, mas o número dele ainda diz de quem se trata.
            v.push((pai, String::new()));
            return (v, true);
        };
        let exe = crate::alternar::exe_de(pai).to_lowercase();
        if exe.ends_with(r"\explorer.exe") || exe.ends_with(r"\svchost.exe") {
            return (v, true);
        }
        v.push((pai, exe));
        (de, antes) = (pai, n);
    }
    (v, false)
}

unsafe fn ganchos(quais: &[(u32, u32)]) -> Vec<HWINEVENTHOOK> {
    quais.iter().map(|q| SetWinEventHook(q.0, q.1, None, Some(evento), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)).filter(|g| !g.is_invalid()).collect()
}
unsafe fn soltar(v: &mut Vec<HWINEVENTHOOK>) {
    for g in v.drain(..) {
        let _ = UnhookWinEvent(g);
    }
}

impl Estado {
    /// Os ganchos de acordo com o que está ligado e com o que se espera.
    unsafe fn ligar(&mut self) {
        let ligado = LIGADO.load(Ordering::Acquire);
        let varias = TELAS.load(Ordering::Acquire) > 1;
        if self.passo_em.is_some() != (ligado && varias) {
            self.passo_em = (ligado && varias).then(Instant::now);
        }
        let quer = ligado || !self.pedidos.is_empty();
        if quer && self.aparecem.is_empty() {
            self.aparecem = ganchos(&[(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW), (EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_UNCLOAKED)]);
            // As que já estavam abertas não são novas.
            self.vistas = crate::alternar::listar(HWND::default()).iter().map(|j| (j.hwnd as isize, crate::bridge_win::dono(HWND(j.hwnd as *mut _)))).collect();
            self.rastro = Rastro::default();
        } else if !quer && !self.aparecem.is_empty() {
            soltar(&mut self.aparecem);
            self.esperando.clear();
            self.vistas.clear();
        }
        // O Windows cria janelas o tempo todo: só se ouve isso enquanto há o que esperar.
        if !self.pedidos.is_empty() && self.criadas.is_empty() {
            self.criadas = ganchos(&[(EVENT_OBJECT_CREATE, EVENT_OBJECT_CREATE), (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE)]);
            PIDS.with(|p| p.borrow_mut().clear());
            // Entre a janela nascer e a tela ser redesenhada há poucos milésimos.
            let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_PRIORITY_TIME_CRITICAL);
        } else if self.pedidos.is_empty() {
            soltar(&mut self.criadas);
            let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_PRIORITY_NORMAL);
            for (pid, g) in self.dentro.drain(..) {
                if let Some(Some(d)) = &self.dll {
                    (d.por)(pid, 0, 0);
                }
                let _ = UnhookWinEvent(g);
            }
            // Um pedido pode ter chegado neste instante: quem o deixou liga de novo.
            VALENDO.store(!sem_veneno(&CHEGARAM).is_empty(), Ordering::Release);
        }
    }

    /// As janelas deste processo nascem nesta tela, postas por ele mesmo.
    unsafe fn entrar(&mut self, pid: u32, exe: &str, tela: isize) {
        if pid == 0 || pid == std::process::id() || !pode_entrar(exe) {
            return;
        }
        let Some(d) = *self.dll.get_or_insert_with(|| carregar()) else { return };
        if !(d.por)(pid, tela as i64, ESPERA.as_millis() as u32 + 2000).as_bool() || self.dentro.iter().any(|x| x.0 == pid) {
            return;
        }
        let g = SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_CREATE, d.modulo, d.evento, pid, 0, WINEVENT_INCONTEXT | WINEVENT_SKIPOWNPROCESS);
        if g.is_invalid() {
            (d.por)(pid, 0, 0);
        } else {
            self.dentro.push((pid, g));
        }
    }

    /// Um processo criou a primeira janela dele: se é da família do que se abriu, as próximas já nascem no lugar.
    unsafe fn processo(&mut self, h: HWND) {
        if let Some(i) = self.do_pedido(h) {
            let (pid, tela) = (crate::bridge_win::dono(h), self.pedidos[i].tela);
            self.entrar(pid, &crate::alternar::exe_de(pid).to_lowercase(), tela);
        }
    }

    unsafe fn receber(&mut self) {
        let novos = std::mem::take(&mut *sem_veneno(&CHEGARAM));
        if !novos.is_empty() {
            for (mut p, arquivo) in novos {
                if let Some(a) = arquivo {
                    p.exe = crate::abrir_direto::programa_de(&a).unwrap_or_default();
                }
                // Abrir de novo o mesmo programa vale no lugar do pedido de antes; sem o nome, só o último vale.
                self.pedidos.retain(|q| q.exe != p.exe);
                self.pedidos.push(p);
            }
            self.ligar();
            // A que já estava na frente não avisa que está.
            for i in 0..self.pedidos.len() {
                // O programa já aberto cria a janela nova dentro de si mesmo.
                let (exe, tela) = (self.pedidos[i].exe.clone(), self.pedidos[i].tela);
                let pids: HashSet<u32> = self.pedidos[i].havia.iter().map(|h| crate::bridge_win::dono(HWND(*h as *mut _))).collect();
                for pid in pids {
                    if !exe.is_empty() && crate::alternar::exe_de(pid).eq_ignore_ascii_case(&exe) {
                        self.entrar(pid, &exe, tela);
                    }
                }
                let f = self.pedidos[i].frente;
                self.olhar_antiga(i, f, false);
            }
        }
        for pid in std::mem::take(&mut *sem_veneno(&FILHOS)) {
            if let Some(p) = self.pedidos.last_mut() {
                p.pids.push(pid);
                let tela = p.tela;
                self.entrar(pid, &crate::alternar::exe_de(pid).to_lowercase(), tela);
            }
        }
        for quem in std::mem::take(&mut *sem_veneno(&ESPERAM)) {
            let _ = quem.send(());
        }
    }

    unsafe fn olhar_antiga(&mut self, i: usize, h: isize, veio: bool) {
        let p = &self.pedidos[i];
        if p.achou || p.exe.is_empty() || p.antiga.is_some_and(|a| a.0 == h) {
            return;
        }
        let e_dele = p.havia.contains(&h) && dela(HWND(h as *mut _), false).is_some_and(|d| d.exe == p.exe);
        let veio = veio && !p.frente_nossa;
        self.pedidos[i].antiga = e_dele.then(|| (h, Instant::now(), veio));
    }

    unsafe fn na_frente(&mut self, h: isize) {
        for i in 0..self.pedidos.len() {
            // Uma janela nossa no caminho (a barra) não desfaz o que se via.
            if crate::bridge_win::dono(HWND(h as *mut _)) != std::process::id() {
                self.olhar_antiga(i, h, self.pedidos[i].frente != h);
            }
        }
    }

    /// Acabou de ser criada e ainda não apareceu: já muda de tela. Sem esperar pelo programa, que está no meio
    /// de abrir: quem confere é `apareceu`. `ha`: há quantos ms ela nasceu; a que já apareceu há mais tempo pode ser um
    /// jogo em tela cheia exclusiva, que não se move.
    unsafe fn criada(&mut self, h: HWND, ha: u32) {
        if ha > 60 && IsWindowVisible(h).as_bool() || !GetWindow(h, GW_OWNER).unwrap_or_default().0.is_null() {
            return;
        }
        let Some(tela) = self.do_pedido(h).map(|i| self.pedidos[i].tela) else { return };
        self.por_na_tela(h, tela);
    }

    /// Põe a janela que acaba de nascer na tela, por fora e já.
    unsafe fn por_na_tela(&self, h: HWND, tela: isize) {
        use windows::Win32::UI::HiDpi::*;
        let telas = crate::encaixe::telas();
        let (esta, mut r) = (crate::monitors::of_window(h).0 as isize, RECT::default());
        let (Some(de), Some(para)) = (telas.iter().find(|t| t.alca == esta), telas.iter().find(|t| t.alca == tela)) else { return };
        if esta == tela || GetWindowRect(h, &mut r).is_err() || r.right - r.left < 64 || r.bottom - r.top < 64 || r.top <= FORA_DA_VISTA / 2 {
            return;
        }
        let (a, b) = (crate::encaixe::escala(de), crate::encaixe::escala(para));
        let cobre = r.left <= de.tudo.left && r.top <= de.tudo.top && r.right >= de.tudo.right && r.bottom >= de.tudo.bottom;
        let alvo = if cobre { crate::monitors::covering_rect(r, de.tudo, para.tudo) } else { crate::encaixe::solta_em(r, de.livre, para.livre, b / a) };
        // Com outra escala, o tamanho da que não cobre a tela é o próprio programa que acerta.
        let da_escala = GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(h)) == DPI_AWARENESS_PER_MONITOR_AWARE;
        mover_ja(Mudanca { h: h.0 as isize, alvo, tamanho: cobre, fora: cobre || da_escala && a != b });
    }

    /// De que pedido é esta janela.
    unsafe fn do_pedido(&mut self, h: HWND) -> Option<usize> {
        let mut d = dela(h, false).filter(|_| !self.pedidos.is_empty())?;
        // Do último para o primeiro; o que não tem nome só leva o que nenhum outro reconhece.
        let procurar = |s: &Self, d: &Dela| (0..s.pedidos.len()).rev().find(|&i| s.pedidos[i].dele(d));
        let mut i = procurar(self, &d);
        if i.is_none() {
            (d.pais, d.sem_pai) = quem_abriu(d.pid, d.nasceu);
            i = procurar(self, &d);
        }
        if let Some(i) = i {
            // O iniciador sai de cena, e o filho dele abre outro: a família fica anotada.
            if d.nasceu + SEGUNDO >= self.pedidos[i].quando && !self.pedidos[i].pids.contains(&d.pid) {
                self.pedidos[i].pids.push(d.pid);
            }
        }
        i
    }

    /// A que já foi levada saiu do lugar: confere já, em vez de esperar a próxima olhada.
    unsafe fn mexeu(&mut self, h: isize) {
        if let Some(e) = self.esperando.iter_mut().find(|e| e.h == h) {
            let w = HWND(h as *mut _);
            if let Some(para) = e.levada.filter(|para| e.vezes < 3 && crate::monitors::of_window(w).0 as isize != *para && !fora_da_vista(w)) {
                e.vezes += 1;
                self.por_na_tela(w, para);
            }
        }
    }

    unsafe fn apareceu(&mut self, h: HWND) {
        if self.aparecem.is_empty() || !GetWindow(h, GW_OWNER).unwrap_or_default().0.is_null() {
            return;
        }
        let pid = crate::bridge_win::dono(h);
        if pid == 0 {
            return;
        }
        let agora = Instant::now();
        if let Some(e) = self.esperando.iter_mut().find(|e| e.h == h.0 as isize) {
            if e.levada.is_none() {
                e.olhar_em = agora;
            }
            return;
        }
        if self.vistas.len() > 2000 {
            self.vistas.retain(|(h, _)| IsWindow(HWND(*h as *mut _)).as_bool());
        }
        let conhecida = !self.vistas.insert((h.0 as isize, pid));
        if conhecida && self.pedidos.is_empty() {
            return;
        }
        let frente = GetForegroundWindow();
        // Ela mesma já na frente não diz de onde veio: então conta como chamada de fora.
        let do_mesmo = frente != h && !frente.0.is_null() && crate::bridge_win::dono(frente) == pid;
        self.esperando.push(Espera { h: h.0 as isize, do_mesmo, conhecida, ate: agora + if self.pedidos.is_empty() { Duration::from_secs(4) } else { ESPERA }, olhar_em: agora, levada: None, vezes: 0 });
    }

    /// Quando acordar sem ninguém chamar; `None`: só com aviso.
    fn proxima(&self) -> Option<Instant> {
        let dos_pedidos = self.pedidos.iter().flat_map(|p| [Some(p.ate), p.quando_a_antiga()]).flatten().min();
        [self.passo_em, dos_pedidos, self.esperando.iter().map(|e| e.olhar_em).min()].into_iter().flatten().min()
    }

    unsafe fn anotar(&mut self) {
        let agora = hora();
        let mut c = POINT::default();
        let _ = GetCursorPos(&mut c);
        self.rastro.anotar(agora, MonitorFromPoint(c, MONITOR_DEFAULTTONEAREST).0 as isize, ultimo_toque(agora));
    }

    unsafe fn volta(&mut self, agora: Instant) {
        if self.passo_em.is_some_and(|t| agora >= t) {
            self.passo_em = Some(agora + PASSO);
            self.anotar();
        }
        self.conferir(agora);
        for p in &mut self.pedidos {
            if p.quando_a_antiga().is_some_and(|t| agora >= t) {
                let Some((h, _, _)) = p.antiga.take() else { continue };
                p.achou = true;
                p.ate = agora + Duration::from_secs(1);
                let w = HWND(h as *mut _);
                if IsWindow(w).as_bool() && crate::monitors::of_window(w).0 as isize != p.tela && NA_MAO.load(Ordering::Acquire) != h && !de_jogo(&crate::alternar::exe_de(crate::bridge_win::dono(w)).to_lowercase()) {
                    crate::encaixe::levar_com(h as usize, p.tela, p.cursor);
                }
            }
        }
        let havia = self.pedidos.len();
        self.pedidos.retain(|p| agora < p.ate);
        if havia > 0 && self.pedidos.is_empty() {
            self.ligar();
        }
    }

    unsafe fn conferir(&mut self, agora: Instant) {
        if self.esperando.iter().all(|e| e.olhar_em > agora) {
            return;
        }
        if self.passo_em.is_some() {
            self.anotar();
        }
        let na_mao = NA_MAO.load(Ordering::Acquire);
        for mut e in std::mem::take(&mut self.esperando) {
            let h = HWND(e.h as *mut _);
            if e.olhar_em > agora {
                self.esperando.push(e);
                continue;
            }
            if agora > e.ate || !IsWindow(h).as_bool() || na_mao == e.h {
                continue;
            }
            // O programa ainda não respondeu à mudança: ela chega à tela certa quando ele atender.
            if fora_da_vista(h) && agora + Duration::from_millis(100) < e.ate {
                e.olhar_em = agora + Duration::from_millis(30);
                self.esperando.push(e);
                continue;
            }
            let tela = crate::monitors::of_window(h).0 as isize;
            if let Some(para) = e.levada {
                // Há programa que se põe no lugar de antes logo depois de aparecer: vai de novo, e não para sempre.
                if tela != para && e.vezes < 3 {
                    crate::encaixe::levar_para(e.h as usize, para);
                }
                e.vezes += 1;
                e.olhar_em = agora + Duration::from_millis(400);
                if e.vezes < 4 {
                    self.esperando.push(e);
                }
                continue;
            }
            let mut r = RECT::default();
            if !crate::alternar::e_de_app(h) || GetWindowRect(h, &mut r).is_err() || r.right - r.left < 64 || r.bottom - r.top < 64 {
                e.olhar_em = agora + Duration::from_millis(30);
                self.esperando.push(e);
                continue;
            }
            let Some(d) = dela(h, false) else { continue };
            let jogo = de_jogo(&d.exe);
            let qual = self.do_pedido(h).or_else(|| (0..self.pedidos.len()).rev().find(|&i| self.pedidos[i].serve(e.h, &d)));
            let para = if let Some(i) = qual {
                let p = &mut self.pedidos[i];
                p.achei(&d, agora);
                if jogo {
                    // Sem tamanho lembrado e sem insistir: depois de aberto, quem cuida dele é a sessão do jogo.
                    *sem_veneno(&JOGO) = Some((d.pid, d.nasceu, p.tela));
                    if tela != p.tela {
                        crate::encaixe::levar_com(e.h as usize, p.tela, p.cursor);
                    }
                    continue;
                }
                if p.exe.is_empty() {
                    p.ate = agora;
                }
                if !e.do_mesmo && !e.conhecida {
                    crate::encaixe::renascer(e.h as usize, p.tela);
                }
                crate::encaixe::levar_com(e.h as usize, p.tela, p.cursor);
                p.tela
            } else {
                // Quem cuida da TV de quem joga já escolheu a tela; e a opção pode estar desligada.
                // O jogo sem pedido tem a tela das Configurações.
                if jogo || e.conhecida || !LIGADO.load(Ordering::Acquire) || crate::guarda_tv::armada() {
                    continue;
                }
                let para = destino(Nova { tela, agora: hora(), nasceu: d.nasceu, do_mesmo: e.do_mesmo }, &self.rastro);
                // A que o programa abriu de dentro dele, ele mesmo põe no lugar.
                if !e.do_mesmo {
                    crate::encaixe::renascer(e.h as usize, para.unwrap_or(tela));
                }
                let Some(para) = para else { continue };
                crate::encaixe::levar_para(e.h as usize, para);
                para
            };
            (e.levada, e.olhar_em) = (Some(para), agora + Duration::from_millis(400));
            self.esperando.push(e);
        }
    }
}

#[cfg(test)]
#[path = "nascer_testes.rs"]
mod testes;
