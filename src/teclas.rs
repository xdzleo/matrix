//! OS ATALHOS DO WINDOWS QUE SÃO DO MATRIX: Alt+Tab (`troca_vidro`), Win+V (`copiados`), Win+R (`executar`)
//! e Win+setas com os outros de janela (`encaixe`), cada um com a sua opção. Desligado, a tecla passa e o do Windows responde. O gancho é o de `tecla_windows`:
//! um só para todos, e ele sai quando o Matrix sai (ou cai), e as teclas voltam a ser do Windows.
//!
//! O GANCHO SÓ ANOTA. O teclado do PC inteiro espera por ele: aqui se decide com o que já está na memória e se
//! manda um recado. Quem trabalha é a thread `matrix-teclas`.
//!
//! O TOQUE RÁPIDO NÃO ESPERA O DESENHO. A thread monta a lista e troca a janela sozinha, ao soltar o Alt, mesmo
//! com o laço do Matrix ocupado. O vidro só é pedido ao laço se o Alt continua apertado depois de um instante.
//!
//! NADA TOMA A FRENTE enquanto se escolhe: as teclas chegam pelo gancho, e o vidro não é ativado. A janela em
//! que se estava segue na frente até a troca, e Esc não tem nada a desfazer. Por isso a `saida_da_pessoa` e a
//! guarda da frente veem só uma troca de janela, com o gesto anotado antes, como a do Alt+Tab do Windows.
//!
//! O WIN+TAB é a mesma escolha, que fica aberta sem ninguém segurar tecla: setas, Tab, Enter, Esc e o mouse.
//!
//! QUANDO É DO WINDOWS: jogo em tela cheia exclusiva ou com anti-cheat na frente (nesse, nem o gancho por estes
//! atalhos existe), e toda vez que o vidro não abrir: a tecla segurada é devolvida, e o Alt+Tab dele abre no lugar.
use crate::encaixe::Atalho;
use crate::input::Direction;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ALT_TAB: u8 = 1;
pub const WIN_V: u8 = 2;
pub const WIN_R: u8 = 4;
pub const WIN_SETAS: u8 = 8;

/// Quanto o Alt fica apertado antes de o vidro ser pedido: um toque rápido troca sem ele piscar na tela.
const ESPERA: u32 = 50;
/// Com o vidro na tela: as janelas que fecharam saem, e um Alt solto noutra área (Ctrl+Alt+Del) é percebido.
const RONDA: u32 = 100;
/// O laço não abriu o vidro neste prazo: a tecla volta para o Windows.
const DESISTE: Duration = Duration::from_millis(400);
/// A repetição do teclado vem bem antes disto; uma descida depois é outro toque.
const REPETICAO_MS: u32 = 1_200;

static OPCOES: AtomicU8 = AtomicU8::new(0);
/// A thread que trabalha (0: não há).
static THREAD: AtomicU32 = AtomicU32::new(0);
/// Há uma escolha em curso, com o Alt apertado.
static ATIVA: AtomicBool = AtomicBool::new(false);
/// Este Alt é do Windows: a troca foi devolvida a ele.
static DO_WINDOWS: AtomicBool = AtomicBool::new(false);
/// As teclas que desceram para nós: a repetição e a subida delas também não passam.
static ENGOLIDAS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
static ENGOLIU_EM: AtomicU32 = AtomicU32::new(0);
/// Uma seta arrumou a janela, e a tecla Windows continua apertada: solta, os outros pedaços perguntam.
static ARRUMOU: AtomicBool = AtomicBool::new(false);
/// A escolha de agora fica aberta sozinha: é a do Win+Tab.
static FIXA: AtomicBool = AtomicBool::new(false);
/// A pessoa quer os atalhos também em jogo com anti-cheat (Configurações > Tela). O gancho só ouve o teclado e não
/// toca no jogo, mas quem decide o que é trapaça é o anti-cheat: por isso é uma escolha dela, desligada de fábrica.
pub static SEMPRE: AtomicBool = AtomicBool::new(false);
/// O jogo da frente tem anti-cheat.
static PROTEGIDO: AtomicBool = AtomicBool::new(false);
/// Quando o Alt+Tab de agora foi apertado (relógio de alta precisão).
static APERTOU: AtomicU64 = AtomicU64::new(0);
/// A janela do Matrix, e a que recebe os recados na thread dela.
static PAINEL: AtomicUsize = AtomicUsize::new(0);
static OUVINTE: AtomicUsize = AtomicUsize::new(0);
/// As pastas do jogo que o Matrix abriu.
static RAIZES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/* ---------------- o gancho ---------------- */

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Presas {
    alt: bool,
    ctrl: bool,
    shift: bool,
    win: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Faz {
    Passa,
    Engole,
    Comeca(i32),
    Passo(i32),
    Anda(i32, i32),
    Fecha,
    Desiste,
    Escolhe,
    /// O Alt subiu: vale a escolhida. A subida dele passa.
    Solta,
    Abre(u8),
    Seta(Direction),
    /// Win+Tab: a escolha que fica aberta.
    Fixa,
    Janela(Atalho),
    /// Win+número: o app daquele lugar da barra.
    Numero(u8),
}

fn e_alt(vk: u32) -> bool {
    [VK_MENU, VK_LMENU, VK_RMENU].iter().any(|k| k.0 as u32 == vk)
}

fn seta(vk: u32) -> Option<Direction> {
    [(VK_LEFT, Direction::Left), (VK_RIGHT, Direction::Right), (VK_UP, Direction::Up), (VK_DOWN, Direction::Down)].into_iter().find(|(k, _)| k.0 as u32 == vk).map(|(_, d)| d)
}

/// Win+letra (ou Home, ou número), e com o Shift.
fn de_janela(vk: u32, shift: bool) -> Option<Faz> {
    let k = VIRTUAL_KEY(vk as u16);
    Some(match (k, shift) {
        (VK_D, false) => Faz::Janela(Atalho::AreaDeTrabalho),
        (VK_M, false) => Faz::Janela(Atalho::MinimizarTudo),
        (VK_M, true) => Faz::Janela(Atalho::DevolverTudo),
        (VK_HOME, false) => Faz::Janela(Atalho::SoEsta),
        (VK_Z, false) => Faz::Janela(Atalho::Arranjar),
        (VK_RETURN, false) => Faz::Janela(Atalho::TelaCheia),
        (VK_LEFT, true) => Faz::Janela(Atalho::Tela(-1)),
        (VK_RIGHT, true) => Faz::Janela(Atalho::Tela(1)),
        // O zero é o décimo.
        (k, false) if (VK_0.0..=VK_9.0).contains(&k.0) => Faz::Numero(if k == VK_0 { 10 } else { (k.0 - VK_0.0) as u8 }),
        _ => return None,
    })
}

fn modificadora(vk: u32) -> bool {
    e_alt(vk) || [VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_CONTROL, VK_LCONTROL, VK_RCONTROL].iter().any(|k| k.0 as u32 == vk)
}

/// `engolida`: a descida desta tecla foi nossa e ela ainda não subiu.
fn decide(ativa: bool, opcoes: u8, vk: u32, desce: bool, engolida: bool, p: Presas) -> Faz {
    let e = |k: VIRTUAL_KEY| k.0 as u32 == vk;
    if !desce {
        return if ativa && e_alt(vk) { Faz::Solta } else if engolida { Faz::Engole } else { Faz::Passa };
    }
    let lado = if p.shift { -1 } else { 1 };
    if ativa {
        return match VIRTUAL_KEY(vk as u16) {
            _ if modificadora(vk) => Faz::Passa,
            VK_TAB => Faz::Passo(lado),
            VK_LEFT => Faz::Anda(-1, 0),
            VK_RIGHT => Faz::Anda(1, 0),
            VK_UP => Faz::Anda(0, -1),
            VK_DOWN => Faz::Anda(0, 1),
            VK_DELETE if !engolida => Faz::Fecha,
            VK_ESCAPE => Faz::Desiste,
            VK_RETURN | VK_SPACE => Faz::Escolhe,
            // Uma letra com Alt abriria um menu na janela de trás.
            _ => Faz::Engole,
        };
    }
    if engolida {
        return Faz::Engole;
    }
    if e(VK_TAB) && opcoes & ALT_TAB != 0 && p.alt && !p.ctrl && !p.win {
        return Faz::Comeca(lado);
    }
    if e(VK_TAB) && opcoes & ALT_TAB != 0 && p.win && !p.alt && !p.ctrl && !p.shift {
        return Faz::Fixa;
    }
    let so_win = p.win && !p.alt && !p.ctrl && !p.shift;
    match () {
        _ if e(VK_V) && so_win && opcoes & WIN_V != 0 => Faz::Abre(WIN_V),
        _ if e(VK_R) && so_win && opcoes & WIN_R != 0 => Faz::Abre(WIN_R),
        _ if opcoes & WIN_SETAS == 0 || !p.win || p.alt || p.ctrl => Faz::Passa,
        _ => seta(vk).filter(|_| so_win).map(Faz::Seta).or_else(|| de_janela(vk, p.shift)).unwrap_or(Faz::Passa),
    }
}

/// A janela da frente, se é de um programa e se estica. As do Matrix, a área de trabalho e um jogo sem borda não:
/// nessas a seta é do Windows.
unsafe fn que_se_arruma() -> Option<HWND> {
    let h = GetAncestor(GetForegroundWindow(), GA_ROOT);
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    (pid != 0 && pid != std::process::id() && GetWindowLongW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0).then_some(h)
}

/// Uma tecla de verdade chegou ao gancho. `true`: é nossa, e ninguém mais a vê.
pub unsafe fn gancho(k: &KBDLLHOOKSTRUCT, desce: bool) -> bool {
    let vk = k.vkCode & 0xff;
    let ativa = ATIVA.load(Ordering::Acquire);
    let (casa, bit) = (&ENGOLIDAS[vk as usize >> 5], 1u32 << (vk & 31));
    let mut engolida = casa.load(Ordering::Relaxed) & bit != 0;
    if engolida && desce && k.time.wrapping_sub(ENGOLIU_EM.load(Ordering::Relaxed)) > REPETICAO_MS {
        // A subida se perdeu (a tela de bloqueio entrou no meio): isto é outro toque.
        casa.fetch_and(!bit, Ordering::Relaxed);
        engolida = false;
    }
    let alt = e_alt(vk);
    // Quase toda tecla sai aqui, sem perguntar nada ao Windows.
    if !ativa && !engolida && !alt && ![VK_TAB, VK_V, VK_R].iter().any(|t| t.0 as u32 == vk) && !(OPCOES.load(Ordering::Relaxed) & WIN_SETAS != 0 && (seta(vk).is_some() || de_janela(vk, false).is_some())) {
        if [VK_LWIN, VK_RWIN].iter().any(|t| t.0 as u32 == vk) {
            if !desce && ARRUMOU.swap(false, Ordering::AcqRel) {
                crate::encaixe::perguntar();
            }
            // Segurada ela se repete: só a primeira descida conta.
            static BAIXA: AtomicBool = AtomicBool::new(false);
            let vale = OPCOES.load(Ordering::Relaxed) & WIN_SETAS != 0 && !PROTEGIDO.load(Ordering::Relaxed);
            if BAIXA.swap(desce, Ordering::AcqRel) != desce && (vale || !desce) {
                crate::mao_livre::tecla_windows(desce);
            }
        }
        return false;
    }
    let baixa = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
    if alt && DO_WINDOWS.load(Ordering::Relaxed) && (!desce || !baixa(VK_MENU)) {
        DO_WINDOWS.store(false, Ordering::Relaxed);
    }
    let opcoes = if PROTEGIDO.load(Ordering::Relaxed) { 0 } else { OPCOES.load(Ordering::Relaxed) };
    if !ativa && !engolida && (alt || !desce || opcoes == 0) {
        return false;
    }
    // As letras e os números são de quem digita: sem a tecla Windows, acabou aqui.
    if !ativa && !engolida && desce && de_janela(vk, false).is_some() && !baixa(VK_LWIN) && !baixa(VK_RWIN) {
        return false;
    }
    let p = if desce { Presas { alt: k.flags.0 & LLKHF_ALTDOWN.0 != 0, ctrl: baixa(VK_CONTROL), shift: baixa(VK_SHIFT), win: baixa(VK_LWIN) || baixa(VK_RWIN) } } else { Presas::default() };
    let fixa = ativa && FIXA.load(Ordering::Relaxed);
    let foi = match decide(ativa, opcoes, vk, desce, engolida, p) {
        // Na do Win+Tab ninguém segura tecla: soltar não escolhe, e outro Win+Tab a fecha.
        Faz::Solta if fixa => return false,
        Faz::Engole if fixa && desce && [VK_LWIN, VK_RWIN].iter().any(|t| t.0 as u32 == vk) => return false,
        Faz::Passo(_) if fixa && p.win && !engolida => {
            ATIVA.store(false, Ordering::Release);
            sem_funcao();
            recado(DESISTIU, 0, 0)
        }
        Faz::Passa => return false,
        Faz::Engole => true,
        Faz::Solta => {
            if ATIVA.swap(false, Ordering::AcqRel) {
                recado(SOLTOU, 0, 0);
            }
            return false;
        }
        Faz::Comeca(lado) => {
            if DO_WINDOWS.load(Ordering::Relaxed) {
                return false;
            }
            APERTOU.store(crate::input::qpc(), Ordering::Relaxed);
            FIXA.store(false, Ordering::Release);
            ATIVA.store(true, Ordering::Release);
            let foi = recado(COMECA, lado, 0);
            if foi {
                // Sem ver o Tab, a janela da frente tomaria o Alt por um toque sozinho, e abriria o menu dela.
                sem_funcao();
            } else {
                ATIVA.store(false, Ordering::Release);
            }
            foi
        }
        Faz::Passo(lado) => recado(PASSO, lado, engolida as i32),
        Faz::Anda(x, y) => recado(ANDA, x, y),
        Faz::Fecha => recado(FECHA, -1, 0),
        Faz::Desiste => {
            ATIVA.store(false, Ordering::Release);
            recado(DESISTIU, 0, 0)
        }
        Faz::Escolhe => {
            ATIVA.store(false, Ordering::Release);
            recado(SOLTOU, 0, 0)
        }
        Faz::Abre(qual) => {
            // A guarda da TV tem um gancho dela para a tecla Windows, e não veria o V nem o R.
            let foi = !crate::guarda_tv::armada() && pedir(qual);
            if foi {
                sem_funcao();
            }
            foi
        }
        Faz::Fixa => {
            APERTOU.store(crate::input::qpc(), Ordering::Relaxed);
            FIXA.store(true, Ordering::Release);
            ATIVA.store(true, Ordering::Release);
            let foi = !crate::guarda_tv::armada() && recado(COMECA, 1, 1);
            if foi {
                sem_funcao();
            } else {
                ATIVA.store(false, Ordering::Release);
            }
            foi
        }
        Faz::Numero(n) => {
            let foi = !crate::guarda_tv::armada() && crate::barra_console::tecla_do_numero(n);
            if foi {
                sem_funcao();
            }
            foi
        }
        Faz::Janela(a) => {
            // As que mexem numa janela só precisam dela; as que mexem em todas, não.
            // A que já está em tela cheia não tem mais moldura, e é ela que volta.
            let h = que_se_arruma().or_else(|| Some(GetAncestor(GetForegroundWindow(), GA_ROOT)).filter(|h| a == Atalho::TelaCheia && crate::encaixe::em_tela_cheia_nossa(*h)));
            let foi = !crate::guarda_tv::armada() && (h.is_some() || !a.numa_so());
            if foi {
                sem_funcao();
                crate::saida_da_pessoa::arrumou(h.map_or(0, |h| h.0 as usize));
                crate::encaixe::atalho(h.map_or(0, |h| h.0 as usize), a);
            }
            foi
        }
        Faz::Seta(d) => {
            let h = if crate::guarda_tv::armada() { None } else { que_se_arruma() };
            if let Some(h) = h {
                sem_funcao();
                crate::saida_da_pessoa::arrumou(h.0 as usize);
                // Só entra na fila: quem espera o programa responder é a thread de lá.
                crate::encaixe::seta(h.0 as usize, d);
                ARRUMOU.store(true, Ordering::Release);
            }
            h.is_some()
        }
    };
    if desce && foi {
        casa.fetch_or(bit, Ordering::Relaxed);
        ENGOLIU_EM.store(k.time, Ordering::Relaxed);
    } else if !desce {
        casa.fetch_and(!bit, Ordering::Relaxed);
    }
    foi
}

fn tecla(vk: VIRTUAL_KEY, sobe: bool) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: if sobe { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } }
}

/// Uma tecla sem função no meio: quem ouve deixa de ver um toque sozinho no Alt ou na tecla Windows.
pub(crate) unsafe fn sem_funcao() {
    let t = VIRTUAL_KEY(0xE8);
    apertar(&[tecla(t, false), tecla(t, true)]);
}

unsafe fn apertar(t: &[INPUT]) {
    // Num teste, nada é digitado no PC de quem o roda.
    if !cfg!(test) {
        SendInput(t, std::mem::size_of::<INPUT>() as i32);
    }
}

/* ---------------- os recados ---------------- */

const COMECA: u32 = WM_APP + 0x60;
const PASSO: u32 = WM_APP + 0x61;
const ANDA: u32 = WM_APP + 0x62;
const FECHA: u32 = WM_APP + 0x63;
const SOLTOU: u32 = WM_APP + 0x64;
const DESISTIU: u32 = WM_APP + 0x65;
/// Do vidro: a janela clicada, a que fica escolhida, e o que não abriu.
const CLICOU: u32 = WM_APP + 0x66;
const VAI: u32 = WM_APP + 0x67;
const FALHOU: u32 = WM_APP + 0x68;

fn recado(m: u32, w: i32, l: i32) -> bool {
    let t = THREAD.load(Ordering::Acquire);
    t != 0 && unsafe { PostThreadMessageW(t, m, WPARAM(w as isize as usize), LPARAM(l as isize)) }.is_ok()
}

/// Para a thread da janela do Matrix.
const ABRIR: u32 = WM_APP + 0x70;
const MUDOU: u32 = WM_APP + 0x71;
const FECHAR: u32 = WM_APP + 0x72;
const SUBIR: u32 = WM_APP + 0x73;
const PEDIDO: u32 = WM_APP + 0x74;

fn ao_vidro(m: u32, w: i32, l: i32) -> bool {
    let h = OUVINTE.load(Ordering::Acquire);
    h != 0 && unsafe { PostMessageW(HWND(h as *mut _), m, WPARAM(w as isize as usize), LPARAM(l as isize)) }.is_ok()
}

fn pedir(qual: u8) -> bool {
    let h = PAINEL.load(Ordering::Acquire);
    (h == 0 || !unsafe { IsHungAppWindow(HWND(h as *mut _)) }.as_bool()) && ao_vidro(PEDIDO, qual as i32, 0)
}

/// O que o vidro mostra: a lista, a escolhida e a tela.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sessao {
    pub vez: u32,
    pub i: usize,
    pub lista: Vec<crate::alternar::Janela>,
    pub tela: isize,
}
static SESSAO: Mutex<Option<Sessao>> = Mutex::new(None);
/// A última que o vidro abriu.
static ABRIU: AtomicU32 = AtomicU32::new(0);

fn com_sessao<T>(f: impl FnOnce(&mut Option<Sessao>) -> T) -> T {
    f(&mut SESSAO.lock().unwrap_or_else(|e| e.into_inner()))
}
pub fn sessao() -> Option<Sessao> {
    com_sessao(|s| s.clone())
}
pub fn abriu(vez: u32) {
    ABRIU.store(vez, Ordering::Release);
}
pub fn falhou(vez: u32) {
    recado(FALHOU, vez as i32, 0);
}
/// O clique (ou o A do controle) numa janela.
pub fn clicou(i: usize) {
    recado(CLICOU, i as i32, 0);
}
pub fn vai(i: usize) {
    recado(VAI, i as i32, 0);
}
pub fn anda(dx: i32) {
    recado(ANDA, dx, 0);
}
pub fn fecha(i: usize) {
    recado(FECHA, i as i32, 0);
}
pub fn desiste() {
    ATIVA.store(false, Ordering::Release);
    recado(DESISTIU, 0, 0);
}
/// Milissegundos desde que o Alt+Tab de agora foi apertado.
pub fn desde_o_aperto() -> f64 {
    crate::input::ticks_to_ms(crate::input::qpc().saturating_sub(APERTOU.load(Ordering::Relaxed)))
}

pub fn diag() -> bool {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *D.get_or_init(|| std::env::var_os("VITRINE_DIAG").is_some())
}

/* ---------------- a ordem ---------------- */

/// A ordem do Alt+Tab: a da frente, as usadas por último e, no fim, as que ninguém usou desde que o Matrix
/// ouve. A pilha do Windows sozinha não serve: quem é "sempre no topo" estaria sempre em primeiro.
fn ordenar(mut pilha: Vec<usize>, frente: usize, usadas: &[usize], no_topo: impl Fn(usize) -> bool) -> Vec<usize> {
    pilha.sort_by_cached_key(|h| match usadas.iter().position(|u| u == h) {
        _ if *h == frente => (0, 0),
        Some(n) => (1, n),
        None => (2, no_topo(*h) as usize),
    });
    pilha
}

/// A primeira escolhida: a de antes. Com a área de trabalho na frente, a última usada.
fn primeira(lista: &[usize], frente: usize, lado: i32) -> usize {
    let n = lista.len();
    match lado {
        l if l < 0 => n.saturating_sub(1),
        _ if lista.first() == Some(&frente) => 1.min(n.saturating_sub(1)),
        _ => 0,
    }
}

/// O Tab preso para na ponta; o tocado dá a volta.
fn proxima(i: usize, n: usize, passo: i32, presa: bool) -> usize {
    let j = i as i32 + passo;
    if n == 0 {
        0
    } else if presa {
        j.clamp(0, n as i32 - 1) as usize
    } else {
        j.rem_euclid(n as i32) as usize
    }
}

fn usou(usadas: &mut Vec<usize>, h: usize) {
    usadas.retain(|u| *u != h);
    usadas.insert(0, h);
    usadas.truncate(256);
}

/* ---------------- quem trabalha ---------------- */

struct Troca {
    vez: u32,
    lista: Vec<usize>,
    i: usize,
    /// O vidro foi pedido, e quando.
    pedido: Option<Instant>,
    /// O Alt já estava solto na ronda passada.
    solto: bool,
    fixa: bool,
    /// A pessoa mandou fechar uma: a frente muda por isso, e não porque ela foi a outro lugar.
    fechou: Option<Instant>,
}

#[derive(Default)]
struct Trabalho {
    troca: Option<Troca>,
    vez: u32,
    usadas: Vec<usize>,
    espera: usize,
    ronda: usize,
    /// Cada executável já visto: tem anti-cheat?
    vistos: HashMap<String, bool>,
}

thread_local! {
    static TRABALHO: RefCell<Trabalho> = RefCell::default();
}

/// A janela de programa de quem está na frente: a de um diálogo é a dona dele.
unsafe fn da_frente() -> HWND {
    GetAncestor(GetForegroundWindow(), GA_ROOTOWNER)
}

impl Trabalho {
    unsafe fn comecar(&mut self, lado: i32, fixa: bool) {
        self.largar();
        if PROTEGIDO.load(Ordering::Relaxed) || exclusiva() {
            // Em cima de uma tela exclusiva nenhum vidro aparece, e o Win+Tab não tem troca rápida para fazer.
            return if fixa { ATIVA.store(false, Ordering::Release) } else { devolver(lado) };
        }
        let frente = da_frente().0 as usize;
        let topo = |h: usize| GetWindowLongW(HWND(h as *mut _), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let lista = ordenar(crate::alternar::do_teclado().iter().map(|h| h.0 as usize).collect(), frente, &self.usadas, topo);
        if lista.is_empty() {
            ATIVA.store(false, Ordering::Release);
            return;
        }
        self.vez = self.vez.wrapping_add(1);
        self.troca = Some(Troca { vez: self.vez, i: primeira(&lista, frente, lado), lista, pedido: None, solto: false, fixa, fechou: None });
        if fixa {
            return self.mostrar();
        }
        self.espera = SetTimer(None, 0, ESPERA, None);
    }

    unsafe fn relogio(&mut self, qual: usize) {
        if qual == self.espera {
            self.parar_espera();
            self.mostrar();
        } else if qual == self.ronda {
            self.rondar();
        }
    }

    unsafe fn parar_espera(&mut self) {
        let e = std::mem::take(&mut self.espera);
        if e != 0 {
            let _ = KillTimer(None, e);
        }
    }

    unsafe fn mostrar(&mut self) {
        let Some(t) = &mut self.troca else { return };
        let lista: Vec<_> = t.lista.iter().map(|h| crate::alternar::detalhes(HWND(*h as *mut _))).collect();
        com_sessao(|s| *s = Some(Sessao { vez: t.vez, i: t.i, lista, tela: onde().0 as isize }));
        t.pedido = Some(Instant::now());
        ao_vidro(ABRIR, 0, 0);
        self.ronda = SetTimer(None, 0, RONDA, None);
    }

    unsafe fn rondar(&mut self) {
        let Some(t) = &mut self.troca else { return };
        if ABRIU.load(Ordering::Acquire) != t.vez && t.pedido.is_some_and(|p| p.elapsed() > DESISTE) {
            eprintln!("teclas: o vidro não abriu");
            let fixa = t.fixa;
            self.largar();
            return if fixa { ATIVA.store(false, Ordering::Release) } else { devolver(1) };
        }
        // Solto noutra área de trabalho (a do Ctrl+Alt+Del): ninguém escolheu nada.
        let solto = !cfg!(test) && !t.fixa && GetAsyncKeyState(VK_MENU.0 as i32) >= 0;
        if solto && t.solto {
            ATIVA.store(false, Ordering::Release);
            return self.largar();
        }
        t.solto = solto;
        let antes = t.lista.len();
        let escolhida = t.lista.get(t.i).copied();
        t.lista.retain(|h| {
            let h = HWND(*h as *mut _);
            IsWindow(h).as_bool() && IsWindowVisible(h).as_bool()
        });
        if t.lista.len() == antes {
            return;
        }
        if t.lista.is_empty() {
            ATIVA.store(false, Ordering::Release);
            return self.largar();
        }
        // A escolhida fechou: fica no lugar dela a que veio depois.
        t.i = t.lista.iter().position(|h| Some(*h) == escolhida).unwrap_or(t.i).min(t.lista.len() - 1);
        com_sessao(|s| {
            if let Some(s) = s {
                s.lista.retain(|j| t.lista.contains(&j.hwnd));
                s.i = t.i;
            }
        });
        ao_vidro(MUDOU, 0, 0);
    }

    fn ir(&mut self, i: usize) {
        let Some(t) = self.troca.as_mut().filter(|t| i < t.lista.len() && i != t.i) else { return };
        t.i = i;
        if t.pedido.is_some() {
            com_sessao(|s| {
                if let Some(s) = s {
                    s.i = i;
                }
            });
            ao_vidro(MUDOU, 0, 0);
        }
    }

    fn passo(&mut self, passo: i32, presa: bool) {
        if let Some(t) = &self.troca {
            self.ir(proxima(t.i, t.lista.len(), passo, presa));
        }
    }

    unsafe fn fechar(&mut self, qual: i32) {
        if let Some(h) = self.troca.as_mut().and_then(|t| {
            t.fechou = Some(Instant::now());
            t.lista.get(if qual < 0 { t.i } else { qual as usize })
        }) {
            crate::alternar::fechar(*h);
        }
    }

    /// Acaba a escolha, sem trocar nada.
    unsafe fn largar(&mut self) {
        self.parar_espera();
        let r = std::mem::take(&mut self.ronda);
        if r != 0 {
            let _ = KillTimer(None, r);
        }
        if self.troca.take().is_some_and(|t| t.pedido.is_some()) {
            com_sessao(|s| *s = None);
            ao_vidro(FECHAR, 0, 0);
        }
    }

    unsafe fn escolher(&mut self, qual: Option<usize>) {
        let alvo = self.troca.as_ref().and_then(|t| t.lista.get(qual.unwrap_or(t.i)).copied());
        if let Some(h) = alvo {
            usou(&mut self.usadas, h);
            // A guarda da frente pergunta quem trouxe a janela: foi a pessoa.
            crate::saida_da_pessoa::gesto();
            let janela = HWND(h as *mut _);
            // Sem a janela do Matrix: tirá-la do topo é da guarda da frente, que sabe se há um jogo atrás.
            let mut veio = trazer(h);
            if !veio {
                SwitchToThisWindow(janela, true);
                veio = da_frente() == janela;
            }
            if diag() {
                eprintln!("diag teclas: troca pedida {:.1} ms depois do aperto; veio={veio}", desde_o_aperto());
            }
            // O aviso do Windows pula o que este processo fez.
            let painel = PAINEL.load(Ordering::Acquire);
            if painel != 0 {
                let _ = PostMessageW(HWND(painel as *mut _), crate::console_guard::WM_FOREGROUND_CHANGED, WPARAM(0), LPARAM(0));
            }
        }
        self.largar();
    }

    /// Outra janela ganhou a frente.
    unsafe fn na_frente(&mut self, h: HWND) {
        let dona = GetAncestor(h, GA_ROOTOWNER);
        usou(&mut self.usadas, dona.0 as usize);
        // Com a do Win+Tab aberta, a pessoa clicou noutro lugar: acabou.
        if self.troca.as_ref().is_some_and(|t| t.fixa && t.pedido.is_some_and(|p| p.elapsed() > Duration::from_millis(300)) && t.fechou.is_none_or(|f| f.elapsed() > Duration::from_secs(2))) {
            ATIVA.store(false, Ordering::Release);
            self.largar();
        }
        let sim = !SEMPRE.load(Ordering::Acquire) && self.com_anti_cheat(dona);
        if PROTEGIDO.swap(sim, Ordering::AcqRel) != sim {
            // O laço põe ou tira o gancho.
            crate::wake::notify();
        }
    }

    /// Só o que parece jogo é olhado, e cada um uma vez: é ler a pasta dele.
    unsafe fn com_anti_cheat(&mut self, h: HWND) -> bool {
        let Some(exe) = crate::bridge_win::target(h).map(|t| t.exe.to_lowercase()) else { return false };
        if let Some(sim) = self.vistos.get(&exe) {
            return *sim;
        }
        let raiz = RAIZES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.len() > 3 && exe.starts_with(r.as_str())).cloned();
        if raiz.is_none() && !crate::mouse_controle::parece_jogo(h) {
            return false;
        }
        let pasta = raiz.map_or_else(|| raiz_do_jogo(&exe), Into::into);
        let sim = crate::jogo_sem_foco::protegido(&exe) || crate::dlss5_ficha::anti_cheat(&[Some(&pasta)]).is_some();
        if self.vistos.len() > 200 {
            self.vistos.clear();
        }
        self.vistos.insert(exe, sim);
        sim
    }
}

#[cfg(not(test))]
unsafe fn trazer(h: usize) -> bool {
    crate::alternar::trazer(h, HWND::default())
}
/// Num teste ninguém toma a frente no PC de quem o roda: fica anotado quem viria, e quando.
#[cfg(test)]
unsafe fn trazer(h: usize) -> bool {
    testes::TROCAS.lock().unwrap().push((h, desde_o_aperto()));
    true
}

/// A pasta do jogo: a do executável, subindo pelas que só separam a versão dele (`jogo\binaries\win64`).
fn raiz_do_jogo(exe: &str) -> std::path::PathBuf {
    let mut p = std::path::Path::new(exe).parent().unwrap_or(std::path::Path::new("")).to_path_buf();
    for _ in 0..3 {
        let nome = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let so_separa = matches!(nome.as_str(), "win64" | "win32" | "x64" | "x86" | "x86_64" | "bin" | "bin64" | "binaries" | "wingdk");
        if !so_separa || !p.pop() {
            break;
        }
    }
    p
}

/// Um jogo dono da tela inteira: o Windows troca o modo do monitor na saída, e quem sabe fazer isso é ele.
unsafe fn exclusiva() -> bool {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
    SHQueryUserNotificationState().is_ok_and(|q| q == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// A tela em que se está. Com um jogo guardado na TV, nunca a dele: a do mouse.
pub unsafe fn onde() -> windows::Win32::Graphics::Gdi::HMONITOR {
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    let f = GetForegroundWindow();
    if !f.0.is_null() && !crate::guarda_tv::armada() && !crate::monitors::is_shell(f) {
        return crate::monitors::of_window(f);
    }
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY)
}

/// A tecla volta para o Windows: com o Alt apertado, falta só o Tab; já solto, o toque inteiro.
unsafe fn devolver(lado: i32) {
    DO_WINDOWS.store(true, Ordering::Release);
    ATIVA.store(false, Ordering::Release);
    let baixa = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
    let (alt, shift) = (!baixa(VK_MENU), lado < 0 && !baixa(VK_SHIFT));
    apertar(&toque_devolvido(alt, shift).map(|(t, sobe)| tecla(t, sobe)).collect::<Vec<_>>());
    if alt {
        DO_WINDOWS.store(false, Ordering::Release);
    }
}

/// O vidro do Win+V ou do Win+R não montou: o atalho é do Windows desta vez. O gancho não ouve a tecla mandada.
pub fn devolver_atalho(qual: u8) {
    let t = if qual == WIN_V { VK_V } else { VK_R };
    unsafe {
        let win = GetAsyncKeyState(VK_LWIN.0 as i32) >= 0 && GetAsyncKeyState(VK_RWIN.0 as i32) >= 0;
        let mut v = vec![tecla(t, false), tecla(t, true)];
        if win {
            v.insert(0, tecla(VK_LWIN, false));
            v.push(tecla(VK_LWIN, true));
        }
        apertar(&v);
    }
}

/// As teclas (e se sobem) que faltam para o Windows ver um Alt+Tab.
fn toque_devolvido(alt: bool, shift: bool) -> impl Iterator<Item = (VIRTUAL_KEY, bool)> {
    let com = |quer: bool, t: VIRTUAL_KEY, sobe: bool| quer.then_some((t, sobe));
    [com(alt, VK_LMENU, false), com(shift, VK_LSHIFT, false), Some((VK_TAB, false)), Some((VK_TAB, true)), com(shift, VK_LSHIFT, true), com(alt, VK_LMENU, true)].into_iter().flatten()
}

unsafe extern "system" fn frente_mudou(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    if !h.0.is_null() {
        TRABALHO.with(|t| {
            if let Ok(mut t) = t.try_borrow_mut() {
                t.na_frente(h);
            }
        });
    }
}

unsafe fn trabalhar(pronta: std::sync::mpsc::Sender<u32>) {
    let mut m = MSG::default();
    let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
    let _ = pronta.send(GetCurrentThreadId());
    let aviso = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(frente_mudou), 0, 0, WINEVENT_OUTOFCONTEXT);
    let com = |f: &mut dyn FnMut(&mut Trabalho)| TRABALHO.with(|t| f(&mut t.borrow_mut()));
    let f = GetForegroundWindow();
    if !f.0.is_null() {
        com(&mut |t| t.na_frente(f));
    }
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        let (w, l) = (m.wParam.0 as i32, m.lParam.0 as i32);
        match m.message {
            COMECA => com(&mut |t| t.comecar(w, l != 0)),
            PASSO => com(&mut |t| t.passo(w, l != 0)),
            ANDA if l == 0 => com(&mut |t| t.passo(w, false)),
            // Quem sabe o que está em cima e embaixo é o desenho.
            ANDA => {
                ao_vidro(SUBIR, l, 0);
            }
            VAI => com(&mut |t| t.ir(w as usize)),
            FECHA => com(&mut |t| t.fechar(w)),
            SOLTOU => com(&mut |t| t.escolher(None)),
            CLICOU => {
                ATIVA.store(false, Ordering::Release);
                com(&mut |t| t.escolher(Some(w as usize)));
            }
            DESISTIU => com(&mut |t| t.largar()),
            FALHOU => com(&mut |t| {
                if let Some(fixa) = t.troca.as_ref().filter(|t| t.vez == w as u32).map(|t| t.fixa) {
                    t.largar();
                    if fixa { ATIVA.store(false, Ordering::Release) } else { devolver(1) }
                }
            }),
            WM_TIMER if m.hwnd.0.is_null() => com(&mut |t| t.relogio(m.wParam.0)),
            _ => {
                DispatchMessageW(&m);
            }
        }
    }
    com(&mut |t| t.largar());
    if !aviso.is_invalid() {
        let _ = UnhookWinEvent(aviso);
    }
}

/* ---------------- ligar e desligar ---------------- */

struct Vivo(u32, Option<std::thread::JoinHandle<()>>);

impl Vivo {
    fn novo() -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        let j = std::thread::Builder::new().name("matrix-teclas".into()).spawn(move || unsafe { trabalhar(tx) }).ok()?;
        Some(Self(rx.recv().ok()?, Some(j)))
    }
}

impl Drop for Vivo {
    fn drop(&mut self) {
        THREAD.store(0, Ordering::Release);
        ATIVA.store(false, Ordering::Release);
        unsafe {
            let _ = PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
        PROTEGIDO.store(false, Ordering::Release);
    }
}

thread_local! {
    static VIVO: RefCell<Option<Vivo>> = const { RefCell::new(None) };
}

unsafe extern "system" fn ouvir(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        ABRIR => crate::troca_vidro::abrir(),
        MUDOU => crate::troca_vidro::mudou(),
        SUBIR => crate::troca_vidro::subir(wp.0 as i32),
        FECHAR => crate::troca_vidro::fechar(),
        PEDIDO if wp.0 == WIN_R as usize => crate::executar_vidro::abrir(),
        PEDIDO if wp.0 == WIN_V as usize => crate::copiados_vidro::abrir(),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

/// O que recebe os recados na thread da janela do Matrix.
unsafe fn criar_ouvinte() -> windows::core::Result<HWND> {
    use windows::core::w;
    let i = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
    // A segunda vez falha, e não faz falta.
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ouvir), hInstance: i.into(), lpszClassName: w!("matrix-atalhos"), ..Default::default() });
    CreateWindowExW(WINDOW_EX_STYLE(0), w!("matrix-atalhos"), w!("Atalhos do Matrix"), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, i, None)
}

/// Do laço, a cada volta: só a mudança custa. `opcoes`: os atalhos que são do Matrix agora.
pub fn acertar(opcoes: u8, painel: HWND, raizes: &[std::path::PathBuf]) {
    PAINEL.store(painel.0 as usize, Ordering::Release);
    if opcoes == 0 && OPCOES.load(Ordering::Acquire) == 0 {
        return;
    }
    // Sem o compositor não há vidro, e as teclas ficam com o Windows.
    let mut opcoes = if opcoes != 0 && crate::barra_vidro::compositor().is_none() { 0 } else { opcoes };
    if opcoes != 0 && OUVINTE.load(Ordering::Acquire) == 0 {
        match unsafe { criar_ouvinte() } {
            Ok(h) => OUVINTE.store(h.0 as usize, Ordering::Release),
            Err(e) => {
                eprintln!("teclas: sem a janela dos recados ({e})");
                opcoes = 0;
            }
        }
    }
    if !crate::copiados::acertar(opcoes & WIN_V != 0) {
        opcoes &= !WIN_V;
    }
    if opcoes & (ALT_TAB | WIN_SETAS) != 0 {
        let mut r = RAIZES.lock().unwrap_or_else(|e| e.into_inner());
        if r.len() != raizes.len() || r.iter().zip(raizes).any(|(a, b)| !b.as_os_str().eq_ignore_ascii_case(a.as_str())) {
            *r = raizes.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
        }
    }
    VIVO.with(|v| {
        let mut v = v.borrow_mut();
        // É ela também que sabe se o jogo da frente tem anti-cheat.
        let quer = opcoes & (ALT_TAB | WIN_SETAS) != 0;
        if quer != v.is_some() {
            *v = None;
            if quer {
                *v = Vivo::novo();
            }
            THREAD.store(v.as_ref().map_or(0, |v| v.0), Ordering::Release);
        }
    });
    OPCOES.store(opcoes, Ordering::Release);
}

/// Os atalhos que a pessoa ligou nas Configurações.
pub fn opcoes(ui: &crate::layout::UiState) -> u8 {
    [(ui.alt_tab, ALT_TAB), (ui.copiados, WIN_V), (ui.executar, WIN_R), (ui.win_setas, WIN_SETAS)].iter().filter(|o| o.0).fold(0, |a, o| a | o.1)
}

/// A janela do Matrix.
pub fn painel() -> HWND {
    HWND(PAINEL.load(Ordering::Acquire) as *mut _)
}

/// O gancho faz falta agora?
pub fn quer_gancho() -> bool {
    OPCOES.load(Ordering::Acquire) != 0 && !PROTEGIDO.load(Ordering::Acquire)
}

pub fn destruir() {
    acertar(0, HWND::default(), &[]);
    crate::troca_vidro::destruir();
    crate::copiados_vidro::destruir();
    crate::executar_vidro::destruir();
    let h = OUVINTE.swap(0, Ordering::AcqRel);
    if h != 0 {
        unsafe {
            let _ = DestroyWindow(HWND(h as *mut _));
        }
    }
}

#[cfg(test)]
#[path = "teclas_testes.rs"]
pub mod testes;
