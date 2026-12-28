//! Só processos de mentira são mexidos: dos programas deste PC, no máximo se lê a lista.
use super::*;
use crate::processo_de_mentira::{Filho, PASTA};

const NADA: Marca = Marca { decide: 0, valor: 0 };
const ECO: Marca = Marca { decide: 1, valor: 1 };

fn marca(f: &Filho) -> Marca {
    unsafe { ler_marca(f.alca()) }.unwrap()
}
fn caderno(f: &Filho) -> Caderno {
    Caderno::abrir(f.pasta.join("modo-jogo.json"))
}
fn um(f: &Filho) -> Vec<(Quem, String)> {
    vec![(f.quem(), "mentira.exe".into())]
}

#[test]
fn poe_e_devolve_o_que_era() {
    let f = Filho::novo("mentira", "dorme");
    f.espera("pronto");
    let mut c = caderno(&f);
    assert_eq!(marca(&f), NADA);
    c.economizar(&um(&f));
    assert_eq!(marca(&f), ECO);
    assert!(c.arquivo.exists() && Caderno::abrir(c.arquivo.clone()).mexidos == c.mexidos, "o caderno está no disco");
    c.economizar(&um(&f));
    assert_eq!(c.mexidos.len(), 1, "uma vez só");
    c.devolver(|_| true);
    assert_eq!(marca(&f), NADA);
    assert!(c.mexidos.is_empty() && !c.arquivo.exists());
}

/// A outra marca (o relógio fino) de quem a pôs continua lá, na ida e na volta.
#[test]
fn a_marca_do_relogio_atravessa_inteira() {
    let f = Filho::novo("mentira", "dorme");
    f.espera("pronto");
    let relogio = Marca { decide: 4, valor: 4 };
    assert!(unsafe { por_marca(f.alca(), relogio) });
    let mut c = caderno(&f);
    c.economizar(&um(&f));
    assert_eq!(marca(&f), Marca { decide: 5, valor: 5 });
    c.devolver(|_| true);
    assert_eq!(marca(&f), relogio);
}

#[test]
fn quem_ja_decidiu_nao_e_mexido_e_quem_mudou_no_meio_fica_com_a_dele() {
    let f = Filho::novo("mentira", "dorme");
    f.espera("pronto");
    let mut c = caderno(&f);
    // Pediu para nunca ser economizado.
    let nunca = Marca { decide: 1, valor: 0 };
    assert!(unsafe { por_marca(f.alca(), nunca) });
    c.economizar(&um(&f));
    assert!(marca(&f) == nunca && c.mexidos.is_empty() && !c.arquivo.exists());
    assert!(unsafe { por_marca(f.alca(), NADA) });
    c.economizar(&um(&f));
    assert_eq!(marca(&f), ECO);
    assert!(unsafe { por_marca(f.alca(), nunca) });
    c.devolver(|_| true);
    assert!(marca(&f) == nunca && c.mexidos.is_empty());
}

/// O PID voltou a ser usado: nem a ida nem a volta tocam no processo novo.
#[test]
fn pid_reaproveitado_fica_em_paz() {
    let f = Filho::novo("mentira", "dorme");
    f.espera("pronto");
    let q = f.quem();
    let outro = Quem { criado: q.criado - 10_000_000, ..q };
    let mut c = caderno(&f);
    c.economizar(&[(outro, "mentira.exe".into())]);
    assert!(marca(&f) == NADA && c.mexidos.is_empty());
    assert!(unsafe { por_marca(f.alca(), ECO) });
    c.mexidos = vec![Mexido { pid: outro.pid, criado: outro.criado, nome: "velho.exe".into(), antes: NADA, depois: ECO }];
    assert!(c.gravar());
    let mut c = Caderno::abrir(c.arquivo);
    c.devolver(|_| true);
    assert_eq!(marca(&f), ECO, "a marca é do processo novo");
    assert!(c.mexidos.is_empty() && !c.arquivo.exists(), "e o velho sai do caderno");
}

#[test]
fn sem_poder_gravar_ninguem_e_mexido() {
    let f = Filho::novo("mentira", "dorme");
    f.espera("pronto");
    let mut c = Caderno::abrir(f.pasta.join("nao-existe").join("modo-jogo.json"));
    c.economizar(&um(&f));
    assert!(marca(&f) == NADA && c.mexidos.is_empty());
    std::fs::write(f.pasta.join("modo-jogo.json"), b"{estragado").unwrap();
    assert!(caderno(&f).mexidos.is_empty());
}

/// O Matrix de mentira: põe o alvo no modo econômico e fica esperando a queda.
#[test]
#[ignore = "é o Matrix que cai no teste da queda"]
fn o_que_cai() {
    let Some(pasta) = std::env::var_os(PASTA).map(PathBuf::from) else { return };
    let alvo: Quem = {
        let t = loop {
            match std::fs::read_to_string(pasta.join("alvo")) {
                Ok(t) if t.ends_with('.') => break t,
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        let mut v = t.trim_end_matches('.').split(' ');
        Quem { pid: v.next().unwrap().parse().unwrap(), criado: v.next().unwrap().parse().unwrap() }
    };
    let mut c = Caderno::abrir(pasta.join("modo-jogo.json"));
    c.economizar(&[(alvo, "mentira.exe".into())]);
    std::fs::write(pasta.join("feito"), "1").unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn caiu_no_meio_a_proxima_abertura_devolve() {
    let f = Filho::novo("mentira", "gasta");
    f.espera("pronto");
    let mut m = Filho::no_teste("matrix-de-mentira", "modo_jogo::tests::o_que_cai", "");
    std::fs::write(m.pasta.join("alvo"), format!("{} {}.", f.quem().pid, f.quem().criado)).unwrap();
    m.espera("feito");
    assert_eq!(marca(&f), ECO);
    // Morto de repente, sem chance de arrumar nada.
    m.filho.kill().unwrap();
    m.filho.wait().unwrap();
    assert_eq!(marca(&f), ECO, "ninguém devolveu ainda");
    let mut c = caderno(&m);
    assert_eq!(c.mexidos.len(), 1);
    c.devolver(|_| true);
    assert!(marca(&f) == NADA && f.vivo() && !c.arquivo.exists());
}

/// POR QUE A PRIORIDADE FICA DE FORA: quem nasce de um processo de prioridade baixa nasce com ela; a marca do modo
/// econômico não passa para o filho.
#[test]
fn a_marca_nao_passa_para_os_filhos_e_a_prioridade_passaria() {
    let neto = |mexer: &dyn Fn(HANDLE)| {
        let f = Filho::novo("mentira", "mae");
        f.espera("pronto");
        mexer(f.alca());
        std::fs::write(f.pasta.join("vai"), "1").unwrap();
        let pid: u32 = f.espera("filho").parse().unwrap();
        unsafe {
            let h = crate::processos_nt::Aberto(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap());
            (ler_marca(h.0).unwrap(), GetPriorityClass(h.0))
        }
    };
    let de_sempre = neto(&|_| {});
    assert_eq!(neto(&|h| assert!(unsafe { por_marca(h, ECO) })), de_sempre);
    let baixa = neto(&|h| unsafe { SetPriorityClass(h, BELOW_NORMAL_PRIORITY_CLASS).unwrap() });
    assert_eq!(baixa.1, BELOW_NORMAL_PRIORITY_CLASS.0);
}

/* ---------------- quem entra ---------------- */

fn p(pid: u32, pai: u32, caminho: &str) -> Proc {
    Proc { quem: Quem { pid, criado: 100 + pid as u64 }, pai, sessao: 1, nome: caminho.rsplit('\\').next().unwrap().into(), caminho: caminho.into(), memoria: 0, cpu: 0, disco: 0 }
}

fn quais(procs: &[Proc], frente: u32, som: &[u32], a_vista: &[u32], disco: &[(u32, f64)]) -> Vec<u32> {
    let jogo = Jogo { pid: 10, janela: 0, pastas: vec![r"D:\Jogos".into()] };
    let disco = disco.iter().map(|(p, d)| (procs.iter().find(|x| x.quem.pid == *p).unwrap().quem, *d)).collect();
    escolher(&Cena { procs, eu: procs[0].quem, jogo: &jogo, frente, som: &som.iter().copied().collect(), a_vista: &a_vista.iter().copied().collect(), disco: &disco }).iter().map(|q| q.pid).collect()
}

#[test]
fn so_entra_quem_esta_parado_no_fundo() {
    let win = std::env::var("SystemRoot").unwrap();
    let v = vec![
        p(1, 0, r"C:\m\matrix-de-mentira.exe"),
        p(2, 0, &format!(r"{win}\explorer.exe")),
        p(10, 2, r"D:\Jogos\Um\um.exe"),
        p(11, 10, r"C:\x\ajudante-do-jogo.exe"),
        p(12, 2, r"D:\Jogos\Outro\ferramenta.exe"),
        p(20, 2, r"C:\p\navegador.exe"),
        p(21, 20, r"C:\p\navegador.exe"),
        p(30, 2, r"C:\p\planilha.exe"),
        p(40, 2, r"C:\p\Discord.exe"),
        p(41, 40, r"C:\p\qualquer.exe"),
        p(50, 2, r"C:\p\cargo.exe"),
        p(51, 50, r"C:\p\meu-build.exe"),
    ];
    assert_eq!(quais(&v, 10, &[], &[], &[]), [20, 21, 30], "o jogo e o filho dele, a pasta de jogos, a chamada e a compilação ficam de fora");
    assert_eq!(quais(&v, 21, &[], &[], &[]), [30], "o da frente, com todos os processos dele");
    assert_eq!(quais(&v, 2, &[], &[], &[]), [20, 21, 30], "o Explorer na frente não livra quem ele abriu");
    assert_eq!(quais(&v, 10, &[21], &[], &[]), [30], "toca som");
    assert_eq!(quais(&v, 10, &[], &[30], &[]), [20, 21], "à vista na outra tela");
    assert_eq!(quais(&v, 10, &[], &[], &[(20, 3e6)]), [30], "um download");
    assert_eq!(quais(&v, 10, &[], &[], &[(20, 3e3)]), [20, 21, 30]);
}

#[test]
fn servico_outra_sessao_sem_caminho_e_pai_reaproveitado() {
    let mut v = vec![p(1, 0, r"C:\m\matrix-de-mentira.exe"), p(10, 0, r"D:\Jogos\um.exe"), p(20, 40, r"C:\p\a.exe"), p(21, 0, r"C:\p\b.exe"), p(22, 0, r"C:\p\c.exe"), p(23, 0, ""), p(40, 0, r"C:\p\Discord.exe")];
    v[3].sessao = 0;
    v[4].sessao = 2;
    // O "pai" nasceu depois do filho: é outro processo com o número do pai.
    assert_eq!(quais(&v, 10, &[], &[], &[]), [20]);
    v[6].quem.criado = 1;
    assert_eq!(quais(&v, 10, &[], &[], &[]), [0u32; 0]);
}

#[test]
fn os_que_nao_podem_atrasar() {
    for n in [
        "steam.exe", "steamwebhelper.exe", "EpicGamesLauncher.exe", "Discord.exe", "ms-teams.exe", "obs64.exe", "parsecd.exe", "sunshine.exe", "lowlat.exe",
        "RTSS.exe", "NVIDIA Overlay.exe", "nvcontainer.exe", "RadeonSoftware.exe", "AMDRSServ.exe", "DS4Windows.exe", "lghub.exe", "iCUE.exe", "RgbStudio.exe",
        "AquaComputerServiceHelper.exe", "MsMpEng.exe", "rustc.exe", "cl.exe", "link.exe", "python.exe", "node.exe", "qbittorrent.exe", "setup.exe",
        "go.exe", "vlc.exe", "Session.exe", "WhatsApp.Root.exe", "msiexec.exe", "MSIAfterburner.exe", "tailscale-ipn.exe", "TimerRes.exe", "TabTip.exe",
    ] {
        assert!(de_fora(n), "{n}");
    }
    for n in ["chrome.exe", "firefox.exe", "WINWORD.EXE", "notepad++.exe", "gomplayer.exe", "clipchamp.exe", "Notion.exe", "Photoshop.exe"] {
        assert!(!de_fora(n), "{n}");
    }
}

#[test]
fn gastar_uma_vez_so_nao_conta() {
    let mut r = Ritmo::default();
    let mut v = vec![p(1, 0, r"C:\p\a.exe"), p(2, 0, r"C:\p\b.exe")];
    r.anotar(&v);
    let mut passar = |a: u64, b: u64| {
        std::thread::sleep(Duration::from_millis(120));
        v[0].cpu += a;
        v[1].cpu += b;
        r.anotar(&v).1
    };
    assert!(passar(1_000_000, 0).is_empty(), "a primeira vez");
    assert_eq!(passar(1_000_000, 0), HashSet::from(["a.exe".to_string()]));
    assert!(passar(0, 1_000_000).is_empty(), "parou, e o outro só começou");
}

/// De ponta a ponta com um gastador de mentira: a lista de verdade do PC só é lida.
#[test]
fn o_gastador_de_mentira_entra_e_volta() {
    let f = Filho::novo("gastador", "gasta");
    f.espera("pronto");
    let (mut l, mut r) = (Leitor::simples(), Ritmo::default());
    let jogo = Jogo { pid: u32::MAX, ..Default::default() };
    let vazio = HashSet::new();
    let mut c = caderno(&f);
    for _ in 0..3 {
        let mut procs = l.ler();
        // Quem roda os testes costuma ser um terminal, e o que um terminal abre fica de fora.
        procs.iter_mut().filter(|p| p.quem == f.quem()).for_each(|p| p.pai = 0);
        let (disco, gastam) = r.anotar(&procs);
        let eu = procs.iter().find(|p| p.quem.pid == std::process::id()).unwrap().quem;
        let podem = escolher(&Cena { procs: &procs, eu, jogo: &jogo, frente: 0, som: &vazio, a_vista: &vazio, disco: &disco });
        // Os outros programas do PC não são deste teste.
        if podem.contains(&f.quem()) && gastam.contains("gastador.exe") {
            c.economizar(&um(&f));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(marca(&f), ECO);
    c.devolver(|_| true);
    assert_eq!(marca(&f), NADA);
}

/// `-- --ignored --nocapture quem_entraria`: quem entraria se um jogo abrisse agora. Só lê.
#[test]
#[ignore = "lê os processos deste PC"]
fn quem_entraria_neste_pc() {
    crate::covers::init_com();
    let (mut l, mut r) = (Leitor::simples(), Ritmo::default());
    let mut t = Vec::new();
    for _ in 0..3 {
        r.anotar(&l.ler());
        std::thread::sleep(Duration::from_secs(5));
    }
    for i in 0..30 {
        let a = Instant::now();
        let procs = l.ler();
        let som = unsafe { com_som() }.expect("dá para saber quem toca");
        let a_vista = unsafe { com_janela_a_vista(HWND::default()) };
        let eu = procs.iter().find(|p| p.quem.pid == std::process::id()).unwrap().quem;
        let v = escolher(&Cena { procs: &procs, eu, jogo: &Jogo { pid: u32::MAX, ..Default::default() }, frente: unsafe { na_frente() }, som: &som, a_vista: &a_vista, disco: &HashMap::new() });
        t.push(a.elapsed().as_secs_f64() * 1e3);
        if i == 0 {
            let nome = |q: &Quem| procs.iter().find(|p| p.quem == *q).map(|p| p.nome.to_string()).unwrap();
            let mut n: Vec<String> = v.iter().map(nome).collect();
            n.sort();
            n.dedup();
            println!("{} processos podem entrar, de {}: {n:?}", v.len(), procs.len());
            println!("gastam: {:?}", r.gastavam);
            println!("dos que gastam, entrariam: {:?}", n.iter().filter(|n| r.gastavam.contains(&n.to_lowercase())).collect::<Vec<_>>());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    t.sort_by(f64::total_cmp);
    println!("uma volta: mediana {:.2} ms, pior {:.2}", t[15], t[29]);
}
