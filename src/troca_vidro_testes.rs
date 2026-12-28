use super::*;
use crate::teclas::testes::TROCAS;
use crate::vidro_solto::prova::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[test]
fn os_cartoes_cabem_e_nao_se_cobrem() {
    for tela in [(1280., 720.), (1920., 1080.), (3840., 2160.), (1080., 1920.)] {
        for n in [1usize, 2, 7, 20, 60] {
            let formas: Vec<f32> = (0..n).map(|i| [1.78, 1.3, 0.5, 3.5][i % 4]).collect();
            let ((w, h), v) = arrumar(&formas, tela, tela.0.min(tela.1) / 1080.);
            assert_eq!(v.len(), n);
            assert!(w <= tela.0 * LARGO + 1. && h <= tela.1 * ALTO + 1., "{n} em {tela:?}: {w}x{h}");
            for (i, a) in v.iter().enumerate() {
                assert!(a.tudo.x >= 0. && a.tudo.right() <= w + 1. && a.tudo.bottom() <= h + 1. && a.foto.h > 0. && a.foto.w > 0.);
                for b in &v[i + 1..] {
                    let (a, b) = (a.tudo, b.tudo);
                    assert!(a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y, "{n} em {tela:?}");
                }
            }
        }
    }
}

#[test]
fn as_setas_acham_o_de_cima_e_o_de_baixo() {
    let (_, v) = arrumar(&[1.78; 10], (1920., 1080.), 1.);
    let fila = v.iter().filter(|c| c.tudo.y == v[0].tudo.y).count();
    assert!(fila > 2 && fila < 10, "{fila}");
    let baixo = vizinho(&v, 1, 1);
    assert!(baixo >= fila);
    assert!(vizinho(&v, baixo, -1) < fila);
    assert_eq!(vizinho(&v[..fila], 1, 1), 1, "uma fileira só");
}

unsafe extern "system" fn de_mentira(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, wp, lp)
}

/// Uma tecla como o gancho a recebe.
unsafe fn toca(k: VIRTUAL_KEY, desce: bool, alt: bool) -> bool {
    use windows::Win32::System::SystemInformation::GetTickCount;
    let k = KBDLLHOOKSTRUCT { vkCode: k.0 as u32, flags: if alt { LLKHF_ALTDOWN } else { KBDLLHOOKSTRUCT_FLAGS(0) }, time: GetTickCount(), ..Default::default() };
    teclas::gancho(&k, desce)
}

/// `python -I scripts/area-separada.py saida.txt <teste>.exe --ignored --exact troca_vidro::testes::a_troca_de_verdade --nocapture`
#[test]
#[ignore = "só na área de trabalho separada"]
fn a_troca_de_verdade() {
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    unsafe {
        crate::covers::init_com();
        let i = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(de_mentira), hInstance: i.into(), lpszClassName: w!("matrix-mentira-troca"), hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(6 as _), ..Default::default() });
        let janelas: Vec<HWND> = (0..8)
            .map(|n| CreateWindowExW(WINDOW_EX_STYLE(0), w!("matrix-mentira-troca"), &windows::core::HSTRING::from(format!("Janela de mentira {n}")), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 40 * n, 30 * n, 900, 300 + 80 * n, None, None, i, None).unwrap())
            .collect();
        let _ = ShowWindow(janelas[2], SW_SHOWMINNOACTIVE);
        // No Matrix o compositor já está ligado, pela barra: sem ele a conta seria a dele.
        crate::barra_vidro::compositor().unwrap();
        bombear(1500);
        let antes = memoria();
        let g = parado(4000);
        teclas::acertar(teclas::ALT_TAB, HWND::default(), &[]);
        assert!(teclas::quer_gancho());
        bombear(500);
        eprintln!("parado, desligado: {g:.3} ms de processador por segundo; ligado: {:.3}; memória +{:.2} MB", parado(4000), memoria() - antes);

        // O que o gancho acrescenta a cada tecla.
        for (nome, k) in [("letra", VK_A), ("Tab sozinho", VK_TAB), ("V sozinho", VK_V)] {
            let mut v: Vec<f64> = (0..20_000)
                .map(|n| {
                    let t = crate::input::qpc();
                    assert!(!toca(k, n % 2 == 0, false));
                    crate::input::ticks_to_ms(crate::input::qpc() - t) * 1e3
                })
                .collect();
            v.sort_by(f64::total_cmp);
            eprintln!("gancho, {nome}: mediana {:.2} us, 99% {:.2}, pior {:.2}", v[10_000], v[19_800], v[19_999]);
        }

        // O toque rápido, com o laço parado: a troca não depende dele.
        let trocas = || TROCAS.lock().unwrap().len();
        let mut rapidas = Vec::new();
        for n in 0..100 {
            assert!(toca(VK_TAB, true, true));
            assert!(!toca(VK_LMENU, false, false), "a subida do Alt é do programa também");
            while trocas() <= n {
                std::thread::yield_now();
            }
            assert!(toca(VK_TAB, false, false));
            rapidas.push(TROCAS.lock().unwrap()[n].1);
        }
        bombear(200);
        assert!(!aberto(), "um toque rápido não mostra o vidro");
        medida("toque rápido, do aperto ao pedido da troca", rapidas);
        // Sem ninguém na frente, a primeira é a última usada: a mesma sempre.
        assert!(TROCAS.lock().unwrap().iter().all(|t| janelas.contains(&HWND(t.0 as *mut _))));

        // Segurado: o vidro.
        let mut abriu = Vec::new();
        for n in 0..25 {
            assert!(toca(VK_TAB, true, true));
            bombear_ate("o vidro abrir", aberto);
            let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            abriu.push(teclas::desde_o_aperto());
            assert!(toca(VK_TAB, false, true));
            if n == 0 {
                bombear(700);
                let com_foto = com(|v| (v.minis.ids().len(), v.minis.healthy(), v.sessao.lista.len())).unwrap();
                assert_eq!(com_foto, (7, true, 8), "a minimizada fica com o ícone");
                eprintln!("aberto e parado: {:.3} ms de processador por segundo; memória +{:.1} MB", parado(4000), memoria() - antes);
            }
            assert!(toca(VK_ESCAPE, true, true) && toca(VK_ESCAPE, false, true));
            bombear_ate("Esc fechar", || !aberto());
            assert!(!toca(VK_LMENU, false, false));
            bombear(300);
            if n == 0 {
                bombear(3000);
                eprintln!("fechado depois da primeira vez: memória {:+.1} MB", memoria() - antes);
            }
        }
        assert_eq!(trocas(), 100, "Esc não troca");
        bombear(3000);
        eprintln!("fechado depois de 25 vezes: memória {:+.1} MB", memoria() - antes);
        medida("segurado, do aperto à primeira imagem na tela (com 50 ms de espera)", abriu);

        // As teclas, com o vidro aberto.
        let i = || teclas::sessao().unwrap().i;
        assert!(toca(VK_TAB, true, true) && toca(VK_TAB, false, true));
        bombear_ate("o vidro abrir", aberto);
        bombear(700);
        let (raiz, t) = com(|v| (v.s.raiz.clone(), (v.s.janela.right - v.s.janela.left, v.s.janela.bottom - v.s.janela.top))).unwrap();
        fotografar(&raiz, t, "troca.bmp");
        let de = i();
        for (k, para) in [(VK_TAB, de + 1), (VK_RIGHT, de + 2), (VK_LEFT, de + 1)] {
            assert!(toca(k, true, true) && toca(k, false, true));
            bombear_ate("andar", || i() == para && com(|v| v.sessao.i == para).unwrap());
        }
        let (linha, baixo) = com(|v| (v.sessao.i, vizinho(&v.cartoes, v.sessao.i, 1))).unwrap();
        assert!(toca(VK_DOWN, true, true) && toca(VK_DOWN, false, true));
        bombear_ate("descer", || i() == baixo);
        assert!(toca(VK_UP, true, true) && toca(VK_UP, false, true));
        bombear_ate("subir", || i() == vizinho(&com(|v| v.cartoes.clone()).unwrap(), baixo, -1));
        eprintln!("linha {linha}, embaixo {baixo}");
        // Delete fecha a escolhida, e a lista encolhe com o vidro aberto.
        let morta = teclas::sessao().unwrap().lista[i()].hwnd;
        assert!(toca(VK_DELETE, true, true) && toca(VK_DELETE, false, true));
        bombear_ate("a janela fechar", || !IsWindow(HWND(morta as *mut _)).as_bool());
        bombear_ate("sair do vidro", || com(|v| v.sessao.lista.len() == 7 && v.cartoes.len() == 7).unwrap());
        // O mouse: o X do segundo cartão e o clique no primeiro.
        let h = com(|v| v.s.hwnd).unwrap();
        let clica = |r: Rect| {
            let l = LPARAM(r.cx() as isize | (r.cy() as isize) << 16);
            for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                SendMessageW(h, m, WPARAM(0), l);
            }
        };
        let morta = teclas::sessao().unwrap().lista[1].hwnd;
        clica(com(|v| v.s.na_janela(v.cartoes[1].x)).unwrap());
        bombear_ate("o X fechar", || !IsWindow(HWND(morta as *mut _)).as_bool());
        bombear_ate("sair do vidro", || com(|v| v.cartoes.len() == 6).unwrap());
        let viva = teclas::sessao().unwrap().lista[0].hwnd;
        clica(com(|v| v.s.na_janela(v.cartoes[0].foto)).unwrap());
        bombear_ate("o clique trocar", || trocas() == 101 && !aberto());
        assert_eq!(TROCAS.lock().unwrap()[100].0, viva);
        assert!(!toca(VK_LMENU, false, false));

        // O laço preso: em menos de meio segundo a tecla é do Windows.
        assert!(toca(VK_TAB, true, true));
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert!(teclas::sessao().is_none(), "sem o vidro, a escolha acaba");
        // Aqui ninguém segura o Alt de verdade: o que se devolve é o toque inteiro, e o próximo já é nosso.
        assert!(toca(VK_TAB, false, true) && !toca(VK_LMENU, false, false));
        bombear(300);
        assert!(toca(VK_TAB, true, true), "o próximo é nosso de novo");
        assert!(!toca(VK_LMENU, false, false) && toca(VK_TAB, false, false));
        bombear_ate("a troca", || trocas() == 102);

        // A do Win+Tab fica aberta sem tecla nenhuma, e o Enter escolhe. Aqui ninguém segura a tecla Windows: vai pelo recado.
        teclas::testes::fixar();
        bombear_ate("a do Win+Tab abrir", aberto);
        bombear(900);
        assert!(aberto() && !toca(VK_LMENU, false, false), "soltar não escolhe");
        bombear(300);
        let n = trocas();
        assert!(aberto() && toca(VK_RIGHT, true, false) && toca(VK_RIGHT, false, false) && toca(VK_RETURN, true, false) && toca(VK_RETURN, false, false));
        bombear_ate("o Enter trocar", || trocas() == n + 1 && !aberto());

        // Desligado: nada sobra.
        teclas::destruir();
        assert!(!teclas::quer_gancho() && !toca(VK_TAB, true, true));
        bombear(3000);
        eprintln!("depois de desligar: {:+.1} MB", memoria() - antes);
        for h in janelas {
            let _ = DestroyWindow(h);
        }
    }
}
