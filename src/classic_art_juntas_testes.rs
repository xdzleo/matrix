//! As capas dos Clássicos ao mesmo tempo, com um servidor de mentira no lugar de todas as casas.
use super::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

static BASE: Mutex<String> = Mutex::new(String::new());
static UM_POR_VEZ: Mutex<()> = Mutex::new(());
/// 1: o caminho de antes, uma capa por vez e a pausa em todas as casas (só a medida usa).
static QUANTAS: AtomicUsize = AtomicUsize::new(JUNTAS);

pub(super) fn juntas() -> usize { QUANTAS.load(Relaxed) }

/// O endereço de verdade, ou o mesmo caminho no servidor do teste: `/casa/resto`.
pub(super) fn no_servidor(url: &str) -> String {
    let base = BASE.lock().unwrap().clone();
    if base.is_empty() { url.to_string() } else { format!("{base}/{}", url.trim_start_matches("https://")) }
}

#[derive(Default)]
struct Servidor {
    rotas: Mutex<HashMap<String, (u16, Vec<u8>)>>,
    atraso_ms: AtomicU64,
    banda: AtomicU64,
    livre: Mutex<Option<Instant>>,
    /// Quantos 429 ainda saem.
    demais: AtomicUsize,
    /// Quantas respostas ainda saem pela metade.
    corta: AtomicUsize,
    /// Por casa: pedidos, e o maior número ao mesmo tempo.
    casas: Mutex<HashMap<String, (usize, usize, usize)>>,
}

impl Servidor {
    fn abrir() -> (Arc<Self>, MutexGuard<'static, ()>) {
        let vez = UM_POR_VEZ.lock().unwrap_or_else(|e| e.into_inner());
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        *BASE.lock().unwrap() = format!("http://{}", l.local_addr().unwrap());
        QUANTAS.store(JUNTAS, Relaxed);
        let s = Arc::new(Self::default());
        let eu = s.clone();
        std::thread::spawn(move || for c in l.incoming().flatten() { let eu = eu.clone(); std::thread::spawn(move || { let _ = eu.atender(c); }); });
        (s, vez)
    }
    fn por(&self, url: &str, status: u16, corpo: &[u8]) { self.rotas.lock().unwrap().insert(url.trim_start_matches("https://").to_string(), (status, corpo.to_vec())); }
    fn capa(&self, repo: &str, nome: &str, status: u16, corpo: &[u8]) { self.por(&format!("{LIBRETRO}/{repo}/master/Named_Boxarts/{}.png", percent(nome)), status, corpo); }
    fn casa(&self, casa: &str) -> (usize, usize) { self.casas.lock().unwrap().get(casa).map_or((0, 0), |c| (c.0, c.2)) }
    fn atender(&self, c: std::net::TcpStream) -> std::io::Result<()> {
        c.set_nodelay(true)?;
        let espera = |n: u64| std::thread::sleep(Duration::from_millis(self.atraso_ms.load(Relaxed) * n));
        espera(2);
        let mut sai = c.try_clone()?;
        let mut le = BufReader::new(c);
        loop {
            let mut linha = String::new();
            if le.read_line(&mut linha)? == 0 { return Ok(()); }
            loop { let mut h = String::new(); if le.read_line(&mut h)? == 0 || h.trim().is_empty() { break; } }
            let caminho = linha.split(' ').nth(1).unwrap_or("/").trim_start_matches('/').to_string();
            let casa = caminho.split('/').next().unwrap_or("").to_string();
            { let mut m = self.casas.lock().unwrap(); let c = m.entry(casa.clone()).or_default(); c.0 += 1; c.1 += 1; c.2 = c.2.max(c.1); }
            espera(1);
            let (status, corpo) = if self.demais.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok() { (429, Vec::new()) }
                else { self.rotas.lock().unwrap().get(&caminho).cloned().unwrap_or((404, Vec::new())) };
            self.casas.lock().unwrap().get_mut(&casa).unwrap().1 -= 1;
            sai.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n", corpo.len()).as_bytes())?;
            if status == 200 && self.corta.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_ok() { sai.write_all(&corpo[..corpo.len() / 2])?; return Ok(()); }
            for p in corpo.chunks(16 << 10) {
                let banda = self.banda.load(Relaxed);
                if banda > 0 {
                    let quando = { let mut l = self.livre.lock().unwrap(); let q = l.unwrap_or_else(Instant::now).max(Instant::now()) + Duration::from_secs_f64(p.len() as f64 / banda as f64); *l = Some(q); q };
                    std::thread::sleep(quando.saturating_duration_since(Instant::now()));
                }
                sai.write_all(p)?;
            }
        }
    }
}

const REPO: &str = "Nintendo_-_Nintendo_64";
const GITHUB: &str = "raw.githubusercontent.com";

fn imagem(k: usize) -> Vec<u8> {
    let (w, h) = (60u32, 90u32);
    let px: Vec<u8> = (0..w * h).flat_map(|p| [(k * 40) as u8, (p % w * 4) as u8, (p / w * 2) as u8, 255]).collect();
    crate::cartuchos_arte::png(w, h, &px)
}

struct Pasta(PathBuf);
impl Pasta {
    /// A pasta das capas, com a lista do console já no disco.
    fn nova(nomes: &[String]) -> Self {
        static VEZ: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("vitrine-juntas-{}-{}", std::process::id(), VEZ.fetch_add(1, Relaxed)));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("capas")).unwrap();
        std::fs::write(p.join("capas").join(format!("libretro-{REPO}.txt")), nomes.join("\n")).unwrap();
        Self(p)
    }
    fn capas(&self) -> PathBuf { self.0.join("capas") }
    fn tem(&self, chave: &str) -> Option<Vec<u8>> { crate::covers::Cache::at(self.capas()).get(chave) }
    fn sem_capa(&self, chave: &str) -> bool { self.capas().join(format!("{}.classico-sem-capa", crate::covers::Cache::file_name(chave))).is_file() }
    fn buscar(&self, chaves: &[String]) -> (usize, Vec<usize>) {
        let mut passos = Vec::new();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        (rt.block_on(fetch(chaves, self.capas(), |n, _| passos.push(n))), passos)
    }
}
impl Drop for Pasta { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn jogos(n: usize) -> Vec<String> { (0..n).map(|i| format!("Jogo {i} (USA)")).collect() }
fn chave(nome: &str) -> String { encode(&Artwork::Libretro { repo: REPO.into(), name: nome.into() }) }

#[test]
fn juntas_dao_as_mesmas_capas_que_uma_por_vez() {
    let (s, _vez) = Servidor::abrir();
    s.atraso_ms.store(10, Relaxed);
    let nomes = jogos(20);
    for (i, n) in nomes.iter().enumerate() { s.capa(REPO, n, 200, &imagem(i % 6)); }
    // Um atalho do repositório, e um jogo que a casa não tem.
    s.capa(REPO, &nomes[4], 200, b"Jogo 5 (USA).png");
    s.capa(REPO, &nomes[7], 404, b"");
    let chaves: Vec<_> = nomes.iter().map(|n| chave(n)).collect();
    let (a, b) = (Pasta::nova(&nomes), Pasta::nova(&nomes));
    let (feitas, passos) = a.buscar(&chaves);
    assert_eq!((feitas, passos), (19, (1..=19).collect()));
    let pico = s.casa(GITHUB).1;
    assert!(pico > 2 && pico <= JUNTAS, "{pico} ao mesmo tempo");
    QUANTAS.store(1, Relaxed);
    assert_eq!(b.buscar(&chaves).0, 19);
    for (i, c) in chaves.iter().enumerate() {
        assert_eq!(a.tem(c), b.tem(c), "{i}");
        assert_eq!((a.tem(c).is_some(), a.sem_capa(c)), (i != 7, i == 7));
    }
    assert_eq!(a.tem(&chaves[4]), a.tem(&chaves[5]), "o atalho leva à mesma imagem");
}

/// A falha de uma capa não vira "não tem", e não apaga a certeza das outras.
#[test]
fn a_falha_de_uma_nao_mexe_nas_vizinhas() {
    let (s, _vez) = Servidor::abrir();
    s.atraso_ms.store(10, Relaxed);
    let nomes = jogos(8);
    for (i, n) in nomes.iter().enumerate() { s.capa(REPO, n, [200, 404, 500, 403][i % 4], &imagem(i)); }
    let p = Pasta::nova(&nomes);
    let chaves: Vec<_> = nomes.iter().map(|n| chave(n)).collect();
    assert_eq!(p.buscar(&chaves).0, 2);
    for (i, c) in chaves.iter().enumerate() { assert_eq!((p.tem(c).is_some(), p.sem_capa(c)), (i % 4 == 0, i % 4 == 1), "{i}"); }
    // O servidor voltou: as que falharam são pedidas de novo, e a que não tem, não.
    for (i, n) in nomes.iter().enumerate() { s.capa(REPO, n, 200, &imagem(i)); }
    let antes = s.casa(GITHUB).0;
    assert_eq!(p.buscar(&chaves).0, 4);
    assert_eq!(s.casa(GITHUB).0 - antes, 4);
}

#[test]
fn as_casas_pequenas_continuam_uma_por_vez_e_com_a_pausa() {
    let (s, _vez) = Servidor::abrir();
    s.atraso_ms.store(30, Relaxed);
    let nomes = jogos(8);
    for (i, n) in nomes.iter().enumerate() { s.capa(REPO, n, 200, &imagem(i)); }
    let mut chaves = Vec::new();
    for id in 1..=2u32 {
        s.por(&format!("{UNITY}/CoverInfo.php?titleid={id:08X}"), 200, format!("{{\"Covers\":[{{\"CoverID\":\"{id}\",\"Official\":\"1\",\"Rating\":\"5\"}}]}}").as_bytes());
        s.por(&format!("{UNITY}/Cover.php?size=large&cid={id}"), 200, &imagem(id as usize));
        chaves.push(encode(&Artwork::Xbox360(id)));
        let url = format!("{GAMETDB}/ps3/cover/US/{id}.jpg");
        s.por(&url, 200, &imagem(id as usize));
        chaves.push(encode(&Artwork::Url(url)));
    }
    let pequenas = chaves.len();
    chaves.extend(nomes.iter().map(|n| chave(n)));
    let p = Pasta::nova(&nomes);
    let i = Instant::now();
    assert_eq!(p.buscar(&chaves).0, 12);
    assert!(i.elapsed() >= Duration::from_millis(6 * 350), "seis pedidos às casas pequenas, seis pausas");
    let (unity, gametdb) = (s.casa("xboxunity.net"), s.casa("art.gametdb.com"));
    assert_eq!((unity, gametdb), ((4, 1), (2, 1)));
    assert!(s.casa(GITHUB).1 > 1);
    assert!(chaves[..pequenas].iter().all(|c| p.tem(c).is_some()));
}

#[test]
fn pedidos_demais_vira_devagar_e_a_capa_vem_da_mesma_casa() {
    let (s, _vez) = Servidor::abrir();
    s.atraso_ms.store(10, Relaxed);
    let nomes = jogos(10);
    for (i, n) in nomes.iter().enumerate() { s.capa(REPO, n, 200, &imagem(i)); }
    s.demais.store(3, Relaxed);
    let p = Pasta::nova(&nomes);
    let chaves: Vec<_> = nomes.iter().map(|n| chave(n)).collect();
    assert_eq!(p.buscar(&chaves).0, 10);
    assert!(chaves.iter().all(|c| !p.sem_capa(c)));
    // Recusa sempre: nenhuma fica marcada como "não tem".
    s.demais.store(usize::MAX, Relaxed);
    let q = Pasta::nova(&nomes);
    assert_eq!(q.buscar(&chaves[..2]).0, 0);
    assert!(chaves.iter().all(|c| !q.sem_capa(c)));
}

/// A rede fraca ou caindo: o que não chegou inteiro vem de novo, sozinho.
#[test]
fn a_que_cai_no_meio_vem_de_novo_sozinha() {
    let (s, _vez) = Servidor::abrir();
    s.atraso_ms.store(10, Relaxed);
    let nomes = jogos(10);
    for (i, n) in nomes.iter().enumerate() { s.capa(REPO, n, 200, &imagem(i)); }
    s.corta.store(4, Relaxed);
    let p = Pasta::nova(&nomes);
    let chaves: Vec<_> = nomes.iter().map(|n| chave(n)).collect();
    assert_eq!(p.buscar(&chaves).0, 10);
    // Caindo sempre: nada fica gravado, nem marcado como "não tem".
    s.corta.store(usize::MAX, Relaxed);
    let q = Pasta::nova(&nomes);
    assert_eq!(q.buscar(&chaves[..2]).0, 0);
    assert!(chaves.iter().all(|c| q.tem(c).is_none() && !q.sem_capa(c)));
}

#[test]
fn so_as_casas_certas_vao_juntas() {
    assert!(aguenta(&format!("{LIBRETRO}/x/y.png")) && aguenta("https://images.launchbox-app.com/a.png"));
    for u in [UNITY, GAMETDB, NINTENDO_SEARCH, GITHUB_TREES, LIBRETRO_INDEX, "https://raw.githubusercontent.com/outro/x", "https://images.launchbox-app.com.outro/x"] { assert!(!aguenta(&format!("{u}/x")), "{u}"); }
}

/// Uma passada inteira, antes e agora. `JUNTAS_CAPAS`: pasta com capas PNG de tamanho real.
#[test]
#[ignore = "mede"]
fn medir_capas_dos_classicos() {
    let (s, _vez) = Servidor::abrir();
    let mut capas: Vec<_> = std::fs::read_dir(std::env::var("JUNTAS_CAPAS").unwrap()).unwrap().flatten().map(|e| std::fs::read(e.path()).unwrap()).collect();
    capas.sort_by_key(Vec::len);
    let num = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (n, vezes) = (num("JUNTAS_N", 40), num("JUNTAS_VEZES", 5));
    let nomes = jogos(n);
    for (i, x) in nomes.iter().enumerate() { s.capa(REPO, x, 200, &capas[i % capas.len()]); }
    let chaves: Vec<_> = nomes.iter().map(|x| chave(x)).collect();
    for (atraso, mbits) in [(50, 100), (200, 20)] {
        s.atraso_ms.store(atraso, Relaxed);
        s.banda.store(mbits * 125_000, Relaxed);
        for (quantas, nome) in [(1, "antes"), (JUNTAS, "agora")] {
            QUANTAS.store(quantas, Relaxed);
            let mut t: Vec<f64> = (0..vezes).map(|_| { let p = Pasta::nova(&nomes); let i = Instant::now(); assert_eq!(p.buscar(&chaves).0, n); i.elapsed().as_secs_f64() }).collect();
            t.sort_by(f64::total_cmp);
            println!("JUNTAS\t{n} capas, {atraso} ms, {mbits} Mbit/s\t{nome}\tmediana {:.2} s\tpior {:.2}\t{:.0} ms por capa", t[vezes / 2], t[vezes - 1], t[vezes / 2] * 1000.0 / n as f64);
        }
    }
    QUANTAS.store(JUNTAS, Relaxed);
}
