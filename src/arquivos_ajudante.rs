//! O AJUDANTE DOS ARQUIVOS: um processo com os direitos comuns da pessoa, que conversa com a janela por dois
//! canos (a entrada e a saída dele). É nele que se mexe em arquivo, que as extensões dos outros programas
//! carregam e que o arrasto do Windows acontece. O Matrix é administrador, e nada disso pode ser aqui dentro:
//! uma extensão que trava ou cai leva só o ajudante, e o que ela fizer é com os direitos da pessoa.
//!
//! OS CANOS SÃO SÓ DOS DOIS. Não têm nome, então nenhum outro programa consegue entrar na conversa. O que
//! vem de lá é tratado como de fora: só caminhos e textos, e quem decide o destino é a janela.
//!
//! ELE SOME SOZINHO: a janela fechou a conversa (ou o Matrix caiu), o cano acaba e ele sai.
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{FromRawHandle, IntoRawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ARG: &str = "--arquivos-ajudante";
/// Um recado maior do que isto não é nosso.
const MAXIMO: usize = 64 << 20;

/// Um recado: a primeira parte diz o que é.
pub type Recado = Vec<OsString>;

/// Nomes do Windows podem não ser texto válido: vai em UTF-16 cru, com um zero no fim de cada parte.
pub fn embrulhar(r: &[OsString]) -> Vec<u8> {
    let corpo: Vec<u8> = r.iter().flat_map(|p| p.encode_wide().chain([0])).flat_map(u16::to_le_bytes).collect();
    [(corpo.len() as u32).to_le_bytes().to_vec(), corpo].concat()
}
pub fn ler(de: &mut impl Read) -> Option<Recado> {
    let mut n = [0; 4];
    de.read_exact(&mut n).ok()?;
    let n = u32::from_le_bytes(n) as usize;
    if n % 2 != 0 || n < 2 || n > MAXIMO {
        return None;
    }
    let mut b = vec![0; n];
    de.read_exact(&mut b).ok()?;
    let v: Vec<u16> = b.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    Some(v.strip_suffix(&[0])?.split(|c| *c == 0).map(OsString::from_wide).collect())
}
/// Um recado com estas partes.
#[macro_export]
macro_rules! recado {
    ($($p:expr),* $(,)?) => { vec![$(std::ffi::OsString::from($p)),*] };
}
pub fn numero(r: &Recado, i: usize) -> i32 {
    r.get(i).and_then(|p| p.to_str()).and_then(|s| s.parse().ok()).unwrap_or(0)
}
pub fn dito(r: &Recado, i: usize) -> String {
    r.get(i).map_or(String::new(), |p| p.to_string_lossy().into_owned())
}
/// Os caminhos a partir da parte `i`. Só os inteiros: um pela metade dependeria da pasta de quem lê.
pub fn caminhos(r: &Recado, i: usize) -> Vec<PathBuf> {
    r.iter().skip(i).map(PathBuf::from).filter(|p| p.is_absolute()).collect()
}

/* ---------------- do lado da janela ---------------- */

/// Os que estão vivos: uma janela deles na frente não fecha a dos arquivos.
static VIVOS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
fn vivos() -> std::sync::MutexGuard<'static, Vec<u32>> {
    VIVOS.lock().unwrap_or_else(|e| e.into_inner())
}
/// Esta janela é de um ajudante?
pub fn e_dele(h: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid != 0 && vivos().contains(&pid)
}
/// Uma pergunta do Windows, ou as Propriedades: por cima da janela dos arquivos, que fica por cima de tudo.
/// Só uma janela que é mesmo dele.
fn mostrar_a_dele(h: HWND) {
    if !cfg!(test) && e_dele(h) {
        unsafe {
            let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            let _ = SetForegroundWindow(h);
        }
    }
}

/// Para os testes: quantos há, a janela que um deles mostra, e derrubá-los como uma extensão ruim faria.
#[cfg(test)]
pub fn quantos_vivos() -> usize {
    vivos().len()
}
#[cfg(test)]
pub fn janela_de_um() -> Option<HWND> {
    unsafe extern "system" fn cada(h: HWND, v: LPARAM) -> BOOL {
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let e = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if e_dele(h) && IsWindowVisible(h).as_bool() && e & WS_EX_LAYERED.0 == 0 && r.right - r.left > 40 {
            *(v.0 as *mut isize) = h.0 as isize;
        }
        true.into()
    }
    let mut a = 0isize;
    let _ = unsafe { EnumWindows(Some(cada), LPARAM(&mut a as *mut _ as isize)) };
    (a != 0).then_some(HWND(a as *mut _))
}
#[cfg(test)]
pub fn derrubar_todos() {
    use windows::Win32::System::Threading::*;
    for p in vivos().clone() {
        unsafe {
            let h = crate::elevacao::Fecha(OpenProcess(PROCESS_TERMINATE, false, p).unwrap());
            TerminateProcess(h.0, 9).unwrap();
        }
    }
}

pub struct Ajudante {
    processo: crate::elevacao::Fecha,
    pub pid: u32,
    /// Uma thread escreve: com um ajudante travado e o cano cheio, quem esperaria é a tela.
    escreve: std::sync::mpsc::Sender<Recado>,
    /// Ele tem algo da pessoa aberto (as Propriedades, uma cópia): não se derruba.
    solto: AtomicBool,
}
unsafe impl Send for Ajudante {}
unsafe impl Sync for Ajudante {}

impl Ajudante {
    /// Abre um e passa a ouvi-lo, numa thread. O `None` diz que ele saiu.
    pub fn de(exe: &Path, servico: &str, mut ouvir: impl FnMut(Option<Recado>) + Send + 'static) -> Option<Arc<Ajudante>> {
        let args = [OsString::from(ARG), servico.into()];
        let pasta = exe.parent()?;
        let (entra, saida, processo) = if crate::elevacao::elevado() {
            let (le, escreve) = cano()?;
            let (volta, manda) = cano()?;
            let p = crate::elevacao::abrir_comum_com(exe, &args, pasta, Some([le.0, manda.0]))?;
            let arquivo = |f: crate::elevacao::Fecha| unsafe {
                let h = f.0;
                std::mem::forget(f);
                std::fs::File::from_raw_handle(h.0)
            };
            (arquivo(escreve), arquivo(volta), crate::elevacao::Fecha(p))
        } else {
            use std::process::{Command, Stdio};
            let mut c = Command::new(exe).args(&args).current_dir(pasta).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
            let (e, s) = (c.stdin.take()?, c.stdout.take()?);
            unsafe {
                let arquivo = |h| std::fs::File::from_raw_handle(h);
                (arquivo(e.into_raw_handle()), arquivo(s.into_raw_handle()), crate::elevacao::Fecha(HANDLE(c.into_raw_handle())))
            }
        };
        let pid = unsafe { windows::Win32::System::Threading::GetProcessId(processo.0) };
        vivos().push(pid);
        let (escreve, manda) = std::sync::mpsc::channel::<Recado>();
        let a = Arc::new(Ajudante { processo, pid, escreve, solto: AtomicBool::new(false) });
        let escritor = std::thread::Builder::new().name("matrix-ajudante-diz".into()).spawn(move || {
            let mut entra = entra;
            // Sem mais ninguém para falar com ele, o cano fecha aqui.
            while let Ok(r) = manda.recv() {
                if entra.write_all(&embrulhar(&r)).is_err() {
                    break;
                }
            }
        });
        let feito = std::thread::Builder::new().name("matrix-ajudante".into()).spawn(move || {
            let mut saida = std::io::BufReader::new(saida);
            while let Some(r) = ler(&mut saida) {
                if r[0] == "janela" {
                    mostrar_a_dele(HWND(dito(&r, 1).parse::<isize>().unwrap_or(0) as *mut _));
                }
                ouvir(Some(r));
            }
            vivos().retain(|p| *p != pid);
            ouvir(None);
        });
        if feito.is_err() || escritor.is_err() {
            vivos().retain(|p| *p != pid);
            return None;
        }
        Some(a)
    }
    pub fn dizer(&self, r: Recado) -> bool {
        self.escreve.send(r).is_ok()
    }
    /// Daqui em diante ele acaba quando quiser.
    pub fn soltar(&self) {
        self.solto.store(true, Ordering::Release);
    }
    /// Espera ele sair e diz com que resposta.
    pub fn esperar(&self) -> Option<u32> {
        use windows::Win32::System::Threading::*;
        unsafe {
            WaitForSingleObject(self.processo.0, INFINITE);
            let mut c = 0;
            GetExitCodeProcess(self.processo.0, &mut c).ok()?;
            Some(c)
        }
    }
}
impl Drop for Ajudante {
    fn drop(&mut self) {
        // Uma extensão travada não lê o cano: esperar que ela saia por bem a deixaria para sempre.
        if !self.solto.load(Ordering::Acquire) {
            unsafe {
                let _ = windows::Win32::System::Threading::TerminateProcess(self.processo.0, 9);
            }
        }
    }
}

/// A próxima janela pode vir para a frente: a de um ajudante, ou a do programa que ele abrir. Só vale pedido
/// por quem tem a frente.
pub fn deixar_na_frente() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Um ajudante para a tela: abrir o processo leva dezenas de milissegundos, e quem espera é outra thread. O que
/// se diz antes de ele nascer chega a ele em ordem. Largado o último destes, ele acaba.
#[derive(Clone)]
pub struct Distante(std::sync::mpsc::Sender<Option<Recado>>);
impl Distante {
    pub fn novo(servico: &'static str, ouvir: impl Fn(Option<Recado>) + Send + Sync + 'static) -> Distante {
        let (manda, chega) = std::sync::mpsc::channel();
        let ouvir = Arc::new(ouvir);
        let _ = std::thread::Builder::new().name("matrix-ajudante-abre".into()).spawn(move || {
            let dele = ouvir.clone();
            let Some(a) = quem().and_then(|e| Ajudante::de(&e, servico, move |r| dele(r))) else { return ouvir(None) };
            while let Ok(r) = chega.recv() {
                match r {
                    Some(r) => drop(a.dizer(r)),
                    None => a.soltar(),
                }
            }
        });
        Distante(manda)
    }
    pub fn dizer(&self, r: Recado) {
        let _ = self.0.send(Some(r));
    }
    /// Ele tem algo da pessoa: largado, acaba por si em vez de ser derrubado.
    pub fn soltar(&self) {
        let _ = self.0.send(None);
    }
}

/// Quem se abre como ajudante: o próprio Matrix. Nos testes, o de MATRIX_EXE.
pub fn quem() -> Option<PathBuf> {
    if cfg!(test) {
        return std::env::var_os("MATRIX_EXE").map(PathBuf::from);
    }
    std::env::current_exe().ok()
}

/// As duas pontas de um cano, que o outro processo pode herdar.
fn cano() -> Option<(crate::elevacao::Fecha, crate::elevacao::Fecha)> {
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    let s = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
    let (mut le, mut escreve) = (HANDLE::default(), HANDLE::default());
    unsafe { windows::Win32::System::Pipes::CreatePipe(&mut le, &mut escreve, Some(&s), 0).ok()? };
    Some((crate::elevacao::Fecha(le), crate::elevacao::Fecha(escreve)))
}

/* ---------------- do lado dele ---------------- */

/// Fala com a janela. Com ela fechada, ninguém ouve, e não faz falta.
pub fn dizer(r: Recado) -> bool {
    let mut s = std::io::stdout().lock();
    s.write_all(&embrulhar(&r)).and_then(|()| s.flush()).is_ok()
}

/// O que chega da janela, entregue à thread principal deste processo como mensagem.
pub const CHEGOU: u32 = WM_APP + 0x71;
static RECEBIDOS: Mutex<Vec<Option<Recado>>> = Mutex::new(Vec::new());
pub fn recebidos() -> Vec<Option<Recado>> {
    std::mem::take(&mut *RECEBIDOS.lock().unwrap_or_else(|e| e.into_inner()))
}
/// Lê o cano numa thread. `na_hora` vê cada recado já, mesmo com a principal ocupada (`None`: a janela
/// fechou); `janela` recebe
/// `CHEGOU`: uma mensagem de janela, porque as da thread se perdem nos laços do Windows (o do arrasto).
pub fn ouvir(janela: HWND, na_hora: impl Fn(Option<&Recado>) + Send + 'static) {
    let janela = janela.0 as isize;
    std::thread::spawn(move || {
        let mut e = std::io::stdin().lock();
        loop {
            let r = ler(&mut e);
            na_hora(r.as_ref());
            let fim = r.is_none();
            if janela != 0 {
                RECEBIDOS.lock().unwrap_or_else(|e| e.into_inner()).push(r);
                unsafe {
                    let _ = PostMessageW(HWND(janela as *mut _), CHEGOU, WPARAM(0), LPARAM(0));
                }
            }
            if fim {
                return;
            }
        }
    });
}

/// Quem ainda trabalha neste processo segura isto (o Windows chama de "a referência do Explorer").
#[windows::core::implement(windows::Win32::System::Com::IAgileObject)]
struct Segura;
impl windows::Win32::System::Com::IAgileObject_Impl for Segura_Impl {}

/// O que ainda usa este processo: uma extensão no meio do trabalho, uma janela aberta.
pub struct Uso(windows::core::IUnknown);
impl Uso {
    pub unsafe fn novo() -> Uso {
        let s: windows::core::IUnknown = Segura.into();
        windows::Win32::UI::Shell::SHSetInstanceExplorer(&s);
        Uso(s)
    }
    pub unsafe fn ha(&self) -> bool {
        use windows::core::Interface;
        let v = self.0.vtable();
        (v.AddRef)(self.0.as_raw());
        // O nosso é um; mais do que isso, alguém pediu para o processo esperar.
        (v.Release)(self.0.as_raw()) > 1 || !janelas_a_vista().is_empty()
    }
    /// Até ninguém mais usar por dois segundos: uma janela pode demorar a nascer.
    pub unsafe fn esperar(&self) {
        let mut parado = std::time::Instant::now();
        let mut m = MSG::default();
        while parado.elapsed() < std::time::Duration::from_secs(2) {
            MsgWaitForMultipleObjects(None, false, 500, QS_ALLINPUT);
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            if self.ha() {
                parado = std::time::Instant::now();
            }
        }
    }
}

/// Uma janela deste processo, sem moldura e sem aparecer.
pub unsafe fn janela(ex: WINDOW_EX_STYLE, f: WNDPROC, classe: windows::core::PCWSTR) -> windows::core::Result<HWND> {
    let eu = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
    RegisterClassW(&WNDCLASSW { lpfnWndProc: f, hInstance: eu.into(), lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
    CreateWindowExW(ex | WS_EX_TOOLWINDOW, classe, windows::core::w!("Matrix"), WS_POPUP, 0, 0, 0, 0, None, None, eu, None)
}

/// As janelas deste processo que a pessoa vê.
pub fn janelas_a_vista() -> Vec<isize> {
    unsafe extern "system" fn cada(h: HWND, v: LPARAM) -> BOOL {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let e = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if pid == std::process::id() && IsWindowVisible(h).as_bool() && e & WS_EX_LAYERED.0 == 0 {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            if r.right - r.left > 40 && r.bottom - r.top > 40 {
                (*(v.0 as *mut Vec<isize>)).push(h.0 as isize);
            }
        }
        true.into()
    }
    let mut v = Vec::new();
    unsafe {
        let area = windows::Win32::System::StationsAndDesktops::GetThreadDesktop(PRINCIPAL.load(Ordering::Acquire)).unwrap_or_default();
        let _ = windows::Win32::System::StationsAndDesktops::EnumDesktopWindows(area, Some(cada), LPARAM(&mut v as *mut _ as isize));
    }
    v
}
static PRINCIPAL: AtomicU32 = AtomicU32::new(0);

/// Conta à janela quando uma pergunta do Windows (ou as Propriedades) aparece e quando ela some: a dos
/// arquivos fica por cima de tudo, e a pergunta nasceria escondida atrás dela. É o Windows que avisa: um
/// ajudante com as Propriedades abertas não gasta nada.
pub fn vigiar_janelas() {
    use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
    static ERA: AtomicIsize = AtomicIsize::new(0);
    unsafe extern "system" fn mudou(_: HWINEVENTHOOK, _: u32, _: HWND, objeto: i32, _: i32, _: u32, _: u32) {
        if objeto == OBJID_WINDOW.0 {
            let agora = janelas_a_vista().first().copied().unwrap_or(0);
            if ERA.swap(agora, Ordering::AcqRel) != agora {
                dizer(recado!["janela", agora.to_string()]);
            }
        }
    }
    std::thread::spawn(|| unsafe {
        // De nascer (0x8000) a sumir (0x8003), só as deste processo.
        SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE, None, Some(mudou), std::process::id(), 0, WINEVENT_OUTOFCONTEXT);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
}

/// O processo do ajudante, do começo ao fim. A resposta é o código de saída.
pub fn processo(servico: &OsStr) -> i32 {
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::HiDpi::*;
    // Com poderes demais, não.
    if crate::elevacao::elevado() {
        return 3;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // A fila de mensagens tem de existir antes do primeiro aviso.
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
        PRINCIPAL.store(GetCurrentThreadId(), Ordering::Release);
        if OleInitialize(None).is_err() {
            return 2;
        }
        match servico.to_str() {
            Some("fazer") => crate::arquivos_acoes::servir(),
            Some("menu") => crate::arquivos_menu::servir(),
            Some("arrasto") => crate::arquivos_arrasto::servir(),
            _ => 2,
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn o_recado_volta_igual() {
        let torto = OsString::from_wide(&[b'a' as u16, 0xD800, b'b' as u16]);
        let v = vec![recado!["um", "", torto.clone(), r"C:\ç"], recado!["só"], recado!["", ""]];
        let b: Vec<u8> = v.iter().flat_map(|r| embrulhar(r)).collect();
        let mut de = &b[..];
        for r in &v {
            assert_eq!(ler(&mut de).as_ref(), Some(r));
        }
        assert!(ler(&mut de).is_none());
        // Cortado, torto ou grande demais: não é nosso.
        assert!([&b[..7], &[3, 0, 0, 0, 1, 1, 1], &[0xff; 9], &[2, 0, 0, 0, 65, 0]].iter().all(|b| ler(&mut &b[..]).is_none()));
        assert_eq!(caminhos(&recado!["x", r"C:\a", "b.txt", r"\\pc\c\d", r"..\e"], 1), [PathBuf::from(r"C:\a"), r"\\pc\c\d".into()]);
        assert_eq!((numero(&recado!["x", "-7"], 1), numero(&recado!["x"], 1)), (-7, 0));
    }
}
