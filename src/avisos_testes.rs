//! A central, o cartão e o nome do ícone com janelas de verdade, na área separada
//! (`scripts/area-separada.py`). Os avisos são de mentira.
use super::*;
use crate::arquivos::testes::{ancora, bombear, fotografar, privada, separada};
use crate::avisos_de_fora::{por_de_teste, Origem};
use crate::avisos_vidro::{cartao, da_dica_na_tela, dica, do_cartao_na_tela, largar_dica, ANCORA};
use crate::barra_vidro::Imagem;
use std::sync::Arc;

fn figura(cor: [u8; 4]) -> Option<Arc<Imagem>> {
    let dentro = |i: i32| { let (x, y) = (i % 32 - 16, i / 32 - 16); x * x + y * y < 200 };
    Some(Arc::new(Imagem { w: 32, h: 32, bgra: (0..1024).flat_map(|i| if dentro(i) { cor } else { [0; 4] }).collect() }))
}
fn encher(n: usize) {
    let v = [
        ("Discord", "Marina no canal Jogos", "alguém topa uma partida às nove? falta um", [242, 101, 88, 255]),
        ("Steam", "Download concluído", "O jogo está pronto para jogar", [90, 60, 40, 255]),
        ("Antivírus", "Verificação terminada", "Nada foi encontrado em 214.303 arquivos & pastas, e este texto é comprido demais para caber na linha", [70, 190, 70, 255]),
        ("", "Pendrive conectado", "", [160, 160, 160, 255]),
    ];
    for i in 0..n {
        let (de, t, x, c) = v[i % 4];
        por_de_teste(Origem::Balao(9000 + i as u32), de, t, x, 1200 + i as u16, figura(c));
    }
}
fn ids() -> Vec<u64> {
    fora::todos().iter().map(|a| a.id).collect()
}
fn manda(m: u32, w: usize, em: (f32, f32)) {
    let h = com(|p| p.hwnd).unwrap();
    unsafe { SendMessageW(h, m, WPARAM(w), LPARAM(em.0 as isize | (em.1 as isize) << 16)) };
}
fn clicar(r: Rect) {
    for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
        manda(m, 0, (r.cx(), r.cy()));
    }
}
fn vazia() -> bool {
    CENTRAL.with(|c| c.borrow().is_none())
}

#[test]
fn a_lista_rola_so_o_que_precisa() {
    assert_eq!([rolar(0, 6, 7, 20), rolar(0, 7, 7, 20), rolar(5, 2, 7, 20), rolar(13, 19, 7, 20), rolar(18, 19, 7, 20), rolar(3, 0, 7, 2)], [0, 1, 2, 13, 13, 0]);
}

#[test]
#[ignore = "na área de trabalho separada"]
fn a_central_na_area_separada() {
    separada();
    encher(20);
    assert_eq!(fora::novas(), 20);
    let tela = || ancora(1920, 1080, 60);
    assert!(mostrar(tela()).is_some());
    fora::vistos();
    bombear(400);
    assert_eq!((fora::novas(), com(|p| (p.avisos.len(), p.cabem)).unwrap()), (0, (20, 7)));
    // O teclado: desce até rolar, e dispensa o que está em foco.
    for _ in 0..8 {
        manda(WM_KEYDOWN, VK_DOWN.0 as usize, (0., 0.));
    }
    let era = ids();
    let (foco, de) = com(|p| (p.foco, p.de)).unwrap();
    assert_eq!((foco, de), (8, 2));
    manda(WM_KEYDOWN, VK_DELETE.0 as usize, (0., 0.));
    assert!(ids().len() == 19 && !ids().contains(&era[8]) && com(|p| p.foco).unwrap() == 8);
    // O controle.
    assert!(entrada(crate::input::Kind::Alternate).is_none() && ids().len() == 18);
    entrada(crate::input::Kind::Move(crate::input::Direction::Up));
    assert_eq!(com(|p| p.foco).unwrap(), 7);
    // A roda, o X com o mouse, e clicar fora do que desceu não faz nada.
    manda(WM_MOUSEWHEEL, (120u32 << 16) as usize, (0., 0.));
    let (primeiro, x, linha) = com(|p| (p.de, p.x(p.de).unwrap(), p.linha(p.de + 2).unwrap())).unwrap();
    let alvo = ids()[primeiro];
    clicar(x);
    assert!(ids().len() == 17 && !ids().contains(&alvo));
    manda(WM_LBUTTONDOWN, 0, (x.cx(), x.cy()));
    manda(WM_LBUTTONUP, 0, (linha.cx(), linha.cy()));
    assert!(ids().len() == 17 && aberta());
    // Chegou outro com ela aberta: o foco continua no mesmo aviso.
    entrada(crate::input::Kind::Move(crate::input::Direction::Down));
    let em_foco = com(|p| p.id(p.foco)).unwrap();
    encher(1);
    acertar();
    assert_eq!(com(|p| p.id(p.foco)).unwrap(), em_foco);
    // Abrir um o tira da lista e fecha; o do Windows diz que app abrir.
    let do_windows = por_de_teste(Origem::Windows { id: 5, app: "App.De.Teste!App".into() }, "Correio", "Carta", "", 1, None);
    acertar();
    let l = com(|p| { p.de = 0; p.linha(0).unwrap() }).unwrap();
    clicar(rect(l.x, l.y, 40., l.h));
    assert!(!aberta() && !ids().contains(&do_windows.id));
    let pedidas = crate::barra_console::cliques();
    assert!(matches!(&pedidas[..], [Acao::AbrirApp { id, .. }] if id == "App.De.Teste!App"), "{pedidas:?}");
    bombear(700);
    assert!(vazia(), "fechada, não sobra janela");
    // Limpar tudo.
    assert!(mostrar(tela()).is_some());
    bombear(50);
    clicar(com(|p| p.limpar()).unwrap());
    assert!(ids().is_empty() && !aberta());
    bombear(700);

    // O cartão: um por vez, na ordem; o X dispensa, e o programa que retira o balão o tira da tela.
    ANCORA.with(|a| *a.borrow_mut() = Some(tela()));
    let novo = |i: u32, t: &str| { let a = por_de_teste(Origem::Balao(i), "Discord", t, "oi", 1, None); cartao(a.clone()); a.id };
    let (a, b, c) = (novo(1, "a"), novo(2, "b"), novo(3, "c"));
    bombear(100);
    let no_ar = |f: &dyn Fn(HWND)| do_cartao_na_tela(|p, saindo| { assert!(!saindo); p.hwnd }).map(f).expect("sem cartão");
    let mouse = |h: HWND, x: f32, y: f32| for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] { unsafe { SendMessageW(h, m, WPARAM(0), LPARAM(x as isize | (y as isize) << 16)) }; };
    let l = do_cartao_na_tela(|p, _| p.vidro.target().rect).unwrap();
    no_ar(&|h| mouse(h, l.right() - 17., l.y + 17.));
    assert_eq!(ids(), [c, b]);
    let _ = a;
    bombear(600);
    crate::avisos_vidro::calar(2);
    bombear(600);
    assert_eq!(ids(), [c, b], "sai da tela e fica na lista");
    no_ar(&|h| mouse(h, l.cx(), l.cy()));
    assert_eq!(ids(), [b], "o clique abre");
    bombear(600);
    assert!(do_cartao_na_tela(|_, _| ()).is_none(), "sem cartão não sobra janela");

    // O nome do ícone.
    dica("Rede\nConectado", 1700, &tela());
    bombear(200);
    let (h, w1) = da_dica_na_tela(|p, _| (p.hwnd, p.vidro.target().rect.w)).unwrap();
    dica("Um nome bem mais comprido que o outro", 1730, &tela());
    let (h2, w2) = da_dica_na_tela(|p, _| (p.hwnd, p.vidro.target().rect.w)).unwrap();
    assert!(h == h2 && w2 > w1, "a mesma janela muda de nome");
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r).unwrap() };
    assert!(r.bottom > 0 && r.top > 0);
    largar_dica();
    bombear(600);
    assert!(da_dica_na_tela(|_, _| ()).is_none());
}

#[test]
#[ignore = "mede, na área de trabalho separada"]
fn medir_a_central() {
    separada();
    encher(60);
    let uma = || {
        let t = Instant::now();
        assert!(mostrar(ancora(3840, 2160, 120)).is_some());
        let r = t.elapsed().as_secs_f64() * 1e3;
        bombear(350);
        sumir();
        bombear(700);
        assert!(vazia());
        r
    };
    (0..3).for_each(|_| { uma(); });
    let antes = privada();
    let mut v = Vec::new();
    let mut depois = Vec::new();
    // Em três partes: o que cresce sem parar aparece em todas.
    for _ in 0..3 {
        v.extend((0..15).map(|_| uma()));
        bombear(1200);
        depois.push(format!("{:.1}", privada()));
    }
    v.sort_by(f64::total_cmp);
    println!("abrir a central com 60 avisos em 4K: mediana {:.1} ms, pior {:.1} ms; memória antes {antes:.1} MB, depois de 15, 30 e 45 aberturas {depois:?} MB", v[22], v[44]);
    // Parada na tela, e sem nada na tela.
    let gasto = |oque: &str| {
        use windows::Win32::System::Threading::*;
        let cpu = || unsafe {
            let (mut c, mut e, mut k, mut u) = Default::default();
            GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).unwrap();
            let n = |f: FILETIME| (f.dwLowDateTime as u64 | (f.dwHighDateTime as u64) << 32) as f64 / 1e4;
            n(k) + n(u)
        };
        let (t, a) = (Instant::now(), cpu());
        while t.elapsed() < Duration::from_secs(3) {
            // Sem acordar à toa: só o que chega de verdade gasta.
            unsafe { MsgWaitForMultipleObjects(None, false, 3000 - t.elapsed().as_millis().min(2999) as u32, QS_ALLINPUT) };
            bombear(0);
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
        }
        println!("{oque} por 3 s: {:.1} ms de processador", cpu() - a);
    };
    gasto("fechada");
    mostrar(ancora(3840, 2160, 120));
    bombear(800);
    gasto("aberta");
    destruir();
}

#[test]
#[ignore = "mede, na área de trabalho separada"]
fn medir_o_ouvinte() {
    separada();
    let cpu = || unsafe {
        use windows::Win32::System::Threading::*;
        let (mut c, mut e, mut k, mut u) = Default::default();
        GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).unwrap();
        let n = |f: FILETIME| (f.dwLowDateTime as u64 | (f.dwHighDateTime as u64) << 32) as f64 / 1e4;
        n(k) + n(u)
    };
    fora::volta(true, false, false);
    std::thread::sleep(Duration::from_millis(1500));
    fora::volta(true, false, false);
    println!("estado: {:?}; quantos: {}", fora::estado(), fora::todos().len());
    assert_ne!(fora::estado(), Estado::Lendo);
    let a = cpu();
    std::thread::sleep(Duration::from_secs(5));
    println!("o ouvinte parado por 5 s: {:.1} ms de processador", cpu() - a);
    let a = Instant::now();
    (0..100_000).for_each(|_| { fora::volta(true, false, false); });
    println!("uma volta do laço sem novidade: {:.0} ns", a.elapsed().as_nanos() as f64 / 1e5);
    let t = Instant::now();
    fora::volta(false, false, false);
    println!("desligar: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    assert!(!fora::ligadas() && fora::todos().is_empty());
}

/// Do ícone que mudou à barra entregue ao compositor do Windows, com seis ícones.
#[test]
#[ignore = "mede, na área de trabalho separada"]
fn medir_a_ilha() {
    use crate::barra_vidro::{Cena, Miudo, Vidro};
    separada();
    let mut v = Vidro::novo(HWND::default()).unwrap();
    v.lugar(RECT { left: 0, top: 2040, right: 3840, bottom: 2160 }, false);
    let mut pintar = |i: usize| {
        let bandeja: Vec<Miudo> = (0..6).map(|n| Miudo { id: n + 1, imagem: figura([if n == 2 { i as u8 } else { 9 }, 90, 200, 255]) }).collect();
        let t = Instant::now();
        let reservas = v.reservas(0, 0, 3840, 120, None, 6);
        v.mostrar(Cena { largura: 3840, altura: 120, cores: crate::barra_console::cores_do_vidro(false), fechado: false, itens: Vec::new(), foco: None, cartao: None, reservas, hora: "20:45".into(), novas: false, bandeja, uso: None, dicas: Vec::new() });
        let r = t.elapsed().as_secs_f64() * 1e3;
        bombear(5);
        r
    };
    (0..20).for_each(|i| { pintar(i); });
    let mut t: Vec<f64> = (0..300).map(|i| pintar(i + 20)).collect();
    t.sort_by(f64::total_cmp);
    println!("repintar a ilha de seis ícones em 4K: mediana {:.2} ms, p99 {:.2} ms, pior {:.2} ms", t[150], t[297], t[299]);
}

/// MATRIX_FOTOS=pasta.
#[test]
#[ignore = "fotografa, na área de trabalho separada"]
fn fotos_dos_avisos() {
    use crate::barra_vidro::{Cena, Miudo, Vidro};
    separada();
    let destino = std::path::PathBuf::from(std::env::var("MATRIX_FOTOS").unwrap());
    std::fs::create_dir_all(&destino).unwrap();
    let salvar = |nome: &str, v: &windows::UI::Composition::Visual, w: u32, h: u32| {
        std::fs::write(destino.join(format!("{nome}.png")), crate::cartuchos_arte::png(w, h, &fotografar(v, w, h))).unwrap();
    };
    for (w, h, altura) in [(1280, 720, 40), (1920, 1080, 60), (3840, 2160, 120)] {
        let tela = || Ancora { fechado: true, ..ancora(w, h, altura) };
        fora::dispensar_todos();
        for (nome, n, controle) in [("vazia", 0, false), ("poucos", 3, false), ("controle", 12, true)] {
            encher(n);
            mostrar(tela()).unwrap();
            com(|p| {
                p.controle = controle;
                p.andar(if controle { 1 } else { 0 });
                p.controle = controle;
                p.repintar();
            });
            bombear(500);
            let (v, j) = com(|p| (p._alvo.Root().unwrap(), p.janela)).unwrap();
            salvar(&format!("central-{nome}-{h}"), &v, (j.right - j.left) as u32, (j.bottom - j.top) as u32);
            destruir();
            fora::dispensar_todos();
        }
        ANCORA.with(|a| *a.borrow_mut() = Some(tela()));
        cartao(por_de_teste(Origem::Balao(1), "Antivírus", "Verificação terminada", "Nada foi encontrado em 214.303 arquivos & pastas, e este texto ocupa duas linhas inteiras do cartão antes de acabar com reticências no fim", 1234, figura([70, 190, 70, 255])));
        dica("Rede da casa\nAcesso à internet", w - 200, &tela());
        bombear(400);
        do_cartao_na_tela(|p, _| (p.raiz(), p.vidro.target().rect)).into_iter().for_each(|(v, r)| salvar(&format!("cartao-{h}"), &v, (r.right() + r.x) as u32, (r.bottom() + r.y) as u32));
        da_dica_na_tela(|p, _| (p.raiz(), p.vidro.target().rect)).into_iter().for_each(|(v, r)| salvar(&format!("dica-{h}"), &v, (r.right() + r.x) as u32, r.bottom() as u32 + 30));
        crate::avisos_vidro::destruir();
        // A ponta da barra.
        let miudos: Vec<Miudo> = [[242, 101, 88, 255], [90, 60, 40, 255], [70, 190, 70, 255], [40, 40, 220, 255], [200, 200, 60, 255]].into_iter().enumerate().map(|(i, c)| Miudo { id: i as u32 + 1, imagem: figura(c) }).chain([Miudo::default()]).collect();
        let mut v = Vidro::novo(HWND::default()).unwrap();
        let reservas = v.reservas(0, 0, w, altura, None, miudos.len());
        assert!(reservas.bandeja > 0);
        let cena = Cena { largura: w, altura, cores: crate::barra_console::cores_do_vidro(false), fechado: true, itens: Vec::new(), foco: Some(crate::barra_vidro::PRIMEIRO + 1), cartao: None, reservas, hora: "20:45".into(), novas: true, bandeja: miudos, uso: None, dicas: Vec::new() };
        v.lugar(RECT { left: 0, top: h - altura, right: w, bottom: h }, false);
        v.mostrar(cena);
        bombear(500);
        for i in 0..6 {
            let r = v.lugar_do_miudo(i).unwrap();
            assert!(v.miudo_em((r.left + r.right) / 2) == Some(i) && !v.no_relogio((r.left + r.right) / 2) && r.right < w);
        }
        assert!(v.no_relogio(w - 1) && v.miudo_em(w - 1).is_none());
        salvar(&format!("barra-{h}"), &v.raiz(), w as u32, altura as u32 * 2);
    }
}
