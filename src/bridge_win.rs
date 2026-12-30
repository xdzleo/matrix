//! Window identity and the same security boundary for UIA and SendInput.
#![allow(dead_code)]
use crate::bridge_model::Target;
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Security::*,
        System::{StationsAndDesktops::*, Threading::*},
        UI::WindowsAndMessaging::*,
    },
};

struct Owned(HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn hwnd(t: &Target) -> HWND {
    HWND(t.hwnd as usize as *mut _)
}
/// A moldura do Windows (`ApplicationFrameHost.exe`) em volta de um aplicativo da Loja.
pub const MOLDURA: &str = "ApplicationFrameWindow";

/// O processo de quem é a janela. A de um aplicativo da Loja (o Cuphead do Xbox) é da moldura do
/// Windows, e o aplicativo é a janela dentro dela: pela moldura, a sessão nunca via o jogo, dava a
/// abertura por falha aos 15 s e o fechava com ele na tela.
///
/// Atrás de outra janela, o Windows suspende o aplicativo e tira a janela dele de dentro da moldura.
/// Ela continua sendo dele enquanto ele viver: senão, abrir o menu por cima encerraria a sessão.
pub unsafe fn dono(window: HWND) -> u32 {
    static DE_QUEM: std::sync::Mutex<Vec<(usize, u32, u64)>> = std::sync::Mutex::new(Vec::new());
    let mut pid = 0;
    GetWindowThreadProcessId(window, Some(&mut pid));
    let mut class = [0u16; 64];
    let n = GetClassNameW(window, &mut class).max(0) as usize;
    if String::from_utf16_lossy(&class[..n]) != MOLDURA { return pid; }
    let mut app = 0;
    if let Ok(dentro) = FindWindowExW(window, None, w!("Windows.UI.Core.CoreWindow"), None) {
        GetWindowThreadProcessId(dentro, Some(&mut app));
    }
    let esta = window.0 as usize;
    let mut vistas = DE_QUEM.lock().unwrap_or_else(|e| e.into_inner());
    if app != 0 {
        if !vistas.iter().any(|v| v.0 == esta && v.1 == app) {
            vistas.retain(|v| v.0 != esta && IsWindow(HWND(v.0 as *mut _)).as_bool());
            if let Some(nasceu) = nascido(app) { vistas.push((esta, app, nasceu)); }
        }
        return app;
    }
    match vistas.iter().find(|v| v.0 == esta) {
        Some(v) if nascido(v.1) == Some(v.2) => v.1,
        _ => pid,
    }
}

/// Quando o processo nasceu, se ele ainda vive: o número sozinho o Windows dá a outro depois.
pub(crate) unsafe fn nascido(pid: u32) -> Option<u64> {
    let p = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).ok()?);
    if WaitForSingleObject(p.0, 0) != WAIT_TIMEOUT { return None; }
    let (mut born, mut exit, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    GetProcessTimes(p.0, &mut born, &mut exit, &mut kernel, &mut user).ok()?;
    Some((born.dwHighDateTime as u64) << 32 | born.dwLowDateTime as u64)
}

/// O jogo da Loja fechou em tela cheia e a frente ficou com uma janela sem tamanho do Explorer.
/// Acontece no Windows 11 26300 mesmo sem o Matrix aberto.
pub unsafe fn frente_presa(frente: HWND) -> bool {
    let mut class = [0u16; 64];
    let n = GetClassNameW(frente, &mut class).max(0) as usize;
    String::from_utf16_lossy(&class[..n]) == "ApplicationManager_ImmersiveShellWindow"
}

/// Com a frente presa, o Windows recusa todo pedido por ela, até o de um atalho registrado (medido):
/// o Matrix ficava à vista, parado e sem controle, até alguém clicar nele. Só um clique a solta.
///
/// O clique é numa janela nossa de 3 por 3, posta debaixo do ponteiro só para isso: ele não anda, e
/// nada mais é clicado. Com outra janela por cima dela, não há clique.
pub unsafe fn soltar_a_frente(hwnd: HWND) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }
    let classe = w!("MatrixSoltaFrente");
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: classe, ..Default::default() });
    let mut ponto = POINT::default();
    if GetCursorPos(&mut ponto).is_err() { return false; }
    let Ok(janela) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, classe, w!(""), WS_POPUP, ponto.x - 1, ponto.y - 1, 3, 3, None, None, None, None) else { return false };
    let _ = SetLayeredWindowAttributes(janela, COLORREF(0), 1, LWA_ALPHA);
    let _ = SetWindowPos(janela, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    if WindowFromPoint(ponto) == janela {
        let botao = [MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP]
            .map(|dwFlags| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags, ..Default::default() } } });
        SendInput(&botao, std::mem::size_of::<INPUT>() as i32);
        // Quem ativa a janela é a leitura do clique, nesta thread.
        let ate = std::time::Instant::now() + std::time::Duration::from_millis(120);
        let mut m = MSG::default();
        while GetForegroundWindow() != janela && std::time::Instant::now() < ate {
            while PeekMessageW(&mut m, janela, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    let _ = SetForegroundWindow(hwnd);
    let _ = DestroyWindow(janela);
    GetForegroundWindow() == hwnd
}

/// A janela é a moldura de um aplicativo da Loja?
pub unsafe fn e_moldura(h: HWND) -> bool {
    let mut classe = [0u16; 64];
    let n = GetClassNameW(h, &mut classe).max(0) as usize;
    String::from_utf16_lossy(&classe[..n]) == MOLDURA
}

/* O JOGO DA LOJA EM TELA CHEIA NÃO LARGA A FRENTE. O Windows o põe numa camada acima das janelas comuns, a
 * "sempre no topo" inclusive, e recusa todo pedido de frente (o direto, o do atalho e a troca). O menu rápido
 * abria atrás do jogo e parecia que o botão não fazia nada (medido no Cuphead do Xbox, 30/12/2026).
 *
 * Recolhida a moldura, a frente vem em uns 10 ms, e quem volta ao jogo a traz de novo (`devolver_da_loja`).
 * Enquanto isso o Windows suspende o aplicativo: ele continua de onde estava. */
/// Se é um deles que está na frente, na tela de `para`, recolhe e espera a frente ficar livre.
pub unsafe fn recolher_da_loja(para: HWND) -> bool {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let frente = GetAncestor(GetForegroundWindow(), GA_ROOT);
    if frente.0.is_null() || frente == para || !e_moldura(frente) {
        return false;
    }
    let tela = MonitorFromWindow(frente, MONITOR_DEFAULTTONEAREST);
    let (mut r, mut info) = (RECT::default(), MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() });
    if tela != MonitorFromWindow(para, MONITOR_DEFAULTTONEAREST) || GetWindowRect(frente, &mut r).is_err() || !GetMonitorInfoW(tela, &mut info).as_bool() || info.rcMonitor != r {
        return false;
    }
    let _ = ShowWindowAsync(frente, SW_MINIMIZE);
    let ate = std::time::Instant::now() + std::time::Duration::from_millis(120);
    while GetAncestor(GetForegroundWindow(), GA_ROOT) == frente {
        if std::time::Instant::now() >= ate { return false; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    true
}

/// A moldura recolhida (o Windows a deixa encoberta) só volta pela troca de janela: restaurar e pedir a frente
/// não a mostram.
pub unsafe fn devolver_da_loja(jogo: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    let mut encoberta = 0u32;
    let _ = DwmGetWindowAttribute(jogo, DWMWA_CLOAKED, &mut encoberta as *mut _ as *mut _, 4);
    if encoberta == 0 || !e_moldura(jogo) { return false; }
    SwitchToThisWindow(jogo, true);
    true
}

/// Como o `EnumWindows`, mais as molduras que ele não conta: a de um aplicativo da Loja em tela cheia
/// fica de fora da lista dele (medido no Cuphead do Xbox), e só o `FindWindowExW` a acha.
pub unsafe fn cada_janela(cada: unsafe extern "system" fn(HWND, LPARAM) -> BOOL, dado: LPARAM) {
    unsafe extern "system" fn junta(h: HWND, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HWND>)).push(h);
        BOOL(1)
    }
    let mut todas: Vec<HWND> = Vec::with_capacity(512);
    let _ = EnumWindows(Some(junta), LPARAM(&mut todas as *mut _ as isize));
    let mut atual = HWND::default();
    // O limite é para o caso de a ordem das janelas mudar no meio e a volta não acabar.
    for _ in 0..256 {
        let Ok(h) = FindWindowExW(None, atual, w!("ApplicationFrameWindow"), None) else { break };
        if h.0.is_null() { break; }
        if !todas.contains(&h) { todas.push(h); }
        atual = h;
    }
    for h in todas { if !cada(h, dado).as_bool() { break; } }
}

pub unsafe fn target(window: HWND) -> Option<Target> {
    if !IsWindow(window).as_bool() {
        return None;
    }
    // Providers may activate/focus a child HWND. Identity is always the top-level
    // window; a focused button must not be classified as a new application.
    let window = GetAncestor(window, GA_ROOT);
    if window.0.is_null() {
        return None;
    }
    let pid = dono(window);
    let process = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
    let (mut born, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    GetProcessTimes(process.0, &mut born, &mut exit, &mut kernel, &mut user).ok()?;
    let mut path = [0u16; 32768];
    let mut n = path.len() as u32;
    QueryFullProcessImageNameW(
        process.0,
        PROCESS_NAME_WIN32,
        PWSTR(path.as_mut_ptr()),
        &mut n,
    )
    .ok()?;
    let mut title = [0u16; 512];
    let t = GetWindowTextW(window, &mut title).max(0) as usize;
    let mut class = [0u16; 256];
    let c = GetClassNameW(window, &mut class).max(0) as usize;
    Some(Target {
        hwnd: window.0 as usize as u64,
        pid,
        born: ((born.dwHighDateTime as u64) << 32) | born.dwLowDateTime as u64,
        exe: String::from_utf16_lossy(&path[..n as usize]),
        title: String::from_utf16_lossy(&title[..t]),
        class: String::from_utf16_lossy(&class[..c]),
    })
}
unsafe fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
    let token = Owned(token);
    let mut needed = 0;
    let _ = GetTokenInformation(token.0, TokenIntegrityLevel, None, 0, &mut needed);
    if needed == 0 || needed > 4096 {
        return None;
    }
    let mut data = vec![0usize; (needed as usize + 7) / 8];
    GetTokenInformation(
        token.0,
        TokenIntegrityLevel,
        Some(data.as_mut_ptr().cast()),
        needed,
        &mut needed,
    )
    .ok()?;
    let label = &*(data.as_ptr() as *const TOKEN_MANDATORY_LABEL);
    let count = *GetSidSubAuthorityCount(label.Label.Sid);
    if count == 0 {
        return None;
    }
    Some(*GetSidSubAuthority(label.Label.Sid, count as u32 - 1))
}
/// O texto de um aviso do Windows (a caixa com "OK"): o maior dos textos fixos dela.
pub unsafe fn texto_do_aviso(h: HWND) -> Option<String> {
    use windows::Win32::Foundation::WPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_GETTEXT};
    unsafe extern "system" fn filho(h: HWND, l: LPARAM) -> BOOL {
        let mut c = [0u16; 32];
        let n = GetClassNameW(h, &mut c).max(0) as usize;
        if String::from_utf16_lossy(&c[..n]) == "Static" {
            let mut t = [0u16; 1024];
            let mut lidos = 0usize;
            SendMessageTimeoutW(h, WM_GETTEXT, WPARAM(t.len()), LPARAM(t.as_mut_ptr() as isize), SMTO_ABORTIFHUNG, 200, Some(&mut lidos));
            let texto = String::from_utf16_lossy(&t[..lidos.min(t.len())]).split_whitespace().collect::<Vec<_>>().join(" ");
            let maior = &mut *(l.0 as *mut String);
            if texto.chars().count() > maior.chars().count() { *maior = texto; }
        }
        BOOL(1)
    }
    let mut maior = String::new();
    let _ = EnumChildWindows(h, Some(filho), LPARAM(&mut maior as *mut _ as isize));
    (maior.chars().count() >= 8).then(|| if maior.chars().count() > 260 { maior.chars().take(259).chain(['…']).collect() } else { maior })
}
/// NA PARTE VAZIA DE UM AVISO DO WINDOWS (a caixa com "OK") não há o que clicar: o A ali não fazia nada e o
/// aviso ficava na tela (Phantom Blade Zero, visto em 27/12/2026). Quem chama aperta o botão padrão dele.
pub unsafe fn aviso_sem_alvo(p: windows::Win32::Foundation::POINT) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetClassNameW, WindowFromPoint, GA_ROOT};
    let classe = |h: HWND| { let mut b = [0u16; 64]; let n = GetClassNameW(h, &mut b).max(0) as usize; String::from_utf16_lossy(&b[..n]) };
    let aqui = WindowFromPoint(p);
    let raiz = GetAncestor(aqui, GA_ROOT);
    !raiz.0.is_null() && classe(raiz) == "#32770" && (aqui == raiz || classe(aqui) == "Static")
}
pub unsafe fn check(t: &Target) -> std::result::Result<(), String> {
    let current = target(hwnd(t)).ok_or("O aplicativo fechou.")?;
    if !t.same_window(&current) {
        return Err("A janela mudou. Atualize as ações.".into());
    }
    // Only the normal interactive desktop, never Winlogon/UAC or another session.
    let desktop = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
        .map_err(|_| "Área de trabalho protegida.")?;
    let mut name = [0u16; 128];
    let mut used = 0;
    let result = GetUserObjectInformationW(
        HANDLE(desktop.0),
        UOI_NAME,
        Some(name.as_mut_ptr().cast()),
        256,
        Some(&mut used),
    );
    let _ = CloseDesktop(desktop);
    if result.is_err()
        || String::from_utf16_lossy(&name[..name.iter().position(|&v| v == 0).unwrap_or(128)])
            != "Default"
    {
        return Err("O Windows está em uma área de trabalho protegida.".into());
    }
    let p = Owned(
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, t.pid)
            .map_err(|_| "Sem acesso ao aplicativo.")?,
    );
    let mine = integrity(GetCurrentProcess()).ok_or("Não foi possível verificar a permissão.")?;
    let theirs = integrity(p.0).ok_or("Não foi possível verificar a permissão do aplicativo.")?;
    if theirs > mine {
        return Err(
            "O aplicativo tem privilégios superiores aos do Matrix. Abra-o na sessão normal."
                .into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O aplicativo da Loja do teste abaixo: noutro processo, a janela dele dentro da moldura.
    #[test]
    #[ignore = "é aberto pelo teste a_janela_da_loja_e_do_aplicativo"]
    fn hospedeiro() {
        let Some(moldura) = std::env::var("MATRIX_TESTE_MOLDURA").ok().and_then(|v| v.parse::<usize>().ok()) else { return };
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }
        unsafe {
            let c = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("Windows.UI.Core.CoreWindow"), ..Default::default() };
            RegisterClassW(&c);
            CreateWindowExW(WINDOW_EX_STYLE(0), c.lpszClassName, w!("jogo"), WS_CHILD, 0, 0, 10, 10, HWND(moldura as *mut _), None, None, None).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 { DispatchMessageW(&m); }
        }
    }

    #[test]
    fn so_a_janela_do_explorer_prende_a_frente() {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }
        unsafe {
            for (classe, presa) in [(w!("ApplicationManager_ImmersiveShellWindow"), true), (w!("MatrixTesteOutraJanela"), false)] {
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: classe, ..Default::default() });
                let h = CreateWindowExW(WINDOW_EX_STYLE(0), classe, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();
                assert_eq!(frente_presa(h), presa);
                let _ = DestroyWindow(h);
            }
            assert!(!frente_presa(HWND::default()));
        }
    }

    /// As molduras em tela cheia (o próprio Explorer deixa algumas prontas) não vêm no `EnumWindows`.
    #[test]
    fn nenhuma_moldura_fica_de_fora() {
        unsafe extern "system" fn junta(h: HWND, l: LPARAM) -> BOOL { (*(l.0 as *mut Vec<HWND>)).push(h); BOOL(1) }
        unsafe extern "system" fn uma(h: HWND, l: LPARAM) -> BOOL { (*(l.0 as *mut Vec<HWND>)).push(h); BOOL(0) }
        unsafe {
            let mut molduras = Vec::new();
            let mut atual = HWND::default();
            while let Ok(h) = FindWindowExW(None, atual, w!("ApplicationFrameWindow"), None) {
                if h.0.is_null() || molduras.len() > 256 { break; }
                molduras.push(h);
                atual = h;
            }
            let mut vistas: Vec<HWND> = Vec::new();
            cada_janela(junta, LPARAM(&mut vistas as *mut _ as isize));
            // Uma que fechou no meio do teste não conta.
            for m in molduras.iter().filter(|m| IsWindow(**m).as_bool()) {
                assert_eq!(vistas.iter().filter(|v| *v == m).count(), 1, "cada moldura, uma vez só");
            }
            let mut so_uma: Vec<HWND> = Vec::new();
            cada_janela(uma, LPARAM(&mut so_uma as *mut _ as isize));
            assert!(so_uma.len() <= 1, "quem pede para parar para");
        }
    }

    #[test]
    fn a_janela_da_loja_e_do_aplicativo() {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }
        unsafe {
            let c = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("ApplicationFrameWindow"), ..Default::default() };
            RegisterClassW(&c);
            // Nunca aparece: as duas nascem escondidas.
            let moldura = CreateWindowExW(WINDOW_EX_STYLE(0), c.lpszClassName, w!("jogo"), WS_POPUP, 0, 0, 20, 20, None, None, None, None).unwrap();
            let eu = std::process::id();
            assert_eq!(dono(moldura), eu, "vazia, é de quem a fez");
            let mut jogo = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "bridge_win::tests::hospedeiro"]).env("MATRIX_TESTE_MOLDURA", (moldura.0 as usize).to_string())
                .stdout(std::process::Stdio::null()).spawn().unwrap();
            let ate = std::time::Instant::now() + std::time::Duration::from_secs(20);
            // As duas janelas trocam mensagens ao nascer: esta thread precisa atendê-las.
            let mut m = MSG::default();
            while dono(moldura) == eu && std::time::Instant::now() < ate {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let (visto, alvo) = (dono(moldura), target(moldura));
            // Suspenso, o jogo sai de dentro da moldura.
            let dentro = FindWindowExW(moldura, None, w!("Windows.UI.Core.CoreWindow"), None).unwrap();
            let _ = SetParent(dentro, None);
            let vazia = FindWindowExW(moldura, None, w!("Windows.UI.Core.CoreWindow"), None).is_err();
            let suspenso = dono(moldura);
            let _ = jogo.kill();
            let _ = jogo.wait();
            let depois = dono(moldura);
            let _ = DestroyWindow(moldura);
            assert_eq!(visto, jogo.id());
            assert_eq!((vazia, suspenso), (true, jogo.id()), "suspenso, a moldura vazia continua sendo do jogo");
            assert_eq!(depois, eu, "fechado o jogo, ela volta a ser de quem a fez");
            assert_eq!(alvo.map(|t| (t.pid, t.class)), Some((jogo.id(), MOLDURA.to_string())), "a sessão e a guarda da frente veem o jogo");
        }
    }
}
