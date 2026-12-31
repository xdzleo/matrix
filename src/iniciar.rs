//! O MENU INICIAR DO MATRIX, que abre no botão do Windows da barra (`barra_console`): a busca, os
//! fixados, os recentes e os botões de suspender, reiniciar e desligar. A tecla Windows também o abre e
//! fecha, com a barra à vista (`tecla_windows`).
//!
//! PELO MOUSE: clique abre, o botão direito fixa ou tira, a roda anda na lista, e um clique fora
//! fecha. PELO TECLADO: é só digitar; as setas andam, Enter abre, Esc limpa e depois fecha.
//!
//! PELO CONTROLE: o menu fica com os botões enquanto está na frente. O direcional anda, A abre,
//! X fixa ou tira, Y busca (o teclado da área de trabalho digita aqui, por `mouse_controle`), B
//! volta e LB/RB passam a página.
//!
//! TODOS OS APPS é o mesmo painel, crescido: os apps por letra, em três abas (LB/RB). Os gatilhos
//! pulam de letra, e o trilho da direita também. Abre pelo botão do menu ou direto, pelo "Apps" da
//! troca de aplicativo.
//!
//! SÃO DUAS JANELAS, como no Smooth: a `vitrine`, do tamanho do painel grande, só mostra e deixa os
//! cliques passarem; a outra, sem desenho, fica do tamanho do painel e recebe tudo. Assim ele cresce
//! sem a imagem tremer, e um clique fora dele chega a quem está embaixo.
//!
//! DESLIGAR E REINICIAR pedem o segundo aperto, e dizem quando há jogo no quick resume, que se
//! perde. Sair do botão desarma.
//!
//! ABERTO, ele tem a frente do Windows (sem ela, o teclado de verdade não chega). Perdeu a frente,
//! fechou. Fechado, só a janela vazia fica: o desenho e os ícones que não são dos fixados nem dos
//! recentes são soltos.
use crate::barra_console::{Acao, Ancora, Jogo};
use crate::console_model::PowerAction;
use crate::iniciar_apps::{self as apps, Entrada, Escolhas};
use crate::indice_arquivos::{self as indice, Achado};
use crate::iniciar_vidro::{BLOQUEAR, Celula, Cena, Lista, Medidas, Modo, Onde, Painel, COLUNAS};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SAIU: u32 = 0x02A3;
/// De outra thread: a lista de apps foi lida, ou um ícone chegou.
const CHEGOU_LISTA: u32 = WM_APP + 0x41;
const CHEGOU_ICONE: u32 = WM_APP + 0x42;
/// O painel já se mexe, e espera o resto do desenho.
const FALTAM_OS_APPS: u32 = WM_APP + 0x43;
/// A busca nos arquivos do PC respondeu.
const CHEGARAM_ARQUIVOS: u32 = WM_APP + 0x44;
/// Os ícones chegam em rajada: um desenho serve a vários.
const RELOGIO_DOS_ICONES: usize = 0x5661;
/// O menu está parado: hora de montar todos os apps, um pedaço por vez.
const RELOGIO_ADIANTAR: usize = 0x5663;
/// Depois do movimento de abrir.
const PARADO: u32 = 400;
/// O painel acabou de sumir: hora de soltar tudo.
const RELOGIO_DO_FIM: usize = 0x5662;
/// O menu recém-aberto ainda pode estar esperando a frente.
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);

/// A janela, com o menu aberto; 0 fechado.
static ABERTO: AtomicUsize = AtomicUsize::new(0);
/// O teclado do controle: 0 fechado, 1 pedido, 2 aberto.
static TECLADO: AtomicU8 = AtomicU8::new(0);
/// Quando ele fechou: o B que o fechou não pode fechar também o menu.
static TECLADO_FECHOU: AtomicU64 = AtomicU64::new(0);

struct Menu {
    hwnd: HWND,
    vitrine: HWND,
    /// Onde a janela que recebe os cliques está.
    na_tela: RECT,
    painel: Option<Painel>,
    ancora: Ancora,
    /// Quem estava na frente, para devolver.
    volta: usize,
    aberto_em: Instant,
    escolhas: Escolhas,
    /// Os jogos instalados, para a busca; os guardados têm a marca.
    jogos: Vec<Jogo>,
    busca: String,
    todos: bool,
    /// Aberto já em todos os apps: o B fecha em vez de voltar aos fixados.
    direto: bool,
    aba: usize,
    /// Quantos há em cada aba.
    quantos: [usize; 3],
    grade: Vec<Entrada>,
    recentes: Vec<Entrada>,
    lista: Lista,
    /// A letra escolhida, e a rolagem em que ela vale: as do fim não chegam ao topo da lista.
    letra: Option<(usize, usize)>,
    foco: Option<Onde>,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    armado: Option<usize>,
    /// O último a mexer foi o controle: mostra os botões dele.
    controle: bool,
    ponto: Option<(f32, f32)>,
    /// Os arquivos do PC com o que se digitou; `None` com o índice deles fechado.
    arquivos: Option<Vec<Achado>>,
}

thread_local! {
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
}

fn com<T>(f: impl FnOnce(&mut Menu) -> T) -> Option<T> {
    MENU.with(|m| m.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn aberto() -> bool {
    ABERTO.load(Ordering::Acquire) != 0
}

/// Esta janela é a do menu aberto? De qualquer thread.
pub fn e_ele(h: usize) -> bool {
    h != 0 && ABERTO.load(Ordering::Acquire) == h
}

/// Aberto pelo botão da barra desta tela?
pub fn na_tela(tela: isize) -> bool {
    aberto() && MENU.with(|m| m.try_borrow().is_ok_and(|m| m.as_ref().is_some_and(|m| m.ancora.tela == tela)))
}

/* ---------------- o teclado do controle, da thread de `mouse_controle` ---------------- */

/// O controle está digitando no menu (ou vai já)?
pub fn digitando() -> bool {
    TECLADO.load(Ordering::Acquire) != 0
}

/// O menu pediu o teclado? Devolve a janela e onde está a busca, uma vez por pedido.
pub fn teclado_pedido() -> bool {
    TECLADO.compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

/// Conferido a cada volta: ele fechou?
pub fn teclado_esta(aberto: bool) {
    if !aberto && TECLADO.compare_exchange(2, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        TECLADO_FECHOU.store(relogio(), Ordering::Release);
    }
}

fn relogio() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/* ---------------- abrir e fechar ---------------- */

/// A cada volta da barra. Lê a lista de apps antes de alguém pedir, e a primeira abertura já nasce
/// cheia; depois, só anota quem abriu. `tela`: a da barra em que ele deve abrir.
pub fn preparar(tela: isize) {
    thread_local! {
        static JA: Cell<bool> = const { Cell::new(false) };
        static QUENTE: Cell<bool> = const { Cell::new(false) };
    }
    if !JA.replace(true) {
        // Aberto antes de ela acabar, o menu fica sabendo.
        apps::reler(|| avisar(CHEGOU_LISTA));
    }
    anotar_abertos();
    if !QUENTE.get() && !aberto() && !apps::retrato().apps.is_empty() {
        if let Some(a) = crate::barra_console::ancora(tela) {
            QUENTE.set(true);
            aquecer(a);
        }
    }
}

/// Desenha o menu uma vez, sem mostrar: as letras, os ícones e o pincel ficam prontos para o
/// primeiro clique, que custava o triplo dos outros.
fn aquecer(ancora: Ancora) {
    let Some(gfx) = crate::barra_vidro::compositor() else { return };
    if !unsafe { nascer(&ancora) } {
        return;
    }
    com(|m| {
        m.ancora = ancora;
        m.listar();
        let cena = m.cena(true);
        if let Ok(mut p) = Painel::novo(gfx, m.vitrine, &cena, None) {
            p.mostrar(cena.clone());
            p.mostrar(cena);
        }
        (m.grade, m.recentes) = (Vec::new(), Vec::new());
    });
}

/// Cria as janelas e o menu, na primeira vez.
unsafe fn nascer(ancora: &Ancora) -> bool {
    if MENU.with(|m| m.borrow().is_some()) {
        return true;
    }
    let Some((hwnd, vitrine)) = criar() else { return false };
    MENU.with(|m| {
        *m.borrow_mut() = Some(Menu {
            hwnd,
            vitrine,
            na_tela: RECT::default(),
            painel: None,
            ancora: ancora.clone(),
            volta: 0,
            aberto_em: Instant::now(),
            escolhas: Escolhas::ler(),
            jogos: Vec::new(),
            busca: String::new(),
            todos: false,
            direto: false,
            aba: 0,
            quantos: [0; 3],
            grade: Vec::new(),
            recentes: Vec::new(),
            lista: Lista::default(),
            letra: None,
            foco: None,
            sobre: None,
            apertou: None,
            armado: None,
            controle: false,
            ponto: None,
            arquivos: None,
        })
    });
    true
}

/// Abre o menu acima da barra, ou já em todos os apps; se estava aberto, fecha. `false`: sem o
/// compositor do Windows não há menu.
pub fn abrir(ancora: Ancora, jogos: Vec<Jogo>, tudo: bool) -> bool {
    if aberto() {
        fechar();
        return true;
    }
    let Some(gfx) = crate::barra_vidro::compositor() else { return false };
    unsafe {
        if !nascer(&ancora) {
            return false;
        }
        let feito = com(|m| {
            let _ = KillTimer(m.hwnd, RELOGIO_DO_FIM);
            // O painel da última vez, se ainda estava indo embora.
            m.painel = None;
            m.largar_arquivos();
            m.volta = ancora.volta;
            VOLTA_INTEIRA.store(m.volta != 0 && !IsIconic(HWND(m.volta as *mut _)).as_bool(), Ordering::Release);
            m.ancora = ancora;
            m.jogos = jogos;
            m.busca.clear();
            (m.todos, m.direto, m.aba, m.letra) = (tudo, tudo, 0, None);
            (m.sobre, m.apertou, m.armado, m.ponto) = (None, None, None, None);
            m.lista = Lista::default();
            m.controle = crate::mouse_controle::controle_em_uso();
            m.listar();
            m.foco = m.controle.then_some(if m.grade.is_empty() { Onde::Busca } else { Onde::Grade(0) });
            let cena = m.cena(true);
            let (r, janela, de) = m.lugar(&cena.medidas);
            m.na_tela = r;
            m.painel = match Painel::novo(gfx, m.vitrine, &cena, None) {
                Ok(p) => Some(p),
                Err(e) => {
                    eprintln!("iniciar: o painel não montou ({e})");
                    return false;
                }
            };
            m.repintar();
            m.aberto_em = Instant::now();
            ABERTO.store(m.hwnd.0 as usize, Ordering::Release);
            TECLADO.store(0, Ordering::Release);
            // Logo atrás da barra: a sombra dele passa por trás dela.
            let barra = HWND(m.ancora.barra as *mut _);
            for (h, r) in [(m.vitrine, janela), (m.hwnd, r)] {
                let _ = SetWindowPos(h, if barra.is_invalid() { HWND_TOPMOST } else { barra }, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            m.painel.as_ref().unwrap().entrar(de);
            SetTimer(m.hwnd, RELOGIO_ADIANTAR, PARADO, None);
            true
        });
        if feito != Some(true) {
            return false;
        }
    }
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    let h = com(|m| m.hwnd).unwrap_or_default();
    unsafe {
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            crate::barra_console::tomar_frente(h);
        }
    }
    crate::barra_console::repintar_todas();
    apps::reler(|| avisar(CHEGOU_LISTA));
    true
}

/// Quem estava na frente quando o menu abriu não estava minimizado.
static VOLTA_INTEIRA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Fecha e devolve a frente a quem estava com ela.
pub fn fechar() {
    let Some((h, volta)) = sumir() else { return };
    unsafe {
        if GetForegroundWindow() == h {
            let v = HWND(volta as *mut _);
            // Nunca para uma janela encoberta, nem para a barra: a área de trabalho serve.
            let serve = volta != 0 && IsWindow(v).as_bool() && IsWindowVisible(v).as_bool() && !crate::monitors::encoberta(v) && !crate::barra_console::e_barra(volta);
            // O jogo que se minimizou ao perder a frente para o menu volta inteiro.
            if serve && VOLTA_INTEIRA.load(Ordering::Acquire) && IsIconic(v).as_bool() {
                let _ = ShowWindowAsync(v, SW_RESTORE);
            }
            let _ = SetForegroundWindow(if serve { v } else { GetShellWindow() });
        }
    }
}

/// Fecha com um app a caminho: a frente fica com a barra até ele chegar (ver `alternar::garantir`).
fn fechar_esperando() {
    let Some((h, _)) = sumir() else { return };
    let barra = com(|m| m.ancora.barra).unwrap_or(0);
    unsafe {
        if GetForegroundWindow() == h && barra != 0 {
            let _ = SetForegroundWindow(HWND(barra as *mut _));
        }
    }
}

/// O painel começa a sumir. Devolve a janela e quem estava na frente; `None` se já estava fechado.
fn sumir() -> Option<(HWND, usize)> {
    let era = ABERTO.swap(0, Ordering::AcqRel);
    if era == 0 {
        return None;
    }
    TECLADO.store(0, Ordering::Release);
    let r = com(|m| {
        let falta = m.painel.as_ref().map_or(Duration::ZERO, Painel::sair);
        unsafe { SetTimer(m.hwnd, RELOGIO_DO_FIM, falta.as_millis() as u32 + 20, None) };
        (m.hwnd, m.volta)
    });
    if r.is_none() {
        // No meio de outra coisa: `vigiar` fecha na próxima volta.
        ABERTO.store(era, Ordering::Release);
    }
    crate::barra_console::repintar_todas();
    r
}

/// O fim do sumiço: a janela sai e solta o desenho.
unsafe fn acabar(h: HWND) {
    let _ = KillTimer(h, RELOGIO_DO_FIM);
    let _ = KillTimer(h, RELOGIO_ADIANTAR);
    if aberto() {
        return;
    }
    let _ = ShowWindow(h, SW_HIDE);
    com(|m| {
        let _ = ShowWindow(m.vitrine, SW_HIDE);
        m.painel = None;
        m.jogos = Vec::new();
        m.busca.clear();
        m.largar_arquivos();
        m.todos = false;
        m.listar();
        let ficam = m.grade.iter().chain(&m.recentes).map(Entrada::icone).collect();
        crate::barra_icones::esquecer_apps(&ficam);
        (m.grade, m.recentes) = (Vec::new(), Vec::new());
    });
}

/// Os programas com janela que não a tinham da última vez, com a da frente primeiro.
fn chegaram(antes: &mut HashSet<(String, String)>, agora: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut todos = HashSet::new();
    let novos = agora.filter(|p| todos.insert(p.clone()) && !antes.contains(p)).collect();
    *antes = todos;
    novos
}

/// As janelas mudaram? Os apps que abriram entram nos recentes.
fn anotar_abertos() {
    thread_local! {
        static VISTO: RefCell<(Option<Arc<crate::janelas_vivas::Retrato>>, HashSet<(String, String)>)> = RefCell::default();
    }
    let r = apps::retrato();
    if r.apps.is_empty() {
        return;
    }
    let janelas = crate::janelas_vivas::retrato();
    let novos = VISTO.with(|v| {
        let v = &mut *v.borrow_mut();
        if v.0.as_ref().is_some_and(|a| Arc::ptr_eq(a, &janelas)) {
            return Vec::new();
        }
        let novos = chegaram(&mut v.1, janelas.janelas.iter().map(|j| (j.icone.strip_prefix("app-icone:").unwrap_or("").to_lowercase(), j.aumid.clone())));
        v.0 = Some(janelas);
        novos
    });
    let mut ids: Vec<String> = Vec::new();
    for (exe, aumid) in novos {
        if let Some(a) = apps::do_programa(&r, &exe, &aumid, "") {
            if !ids.contains(&a.id) {
                ids.push(a.id.clone());
            }
        }
    }
    if !ids.is_empty() && com(|m| m.escolhas.viu(&ids)).is_none() {
        // O menu ainda não abriu nenhuma vez: vai para o arquivo, que ele lê ao nascer.
        Escolhas::ler().viu(&ids);
    }
}

/// Algumas vezes por segundo: a frente foi para outro lugar sem a janela ser avisada?
pub fn vigiar() {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 && unsafe { GetForegroundWindow() }.0 as usize != h && com(|m| m.aberto_em.elapsed() > FOLGA_DA_FRENTE).unwrap_or(false) {
        fechar();
    }
}

pub fn destruir() {
    ABERTO.store(0, Ordering::Release);
    if let Some(mut m) = MENU.with(|m| m.borrow_mut().take()) {
        m.largar_arquivos();
        drop(m.painel);
        unsafe {
            let _ = DestroyWindow(m.hwnd);
            let _ = DestroyWindow(m.vitrine);
        }
    }
}

fn avisar(o_que: u32) {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), o_que, WPARAM(0), LPARAM(0));
        }
    }
}

/// Um ícone ficou pronto (de outra thread).
pub fn chegou_icone() {
    avisar(CHEGOU_ICONE);
}

/// A janela que recebe os cliques e a que mostra o painel.
unsafe fn criar() -> Option<(HWND, HWND)> {
    unsafe extern "system" fn so_mostra(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if m == WM_ERASEBKGND { LRESULT(1) } else { DefWindowProcW(h, m, wp, lp) }
    }
    let instancia = GetModuleHandleW(None).ok()?;
    let nome = w!("matrix-iniciar");
    let nome_da_vitrine = w!("matrix-iniciar-vidro");
    if !CLASSE.get() {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(so_mostra), hInstance: instancia.into(), lpszClassName: nome_da_vitrine, ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: nome, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        CLASSE.set(true);
    }
    let comum = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    let h = CreateWindowExW(comum, nome, w!("Iniciar do Matrix"), WS_POPUP, 0, 0, 10, 10, None, None, instancia, None).ok()?;
    let Ok(vitrine) = CreateWindowExW(comum | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED, nome_da_vitrine, w!(""), WS_POPUP, 0, 0, 10, 10, None, None, instancia, None) else {
        let _ = DestroyWindow(h);
        return None;
    };
    let _ = SetLayeredWindowAttributes(vitrine, COLORREF(0), 255, LWA_ALPHA);
    for h in [h, vitrine] {
        enfeitar(h);
    }
    Some((h, vitrine))
}

pub(crate) unsafe fn enfeitar(h: HWND) {
    // Cobre muito da tela, mas não é um programa em tela cheia: sem esta marca o Windows pode calar
    // as notificações.
    let _ = SetPropW(h, w!("NonRudeHWND"), HANDLE(1 as _));
    let sim = BOOL(1);
    for a in [DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_EXCLUDED_FROM_PEEK, DWMWA_USE_IMMERSIVE_DARK_MODE] {
        let _ = DwmSetWindowAttribute(h, a, &sim as *const _ as *const _, 4);
    }
    let canto = DWMWCP_DONOTROUND;
    let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &canto as *const _ as *const _, 4);
    // Sem a animação de abrir do Windows por cima da nossa.
    let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, &sim as *const _ as *const _, 4);
}

/* ---------------- o que ele mostra e o que cada coisa faz ---------------- */

impl Menu {
    fn buscando(&self) -> bool {
        !self.busca.trim().is_empty()
    }

    /// Nas abas de todos os apps (e não numa busca feita dali).
    fn nas_abas(&self) -> bool {
        self.todos && !self.buscando()
    }

    fn medidas(&self) -> Medidas {
        let (f, t) = (self.ancora.faixa, self.ancora.tudo);
        let modo = if self.todos { Modo::Tudo } else if self.buscando() { Modo::Busca } else { Modo::Fixados };
        Medidas::novas(f.bottom - f.top, ((t.right - t.left) as f32, (f.top - t.top) as f32 - self.folga()), modo)
    }

    /// O vão entre o painel e a barra.
    fn folga(&self) -> f32 {
        ((self.ancora.faixa.bottom - self.ancora.faixa.top) as f32 / crate::barra_vidro::ALTURA * 8.).round()
    }

    /// O lugar do painel na tela, o da vitrine e o ponto dela de onde o painel nasce.
    fn lugar(&self, m: &Medidas) -> (RECT, RECT, (f32, f32)) {
        let a = &self.ancora;
        let (jw, jh) = (m.janela.0 as i32, m.janela.1 as i32);
        let (cx, cy) = (m.canto.0 as i32, m.canto.1 as i32);
        let x = (a.tudo.left + a.tudo.right - jw) / 2;
        let y = a.faixa.top - self.folga() as i32 - m.h as i32 - cy;
        let janela = RECT { left: x, top: y, right: x + jw, bottom: y + jh };
        let painel = RECT { left: x + cx, top: y + cy, right: x + cx + m.w as i32, bottom: y + cy + m.h as i32 };
        (painel, janela, ((a.botao - x) as f32, (a.faixa.top - y) as f32))
    }

    /// Refaz as listas do que se busca (ou não) agora.
    fn listar(&mut self) {
        let r = apps::retrato();
        let medidas = self.medidas();
        let rolagem = self.lista.rolagem;
        self.recentes.clear();
        if self.nas_abas() {
            let mut abas = apps::separar(&r, &self.jogos);
            self.quantos = abas.each_ref().map(Vec::len);
            self.grade = std::mem::take(&mut abas[self.aba]);
            let letras: Vec<char> = self.grade.iter().map(|e| apps::letra(e.nome())).collect();
            self.lista = Lista { abas: abas.len(), aba: self.aba, ..Lista::por_letra(&letras, medidas.colunas) };
        } else {
            if self.buscando() {
                self.grade = apps::buscar(&self.busca, &r, &self.escolhas, &self.jogos);
                apps::por_arquivos(&mut self.grade, self.arquivos.as_deref().unwrap_or_default());
            } else {
                let fixados = apps::fixados(&r, &self.escolhas, &crate::janelas_vivas::retrato().fixados);
                self.recentes = apps::recentes(&r, &self.escolhas, &fixados, &self.jogos, COLUNAS);
                self.grade = fixados.into_iter().map(Entrada::App).collect();
            }
            self.lista = Lista { recentes: self.recentes.len(), ..Lista::corrida(self.grade.len(), medidas.colunas) };
        }
        self.lista.rolagem = rolagem.min(medidas.fim(&self.lista));
    }

    /// Pede os arquivos do que se busca agora. A resposta vem de outra thread; até lá, ficam os da letra
    /// anterior que ainda servem, e nada pisca.
    fn pedir_arquivos(&mut self) {
        if !indice::ligado() || !self.buscando() {
            // O índice fica à mão até o menu fechar: quem apagou a busca costuma digitar outra.
            self.arquivos.iter_mut().for_each(Vec::clear);
            return;
        }
        if self.arquivos.is_none() {
            indice::abrir();
        }
        let busca = &self.busca;
        self.arquivos.get_or_insert_with(Vec::new).retain(|a| indice::combina(busca, &a.nome));
        indice::procurar(busca, || avisar(CHEGARAM_ARQUIVOS));
    }

    fn largar_arquivos(&mut self) {
        if self.arquivos.take().is_some() {
            indice::fechar();
        }
    }

    /// A pasta de um arquivo achado: o nome sozinho não diz qual dos iguais é.
    fn onde_esta(&self) -> Option<String> {
        let Entrada::Arquivo(a) = self.entrada(self.sobre.or(self.foco)?)? else { return None };
        std::path::Path::new(&a.caminho).parent().map(|p| p.display().to_string())
    }

    /// A letra acesa no trilho: a escolhida, a do foco ou a do topo da lista.
    fn letra_acesa(&self, m: &Medidas) -> Option<usize> {
        let escolhida = self.letra.filter(|(r, l)| *r == self.lista.rolagem && *l < self.lista.letras.len()).map(|l| l.1);
        escolhida.or_else(|| {
            let do_foco = match self.foco {
                Some(Onde::Grade(i)) if self.controle => Some(self.lista.fileira_de(i)),
                _ => None,
            };
            self.lista.letra_da(do_foco.unwrap_or(m.das_inteiras(&self.lista).0))
        })
    }

    /// Leva a lista até a letra `i`.
    fn ir_para_letra(&mut self, i: usize) {
        let Some(&(_, f)) = self.lista.letras.get(i) else { return };
        self.lista.rolagem = f.min(self.medidas().fim(&self.lista));
        self.letra = Some((self.lista.rolagem, i));
        self.armado = None;
        if self.foco.is_some() {
            self.foco = Some(self.lista.na(f, 0));
        }
        self.sobre = self.ponto.and_then(|p| self.em(p));
        self.repintar();
    }

    /// Uma letra para a frente ou para trás, com o foco nela.
    fn passar_letra(&mut self, passo: i32) {
        let ultima = self.lista.letras.len() as i32 - 1;
        if ultima >= 0 {
            let de = self.letra_acesa(&self.medidas()).unwrap_or(0) as i32;
            self.foco = Some(Onde::Grade(0));
            self.ir_para_letra((de + passo).clamp(0, ultima) as usize);
        }
    }

    fn trocar_aba(&mut self, aba: usize) {
        self.aba = aba.min(apps::ABAS.len() - 1);
        self.relistar();
    }

    /// `pedir`: os ícones que faltam são pedidos.
    fn cena(&self, pedir: bool) -> Cena {
        let medidas = self.medidas();
        let lado = medidas.icone();
        // Em todos os apps, quem já está fixado diz.
        let fixos: HashSet<String> = if self.nas_abas() { apps::fixados(&apps::retrato(), &self.escolhas, &crate::janelas_vivas::retrato().fixados).into_iter().map(|a| a.id).collect() } else { HashSet::new() };
        let celula = |e: &Entrada| Celula {
            chave: e.chave(),
            nome: e.nome().to_string(),
            icone: crate::barra_icones::pegar(&e.icone(), lado).map_or(0, |b| b.0 as isize),
            guardado: matches!(e, Entrada::Jogo(j) if j.guardado),
            fixado: matches!(e, Entrada::App(a) if fixos.contains(&a.id)),
        };
        // Só os que se veem têm o ícone pedido: rolar pede os seguintes.
        let vistos = medidas.a_vista(&self.lista);
        for e in self.grade.iter().skip(vistos.start).take(vistos.len()).chain(&self.recentes).filter(|_| pedir) {
            crate::barra_icones::pedir(&e.icone(), &[lado]);
        }
        let grade = self.grade.iter().enumerate().map(|(i, e)| if vistos.contains(&i) { celula(e) } else { Celula { chave: String::new(), nome: String::new(), icone: 0, guardado: false, fixado: false } }).collect();
        let busca = self.buscando();
        Cena {
            abas: if self.nas_abas() { apps::ABAS.into_iter().zip(self.quantos).collect() } else { Vec::new() },
            letra: self.letra_acesa(&medidas),
            lista: self.lista.clone(),
            medidas,
            cores: self.ancora.cores,
            fechado: self.ancora.fechado,
            busca: self.busca.clone(),
            botao: if busca { "Limpar" } else if self.todos { "Fixados" } else { "Todos os apps" },
            titulo: if !busca { "Fixados".into() } else { self.onde_esta().unwrap_or_else(|| match self.grade.len() { 1 => "1 resultado".into(), n if self.arquivos.is_some() && indice::montando() => format!("{n} resultados até agora: os discos ainda estão sendo lidos"), n => format!("{n} resultados") }) },
            grade,
            recentes: self.recentes.iter().map(celula).collect(),
            vazio: if busca && self.arquivos.is_some() && indice::montando() { "Nada ainda: os discos estão sendo lidos pela primeira vez…" } else if busca { "Nada com esse nome" } else if apps::retrato().apps.is_empty() { "Lendo os apps…" } else if self.todos { "Nada aqui ainda" } else { "Nada fixado. Em Todos os apps, o botão direito (ou o X) fixa." },
            foco: self.foco,
            armado: self.armado.map(|i| (i, aviso(i))),
            dicas: if self.controle { self.dicas() } else { Vec::new() },
        }
    }

    fn dicas(&self) -> Vec<crate::barra_vidro::Dica> {
        let fixo = match self.foco.and_then(|f| self.entrada(f)) {
            Some(Entrada::App(a)) => Some(if self.fixado(&a.id) { "Tirar" } else { "Fixar" }),
            _ => None,
        };
        crate::barra_console::dicas_do_menu(fixo, self.nas_abas())
    }

    fn fixado(&self, id: &str) -> bool {
        match &self.escolhas.fixados {
            Some(v) => v.iter().any(|f| f.eq_ignore_ascii_case(id)),
            None => apps::fixados(&apps::retrato(), &self.escolhas, &crate::janelas_vivas::retrato().fixados).iter().any(|a| a.id == id),
        }
    }

    fn entrada(&self, o: Onde) -> Option<&Entrada> {
        match o {
            Onde::Grade(i) => self.grade.get(i),
            Onde::Recente(i) => self.recentes.get(i),
            _ => None,
        }
    }

    /// Um pedaço de todos os apps, com o menu parado nos fixados. `true`: falta mais.
    fn adiantar(&mut self) -> bool {
        if self.todos || self.buscando() || !aberto() {
            return false;
        }
        let Some(mut p) = self.painel.take() else { return false };
        let mais = p.adiantar(|| self.como_em_todos());
        self.painel = Some(p);
        mais
    }

    /// O que se veria apertando "Todos os apps" agora.
    fn como_em_todos(&mut self) -> Cena {
        let antes = (std::mem::take(&mut self.grade), std::mem::take(&mut self.recentes), std::mem::take(&mut self.lista), self.letra.take(), self.foco, self.armado.take());
        self.todos = true;
        self.listar();
        self.foco = self.foco_do_comeco();
        let cena = self.cena(false);
        self.todos = false;
        (self.grade, self.recentes, self.lista, self.letra, self.foco, self.armado) = antes;
        cena
    }

    /// Digitando, o primeiro é o que o Enter abre.
    fn foco_do_comeco(&self) -> Option<Onde> {
        (self.controle || self.buscando()).then_some(if !self.grade.is_empty() { Onde::Grade(0) } else if self.nas_abas() { Onde::Aba(self.aba) } else { Onde::Busca })
    }

    fn repintar(&mut self) {
        let cena = self.cena(true);
        let r = self.lugar(&cena.medidas).0;
        if self.painel.is_some() && self.na_tela != r {
            // O painel cresceu ou encolheu: os pontos do cursor são outros.
            self.na_tela = r;
            (self.ponto, self.sobre, self.apertou) = (None, None, None);
            unsafe {
                let _ = SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_NOZORDER);
                // De volta aos fixados, o caminho para lá fica pronto outra vez.
                SetTimer(self.hwnd, RELOGIO_ADIANTAR, PARADO, None);
            }
        }
        if let Some(p) = &mut self.painel {
            p.mostrar(cena);
            if p.falta() {
                unsafe {
                    let _ = PostMessageW(self.hwnd, FALTAM_OS_APPS, WPARAM(0), LPARAM(0));
                }
            }
            p.cursor(self.ponto, self.sobre);
        }
    }

    /// O que mudou refaz as listas; o foco volta ao começo delas.
    fn relistar(&mut self) {
        self.lista.rolagem = 0;
        self.pedir_arquivos();
        self.listar();
        (self.armado, self.sobre, self.letra) = (None, None, None);
        self.foco = self.foco_do_comeco();
        self.repintar();
    }

    fn digitar(&mut self, c: char) {
        match c {
            '\u{8}' => {
                if self.busca.pop().is_none() {
                    return;
                }
            }
            // Ctrl+Backspace.
            '\u{7f}' if !self.busca.is_empty() => self.busca.clear(),
            ' ' if self.busca.is_empty() => return,
            c if !c.is_control() && self.busca.chars().count() < 60 => self.busca.push(c),
            _ => return,
        }
        self.relistar();
    }

    /// O B e o Esc: primeiro desfaz o que há aberto. Devolve se é para fechar.
    fn voltar(&mut self) -> bool {
        if self.armado.take().is_some() {
            self.repintar();
        } else if !self.busca.is_empty() {
            self.busca.clear();
            self.relistar();
        } else if self.todos && !self.direto {
            self.todos = false;
            self.relistar();
        } else {
            return true;
        }
        false
    }

    fn andar(&mut self, dx: i32, dy: i32) {
        let de = self.foco.unwrap_or(Onde::Busca);
        self.focar(self.medidas().vizinho(de, dx, dy, &self.lista));
    }

    fn focar(&mut self, o: Onde) {
        if self.foco != Some(o) {
            self.armado = None;
        }
        self.foco = Some(o);
        if let Onde::Grade(i) = o {
            self.lista.rolagem = self.medidas().rolar_ate(&self.lista, self.lista.fileira_de(i));
        }
        self.letra = None;
        // O cursor parado não disputa com o foco.
        self.sobre = None;
        self.repintar();
    }

    /// Anda `linhas` na grade, sem passar do fim.
    fn rolar(&mut self, linhas: i32) {
        let m = self.medidas();
        let nova = (self.lista.rolagem as i32 + linhas).clamp(0, m.fim(&self.lista) as i32) as usize;
        if nova != self.lista.rolagem {
            self.lista.rolagem = nova;
            self.letra = None;
            if let Some(Onde::Grade(i)) = self.foco {
                // O foco acompanha, na mesma coluna.
                let f = self.lista.fileira_de(i);
                let (de, ate) = m.das_inteiras(&self.lista);
                let para = f.clamp(de, ate).min(self.lista.fileiras.len() - 1);
                if para != f {
                    self.foco = Some(self.lista.na(para, i - self.lista.fileiras[f].de));
                }
            }
            self.sobre = self.ponto.and_then(|p| self.em(p));
            self.repintar();
        }
    }

    fn em(&self, (x, y): (f32, f32)) -> Option<Onde> {
        self.medidas().em(x, y, &self.lista)
    }

    /// Fixa ou tira o app deste lugar.
    fn trocar_fixado(&mut self, o: Onde) {
        let Some(Entrada::App(a)) = self.entrada(o).cloned() else { return };
        let r = apps::retrato();
        let agora = apps::fixados(&r, &self.escolhas, &crate::janelas_vivas::retrato().fixados);
        self.escolhas.trocar(&a.id, &agora);
        self.listar();
        // O foco não pode ficar num lugar que deixou de existir.
        self.foco = self.foco.map(|f| match f {
            Onde::Grade(i) if !self.grade.is_empty() => Onde::Grade(i.min(self.grade.len() - 1)),
            Onde::Recente(i) if !self.recentes.is_empty() => Onde::Recente(i.min(self.recentes.len() - 1)),
            Onde::Grade(_) | Onde::Recente(_) => Onde::Busca,
            f => f,
        });
        self.rolar(0);
        self.repintar();
    }

    /// Usa o que está em `o`.
    fn usar(&mut self, o: Onde) -> Feito {
        match o {
            Onde::Busca => {
                if self.controle {
                    pedir_teclado();
                }
                Feito::Nada
            }
            Onde::Botao => {
                if self.busca.is_empty() {
                    self.todos = !self.todos;
                }
                self.busca.clear();
                self.relistar();
                Feito::Nada
            }
            Onde::Aba(i) => {
                self.trocar_aba(i);
                // Quem veio pelo direcional continua nas abas.
                if self.controle {
                    self.focar(o);
                }
                Feito::Nada
            }
            Onde::Letra(i) => {
                self.ir_para_letra(i);
                Feito::Nada
            }
            Onde::Energia(BLOQUEAR) => Feito::Fecha(Acao::Bloquear),
            Onde::Energia(i) if i > 0 && self.armado != Some(i) => {
                self.armado = Some(i);
                self.repintar();
                Feito::Nada
            }
            Onde::Energia(i) => Feito::Fecha(Acao::Energia([PowerAction::Repouso, PowerAction::Restart, PowerAction::Shutdown][i.min(2)])),
            Onde::Grade(_) | Onde::Recente(_) => match self.entrada(o).cloned() {
                Some(Entrada::App(a)) => {
                    self.escolhas.abriu(&a.id);
                    Feito::Espera(Acao::AbrirApp { id: a.id, nome: a.nome, exe: a.alvo, tela: self.ancora.tela })
                }
                Some(Entrada::Jogo(j)) => Feito::Espera(Acao::Jogar(j.alvo)),
                Some(Entrada::Arquivo(a)) => Feito::Espera(Acao::Abrir { atalho: a.caminho.into(), exe: String::new(), tela: self.ancora.tela }),
                None => Feito::Nada,
            },
        }
    }
}

/// O que fazer depois de um A ou de um clique, já fora do empréstimo.
enum Feito {
    Nada,
    /// Fecha e devolve a frente.
    Fecha(Acao),
    /// Fecha e espera por quem vem.
    Espera(Acao),
}

impl Feito {
    fn acao(self) -> Option<Acao> {
        match self {
            Feito::Nada => None,
            Feito::Fecha(a) => {
                fechar();
                Some(a)
            }
            Feito::Espera(a) => {
                fechar_esperando();
                Some(a)
            }
        }
    }
}

fn aviso(i: usize) -> String {
    let base = if i == 1 { "Aperte de novo para reiniciar." } else { "Aperte de novo para desligar." };
    crate::retomar::aviso_ao_desligar(i == 1).map_or_else(|| base.into(), |a| format!("{base} {a}"))
}

fn pedir_teclado() {
    let _ = TECLADO.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
}

/* ---------------- o controle ---------------- */

/// Um botão do controle com o menu aberto. Devolve o que o laço deve fazer.
pub fn entrada(kind: crate::input::Kind) -> Option<Acao> {
    use crate::input::{Direction, Kind};
    crate::mouse_controle::anotar_uso();
    // O teclado está com os botões, ou acabou de fechar com este mesmo aperto.
    if digitando() || relogio().saturating_sub(TECLADO_FECHOU.load(Ordering::Acquire)) < 200 {
        return None;
    }
    let (feito, fecha) = com(|m| {
        m.controle = true;
        match kind {
            Kind::Move(d) => {
                let (dx, dy) = match d { Direction::Left => (-1, 0), Direction::Right => (1, 0), Direction::Up => (0, -1), Direction::Down => (0, 1) };
                m.andar(dx, dy);
            }
            Kind::TabPrev | Kind::TabNext if m.nas_abas() => {
                let n = apps::ABAS.len();
                m.trocar_aba((m.aba + if kind == Kind::TabNext { 1 } else { n - 1 }) % n);
            }
            Kind::FilterPrev | Kind::FilterNext | Kind::Pagina(_) if m.nas_abas() => m.passar_letra(if matches!(kind, Kind::FilterNext | Kind::Pagina(true)) { 1 } else { -1 }),
            Kind::TabPrev | Kind::TabNext | Kind::FilterPrev | Kind::FilterNext | Kind::Pagina(_) => {
                let medidas = m.medidas();
                let pagina = (medidas.inteiras() * medidas.colunas) as i32;
                if let (Some(Onde::Grade(i)), false) = (m.foco, m.grade.is_empty()) {
                    let para = i as i32 + if matches!(kind, Kind::TabNext | Kind::FilterNext | Kind::Pagina(true)) { pagina } else { -pagina };
                    m.focar(Onde::Grade(para.clamp(0, m.grade.len() as i32 - 1) as usize));
                }
            }
            Kind::Accept => {
                let Some(o) = m.foco else { return (Feito::Nada, false) };
                if let Some(p) = &mut m.painel {
                    p.apertar(o, None);
                    p.soltar();
                }
                return (m.usar(o), false);
            }
            Kind::Alternate => {
                if let Some(o) = m.foco {
                    m.trocar_fixado(o);
                }
            }
            Kind::Search => {
                m.focar(Onde::Busca);
                pedir_teclado();
            }
            Kind::Back => return (Feito::Nada, m.voltar()),
            _ => {}
        }
        (Feito::Nada, false)
    })?;
    if fecha {
        fechar();
    }
    crate::barra_console::marcar_controle();
    feito.acao()
}

/* ---------------- o mouse e o teclado ---------------- */

fn ponto(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32)
}

fn pedir(f: Option<Feito>) {
    if let Some(a) = f.and_then(Feito::acao) {
        crate::barra_console::pedir_acao(a);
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
        WM_CHAR => {
            // Letras fora do plano básico vêm em duas metades; nenhuma faz falta na busca.
            if let Some(c) = char::from_u32(wp.0 as u32) {
                com(|m| m.digitar(c));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let tecla = VIRTUAL_KEY(wp.0 as u16);
            let mut fecha = false;
            let feito = com(|m| {
                // Quem usa o teclado de verdade não precisa das dicas do controle.
                if !digitando() {
                    m.controle = false;
                }
                match tecla {
                    VK_LEFT => m.andar(-1, 0),
                    VK_RIGHT => m.andar(1, 0),
                    VK_UP => m.andar(0, -1),
                    VK_DOWN => m.andar(0, 1),
                    VK_PRIOR => m.rolar(-(m.medidas().inteiras() as i32)),
                    VK_NEXT => m.rolar(m.medidas().inteiras() as i32),
                    VK_HOME | VK_END if !m.grade.is_empty() => m.focar(Onde::Grade(if tecla == VK_END { m.grade.len() - 1 } else { 0 })),
                    VK_TAB => return m.usar(Onde::Botao),
                    VK_RETURN => {
                        // Digitou e apertou Enter: abre o primeiro.
                        let o = m.foco.filter(|f| *f != Onde::Busca || digitando()).or((!m.grade.is_empty() && !m.busca.is_empty()).then_some(Onde::Grade(0)));
                        return o.map_or(Feito::Nada, |o| m.usar(o));
                    }
                    VK_ESCAPE => fecha = m.voltar(),
                    _ => {}
                }
                Feito::Nada
            });
            if fecha {
                fechar();
            }
            pedir(feito);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let p = ponto(lp);
            com(|m| {
                let entrou = m.ponto.is_none();
                // Abrir debaixo de um cursor parado não acende nada: só quando ele anda.
                if m.ponto == Some(p) {
                    return;
                }
                m.ponto = Some(p);
                let antes = m.sobre;
                m.sobre = m.em(p);
                if antes != m.sobre && m.buscando() && m.arquivos.as_ref().is_some_and(|a| !a.is_empty()) {
                    // O título diz a pasta do que está debaixo do cursor.
                    m.repintar();
                }
                // Arrastar pelo trilho passa por todas as letras.
                if let (Some(Onde::Letra(_)), Some(Onde::Letra(i))) = (m.apertou, m.sobre) {
                    if m.apertou != m.sobre {
                        m.apertou = m.sobre;
                        m.ir_para_letra(i);
                    }
                }
                if m.apertou.is_some() && m.apertou != m.sobre {
                    m.apertou = None;
                    m.painel.iter_mut().for_each(Painel::soltar);
                }
                // O cursor saiu do botão que esperava o segundo clique.
                if !m.controle && m.armado.is_some_and(|a| m.sobre != Some(Onde::Energia(a))) {
                    m.armado = None;
                    m.repintar();
                }
                let (ponto, sobre) = (m.ponto, m.sobre);
                if let Some(p) = &mut m.painel {
                    p.cursor(ponto, sobre);
                }
                if entrou {
                    let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut aviso);
                }
            });
            return LRESULT(0);
        }
        SAIU => {
            com(|m| {
                (m.ponto, m.sobre) = (None, None);
                if let Some(p) = &mut m.painel {
                    p.cursor(None, None);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let p = ponto(lp);
            com(|m| {
                m.apertou = m.em(p);
                if let (Some(o), Some(painel)) = (m.apertou, &mut m.painel) {
                    painel.apertar(o, Some(p));
                }
                if let Some(Onde::Letra(i)) = m.apertou {
                    m.ir_para_letra(i);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let p = ponto(lp);
            let feito = com(|m| {
                m.painel.iter_mut().for_each(Painel::soltar);
                let o = m.em(p);
                // Só vale o que desceu e subiu no mesmo lugar.
                let Some(o) = m.apertou.take().filter(|a| Some(*a) == o) else { return Feito::Nada };
                if !matches!(o, Onde::Energia(_)) || m.armado.is_some_and(|a| Onde::Energia(a) != o) {
                    m.armado = None;
                }
                m.usar(o)
            });
            pedir(feito);
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let p = ponto(lp);
            com(|m| {
                if let Some(o) = m.em(p) {
                    m.trocar_fixado(o);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let passos = (wp.0 >> 16) as u16 as i16 as i32;
            com(|m| m.rolar(-passos.signum() * (passos.abs() / 120).max(1)));
            return LRESULT(0);
        }
        CHEGOU_LISTA => {
            com(|m| {
                // Com ele na mão da pessoa, nada pula: só entra o que faltava.
                let antes = (m.grade.clone(), m.recentes.clone());
                m.listar();
                if (&antes.0, &antes.1) != (&m.grade, &m.recentes) {
                    if antes.0.is_empty() && m.controle && matches!(m.foco, None | Some(Onde::Busca)) && !m.grade.is_empty() {
                        m.foco = Some(Onde::Grade(0));
                    }
                    m.foco = m.foco.filter(|f| match f { Onde::Grade(i) => *i < m.grade.len(), Onde::Recente(i) => *i < m.recentes.len(), _ => true });
                    m.rolar(0);
                }
                m.repintar();
            });
            return LRESULT(0);
        }
        CHEGARAM_ARQUIVOS => {
            com(|m| {
                let Some((_, novos)) = indice::resposta().filter(|r| r.0 == m.busca) else { return };
                let Some(antes) = m.arquivos.replace(novos) else { return m.arquivos = None };
                if m.arquivos.as_ref() != Some(&antes) {
                    let nada = m.grade.is_empty();
                    m.listar();
                    // O foco só anda se não havia onde pôr, ou se o lugar dele deixou de existir.
                    if nada || matches!(m.foco, Some(Onde::Grade(i)) if i >= m.grade.len()) {
                        m.foco = m.foco_do_comeco();
                    }
                    m.sobre = m.ponto.and_then(|p| m.em(p));
                }
                m.repintar();
            });
            return LRESULT(0);
        }
        FALTAM_OS_APPS => {
            com(Menu::repintar);
            return LRESULT(0);
        }
        CHEGOU_ICONE => {
            SetTimer(h, RELOGIO_DOS_ICONES, 16, None);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == RELOGIO_DOS_ICONES => {
            let _ = KillTimer(h, RELOGIO_DOS_ICONES);
            if aberto() {
                com(Menu::repintar);
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == RELOGIO_ADIANTAR => {
            if com(Menu::adiantar) == Some(true) {
                SetTimer(h, RELOGIO_ADIANTAR, 10, None);
            } else {
                let _ = KillTimer(h, RELOGIO_ADIANTAR);
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == RELOGIO_DO_FIM => {
            acabar(h);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_quem_abriu_agora_entra_nos_recentes() {
        let p = |v: &[&str]| v.iter().map(|n| (n.to_string(), String::new())).collect::<Vec<_>>();
        let mut antes = HashSet::new();
        assert_eq!(chegaram(&mut antes, p(&["b", "a", "b"]).into_iter()), p(&["b", "a"]), "duas janelas, um programa");
        assert!(chegaram(&mut antes, p(&["a", "b"]).into_iter()).is_empty(), "trocar de janela não é abrir");
        assert_eq!(chegaram(&mut antes, p(&["c", "a"]).into_iter()), p(&["c"]));
        assert_eq!(chegaram(&mut antes, p(&["b", "c"]).into_iter()), p(&["b"]), "fechou e abriu de novo");
    }

    fn menu() -> Menu {
        let faixa = RECT { left: 0, top: 1020, right: 1920, bottom: 1080 };
        Menu {
            hwnd: HWND::default(),
            vitrine: HWND::default(),
            na_tela: RECT::default(),
            painel: None,
            ancora: Ancora { barra: 0, tela: 7, tudo: RECT { left: 0, top: 0, ..faixa }, faixa, botao: 700, cores: crate::barra_console::cores_do_vidro(false), fechado: false, volta: 0 },
            volta: 0,
            aberto_em: Instant::now(),
            escolhas: Escolhas::default(),
            jogos: vec![Jogo { alvo: "steam://1".into(), nome: "Hytale".into(), guardado: true, ..Default::default() }, Jogo { alvo: "steam://2".into(), nome: "Celeste".into(), ..Default::default() }],
            busca: String::new(),
            todos: false,
            direto: false,
            aba: 0,
            quantos: [0; 3],
            grade: Vec::new(),
            recentes: Vec::new(),
            lista: Lista::default(),
            letra: None,
            foco: None,
            sobre: None,
            apertou: None,
            armado: None,
            controle: true,
            ponto: None,
            arquivos: None,
        }
    }

    #[test]
    fn digitar_busca_e_voltar_desfaz_antes_de_fechar() {
        let _so = indice::sozinho();
        let mut m = menu();
        m.relistar();
        assert_eq!(m.recentes.len(), 1, "o do quick resume está nos recentes");
        m.digitar(' ');
        assert_eq!(m.busca, "", "um espaço sozinho não é busca");
        "cele".chars().for_each(|c| m.digitar(c));
        assert_eq!((m.grade.len(), m.foco), (1, Some(Onde::Grade(0))));
        assert!(m.recentes.is_empty());
        assert!(matches!(m.usar(Onde::Grade(0)), Feito::Espera(Acao::Jogar(a)) if a == "steam://2"));
        m.digitar('\u{8}');
        assert_eq!(m.busca, "cel");
        assert!(!m.voltar() && m.busca.is_empty(), "o primeiro limpa");
        assert!(m.voltar(), "o segundo fecha");
    }

    #[test]
    fn desligar_pede_o_segundo_aperto_e_suspender_nao() {
        let mut m = menu();
        assert!(matches!(m.usar(Onde::Energia(0)), Feito::Fecha(Acao::Energia(PowerAction::Repouso))));
        assert!(matches!(m.usar(Onde::Energia(2)), Feito::Nada));
        assert_eq!(m.armado, Some(2));
        // Sair do botão desarma, e o outro começa de novo.
        m.focar(Onde::Energia(1));
        assert_eq!(m.armado, None);
        assert!(matches!(m.usar(Onde::Energia(1)), Feito::Nada));
        assert!(matches!(m.usar(Onde::Energia(1)), Feito::Fecha(Acao::Energia(PowerAction::Restart))));
        assert!(matches!(m.usar(Onde::Energia(2)), Feito::Nada), "armar um não confirma o outro");
        assert!(!m.voltar() && m.armado.is_none());
        assert!(matches!(m.usar(Onde::Energia(BLOQUEAR)), Feito::Fecha(Acao::Bloquear)));
    }

    #[test]
    fn o_painel_fica_no_meio_acima_da_barra() {
        let m = menu();
        let med = m.medidas();
        let (r, janela, de) = m.lugar(&med);
        assert_eq!((r.left + r.right) / 2, 960);
        assert_eq!((r.bottom, r.right - r.left), (1020 - 8, med.w as i32));
        assert!(r.top >= 0);
        assert_eq!(de, ((700 - janela.left) as f32, (1020 - janela.top) as f32));
        // Crescido, a vitrine não se mexe e o pé do painel também não.
        let grande = Menu { todos: true, ..menu() };
        let (g, j, _) = grande.lugar(&grande.medidas());
        assert_eq!((j, g.bottom, (g.left + g.right) / 2), (janela, r.bottom, 960));
        assert!(g.top >= 0 && g.top < r.top && g.left < r.left);
    }

    #[test]
    fn todos_os_apps_tem_abas_e_letras() {
        let _so = indice::sozinho();
        let mut m = menu();
        let nomes = ["Alfa", "Beta", "Bravo", "Hytale", "Zeta"];
        m.jogos = (0..80).map(|i| Jogo { alvo: i.to_string(), nome: format!("{} {i:02}", nomes[i / 16]), ..Default::default() }).collect();
        assert!(matches!(m.usar(Onde::Botao), Feito::Nada) && m.nas_abas());
        assert_eq!((m.aba, m.foco), (0, Some(Onde::Aba(0))), "sem apps, o foco fica nas abas");
        m.trocar_aba(1);
        assert_eq!((m.quantos[1], m.foco), (80, Some(Onde::Grade(0))));
        assert_eq!(m.lista.letras.iter().map(|l| l.0).collect::<String>(), "ABHZ");
        // Os gatilhos: letra a letra, sem passar das pontas, e a acesa é a escolhida até no fim da lista.
        for acesa in [1, 2, 3, 3] {
            m.passar_letra(1);
            assert_eq!(m.letra_acesa(&m.medidas()), Some(acesa));
        }
        assert!(matches!(m.foco, Some(Onde::Grade(i)) if m.grade[i].nome() == "Zeta 64"));
        m.andar(-1, 0);
        assert_eq!(m.letra_acesa(&m.medidas()), Some(2), "andou para o último do H");
        for _ in 0..5 { m.passar_letra(-1); }
        assert_eq!((m.lista.rolagem, m.foco), (0, Some(Onde::Grade(0))));
        // A busca feita dali fica no painel grande, e o B desfaz um passo de cada vez.
        "zeta".chars().for_each(|c| m.digitar(c));
        assert_eq!((m.grade.len(), m.medidas().tudo, m.lista.abas), (16, true, 0));
        assert!(!m.voltar() && m.nas_abas() && m.aba == 1);
        assert!(!m.voltar() && !m.todos);
        assert!(m.voltar());
        // Aberto direto pela troca de aplicativo, ele fecha.
        (m.todos, m.direto) = (true, true);
        assert!(m.voltar());
    }

    #[test]
    fn os_arquivos_entram_na_busca_sem_mexer_no_foco() {
        let _so = indice::sozinho();
        let achado = |nome: &str| Achado { nome: nome.into(), caminho: format!(r"X:\Papéis\{nome}").into(), pasta: false };
        let mut m = menu();
        "cele".chars().for_each(|c| m.digitar(c));
        assert!(m.arquivos.is_none(), "com a opção desligada, nenhum índice é aberto");
        m.arquivos = Some(vec![achado("celebração.txt"), achado("Celeiro.jpg")]);
        m.listar();
        assert_eq!(m.grade.iter().map(Entrada::nome).collect::<Vec<_>>(), ["Celeste", "celebração.txt", "Celeiro.jpg"], "depois dos jogos");
        assert_eq!(m.cena(false).titulo, "3 resultados");
        m.focar(Onde::Grade(1));
        assert_eq!(m.cena(false).titulo, r"X:\Papéis", "o título diz a pasta");
        assert!(matches!(m.usar(Onde::Grade(1)), Feito::Espera(Acao::Abrir { atalho, tela: 7, .. }) if atalho == std::path::Path::new(r"X:\Papéis\celebração.txt")));
        m.trocar_fixado(Onde::Grade(1));
        assert_eq!(m.escolhas, Escolhas::default(), "arquivo não se fixa");
        assert!(!m.voltar());
        assert!(m.busca.is_empty() && m.arquivos.as_ref().is_some_and(Vec::is_empty), "a busca apagada leva os achados");
    }

    /// Quanto os arquivos do PC pesam na digitação: a mesma busca com a opção desligada e ligada, com o
    /// índice deste PC. Na área de trabalho separada; nenhum nome achado é impresso.
    #[test]
    #[ignore = "só na área de trabalho separada"]
    fn a_digitacao_com_os_arquivos_do_pc() {
        use crate::barra_console as barra;
        use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
        assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
        /// Devolve quanto durou a mensagem mais longa.
        fn bombear(ate: Instant, chega: &dyn Fn() -> bool) -> f64 {
            let mut pior = 0f64;
            while Instant::now() < ate && !chega() {
                let mut m = MSG::default();
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        let t = Instant::now();
                        DispatchMessageW(&m);
                        pior = pior.max(t.elapsed().as_secs_f64() * 1e3);
                    }
                }
                std::thread::sleep(Duration::from_micros(200));
            }
            pior
        }
        let daqui = |ms: u64| Instant::now() + Duration::from_millis(ms);
        let conta = |n: &str, mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            eprintln!("{n}: {} medidas, mediana {:.2} ms, p95 {:.2}, pior {:.2}", v.len(), v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1]);
        };
        unsafe {
            crate::covers::init_com();
            let tela = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
            barra::atualizar(tela, true, false);
            preparar(tela.0 as isize);
            bombear(daqui(20_000), &|| !apps::retrato().apps.is_empty());
            bombear(daqui(500), &|| false);
            preparar(tela.0 as isize);
            let medir = |nome: &str| {
                assert!(super::abrir(barra::ancora(tela.0 as isize).unwrap(), Vec::new(), false));
                bombear(daqui(800), &|| false);
                let h = com(|m| m.hwnd).unwrap();
                let (mut letra, mut depois, mut chega) = (Vec::new(), Vec::new(), Vec::new());
                for volta in 0..4 {
                    for palavra in ["config", "readme", "imagem", "setup x64", "relatório", "music"] {
                        for c in palavra.encode_utf16() {
                            let t = Instant::now();
                            SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0));
                            letra.push(t.elapsed().as_secs_f64() * 1e3);
                            let busca = com(|m| m.busca.clone()).unwrap();
                            let respondeu = || indice::ligado() && indice::resposta().is_some_and(|r| r.0 == busca);
                            let pior = bombear(daqui(150), &respondeu);
                            if respondeu() {
                                chega.push(t.elapsed().as_secs_f64() * 1e3);
                            }
                            depois.push(pior.max(bombear(daqui(40), &|| false)));
                        }
                        if volta == 0 {
                            let (n, arquivos) = com(|m| (m.grade.len(), m.arquivos.as_ref().map_or(0, Vec::len))).unwrap();
                            eprintln!("  {n} resultados, {arquivos} deles arquivos");
                        }
                        SendMessageW(h, WM_CHAR, WPARAM(0x7f), LPARAM(0));
                        bombear(daqui(60), &|| false);
                    }
                }
                conta(&format!("{nome}, a letra"), letra);
                conta(&format!("{nome}, a mensagem mais longa depois dela"), depois);
                if !chega.is_empty() {
                    conta(&format!("{nome}, da letra aos arquivos"), chega);
                }
                fechar();
                bombear(daqui(700), &|| false);
            };
            medir("sem arquivos");
            std::env::set_var("MATRIX_INDICE_JA", "1");
            let t = Instant::now();
            indice::ligar(true);
            bombear(daqui(1000), &|| false);
            bombear(daqui(100_000), &|| !indice::montando());
            assert!(!indice::montando(), "o PC está ocupado demais para medir");
            eprintln!("o índice montado em {:.1} s", t.elapsed().as_secs_f64());
            medir("com arquivos");
            medir("com arquivos, outra vez");

            // Um arquivo só deste teste: aparece, e a foto dele não mostra nada da pessoa.
            let nome = format!("mtxfoto{} relatório.pdf", std::process::id());
            let onde = std::env::temp_dir().join(&nome);
            std::fs::write(&onde, b"x").unwrap();
            assert!(super::abrir(barra::ancora(tela.0 as isize).unwrap(), Vec::new(), false));
            bombear(daqui(600), &|| false);
            let h = com(|m| m.hwnd).unwrap();
            format!("mtxfoto{}", std::process::id()).encode_utf16().for_each(|c| drop(SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0))));
            bombear(daqui(5000), &|| com(|m| m.grade.len()) == Some(1));
            bombear(daqui(800), &|| false);
            assert_eq!(com(|m| (m.grade.len(), m.cena(true).grade[0].icone != 0)).unwrap(), (1, true));
            SendMessageW(h, WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0));
            assert!(matches!(&barra::cliques()[..], [Acao::Abrir { atalho, .. }] if *atalho == onde));
            bombear(daqui(700), &|| false);
            std::fs::remove_file(onde).unwrap();
            indice::ligar(false);
            bombear(daqui(3000), &|| false);
            destruir();
            barra::destruir();
        }
    }

    /// O menu de verdade, na barra de verdade e com os apps deste PC, numa área de trabalho separada
    /// que ninguém vê (`scripts/area-separada.py` a abre). Nada é aberto nem desligado: confere-se
    /// só o pedido que chegaria ao laço.
    #[test]
    #[ignore = "só na área de trabalho separada"]
    fn o_menu_de_verdade() {
        use crate::barra_console as barra;
        use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
        assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
        fn bombear(ms: u64) {
            let ate = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < ate {
                let mut m = MSG::default();
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let guardado = Jogo { alvo: "steam://1".into(), nome: "Jogo Guardado".into(), guardado: true, ..Default::default() };
        unsafe {
            crate::covers::init_com();
            let tela = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
            barra::atualizar(tela, true, false);
            preparar(tela.0 as isize);
            let ate = Instant::now() + Duration::from_secs(20);
            while apps::retrato().apps.is_empty() && Instant::now() < ate {
                bombear(20);
            }
            bombear(500);
            let t = Instant::now();
            super::preparar(tela.0 as isize);
            eprintln!("aquecer, uma vez: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
            bombear(300);
            assert!(!aberto() && com(|m| m.painel.is_none() && !IsWindowVisible(m.vitrine).as_bool()).unwrap(), "aquecer não mostra nada");
            // O clique no botão do Windows vira o pedido, e o pedido abre o menu.
            let a = barra::ancora(tela.0 as isize).expect("a barra é de vidro");
            let no_botao = LPARAM((a.botao - a.faixa.left) as isize | ((a.faixa.bottom - a.faixa.top) as isize / 2) << 16);
            let clicar_na_barra = || {
                SendMessageW(HWND(a.barra as *mut _), WM_LBUTTONDOWN, WPARAM(0), no_botao);
                SendMessageW(HWND(a.barra as *mut _), WM_LBUTTONUP, WPARAM(0), no_botao);
                barra::cliques()
            };
            assert_eq!(clicar_na_barra(), [Acao::Iniciar(tela.0 as isize)]);
            let h_do_menu = || com(|m| m.hwnd).unwrap();
            let abrir = || {
                let t = Instant::now();
                assert!(super::abrir(barra::ancora(tela.0 as isize).unwrap(), vec![guardado.clone()], false));
                t.elapsed().as_secs_f64() * 1e3
            };
            // O que ficou para as mensagens seguintes: quanto até estar tudo desenhado.
            let resto = || {
                let t = Instant::now();
                while com(|m| m.painel.as_ref().is_some_and(Painel::falta)).unwrap() {
                    let mut m = MSG::default();
                    assert!(PeekMessageW(&mut m, h_do_menu(), FALTAM_OS_APPS, FALTAM_OS_APPS, PM_REMOVE).as_bool(), "faltando algo, há um recado");
                    DispatchMessageW(&m);
                }
                t.elapsed().as_secs_f64() * 1e3
            };
            let primeira = abrir();
            let resto_da_primeira = resto();
            let h = com(|m| m.hwnd).unwrap();
            assert!(aberto() && IsWindowVisible(h).as_bool() && na_tela(tela.0 as isize));
            bombear(1200);
            let (fixados, recentes, icones) = com(|m| (m.grade.len(), m.recentes.len(), m.cena(true).grade.iter().filter(|c| c.icone != 0).count())).unwrap();
            eprintln!("primeira vez {primeira:.1} ms + {resto_da_primeira:.1}; {fixados} fixados ({icones} com ícone), {recentes} recentes");
            assert!(fixados > 0 && recentes > 0 && icones == fixados);
            assert!(com(|m| m.recentes[0].nome() == "Jogo Guardado").unwrap(), "o do quick resume vem primeiro");

            // O mouse: o lugar na janela, com a margem.
            let ponto = |o: Onde| com(|m| {
                let med = m.medidas();
                let r = med.lugar(o, &m.lista).unwrap();
                LPARAM(r.cx() as isize | (r.cy() as isize) << 16)
            }).unwrap();
            let clicar = |o: Onde| {
                let p = ponto(o);
                SendMessageW(h, WM_MOUSEMOVE, WPARAM(0), p);
                SendMessageW(h, WM_LBUTTONDOWN, WPARAM(0), p);
                SendMessageW(h, WM_LBUTTONUP, WPARAM(0), p);
                barra::cliques()
            };
            let escrever = |s: &str| s.encode_utf16().for_each(|c| { SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0)); });
            let tecla = |t: VIRTUAL_KEY| { SendMessageW(h, WM_KEYDOWN, WPARAM(t.0 as usize), LPARAM(0)); };

            // Todos os apps: o painel cresce por cima da vitrine, que não se mexe.
            let onde = |h: HWND| { let mut r = RECT::default(); let _ = GetWindowRect(h, &mut r); r };
            let vitrine = com(|m| m.vitrine).unwrap();
            let (pequeno, janela) = (onde(h), onde(vitrine));
            let t = Instant::now();
            assert!(clicar(Onde::Botao).is_empty());
            let cresce = t.elapsed().as_secs_f64() * 1e3;
            let resto_do_cresce = resto();
            let grande = onde(h);
            assert_eq!((onde(vitrine), grande.bottom), (janela, pequeno.bottom));
            assert!(grande.left < pequeno.left && grande.top < pequeno.top && grande.top > janela.top && grande.right < janela.right);
            assert!(IsWindowVisible(vitrine).as_bool() && GetWindowLongW(vitrine, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0);
            bombear(1500);
            let (abas, letras, vistos, icones) = com(|m| {
                let c = m.cena(true);
                let v = m.medidas().a_vista(&m.lista);
                (c.abas, m.lista.letras.len(), v.len(), c.grade[v].iter().filter(|c| c.icone != 0).count())
            }).unwrap();
            eprintln!("todos os apps em {cresce:.1} ms + {resto_do_cresce:.1}: {abas:?}, {letras} letras, {icones} ícones de {vistos}");
            assert!(abas[0].1 > fixados && abas[1].1 == 1 && abas[2].1 > 0 && letras > 10 && icones * 10 >= vistos * 9);

            // A roda até o fim, uma letra do trilho, e o arrasto por ele.
            let (mut rolar, mut sobra) = (Vec::new(), Vec::new());
            for _ in 0..com(|m| m.lista.fileiras.len()).unwrap() {
                let t = Instant::now();
                SendMessageW(h, WM_MOUSEWHEEL, WPARAM((-120i16 as u16 as usize) << 16), LPARAM(0));
                rolar.push(t.elapsed().as_secs_f64() * 1e3);
                sobra.push(resto());
                bombear(10);
            }
            assert!(com(|m| m.lista.rolagem == m.medidas().fim(&m.lista) && m.lista.rolagem > 0).unwrap(), "a roda chega ao fim");
            rolar.sort_by(f64::total_cmp);
            sobra.sort_by(f64::total_cmp);
            eprintln!("a fileira seguinte, depois de já estar andando: mediana {:.2} ms, pior {:.2}", sobra[sobra.len() / 2], sobra[sobra.len() - 1]);
            eprintln!("uma linha da roda: mediana {:.2} ms, pior {:.2}", rolar[rolar.len() / 2], rolar[rolar.len() - 1]);
            let mut pulos = Vec::new();
            SendMessageW(h, WM_MOUSEMOVE, WPARAM(0), ponto(Onde::Letra(0)));
            SendMessageW(h, WM_LBUTTONDOWN, WPARAM(0), ponto(Onde::Letra(0)));
            assert_eq!(com(|m| m.lista.rolagem).unwrap(), 0);
            for i in 1..letras {
                let t = Instant::now();
                SendMessageW(h, WM_MOUSEMOVE, WPARAM(0), ponto(Onde::Letra(i)));
                pulos.push(t.elapsed().as_secs_f64() * 1e3);
                assert_eq!(com(|m| m.cena(true).letra).unwrap(), Some(i));
                bombear(10);
            }
            SendMessageW(h, WM_LBUTTONUP, WPARAM(0), ponto(Onde::Letra(letras - 1)));
            pulos.sort_by(f64::total_cmp);
            eprintln!("pular de letra: mediana {:.2} ms, pior {:.2}", pulos[pulos.len() / 2], pulos[pulos.len() - 1]);
            assert!(barra::cliques().is_empty() && aberto());

            // As abas, a busca feita dali e os três passos do Esc.
            assert!(clicar(Onde::Aba(1)).is_empty());
            assert_eq!(com(|m| (m.aba, m.grade.len(), m.foco)).unwrap(), (1, 1, None));
            escrever("con");
            assert!(com(|m| m.grade.len() > 1 && m.medidas().tudo).unwrap() && onde(h) == grande);
            tecla(VK_ESCAPE);
            assert_eq!(com(|m| (m.aba, m.todos)).unwrap(), (1, true));
            tecla(VK_ESCAPE);
            assert!(aberto() && com(|m| m.grade.len()).unwrap() == fixados && onde(h) == pequeno);
            bombear(400);

            // A busca, e o Enter no primeiro.
            let mut letras = Vec::new();
            for c in ["c", "o", "n"] {
                let t = Instant::now();
                escrever(c);
                letras.push((t.elapsed().as_secs_f64() * 1e3, resto()));
                bombear(30);
            }
            eprintln!("cada letra: {letras:.2?} ms; {} resultados", com(|m| m.grade.len()).unwrap());
            escrever("\u{7f}guardado");
            assert_eq!(com(|m| m.grade.first().map(|e| e.nome().to_string())).unwrap().as_deref(), Some("Jogo Guardado"));
            tecla(VK_RETURN);
            assert_eq!(barra::cliques(), [Acao::Jogar("steam://1".into())]);
            assert!(!aberto());
            bombear(700);
            assert!(!IsWindowVisible(h).as_bool() && com(|m| m.painel.is_none() && m.grade.is_empty()).unwrap(), "fechado, solta tudo");

            // Abrir e fechar muitas vezes, também no meio do sumiço.
            let mut restos = Vec::new();
            let mut vezes: Vec<f64> = (0..30).map(|i| {
                let t = abrir();
                restos.push(resto());
                bombear(if i % 3 == 0 { 20 } else { 120 });
                fechar();
                assert!(!aberto());
                bombear(if i % 2 == 0 { 15 } else { 500 });
                t
            }).collect();
            vezes.sort_by(f64::total_cmp);
            restos.sort_by(f64::total_cmp);
            eprintln!("os ícones, já com o painel subindo: mediana {:.1} ms, pior {:.1}", restos[15], restos[29]);
            eprintln!("abrir de novo: mediana {:.1} ms, pior {:.1}", vezes[15], vezes[29]);

            // Um app, o fixar do botão direito e os botões de energia, que aqui só viram pedidos.
            abrir();
            bombear(300);
            assert!(matches!(&clicar(Onde::Grade(0))[..], [Acao::AbrirApp { .. }]) && !aberto());
            abrir();
            bombear(300);
            SendMessageW(h, WM_RBUTTONUP, WPARAM(0), ponto(Onde::Grade(0)));
            assert_eq!(com(|m| m.grade.len()).unwrap(), fixados - 1, "o direito tira");
            assert!(clicar(Onde::Energia(2)).is_empty(), "o primeiro clique só arma");
            assert!(clicar(Onde::Energia(1)).is_empty(), "e outro botão não confirma");
            assert_eq!(clicar(Onde::Energia(1)), [Acao::Energia(PowerAction::Restart)]);

            // O controle.
            use crate::input::{Direction, Kind};
            abrir();
            bombear(300);
            for (k, d) in [(Direction::Down, 3), (Direction::Right, 5)] {
                (0..d).for_each(|_| assert!(super::entrada(Kind::Move(k)).is_none()));
            }
            assert_eq!(com(|m| m.foco).unwrap(), Some(Onde::Energia(2)));
            assert!(super::entrada(Kind::Accept).is_none() && aberto());
            assert_eq!(super::entrada(Kind::Accept), Some(Acao::Energia(PowerAction::Shutdown)));
            abrir();
            bombear(300);
            super::entrada(Kind::Search);
            assert!(digitando() && teclado_pedido() && !teclado_pedido());
            assert!(super::entrada(Kind::Back).is_none() && aberto(), "com o teclado aberto, o B é dele");
            escrever("guard");
            teclado_esta(false);
            assert!(super::entrada(Kind::Back).is_none() && aberto(), "o B que fechou o teclado não fecha o menu");
            bombear(250);
            assert_eq!(super::entrada(Kind::Accept), Some(Acao::Jogar("steam://1".into())));

            // Direto em todos os apps, como pela troca de aplicativo: ombros, gatilhos, e o B fecha.
            bombear(500);
            assert!(super::abrir(barra::ancora(tela.0 as isize).unwrap(), vec![guardado.clone()], true));
            assert!(onde(h) == grande);
            bombear(300);
            for k in [Kind::TabNext, Kind::TabNext, Kind::FilterNext, Kind::Pagina(true), Kind::FilterPrev] {
                assert!(super::entrada(k).is_none());
            }
            assert_eq!(com(|m| (m.aba, m.cena(true).letra)).unwrap(), (2, Some(1)));
            assert!(super::entrada(Kind::Back).is_none() && !aberto());

            // A frente foi para outro lugar: fecha; e a barra sai com ele.
            bombear(500);
            abrir();
            bombear(300);
            SendMessageW(h, WM_ACTIVATE, WPARAM(WA_INACTIVE as usize), LPARAM(0));
            assert!(!aberto());
            bombear(500);
            assert!(!IsWindowVisible(h).as_bool() && !IsWindowVisible(vitrine).as_bool());
            destruir();
            assert!(!IsWindow(h).as_bool() && !IsWindow(vitrine).as_bool());
            barra::destruir();
        }
    }
}
