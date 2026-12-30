//! Um servidor de mentira nesta máquina: com ETag ou sem, que corta no meio, que recusa. Nada sai para a rede.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Default)]
struct Servidor {
    base: String,
    corpos: Mutex<BTreeMap<String, (u16, Vec<u8>)>>,
    sem_etag: AtomicBool,
    /// Quantas respostas inteiras ainda saem pela metade.
    corta: AtomicUsize,
    atraso_ms: AtomicU64,
    /// Bytes por segundo, somando todas as conexões; 0: sem limite.
    banda: AtomicU64,
    livre: Mutex<Option<Instant>>,
    inteiras: AtomicUsize,
    iguais: AtomicUsize,
    juntas: AtomicUsize,
    pico: AtomicUsize,
}

impl Servidor {
    fn abrir() -> Arc<Self> {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let s = Arc::new(Self { base: format!("http://{}", l.local_addr().unwrap()), ..Default::default() });
        let eu = s.clone();
        std::thread::spawn(move || for c in l.incoming().flatten() { let eu = eu.clone(); std::thread::spawn(move || { let _ = eu.atender(c); }); });
        s
    }
    fn por(&self, nome: &str, corpo: Vec<u8>) -> String { self.responde(nome, 200, corpo) }
    fn responde(&self, nome: &str, status: u16, corpo: Vec<u8>) -> String {
        self.corpos.lock().unwrap().insert(format!("/{nome}"), (status, corpo));
        format!("{}/{nome}", self.base)
    }
    /// (inteiras, iguais) desde a última vez.
    fn conta(&self) -> (usize, usize) { (self.inteiras.swap(0, Relaxed), self.iguais.swap(0, Relaxed)) }
    fn espera(&self, idas: u64) { std::thread::sleep(Duration::from_millis(self.atraso_ms.load(Relaxed) * idas)); }
    fn atender(&self, c: std::net::TcpStream) -> std::io::Result<()> {
        c.set_nodelay(true)?;
        // A conexão nova paga a abertura e o TLS.
        self.espera(2);
        let mut sai = c.try_clone()?;
        let mut le = BufReader::new(c);
        loop {
            let (mut linha, mut marca) = (String::new(), String::new());
            if le.read_line(&mut linha)? == 0 { return Ok(()); }
            loop {
                let mut h = String::new();
                if le.read_line(&mut h)? == 0 || h.trim().is_empty() { break; }
                if let Some((n, v)) = h.split_once(':') { if n.eq_ignore_ascii_case("if-none-match") { marca = v.trim().into(); } }
            }
            self.pico.fetch_max(self.juntas.fetch_add(1, Relaxed) + 1, Relaxed);
            self.espera(1);
            self.juntas.fetch_sub(1, Relaxed);
            let caminho = linha.split(' ').nth(1).unwrap_or("/").to_string();
            let (status, corpo) = self.corpos.lock().unwrap().get(&caminho).cloned().unwrap_or((404, Vec::new()));
            let etag = format!("\"{:x}\"", conta(&corpo));
            let com_tag = !self.sem_etag.load(Relaxed) && status == 200;
            if com_tag && marca == etag { self.iguais.fetch_add(1, Relaxed); sai.write_all(format!("HTTP/1.1 304 Not Modified\r\nETag: {etag}\r\n\r\n").as_bytes())?; continue; }
            self.inteiras.fetch_add(1, Relaxed);
            let tag = if com_tag { format!("ETag: {etag}\r\n") } else { String::new() };
            let gz = if caminho.ends_with(".gz") { "Content-Encoding: gzip\r\n" } else { "" };
            sai.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{tag}{gz}\r\n", corpo.len()).as_bytes())?;
            let corta = self.corta.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok();
            for p in corpo[..if corta { corpo.len() / 2 } else { corpo.len() }].chunks(16 << 10) {
                let banda = self.banda.load(Relaxed);
                if banda > 0 {
                    let quando = { let mut l = self.livre.lock().unwrap(); let q = l.unwrap_or_else(Instant::now).max(Instant::now()) + Duration::from_secs_f64(p.len() as f64 / banda as f64); *l = Some(q); q };
                    std::thread::sleep(quando.saturating_duration_since(Instant::now()));
                }
                sai.write_all(p)?;
            }
            if corta { return Ok(()); }
        }
    }
}

fn fonte(nome: &str, jogos: &[&str]) -> Vec<u8> {
    let d: Vec<_> = jogos.iter().map(|j| serde_json::json!({"title": j, "uris": ["magnet:?xt=urn:btih:0123456789012345678901234567890123456789"], "fileSize": "1 GB"})).collect();
    serde_json::to_vec(&serde_json::json!({"name": nome, "downloads": d})).unwrap()
}

struct Caso { c: Catalogue, shared: Arc<Shared>, steam: Option<crate::steam::Index>, montado: Montado, rt: tokio::runtime::Runtime }
impl Caso {
    fn novo(urls: &[String]) -> Self {
        static VEZ: AtomicUsize = AtomicUsize::new(0);
        let raiz = std::env::temp_dir().join(format!("vitrine-novidade-{}-{}", std::process::id(), VEZ.fetch_add(1, Relaxed)));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(&raiz).unwrap();
        let c = Catalogue::at(raiz);
        std::fs::write(c.list_path(), urls.join("\n")).unwrap();
        Self { c, shared: Arc::new(Shared { mudou: Default::default(), version: 0.into(), snapshot: Default::default() }), steam: crate::steam::Index::parse(br#"{"applist":{"apps":[{"appid":10,"name":"Jogo 3"},{"appid":20,"name":"Corrida Azul"}]}}"#).ok(), montado: None,
            rt: tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap() }
    }
    fn atualizar(&mut self) { let urls = self.c.urls(); self.so(&urls); }
    fn so(&mut self, urls: &[String]) { self.rt.block_on(atualizar_e_mostrar(&self.shared, &self.c, urls, &mut self.steam, &mut self.montado)); }
    fn titulos(&self) -> Arc<Vec<Entry>> { self.shared.snapshot.lock().unwrap().titles.clone() }
    fn nomes(&self) -> Vec<String> { let mut v: Vec<_> = self.titulos().iter().map(|e| e.title.clone()).collect(); v.sort(); v }
    fn status(&self) -> String { self.shared.snapshot.lock().unwrap().status.clone() }
    fn datas(&self) -> Vec<std::time::SystemTime> { self.c.urls().iter().map(|u| self.c.cache_path(u).metadata().unwrap().modified().unwrap()).collect() }
    /// O que está na tela é o que uma montagem do zero daria com o disco de agora.
    fn confere(&self) {
        let (linhas, titulos, _) = montar(&self.c, self.steam.as_ref());
        let texto = |t: &[Entry]| t.iter().map(|e| format!("{} {} {} {:?}", e.title, e.appid, e.cover_url, e.options.len())).collect::<Vec<_>>();
        assert_eq!(texto(&titulos), texto(&self.titulos()));
        let s = self.shared.snapshot.lock().unwrap();
        assert_eq!(linhas.iter().map(|f| (&f.url, &f.name, f.titles, f.cached)).collect::<Vec<_>>(), s.rows.iter().map(|r| (&r.url, &r.name, r.titles, r.cached)).collect::<Vec<_>>());
        let e = self.c.states();
        for r in &s.rows { let e = e.get(&r.url).cloned().unwrap_or_default(); assert_eq!((&r.updated, &r.problem, r.protected), (&e.updated, &e.problem, e.problem == CHALLENGE)); }
        assert!(!s.working);
    }
}
impl Drop for Caso { fn drop(&mut self) { let _ = std::fs::remove_dir_all(self.c.root()); } }

fn doze(s: &Servidor) -> Vec<String> { (0..12).map(|i| s.por(&format!("{i}.json"), fonte(&format!("F{i}"), &[&format!("Jogo {i}"), "Jogo de todas"]))).collect() }

#[test]
fn nada_mudou_nao_baixa_nao_grava_e_nao_monta() {
    let s = Servidor::abrir();
    s.atraso_ms.store(5, Relaxed);
    let mut k = Caso::novo(&doze(&s));
    k.atualizar();
    assert_eq!(s.conta(), (12, 0));
    assert_eq!(k.nomes().len(), 13);
    k.confere();
    let (antes, datas) = (k.titulos(), k.datas());
    k.atualizar();
    assert_eq!(s.conta(), (0, 12));
    assert!(Arc::ptr_eq(&antes, &k.titulos()), "o catálogo é o mesmo, e não outro igual");
    assert_eq!(datas, k.datas());
    assert_eq!(k.status(), "13 no catálogo");
    k.confere();
    let pico = s.pico.load(Relaxed);
    assert!(pico > 1 && pico <= JUNTAS, "{pico} ao mesmo tempo");
}

#[test]
fn so_a_que_mudou_vem_e_o_catalogo_muda() {
    let s = Servidor::abrir();
    let mut k = Caso::novo(&doze(&s));
    k.atualizar();
    s.conta();
    s.por("7.json", fonte("F7", &["Jogo novo", "Jogo de todas"]));
    k.atualizar();
    assert_eq!(s.conta(), (1, 11));
    assert!(k.nomes().contains(&"Jogo novo".to_string()) && !k.nomes().contains(&"Jogo 7".to_string()));
    k.confere();
    // Uma fonte só, pela linha dela: igual e depois mudada.
    let url = k.c.urls()[3].clone();
    k.so(&[url.clone()]);
    assert_eq!(s.conta(), (0, 1));
    s.por("3.json", fonte("F3", &["Outro novo"]));
    k.so(&[url]);
    assert_eq!(s.conta(), (1, 0));
    assert!(k.nomes().contains(&"Outro novo".to_string()));
    k.confere();
}

#[test]
fn copia_estragada_vem_inteira_de_novo() {
    let s = Servidor::abrir();
    let mut k = Caso::novo(&doze(&s));
    k.atualizar();
    let bons: Vec<_> = k.c.urls().iter().map(|u| std::fs::read(k.c.cache_path(u)).unwrap()).collect();
    let (urls, marcas) = (k.c.urls(), arquivo(k.c.root()));
    // A luz caiu no meio: zerado do mesmo tamanho, cortado, apagado, um byte trocado.
    std::fs::write(k.c.cache_path(&urls[0]), vec![0; bons[0].len()]).unwrap();
    std::fs::write(k.c.cache_path(&urls[1]), &bons[1][..bons[1].len() / 2]).unwrap();
    std::fs::remove_file(k.c.cache_path(&urls[2])).unwrap();
    let mut torto = bons[3].clone(); torto[20] ^= 1;
    std::fs::write(k.c.cache_path(&urls[3]), torto).unwrap();
    s.conta();
    k.atualizar();
    assert_eq!(s.conta(), (4, 8));
    for (u, b) in urls.iter().zip(&bons) { assert_eq!(&std::fs::read(k.c.cache_path(u)).unwrap(), b); }
    k.confere();
    // E o arquivo das marcas zerado, cortado ou apagado.
    let inteiro = std::fs::read(&marcas).unwrap();
    for ruim in [vec![0; inteiro.len()], inteiro[..inteiro.len() / 2].to_vec(), Vec::new()] {
        std::fs::write(&marcas, ruim).unwrap();
        k.atualizar();
        assert_eq!(s.conta(), (12, 0));
        assert_eq!(ler_marcas(k.c.root()).len(), 12);
        k.confere();
    }
    std::fs::remove_file(&marcas).unwrap();
    k.atualizar();
    assert_eq!(s.conta(), (12, 0));
}

#[test]
fn servidor_sem_etag_continua_como_antes() {
    let s = Servidor::abrir();
    s.sem_etag.store(true, Relaxed);
    let mut k = Caso::novo(&doze(&s));
    k.atualizar();
    let (antes, datas) = (k.titulos(), k.datas());
    s.conta();
    k.atualizar();
    assert_eq!(s.conta(), (12, 0));
    assert!(Arc::ptr_eq(&antes, &k.titulos()) && datas == k.datas(), "veio igual: não regrava nem monta");
    assert!(ler_marcas(k.c.root()).is_empty());
    s.por("2.json", fonte("F2", &["Mudado"]));
    k.atualizar();
    assert!(k.nomes().contains(&"Mudado".to_string()));
    k.confere();
}

#[test]
fn a_que_caiu_no_meio_vem_na_segunda() {
    let s = Servidor::abrir();
    s.corta.store(3, Relaxed);
    let mut k = Caso::novo(&doze(&s));
    k.atualizar();
    assert_eq!(k.nomes().len(), 13);
    assert!(k.c.states().values().all(|e| e.problem.is_empty()));
    k.confere();
    // Cai sempre: a cópia de antes fica, o problema aparece e a próxima traz.
    s.por("5.json", fonte("F5", &["Chegou depois"]));
    s.corta.store(usize::MAX, Relaxed);
    k.atualizar();
    let url = k.c.urls()[5].clone();
    assert_eq!(k.c.states()[&url].problem, "a conexão caiu no meio da fonte");
    assert!(k.nomes().contains(&"Jogo 5".to_string()));
    k.confere();
    s.corta.store(0, Relaxed);
    k.atualizar();
    assert!(k.nomes().contains(&"Chegou depois".to_string()) && k.c.states()[&url].problem.is_empty());
    k.confere();
}

#[test]
fn recusada_invalida_e_morta_nao_estragam_a_copia() {
    let s = Servidor::abrir();
    let mut urls = doze(&s);
    // Porta fechada: o servidor que não existe mais.
    let morta = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://{}/x.json", l.local_addr().unwrap()) };
    urls.push(morta.clone());
    let mut k = Caso::novo(&urls);
    k.atualizar();
    let datas: Vec<_> = urls[..12].iter().map(|u| std::fs::read(k.c.cache_path(u)).unwrap()).collect();
    s.por("0.json", b"<html>manutencao</html>".to_vec());
    s.responde("1.json", 404, Vec::new());
    s.responde("2.json", 500, b"erro".to_vec());
    s.responde("3.json", 403, b"<title>Just a moment...</title> cf_chl_opt challenge-platform".to_vec());
    k.atualizar();
    let e = k.c.states();
    assert!(e[&urls[0]].problem.starts_with("a fonte não é um JSON válido"), "{:?}", e[&urls[0]]);
    assert!(e[&urls[1]].problem.contains("404") && e[&urls[2]].problem.contains("500"));
    assert_eq!(e[&urls[3]].problem, CHALLENGE);
    assert_eq!(e[&morta].problem, "não consegui baixar a fonte: sem resposta do servidor");
    for (u, b) in urls.iter().zip(&datas) { assert_eq!(&std::fs::read(k.c.cache_path(u)).unwrap(), b); }
    assert_eq!(k.shared.snapshot.lock().unwrap().protected, [urls[3].clone()]);
    k.confere();
    // De volta ao normal, os problemas saem da lista.
    doze(&s);
    k.atualizar();
    assert!(k.c.states().iter().all(|(u, e)| *u == morta || e.problem.is_empty()));
    k.confere();
}

/// 192.0.2.x é reservado e não responde: o Windows insistiria por 21 s em cada uma.
#[test]
fn a_que_ja_estava_morta_nao_segura_as_outras() {
    let s = Servidor::abrir();
    let mut urls = doze(&s);
    for i in 0..3 { urls.push(format!("http://192.0.2.{}/x.json", 40 + i)); }
    let mut k = Caso::novo(&urls);
    for u in &urls[12..] { k.c.record(u, Some(MUDA)); }
    let i = Instant::now();
    k.atualizar();
    assert!(i.elapsed() < Duration::from_secs(12), "{:?}", i.elapsed());
    assert_eq!(k.nomes().len(), 13);
    assert!(urls[12..].iter().all(|u| k.c.states()[u].problem == MUDA));
    k.confere();
    // A que volta a responder entra na mesma hora, mesmo marcada como morta.
    k.c.record(&urls[0], Some(MUDA));
    k.so(&urls[..2].to_vec());
    assert!(k.c.states()[&urls[0]].problem.is_empty());
}

#[test]
fn remover_esquece_a_marca() {
    let s = Servidor::abrir();
    let mut k = Caso::novo(&doze(&s));
    k.atualizar();
    let url = k.c.urls()[4].clone();
    assert!(ler_marcas(k.c.root()).contains_key(&url));
    k.c.remove_url(&url).unwrap();
    assert!(!ler_marcas(k.c.root()).contains_key(&url) && ler_marcas(k.c.root()).len() == 11);
    k.atualizar();
    assert!(!k.nomes().contains(&"Jogo 4".to_string()));
    k.confere();
}

/// "Atualizar todas" inteiro, com cópias de fontes de verdade (`NOVIDADE_FONTES`, arquivos .gz) e a rede de mentira.
/// `NOVIDADE_MORTAS`: quantos endereços que não respondem entram na lista (192.0.2.x, reservado para isso).
#[test]
#[ignore = "mede"]
fn medir_atualizar_todas() {
    let num = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let s = Servidor::abrir();
    let mut arquivos: Vec<_> = std::fs::read_dir(std::env::var("NOVIDADE_FONTES").unwrap()).unwrap().flatten().map(|e| e.path()).collect();
    arquivos.sort();
    let mut urls = Vec::new();
    for (i, a) in arquivos.iter().enumerate() { let mut b = Vec::new(); std::fs::File::open(a).unwrap().read_to_end(&mut b).unwrap(); urls.push(s.por(&format!("{i}.gz"), b)); }
    for i in 0..num("NOVIDADE_MORTAS", 0) { urls.insert(3, format!("http://192.0.2.{}/x.json", 10 + i)); }
    let (atraso, mbits) = (num("NOVIDADE_ATRASO", 50), num("NOVIDADE_MBITS", 100));
    s.atraso_ms.store(atraso, Relaxed);
    s.banda.store(mbits * 125_000, Relaxed);
    let mut k = Caso::novo(&urls);
    let mede = |k: &mut Caso, nome: &str, vezes: u64| {
        let mut t: Vec<f64> = (0..vezes).map(|_| { let i = Instant::now(); k.atualizar(); i.elapsed().as_secs_f64() * 1000.0 }).collect();
        t.sort_by(f64::total_cmp);
        println!("NOVIDADE\t{} fontes, {atraso} ms, {mbits} Mbit/s\t{nome}\tmediana {:.0} ms\tpior {:.0}\t{vezes}x\t{:?}", urls.len(), t[t.len() / 2], t[t.len() - 1], s.conta());
    };
    mede(&mut k, "a primeira vez", 1);
    mede(&mut k, "nada mudou", num("NOVIDADE_VEZES", 5));
    k.confere();
}
