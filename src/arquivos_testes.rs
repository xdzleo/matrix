//! OS TESTES DA JANELA DOS ARQUIVOS: os de verdade (janela, vidro, fotos e medidas) só rodam na área de
//! trabalho separada, que ninguém vê (`scripts/area-separada.py`). As pastas são de mentira.
use super::*;

fn dados(nomes: &[(&str, bool)]) -> (Arc<Dados>, Vec<u32>) {
    let mut d = Dados::default();
    for (n, pasta) in nomes {
        d.por(&n.encode_utf16().collect::<Vec<_>>(), if *pasta { 0x10 } else { 0x80 }, 2048, 133_000_000_000_000_000, 0);
    }
    let o = motor::ordenar(&d, Ordem::Nome, false, false);
    (Arc::new(d), o)
}

#[test]
fn os_textos_dos_arquivos() {
    assert_eq!([0, 1023, 1024, 1536, 1_047_600, 5 << 30, 3_200_000_000_000].map(tamanho), ["0 bytes", "1023 bytes", "1,0 KB", "1,5 KB", "1,0 MB", "5,0 GB", "2,9 TB"]);
    assert_eq!([0, 999, 1000, 1234567].map(milhar), ["0", "999", "1.000", "1.234.567"]);
    assert_eq!((tipo("png", false, false), tipo("", true, true), tipo("", false, false)), ("Imagem PNG".into(), "Pasta ligada".into(), "Arquivo".into()));
    assert_eq!(data(0), "");
    assert_eq!(data(133_000_000_000_000_000).len(), 16);
}

#[test]
fn a_trilha_e_o_caminho_digitado() {
    let nomes = |p: &str| partes(Path::new(p)).into_iter().map(|p| p.0).collect::<Vec<_>>();
    assert_eq!(nomes(r"C:\Jogos\Um dois"), ["C:", "Jogos", "Um dois"]);
    assert_eq!(nomes(r"C:\"), ["C:"]);
    assert_eq!(nomes(r"\\servidor\pasta\dentro"), [r"\\servidor\pasta", "dentro"]);
    assert_eq!(partes(Path::new(r"C:\Jogos\Um"))[0].1, PathBuf::from(r"C:\"));
    assert_eq!(caminho_digitado("d:"), Some(r"d:\".into()));
    assert_eq!(caminho_digitado("\"C:/a b\""), Some(r"C:\a b".into()));
    assert_eq!(caminho_digitado(r"\\pc\x"), Some(r"\\pc\x".into()));
    assert!(["foto", "c", "a:b", ""].iter().all(|s| caminho_digitado(s).is_none()));
}

#[test]
fn o_instalador_diz_o_nome_do_jogo() {
    assert_eq!(titulo_do_instalador(Path::new(r"D:\Jogo Bom [Repack]\setup.exe")), "Jogo Bom [Repack]");
    assert_eq!(titulo_do_instalador(Path::new(r"D:\x\Jogo Bom.iso")), "Jogo Bom");
    // Um programa que não parece instalador só abre.
    assert_eq!(decidir(PathBuf::from(r"D:\nao ha\jogo.exe"), "exe"), Decisao::Abrir(r"D:\nao ha\jogo.exe".into()));
    assert_eq!(decidir(PathBuf::from(r"D:\nao ha\jogo.iso"), "iso"), Decisao::Oferecer(r"D:\nao ha\jogo.iso".into()));
}

#[test]
fn as_medidas_servem_em_toda_tela() {
    for (tela, altura) in [((1280., 720.), 40), ((1920., 1080.), 60), ((3840., 2160.), 120), ((1080., 1920.), 60)] {
        for grade in [false, true] {
            let m = Medidas::novas(altura, (tela.0, tela.1 - altura as f32), grade);
            assert!(m.w <= tela.0 && m.h < tela.1 - altura as f32 && m.lista.w > 200. && m.lista.h > m.linha * 2., "{tela:?} {m:?}");
            assert!(m.trilha.w > 100. && m.trilha.right() <= m.busca.x && m.busca.right() < m.w, "{tela:?}");
            // A última linha inteira encosta no fim, mesmo na centésima milésima.
            for n in [0, 1, m.colunas * 3, 100_000] {
                let fim = m.fim(n);
                assert!(m.a_vista(n, fim).end == n && m.a_vista(n, usize::MAX / 1000).end == n);
                if n > 0 {
                    assert_eq!(m.rolar_ate(n, fim, n - 1), fim);
                    assert_eq!(m.rolar_ate(n, fim, 0), 0);
                }
                assert_eq!(m.rolagem_em(n, 1e9), fim);
                assert_eq!(m.rolagem_em(n, -1e9), 0);
            }
        }
    }
}

/* ---------------- na área separada ---------------- */

fn bombear(ms: u64) {
    let ate = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < ate {
        passar();
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn passar() {
    let mut m = MSG::default();
    unsafe {
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
}
/// Até `f`, sem dormir: mede o tempo de verdade.
#[track_caller]
fn ate(f: impl Fn(&Janela) -> bool) -> Duration {
    let t = Instant::now();
    while !com(|j| f(j)).unwrap_or(false) {
        passar();
        if t.elapsed() > Duration::from_secs(10) {
            let filas = CHEGARAM.lock().unwrap().len();
            panic!("não chegou: {filas} na fila, {:?}", com(|j| (j.a.chegou, j.a.lendo, j.a.leitura.is_some(), j.a.erro.clone(), j.total(), j.painel.cena.as_ref().map(|c| c.linhas.len()))));
        }
        std::hint::spin_loop();
    }
    t.elapsed()
}
fn pronta(j: &Janela) -> bool {
    j.a.chegou && !j.a.lendo && j.a.leitura.is_none()
}
fn ancora(w: i32, h: i32, altura: i32) -> Ancora {
    let k = altura;
    Ancora {
        barra: 0,
        tela: 0,
        tudo: RECT { left: 0, top: 0, right: w, bottom: h },
        faixa: RECT { left: 0, top: h - k, right: w, bottom: h },
        botao: w / 2,
        cores: crate::barra_console::cores_do_vidro(false),
        fechado: false,
        volta: 0,
    }
}
/// Abre em `p`, sem os lugares deste PC.
fn abrir_em(p: &Path, a: Ancora, fundo: Option<windows::UI::Composition::CompositionBrush>, grade: bool) {
    encerrar();
    let m = Memoria { abas: vec![Aba { aqui: Parada { caminho: p.into(), ..Default::default() }, ..Default::default() }], grade, ..Default::default() };
    let j = unsafe { Janela::nova(a, m, fundo) }.expect("a janela");
    let h = j.hwnd;
    JANELA.with(|c| *c.borrow_mut() = Some(j));
    ABERTO.store(h.0 as usize, Ordering::Release);
    com(|j| {
        j.ler_pasta(None);
        j.repintar();
    });
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    com(|j| j.painel.entrar((500., 500.)));
}
fn separada() {
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    crate::covers::init_com();
}
fn raiz() -> PathBuf {
    PathBuf::from(std::env::var("MATRIX_MEDIR").expect("MATRIX_MEDIR: a pasta de teste"))
}
fn apertar(k: VIRTUAL_KEY) {
    let h = com(|j| j.hwnd).unwrap();
    unsafe { SendMessageW(h, WM_KEYDOWN, WPARAM(k.0 as usize), LPARAM(0)) };
}
fn escrever(s: &str) {
    let h = com(|j| j.hwnd).unwrap();
    s.encode_utf16().for_each(|c| {
        unsafe { SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0)) };
    });
}
fn clicar(o: Onde) {
    let (h, p) = com(|j| {
        let r = j.painel.cena.as_ref().unwrap().lugar(o).unwrap_or_else(|| panic!("{o:?} não se vê"));
        let (x, y) = (r.cx() + j.medidas.canto.0, r.cy() + j.medidas.canto.1);
        (j.hwnd, LPARAM(x as isize | (y as isize) << 16))
    })
    .unwrap();
    unsafe {
        for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
            SendMessageW(h, m, WPARAM(0), p);
        }
    }
}
fn na_tela_agora() -> Vec<String> {
    com(|j| j.painel.cena.as_ref().unwrap().linhas.iter().map(|l| l.1.nome.clone()).collect()).unwrap()
}
fn foco() -> Option<Onde> {
    com(|j| j.foco).unwrap()
}
fn aqui() -> PathBuf {
    com(|j| j.aqui().to_path_buf()).unwrap()
}

/// Uma árvore pequena, apagada no fim.
struct Arvore(PathBuf);
impl Arvore {
    fn nova(nome: &str) -> Arvore {
        let p = std::env::temp_dir().join(format!("matrix-janela-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        for d in ["Fotos", "Fotos/Viagem", "Jogos"] {
            std::fs::create_dir_all(p.join(d)).unwrap();
        }
        for n in 0..60 {
            std::fs::write(p.join("Fotos").join(format!("foto {n}.txt")), vec![0; n]).unwrap();
        }
        for n in ["nota.txt", "Ação.txt", "jogo.iso"] {
            std::fs::write(p.join(n), b"x").unwrap();
        }
        Arvore(p)
    }
}
impl Drop for Arvore {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Os três jeitos de mexer, na janela de verdade.
#[test]
#[ignore = "só na área de trabalho separada"]
fn a_janela_dos_arquivos_de_verdade() {
    use crate::input::{Direction, Kind};
    separada();
    motor::testes::sem_copia_de_seguranca();
    let r = Arvore::nova("uso");
    abrir_em(&r.0, ancora(1920, 1080, 60), None, false);
    ate(pronta);
    assert_eq!(na_tela_agora(), ["Fotos", "Jogos", "Ação.txt", "jogo.iso", "nota.txt"]);
    let direcao = |d| assert!(entrada(Kind::Move(d)).is_empty());

    // A lista e um aviso na mesma leva: a lista é desenhada assim mesmo.
    com(|j| {
        let (vez, certa) = (j.a.vez, j.a.ordem.clone());
        for ordem in [certa.iter().rev().copied().collect::<Vec<_>>(), certa] {
            let primeira = j.a.dados.nome(ordem[0] as usize);
            CHEGARAM.lock().unwrap().extend([(vez, Volta::Ordenada(ordem)), (vez, Volta::Aviso(Aviso::Mudou))]);
            j.chegou();
            assert_eq!(j.painel.cena.as_ref().unwrap().linhas[0].1.nome, primeira);
        }
    });

    // O CONTROLE: anda, entra, pula página, volta, e o foco volta para onde estava.
    direcao(Direction::Down);
    assert_eq!(foco(), Some(Onde::Item(0)));
    assert!(entrada(Kind::Accept).is_empty());
    ate(pronta);
    assert_eq!(aqui(), r.0.join("Fotos"));
    assert_eq!(foco(), Some(Onde::Item(0)));
    entrada(Kind::FilterNext);
    let pagina = com(|j| (j.medidas.inteiras(), j.rolagem())).unwrap();
    assert_eq!((foco(), pagina.1), (Some(Onde::Item(pagina.0)), pagina.0));
    for _ in 0..9 {
        entrada(Kind::Pagina(true));
    }
    assert_eq!(foco(), Some(Onde::Item(60)), "sessenta fotos e uma pasta");
    entrada(Kind::Back);
    ate(pronta);
    assert_eq!((aqui(), foco()), (r.0.clone(), Some(Onde::Item(0))));
    // X troca a ordem; Menu faz uma aba; os ombros passam entre elas; B fecha a aba e só depois a janela.
    entrada(Kind::Alternate);
    assert_eq!(com(|j| j.m.ordem), Some(Ordem::Tipo));
    (0..3).for_each(|_| drop(entrada(Kind::Alternate)));
    entrada(Kind::Menu);
    ate(pronta);
    assert_eq!(com(|j| (j.m.abas.len(), j.m.aba)), Some((2, 1)));
    entrada(Kind::TabNext);
    ate(pronta);
    assert_eq!(com(|j| j.m.aba), Some(0));
    // Y pede o teclado, e enquanto ele está aberto os botões são dele.
    entrada(Kind::Search);
    assert!(teclado_pedido() && !teclado_pedido() && digitando());
    escrever("nota");
    assert_eq!(na_tela_agora(), ["nota.txt"]);
    assert!(entrada(Kind::Accept).is_empty() && aberto());
    apertar(VK_RETURN);
    assert_eq!(foco(), Some(Onde::Item(0)), "Enter no teclado leva ao achado, e não abre");
    teclado_esta(false);
    assert!(!digitando() && entrada(Kind::Back).is_empty() && com(|j| j.busca == "nota").unwrap(), "o B que fechou o teclado não limpa a busca");
    bombear(250);
    // A abre o arquivo: o pedido sai com o caminho certo, e a janela fecha.
    assert_eq!(entrada(Kind::Accept), [Acao::AbrirArquivo { caminho: r.0.join("nota.txt"), tela: 0 }]);
    assert!(!aberto());

    // O TECLADO E O MOUSE.
    abrir_em(&r.0, ancora(1920, 1080, 60), None, false);
    ate(pronta);
    clicar(Onde::Item(0));
    assert_eq!((foco(), aqui()), (Some(Onde::Item(0)), r.0.clone()), "um clique só escolhe");
    clicar(Onde::Item(0));
    ate(pronta);
    assert_eq!(aqui(), r.0.join("Fotos"));
    clicar(Onde::Voltar);
    ate(pronta);
    clicar(Onde::Avancar);
    ate(pronta);
    assert_eq!(aqui(), r.0.join("Fotos"));
    clicar(Onde::Coluna(3));
    assert_eq!(na_tela_agora()[1], "foto 59.txt", "o maior primeiro");
    clicar(Onde::Coluna(3));
    assert_eq!(na_tela_agora()[1], "foto 0.txt");
    clicar(Onde::Coluna(0));
    apertar(VK_END);
    assert_eq!(foco(), Some(Onde::Item(60)));
    clicar(Onde::Subir);
    ate(pronta);
    assert_eq!((aqui(), foco()), (r.0.clone(), Some(Onde::Item(0))), "subiu, com a pasta de onde se veio em foco");
    clicar(Onde::Modo);
    assert!(com(|j| j.medidas.grade && j.medidas.colunas > 3).unwrap());
    clicar(Onde::Modo);
    escrever("acao");
    assert_eq!(na_tela_agora(), ["Ação.txt"]);
    apertar(VK_ESCAPE);
    assert_eq!(na_tela_agora().len(), 5);
    escrever(&r.0.join("Fotos").to_string_lossy());
    apertar(VK_RETURN);
    ate(pronta);
    assert_eq!(aqui(), r.0.join("Fotos"), "um caminho digitado");
    clicar(Onde::Voltar);
    ate(pronta);

    // A pasta muda por fora: a lista muda sozinha, e o foco segue no mesmo arquivo.
    clicar(Onde::Item(4));
    std::fs::write(r.0.join("Aaa.txt"), b"x").unwrap();
    let levou = ate(|j| j.total() == 6);
    eprintln!("um arquivo novo apareceu em {:.0} ms", levou.as_secs_f64() * 1e3);
    assert_eq!(foco(), Some(Onde::Item(5)));

    // A imagem de disco pergunta antes, e o que não mexe em nada vem primeiro.
    bombear(20);
    let iso = com(|j| j.achar(std::ffi::OsStr::new("jogo.iso"))).unwrap().unwrap();
    clicar(Onde::Item(iso));
    clicar(Onde::Item(iso));
    ate(|j| j.pergunta.is_some());
    assert_eq!(foco(), Some(Onde::Botao(0)));
    clicar(Onde::Botao(2));
    assert!(com(|j| j.pergunta.is_none()).unwrap() && aberto());
    crate::barra_console::cliques();
    clicar(Onde::Item(iso));
    clicar(Onde::Item(iso));
    ate(|j| j.pergunta.is_some());
    clicar(Onde::Botao(1));
    assert!(matches!(&crate::barra_console::cliques()[..], [Acao::InstalarArquivo { titulo, setup }] if titulo == "jogo" && setup.ends_with("jogo.iso")));

    // Uma que não abre diz por quê; e a que some também.
    escrever(r"C:\System Volume Information");
    apertar(VK_RETURN);
    ate(|j| j.a.erro.is_some());
    assert_eq!(com(|j| j.a.erro.clone()), Some(Some(Erro::SemPermissao)));
    clicar(Onde::Voltar);
    ate(pronta);
    let some = r.0.join("Jogos");
    com(|j| {
        j.ir(some.clone(), false);
        j.repintar();
    });
    ate(pronta);
    bombear(100);
    std::fs::remove_dir(&some).unwrap();
    ate(|j| j.a.erro == Some(Erro::NaoExiste));
    std::fs::create_dir(&some).unwrap();
    apertar(VK_F5);
    ate(pronta);
    assert!(com(|j| j.a.erro.is_none()).unwrap());
    fechar();
    bombear(600);
    assert!(JANELA.with(|j| j.borrow().is_none()) && MEMORIA.with(|m| m.borrow().abas[0].aqui.caminho == some), "fechada, só os caminhos ficam");
}

/// Um disco de mentira (`subst`) que sai com a pasta aberta.
#[test]
#[ignore = "só na área de trabalho separada"]
fn o_disco_que_sai_nao_trava() {
    use windows::Win32::Storage::FileSystem::{DefineDosDeviceW, GetLogicalDrives, DDD_REMOVE_DEFINITION, DEFINE_DOS_DEVICE_FLAGS};
    separada();
    let r = Arvore::nova("disco");
    let livre = (0..26u32).rev().find(|n| unsafe { GetLogicalDrives() } & 1 << n == 0).unwrap();
    let letra = HSTRING::from(format!("{}:", (b'A' + livre as u8) as char));
    let alvo = HSTRING::from(r.0.as_os_str());
    unsafe { DefineDosDeviceW(DEFINE_DOS_DEVICE_FLAGS(0), &letra, &alvo).unwrap() };
    abrir_em(Path::new(&format!(r"{letra}\")), ancora(1920, 1080, 60), None, false);
    ate(pronta);
    assert_eq!(na_tela_agora().len(), 5);
    unsafe { DefineDosDeviceW(DDD_REMOVE_DEFINITION, &letra, &alvo).unwrap() };
    let t = Instant::now();
    clicar(Onde::Item(0));
    clicar(Onde::Item(0));
    assert!(t.elapsed() < Duration::from_millis(100), "a tela não espera o disco");
    ate(|j| j.a.erro.is_some());
    assert!(matches!(com(|j| j.a.erro.clone()).unwrap(), Some(Erro::NaoExiste | Erro::SemDisco)));
    encerrar();
}

/* ---------------- as medidas ---------------- */

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
fn resumo(nome: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    eprintln!("{nome:<58} mediana {:>8.2}  pior {:>8.2}  ({} vezes)", v[v.len() / 2], v[v.len() - 1], v.len());
}
fn privada() -> f64 {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    let n = std::mem::size_of_val(&c) as u32;
    unsafe { assert!(K32GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, n).as_bool()) };
    c.PrivateUsage as f64 / 1048576.
}

/// Do pedido à primeira linha desenhada e à lista completa, na janela de verdade; o que custa cada passo da
/// roda; e a memória. A pasta é a de `medir_o_motor`.
#[test]
#[ignore = "mede, na área de trabalho separada"]
fn medir_a_janela() {
    separada();
    let raiz = raiz();
    let tela = || ancora(3840, 2160, 120);
    // Aquece o que é de uma vez por programa (letras, compositor).
    abrir_em(&raiz.join("100"), tela(), None, false);
    ate(pronta);
    bombear(1500);
    encerrar();
    bombear(1500);
    let fechada = privada();
    for n in ["100", "10000", "100000"] {
        let p = raiz.join(n);
        let (mut abre, mut primeira, mut tudo) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..15 {
            encerrar();
            let t = Instant::now();
            abrir_em(&p, tela(), None, false);
            abre.push(ms(t.elapsed()));
            ate(|j| j.painel.cena.as_ref().is_some_and(|c| !c.linhas.is_empty()));
            primeira.push(ms(t.elapsed()));
            ate(pronta);
            tudo.push(ms(t.elapsed()));
        }
        resumo(&format!("{n}: abrir a janela, na thread da tela (ms)"), abre);
        resumo(&format!("{n}: até a primeira linha desenhada (ms)"), primeira);
        resumo(&format!("{n}: até a lista completa, em ordem (ms)"), tudo);
        bombear(800);
        let h = com(|j| j.hwnd).unwrap();
        let roda = |v: i16| {
            let t = Instant::now();
            unsafe { SendMessageW(h, WM_MOUSEWHEEL, WPARAM((v as u16 as usize) << 16), LPARAM(0)) };
            ms(t.elapsed())
        };
        let (mut passos, mut voltas) = (Vec::new(), Vec::new());
        for i in 0..300 {
            passos.push(roda(if i % 100 < 90 { -120 } else { 120 }));
            // O que chega no meio (ícones) também é da thread da tela.
            let t = Instant::now();
            passar();
            voltas.push(ms(t.elapsed()));
            std::thread::sleep(Duration::from_millis(3));
        }
        resumo(&format!("{n}: um passo da roda, 3 linhas (ms)"), passos);
        resumo(&format!("{n}: as mensagens entre um passo e outro (ms)"), voltas);
        let mut pulos = Vec::new();
        for i in 0..60u32 {
            let t = Instant::now();
            com(|j| {
                let fim = j.medidas.fim(j.total());
                j.aba().aqui.rolagem = fim * (i * 37 % 60) as usize / 60;
                j.repintar();
            });
            pulos.push(ms(t.elapsed()));
            bombear(5);
        }
        resumo(&format!("{n}: um pulo de longe pela barra (ms)"), pulos);
        let mut letras = Vec::new();
        for _ in 0..10 {
            for c in ["f", "o", "t", "\u{8}", "\u{8}", "\u{8}"] {
                let t = Instant::now();
                escrever(c);
                letras.push(ms(t.elapsed()));
            }
        }
        resumo(&format!("{n}: uma letra na busca (ms)"), letras);
        bombear(500);
        let aberta = privada();
        encerrar();
        bombear(1500);
        eprintln!("{n}: memória privada: antes {fechada:.1} MB, aberta {aberta:.1} MB, fechada {:.1} MB", privada());
    }
    // Quanto disso é do tamanho da tela.
    for (w, h, barra) in [(1280, 720, 40), (1920, 1080, 60), (3840, 2160, 120)] {
        abrir_em(&raiz.join("100"), ancora(w, h, barra), None, false);
        ate(pronta);
        bombear(1000);
        eprintln!("{w}x{h}: memória privada aberta {:.1} MB", privada());
        // O que cresce com o uso, e se para de crescer.
        let janela = com(|j| j.hwnd).unwrap();
        for volta in 1..=4 {
            for i in 0..100 {
                unsafe { SendMessageW(janela, WM_MOUSEWHEEL, WPARAM((if i % 50 < 25 { -120i16 } else { 120 } as u16 as usize) << 16), LPARAM(0)) };
                bombear(3);
            }
            let rolou = privada();
            for c in ["f", "o", "\u{8}", "\u{8}"].repeat(5) {
                escrever(c);
                bombear(3);
            }
            let buscou = privada();
            bombear(1500);
            eprintln!("{w}x{h}: volta {volta}: rolou {rolou:.1} MB, buscou {buscou:.1} MB, parada {:.1} MB", privada());
        }
        encerrar();
        bombear(1000);
    }
}

/// O Explorer na mesma pasta: o controle de lista dele (`IExplorerBrowser`), hospedado aqui, na mesma área
/// que ninguém vê. É a parte dele que se compara; a janela em volta fica de fora, a favor dele.
#[test]
#[ignore = "mede, na área de trabalho separada"]
fn medir_o_explorer() {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::UI::Shell::*;
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    let raiz = raiz();
    unsafe {
        let _ = OleInitialize(None);
        let dona = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP | WS_CLIPCHILDREN, 100, 100, 2640, 1720, None, None, None, None).unwrap();
        let _ = ShowWindow(dona, SW_SHOWNOACTIVATE);
        let antes = privada();
        for n in ["100", "100", "10000", "100000"] {
            let quantos: i32 = n.parse().unwrap();
            let nome = HSTRING::from(raiz.join(n).as_os_str());
            let (mut primeira, mut tudo, mut maior) = (Vec::new(), Vec::new(), 0f64);
            for rodada in 0..(if quantos > 50_000 { 5 } else { 11 }) {
                let t = Instant::now();
                let e: IExplorerBrowser = CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER).unwrap();
                let r = RECT { left: 0, top: 0, right: 2640, bottom: 1720 };
                let f = FOLDERSETTINGS { ViewMode: FVM_DETAILS.0 as u32, fFlags: FWF_NOWEBVIEW.0 as u32 };
                e.Initialize(dona, &r, Some(&f)).unwrap();
                let mut pidl = std::ptr::null_mut();
                SHParseDisplayName(&nome, None, &mut pidl, 0, None).unwrap();
                e.BrowseToIDList(pidl, 0).unwrap();
                let mut um = None;
                let fim = loop {
                    passar();
                    let ha = e.GetCurrentView::<IFolderView>().and_then(|v| v.ItemCount(SVGIO_ALLVIEW)).unwrap_or(0);
                    if ha > 0 {
                        um.get_or_insert(t.elapsed());
                    }
                    if ha >= quantos {
                        break t.elapsed();
                    }
                    assert!(t.elapsed() < Duration::from_secs(30), "o Explorer não acabou: {ha}");
                };
                maior = maior.max(privada());
                let _ = e.Destroy();
                windows::Win32::System::Com::CoTaskMemFree(Some(pidl as _));
                if rodada > 0 {
                    primeira.push(ms(um.unwrap()));
                    tudo.push(ms(fim));
                }
                bombear(50);
            }
            resumo(&format!("Explorer {n}: até ter o primeiro item (ms)"), primeira);
            resumo(&format!("Explorer {n}: até ter todos (ms)"), tudo);
            bombear(1000);
            eprintln!("Explorer {n}: memória privada: antes {antes:.1} MB, a maior {maior:.1} MB, depois {:.1} MB", privada());
        }
        let _ = DestroyWindow(dona);
    }
}

/* ---------------- as fotos ---------------- */

/// O que o compositor do Windows mostra deste desenho.
fn fotografar(v: &windows::UI::Composition::Visual, w: u32, h: u32) -> Vec<u8> {
    use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
    use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
    unsafe {
        let (mut dev, mut ctx) = (None, None);
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)).unwrap();
        let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
        let rt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dev.cast::<IDXGIDevice>().unwrap()).unwrap().cast().unwrap();
        let item = GraphicsCaptureItem::CreateFromVisual(v).unwrap();
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&rt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, windows::Graphics::SizeInt32 { Width: w as i32, Height: h as i32 }).unwrap();
        let s = pool.CreateCaptureSession(&item).unwrap();
        s.StartCapture().unwrap();
        let t = Instant::now();
        let mut ultimo = None;
        // O primeiro quadro pode vir antes do desenho todo: vale o último de um segundo.
        while t.elapsed() < Duration::from_millis(1000) || ultimo.is_none() {
            passar();
            if let Ok(f) = pool.TryGetNextFrame() {
                ultimo = Some(f);
            }
            assert!(t.elapsed() < Duration::from_secs(10), "o compositor não entregou quadro");
            std::thread::sleep(Duration::from_millis(5));
        }
        let tex: ID3D11Texture2D = ultimo.unwrap().Surface().unwrap().cast::<IDirect3DDxgiInterfaceAccess>().unwrap().GetInterface().unwrap();
        let mut d = D3D11_TEXTURE2D_DESC::default();
        tex.GetDesc(&mut d);
        (d.Usage, d.BindFlags, d.CPUAccessFlags, d.MiscFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0);
        let mut copia = None;
        dev.CreateTexture2D(&d, None, Some(&mut copia)).unwrap();
        let copia = copia.unwrap();
        ctx.CopyResource(&copia, &tex);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&copia, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h.min(d.Height) {
            let l = std::slice::from_raw_parts((m.pData as *const u8).add((y * m.RowPitch) as usize), (w.min(d.Width) * 4) as usize);
            px.extend(l.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]));
        }
        ctx.Unmap(&copia, 0);
        let _ = s.Close();
        let _ = pool.Close();
        px
    }
}

/// Lugares e discos de mentira: a foto não leva nada deste PC.
fn de_mentira() -> Vec<Lugar> {
    let l = |grupo, nome: &str, caminho: &str, sinal, espaco| Lugar { grupo, nome: nome.into(), caminho: caminho.into(), sinal, espaco };
    vec![
        l(Grupo::Seus, "Área de trabalho", r"X:\a", "\u{E8FC}", None),
        l(Grupo::Seus, "Downloads", r"X:\b", "\u{E896}", None),
        l(Grupo::Seus, "Documentos", r"X:\c", "\u{E8A5}", None),
        l(Grupo::Seus, "Imagens", r"X:\d", "\u{E8B9}", None),
        l(Grupo::Seus, "Vídeos", r"X:\e", "\u{E714}", None),
        l(Grupo::DoMatrix, "Jogos", r"X:\f", "\u{E7FC}", None),
        l(Grupo::DoMatrix, "Saves da nuvem", r"X:\g", "\u{E753}", None),
        l(Grupo::DoMatrix, "Capturas", r"X:\h", "\u{E722}", None),
        l(Grupo::Discos, "Windows (C:)", r"X:\i", "\u{EDA2}", Some((412 << 30, 1862 << 30))),
        l(Grupo::Discos, "Jogos (D:)", r"X:\j", "\u{EDA2}", Some((38 << 30, 3725 << 30))),
        l(Grupo::Discos, "Removível (E:)", r"X:\k", "\u{E88E}", None),
    ]
}

/// MATRIX_FOTOS=pasta: a janela de verdade, com arquivos e lugares de mentira, em cada tamanho de tela.
#[test]
#[ignore = "fotografa, na área de trabalho separada"]
fn fotos_dos_arquivos() {
    separada();
    motor::testes::sem_copia_de_seguranca();
    let destino = PathBuf::from(std::env::var("MATRIX_FOTOS").unwrap());
    std::fs::create_dir_all(&destino).unwrap();
    let r = std::env::temp_dir().join(format!("Fotos do Matrix {}", std::process::id()));
    let p = r.join("Viagem de verão").join("Praia");
    for d in ["Antigas", "Capturas do jogo", "Vídeos"] {
        std::fs::create_dir_all(p.join(d)).unwrap();
    }
    for n in 0..40u32 {
        let cor = |x: u32, y: u32| [(x * 255 / 320) as u8, (n * 6) as u8 + 10, (y * 255 / 200) as u8, 255];
        let px: Vec<u8> = (0..200).flat_map(|y| (0..320).flat_map(move |x| cor(x, y))).collect();
        std::fs::write(p.join(format!("foto {n}.png")), crate::cartuchos_arte::png(320, 200, &px)).unwrap();
    }
    for (n, t) in [("Roteiro & dicas.txt", 1200), ("setup.exe", 90_000), ("Um nome comprido demais para caber na coluna do nome sem ser cortado com reticências no fim, porque continua muito além do que a tela mostra.docx", 5 << 20), ("trilha sonora.mp3", 3 << 20), ("jogo.iso", 1000), ("arquivos.zip", 40_000)] {
        std::fs::write(p.join(n), vec![0u8; t]).unwrap();
    }
    std::fs::create_dir_all(r.join("Vazia")).unwrap();
    for (w, h, altura) in [(1280, 720, 40), (1920, 1080, 60), (3840, 2160, 120)] {
        let foto = |nome: &str, caminho: &Path, grade: bool, mexer: &dyn Fn(&mut Janela)| {
            let gfx = crate::barra_vidro::compositor().unwrap();
            // Um papel de parede de mentira atrás do vidro.
            let folha = gfx.layer().unwrap();
            folha
                .paint(w as f32, h as f32, 1., |p| {
                    use crate::smooth::{cores::rgb, rect};
                    for i in 0..24 {
                        p.fill(rect(0., h as f32 / 24. * i as f32, w as f32, h as f32 / 24. + 1.), 0., rgb(0x3a2418).mix(rgb(0x1c3a5c), i as f32 / 23.));
                    }
                })
                .unwrap();
            abrir_em(caminho, ancora(w, h, altura), Some(folha.brush().cast().unwrap()), grade);
            com(|j| {
                j.lugares = de_mentira();
                j.repintar();
            });
            ate(pronta);
            com(|j| {
                mexer(j);
                j.repintar();
            });
            let t = Instant::now();
            while com(|j| j.icones.faltam()).unwrap() > 0 && t.elapsed() < Duration::from_secs(15) {
                bombear(50);
            }
            bombear(700);
            let (v, m) = com(|j| (j.painel.raiz().unwrap(), j.medidas)).unwrap();
            let (fw, fh) = (m.janela.0 as u32, m.janela.1 as u32);
            let px = fotografar(&v, fw, fh);
            std::fs::write(destino.join(format!("{nome}-{w}x{h}.png")), crate::cartuchos_arte::png(fw, fh, &px)).unwrap();
            encerrar();
        };
        foto("lista-controle", &p, false, &|j| {
            j.controle = true;
            j.foco = Some(Onde::Item(3));
            let outra = Aba { aqui: Parada { caminho: r.join("Viagem de verão"), ..Default::default() }, ..Default::default() };
            j.m.abas.push(outra);
        });
        // O fim da lista, com o nome que não cabe.
        foto("lista-mouse", &p, false, &|j| {
            j.controle = false;
            j.aba().aqui.rolagem = 999;
            j.limitar();
            let r = j.medidas.a_vista(j.total(), j.rolagem());
            j.ponto = Some((j.medidas.lista.x + 200., j.medidas.lista.y + j.medidas.linha * 3.5));
            assert!(r.end == j.total());
        });
        foto("cartoes", &p, true, &|j| {
            j.controle = true;
            j.foco = Some(Onde::Item(5));
        });
        foto("vazia", &r.join("Vazia"), false, &|_| ());
        foto("sem-permissao", Path::new(r"C:\System Volume Information"), false, &|_| ());
        foto("pergunta", &p, false, &|j| {
            j.controle = true;
            j.pergunta = Some(p.join("jogo.iso"));
            j.foco = Some(Onde::Botao(0));
        });
        foto("busca", &p, false, &|j| j.buscar("nada disto".into()));
    }
    let _ = std::fs::remove_dir_all(&r);
}
