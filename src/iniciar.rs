//! O MENU INICIAR DO MATRIX, que abre no botão do Windows da barra (`barra_console`): a busca, os
//! fixados, os recentes e os botões de suspender, reiniciar e desligar. O menu do Windows (ou o do
//! Smooth) continua na tecla Windows.
//!
//! PELO MOUSE: clique abre, o botão direito fixa ou tira, a roda anda na lista, e um clique fora
//! fecha. PELO TECLADO: é só digitar; as setas andam, Enter abre, Esc limpa e depois fecha.
//!
//! PELO CONTROLE: o menu fica com os botões enquanto está na frente. O direcional anda, A abre,
//! X fixa ou tira, Y busca (o teclado da área de trabalho digita aqui, por `mouse_controle`), B
//! volta e LB/RB passam a página.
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
use crate::iniciar_vidro::{Celula, Cena, Medidas, Onde, Painel, COLUNAS, MARGEM};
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
/// Os ícones chegam em rajada: um desenho serve a vários.
const RELOGIO_DOS_ICONES: usize = 0x5661;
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
    grade: Vec<Entrada>,
    recentes: Vec<Entrada>,
    rolagem: usize,
    foco: Option<Onde>,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    armado: Option<usize>,
    /// O último a mexer foi o controle: mostra os botões dele.
    controle: bool,
    ponto: Option<(f32, f32)>,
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
/// cheia; depois, só anota quem abriu.
pub fn preparar() {
    thread_local!(static JA: Cell<bool> = const { Cell::new(false) });
    if !JA.replace(true) {
        // Aberto antes de ela acabar, o menu fica sabendo.
        apps::reler(|| avisar(CHEGOU_LISTA));
    }
    anotar_abertos();
}

/// Abre o menu acima da barra; já aberto, fecha. `false`: sem o compositor do Windows não há menu.
pub fn abrir(ancora: Ancora, jogos: Vec<Jogo>) -> bool {
    if aberto() {
        fechar();
        return true;
    }
    let Some(gfx) = crate::barra_vidro::compositor() else { return false };
    unsafe {
        if MENU.with(|m| m.borrow().is_none()) {
            let Some(hwnd) = criar() else { return false };
            MENU.with(|m| {
                *m.borrow_mut() = Some(Menu {
                    hwnd,
                    painel: None,
                    ancora: ancora.clone(),
                    volta: 0,
                    aberto_em: Instant::now(),
                    escolhas: Escolhas::ler(),
                    jogos: Vec::new(),
                    busca: String::new(),
                    todos: false,
                    grade: Vec::new(),
                    recentes: Vec::new(),
                    rolagem: 0,
                    foco: None,
                    sobre: None,
                    apertou: None,
                    armado: None,
                    controle: false,
                    ponto: None,
                })
            });
        }
        let feito = com(|m| {
            let _ = KillTimer(m.hwnd, RELOGIO_DO_FIM);
            // O painel da última vez, se ainda estava indo embora.
            m.painel = None;
            m.volta = ancora.volta;
            m.ancora = ancora;
            m.jogos = jogos;
            m.busca.clear();
            (m.todos, m.rolagem, m.sobre, m.apertou, m.armado, m.ponto) = (false, 0, None, None, None, None);
            m.controle = crate::mouse_controle::controle_em_uso();
            m.listar();
            m.foco = m.controle.then_some(if m.grade.is_empty() { Onde::Busca } else { Onde::Grade(0) });
            let cena = m.cena();
            let (r, de) = m.lugar(&cena.medidas);
            m.painel = match Painel::novo(gfx, m.hwnd, &cena, None) {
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
            let _ = SetWindowPos(m.hwnd, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            m.painel.as_ref().unwrap().entrar(de);
            true
        });
        if feito != Some(true) {
            return false;
        }
    }
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    let (h, barra) = com(|m| (m.hwnd, m.ancora.barra)).unwrap_or_default();
    unsafe {
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            crate::barra_console::tomar_frente(h);
        }
        // A sombra dele passa por trás da barra.
        let _ = SetWindowPos(h, HWND(barra as *mut _), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    crate::barra_console::repintar_todas();
    apps::reler(|| avisar(CHEGOU_LISTA));
    true
}

/// Fecha e devolve a frente a quem estava com ela.
pub fn fechar() {
    let Some((h, volta)) = sumir() else { return };
    unsafe {
        if GetForegroundWindow() == h {
            let v = HWND(volta as *mut _);
            // Nunca para uma janela encoberta, nem para a barra: a área de trabalho serve.
            let serve = volta != 0 && IsWindow(v).as_bool() && IsWindowVisible(v).as_bool() && !crate::monitors::encoberta(v) && !crate::barra_console::e_barra(volta);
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
    if aberto() {
        return;
    }
    let _ = ShowWindow(h, SW_HIDE);
    com(|m| {
        m.painel = None;
        m.jogos = Vec::new();
        m.busca.clear();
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
    if let Some(m) = MENU.with(|m| m.borrow_mut().take()) {
        drop(m.painel);
        unsafe {
            let _ = DestroyWindow(m.hwnd);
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

unsafe fn criar() -> Option<HWND> {
    let instancia = GetModuleHandleW(None).ok()?;
    let nome = w!("matrix-iniciar");
    if !CLASSE.get() {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: nome, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        CLASSE.set(true);
    }
    let h = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, nome, w!("Iniciar do Matrix"), WS_POPUP, 0, 0, 10, 10, None, None, instancia, None).ok()?;
    let sim = BOOL(1);
    for a in [DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_EXCLUDED_FROM_PEEK, DWMWA_USE_IMMERSIVE_DARK_MODE] {
        let _ = DwmSetWindowAttribute(h, a, &sim as *const _ as *const _, 4);
    }
    let canto = DWMWCP_DONOTROUND;
    let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &canto as *const _ as *const _, 4);
    // Sem a animação de abrir do Windows por cima da nossa.
    let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, &sim as *const _ as *const _, 4);
    Some(h)
}

/* ---------------- o que ele mostra e o que cada coisa faz ---------------- */

impl Menu {
    fn em_lista(&self) -> bool {
        self.todos || !self.busca.trim().is_empty()
    }

    fn medidas(&self) -> Medidas {
        let f = self.ancora.faixa;
        Medidas::novas(f.bottom - f.top, (f.top - self.ancora.tudo.top) as f32 - self.folga(), self.em_lista())
    }

    /// O vão entre o painel e a barra.
    fn folga(&self) -> f32 {
        ((self.ancora.faixa.bottom - self.ancora.faixa.top) as f32 / crate::barra_vidro::ALTURA * 8.).round()
    }

    /// O lugar da janela na tela, com a margem da sombra, e o ponto dela de onde o painel nasce.
    fn lugar(&self, m: &Medidas) -> (RECT, (f32, f32)) {
        let (a, fora) = (&self.ancora, (MARGEM * m.k).round() as i32);
        let (w, h) = (m.w as i32, m.h as i32);
        let x = ((a.tudo.left + a.tudo.right - w) / 2).clamp(a.tudo.left, (a.tudo.right - w).max(a.tudo.left));
        let y = a.faixa.top - self.folga() as i32 - h;
        let r = RECT { left: x - fora, top: y - fora, right: x + w + fora, bottom: y + h + fora };
        (r, ((a.botao - r.left) as f32, (a.faixa.top - r.top) as f32))
    }

    /// Refaz as listas do que se busca (ou não) agora.
    fn listar(&mut self) {
        let r = apps::retrato();
        if !self.busca.trim().is_empty() {
            self.grade = apps::buscar(&self.busca, &r, &self.escolhas, &self.jogos);
        } else if self.todos {
            self.grade = apps::todos(&r);
        } else {
            let fixados = apps::fixados(&r, &self.escolhas, &crate::janelas_vivas::retrato().fixados);
            self.recentes = apps::recentes(&r, &self.escolhas, &fixados, &self.jogos, COLUNAS);
            self.grade = fixados.into_iter().map(Entrada::App).collect();
            return;
        }
        self.recentes.clear();
    }

    fn cena(&self) -> Cena {
        let medidas = self.medidas();
        // Maior que o que se vê parado: ele cresce no clique, e a tela pode ter mais pontos.
        let lado = (medidas.k * 36.).round() as i32;
        let celula = |e: &Entrada| Celula {
            chave: e.chave(),
            nome: e.nome().to_string(),
            icone: crate::barra_icones::pegar(&e.icone(), lado).map_or(0, |b| b.0 as isize),
            guardado: matches!(e, Entrada::Jogo(j) if j.guardado),
        };
        // Só os que se veem têm o ícone pedido: rolar pede os seguintes.
        let vistos = self.rolagem * COLUNAS..(self.rolagem + medidas.linhas) * COLUNAS;
        for e in self.grade.iter().skip(vistos.start).take(vistos.len()).chain(&self.recentes) {
            crate::barra_icones::pedir(&e.icone(), &[lado]);
        }
        let grade = self.grade.iter().enumerate().map(|(i, e)| if vistos.contains(&i) { celula(e) } else { Celula { chave: String::new(), nome: String::new(), icone: 0, guardado: false } }).collect();
        let busca = !self.busca.trim().is_empty();
        Cena {
            medidas,
            cores: self.ancora.cores,
            fechado: self.ancora.fechado,
            busca: self.busca.clone(),
            botao: if busca { "Limpar" } else if self.todos { "Fixados" } else { "Todos os apps" },
            titulo: if !busca { if self.todos { "Todos os apps".into() } else { "Fixados".into() } } else { match self.grade.len() { 1 => "1 resultado".into(), n => format!("{n} resultados") } },
            grade,
            rolagem: self.rolagem,
            recentes: self.recentes.iter().map(celula).collect(),
            vazio: if busca { "Nada com esse nome" } else if apps::retrato().apps.is_empty() { "Lendo os apps…" } else { "Nada fixado. Em Todos os apps, o botão direito (ou o X) fixa." },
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
        crate::barra_console::dicas_do_menu(fixo)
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

    fn repintar(&mut self) {
        let cena = self.cena();
        if let Some(p) = &mut self.painel {
            p.mostrar(cena);
            p.cursor(self.ponto, self.sobre);
        }
    }

    /// O que mudou refaz as listas; o foco volta ao começo delas.
    fn relistar(&mut self) {
        self.listar();
        self.rolagem = 0;
        self.armado = None;
        self.sobre = None;
        // Digitando, o primeiro é o que o Enter abre.
        self.foco = if self.grade.is_empty() { (self.controle || self.em_lista()).then_some(Onde::Busca) } else if self.controle || self.em_lista() { Some(Onde::Grade(0)) } else { None };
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
        } else if !self.busca.is_empty() || self.todos {
            self.busca.clear();
            self.todos = false;
            self.relistar();
        } else {
            return true;
        }
        false
    }

    fn andar(&mut self, dx: i32, dy: i32) {
        let de = self.foco.unwrap_or(Onde::Busca);
        self.focar(self.medidas().vizinho(de, dx, dy, self.grade.len(), self.recentes.len()));
    }

    fn focar(&mut self, o: Onde) {
        if self.foco != Some(o) {
            self.armado = None;
        }
        self.foco = Some(o);
        if let Onde::Grade(i) = o {
            self.rolagem = rolar_ate(self.rolagem, i / COLUNAS, self.medidas().linhas);
        }
        // O cursor parado não disputa com o foco.
        self.sobre = None;
        self.repintar();
    }

    /// Anda `linhas` na grade, sem passar do fim.
    fn rolar(&mut self, linhas: i32) {
        let ultima = self.grade.len().div_ceil(COLUNAS).saturating_sub(self.medidas().linhas);
        let nova = (self.rolagem as i32 + linhas).clamp(0, ultima as i32) as usize;
        if nova != self.rolagem {
            self.rolagem = nova;
            if let Some(Onde::Grade(i)) = self.foco {
                let cabe = self.medidas().linhas;
                self.foco = Some(Onde::Grade((i % COLUNAS + (i / COLUNAS).clamp(nova, nova + cabe - 1) * COLUNAS).min(self.grade.len() - 1)));
            }
            self.sobre = self.ponto.and_then(|p| self.em(p));
            self.repintar();
        }
    }

    fn em(&self, (x, y): (f32, f32)) -> Option<Onde> {
        let m = self.medidas();
        let fora = (MARGEM * m.k).round();
        m.em(x - fora, y - fora, self.rolagem, self.grade.len(), self.recentes.len())
    }

    /// O ponto da janela está no painel (e não na sombra dele)?
    fn no_painel(&self, (x, y): (f32, f32)) -> bool {
        let m = self.medidas();
        let fora = (MARGEM * m.k).round();
        x >= fora && y >= fora && x < fora + m.w && y < fora + m.h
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
    crate::retomar::aviso_ao_desligar().map_or_else(|| base.into(), |a| format!("{base} {a}"))
}

fn pedir_teclado() {
    let _ = TECLADO.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
}

/// A primeira linha à vista para `linha` aparecer, mexendo o mínimo.
fn rolar_ate(rolagem: usize, linha: usize, cabem: usize) -> usize {
    rolagem.min(linha).max((linha + 1).saturating_sub(cabem))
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
            Kind::TabPrev | Kind::TabNext => {
                let pagina = m.medidas().cabem() as i32;
                if let (Some(Onde::Grade(i)), false) = (m.foco, m.grade.is_empty()) {
                    let para = i as i32 + if kind == Kind::TabNext { pagina } else { -pagina };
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
                    VK_PRIOR => m.rolar(-(m.medidas().linhas as i32)),
                    VK_NEXT => m.rolar(m.medidas().linhas as i32),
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
                m.ponto = m.no_painel(p).then_some(p);
                m.sobre = m.em(p);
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
            let fora = com(|m| {
                m.apertou = m.em(p);
                if let (Some(o), Some(painel)) = (m.apertou, &mut m.painel) {
                    painel.apertar(o, Some(p));
                }
                !m.no_painel(p)
            });
            if fora == Some(true) {
                fechar();
            }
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
    fn a_lista_rola_o_minimo_para_o_foco_aparecer() {
        assert_eq!(rolar_ate(0, 0, 2), 0);
        assert_eq!(rolar_ate(0, 1, 2), 0);
        assert_eq!(rolar_ate(0, 2, 2), 1);
        assert_eq!(rolar_ate(5, 3, 2), 3);
        assert_eq!(rolar_ate(5, 9, 3), 7);
    }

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
            painel: None,
            ancora: Ancora { barra: 0, tela: 7, tudo: RECT { left: 0, top: 0, ..faixa }, faixa, botao: 700, cores: crate::barra_console::cores_do_vidro(false), fechado: false, volta: 0 },
            volta: 0,
            aberto_em: Instant::now(),
            escolhas: Escolhas::default(),
            jogos: vec![Jogo { alvo: "steam://1".into(), nome: "Hytale".into(), guardado: true, ..Default::default() }, Jogo { alvo: "steam://2".into(), nome: "Celeste".into(), ..Default::default() }],
            busca: String::new(),
            todos: false,
            grade: Vec::new(),
            recentes: Vec::new(),
            rolagem: 0,
            foco: None,
            sobre: None,
            apertou: None,
            armado: None,
            controle: true,
            ponto: None,
        }
    }

    #[test]
    fn digitar_busca_e_voltar_desfaz_antes_de_fechar() {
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
    }

    #[test]
    fn o_painel_fica_no_meio_acima_da_barra() {
        let m = menu();
        let med = m.medidas();
        let (r, de) = m.lugar(&med);
        let fora = MARGEM as i32;
        assert_eq!((r.left + r.right) / 2, 960);
        assert_eq!(r.bottom - fora, 1020 - 8);
        assert!(r.top + fora >= 0);
        assert_eq!(de, ((700 - r.left) as f32, (1020 - r.top) as f32));
        assert!(m.no_painel((fora as f32 + 1., fora as f32 + 1.)) && !m.no_painel((1., 1.)));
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
            preparar();
            let ate = Instant::now() + Duration::from_secs(20);
            while apps::retrato().apps.is_empty() && Instant::now() < ate {
                bombear(20);
            }
            bombear(500);
            super::preparar();
            // O clique no botão do Windows vira o pedido, e o pedido abre o menu.
            let a = barra::ancora(tela.0 as isize).expect("a barra é de vidro");
            let no_botao = LPARAM((a.botao - a.faixa.left) as isize | ((a.faixa.bottom - a.faixa.top) as isize / 2) << 16);
            let clicar_na_barra = || {
                SendMessageW(HWND(a.barra as *mut _), WM_LBUTTONDOWN, WPARAM(0), no_botao);
                SendMessageW(HWND(a.barra as *mut _), WM_LBUTTONUP, WPARAM(0), no_botao);
                barra::cliques()
            };
            assert_eq!(clicar_na_barra(), [Acao::Iniciar(tela.0 as isize)]);
            let abrir = || {
                let t = Instant::now();
                assert!(super::abrir(barra::ancora(tela.0 as isize).unwrap(), vec![guardado.clone()]));
                t.elapsed().as_secs_f64() * 1e3
            };
            let primeira = abrir();
            let h = com(|m| m.hwnd).unwrap();
            assert!(aberto() && IsWindowVisible(h).as_bool() && na_tela(tela.0 as isize));
            bombear(1200);
            let (fixados, recentes, icones) = com(|m| (m.grade.len(), m.recentes.len(), m.cena().grade.iter().filter(|c| c.icone != 0).count())).unwrap();
            eprintln!("primeira vez {primeira:.1} ms; {fixados} fixados ({icones} com ícone), {recentes} recentes");
            assert!(fixados > 0 && recentes > 0 && icones == fixados);
            assert!(com(|m| m.recentes[0].nome() == "Jogo Guardado").unwrap(), "o do quick resume vem primeiro");

            // O mouse: o lugar na janela, com a margem.
            let ponto = |o: Onde| com(|m| {
                let med = m.medidas();
                let (r, fora) = (med.lugar(o, m.rolagem).unwrap(), (MARGEM * med.k).round());
                LPARAM((r.cx() + fora) as isize | ((r.cy() + fora) as isize) << 16)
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

            // Todos os apps, a roda até o fim, e de volta.
            assert!(clicar(Onde::Botao).is_empty());
            let todos = com(|m| m.grade.len()).unwrap();
            assert!(todos > fixados);
            let mut rolar = Vec::new();
            for _ in 0..todos.div_ceil(COLUNAS) {
                let t = Instant::now();
                SendMessageW(h, WM_MOUSEWHEEL, WPARAM((-120i16 as u16 as usize) << 16), LPARAM(0));
                rolar.push(t.elapsed().as_secs_f64() * 1e3);
                bombear(10);
            }
            assert!(com(|m| (m.rolagem + m.medidas().linhas) * COLUNAS >= m.grade.len()).unwrap(), "a roda chega ao fim");
            rolar.sort_by(f64::total_cmp);
            eprintln!("{todos} apps; uma linha da roda: mediana {:.2} ms, pior {:.2}", rolar[rolar.len() / 2], rolar[rolar.len() - 1]);
            tecla(VK_ESCAPE);
            assert!(aberto() && com(|m| m.grade.len()).unwrap() == fixados);

            // A busca, e o Enter no primeiro.
            let mut letras = Vec::new();
            for c in ["c", "o", "n"] {
                let t = Instant::now();
                escrever(c);
                letras.push(t.elapsed().as_secs_f64() * 1e3);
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
            let mut vezes: Vec<f64> = (0..30).map(|i| {
                let t = abrir();
                bombear(if i % 3 == 0 { 20 } else { 120 });
                fechar();
                assert!(!aberto());
                bombear(if i % 2 == 0 { 15 } else { 500 });
                t
            }).collect();
            vezes.sort_by(f64::total_cmp);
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

            // Fora do painel, fecha; e a barra sai com ele.
            abrir();
            bombear(300);
            SendMessageW(h, WM_LBUTTONDOWN, WPARAM(0), LPARAM(3 | 3 << 16));
            assert!(!aberto());
            destruir();
            assert!(!IsWindow(h).as_bool());
            barra::destruir();
        }
    }
}
