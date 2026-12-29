//! ABERTO PELO LOGIN DO WINDOWS: quanto cada passo levou, contado da entrada na sessão.
//!
//! POR QUE UM ARQUIVO À PARTE: o `abertura.txt` conta do nascimento do painel e é sobrescrito a
//! cada abertura. Ao ligar o PC, a maior parte da espera está antes disso (o Agendador, o
//! supervisor), e só o boot de verdade mostra: com vinte tarefas nascendo juntas, nenhuma bancada
//! dá o mesmo número. O supervisor anota os passos dele, passa ao painel pelo ambiente, e o painel
//! grava tudo de uma vez no primeiro quadro.
//!
//! A PRIMEIRA COISA NA TELA É O MATRIX. O Windows segura a tela de entrada ("Bem-vindo") até alguém
//! avisar que a área de trabalho está pronta (`ShellDesktopSwitchEvent`). Quem avisa é o Explorer,
//! depois de se montar; quem toma o lugar dele avisa do mesmo jeito. O painel avisa assim que
//! entregou o primeiro quadro, e a troca já cai nele. Se o Explorer avisar antes, a cortina preta do
//! supervisor (`Cortina`) está por cima da área de trabalho, e sai quando o painel aparece. A barra
//! de tarefas nasce depois, no topo: até o Matrix a prender, ele fica por cima dela (`subir`).
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::OnceLock;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetStockObject, UpdateWindow, BLACK_BRUSH, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::*;

/// Diz ao painel que quem o abriu foi o login.
pub const ARG: &str = "--do-login";
/// Os passos do supervisor: `nome=instante;nome=instante`.
pub const PASSOS: &str = "MATRIX_LOGIN_PASSOS";
const ARQUIVO: &str = "abertura-do-login.txt";
/// Quantos logins ficam guardados.
const GUARDA: usize = 10;
const SEPARA: &str = "=== login ===";
/// Por quanto tempo os outros programas do login ainda estão abrindo.
const OUTROS_ABRINDO_S: u64 = 60;
/// O aviso que o Windows espera para sair da tela de entrada. A bancada usa outro nome.
const TROCA: &str = "ShellDesktopSwitchEvent";
const TROCA_DE_TESTE: &str = "MATRIX_LOGIN_TROCA";
/// Sem o painel, a cortina não fica: a pessoa precisa da área de trabalho.
const CORTINA_MS: u32 = 10_000;
/// O Explorer já montou a barra, e o Matrix já a prendeu.
const TOPO_MS: u32 = 20_000;

fn junta(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

/// Agora, em centenas de nanossegundos (o relógio dos processos e das sessões do Windows).
pub fn agora() -> u64 {
    junta(unsafe { GetSystemTimePreciseAsFileTime() })
}

/// Quando este processo nasceu.
pub fn nasci() -> u64 {
    let (mut c, mut e, mut k, mut u) = Default::default();
    match unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) } {
        Ok(()) => junta(c),
        Err(_) => agora(),
    }
}

/* O DISCO NO LOGIN. No primeiro minuto da sessão, o Agendador do Windows põe tudo o que ele abre (e o que
 * esses programas abrem) na prioridade de disco mais baixa, seja qual for a da tarefa. Medido no rastro do
 * Windows de dois logins: cada pedaço do executável esperava até 0,9 s, e o carregador do painel levou de 8
 * a 10 s só nisso. O supervisor volta ao NORMAL (nunca acima) e o painel herda. No primeiro quadro o painel
 * devolve: dali em diante são listas, capas e índices, dezenas de vezes mais leituras, e elas seguem dando a
 * vez aos outros programas do login, como sempre. Processador e memória a tarefa não baixa. */
const DISCO: u32 = 33; // ProcessIoPriority
const MEMORIA: u32 = 39; // ProcessPagePriority: aqui só se anota
const DISCO_NORMAL: u32 = 2;
/// A prioridade de disco com que o supervisor nasceu, para o painel devolver.
const DISCO_DE_ANTES: &str = "MATRIX_LOGIN_DISCO";

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(processo: HANDLE, classe: u32, info: *mut u32, tamanho: u32, volta: *mut u32) -> i32;
    fn NtSetInformationProcess(processo: HANDLE, classe: u32, info: *const u32, tamanho: u32) -> i32;
}

fn prioridade(processo: HANDLE, classe: u32) -> Option<u32> {
    let mut v = 0;
    (unsafe { NtQueryInformationProcess(processo, classe, &mut v, 4, std::ptr::null_mut()) } >= 0).then_some(v)
}

fn por_disco(processo: HANDLE, v: u32) -> bool {
    v <= DISCO_NORMAL && unsafe { NtSetInformationProcess(processo, DISCO, &v, 4) } >= 0
}

/// Volta ao normal quem nasceu abaixo dele, e diz em qual estava. `None`: já estava, ou o Windows não deixou
/// (e o Matrix abre como sempre abriu).
fn subir_disco(processo: HANDLE) -> Option<u32> {
    let antes = prioridade(processo, DISCO).filter(|v| *v < DISCO_NORMAL)?;
    por_disco(processo, DISCO_NORMAL).then_some(antes)
}

/// Cede o disco até `ate`, e então volta ao normal, que é o que o Windows também faz depois do login.
fn ceder_disco(processo: HANDLE, antes: u32, ate: std::time::Duration) {
    if antes < DISCO_NORMAL && por_disco(processo, antes) {
        std::thread::sleep(ate);
        por_disco(processo, DISCO_NORMAL);
    }
}

/// O supervisor, antes de ler qualquer coisa: o que os outros passos do login contam dele.
pub struct Disco {
    antes: Option<u32>,
    nasceu: String,
}

impl Disco {
    pub fn no_normal() -> Self {
        let eu = unsafe { GetCurrentProcess() };
        let diz = |c| prioridade(eu, c).map_or("?".into(), |v| v.to_string());
        let (disco, memoria) = (diz(DISCO), diz(MEMORIA));
        let antes = subir_disco(eu);
        Self { antes, nasceu: format!("prioridade de disco: nasceu em {disco}, ficou em {} (normal é 2), memória em {memoria}", diz(DISCO)) }
    }
    /// Aberto escondido, ninguém está esperando a tela: ele segue dando a vez.
    pub fn devolver(&mut self) {
        if let Some(v) = self.antes.take() {
            por_disco(unsafe { GetCurrentProcess() }, v);
        }
    }
    /// Para o relatório do login.
    pub fn nasceu(&self) -> &str {
        &self.nasceu
    }
    /// Para o painel que vai nascer.
    pub fn contar(&self, comando: &mut std::process::Command) {
        if let Some(v) = self.antes {
            comando.env(DISCO_DE_ANTES, v.to_string());
        }
    }
}

/// Quando a pessoa entrou nesta sessão.
fn entrada() -> Option<u64> {
    unsafe {
        let (mut p, mut n) = (windows::core::PWSTR::null(), 0u32);
        WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfo, &mut p, &mut n).ok()?;
        if p.is_null() {
            return None;
        }
        let quando = (n as usize >= std::mem::size_of::<WTSINFOW>()).then(|| (*(p.0 as *const WTSINFOW)).LogonTime);
        WTSFreeMemory(p.0 as _);
        quando.filter(|q| *q > 0).map(|q| q as u64)
    }
}

pub fn escrever(passos: &[(&str, u64)]) -> String {
    passos.iter().map(|(n, t)| format!("{n}={t}")).collect::<Vec<_>>().join(";")
}

fn ler(texto: &str) -> Vec<(String, u64)> {
    texto.split(';').filter_map(|p| { let (n, t) = p.split_once('=')?; Some((n.to_string(), t.parse().ok()?)) }).collect()
}

/// Um login, contado da entrada: cada passo, e o que ele somou ao anterior.
fn relato(entrada: u64, passos: &[(String, u64)], abertura: &str) -> String {
    use std::fmt::Write as _;
    let mut s = format!("{SEPARA}\nversão {}\n", env!("CARGO_PKG_VERSION"));
    let mut antes = entrada;
    for (nome, t) in passos {
        let ms = |de: u64| (*t as i64 - de as i64) as f64 / 10_000.0;
        let _ = writeln!(s, "  {:8.1}  +{:7.1}  {nome}", ms(entrada), ms(antes));
        antes = *t;
    }
    s + abertura + "\n"
}

/// O novo no fim, e só os últimos `GUARDA`.
fn somar(antes: &str, novo: &str) -> String {
    let velhos: Vec<&str> = antes.split(SEPARA).skip(1).collect();
    let mut s: String = velhos[velhos.len().saturating_sub(GUARDA - 1)..].iter().map(|v| format!("{SEPARA}{v}")).collect();
    s.push_str(novo);
    s
}

static QUANDO: OnceLock<std::time::Instant> = OnceLock::new();

/// O painel foi aberto pelo login, à vista.
pub fn comecou() {
    let _ = QUANDO.set(std::time::Instant::now());
}

/// O login acabou de acontecer, e os outros programas que abrem com ele ainda estão chegando.
pub fn outros_abrindo() -> bool {
    QUANDO.get().is_some_and(|q| q.elapsed().as_secs() < OUTROS_ABRINDO_S)
}

/// O painel já está desenhado: o Windows pode sair da tela de entrada.
fn trocar() -> bool {
    let nome = std::env::var(TROCA_DE_TESTE).unwrap_or_else(|_| TROCA.into());
    unsafe {
        let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(nome)) else { return false };
        let foi = SetEvent(e).is_ok();
        let _ = CloseHandle(e);
        foi
    }
}

/// O preto por cima da área de trabalho, do começo do supervisor ao primeiro quadro do painel.
pub struct Cortina(isize);

impl Cortina {
    /// Não espera ficar pronta: o supervisor segue.
    pub fn nova() -> Option<Self> {
        let (manda, recebe) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = unsafe { cobrir(|h| manda.send(h.0 as isize).is_ok()) };
        });
        recebe.recv_timeout(std::time::Duration::from_millis(500)).ok().map(Self)
    }
}

impl Drop for Cortina {
    fn drop(&mut self) {
        let _ = unsafe { PostMessageW(HWND(self.0 as _), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

unsafe fn cobrir(pronta: impl FnOnce(HWND) -> bool) -> windows::core::Result<()> {
    const CLASSE: PCWSTR = w!("Matrix.Login.Cortina");
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let instancia = GetModuleHandleW(None)?;
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(cortina), hInstance: instancia.into(), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), lpszClassName: CLASSE, ..Default::default() });
    let m = |i| GetSystemMetrics(i);
    let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASSE, None, WS_POPUP, m(SM_XVIRTUALSCREEN), m(SM_YVIRTUALSCREEN), m(SM_CXVIRTUALSCREEN), m(SM_CYVIRTUALSCREEN), None, None, instancia, None)?;
    SetTimer(h, 1, CORTINA_MS, None);
    let _ = ShowWindow(h, SW_SHOWNA);
    let _ = UpdateWindow(h);
    // Quem pediu já desistiu de esperar: ninguém mais a fecharia.
    if !pronta(h) {
        return DestroyWindow(h);
    }
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        DispatchMessageW(&msg);
    }
    Ok(())
}

unsafe extern "system" fn cortina(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_TIMER | WM_CLOSE => drop(DestroyWindow(h)),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

static NO_TOPO: AtomicIsize = AtomicIsize::new(0);
static VIGIA: AtomicU32 = AtomicU32::new(0);

/// Pedido, e não ordem (`SWP_ASYNCWINDOWPOS`): a ordem direta espera a thread da janela sair do
/// quadro em que está. Medido no vídeo integrado, em 4K: 41 a 47 ms contra 0,3 a 40.
unsafe fn por_cima(h: isize) {
    let _ = SetWindowPos(HWND(h as _), HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
}

/// As janelas do Explorer que aparecem enquanto ele se monta.
fn do_explorer(classe: &str) -> bool {
    classe.starts_with("Shell_") || matches!(classe, "Progman" | "WorkerW")
}

unsafe extern "system" fn nasceu(_: HWINEVENTHOOK, _: u32, janela: HWND, objeto: i32, _: i32, _: u32, _: u32) {
    let h = NO_TOPO.load(Ordering::Acquire);
    if objeto != 0 || h == 0 || janela.0.is_null() {
        return;
    }
    let mut c = [0u16; 32];
    let n = GetClassNameW(janela, &mut c).max(0) as usize;
    if do_explorer(&String::from_utf16_lossy(&c[..n])) {
        por_cima(h);
    }
}

/// A janela do painel fica acima de tudo enquanto o Explorer se monta: a cada janela dele que
/// aparece, ela volta para cima. Acaba com `descer`, ou sozinha em `TOPO_MS`.
pub fn subir(painel: HWND) {
    if QUANDO.get().is_none() {
        return;
    }
    let h = painel.0 as isize;
    NO_TOPO.store(h, Ordering::Release);
    std::thread::spawn(move || unsafe {
        VIGIA.store(GetCurrentThreadId(), Ordering::Release);
        // Fora do processo e só com o laço de mensagens desta thread: nada nosso entra no Explorer.
        let gancho = SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, None, Some(nasceu), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        por_cima(h);
        SetTimer(None, 0, TOPO_MS, None);
        let mut msg = MSG::default();
        while NO_TOPO.load(Ordering::Acquire) != 0 && GetMessageW(&mut msg, None, 0, 0).0 > 0 && msg.message != WM_TIMER {
            DispatchMessageW(&msg);
        }
        let _ = UnhookWinEvent(gancho);
        descer();
    });
}

pub fn no_topo() -> bool {
    NO_TOPO.load(Ordering::Acquire) != 0
}

/// A pessoa saiu, um jogo vai abrir ou o Explorer já terminou: a ordem das janelas volta a ser a de sempre.
pub fn descer() {
    let h = NO_TOPO.swap(0, Ordering::AcqRel);
    if h != 0 {
        unsafe {
            let _ = SetWindowPos(HWND(h as _), HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            let _ = PostThreadMessageW(VIGIA.load(Ordering::Acquire), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}

/// No primeiro quadro: o Windows é avisado, a prioridade volta ao normal e o login fica escrito, numa thread à parte.
pub fn primeiro_quadro(pasta: std::path::PathBuf, abertura: String) {
    if QUANDO.get().is_none() {
        return;
    }
    let quadro = agora();
    let trocou = trocar();
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
    }
    if let Some(antes) = std::env::var(DISCO_DE_ANTES).ok().and_then(|v| v.parse().ok()) {
        let falta = std::time::Duration::from_secs(OUTROS_ABRINDO_S).saturating_sub(QUANDO.get().map(|q| q.elapsed()).unwrap_or_default());
        std::thread::spawn(move || ceder_disco(unsafe { GetCurrentProcess() }, antes, falta));
    }
    std::thread::spawn(move || {
        let Some(entrada) = entrada() else { return };
        let mut passos = ler(&std::env::var(PASSOS).unwrap_or_default());
        passos.push(("painel nasceu".into(), nasci()));
        passos.push(("primeiro quadro na tela".into(), quadro));
        if !trocou {
            passos.push(("o aviso da troca não existia".into(), quadro));
        }
        let arquivo = pasta.join(ARQUIVO);
        let antes = std::fs::read_to_string(&arquivo).unwrap_or_default();
        let _ = std::fs::write(&arquivo, somar(&antes, &relato(entrada, &passos, &abertura)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_passos_vao_e_voltam_pelo_ambiente() {
        let t = escrever(&[("supervisor nasceu", 10), ("painel pedido", 25)]);
        assert_eq!(ler(&t), [("supervisor nasceu".to_string(), 10), ("painel pedido".to_string(), 25)]);
        assert!(ler("").is_empty() && ler("sem valor;x=y").is_empty());
    }

    #[test]
    fn o_relato_conta_da_entrada() {
        let r = relato(1_000_000, &[("a".into(), 1_300_000), ("b".into(), 2_000_000)], "=== abertura ===");
        assert!(r.contains("30.0  +   30.0  a") && r.contains("100.0  +   70.0  b"), "{r}");
    }

    #[test]
    fn so_os_ultimos_logins_ficam() {
        let mut s = String::new();
        for i in 0..25 {
            s = somar(&s, &format!("{SEPARA}\nlogin {i}\n"));
        }
        assert_eq!(s.matches(SEPARA).count(), GUARDA);
        assert!(s.contains("login 24") && s.contains("login 15") && !s.contains("login 14\n"));
    }

    #[test]
    fn so_as_janelas_do_explorer_fazem_o_painel_subir() {
        for c in ["Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Progman", "WorkerW"] {
            assert!(do_explorer(c), "{c}");
        }
        for c in ["Chrome_WidgetWin_1", "vitrine", "#32770", ""] {
            assert!(!do_explorer(c), "{c}");
        }
    }

    /// Um processo parado, só para mexer na prioridade dele: a da bateria não muda.
    struct Parado(std::process::Child);
    impl Parado {
        fn novo() -> Self {
            use std::os::windows::process::CommandExt;
            Self(std::process::Command::new("cmd.exe").args(["/c", "set /p x="]).creation_flags(0x0800_0000)
                .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap())
        }
        fn h(&self) -> HANDLE {
            use std::os::windows::io::AsRawHandle;
            HANDLE(self.0.as_raw_handle())
        }
    }
    impl Drop for Parado {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn o_disco_volta_ao_normal_e_nunca_passa_dele() {
        let p = Parado::novo();
        for baixa in [0, 1] {
            assert!(por_disco(p.h(), baixa));
            assert_eq!(subir_disco(p.h()), Some(baixa));
            assert_eq!(prioridade(p.h(), DISCO), Some(DISCO_NORMAL));
        }
        // Já no normal: nada a fazer, e nada a devolver.
        assert_eq!(subir_disco(p.h()), None);
        assert!(!por_disco(p.h(), 3), "acima do normal, não");
        assert_eq!(prioridade(p.h(), DISCO), Some(DISCO_NORMAL));
    }

    #[test]
    fn o_disco_cede_e_volta_sozinho() {
        let p = Parado::novo();
        let h = p.h().0 as usize;
        let t = std::thread::spawn(move || ceder_disco(HANDLE(h as _), 0, std::time::Duration::from_millis(400)));
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert_eq!(prioridade(p.h(), DISCO), Some(0));
        t.join().unwrap();
        assert_eq!(prioridade(p.h(), DISCO), Some(DISCO_NORMAL));
        // Um valor sem sentido no ambiente não mexe em nada.
        ceder_disco(p.h(), 7, std::time::Duration::ZERO);
        assert_eq!(prioridade(p.h(), DISCO), Some(DISCO_NORMAL));
    }

    #[test]
    fn sem_poder_mexer_no_disco_a_abertura_segue() {
        let ninguem = HANDLE(0x7ffc as _);
        assert_eq!(subir_disco(ninguem), None);
        ceder_disco(ninguem, 0, std::time::Duration::from_secs(3600)); // não dorme: não conseguiu ceder
    }

    #[test]
    fn a_entrada_na_sessao_ja_passou() {
        assert!(entrada().is_none_or(|e| e <= agora()));
    }
}
