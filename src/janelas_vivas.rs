//! AS JANELAS ABERTAS, SEMPRE PRONTAS: um retrato que a barra só lê.
//!
//! Listar as janelas, reler os fixados e perguntar de quem é cada uma custa milissegundos, e
//! quem pagava era o laço que desenha a tela e responde ao controle. Aqui isso mora numa thread
//! própria, que também ouve os avisos do Windows: a janela que abre, fecha, muda de tela, de
//! nome ou vem para a frente refaz o retrato na hora, e o laço só é acordado se algo mudou.
//!
//! OS AVISOS SÃO DELA, e não do laço: o Windows avisa de cada menu e dica que qualquer programa
//! mostra, e cada um acordava o desenho à toa. Sem barra nem troca de aplicativo à vista, os
//! ganchos saem e ela dorme.
//!
//! OS FIXADOS são relidos quando a pasta ou o registro mudam, e não de tempos em tempos.
use crate::alternar::Janela;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, INFINITE};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Um app fixado na barra do Windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fixado {
    pub atalho: PathBuf,
    /// Em minúsculas; vazio no app da Loja, que não aponta para arquivo nenhum.
    pub exe: String,
    pub nome: String,
    /// O nome do app para o Windows, quando o atalho o traz.
    pub aumid: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Retrato {
    /// Da mais recente para a mais antiga, com a tela de cada uma.
    pub janelas: Vec<Janela>,
    /// As que são um pedido de administrador esperando.
    pub admin: HashSet<usize>,
    pub fixados: Arc<Vec<Fixado>>,
    /// As da troca de aplicativo (também as que não vão à barra), só com ela aberta.
    pub troca: Option<Vec<Janela>>,
}

/// Quem está usando o retrato.
#[derive(Clone, Copy)]
pub enum Dono {
    Barra = 1,
    Troca = 2,
}

/// A garantia, para o que o Windows não avisa: a mesma de sempre, agora fora do desenho.
const GARANTIA: Duration = Duration::from_millis(200);
/// Uma rajada de avisos vira uma leitura só a cada tanto.
const RAJADA: Duration = Duration::from_millis(4);
/// Fixar um app mexe na pasta e no registro mais de uma vez.
const ASSENTAR: Duration = Duration::from_millis(150);

static ATUAL: Mutex<Option<Arc<Retrato>>> = Mutex::new(None);
static FIXADOS: Mutex<Option<Arc<Vec<Fixado>>>> = Mutex::new(None);
/// Os `Dono` de agora.
static DONOS: AtomicU8 = AtomicU8::new(0);
/// A barra do console está em uso nesta máquina: vale aquecer os ícones dela.
static COM_BARRA: AtomicBool = AtomicBool::new(false);
/// Novidade para o laço: outra janela na frente, ou um retrato novo.
static MUDOU: AtomicBool = AtomicBool::new(false);
/// Alguém de fora pediu uma leitura.
static PEDIDO: AtomicBool = AtomicBool::new(false);

struct Sinal(HANDLE);
unsafe impl Send for Sinal {}
unsafe impl Sync for Sinal {}
static ACORDA: OnceLock<Option<Sinal>> = OnceLock::new();

fn dono(quem: Dono) -> bool {
    DONOS.load(Ordering::Acquire) & quem as u8 != 0
}
fn ligado() -> bool {
    DONOS.load(Ordering::Acquire) != 0
}

/// Haverá barra: ligada cedo, a thread aquece os fixados e os ícones antes de ela aparecer.
pub fn preparar() {
    if !COM_BARRA.swap(true, Ordering::AcqRel) {
        nascer();
    }
}

/// A thread, uma vez só.
fn nascer() {
    ACORDA.get_or_init(|| {
        let sinal = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        let cru = sinal.0 as usize;
        std::thread::Builder::new().name("matrix-janelas".into()).spawn(move || unsafe { vigiar(HANDLE(cru as *mut _)) }).ok()?;
        Some(Sinal(sinal))
    });
}

fn acordar_a_thread() {
    if let Some(Some(s)) = ACORDA.get() {
        unsafe {
            let _ = SetEvent(s.0);
        }
    }
}

/// Quem usa o retrato aparece e some. Sem ninguém, ele é esquecido: envelheceria.
pub fn ligar(quem: Dono, sim: bool) {
    let bit = quem as u8;
    let antes = if sim { DONOS.fetch_or(bit, Ordering::AcqRel) } else { DONOS.fetch_and(!bit, Ordering::AcqRel) };
    if (antes & bit != 0) == sim {
        return;
    }
    if sim {
        nascer();
        PEDIDO.store(true, Ordering::Release);
    }
    let mut atual = ATUAL.lock().unwrap_or_else(|e| e.into_inner());
    match quem {
        // O retrato da troca sozinha não tem os fixados.
        Dono::Barra if sim => *atual = None,
        Dono::Troca if !sim && antes & !bit != 0 => {
            if let Some(r) = atual.as_deref().filter(|r| r.troca.is_some()) {
                let novo = Retrato { troca: None, ..r.clone() };
                *atual = Some(Arc::new(novo));
            }
        }
        _ if !sim && antes & !bit == 0 => *atual = None,
        _ => {}
    }
    drop(atual);
    acordar_a_thread();
}

/// Refazer já (o aviso de shell que chega à barra: um título novo, um programa que pisca).
pub fn reler() {
    PEDIDO.store(true, Ordering::Release);
    acordar_a_thread();
}

/// O laço deve olhar a barra já, mesmo com o retrato igual.
pub fn avisar() {
    MUDOU.store(true, Ordering::Release);
    crate::wake::notify();
}

/// Mudou alguma coisa desde a última pergunta?
pub fn mudou() -> bool {
    MUDOU.swap(false, Ordering::AcqRel)
}

/// O retrato de agora. O primeiro, antes de a thread responder, é lido aqui mesmo.
pub fn retrato() -> Arc<Retrato> {
    if let Some(r) = ATUAL.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return r;
    }
    let r = Arc::new(unsafe { ler(fixados(false), false) });
    if ligado() {
        *ATUAL.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.clone());
    }
    r
}

/// O retrato com a lista da troca de aplicativo, quando a thread já o fez: nunca lê nada aqui.
pub fn retrato_da_troca() -> Option<Arc<Retrato>> {
    ATUAL.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|r| r.troca.is_some())
}

fn fixados(de_novo: bool) -> Arc<Vec<Fixado>> {
    if let Some(f) = FIXADOS.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|_| !de_novo) {
        return f;
    }
    let f = Arc::new(crate::barra_console::ler_fixados());
    *FIXADOS.lock().unwrap_or_else(|e| e.into_inner()) = Some(f.clone());
    crate::abrir_direto::preparar(f.iter().map(|f| f.atalho.to_string_lossy().into_owned()));
    f
}

unsafe fn ler(fixados: Arc<Vec<Fixado>>, troca: bool) -> Retrato {
    let todas = crate::alternar::listar_as_duas();
    let troca = troca.then(|| todas.iter().map(|j| j.0.clone()).collect());
    let janelas: Vec<Janela> = todas.into_iter().filter(|j| j.1).map(|j| j.0).collect();
    let admin = janelas.iter().map(|j| j.hwnd).filter(|h| crate::alternar::pedido_de_admin(HWND(*h as *mut _))).collect();
    Retrato { janelas, admin, fixados, troca }
}

thread_local! {
    static SUJO: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "system" fn evento(_: HWINEVENTHOOK, qual: u32, h: HWND, objeto: i32, filho: i32, _: u32, _: u32) {
    // Só janelas de verdade, as de primeiro nível (um menu ou botão mostrado também avisa).
    if h.0.is_null() || objeto != OBJID_WINDOW.0 || filho != 0 || GetAncestor(h, GA_ROOT) != h {
        return;
    }
    if qual == EVENT_OBJECT_SHOW {
        crate::vizinho_smooth::apareceu(h);
    }
    if qual == EVENT_SYSTEM_FOREGROUND {
        // O destaque muda já, sem esperar a lista.
        avisar();
    }
    SUJO.set(true);
}

unsafe fn ganchos(g: &mut Vec<HWINEVENTHOOK>, ligar: bool) {
    if ligar && g.is_empty() {
        // Encoberta e descoberta: o app da Loja e a troca de área de trabalho não avisam de outro jeito.
        for (a, b) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            let h = SetWinEventHook(a, b, None, Some(evento), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
            if !h.is_invalid() {
                g.push(h);
            }
        }
    } else if !ligar {
        for h in g.drain(..) {
            let _ = UnhookWinEvent(h);
        }
    }
}

/// O que avisa que os fixados mudaram: a pasta dos atalhos e a chave da ordem deles.
struct Vigia {
    pasta: Option<HANDLE>,
    chave: Option<(HKEY, HANDLE)>,
}

impl Vigia {
    unsafe fn nova() -> Self {
        let pasta = crate::barra_console::pasta_fixados().and_then(|p| {
            use std::os::windows::ffi::OsStrExt;
            let largo: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
            FindFirstChangeNotificationW(PCWSTR(largo.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE).ok()
        });
        let mut k = HKEY::default();
        let abriu = RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband"), 0, KEY_NOTIFY, &mut k).is_ok();
        let chave = abriu.then(|| CreateEventW(None, false, false, None).ok()).flatten().map(|e| (k, e));
        let v = Vigia { pasta, chave };
        v.armar_chave();
        v
    }
    unsafe fn armar_chave(&self) {
        if let Some((k, e)) = self.chave {
            let _ = RegNotifyChangeKeyValue(k, false, REG_NOTIFY_CHANGE_LAST_SET, e, true);
        }
    }
    fn completa(&self) -> bool {
        self.pasta.is_some() && self.chave.is_some()
    }
}

unsafe fn vigiar(acorda: HANDLE) {
    crate::covers::init_com();
    let vigia = Vigia::nova();
    let mut alcas = vec![acorda];
    let pasta = vigia.pasta.map(|h| { alcas.push(h); alcas.len() as u32 - 1 });
    let chave = vigia.chave.map(|c| { alcas.push(c.1); alcas.len() as u32 - 1 });
    let mut g = Vec::new();
    let mut lido = Instant::now() - GARANTIA;
    // Aquecer sem disputar a abertura do Matrix.
    let mut aquecer = Some(Instant::now() + Duration::from_secs(5));
    let mut frio = false;
    let mut reler_em: Option<Instant> = None;
    let mut relidos = Instant::now();
    loop {
        let ligado = ligado();
        ganchos(&mut g, ligado);
        let agora = Instant::now();
        let mut prazo = ligado.then(|| lido + if SUJO.get() { RAJADA } else { GARANTIA });
        for t in [aquecer, reler_em].into_iter().flatten() {
            prazo = Some(prazo.map_or(t, |p: Instant| p.min(t)));
        }
        let ms = if prazo.is_none() { INFINITE } else { crate::wake::timeout_ms(agora, prazo) };
        let quem = MsgWaitForMultipleObjectsEx(Some(&alcas), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE).0;
        if quem == WAIT_FAILED.0 {
            std::thread::sleep(GARANTIA);
        }
        if pasta == Some(quem) {
            let _ = FindNextChangeNotification(alcas[quem as usize]);
            reler_em = Some(Instant::now() + ASSENTAR);
        }
        if chave == Some(quem) {
            vigia.armar_chave();
            reler_em = Some(Instant::now() + ASSENTAR);
        }
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
        let agora = Instant::now();
        if aquecer.is_some_and(|t| agora >= t) && !COM_BARRA.load(Ordering::Acquire) {
            // Ela só acordou pela troca de aplicativo.
            (aquecer, frio) = (None, true);
        }
        if aquecer.is_some_and(|t| agora >= t) || ((aquecer.is_some() || frio) && dono(Dono::Barra)) {
            (aquecer, frio) = (None, false);
            let f = fixados(false);
            crate::barra_console::aquecer_icones(&f);
            // De quem é cada janela fica guardado, e a prévia acha o compositor pronto.
            drop(crate::alternar::listar_barra());
            crate::smooth::miniaturas::warm();
        }
        // Sem quem avise, de tempos em tempos.
        if !vigia.completa() && dono(Dono::Barra) && relidos.elapsed() > Duration::from_secs(10) {
            reler_em = Some(agora);
        }
        if reler_em.is_some_and(|t| agora >= t) {
            reler_em = None;
            relidos = agora;
            fixados(true);
            SUJO.set(true);
        }
        if PEDIDO.swap(false, Ordering::AcqRel) {
            SUJO.set(true);
        }
        if !self::ligado() {
            SUJO.set(false);
            continue;
        }
        let espera = if SUJO.get() { RAJADA } else { GARANTIA };
        if lido.elapsed() < espera {
            continue;
        }
        SUJO.set(false);
        lido = Instant::now();
        let (barra, troca) = (dono(Dono::Barra), dono(Dono::Troca));
        let novo = ler(if barra { fixados(false) } else { Default::default() }, troca);
        let mut atual = ATUAL.lock().unwrap_or_else(|e| e.into_inner());
        // Desligou no meio da leitura: não ressuscita um retrato que vai envelhecer.
        // Nem outro dono, que quer outra coisa: o pedido dele já está na fila.
        if self::ligado() && (barra, troca) == (dono(Dono::Barra), dono(Dono::Troca)) && atual.as_deref() != Some(&novo) {
            *atual = Some(Arc::new(novo));
            drop(atual);
            avisar();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Desligado, ele é esquecido; ligado de novo, vem um novo.
    #[test]
    fn o_retrato_nao_envelhece() {
        ligar(Dono::Barra, true);
        let r = retrato();
        assert!(!r.janelas.iter().any(|j| j.titulo.is_empty()));
        // A troca abre com a barra à vista: a lista dela chega, e sai com ela.
        ligar(Dono::Troca, true);
        let ate = Instant::now() + Duration::from_secs(5);
        while retrato_da_troca().is_none() {
            assert!(Instant::now() < ate, "a lista da troca não chegou");
            std::thread::sleep(Duration::from_millis(1));
        }
        ligar(Dono::Troca, false);
        assert!(retrato_da_troca().is_none() && ligado());
        ligar(Dono::Barra, false);
        assert!(ATUAL.lock().unwrap().is_none());
        assert!(!Arc::ptr_eq(&r, &retrato()));
        // Sozinha, ela também liga a thread, sem ler os fixados.
        ligar(Dono::Troca, true);
        let ate = Instant::now() + Duration::from_secs(5);
        let r = loop {
            if let Some(r) = retrato_da_troca() { break r; }
            assert!(Instant::now() < ate, "a lista da troca não chegou sem a barra");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(r.fixados.is_empty());
        ligar(Dono::Troca, false);
        assert!(retrato_da_troca().is_none());
    }
}
