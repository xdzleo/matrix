//! O RECORTE DE TELA (Win+Shift+S): a tela congela na hora do aperto, a pessoa escolhe um retângulo, uma
//! janela ou a tela, e a imagem vai para a área de transferência. Arquivo, só se ela pedir (o S, o Y ou o
//! botão do alto), na mesma pasta das capturas do Matrix.
//!
//! CONGELAR É FOTOGRAFAR E COBRIR: a foto de cada monitor (`recorte_imagem`) vira uma janela por cima de
//! tudo, do tamanho dele, desenhada na mesma placa. Nada dela passa pela memória do PC antes da escolha.
//!
//! AS TECLAS VÊM PELO GANCHO, e não pela frente: com a frente num jogo ou num menu aberto, elas chegam igual,
//! e o programa de trás não as vê. A frente só é tomada de quem ocupa a tela inteira (um jogo leria o mouse
//! direto do aparelho, e atiraria a cada clique), e volta para ele no fim.
//!
//! SÓ EXISTE ENQUANTO É USADO. Parado, sobra a thread do gancho, dormindo. A opção desligada tira o gancho, e
//! Win+Shift+S volta a ser do Windows; se o Matrix cair, também. Se a foto falhar, quem abre é o recorte dele.
use crate::input::{self, bit, Direction};
use crate::recorte_imagem::{self as imagem, Foto};
use crate::recorte_modelo::{self as modelo, botoes, Fim, Gesto, Modelo, Modo, Tela};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::{Common::*, *};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A tela está congelada (ou congelando).
static ABERTO: AtomicBool = AtomicBool::new(false);
/// A janela que recebe as teclas do gancho; 0 sem ela.
static JANELA: AtomicUsize = AtomicUsize::new(0);
const WM_TECLA: u32 = WM_APP + 1;
const REFAZER_MS: u32 = 15_000;

/// O que contar à pessoa no fim, para o laço do Matrix.
static RECADO: Mutex<Option<String>> = Mutex::new(None);
pub fn recado() -> Option<String> {
    RECADO.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Microssegundos do aperto até a última tela congelada, da vez mais recente.
static DEMOROU: AtomicU32 = AtomicU32::new(0);

/* ------------------------------------------------------------------ */
/* A tecla                                                            */
/* ------------------------------------------------------------------ */

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Tecla {
    Passa,
    /// É nossa: ninguém mais a vê.
    Engole,
    Abre,
}

/// `nossa`: esta tecla desceu para nós, e a repetição e a subida dela também são.
fn decidir(vk: u32, desce: bool, nossa: bool, aberto: bool, so_win_shift: bool, alt: bool) -> Tecla {
    if !desce {
        return if nossa { Tecla::Engole } else { Tecla::Passa };
    }
    // As que se seguram junto de outras, e as de volume, seguem o caminho delas.
    let solta = matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 | 0xAD..=0xB7);
    match aberto {
        // Alt+Tab: a pessoa mudou de ideia, e a troca é do Windows.
        true if solta || alt => Tecla::Passa,
        true => Tecla::Engole,
        false if nossa => Tecla::Engole,
        false if vk == VK_S.0 as u32 && so_win_shift => Tecla::Abre,
        false => Tecla::Passa,
    }
}

unsafe extern "system" fn teclado(codigo: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    static NOSSAS: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
    if codigo >= 0 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let aberto = ABERTO.load(Ordering::Acquire);
        let nossa = &NOSSAS[(k.vkCode & 255) as usize];
        let outra = match VIRTUAL_KEY(k.vkCode as u16) { VK_LSHIFT | VK_RSHIFT => [VK_LWIN, VK_RWIN], VK_LWIN | VK_RWIN => [VK_LSHIFT, VK_RSHIFT], _ => [VIRTUAL_KEY(0); 2] };
        if outra[0] != VIRTUAL_KEY(0) && !aberto && matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let baixa = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
            // Aqui o Windows ainda não contou este aperto: já embaixo, é a repetição.
            if !baixa(VIRTUAL_KEY(k.vkCode as u16)) && outra.into_iter().any(baixa) { aquecer(); }
        }
        // Sem nada aberto, quase toda tecla sai daqui na primeira conta.
        if k.flags.0 & LLKHF_INJECTED.0 == 0 && (aberto || k.vkCode == VK_S.0 as u32 || nossa.load(Ordering::Relaxed)) {
            let desce = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let baixa = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
            let win_shift = (baixa(VK_LWIN) || baixa(VK_RWIN)) && baixa(VK_SHIFT) && !baixa(VK_CONTROL) && !baixa(VK_MENU);
            let que = decidir(k.vkCode, desce, nossa.load(Ordering::Relaxed), aberto, win_shift, baixa(VK_MENU));
            if que != Tecla::Passa {
                nossa.store(desce, Ordering::Relaxed);
                if que == Tecla::Abre {
                    // Sem ver o S, o Windows tomaria a subida da tecla Windows por um toque sozinho.
                    let tecla = |sobe: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: if sobe { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } };
                    SendInput(&[tecla(false), tecla(true)], size_of::<INPUT>() as i32);
                    pedir();
                }
            }
            let j = JANELA.load(Ordering::Acquire);
            if aberto && desce && j != 0 && (que == Tecla::Engole || k.vkCode == VK_TAB.0 as u32) {
                let _ = PostMessageW(HWND(j as *mut _), WM_TECLA, WPARAM(k.vkCode as usize), LPARAM(baixa(VK_SHIFT) as isize | (que == Tecla::Passa) as isize * 2));
            }
            if que != Tecla::Passa {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), codigo, w, l)
}

/// O gancho no ar, numa thread só dele: ver `tecla_windows`.
struct Gancho(u32, Option<std::thread::JoinHandle<()>>);
impl Gancho {
    fn novo() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::Builder::new().name("matrix-recorte-tecla".into()).spawn(move || unsafe { ouvir(tx) }).ok();
        Self(rx.recv().unwrap_or(0), t)
    }
}
impl Drop for Gancho {
    fn drop(&mut self) {
        if self.0 != 0 {
            let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        if let Some(t) = self.1.take() {
            crate::fio_que_acaba::esperar(t);
        }
    }
}

unsafe fn ouvir(pronta: std::sync::mpsc::Sender<u32>) {
    let mut msg = MSG::default();
    let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    let _ = pronta.send(GetCurrentThreadId());
    let modulo = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
    let novo = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(teclado), modulo, 0).inspect_err(|e| eprintln!("recorte: sem o gancho ({e})")).ok();
    let mut gancho = novo();
    // O último a entrar ouve primeiro, e o Windows pode tirar um: refeito de tempos em tempos.
    let relogio = SetTimer(HWND::default(), 0, REFAZER_MS, None);
    while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
        if msg.message == WM_TIMER {
            if let Some(velho) = novo().and_then(|g| gancho.replace(g)) {
                let _ = UnhookWindowsHookEx(velho);
            }
        }
    }
    let _ = KillTimer(HWND::default(), relogio);
    if let Some(g) = gancho {
        let _ = UnhookWindowsHookEx(g);
    }
}

/// A opção está ligada (`true`) ou não. Do laço, a cada volta: só a mudança custa.
pub fn armar(quer: bool) {
    thread_local! {
        static NO_AR: RefCell<Option<Gancho>> = const { RefCell::new(None) };
    }
    NO_AR.with(|g| {
        let mut g = g.borrow_mut();
        // Com a tela congelada, as teclas ainda passam por ele.
        if quer != g.is_some() && !ABERTO.load(Ordering::Acquire) {
            *g = quer.then(Gancho::novo);
        }
    });
}

/* ------------------------------------------------------------------ */
/* A tela congelada                                                   */
/* ------------------------------------------------------------------ */

/// A thread que já abriu a placa de vídeo e espera o S.
static A_ESPERA: Mutex<Option<std::sync::mpsc::Sender<Instant>>> = Mutex::new(None);

fn a_espera() -> std::sync::MutexGuard<'static, Option<std::sync::mpsc::Sender<Instant>>> {
    A_ESPERA.lock().unwrap_or_else(|e| e.into_inner())
}

/// Win e Shift já estão embaixo: abrir a placa de vídeo é quase toda a demora, e começa agora. Sem o S em
/// dois segundos, tudo se desfaz: nada fica guardado esperando.
fn aquecer() {
    let mut e = a_espera();
    if e.is_some() || ABERTO.load(Ordering::Acquire) {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let nasceu = na_thread(move || unsafe {
        let pronto = imagem::preparar();
        let aperto = rx.recv_timeout(Duration::from_secs(2)).ok().or_else(|| {
            // Se o S chegou neste instante, `pedir` já levou a outra ponta, e o aperto vem.
            if a_espera().take().is_some() { None } else { rx.recv().ok() }
        });
        if let Some(aperto) = aperto { congelar(pronto, aperto) }
    });
    if nasceu { *e = Some(tx); }
}

fn na_thread(f: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new().name("matrix-recorte".into()).spawn(move || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        f();
    }).is_ok()
}

/// Congela agora. Já congelada, nada.
pub fn pedir() {
    let aperto = Instant::now();
    if ABERTO.swap(true, Ordering::AcqRel) {
        return;
    }
    let pronta = a_espera().take();
    if pronta.is_some_and(|tx| tx.send(aperto).is_ok()) || na_thread(move || unsafe { congelar(imagem::preparar(), aperto) }) {
        return;
    }
    ABERTO.store(false, Ordering::Release);
}

unsafe fn congelar(pronto: Result<imagem::Pronto>, aperto: Instant) {
    let feito = pronto.and_then(|p| escolher_em(imagem::fotografar(&p)?, janelas_a_vista(), aperto));
    ABERTO.store(false, Ordering::Release);
    match feito {
        Ok(None) => {}
        Ok(Some((i, salvar))) => contar(entregar(&i, salvar)),
        Err(e) => {
            eprintln!("recorte: {e}; vai pelo do Windows");
            crate::launch::hand_to_system("ms-screenclip:");
        }
    }
}

fn contar(r: std::result::Result<Option<String>, String>) {
    let texto = match r {
        Ok(None) => return,
        Ok(Some(arquivo)) => format!("Captura salva: {arquivo}"),
        Err(e) => e,
    };
    *RECADO.lock().unwrap_or_else(|e| e.into_inner()) = Some(texto);
    crate::wake::notify();
}

/// Para a área de transferência e, se a pessoa pediu, para um arquivo.
unsafe fn entregar(i: &imagem::Imagem, salvar: bool) -> std::result::Result<Option<String>, String> {
    let png = imagem::png(i).map_err(|e| format!("O recorte não pôde ser guardado: {e}"))?;
    let copiou = imagem::para_a_area(HWND::default(), i, &png);
    let salvo = if salvar { Some(crate::game_capture::guardar_foto(&png)?) } else { None };
    copiou.map_err(|_| "Outro programa está com a área de transferência. Tente o recorte de novo.".to_string())?;
    Ok(salvo.map(|p| p.display().to_string()))
}

/// Uma tela congelada: a janela e o que desenha nela.
struct Vista {
    hwnd: HWND,
    foto: usize,
    ctx: ID2D1DeviceContext,
    troca: IDXGISwapChain1,
    fundo: ID2D1Bitmap1,
    /// O que está desenhado nela: igual, não desenha de novo.
    feito: Option<Cena>,
}
impl Drop for Vista {
    fn drop(&mut self) {
        unsafe { let _ = DestroyWindow(self.hwnd); }
    }
}

/// O que uma tela mostra, sem a foto.
#[derive(Clone, PartialEq, Debug)]
struct Cena {
    selecao: Option<RECT>,
    tamanho: Option<(i32, i32)>,
    /// O modo, "salvar em arquivo" e o botão com o cursor em cima; só na tela do cursor.
    botoes: Option<(Modo, bool, Option<usize>)>,
    mira: Option<(i32, i32)>,
}

fn cena(m: &Modelo, tela: usize) -> Cena {
    let t = m.telas[tela].r;
    let aqui = m.tela_do_cursor() == tela;
    let s = m.selecao();
    Cena {
        selecao: s.and_then(|s| imagem::cruza(s, t)),
        tamanho: s.filter(|_| aqui).map(|s| (s.right - s.left, s.bottom - s.top)),
        // Puxando o retângulo, os botões saem da frente.
        botoes: (aqui && m.ancora.is_none()).then(|| (m.modo, m.salvar, m.botao_em(m.cursor).filter(|_| !m.sem_mouse))),
        mira: (aqui && m.sem_mouse && m.modo == Modo::Retangulo).then_some(m.cursor),
    }
}

thread_local! {
    static GESTOS: RefCell<Vec<Gesto>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn janela(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let gesto = |g: Gesto| GESTOS.with(|v| v.borrow_mut().push(g));
    let ponto = || {
        let mut p = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: (lp.0 >> 16 & 0xFFFF) as i16 as i32 };
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(h, &mut p);
        (p.x, p.y)
    };
    match msg {
        WM_MOUSEMOVE => {
            // O Windows repete o último lugar quando uma janela aparece: não é a mão da pessoa.
            thread_local!(static ONDE: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((i32::MIN, 0)) });
            let p = ponto();
            let antes = ONDE.replace(p);
            if antes != p && antes.0 != i32::MIN {
                gesto(Gesto::Mover(p.0, p.1));
            }
        }
        WM_LBUTTONDOWN => {
            SetCapture(h);
            let p = ponto();
            gesto(Gesto::Apertar(p.0, p.1));
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let p = ponto();
            gesto(Gesto::Soltar(p.0, p.1));
        }
        WM_RBUTTONUP | WM_CLOSE => gesto(Gesto::Voltar),
        WM_MOUSEWHEEL => gesto(Gesto::OutroModo(if (wp.0 >> 16) as i16 > 0 { -1 } else { 1 })),
        // Um monitor mudou: a foto não é mais a da tela.
        WM_DISPLAYCHANGE => { gesto(Gesto::Voltar); gesto(Gesto::Voltar); }
        WM_TECLA if lp.0 & 2 != 0 => { gesto(Gesto::Voltar); gesto(Gesto::Voltar); }
        WM_TECLA => { if let Some(g) = da_tecla(wp.0 as u32, lp.0 & 1 != 0) { gesto(g) } }
        WM_SETCURSOR => { SetCursor(LoadCursorW(None, IDC_CROSS).unwrap_or_default()); return LRESULT(1); }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => { let _ = ValidateRect(h, None); }
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY => { crate::barra_console::soltar_atalho(h); let _ = SetForegroundWindow(h); }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    LRESULT(0)
}

/// `longe`: com o Shift, as setas andam mais.
fn da_tecla(vk: u32, longe: bool) -> Option<Gesto> {
    let quanto = if longe { 40 } else { 1 };
    Some(match VIRTUAL_KEY(vk as u16) {
        VK_ESCAPE => Gesto::Voltar,
        VK_RETURN | VK_SPACE => Gesto::Confirmar,
        VK_LEFT => Gesto::Andar(Direction::Left, quanto),
        VK_RIGHT => Gesto::Andar(Direction::Right, quanto),
        VK_UP => Gesto::Andar(Direction::Up, quanto),
        VK_DOWN => Gesto::Andar(Direction::Down, quanto),
        VK_TAB => Gesto::OutroModo(if longe { -1 } else { 1 }),
        VK_R => Gesto::Modo(Modo::Retangulo),
        VK_J => Gesto::Modo(Modo::Janela),
        VK_T => Gesto::Modo(Modo::Tela),
        VK_S => Gesto::Salvar,
        _ => return None,
    })
}

/// O controle, lido enquanto a tela está congelada.
#[derive(Default)]
struct Pad {
    antes: u32,
    resto: (f32, f32),
    repete: Option<(Instant, u32)>,
}
impl Pad {
    fn ler(&mut self, b: input::Bruto, dt: f32, agora: Instant) -> Vec<Gesto> {
        let mut v = Vec::new();
        let desceu = b.botoes & !self.antes;
        self.antes = b.botoes;
        for (bit, g) in [(bit::A, Gesto::Confirmar), (bit::B, Gesto::Voltar), (bit::Y, Gesto::Salvar), (bit::LB, Gesto::OutroModo(-1)), (bit::RB, Gesto::OutroModo(1))] {
            if desceu & bit != 0 { v.push(g); }
        }
        for (bit, d) in [(bit::CIMA, Direction::Up), (bit::BAIXO, Direction::Down), (bit::ESQUERDA, Direction::Left), (bit::DIREITA, Direction::Right)] {
            // Um toque anda um ponto, para acertar a beira; segurado, dispara.
            let quanto = match self.repete {
                _ if desceu & bit != 0 => { self.repete = Some((agora + Duration::from_millis(350), 1)); 1 }
                Some((ate, n)) if b.botoes & bit != 0 && agora >= ate => { self.repete = Some((agora + Duration::from_millis(30), (n + 1).min(24))); n }
                _ => 0,
            };
            if quanto > 0 { v.push(Gesto::Andar(d, quanto as i32)); }
        }
        // Devagar perto do meio, e a tela inteira em pouco mais de um segundo no fundo.
        let (x, y) = (if b.lx.hypot(b.ly) > 0.15 { (b.lx, b.ly) } else { (0.0, 0.0) }, 0).0;
        let forca = x.hypot(y).min(1.0).powi(2) * 3000.0 * dt;
        self.resto = (self.resto.0 + x * forca, self.resto.1 + y * forca);
        let (ix, iy) = (self.resto.0.trunc(), self.resto.1.trunc());
        self.resto = (self.resto.0 - ix, self.resto.1 - iy);
        if (ix, iy) != (0.0, 0.0) { v.push(Gesto::Deslizar(ix as i32, iy as i32)); }
        v
    }
}

/// Na janela da área separada dos testes ninguém pode ter a frente.
fn area_separada() -> bool {
    std::env::var_os("MATRIX_AREA_SEPARADA").is_some()
}

/// O programa que está na frente ocupa a tela dele inteira, e não é daqui nem do Windows?
unsafe fn tela_cheia_de_fora() -> Option<HWND> {
    let h = GetForegroundWindow();
    let (mut pid, mut r) = (0, RECT::default());
    GetWindowThreadProcessId(h, Some(&mut pid));
    if h.0.is_null() || pid == std::process::id() || crate::monitors::is_shell(h) || GetWindowRect(h, &mut r).is_err() || area_separada() {
        return None;
    }
    crate::encaixe::telas().iter().any(|t| r.left <= t.tudo.left && r.top <= t.tudo.top && r.right >= t.tudo.right && r.bottom >= t.tudo.bottom).then_some(h)
}

/// As janelas que a pessoa vê, da frente para o fundo.
unsafe fn janelas_a_vista() -> Vec<RECT> {
    unsafe extern "system" fn junta(h: HWND, l: LPARAM) -> BOOL {
        use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
        let estilo = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        // O enfeite que o clique atravessa não é uma janela para a pessoa.
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || estilo & WS_EX_TRANSPARENT.0 != 0 || crate::monitors::encoberta(h) || crate::monitors::is_shell(h) {
            return true.into();
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).is_ok() && r.right - r.left > 8 && r.bottom - r.top > 8 {
            (*(l.0 as *mut Vec<RECT>)).push(r);
        }
        true.into()
    }
    let mut v = Vec::new();
    let _ = EnumWindows(Some(junta), LPARAM(&mut v as *mut _ as isize));
    v
}

struct Solta;
impl Drop for Solta {
    fn drop(&mut self) {
        JANELA.store(0, Ordering::Release);
        input::tomar(false);
    }
}

/// Congela, espera a escolha e devolve a imagem. `None`: a pessoa desistiu.
unsafe fn escolher_em(fotos: Vec<Foto>, janelas: Vec<RECT>, aperto: Instant) -> Result<Option<(imagem::Imagem, bool)>> {
    let mut cursor = POINT::default();
    let _ = GetCursorPos(&mut cursor);
    let telas: Vec<Tela> = fotos.iter().map(|f| Tela { r: f.tela, escala: crate::encaixe::escala(&crate::encaixe::Tela { alca: f.monitor.0 as isize, tudo: f.tela, livre: f.tela }) }).collect();
    let mut m = Modelo::novo(telas, janelas, (cursor.x, cursor.y));
    let tinta = Tinta::nova()?;
    // As janelas saem antes das fotos, e tudo sai junto no fim.
    let mut vistas = Vec::new();
    for i in 0..fotos.len() {
        vistas.push(Vista::nova(&fotos, i)?);
    }
    for v in &mut vistas {
        v.desenhar(&m, &fotos, &tinta)?;
    }
    for v in &vistas {
        let t = fotos[v.foto].tela;
        let _ = SetWindowPos(v.hwnd, HWND_TOPMOST, t.left, t.top, t.right - t.left, t.bottom - t.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    // Um jogo pode ter prendido o cursor no meio da janela dele.
    let _ = ClipCursor(None);
    let _ = windows::Win32::Graphics::Dwm::DwmFlush();
    DEMOROU.store(aperto.elapsed().as_micros() as u32, Ordering::Relaxed);
    let _solta = Solta;
    input::tomar(true);
    let principal = vistas.get(m.tela_do_cursor()).map_or(HWND::default(), |v| v.hwnd);
    JANELA.store(principal.0 as usize, Ordering::Release);
    let mut de_quem = tela_cheia_de_fora();
    let mut tomei = false;

    let (mut pad, mut antes) = (Pad::default(), Instant::now());
    // O botão que abriu o recorte ainda está apertado.
    pad.antes = input::tomado().botoes;
    let mut msg = MSG::default();
    let fim = 'fora: loop {
        // O controle não acorda ninguém: com um ligado, ele é lido a cada 8 ms, e só aqui.
        let espera = if input::tomado().ligado { 8 } else if de_quem.is_some() && !tomei { 30 } else { 250 };
        MsgWaitForMultipleObjectsEx(None, espera, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT { break 'fora Fim::Cancelado; }
            DispatchMessageW(&msg);
        }
        let agora = Instant::now();
        let dt = (agora - antes).as_secs_f32().min(0.05);
        antes = agora;
        let mut gestos = GESTOS.with(|g| std::mem::take(&mut *g.borrow_mut()));
        gestos.extend(pad.ler(input::tomado(), dt, agora));
        for g in gestos {
            let f = m.gesto(g);
            if f != Fim::Continua { break 'fora f; }
        }
        // A frente só vem com as teclas do atalho soltas.
        if let Some(_h) = de_quem.filter(|_| !tomei && ![VK_LWIN, VK_RWIN, VK_SHIFT].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0)) {
            tomei = true;
            crate::barra_console::tomar_frente(principal);
        }
        for v in &mut vistas {
            v.desenhar(&m, &fotos, &tinta)?;
        }
    };
    let imagem = match fim {
        // A foto sai da placa antes de as janelas sumirem: elas somem juntas, e já.
        Fim::Pronto(r) => Some(imagem::recortar(&fotos, r)?),
        _ => None,
    };
    if let Some(h) = de_quem.take().filter(|h| tomei && IsWindow(*h).as_bool()) {
        let _ = SetForegroundWindow(h);
    }
    drop(vistas);
    // A memória de vídeo volta já.
    for f in &fotos {
        f.placa.ctx.ClearState();
        f.placa.ctx.Flush();
    }
    Ok(imagem.map(|i| (i, m.salvar)))
}

/// As letras, iguais nas telas todas.
struct Tinta {
    dw: IDWriteFactory,
}
impl Tinta {
    unsafe fn nova() -> Result<Self> {
        Ok(Self { dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? })
    }
    unsafe fn letra(&self, tamanho: f32, peso: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
        let f = self.dw.CreateTextFormat(w!("Segoe UI"), None, peso, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, tamanho, w!("pt-br"))?;
        f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(f)
    }
}

const CLASSE: PCWSTR = w!("Matrix.Recorte");

impl Vista {
    unsafe fn nova(fotos: &[Foto], i: usize) -> Result<Self> {
        let f = &fotos[i];
        let modulo = HINSTANCE(GetModuleHandleW(None)?.0);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(janela), lpszClassName: CLASSE, hInstance: modulo, ..Default::default() });
        let (w, h) = (f.tela.right - f.tela.left, f.tela.bottom - f.tela.top);
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASSE, w!("Recorte de tela"), WS_POPUP, f.tela.left, f.tela.top, w, h, None, None, modulo, None)?;
        let feita = (|| {
            use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
            let sim = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &sim as *const _ as *const _, 4);
            let dxgi: IDXGIDevice = f.placa.dev.cast()?;
            let fabrica: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let formato = if f.branco > 0.0 { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_B8G8R8A8_UNORM };
            let troca = fabrica.CreateSwapChainForHwnd(&f.placa.dev, hwnd, &DXGI_SWAP_CHAIN_DESC1 {
                Width: w as u32, Height: h as u32, Format: formato, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, Scaling: DXGI_SCALING_NONE, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, AlphaMode: DXGI_ALPHA_MODE_IGNORE, ..Default::default()
            }, None, None)?;
            let _ = fabrica.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            if f.branco > 0.0 {
                // A mesma cor da foto: luz linear, com 1 valendo 80 nits.
                troca.cast::<IDXGISwapChain3>()?.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709)?;
            }
            let d2d: ID2D1Device = D2D1CreateDevice(&dxgi, None)?;
            let ctx = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            ctx.SetUnitMode(D2D1_UNIT_MODE_PIXELS);
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let fundo = ctx.CreateBitmapFromDxgiSurface(&f.textura.cast::<IDXGISurface>()?, Some(&propriedades(f.formato, D2D1_BITMAP_OPTIONS_NONE)))?;
            Ok((ctx, troca, fundo))
        })();
        match feita {
            Ok((ctx, troca, fundo)) => Ok(Self { hwnd, foto: i, ctx, troca, fundo, feito: None }),
            Err(e) => { let _ = DestroyWindow(hwnd); Err(e) }
        }
    }

    unsafe fn desenhar(&mut self, m: &Modelo, fotos: &[Foto], tinta: &Tinta) -> Result<()> {
        let nova = cena(m, self.foto);
        if self.feito.as_ref() == Some(&nova) {
            return Ok(());
        }
        let alvo: IDXGISurface = self.troca.GetBuffer(0)?;
        let f = &fotos[self.foto];
        let formato = if f.branco > 0.0 { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_B8G8R8A8_UNORM };
        let alvo = self.ctx.CreateBitmapFromDxgiSurface(&alvo, Some(&propriedades(formato, D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)))?;
        self.ctx.SetTarget(&alvo);
        self.ctx.BeginDraw();
        let pintado = pintar(&self.ctx, &self.fundo, &nova, m.telas[self.foto], f.branco, tinta);
        self.ctx.EndDraw(None, None)?;
        self.ctx.SetTarget(None);
        pintado?;
        self.troca.Present(0, DXGI_PRESENT(0)).ok()?;
        self.feito = Some(nova);
        Ok(())
    }
}

fn propriedades(formato: DXGI_FORMAT, opcoes: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: formato, alphaMode: D2D1_ALPHA_MODE_IGNORE }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: opcoes, ..Default::default() }
}

/// Uma cor da tela comum. Numa tela em HDR, a mesma cor em luz linear, com o branco no do Windows.
fn cor(c: [f32; 3], a: f32, branco: f32) -> D2D1_COLOR_F {
    let c = if branco > 0.0 { c.map(|v| (if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }) / branco) } else { c };
    D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a }
}

fn rf(r: RECT, t: RECT) -> D2D_RECT_F {
    D2D_RECT_F { left: (r.left - t.left) as f32, top: (r.top - t.top) as f32, right: (r.right - t.left) as f32, bottom: (r.bottom - t.top) as f32 }
}

unsafe fn pintar(ctx: &ID2D1DeviceContext, fundo: &ID2D1Bitmap1, c: &Cena, tela: Tela, branco: f32, tinta: &Tinta) -> Result<()> {
    let (t, e) = (tela.r, tela.escala);
    let tudo = rf(t, t);
    let pincel = |cor_: [f32; 3], a: f32| ctx.CreateSolidColorBrush(&cor(cor_, a, branco), None);
    ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
    ctx.DrawBitmap(fundo, Some(&tudo), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
    ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
    let sombra = pincel([0.0; 3], 0.42)?;
    let (claro, verde) = (pincel([1.0; 3], 1.0)?, pincel([0.29, 0.86, 0.45], 1.0)?);
    match c.selecao.map(|s| rf(s, t)) {
        Some(s) => {
            // Em volta da escolha, sem encostar nela: dentro, os pontos são os da foto.
            for r in [D2D_RECT_F { bottom: s.top, ..tudo }, D2D_RECT_F { top: s.bottom, ..tudo },
                D2D_RECT_F { top: s.top, bottom: s.bottom, right: s.left, ..tudo }, D2D_RECT_F { top: s.top, bottom: s.bottom, left: s.right, ..tudo }] {
                if r.right > r.left && r.bottom > r.top { ctx.FillRectangle(&r, &sombra); }
            }
            let g = (1.5 * e).round().max(1.0);
            // Encostada na beira da tela, a linha vai para dentro, para continuar à vista.
            let b = D2D_RECT_F { left: (s.left - g / 2.0).max(g / 2.0), top: (s.top - g / 2.0).max(g / 2.0), right: (s.right + g / 2.0).min(tudo.right - g / 2.0), bottom: (s.bottom + g / 2.0).min(tudo.bottom - g / 2.0) };
            ctx.DrawRectangle(&b, &verde, g, None);
            if let Some((w, h)) = c.tamanho {
                let (lw, lh) = (112.0 * e, 26.0 * e);
                let y = if s.top > lh + 8.0 * e { s.top - lh - 6.0 * e } else { s.top + 6.0 * e };
                let x = s.left.min(tudo.right - lw - 6.0 * e).max(6.0 * e);
                let r = D2D_RECT_F { left: x, top: y, right: x + lw, bottom: y + lh };
                ctx.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 6.0 * e, radiusY: 6.0 * e }, &pincel([0.05; 3], 0.86)?);
                escrever(ctx, &format!("{w} × {h}"), &r, &tinta.letra(13.0 * e, DWRITE_FONT_WEIGHT_SEMI_BOLD)?, &claro);
            }
        }
        None => ctx.FillRectangle(&tudo, &sombra),
    }
    if let Some((x, y)) = c.mira {
        let (x, y) = ((x - t.left) as f32 + 0.5, (y - t.top) as f32 + 0.5);
        let (longe, preto) = (16.0 * e, pincel([0.0; 3], 0.7)?);
        for (p, g) in [(&preto, 3.0), (&claro, 1.0)] {
            ctx.DrawLine(D2D_POINT_2F { x: x - longe, y }, D2D_POINT_2F { x: x + longe, y }, p, g, None);
            ctx.DrawLine(D2D_POINT_2F { x, y: y - longe }, D2D_POINT_2F { x, y: y + longe }, p, g, None);
        }
    }
    if let Some((modo, salvar, em_cima)) = c.botoes {
        let rs = botoes(tela);
        let folga = 6.0 * e;
        let caixa = rf(modelo::envolve(rs.iter().copied()), t);
        let fundo = D2D_RECT_F { left: caixa.left - folga, top: caixa.top - folga, right: caixa.right + folga, bottom: caixa.bottom + folga };
        ctx.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fundo, radiusX: 12.0 * e, radiusY: 12.0 * e }, &pincel([0.07, 0.08, 0.075], 0.94)?);
        let letra = tinta.letra(14.0 * e, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let (aceso, tocado, escuro) = (&verde, pincel([1.0; 3], 0.12)?, pincel([0.03; 3], 1.0)?);
        for (i, r) in rs.iter().enumerate() {
            let r = rf(*r, t);
            let ligado = match modelo::botao(i) { modelo::Botao::Modo(m) => m == modo, modelo::Botao::Salvar => salvar, modelo::Botao::Sair => false };
            let borda = D2D1_ROUNDED_RECT { rect: r, radiusX: 8.0 * e, radiusY: 8.0 * e };
            if ligado { ctx.FillRoundedRectangle(&borda, aceso); } else if em_cima == Some(i) { ctx.FillRoundedRectangle(&borda, &tocado); }
            let texto = match i { 0 => "Retângulo", 1 => "Janela", 2 => "Tela", 3 if salvar => "Salvar em arquivo ✓", 3 => "Salvar em arquivo", _ => "✕" };
            escrever(ctx, texto, &r, &letra, if ligado { &escuro } else { &claro });
        }
        let dica = if input::tomado().ligado { "A escolhe  ·  LB RB muda o modo  ·  Y salva em arquivo  ·  B sai" } else { "Enter escolhe  ·  Tab muda o modo  ·  S salva em arquivo  ·  Esc sai" };
        let meio = (fundo.left + fundo.right) / 2.0;
        let r = D2D_RECT_F { left: meio - 270.0 * e, top: fundo.bottom + 6.0 * e, right: meio + 270.0 * e, bottom: fundo.bottom + 32.0 * e };
        ctx.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 8.0 * e, radiusY: 8.0 * e }, &pincel([0.07, 0.08, 0.075], 0.8)?);
        escrever(ctx, dica, &r, &tinta.letra(12.5 * e, DWRITE_FONT_WEIGHT_NORMAL)?, &claro);
    }
    Ok(())
}

unsafe fn escrever(ctx: &ID2D1DeviceContext, s: &str, r: &D2D_RECT_F, letra: &IDWriteTextFormat, cor: &ID2D1SolidColorBrush) {
    let s: Vec<u16> = s.encode_utf16().collect();
    let c: &ID2D1RenderTarget = ctx;
    c.DrawText(&s, letra, r, cor, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
}

#[cfg(test)]
#[path = "recorte_testes.rs"]
mod testes;
