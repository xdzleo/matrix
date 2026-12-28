//! A Steam (ou outro cliente de loja) aberta numa área de trabalho que ninguém vê.
//!
//! UM PROGRAMA NASCE NA ÁREA DE TRABALHO, E COM AS PASTAS, DE QUEM O ABRIU. Em 27/12/2026 uma cópia
//! de teste do Matrix, rodando na área separada dos testes (`scripts/area-separada.py`), fechou a
//! Steam da pessoa para gravar os atalhos e a reabriu ali dentro. Daí em diante todo jogo da Steam
//! abria naquela área: rodava, com som, e nunca aparecia na tela. O Matrix da pessoa também não o via
//! (as janelas de outra área não vêm no `EnumWindows`) e ficava em "abrindo".
//!
//! DUAS DEFESAS. A cópia de teste não abre, não fecha e não manda nada a cliente de loja nenhum
//! (`barrado`); e o Matrix de verdade confere, antes de cada jogo, onde está o cliente que vai abri-lo
//! (`steam_overlay::trazer_de_outra_area` e `lojas_pc::fora_da_tela`).

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::{Foundation::*, System::{StationsAndDesktops::*, Threading::GetCurrentThreadId}, UI::WindowsAndMessaging::*};

pub(crate) fn desta_thread() -> Option<String> {
    let mut nome = [0u16; 256];
    unsafe {
        let area = GetThreadDesktop(GetCurrentThreadId()).ok()?;
        GetUserObjectInformationW(HANDLE(area.0), UOI_NAME, Some(nome.as_mut_ptr().cast()), std::mem::size_of_val(&nome) as u32, None).ok()?;
    }
    Some(String::from_utf16_lossy(&nome[..nome.iter().position(|&c| c == 0)?]))
}

/// Os argumentos que só os testes usam.
const DE_TESTE: [&str; 6] = ["--background-test", "--console-test", "--console-test-dir", "--session-test-first", "--session-test-second", "--session-test-steam"];

/// A decisão, sem o Windows. Qualquer um dos sinais basta.
fn e_de_teste(argumentos: impl Iterator<Item = String>, area: Option<&str>, marcada: bool, com_os_dados: bool) -> bool {
    marcada || !com_os_dados || area.is_some_and(|a| !a.eq_ignore_ascii_case("Default")) || argumentos.into_iter().any(|a| DE_TESTE.contains(&a.as_str()))
}

/// Este Matrix não é o da pessoa: é um teste automático, está com um perfil de teste ou numa área de
/// trabalho separada. Não há como liberar: um teste nunca precisa da Steam de verdade.
pub(crate) fn copia_de_teste() -> bool {
    static FIXO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(test) || *FIXO.get_or_init(|| e_de_teste(std::env::args().skip(1), None, std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), crate::barra_tarefas::com_os_dados_da_pessoa()))
        || e_de_teste(std::iter::empty(), desta_thread().as_deref(), false, true)
}

/// Chamado antes de abrir, fechar ou mandar algo a um cliente de loja. `true`: não faça.
pub(crate) fn barrado(o_que: &str) -> bool {
    let sim = copia_de_teste();
    if sim { eprintln!("cópia de teste: não mexe nos programas da pessoa ({o_que})"); }
    sim
}

/// Os clientes de loja, pelo executável.
pub(crate) fn cliente_de_loja(exe: &std::path::Path) -> bool {
    const CLIENTES: [&str; 14] = ["steam.exe", "epicgameslauncher.exe", "galaxyclient.exe", "upc.exe", "ubisoftconnect.exe", "uplay.exe", "eadesktop.exe", "ealauncher.exe",
        "origin.exe", "battle.net.exe", "battle.net launcher.exe", "riotclientservices.exe", "xboxpcapp.exe", "launcherpatcher.exe"];
    let texto = exe.to_string_lossy().to_lowercase();
    CLIENTES.contains(&texto.rsplit(['\\', '/']).next().unwrap_or_default()) || texto.ends_with("rockstar games\\launcher\\launcher.exe")
}

/// As janelas do processo estão todas noutra área de trabalho, e nenhuma nesta. Só diz que sim com
/// uma janela dele vista lá: um programa ainda abrindo não tem nenhuma em lugar nenhum.
pub(crate) fn noutra(pid: u32) -> bool {
    struct Busca { pid: u32, achou: bool }
    unsafe extern "system" fn janela(h: HWND, d: LPARAM) -> BOOL {
        let b = &mut *(d.0 as *mut Busca);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        b.achou |= pid == b.pid;
        BOOL(!b.achou as i32)
    }
    unsafe extern "system" fn area(nome: PCWSTR, d: LPARAM) -> BOOL {
        if let Ok(n) = HSTRING::from_wide(nome.as_wide()) { (*(d.0 as *mut Vec<HSTRING>)).push(n); }
        BOOL(1)
    }
    unsafe {
        let mut b = Busca { pid, achou: false };
        let _ = EnumWindows(Some(janela), LPARAM(&mut b as *mut _ as isize));
        if b.achou { return false; }
        let mut areas: Vec<HSTRING> = Vec::new();
        let Ok(estacao) = GetProcessWindowStation() else { return false };
        let _ = EnumDesktopsW(estacao, Some(area), LPARAM(&mut areas as *mut _ as isize));
        for nome in &areas {
            // A do login do Windows não se abre: fica de fora.
            let Ok(a) = OpenDesktopW(nome, DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS.0 | DESKTOP_ENUMERATE.0) else { continue };
            let _ = EnumDesktopWindows(a, Some(janela), LPARAM(&mut b as *mut _ as isize));
            let _ = CloseDesktop(a);
            if b.achou { return true; }
        }
    }
    false
}

/// Um dos executáveis (em minúsculas) está rodando só noutra área de trabalho.
pub(crate) fn algum_noutra(exes: &[&str]) -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut pids = Vec::new();
    unsafe {
        let Ok(foto) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut mais = Process32FirstW(foto, &mut e).is_ok();
        while mais {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            if exes.contains(&String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase().as_str()) { pids.push(e.th32ProcessID); }
            mais = Process32NextW(foto, &mut e).is_ok();
        }
        let _ = CloseHandle(foto);
    }
    pids.into_iter().any(noutra)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::{w, PWSTR};
    use windows::Win32::System::Threading::*;

    #[test]
    fn qualquer_sinal_de_teste_basta() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter();
        assert!(!e_de_teste(args(&["--login", "--minimizado"]), Some("Default"), false, true), "o Matrix da pessoa");
        assert!(!e_de_teste(args(&[]), None, false, true), "sem saber a área, vale o da pessoa");
        for a in DE_TESTE { assert!(e_de_teste(args(&["--home", a]), Some("Default"), false, true), "{a}"); }
        assert!(e_de_teste(args(&[]), Some("matrix-separada-1"), false, true), "outra área de trabalho");
        assert!(e_de_teste(args(&[]), Some("Default"), true, true), "a marca de area-separada.py");
        assert!(e_de_teste(args(&[]), Some("Default"), false, false), "outro LOCALAPPDATA");
    }

    /// Nenhum teste automático abre, fecha ou manda algo à Steam ou a outro launcher. Se a trava
    /// sumir de um destes caminhos, o teste falha sem encostar neles: os alvos daqui são falsos.
    #[test]
    fn teste_nenhum_encosta_nos_launchers() {
        assert!(copia_de_teste() && barrado("teste"));
        assert!(crate::steam_overlay::com_steam_fechada(false, || panic!("mexeu na Steam")).is_none());
        // Um programa que existe e não faz nada no lugar da Steam: sem a trava ele abriria.
        let falsa = std::env::temp_dir().join(format!("matrix-steam-falsa-{}", std::process::id()));
        std::fs::create_dir_all(&falsa).unwrap();
        std::fs::copy(r"C:\Windows\System32\whoami.exe", falsa.join("steam.exe")).unwrap();
        assert!(!crate::steam_overlay::steam(&falsa, &["-shutdown"]) && !crate::steam_overlay::steam(&falsa, &["-silent"]));
        assert!(crate::launch::start_tracked(&falsa.join("steam.exe").to_string_lossy()).is_none());
        let _ = std::fs::remove_dir_all(&falsa);
        assert_eq!(crate::steam_overlay::trazer_de_outra_area("steam://rungameid/1"), Ok(false));
        for alvo in ["matrix-teste-inexistente://1", "shell:appsFolder\\Matrix.Inexistente_0!App"] {
            assert!(crate::launch::start_tracked(alvo).is_none(), "{alvo}");
            assert!(crate::launch::start_process(alvo).is_none(), "{alvo}");
        }
        assert!(crate::steam_loja::ordem("C:\\nao-existe", 1, &["install"]).is_err_and(|e| e.contains("teste")));
    }

    #[test]
    fn os_clientes_de_loja_pelo_executavel() {
        for a in [r"C:\Program Files (x86)\Steam\steam.exe", r"D:\Epic\EpicGamesLauncher.exe", r"C:\Program Files\Rockstar Games\Launcher\Launcher.exe", "c:/x/Battle.net.exe"] { assert!(cliente_de_loja(a.as_ref()), "{a}"); }
        for a in [r"C:\Jogos\Launcher.exe", r"C:\Jogos\steam.exe\jogo.exe", r"C:\Jogos\steamworld.exe", ""] { assert!(!cliente_de_loja(a.as_ref()), "{a}"); }
    }

    const AREA: &str = "matrix-teste-area";

    /// O programa do teste abaixo: só uma janela, que nunca aparece, na área em que ele nasceu.
    #[test]
    #[ignore = "é aberto pelo teste um_programa_noutra_area_e_visto"]
    fn hospedeiro() {
        if std::env::var_os("MATRIX_TESTE_AREA_HOSPEDEIRO").is_none() { return; }
        unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("hospedeiro"), WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 { DispatchMessageW(&m); }
        }
    }

    /// Um programa com a janela noutra área é achado lá; o da área da pessoa, não. É o caso real: a
    /// Steam aberta numa área separada, vista pelo Matrix da pessoa.
    #[test]
    fn um_programa_noutra_area_e_visto() {
        struct Fim(PROCESS_INFORMATION);
        impl Drop for Fim { fn drop(&mut self) { unsafe { let _ = TerminateProcess(self.0.hProcess, 0); let _ = CloseHandle(self.0.hThread); let _ = CloseHandle(self.0.hProcess); } } }
        let largo = |s: String| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let abrir = |area: &str| unsafe {
            let mut onde = largo(format!("WinSta0\\{area}"));
            let mut linha = largo(format!("\"{}\" --ignored --exact area_da_pessoa::tests::hospedeiro", std::env::current_exe().unwrap().display()));
            // A marca vai só para o filho: outros testes rodam ao mesmo tempo.
            let mut ambiente: Vec<u16> = std::env::vars().chain([("MATRIX_TESTE_AREA_HOSPEDEIRO".into(), "1".into())])
                .flat_map(|(k, v)| largo(format!("{k}={v}"))).chain([0]).collect();
            let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(onde.as_mut_ptr()), ..Default::default() };
            let mut pi = PROCESS_INFORMATION::default();
            CreateProcessW(None, PWSTR(linha.as_mut_ptr()), None, None, false, CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                Some(ambiente.as_mut_ptr().cast()), None, &si, &mut pi).expect("hospedeiro");
            Fim(pi)
        };
        let espera = |o_que: &str, f: &dyn Fn() -> bool| {
            let ate = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !f() { assert!(std::time::Instant::now() < ate, "não aconteceu: {o_que}"); std::thread::sleep(std::time::Duration::from_millis(50)); }
        };
        std::thread::scope(|s| s.spawn(|| {
            let aqui = desta_thread().expect("a área desta thread");
            let area = unsafe { CreateDesktopW(&HSTRING::from(AREA), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None) }.expect("área separada");
            let (la, ca) = (abrir(AREA), abrir(&aqui));
            espera("ver a janela da outra área", &|| noutra(la.0.dwProcessId));
            assert!(!noutra(u32::MAX), "sem janela em lugar nenhum não é motivo para nada");
            // Vista de lá, troca: a primeira é desta área e a segunda é da outra.
            unsafe { SetThreadDesktop(area) }.expect("entrar na área separada");
            assert_eq!(desta_thread().as_deref(), Some(AREA));
            espera("ver de lá a janela daqui", &|| noutra(ca.0.dwProcessId));
            assert!(!noutra(la.0.dwProcessId));
            assert!(e_de_teste(std::iter::empty(), desta_thread().as_deref(), false, true));
            unsafe { SetThreadDesktop(OpenDesktopW(&HSTRING::from(&aqui), DESKTOP_CONTROL_FLAGS(0), false, GENERIC_ALL.0).unwrap()) }.unwrap();
            assert!(!noutra(ca.0.dwProcessId), "o da área da pessoa fica como está");
        }).join().unwrap());
    }
}
