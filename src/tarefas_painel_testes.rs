//! Nada aqui fecha um programa de verdade: os alvos são processos de mentira, e o painel só abre na área separada.
use super::*;
use crate::processo_de_mentira::{Filho, PAPEL, PASTA};

fn l(exe: &str, cpu: f32, ram: u64, placa: f32) -> Linha {
    Linha { p: Programa { nome: exe.into(), exe: exe.into(), cpu, memoria: ram, quem: vec![Quem { pid: 1, criado: 1 }], pids: vec![1], ..Default::default() }, placa, ..Default::default() }
}
fn nomes(v: &[Linha]) -> Vec<&str> {
    v.iter().map(|l| l.p.exe.as_str()).collect()
}

#[test]
fn a_coluna_escolhida_manda_e_apontando_ninguem_sai_do_lugar() {
    let mut v = vec![l("a", 1., 30, 0.), l("b", 9., 10, 0.), l("c", 1., 40, 5.)];
    ordenar(&mut v, Ordem::Processador, None);
    assert_eq!(nomes(&v), ["b", "c", "a"], "empate no processador: a memória");
    ordenar(&mut v, Ordem::Memoria, None);
    assert_eq!(nomes(&v), ["c", "a", "b"]);
    ordenar(&mut v, Ordem::Placa, None);
    assert_eq!(nomes(&v), ["c", "a", "b"]);
    v.push(l("novo", 99., 99, 99.));
    ordenar(&mut v, Ordem::Processador, Some(&["a".into(), "b".into(), "saiu".into(), "c".into()]));
    assert_eq!(nomes(&v), ["a", "b", "c", "novo"]);
    assert_eq!((Ordem::Processador.vizinha(-1), Ordem::Placa.vizinha(1)), (Ordem::Placa, Ordem::Processador));
}

#[test]
fn a_placa_soma_por_motor_e_vale_o_mais_ocupado() {
    let (a, b) = (Quem { pid: 1, criado: 1 }, Quem { pid: 2, criado: 1 });
    let mut r = Resumo { programas: vec![Programa { exe: "x.exe".into(), quem: vec![a, b], pids: vec![1, 2], ..Default::default() }], ..Default::default() };
    let usos = HashMap::from([(a, Uso { motores: vec![0.2, 0.1], memoria: 10 }), (b, Uso { motores: vec![0.05, 0.3], memoria: 5 }), (Quem { pid: 1, criado: 9 }, Uso { motores: vec![1.], memoria: 99 })]);
    let v = juntar(&mut r, &usos, &HashMap::from([(2, vec![(77, "Janela".into())])]));
    assert_eq!((v[0].placa, v[0].na_placa, v[0].janelas.clone()), (40., 15, vec![(77, b)]));
}

#[test]
fn o_que_nao_se_encerra() {
    let com = |exe: &str, protegido| Linha { p: Programa { exe: exe.into(), protegido, ..Default::default() }, ..Default::default() };
    assert!(com("navegador.exe", false).encerra());
    assert!(!com("navegador.exe", true).encerra() && !com("explorer.exe", false).encerra() && !com("csrss.exe", false).encerra());
    assert_eq!((por_cento(0.), por_cento(12.34)), ("0%".into(), "12,3%".into()));
}

/// Um programa de mentira com janela. "obedece": fecha com o X; "teima": não.
#[test]
#[ignore = "é a janela de mentira dos outros testes"]
fn janela_de_mentira() {
    let (Ok(papel), Some(pasta)) = (std::env::var(PAPEL), std::env::var_os(PASTA).map(std::path::PathBuf::from)) else { return };
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some());
    static PEDIDOS: AtomicUsize = AtomicUsize::new(0);
    static TEIMA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    TEIMA.store(papel == "teima", Ordering::Relaxed);
    unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if m == WM_CLOSE {
            PEDIDOS.fetch_add(1, Ordering::Relaxed);
            if TEIMA.load(Ordering::Relaxed) {
                return LRESULT(0);
            }
        }
        if m == WM_DESTROY {
            PostQuitMessage(0);
        }
        DefWindowProcW(h, m, wp, lp)
    }
    unsafe {
        let i = GetModuleHandleW(None).unwrap();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: i.into(), lpszClassName: w!("matrix-mentira"), ..Default::default() });
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("matrix-mentira"), &HSTRING::from(format!("Janela que {papel}")), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 50, 50, 300, 200, None, None, i, None).unwrap();
        std::fs::write(pasta.join("janela"), (h.0 as usize).to_string()).unwrap();
        let mut m = MSG::default();
        SetTimer(h, 1, 50, None);
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
            std::fs::write(pasta.join("pedidos"), PEDIDOS.load(Ordering::Relaxed).to_string()).unwrap();
        }
    }
}

fn bombear(ms: u64) {
    let ate = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < ate {
        let mut m = MSG::default();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn bombear_ate(o_que: &str, f: impl Fn() -> bool) {
    let ate = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < ate, "não aconteceu: {o_que}");
        bombear(20);
    }
}

fn medida(nome: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    eprintln!("{nome}: mediana {:.2} ms, pior {:.2} ({} vezes)", v[v.len() / 2], v[v.len() - 1], v.len());
}

/// Milissegundos de processador do teste até aqui, contados em ciclos: o relógio dos processos anda de 15,6 em
/// 15,6 ms, grosso demais para dizer quanto custa ficar parado.
fn gasto() -> f64 {
    static POR_MS: std::sync::LazyLock<f64> = std::sync::LazyLock::new(|| unsafe {
        let (c, t) = (std::arch::x86_64::_rdtsc(), Instant::now());
        std::thread::sleep(Duration::from_millis(200));
        (std::arch::x86_64::_rdtsc() - c) as f64 / (t.elapsed().as_secs_f64() * 1e3)
    });
    let por_ms = *POR_MS;
    let mut c = 0;
    unsafe { windows::Win32::System::WindowsProgramming::QueryProcessCycleTime(windows::Win32::System::Threading::GetCurrentProcess(), &mut c).unwrap() };
    c as f64 / por_ms
}

/// O vidro inteiro num arquivo, tirado do compositor: nada passa pela tela.
unsafe fn foto(arquivo: &std::path::Path) -> Result<()> {
    use windows::Graphics::Capture::*;
    use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat};
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::*;
    let (raiz, w, h) = com(|p| (p.raiz.clone(), p.janela.right - p.janela.left, p.janela.bottom - p.janela.top)).unwrap();
    raiz.SetSize(windows::Foundation::Numerics::Vector2 { X: w as f32, Y: h as f32 })?;
    let (mut d, mut ctx) = (None, None);
    D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d), None, Some(&mut ctx))?;
    let (d, ctx): (ID3D11Device, ID3D11DeviceContext) = (d.unwrap(), ctx.unwrap());
    let dev: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&d.cast::<IDXGIDevice>()?)?.cast()?;
    let item = GraphicsCaptureItem::CreateFromVisual(&raiz)?;
    let fila = Direct3D11CaptureFramePool::CreateFreeThreaded(&dev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, item.Size()?)?;
    let s = fila.CreateCaptureSession(&item)?;
    s.StartCapture()?;
    let ate = Instant::now() + Duration::from_secs(5);
    let q = loop {
        if let Ok(q) = fila.TryGetNextFrame() {
            break q;
        }
        if Instant::now() > ate {
            return Err(Error::new(E_FAIL, "o compositor não entregou a imagem"));
        }
        bombear(10);
    };
    let t: ID3D11Texture2D = q.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
    let mut e = D3D11_TEXTURE2D_DESC::default();
    t.GetDesc(&mut e);
    (e.Usage, e.BindFlags, e.CPUAccessFlags, e.MiscFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0);
    let mut c = None;
    d.CreateTexture2D(&e, None, Some(&mut c))?;
    let c = c.unwrap();
    ctx.CopyResource(&c, &t);
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    ctx.Map(&c, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
    // BMP de 32 bits, de cima para baixo.
    let mut a = Vec::from(*b"BM");
    for n in [54 + e.Width * e.Height * 4, 0, 54, 40, e.Width] {
        a.extend(n.to_le_bytes());
    }
    a.extend((-(e.Height as i32)).to_le_bytes());
    a.extend(1u16.to_le_bytes());
    a.extend(32u16.to_le_bytes());
    a.extend([0u8; 24]);
    for y in 0..e.Height as usize {
        a.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), e.Width as usize * 4));
    }
    ctx.Unmap(&c, 0);
    std::fs::write(arquivo, a).unwrap();
    let _ = s.Close();
    Ok(())
}

/// `python -I scripts/area-separada.py saida.txt <teste>.exe --ignored --exact tarefas_painel::tests::o_painel_de_verdade --nocapture`
/// Com `MATRIX_FOTOS`, guarda as fotos naquela pasta.
#[test]
#[ignore = "só na área de trabalho separada"]
fn o_painel_de_verdade() {
    use crate::barra_console as barra;
    use crate::input::{Direction, Kind};
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    const JANELA: &str = "tarefas_painel::tests::janela_de_mentira";
    let obedece = Filho::no_teste("mentira-obedece", JANELA, "obedece");
    let teima = Filho::no_teste("mentira-teima", JANELA, "teima");
    let sem_janela = Filho::novo("mentira-gasta", "gasta");
    obedece.espera("janela");
    teima.espera("janela");
    let fotos = std::env::var_os("MATRIX_FOTOS").map(std::path::PathBuf::from);
    let fotografar = |nome: &str| {
        if let Some(f) = &fotos {
            match unsafe { foto(&f.join(nome)) } {
                Ok(()) => eprintln!("foto {nome}"),
                Err(e) => eprintln!("SEM FOTO {nome}: {e}"),
            }
        }
    };
    unsafe {
        crate::covers::init_com();
        let tela = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
        barra::atualizar(tela, true, false);
        bombear(500);
        let id = tela.0 as isize;
        let ancora = || barra::ancora_das_tarefas(id).expect("a barra é de vidro, com o botão das tarefas");
        // O clique no botão da barra vira o pedido.
        let a = ancora();
        let no_botao = LPARAM((a.botao - a.faixa.left) as isize | ((a.faixa.bottom - a.faixa.top) as isize / 2) << 16);
        for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            SendMessageW(HWND(a.barra as *mut _), m, WPARAM(0), no_botao);
        }
        assert_eq!(barra::cliques(), [barra::Acao::Tarefas(id)]);

        // A régua: o mesmo laço, com a barra na tela e o painel nunca aberto.
        bombear(1500);
        let parado = || {
            let (g, t) = (gasto(), Instant::now());
            bombear(10_000);
            (gasto() - g) / t.elapsed().as_secs_f64()
        };
        eprintln!("antes de abrir: {:.2} ms de processador por segundo", parado());

        let t = Instant::now();
        assert!(super::abrir(ancora()));
        eprintln!("abrir: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let h = com(|p| p.hwnd).unwrap();
        assert!(aberto() && e_ele(h.0 as usize) && na_tela(id) && IsWindowVisible(h).as_bool());
        bombear_ate("a primeira leitura", || com(|p| p.lista.len() > 10).unwrap());
        bombear_ate("o gastador no alto", || com(|p| p.indice("mentira-gasta.exe").is_some_and(|i| p.lista[i].p.cpu > 1. && i < 6)).unwrap());
        bombear(1500);
        fotografar("1-aberto.bmp");

        // O controle: descer até cada um dos de mentira, sem que a lista ande debaixo do dedo.
        let ir_ate = |chave: &str| {
            entrada(Kind::Move(Direction::Down));
            for _ in 0..300 {
                let (de, para) = com(|p| (p.em_foco(), p.indice(chave).expect("está na lista"))).unwrap();
                if de == para {
                    break;
                }
                entrada(Kind::Move(if de < para { Direction::Down } else { Direction::Up }));
            }
            assert_eq!(com(|p| (p.foco.clone(), p.a_vista().contains(&p.em_foco()))).unwrap(), (Some(chave.to_string()), true));
        };
        let recado = || com(|p| p.recado.clone()).unwrap();
        let armado = || com(|p| p.armado.as_ref().map(|a| a.chave.clone())).unwrap();

        // O que obedece fecha com o primeiro aperto.
        ir_ate("mentira-obedece.exe");
        entrada(Kind::Accept);
        assert_eq!(armado().as_deref(), Some("mentira-obedece.exe"));
        bombear_ate("a janela obediente fechar", || obedece.morreu_em(0));
        bombear_ate("ela sair da lista", || com(|p| p.indice("mentira-obedece.exe").is_none()).unwrap());
        assert!(armado().is_none());

        // O que teima recebe o pedido, e só acaba com o segundo.
        ir_ate("mentira-teima.exe");
        entrada(Kind::Accept);
        entrada(Kind::Accept);
        bombear_ate("o pedido chegar", || teima.espera("pedidos") == "1");
        bombear(300);
        assert!(teima.vivo(), "dois toques seguidos são um só");
        fotografar("2-armado.bmp");
        // O B desiste sem fechar o painel; andar também desiste.
        entrada(Kind::Back);
        assert!(aberto() && armado().is_none());
        entrada(Kind::Accept);
        bombear(600);
        entrada(Kind::Move(Direction::Down));
        assert!(armado().is_none());
        entrada(Kind::Move(Direction::Up));
        ir_ate("mentira-teima.exe");
        entrada(Kind::Accept);
        bombear(700);
        assert!(teima.vivo());
        entrada(Kind::Accept);
        bombear_ate("o segundo aperto encerrar", || teima.morreu_em(0));
        bombear_ate("o recado", || recado().contains("encerrado"));

        // Sem janela: o primeiro aperto só avisa.
        ir_ate("mentira-gasta.exe");
        entrada(Kind::Accept);
        assert!(recado().contains("não tem janela") && sem_janela.vivo());
        bombear(700);
        entrada(Kind::Accept);
        bombear_ate("encerrar o sem janela", || sem_janela.morreu_em(0));

        // Um do Windows: nem arma.
        com(|p| {
            let c = p.lista.iter().find(|l| l.p.exe.eq_ignore_ascii_case("csrss.exe")).expect("o csrss está sempre aberto").chave();
            p.usar(&c);
            assert!(p.armado.is_none() && p.recado.contains("não se encerra"));
        });

        // As colunas: LB/RB e o clique.
        entrada(Kind::TabNext);
        assert_eq!(com(|p| (p.ordem, p.topo, p.foco.is_none())).unwrap(), (Ordem::Memoria, 0, true));
        assert!(com(|p| p.lista.windows(2).all(|v| v[0].p.memoria >= v[1].p.memoria)).unwrap());
        fotografar("3-memoria.bmp");
        let na_coluna = com(|p| p.quadro(&Onde::Coluna(Ordem::Placa)).unwrap()).unwrap();
        let em = LPARAM(na_coluna.cx() as isize | (na_coluna.cy() as isize) << 16);
        for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
            SendMessageW(h, m, WPARAM(0), em);
        }
        assert_eq!(com(|p| (p.ordem, p.controle)).unwrap(), (Ordem::Placa, false));
        bombear(1200);
        fotografar("4-placa.bmp");
        // O mouse parado numa linha: a ordem espera.
        com(|p| p.sobre = Some(Onde::Programa(p.lista[2].chave())));
        assert!(com(|p| p.apontando()).unwrap());
        com(|p| p.sobre = None);
        assert!(!com(|p| p.apontando()).unwrap());
        // A roda, até o fim.
        let roda = |quanto: i16| { SendMessageW(h, WM_MOUSEWHEEL, WPARAM((quanto as u16 as usize) << 16), LPARAM(0)); };
        (0..200).for_each(|_| roda(-120));
        assert!(com(|p| p.topo == p.lista.len() - LINHAS).unwrap());
        (0..200).for_each(|_| roda(120));

        // Quanto custa aberto e parado.
        com(|p| p.trocar_ordem(Ordem::Processador));
        bombear(1000);
        let (g, pintou, t) = (gasto(), com(|p| p.pinturas).unwrap(), Instant::now());
        bombear(20_000);
        let s = t.elapsed().as_secs_f64();
        eprintln!("aberto por {s:.1} s: {:.2} ms de processador por segundo ({} pinturas)", (gasto() - g) / s, com(|p| p.pinturas).unwrap() - pintou);
        let l = com(|p| (p.lugar(), p.cena(), p.k)).unwrap();
        medida("uma pintura", (0..100).map(|_| { let t = Instant::now(); com(|p| p.folha.paint(l.0.w, l.0.h, 1., |x| pintar(x, &l.1, l.0, l.2, &p.fontes, &p.ancora.cores)).unwrap()); t.elapsed().as_secs_f64() * 1e3 }).collect());
        medida("um passo do controle", (0..40).map(|i| { let t = Instant::now(); entrada(Kind::Move(if i < 20 { Direction::Down } else { Direction::Up })); t.elapsed().as_secs_f64() * 1e3 }).collect());

        // Fechado, a leitura para e não sobra nada.
        assert!(armado().is_none());
        entrada(Kind::Back);
        assert!(!aberto());
        bombear(1500);
        assert!(!IsWindow(h).as_bool() && com(|_| ()).is_none(), "a janela e o painel se foram");
        eprintln!("fechado: {:.2} ms de processador por segundo", parado());

        // Abrir e fechar várias vezes, e perder a frente.
        medida("abrir de novo", (0..20).map(|i| { let t = Instant::now(); assert!(super::abrir(ancora())); let v = t.elapsed().as_secs_f64() * 1e3; bombear(if i % 2 == 0 { 30 } else { 400 }); super::fechar(); bombear(if i % 3 == 0 { 20 } else { 400 }); v }).collect());
        super::abrir(ancora());
        bombear(300);
        let h = com(|p| p.hwnd).unwrap();
        SendMessageW(h, WM_ACTIVATE, WPARAM(WA_INACTIVE as usize), LPARAM(0));
        assert!(!aberto());
        bombear(500);
        destruir();
        barra::destruir();
    }
}

/// O vidro com a leitura deste PC, contra o caminho de antes: só lê.
#[test]
#[ignore = "mede as leituras deste PC"]
fn mede_a_leitura_do_painel() {
    let mut l = Leituras::nova();
    let t = Instant::now();
    l.ler();
    eprintln!("a primeira leitura: {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
    medida("leitura completa (processos, disco, placa e janelas)", (0..100).map(|_| { std::thread::sleep(Duration::from_millis(50)); let t = Instant::now(); l.ler(); t.elapsed().as_secs_f64() * 1e3 }).collect());
}
