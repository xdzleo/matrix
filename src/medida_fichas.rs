//! O preparo das fichas sem nada a fazer: 3.000 jogos, todos com ficha guardada. Só medição.
use super::*;
#[test]
#[ignore = "medição: scripts/medir-conquistas.sh parado"]
fn fichas_paradas() {
    let raiz = PathBuf::from(std::env::var_os("MATRIX_MEDIDA").expect("só com as pastas do Windows trocadas"));
    let pasta = Catalogue::open().root().join("detalhes-v3");
    assert!(pasta.starts_with(&raiz));
    std::fs::create_dir_all(&pasta).unwrap();
    let mut titles = Vec::new();
    for appid in 1..=3000u32 {
        std::fs::write(pasta.join(format!("{appid}.json")), serde_json::to_vec(&GameInfo { appid, name: "Jogo".into(), ..Default::default() }).unwrap()).unwrap();
        titles.push(Entry { appid, title: format!("Jogo {appid}"), ..Default::default() });
    }
    let shared = std::sync::Arc::new(Shared {
        mudou: Default::default(),
        version: Default::default(),
        snapshot: std::sync::Mutex::new(Snapshot { titles: std::sync::Arc::new(titles), ..Default::default() }),
    });
    let (perto, rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u32>>();
    let (pronta, aquecidas) = std::sync::mpsc::channel();
    std::thread::spawn(move || aquecer(shared, rx, pronta));
    std::thread::sleep(std::time::Duration::from_secs(12));
    crate::conquistas_medida::parado("fichas");
    // A ficha que a tela pede: quanto até chegar.
    let mut ms = Vec::new();
    for n in 0..12u32 {
        std::thread::sleep(std::time::Duration::from_millis(200 + u64::from(n) * 1237 % 3000));
        while aquecidas.try_recv().is_ok() {}
        let t = std::time::Instant::now();
        perto.send(vec![n + 1]).unwrap();
        aquecidas.recv_timeout(std::time::Duration::from_secs(8)).unwrap();
        ms.push(t.elapsed().as_secs_f64() * 1000.);
    }
    ms.sort_by(f64::total_cmp);
    println!("MEDIDA fichas pedido da tela mediana {:.1} pior {:.1} ms", ms[6], ms[11]);
}
