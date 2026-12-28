//! A MÃO NAS JANELAS: ouve do Windows quando uma janela começa e acaba de ser arrastada, e quando uma nasce.
//!
//! ARRASTANDO (mouse ou cursor do controle): levou a janela para o alto da tela, a paleta de arranjos
//! desce (`arranjo_vidro`); soltou num pedaço dela, a janela vai para o lugar. Nos cantos, nos lados e no alto da
//! tela, encaixa também: o encaixe do Windows fica desligado enquanto o Matrix está aberto (`DoWindows`).
//!
//! ESTICANDO uma janela que o Matrix encaixou, as vizinhas acompanham a divisa (`arranjo::acompanhar`).
//!
//! NASCENDO: com mais de uma tela, o app vem para a tela em que a pessoa estava (`nasce_aqui`).
//!
//! NUMA THREAD PRÓPRIA, que dorme. Os avisos são do `SetWinEventHook`; o cursor só é olhado enquanto há uma
//! janela na mão, e o gancho das janelas que nascem só existe com "o app nasce na tela em que você está" ligado. Nada aqui segura o
//! arrasto: quem move a janela é o Windows, e a gente só olha.
use crate::arranjo::{self, Alvo, Paleta};
use crate::nasce_aqui::{self, Nova, Rastro};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;

/// O que a pessoa ligou nas Configurações.
static ARRANJOS: AtomicBool = AtomicBool::new(false);
static NASCER: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
static TELAS: AtomicU32 = AtomicU32::new(0);
const MUDOU: u32 = WM_APP + 41;
const PERGUNTE: u32 = WM_APP + 42;
const PEGUE: u32 = WM_APP + 43;
const LARGUE: u32 = WM_APP + 44;
/// A janela posta, a tela, o arranjo e o pedaço dela (Win+setas).
static PERGUNTA: std::sync::Mutex<Option<(isize, isize, arranjo::Arranjo, usize)>> = std::sync::Mutex::new(None);

/// De quanto em quanto o cursor é olhado com uma janela na mão: uma volta de uma tela de 144 Hz.
const OLHADA: Duration = Duration::from_millis(7);
/// De quanto em quanto se anota em que tela o cursor está, com duas ou mais.
const PASSO: Duration = Duration::from_millis(400);
/// As janelas de vidro ficam prontas por um tempo: quem arrasta uma costuma arrastar outra.
const GUARDADA: Duration = Duration::from_secs(20);

/// Chamada pelo laço a cada volta: barata quando nada mudou. A thread só nasce no primeiro ligado.
pub fn acertar(arranjos: bool, nascer: bool) {
    let telas = unsafe { GetSystemMetrics(SM_CMONITORS) }.max(0) as u32;
    static PRIMEIRA: AtomicBool = AtomicBool::new(true);
    let mudou = ARRANJOS.swap(arranjos, Ordering::AcqRel) != arranjos;
    // Na primeira também: o Matrix de antes pode ter caído com ele desligado.
    if mudou || PRIMEIRA.swap(false, Ordering::AcqRel) {
        encaixe_do_windows(arranjos);
    }
    let mudou = NASCER.swap(nascer, Ordering::AcqRel) != nascer || mudou;
    let mudou = TELAS.swap(telas, Ordering::AcqRel) != telas || mudou;
    if !mudou {
        return;
    }
    match THREAD.load(Ordering::Acquire) {
        0 if arranjos || nascer => comecar(),
        0 => {}
        t => unsafe {
            let _ = PostThreadMessageW(t, MUDOU, WPARAM(0), LPARAM(0));
        },
    }
}

fn comecar() {
    // As setas e o laço podem pedir juntos: a segunda espera a primeira nascer.
    static UM: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _um = UM.lock().unwrap_or_else(|e| e.into_inner());
    if THREAD.load(Ordering::Acquire) != 0 {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if std::thread::Builder::new().name("matrix-arrasto".into()).spawn(move || unsafe { laco(tx) }).is_ok() {
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}

/// As setas do teclado puseram `janela` neste pedaço: os outros perguntam quem vai para eles.
pub fn perguntar(janela: isize, tela: isize, a: arranjo::Arranjo, zona: usize) {
    *PERGUNTA.lock().unwrap_or_else(|e| e.into_inner()) = Some((janela, tela, a, zona));
    comecar();
    let t = THREAD.load(Ordering::Acquire);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, PERGUNTE, WPARAM(0), LPARAM(0));
        }
    }
}

/// O Matrix mesmo começou a levar esta janela (`mao_livre`), e a soltou.
pub fn pegar(janela: isize) {
    if ARRANJOS.load(Ordering::Acquire) {
        comecar();
        dizer(PEGUE, janela);
    }
}
pub fn largar(janela: isize) {
    dizer(LARGUE, janela);
}
fn dizer(m: u32, janela: isize) {
    let t = THREAD.load(Ordering::Acquire);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, m, WPARAM(janela as usize), LPARAM(0));
        }
    }
}

unsafe fn oferecer(h: HWND, tela: isize, a: arranjo::Arranjo, zona: usize) {
    if let Some(t) = crate::encaixe::telas().iter().find(|t| t.alca == tela) {
        crate::arranjo_completar::oferecer(t, crate::encaixe::escala(t), a, zona, h, crate::barra_console::cores_do_vidro(crate::temas::no_xbox()));
    }
}

/// Uma janela na mão da pessoa.
struct Mao {
    h: HWND,
    antes: RECT,
    cursor: POINT,
    /// As janelas encaixadas da mesma tela, com o lugar de cada uma agora. A primeira é ela, se for uma.
    encaixadas: Vec<(isize, RECT)>,
    paleta: Option<(isize, RECT, f32, Paleta)>,
    mira: Option<(Alvo, RECT)>,
    /// A tela e o lugar, com o cursor numa beira.
    borda: Option<(isize, crate::encaixe::Lugar)>,
    /// Quem a leva é o Matrix, e não o Windows.
    nossa: bool,
    desde: Instant,
}

#[derive(Default)]
struct Estado {
    mao: Option<Mao>,
    tela: Option<crate::arranjo_vidro::Tela>,
    guardar_em: Option<Instant>,
    largar_em: Option<Instant>,
    rastro: Rastro,
    passo_em: Option<Instant>,
    vistas: HashSet<(usize, u32)>,
    /// As que apareceram ainda sem jeito de app (o título e o tamanho vêm depois), e as levadas, para conferir.
    esperando: Vec<Espera>,
    ganchos: [HWINEVENTHOOK; 2],
}

/// O ENCAIXE DO WINDOWS (arrastar até a beira) fica desligado enquanto o do Matrix vale: com os dois, cada um poria a
/// janela num lugar. É só desta sessão, nada é gravado no perfil: no próximo login ele volta sozinho. E num arquivo
/// fica como a pessoa o tinha, para o caso de o Matrix cair antes de devolver.
fn encaixe_do_windows(nosso: bool) {
    let anotado = crate::session_store::directory().join("encaixe-do-windows.txt");
    let ler = || unsafe {
        let mut v = BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETDOCKMOVING, 0, Some(&mut v as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        v.as_bool()
    };
    let por = |sim: bool| unsafe {
        let r = SystemParametersInfoW(SPI_SETDOCKMOVING, 0, Some(sim as usize as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        if r.is_err() || ler() != sim {
            eprintln!("arrasto: o encaixe do Windows não mudou para {sim}");
        }
    };
    if cfg!(test) {
        return;
    }
    if nosso {
        if !anotado.exists() {
            if !ler() || std::fs::write(&anotado, "1").is_err() {
                // Já estava desligado pela pessoa: não há o que devolver.
                return;
            }
        }
        por(false);
    } else if anotado.exists() {
        por(true);
        let _ = std::fs::remove_file(&anotado);
    }
}
/// O Matrix está fechando.
pub fn encerrar() {
    encaixe_do_windows(false);
}

struct Espera {
    h: HWND,
    do_mesmo: bool,
    ate: Instant,
    /// Já foi levada para esta tela: se o programa a puxar de volta logo em seguida, vai mais uma vez.
    levada: Option<isize>,
    olhar_em: Instant,
}

thread_local! {
    static AVISOS: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn evento(_: HWINEVENTHOOK, qual: u32, h: HWND, objeto: i32, filho: i32, _: u32, _: u32) {
    if h.0.is_null() || objeto != OBJID_WINDOW.0 || filho != 0 {
        return;
    }
    // Do Windows chega cada menu e dica: o que não é janela de programa para aqui.
    if qual == EVENT_OBJECT_SHOW && (GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD.0 != 0 || GetWindowLongW(h, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0) {
        return;
    }
    AVISOS.with(|a| a.borrow_mut().push((qual, h.0 as isize)));
}

unsafe fn laco(pronta: std::sync::mpsc::Sender<()>) {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let mut m = MSG::default();
    let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
    THREAD.store(GetCurrentThreadId(), Ordering::Release);
    let mut e = Estado::default();
    e.ligar();
    let _ = pronta.send(());
    loop {
        let agora = Instant::now();
        let espera = e.proxima(agora).map_or(u32::MAX, |t| t.saturating_duration_since(agora).as_millis() as u32);
        MsgWaitForMultipleObjectsEx(None, espera, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            match m.message {
                WM_QUIT => return,
                MUDOU if m.hwnd.0.is_null() => e.ligar(),
                PEGUE if m.hwnd.0.is_null() => {
                    e.pegou(HWND(m.wParam.0 as *mut _));
                    if let Some(x) = &mut e.mao {
                        x.nossa = true;
                    }
                }
                LARGUE if m.hwnd.0.is_null() => e.soltou(HWND(m.wParam.0 as *mut _)),
                PERGUNTE if m.hwnd.0.is_null() => {
                    let p = PERGUNTA.lock().unwrap_or_else(|e| e.into_inner()).take();
                    if let Some((h, tela, a, zona)) = p.filter(|_| e.mao.is_none()) {
                        oferecer(HWND(h as *mut _), tela, a, zona);
                    }
                }
                _ => {
                    DispatchMessageW(&m);
                }
            }
        }
        for (qual, h) in AVISOS.with(|a| std::mem::take(&mut *a.borrow_mut())) {
            let h = HWND(h as *mut _);
            match qual {
                EVENT_SYSTEM_MOVESIZESTART => e.pegou(h),
                EVENT_SYSTEM_MOVESIZEEND => e.soltou(h),
                _ => e.nasceu(h),
            }
        }
        e.volta(Instant::now());
    }
}

unsafe fn retangulo(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    GetWindowRect(h, &mut r).ok().map(|_| r)
}

unsafe fn cursor() -> POINT {
    let mut c = POINT::default();
    let _ = GetCursorPos(&mut c);
    c
}

fn hora() -> u64 {
    let t = unsafe { GetSystemTimeAsFileTime() };
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// Há quanto tempo ninguém mexe em nada, em `FILETIME`.
unsafe fn ultimo_toque(agora: u64) -> u64 {
    let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !GetLastInputInfo(&mut i).as_bool() {
        return 0;
    }
    agora.saturating_sub(GetTickCount().wrapping_sub(i.dwTime) as u64 * 10_000)
}

fn tamanho(r: RECT) -> (i32, i32) {
    (r.right - r.left, r.bottom - r.top)
}

/// A janela andou inteira, e não foi esticada? Esticar nunca mexe em duas beiras opostas, e o tamanho não
/// serve de prova: a maximizada encolhe na mão, e a que muda de tela muda de escala.
fn andou(antes: RECT, agora: RECT) -> bool {
    antes.left != agora.left && antes.right != agora.right || antes.top != agora.top && antes.bottom != agora.bottom
}

/// O cursor é o de esticar? Com "mostrar o conteúdo da janela ao arrastar" desligado no Windows, só um
/// contorno anda e a janela fica parada até ser solta: o desenho do cursor é o que diz o que é.
unsafe fn esticando() -> bool {
    let mut c = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
    GetCursorInfo(&mut c).is_ok() && [IDC_SIZEWE, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZENESW].into_iter().any(|q| LoadCursorW(None, q).is_ok_and(|q| q == c.hCursor))
}

impl Estado {
    /// Os ganchos de acordo com o que está ligado.
    unsafe fn ligar(&mut self) {
        let fora = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        // Com uma tela só também: a janela que nasce vai para onde a pessoa deixou a última (`lugar_dos_apps`).
        let quer = [ARRANJOS.load(Ordering::Acquire), NASCER.load(Ordering::Acquire)];
        let varias = TELAS.load(Ordering::Acquire) > 1;
        if self.passo_em.is_some() != (quer[1] && varias) {
            self.passo_em = (quer[1] && varias).then(Instant::now);
        }
        let quais = [(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND), (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW)];
        for i in 0..2 {
            let tem = !self.ganchos[i].is_invalid();
            if quer[i] && !tem {
                self.ganchos[i] = SetWinEventHook(quais[i].0, quais[i].1, None, Some(evento), 0, 0, fora);
                if i == 1 {
                    // As que já estavam abertas não são novas.
                    self.vistas = crate::alternar::listar(HWND::default()).iter().map(|j| (j.hwnd, crate::bridge_win::dono(HWND(j.hwnd as *mut _)))).collect();
                    self.rastro = Rastro::default();
                }
            } else if !quer[i] && tem {
                let _ = UnhookWinEvent(std::mem::take(&mut self.ganchos[i]));
                if i == 0 {
                    (self.mao, self.tela) = (None, None);
                    crate::arranjo_completar::fechar();
                } else {
                    self.esperando.clear();
                    self.vistas.clear();
                }
            }
        }
    }

    /// Quando acordar sem ninguém chamar; `None`: só com aviso.
    fn proxima(&self, agora: Instant) -> Option<Instant> {
        let mao = self.mao.as_ref().map(|_| agora + OLHADA);
        let escolha = crate::arranjo_completar::aberta().then_some(agora + Duration::from_millis(100));
        [mao, escolha, self.guardar_em, self.largar_em, self.passo_em, self.esperando.iter().map(|e| e.olhar_em).min()].into_iter().flatten().min()
    }

    unsafe fn volta(&mut self, agora: Instant) {
        if self.mao.is_some() {
            self.arrastando(agora);
        }
        crate::arranjo_completar::vigiar();
        if self.guardar_em.is_some_and(|t| agora >= t) {
            self.guardar_em = None;
            if let Some(t) = &mut self.tela {
                t.guardar();
            }
        }
        if self.largar_em.is_some_and(|t| agora >= t) {
            self.largar_em = None;
            self.tela = None;
            if let Some(g) = crate::barra_vidro::compositor() {
                g.trim();
            }
        }
        if self.passo_em.is_some_and(|t| agora >= t) {
            self.passo_em = Some(agora + PASSO);
            self.anotar();
        }
        self.conferir(agora);
    }

    /* ------------ na mão ------------ */

    unsafe fn pegou(&mut self, h: HWND) {
        let estilo = GetWindowLongW(h, GWL_STYLE) as u32;
        let Some(antes) = retangulo(h).filter(|_| GetAncestor(h, GA_ROOT) == h && estilo & WS_THICKFRAME.0 != 0) else { return };
        let telas = crate::encaixe::telas();
        let m = crate::monitors::of_window(h).0 as isize;
        let Some(t) = telas.iter().find(|t| t.alca == m) else { return };
        self.largar_em = None;
        crate::arranjo_completar::fechar();
        self.mao = Some(Mao { h, antes, cursor: cursor(), encaixadas: crate::encaixe::encaixadas(h, t), paleta: None, mira: None, borda: None, nossa: false, desde: Instant::now() });
    }

    unsafe fn arrastando(&mut self, agora: Instant) {
        let Some(m) = self.mao.as_mut() else { return };
        // O fim pode não ser avisado: a janela fechou na mão, ou o programa caiu.
        if agora.duration_since(m.desde) > Duration::from_millis(500) {
            m.desde = agora;
            let mut g = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            let dela = GetWindowThreadProcessId(m.h, None);
            if dela == 0 || !m.nossa && GetGUIThreadInfo(dela, &mut g).is_ok() && g.flags.0 & GUI_INMOVESIZE.0 == 0 {
                self.mao = None;
                return self.fechar(agora);
            }
        }
        let c = cursor();
        let folga = GetSystemMetrics(SM_CXDRAG).max(4) * 4;
        if (c.x - m.cursor.x).abs() < folga && (c.y - m.cursor.y).abs() < folga && self.tela.is_none() {
            return;
        }
        let telas = crate::encaixe::telas();
        let em_cima = windows::Win32::Graphics::Gdi::MonitorFromPoint(c, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST).0 as isize;
        let Some(t) = telas.iter().find(|t| t.alca == em_cima) else { return };
        if m.paleta.as_ref().map(|p| (p.0, p.1)) != Some((t.alca, t.livre)) {
            let k = crate::encaixe::escala(t);
            if let Some(v) = &mut self.tela {
                v.esconder();
            }
            m.paleta = Some((t.alca, t.livre, k, arranjo::paleta(t.livre, k)));
            (m.mira, m.borda) = (None, None);
        }
        let (_, livre, k, p) = m.paleta.as_ref().unwrap();
        let ja = self.tela.as_ref().is_some_and(|v| v.a_vista());
        let na_mao = retangulo(m.h).is_some_and(|r| if r == m.antes { !esticando() } else { andou(m.antes, r) });
        let paleta = na_mao && arranjo::a_vista(ja, c, p, *livre, *k);
        let alvo = arranjo::alvo_em(p, c).filter(|_| paleta);
        let borda = arranjo::na_borda(t.tudo, c, *k).filter(|_| na_mao && alvo.is_none());
        m.borda = borda.map(|l| (t.alca, l));
        if !paleta && borda.is_none() {
            m.mira = None;
            return self.fechar(agora);
        }
        let cores = crate::barra_console::cores_do_vidro(crate::temas::no_xbox());
        if !self.tela.as_ref().is_some_and(|v| v.serve(*livre, *k, &cores)) {
            self.tela = None;
            let Some(gfx) = crate::barra_vidro::compositor() else { return };
            match crate::arranjo_vidro::Tela::nova(&gfx, *livre, *k, p, cores) {
                Ok(v) => self.tela = Some(v),
                // Sem o vidro não há paleta: o arrasto segue como o do Windows.
                Err(e) => {
                    eprintln!("arranjos: a paleta não montou ({e})");
                    self.mao = None;
                    return;
                }
            }
        }
        m.mira = alvo.map(|a| (a, arranjo::zonas(*livre, a.arranjo)[a.zona]));
        let (mira, h, livre) = (m.mira, m.h, *livre);
        (self.guardar_em, self.largar_em) = (None, None);
        if let Some(v) = &mut self.tela {
            if paleta {
                v.mostrar();
                v.mirar(mira, h);
            } else {
                v.esconder();
            }
            v.marcar(borda.map(|l| crate::encaixe::retangulo(livre, l)), h);
        }
    }

    fn fechar(&mut self, agora: Instant) {
        if let Some(v) = self.tela.as_mut().filter(|v| v.a_vista() || v.marcando()) {
            v.esconder();
            v.marcar(None, HWND::default());
            self.guardar_em = Some(agora + Duration::from_millis(200));
        }
        if self.tela.is_some() && self.largar_em.is_none() {
            self.largar_em = Some(agora + GUARDADA);
        }
    }

    unsafe fn soltou(&mut self, h: HWND) {
        // O último passo do cursor pode ter sido depois da última olhada.
        if self.mao.as_ref().is_some_and(|m| m.h == h) {
            self.arrastando(Instant::now());
        }
        let m = self.mao.take();
        self.fechar(Instant::now());
        let Some(m) = m.filter(|m| m.h == h) else { return };
        let Some(depois) = retangulo(h) else { return };
        // Desistiu (Esc): o Windows a devolveu para onde estava.
        if depois == m.antes {
            return;
        }
        if let Some((alvo, lugar)) = m.mira {
            crate::saida_da_pessoa::arrumou(h.0 as usize);
            crate::encaixe::encaixar_em(h.0 as usize, lugar);
            // Os pedaços que sobraram perguntam quem vai para eles.
            if let Some((tela, _, k, _)) = m.paleta {
                if let Some(t) = crate::encaixe::telas().iter().find(|t| t.alca == tela) {
                    crate::arranjo_completar::oferecer(t, k, alvo.arranjo, alvo.zona, h, crate::barra_console::cores_do_vidro(crate::temas::no_xbox()));
                }
            }
            return;
        }
        if let Some((tela, lugar)) = m.borda {
            crate::saida_da_pessoa::arrumou(h.0 as usize);
            crate::encaixe::por_no_lugar(h.0 as usize, tela, lugar);
            return crate::encaixe::perguntar();
        }
        if !andou(m.antes, depois) && m.encaixadas.len() > 1 {
            crate::encaixe::acompanhar(m.encaixadas);
        }
    }

    /* ------------ as que nascem ------------ */

    unsafe fn anotar(&mut self) {
        let agora = hora();
        let tela = windows::Win32::Graphics::Gdi::MonitorFromPoint(cursor(), windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST).0 as isize;
        self.rastro.anotar(agora, tela, ultimo_toque(agora));
    }

    unsafe fn nasceu(&mut self, h: HWND) {
        if self.ganchos[1].is_invalid() || !GetWindow(h, GW_OWNER).unwrap_or_default().0.is_null() {
            return;
        }
        let pid = crate::bridge_win::dono(h);
        if pid == 0 || self.vistas.contains(&(h.0 as usize, pid)) {
            return;
        }
        if self.vistas.len() > 2000 {
            self.vistas.retain(|(h, _)| IsWindow(HWND(*h as *mut _)).as_bool());
        }
        self.vistas.insert((h.0 as usize, pid));
        let frente = GetForegroundWindow();
        // Ela mesma já na frente não diz de onde veio: então conta como chamada de fora.
        let do_mesmo = frente != h && !frente.0.is_null() && crate::bridge_win::dono(frente) == pid;
        let agora = Instant::now();
        self.esperando.push(Espera { h, do_mesmo, ate: agora + Duration::from_secs(4), levada: None, olhar_em: agora });
    }

    unsafe fn conferir(&mut self, agora: Instant) {
        if self.esperando.iter().all(|e| e.olhar_em > agora) {
            return;
        }
        self.anotar();
        // Quem cuida da TV de quem joga, e do app que o Matrix abriu, já escolheu a tela.
        let ocupada = crate::guarda_tv::armada() || crate::encaixe::destino_em_vigor();
        let rastro = &self.rastro;
        let na_mao = self.mao.as_ref().map(|m| m.h);
        self.esperando.retain_mut(|e| {
            if e.olhar_em > agora {
                return true;
            }
            if ocupada || agora > e.ate || !IsWindow(e.h).as_bool() || na_mao == Some(e.h) {
                return false;
            }
            let tela = crate::monitors::of_window(e.h).0 as isize;
            if let Some(para) = e.levada {
                if tela != para {
                    crate::encaixe::levar_para(e.h.0 as usize, para);
                }
                return false;
            }
            e.olhar_em = agora + Duration::from_millis(30);
            let pid = crate::bridge_win::dono(e.h);
            if !crate::alternar::e_de_app(e.h) || retangulo(e.h).is_none_or(|r| tamanho(r).0 < 64 || tamanho(r).1 < 64) {
                return true;
            }
            // Jogo tem a tela dele, escolhida nas Configurações.
            if crate::game_session::pid_pode_ser_jogo(pid) {
                return false;
            }
            let para = crate::bridge_win::nascido(pid).and_then(|nasceu| nasce_aqui::destino(Nova { tela, agora: hora(), nasceu, do_mesmo: e.do_mesmo }, rastro));
            // A que o programa abriu de dentro dele, ele mesmo põe no lugar.
            if !e.do_mesmo {
                crate::encaixe::renascer(e.h.0 as usize, para.unwrap_or(tela));
            }
            let Some(para) = para else { return false };
            crate::encaixe::levar_para(e.h.0 as usize, para);
            (e.levada, e.olhar_em) = (Some(para), agora + Duration::from_millis(400));
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    #[test]
    fn esticar_nao_e_andar() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let a = r(100, 100, 900, 700);
        assert!(!andou(a, a) && !andou(a, r(100, 100, 1200, 700)) && !andou(a, r(50, 60, 900, 700)) && !andou(a, r(100, 100, 1200, 800)));
        assert!(andou(a, r(300, 100, 1100, 700)) && andou(a, r(100, 0, 900, 600)));
        // A maximizada encolhe e a de outra escala cresce, e as duas andaram.
        assert!(andou(r(-8, -8, 1928, 1048), r(400, 5, 1200, 600)) && andou(a, r(2000, 80, 3600, 1280)));
    }

    unsafe fn mouse(x: i32, y: i32, flags: MOUSE_EVENT_FLAGS) {
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let abs = |v: i32, t: i32| ((v as i64 * 65536 + 32768) / t as i64) as i32;
        let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: abs(x, w), dy: abs(y, h), dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE, ..Default::default() } } };
        SendInput(&[i], std::mem::size_of::<INPUT>() as i32);
    }
    fn dorme(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    unsafe fn levar(de: (i32, i32), para: (i32, i32)) {
        for p in 1..=30 {
            mouse(de.0 + (para.0 - de.0) * p / 30, de.1 + (para.1 - de.1) * p / 30, MOUSE_EVENT_FLAGS(0));
            dorme(7);
        }
    }
    unsafe fn visto(h: HWND) -> RECT {
        let mut r = RECT::default();
        windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, 16).unwrap();
        r
    }

    /// Arrasta duas janelas de verdade com o mouse: `JANELAS` traz os títulos delas, separados por `|`.
    /// `SEGURAR` (ms): para no meio, com a paleta à vista, para uma foto.
    #[test]
    #[ignore = "mexe no mouse e em janelas da tela"]
    fn arrasto_de_verdade() {
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let v: Vec<HWND> = std::env::var("JANELAS").unwrap().split('|').map(|t| FindWindowW(None, &windows::core::HSTRING::from(t)).unwrap()).collect();
            let segurar: u64 = std::env::var("SEGURAR").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            acertar(true, false);
            let onde = cursor();
            let t = crate::encaixe::telas().into_iter().find(|t| t.alca == crate::monitors::of_window(v[0]).0 as isize).unwrap();
            let k = crate::encaixe::escala(&t);
            let p = arranjo::paleta(t.livre, k);
            let da = |a, z| p.alvos.iter().find(|x| x.arranjo == a && x.zona == z).map(|x| ((x.r.left + x.r.right) / 2, (x.r.top + x.r.bottom) / 2)).unwrap();
            let barra = |h: HWND| { let r = visto(h); ((r.left + r.right) / 2, r.top + (14. * k) as i32) };
            let nossa = || FindWindowW(windows::core::w!("matrix-arranjo"), windows::core::w!("Arranjos de janela")).unwrap_or_default();
            // Cada uma no seu pedaço: dois terços e um terço.
            for (i, h) in v.iter().enumerate() {
                let _ = SetForegroundWindow(*h);
                dorme(250);
                let (de, para) = (barra(*h), da(crate::arranjo::Arranjo::Principal, i));
                mouse(de.0, de.1, MOUSE_EVENT_FLAGS(0));
                dorme(80);
                mouse(de.0, de.1, MOUSEEVENTF_LEFTDOWN);
                dorme(80);
                levar(de, (para.0, p.tudo.bottom + (100. * k) as i32));
                assert!(!IsWindowVisible(nossa()).as_bool(), "a paleta desceu antes da hora");
                let t0 = Instant::now();
                mouse(para.0, para.1, MOUSE_EVENT_FLAGS(0));
                while !IsWindowVisible(nossa()).as_bool() && t0.elapsed() < Duration::from_secs(2) { dorme(1); }
                eprintln!("janela {i}: a paleta apareceu em {:.0} ms", t0.elapsed().as_secs_f32() * 1000.);
                levar((para.0 + 30, para.1), para);
                dorme(300 + segurar);
                let t0 = Instant::now();
                mouse(para.0, para.1, MOUSEEVENTF_LEFTUP);
                let quero = arranjo::zonas(t.livre, crate::arranjo::Arranjo::Principal)[i];
                while visto(*h) != quero && t0.elapsed() < Duration::from_secs(2) { dorme(1); }
                eprintln!("janela {i}: no lugar em {:.0} ms", t0.elapsed().as_secs_f32() * 1000.);
                assert_eq!(visto(*h), quero);
                dorme(400);
                assert!(!IsWindowVisible(nossa()).as_bool(), "a paleta ficou na tela");
            }
            // A divisa: a primeira encolhe, a segunda cresce junto.
            let (a, b) = (visto(v[0]), visto(v[1]));
            let _ = SetForegroundWindow(v[0]);
            dorme(250);
            let de = (a.right + 2, (a.top + a.bottom) / 2);
            let para = (de.0 - (300. * k) as i32, de.1);
            mouse(de.0, de.1, MOUSE_EVENT_FLAGS(0));
            dorme(80);
            mouse(de.0, de.1, MOUSEEVENTF_LEFTDOWN);
            dorme(80);
            levar(de, para);
            dorme(60);
            mouse(para.0, para.1, MOUSEEVENTF_LEFTUP);
            dorme(500);
            let (a2, b2) = (visto(v[0]), visto(v[1]));
            eprintln!("divisa: {} -> {}; vizinha {} -> {}", a.right, a2.right, b.left, b2.left);
            assert!(a2.right < a.right - 50 && a2.right == b2.left && b2.right == b.right, "{a2:?} {b2:?}");
            // Esc no meio: a janela volta para onde estava.
            let (de, para) = (barra(v[1]), da(crate::arranjo::Arranjo::Grade, 0));
            let _ = SetForegroundWindow(v[1]);
            dorme(250);
            mouse(de.0, de.1, MOUSE_EVENT_FLAGS(0));
            dorme(60);
            mouse(de.0, de.1, MOUSEEVENTF_LEFTDOWN);
            dorme(60);
            levar(de, para);
            dorme(150);
            for f in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
                SendInput(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, dwFlags: f, ..Default::default() } } }], std::mem::size_of::<INPUT>() as i32);
            }
            dorme(100);
            mouse(para.0, para.1, MOUSEEVENTF_LEFTUP);
            dorme(500);
            assert_eq!(visto(v[1]), b2, "o Esc não desistiu");
            let _ = SetCursorPos(onde.x, onde.y);
        }
    }
}
