//! Um RetroAchievements de mentira: responde como o de verdade, com atraso, e conta os pedidos.
use super::*;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;

static PORTA: AtomicU16 = AtomicU16::new(0);
pub fn no_servidor(url: &str) -> String {
    match PORTA.load(SeqCst) { 0 => url.into(), p => url.replace(RA, &format!("http://127.0.0.1:{p}/")) }
}

const JOGOS: u32 = 120;
/// O jogo `id` tem dez conquistas, e a conta tem `1 + id % 9` delas. `ganhou`: este jogo tem uma a mais.
fn obtidas(id: u32, ganhou: u32) -> u32 { 1 + id % 9 + u32::from(id == ganhou) }

fn servidor(atraso: u64) -> (Arc<AtomicUsize>, Arc<AtomicU32>) {
    let ouvinte = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    PORTA.store(ouvinte.local_addr().unwrap().port(), SeqCst);
    let (pedidos, ganhou) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicU32::new(0)));
    let (p, g) = (pedidos.clone(), ganhou.clone());
    std::thread::spawn(move || for c in ouvinte.incoming().flatten() {
        let (p, g) = (p.clone(), g.clone());
        std::thread::spawn(move || {
            let mut le = BufReader::new(c.try_clone().unwrap());
            let mut c = c;
            loop {
                let mut linha = String::new();
                if le.read_line(&mut linha).unwrap_or(0) == 0 { return; }
                let mut resto = String::new();
                while le.read_line(&mut resto).unwrap_or(0) > 2 { resto.clear(); }
                p.fetch_add(1, SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(atraso));
                let v = |k: &str| linha.split(['?', '&', ' ']).find_map(|x| x.strip_prefix(k)).unwrap_or("").to_string();
                let (id, ganhou) = (v("g=").parse::<u32>().unwrap_or(0), g.load(SeqCst));
                let corpo = match v("r=").as_str() {
                    "allprogress" if v("c=") == "1" => {
                        let m: serde_json::Map<_, _> = (1..=JOGOS).map(|id| (id.to_string(), serde_json::json!({ "Achievements": 10, "Unlocked": obtidas(id, ganhou), "UnlockedHardcore": 0 }))).collect();
                        serde_json::json!({ "Success": true, "Response": m })
                    }
                    "allprogress" => serde_json::json!({ "Success": true, "Response": [] }),
                    "patch" => serde_json::json!({ "Success": true, "PatchData": { "ID": id, "Title": format!("Jogo {id}"), "ImageIcon": "/i.png",
                        "Achievements": (1..=10).map(|a| serde_json::json!({ "ID": id * 100 + a, "Title": format!("C{a}"), "Points": 5, "Flags": 3, "BadgeName": "1" })).collect::<Vec<_>>() } }),
                    _ if v("h=") == "0" => serde_json::json!({ "Success": true, "UserUnlocks": (1..=obtidas(id, ganhou)).map(|a| id * 100 + a).collect::<Vec<_>>() }),
                    _ => serde_json::json!({ "Success": true, "UserUnlocks": [] }),
                }.to_string();
                if write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{corpo}", corpo.len()).is_err() { return; }
            }
        });
    });
    (pedidos, ganhou)
}

fn iguais(a: &[Jogo], b: &[Jogo]) {
    let t = |l: &[Jogo]| { let mut l = l.to_vec(); l.sort_by_key(|j| j.title_id); serde_json::to_string(&l).unwrap() };
    assert!(t(a) == t(b));
}

/// Um teste só: o endereço do servidor é do programa inteiro.
#[test]
fn so_se_baixa_o_jogo_que_mudou() {
    let (pedidos, ganhou) = servidor(5);
    let sessao = crate::conquistas_extra::RaSession { user: "alguem".into(), token: "x".into() };
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let baixa = |antes: &[Jogo], dia: u64| {
        pedidos.store(0, SeqCst);
        let t = std::time::Instant::now();
        let r = rt.block_on(baixar_retro(&sessao, antes.to_vec(), dia, |_, _| {})).unwrap();
        (r, pedidos.load(SeqCst), t.elapsed())
    };
    let consoles = RA_CONSOLES.len();
    let (tudo, n, antes) = baixa(&[], 0);
    assert_eq!((tudo.len(), n), (JOGOS as usize, consoles + 3 * JOGOS as usize));
    // Nada mudou: só os quatro do dia (30, 60, 90 e 120).
    let (igual, n, agora) = baixa(&tudo, 0);
    assert_eq!(n, consoles + 3 * 4);
    iguais(&igual, &tudo);
    println!("MEDIDA 5 ms por pedido: antes {antes:?}, agora {agora:?}");
    // Em trinta dias todos passam de novo.
    assert!((1..=JOGOS as u64).all(|id| (0..30).filter(|d| !retro_igual(&Jogo { title_id: id, ..tudo[0].clone() }, tudo[0].total, tudo[0].obtidas, *d)).count() == 1));
    // Uma conquista nova num jogo: ele, e o resultado é o de baixar tudo.
    ganhou.store(17, SeqCst);
    let (um, n, _) = baixa(&tudo, 0);
    assert_eq!(n, consoles + 3 * 5);
    iguais(&um, &baixa(&[], 0).0);
    assert_eq!(um.iter().find(|j| j.title_id == 17).unwrap().obtidas, 10);
    // Lista que ficou sem conquistas não serve.
    let vazias: Vec<Jogo> = um.iter().cloned().map(|mut j| { j.conquistas.clear(); j }).collect();
    assert_eq!(baixa(&vazias, 0).1, consoles + 3 * JOGOS as usize);
    PORTA.store(0, SeqCst);
}

#[test]
#[ignore = "medição: cinco rodadas com 150 ms por pedido"]
fn medir_o_perfil_retro() {
    servidor(150);
    let sessao = crate::conquistas_extra::RaSession { user: "alguem".into(), token: "x".into() };
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let mut antes = Vec::new();
    for dia in 0..6 {
        let t = std::time::Instant::now();
        antes = rt.block_on(baixar_retro(&sessao, antes, dia, |_, _| {})).unwrap();
        println!("MEDIDA {}: {:.0} ms, {} jogos", if dia == 0 { "antes (tudo)" } else { "agora" }, t.elapsed().as_secs_f64() * 1e3, antes.len());
    }
    PORTA.store(0, SeqCst);
}
