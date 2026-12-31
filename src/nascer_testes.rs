use super::*;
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
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let telas = crate::encaixe::telas();
        assert!(telas.len() > 1, "só há uma tela");
        let principal = telas.iter().find(|t| t.tudo.left == 0 && t.tudo.top == 0).unwrap().alca;
        let outra = telas.iter().find(|t| t.alca != principal).unwrap().alca;
        let eu = std::env::current_exe().unwrap();
        let mut falhas = Vec::new();
        for modo in ["simples", "lento", "teimoso", "maximo", "iniciador"] {
            for vez in 0..if modo == "iniciador" { 2 } else { 5 } {
                pedir(&eu.to_string_lossy(), outra, false);
                let mut c = std::process::Command::new(&eu).args(["--ignored", "--exact", "nascer::testes::ajudante"]).env("NASCER_MODO", modo)
                    .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
                let inicio = Instant::now();
                let (mut h, mut errada, mut vista, mut olhou) = (HWND::default(), Duration::ZERO, None, Instant::now());
                while inicio.elapsed() < Duration::from_secs(10) && vista.is_none_or(|v: Instant| v.elapsed() < Duration::from_millis(1800)) {
                    if h.0.is_null() {
                        h = FindWindowW(w!("nascer-ajudante"), None).unwrap_or_default();
                    }
                    let agora = Instant::now();
                    if !h.0.is_null() && IsWindowVisible(h).as_bool() {
                        vista.get_or_insert(agora);
                        if crate::monitors::of_window(h).0 as isize != outra {
                            errada += agora - olhou;
                        }
                    }
                    olhou = agora;
                    std::thread::sleep(Duration::from_micros(300));
                }
                let fim = crate::monitors::of_window(h).0 as isize == outra;
                let maxima = modo != "maximo" || IsZoomed(h).as_bool();
                println!("{modo} {vez}: apareceu {} acabou na certa {fim} maximizada como pediu {maxima}; {:.1} ms à vista na errada", vista.is_some(), errada.as_secs_f64() * 1e3);
                if vista.is_none() || !fim || !maxima {
                    falhas.push(format!("{modo} {vez}"));
                }
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = c.kill();
                let _ = c.wait();
                if pid != 0 && pid != c.id() {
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
