use super::*;
use windows::core::PWSTR;
use windows::Win32::System::Threading::*;
pub(super) static SO_POR_FORA: AtomicBool = AtomicBool::new(false);
const S: u64 = SEGUNDO;
const AQUI: isize = 1;
const LA: isize = 2;

fn rastro(passos: &[(u64, isize, u64)]) -> Rastro {
    let mut r = Rastro::default();
    for &(q, t, toque) in passos {
        r.anotar(q, t, toque);
    }
    r
}
fn pedido(exe: &str) -> Pedido {
    let em = Instant::now();
    Pedido { exe: exe.into(), tela: LA, cursor: false, quando: 100 * S, em, ate: em + ESPERA, havia: HashSet::from([10, 11]), frente: 0, frente_nossa: false, pids: Vec::new(), achou: false, antiga: None }
}
fn de(exe: &str, pid: u32, nasceu: u64) -> Dela {
    Dela { exe: exe.into(), pid, nasceu, ..Default::default() }
}

#[test]
fn sem_pedido_o_app_vem_para_a_tela_de_quem_o_abriu() {
    // Clicou aos 100 s aqui; o programa começou logo depois, e a janela só veio aos 108, já com o cursor lá.
    let r = rastro(&[(99 * S, AQUI, 99 * S), (100 * S, AQUI, 100 * S), (101 * S, AQUI, 100 * S), (107 * S, LA, 107 * S)]);
    let n = Nova { tela: LA, agora: 108 * S, nasceu: 100 * S + S / 5, do_mesmo: false };
    assert_eq!(destino(n, &r), Some(AQUI));
    assert_eq!(destino(Nova { tela: AQUI, ..n }, &r), None, "já está certa");
}

#[test]
fn o_que_abre_sozinho_fica_onde_nasceu() {
    let r = rastro(&[(100 * S, AQUI, 40 * S), (101 * S, AQUI, 40 * S)]);
    assert_eq!(destino(Nova { tela: LA, agora: 102 * S, nasceu: 101 * S, do_mesmo: false }, &r), None);
    assert_eq!(destino(Nova { tela: LA, agora: 102 * S, nasceu: 101 * S, do_mesmo: false }, &Rastro::default()), None);
}

#[test]
fn programa_ja_aberto_so_vem_se_foi_chamado_de_fora() {
    let r = rastro(&[(500 * S, AQUI, 500 * S)]);
    let n = Nova { tela: LA, agora: 501 * S, nasceu: S, do_mesmo: false };
    assert_eq!(destino(n, &r), Some(AQUI));
    assert_eq!(destino(Nova { do_mesmo: true, ..n }, &r), None, "outra janela do próprio navegador");
}

#[test]
fn o_rastro_nao_cresce_nem_se_perde_com_o_relogio() {
    let mut r = Rastro::default();
    for i in 0..5000u64 {
        r.anotar(i * S / 2, AQUI, i * S / 2);
    }
    assert!(r.0.len() < 130, "{}", r.0.len());
    r.anotar(S, LA, S);
    assert_eq!((r.0.len(), r.tela_em(S)), (1, Some(LA)));
}

#[test]
fn o_pedido_reconhece_o_programa_e_quem_ele_abriu() {
    let mut p = pedido(r"c:\a.exe");
    assert!(p.serve(20, &de(r"c:\a.exe", 5, S)), "o que já estava aberto, em janela nova");
    assert!(!p.serve(20, &de(r"c:\b.exe", 6, 101 * S)));
    // O iniciador abriu outro programa, e pode já ter saído.
    let filho = |pai: u32, exe: &str| Dela { pais: vec![(pai, exe.into())], ..de(r"c:\b.exe", 6, 105 * S) };
    assert!(p.serve(20, &filho(5, r"c:\a.exe")));
    assert!(!p.serve(20, &filho(7, "")));
    p.pids.push(7);
    assert!(p.serve(20, &filho(7, "")));
    // Filho de antes do pedido não é dele: já estava aberto na outra tela.
    assert!(!p.serve(20, &Dela { nasceu: 50 * S, ..filho(5, r"c:\a.exe") }));
}

#[test]
fn quem_ninguem_mais_abriu_logo_depois_do_pedido_e_dele_ate_achar() {
    let mut p = pedido(r"c:\a.exe");
    let orfao = |nasceu| Dela { sem_pai: true, ..de(r"c:\b.exe", 6, nasceu) };
    assert!(p.serve(20, &orfao(108 * S)));
    assert!(!p.serve(20, &orfao(99 * S)) && !p.serve(20, &orfao(125 * S)));
    p.achei(&de(r"c:\a.exe", 5, 101 * S), Instant::now());
    assert!(!p.serve(20, &orfao(108 * S)));
}

#[test]
fn em_jogo_loja_e_anti_cheat_ninguem_entra() {
    *sem_veneno(&JOGOS) = vec![r"d:\jogos\um jogo".into()];
    assert!(de_jogo(r"d:\jogos\um jogo\bin\x.exe") && !de_jogo(r"d:\jogos\um jogo 2\x.exe"));
    assert!(de_jogo(r"e:\steamapps\common\algo\a.exe") && de_jogo(r"c:\algo\easyanticheat_eos.exe"));
    // Um programa qualquer não é jogo só por não ser conhecido.
    assert!(!de_jogo(r"c:\program files (x86)\fancontrol\fancontrol.exe"));
    // Um programa de 64 bits numa pasta só dele: a da compilação tem nomes ao acaso, e uns parecem de anti-cheat.
    let casa = std::env::temp_dir().join(format!("nascer-pode-{}", std::process::id()));
    std::fs::create_dir_all(&casa).unwrap();
    let app = |nome: &str| {
        let a = casa.join(nome);
        std::fs::copy(r"C:\Windows\System32\cmd.exe", &a).unwrap();
        a.to_string_lossy().to_lowercase()
    };
    assert!(pode_entrar(&app("um-app.exe")));
    std::fs::write(casa.join("EasyAntiCheat_x64.dll"), b"x").unwrap();
    assert!(!pode_entrar(&app("outro-app.exe")), "com anti-cheat na pasta, não");
    let _ = std::fs::remove_dir_all(&casa);
    assert!(!pode_entrar("") && !pode_entrar(r"c:\program files (x86)\steam\steam.exe") && !pode_entrar(r"c:\nao\existe.exe"));
}

#[test]
fn sem_o_nome_do_programa_vale_so_a_primeira_que_nao_existia() {
    let mut p = pedido("");
    assert!(p.serve(20, &de(r"c:\x.exe", 5, S)) && !p.serve(10, &de(r"c:\x.exe", 5, S)));
    p.achei(&de(r"c:\x.exe", 5, S), Instant::now());
    assert!(!p.serve(21, &de(r"c:\x.exe", 5, S)));
}

#[test]
fn a_janela_que_ja_existia_so_vem_se_o_programa_responde_com_ela() {
    let mut p = pedido(r"c:\a.exe");
    let ms = Duration::from_millis;
    assert_eq!(p.quando_a_antiga(), None);
    p.antiga = Some((10, p.em + ms(400), true));
    assert_eq!(p.quando_a_antiga(), Some(p.em + ms(650)), "veio por causa do pedido");
    p.antiga = Some((10, p.em, false));
    assert_eq!(p.quando_a_antiga(), Some(p.em + ms(2500)), "já estava na frente: o navegador abre outra");
    let em = p.em;
    p.achei(&de(r"c:\a.exe", 5, S), em);
    assert_eq!(p.quando_a_antiga(), None, "a nova apareceu");
    assert_eq!(p.ate, em + Duration::from_secs(3), "depois disso, quem abre janela nele é a pessoa");
}

/* ---------------- com janelas de verdade ---------------- */

/// O outro programa. `NASCER_MODO`: `simples` (na tela principal), `teimoso` (volta para ela depois de aparecer),
/// `maximo` (abre maximizado nela), `lento` (cria e só mostra depois), `iniciador` (abre um `lento` e sai).
#[test]
#[ignore = "só roda chamado pelo teste de baixo"]
fn ajudante() {
    let Ok(modo) = std::env::var("NASCER_MODO") else { return };
    let dorme = |ms| std::thread::sleep(Duration::from_millis(ms));
    if modo == "iniciador" {
        dorme(3500);
        let outro = std::env::temp_dir().join(format!("nascer-outro-{}.exe", std::process::id()));
        std::fs::copy(std::env::current_exe().unwrap(), &outro).unwrap();
        std::process::Command::new(&outro).args(["--ignored", "--exact", "nascer::testes::ajudante"]).env("NASCER_MODO", "lento").spawn().unwrap();
        return;
    }
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(h, m, w, l)
    }
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("nascer-ajudante"), ..Default::default() });
        // Transparente: ninguém vê, e para o Windows é uma janela como as outras.
        let h = CreateWindowExW(WS_EX_LAYERED, w!("nascer-ajudante"), w!("nascer ajudante"), WS_OVERLAPPEDWINDOW, 300, 200, 900, 600, None, None, None, None).unwrap();
        SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).unwrap();
        let mut m = MSG::default();
        let mut bombear = |ms: u64| {
            let fim = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < fim {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        if modo == "jogo" {
            // Sem borda, cobrindo a tela principal, à vista de uma vez, e carregando.
            let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, w!("nascer-ajudante"), w!("nascer jogo"), WS_POPUP | WS_VISIBLE, 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), None, None, None, None).unwrap();
            SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            bombear(7000);
            return;
        }
        if modo == "trava" {
            // Como um jogo: aparece e fica carregando, sem atender mensagem nenhuma.
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            std::thread::sleep(Duration::from_millis(1500));
        }
        if modo == "lento" {
            bombear(300);
        }
        let _ = ShowWindow(h, if modo == "maximo" { SW_SHOWMAXIMIZED } else { SW_SHOWNOACTIVATE });
        if modo == "teimoso" {
            bombear(150);
            let _ = SetWindowPos(h, HWND::default(), 300, 200, 900, 600, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        bombear(9000);
    }
}

/// Precisa de duas telas. Roda na área separada (`scripts/area-separada.py`), sem mexer no que a pessoa faz.
#[test]
#[ignore = "abre janelas transparentes de outro processo, com duas telas"]
fn nasce_na_tela_pedida_de_verdade() {
    provar(true, 5);
}

/// O caminho dos jogos, das lojas e dos programas de 32 bits: nada entra no programa. Conta em quantas aberturas a tela
/// foi redesenhada com a janela no lugar errado, que é o que se veria.
#[test]
#[ignore = "abre janelas transparentes de outro processo, com duas telas"]
fn por_fora_nasce_antes_de_a_tela_redesenhar() {
    SO_POR_FORA.store(true, Ordering::Release);
    provar(false, 8);
}

/// Os redesenhos da tela entre duas horas (`QueryPerformanceCounter`).
unsafe fn redesenhos(de: i64, ate: i64) -> i64 {
    use windows::Win32::Graphics::Dwm::*;
    let mut t = DWM_TIMING_INFO { cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    if DwmGetCompositionTimingInfo(HWND::default(), &mut t).is_err() { return -1; }
    let (v, p) = (t.qpcVBlank as i64, t.qpcRefreshPeriod as i64);
    if p <= 0 { return -1; }
    (ate - v).div_euclid(p) - (de - v).div_euclid(p)
}
fn relogio() -> i64 {
    let mut q = 0;
    unsafe { let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut q); }
    q
}

fn provar(por_dentro: bool, vezes: usize) {
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let telas = crate::encaixe::telas();
        assert!(telas.len() > 1, "só há uma tela");
        assert!(!por_dentro || crate::barra_tarefas::dll().is_some(), "rode com VITRINE_BARRA_DE_VERDADE=1 e LOCALAPPDATA numa pasta de teste");
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let principal = telas.iter().find(|t| t.tudo.left == 0 && t.tudo.top == 0).unwrap().alca;
        let outra = telas.iter().find(|t| t.alca != principal).unwrap().alca;
        let da_principal = telas.iter().find(|t| t.alca == principal).unwrap().tudo;
        let eu = std::env::current_exe().unwrap();
        let mut falhas = Vec::new();
        for modo in if por_dentro { &["simples", "lento", "trava", "teimoso", "maximo", "iniciador"][..] } else { &["simples", "lento", "trava", "jogo"][..] } {
            let modo = *modo;
            for vez in 0..if modo == "iniciador" { 2 } else { vezes } {
                pedir(&eu.to_string_lossy(), outra, false);
                std::env::set_var("NASCER_MODO", modo);
                let mut linha: Vec<u16> = format!("\"{}\" --ignored --exact nascer::testes::ajudante\0", eu.display()).encode_utf16().collect();
                let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
                let mut c = PROCESS_INFORMATION::default();
                CreateProcessW(None, PWSTR(linha.as_mut_ptr()), None, None, false, CREATE_SUSPENDED | CREATE_NO_WINDOW, None, None, &si, &mut c).unwrap();
                e_este(c.dwProcessId);
                ResumeThread(c.hThread);
                let inicio = Instant::now();
                let mut pintou = 0;
                let mut antes = relogio();
                let (mut h, mut errada, mut vista, mut olhou) = (HWND::default(), Duration::ZERO, None, Instant::now());
                while inicio.elapsed() < Duration::from_secs(10) && vista.is_none_or(|v: Instant| v.elapsed() < Duration::from_millis(2200)) {
                    if h.0.is_null() {
                        h = FindWindowW(w!("nascer-ajudante"), if modo == "jogo" { w!("nascer jogo") } else { w!("nascer ajudante") }).unwrap_or_default();
                    }
                    let agora = Instant::now();
                    let q = relogio();
                    if !h.0.is_null() && IsWindowVisible(h).as_bool() {
                        vista.get_or_insert(agora);
                        // À vista na errada: um pedaço dela dentro da tela principal, fora a borda invisível da maximizada.
                        let (mut r, mut x) = (RECT::default(), RECT::default());
                        let _ = GetWindowRect(h, &mut r);
                        if windows::Win32::Graphics::Gdi::IntersectRect(&mut x, &r, &da_principal).as_bool() && x.right - x.left > 32 {
                            errada += agora - olhou;
                            pintou += redesenhos(antes, q).abs();
                        }
                    }
                    (olhou, antes) = (agora, q);
                    std::hint::spin_loop();
                }
                let fim = crate::monitors::of_window(h).0 as isize == outra;
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                let da_outra = telas.iter().find(|t| t.alca == outra).unwrap().tudo;
                let maxima = modo != "maximo" && modo != "jogo" || IsZoomed(h).as_bool() || modo == "jogo" && r == da_outra;
                println!("{modo} {vez}: apareceu {} acabou na certa {fim} do tamanho que pediu {maxima}; {:.2} ms à vista na errada, {pintou} redesenho(s)", vista.is_some(), errada.as_secs_f64() * 1e3);
                // Por dentro, nem um instante. O filho do iniciador é achado pelo caminho dele, e também nasce no lugar.
                if vista.is_none() || !fim || !maxima || pintou > 0 || por_dentro && !errada.is_zero() {
                    falhas.push(format!("{modo} {vez}"));
                }
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = TerminateProcess(c.hProcess, 0);
                let _ = WaitForSingleObject(c.hProcess, 3000);
                if pid != 0 && pid != c.dwProcessId {
                    let _ = std::process::Command::new("taskkill").args(["/f", "/pid", &pid.to_string()]).output();
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        for e in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with("nascer-outro-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        assert!(falhas.is_empty(), "{falhas:?}");
    }
}
