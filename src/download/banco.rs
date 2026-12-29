//! O Real-Debrid de mentira: a API e o servidor dos arquivos, neste PC, com os defeitos que os
//! de verdade têm (limite por conexão, demora, queda no meio, conexão demais recusada).
//!
//! Serve aos testes e à medição. Nada daqui fala com a internet nem com a conta de ninguém.

use super::*;
use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::Instant;

pub(super) const MB: u64 = 1024 * 1024;

#[derive(Clone)]
pub(super) struct Regras {
    /// Bytes por segundo de CADA conexão. Zero: sem limite.
    pub por_conexao: u64,
    /// O caminho de ida e volta de um pedido de arquivo.
    pub demora_ms: u64,
    pub demora_api_ms: u64,
    /// Além destas, a conexão leva um 503. Zero: sem limite.
    pub max_conexoes: usize,
    /// Cada resposta cai depois destes bytes. Zero: nunca.
    pub cai_depois: u64,
    /// Só a primeira resposta anda a este ritmo (a conexão que ficou para trás).
    pub primeira_lenta: u64,
    /// O arquivo responde sempre com este status. Zero: normal.
    pub status_fixo: u16,
    /// O `unrestrict` recusa com (http, código).
    pub recusa_link: Option<(u16, i32)>,
    pub chunks: u32,
    pub arquivos: Vec<(String, u64)>,
    pub historico: usize,
    pub converte_ms: u64,
    pub prepara_ms: u64,
}

impl Default for Regras {
    fn default() -> Self {
        Regras {
            por_conexao: 0, demora_ms: 0, demora_api_ms: 0, max_conexoes: 0, cai_depois: 0, primeira_lenta: 0,
            status_fixo: 0, recusa_link: None, chunks: 16, arquivos: vec![("Jogo/jogo.bin".into(), 40 * MB)],
            historico: 0, converte_ms: 0, prepara_ms: 0,
        }
    }
}

#[derive(Default)]
pub(super) struct Contas {
    pub abertas: AtomicUsize,
    pub pico: AtomicUsize,
    pub recusadas: AtomicUsize,
    pub pedidos: AtomicUsize,
    pub links: AtomicUsize,
    adicionado: Mutex<Option<Instant>>,
    escolhido: Mutex<Option<Instant>>,
    primeira: AtomicUsize,
    /// A hora de cada pedido à API, para conferir o ritmo.
    pub api: Mutex<Vec<Instant>>,
}

pub(super) struct Servidor {
    pub base: String,
    pub contas: Arc<Contas>,
}

fn tabela() -> &'static [u8] {
    static T: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        (0..1_048_573).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
    })
}

/// Os bytes do arquivo `n` a partir de `de`: um pedaço que acaba onde a tabela dá a volta.
fn pedaco(n: usize, de: u64) -> &'static [u8] {
    let t = tabela();
    &t[((de + n as u64 * 7919) % t.len() as u64) as usize..]
}

pub(super) fn confere(caminho: &Path, n: usize, tamanho: u64) -> bool {
    let Ok(dados) = std::fs::read(caminho) else { return false };
    if dados.len() as u64 != tamanho { return false; }
    let mut i = 0;
    while i < dados.len() {
        let p = pedaco(n, i as u64);
        let k = p.len().min(dados.len() - i);
        if dados[i..i + k] != p[..k] { return false; }
        i += k;
    }
    true
}

pub(super) fn servir(regras: Regras) -> Servidor {
    let ouvinte = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", ouvinte.local_addr().unwrap().port());
    let contas = Arc::new(Contas::default());
    let (c, b) = (contas.clone(), base.clone());
    std::thread::spawn(move || {
        for fluxo in ouvinte.incoming().flatten() {
            let (regras, contas, base) = (regras.clone(), c.clone(), b.clone());
            std::thread::spawn(move || atender(fluxo, &regras, &contas, &base));
        }
    });
    Servidor { base, contas }
}

fn atender(mut fluxo: TcpStream, r: &Regras, c: &Contas, base: &str) {
    let _ = fluxo.set_nodelay(true);
    let mut leitor = BufReader::new(fluxo.try_clone().unwrap());
    loop {
        let mut linha = String::new();
        if leitor.read_line(&mut linha).unwrap_or(0) == 0 { return; }
        let mut partes = linha.split_whitespace();
        let (metodo, caminho) = (partes.next().unwrap_or("").to_string(), partes.next().unwrap_or("").to_string());
        let (mut range, mut corpo_n) = (None, 0usize);
        loop {
            let mut l = String::new();
            if leitor.read_line(&mut l).unwrap_or(0) == 0 { return; }
            let l = l.trim().to_ascii_lowercase();
            if l.is_empty() { break; }
            if let Some(v) = l.strip_prefix("range: bytes=") { range = Some(v.to_string()); }
            if let Some(v) = l.strip_prefix("content-length: ") { corpo_n = v.parse().unwrap_or(0); }
        }
        let mut corpo = vec![0u8; corpo_n];
        if std::io::Read::read_exact(&mut leitor, &mut corpo).is_err() { return; }
        let segue = match caminho.strip_prefix("/arquivo/").and_then(|n| n.parse::<usize>().ok()) {
            Some(n) => arquivo(&mut fluxo, r, c, n, range.as_deref()),
            None => api(&mut fluxo, r, c, base, &metodo, &caminho, &String::from_utf8_lossy(&corpo)),
        };
        if !segue { return; }
    }
}

fn arquivo(fluxo: &mut TcpStream, r: &Regras, c: &Contas, n: usize, range: Option<&str>) -> bool {
    c.pedidos.fetch_add(1, SeqCst);
    struct Sai<'a>(&'a AtomicUsize);
    impl Drop for Sai<'_> { fn drop(&mut self) { self.0.fetch_sub(1, SeqCst); } }
    let agora = c.abertas.fetch_add(1, SeqCst) + 1;
    let _sai = Sai(&c.abertas);
    std::thread::sleep(Duration::from_millis(r.demora_ms));
    let status = if r.status_fixo != 0 { r.status_fixo } else if r.max_conexoes > 0 && agora > r.max_conexoes { 503 } else { 206 };
    if status != 206 {
        c.recusadas.fetch_add(1, SeqCst);
        return write!(fluxo, "HTTP/1.1 {status} Nao\r\nContent-Length: 3\r\n\r\nnao").is_ok();
    }
    c.pico.fetch_max(agora, SeqCst);
    let total = r.arquivos[n].1;
    let (de, ate) = range.and_then(|v| v.split_once('-')).map_or((0, total), |(a, b)| (a.parse().unwrap_or(0), b.parse::<u64>().map_or(total, |b| (b + 1).min(total))));
    if de >= total {
        return write!(fluxo, "HTTP/1.1 416 Nao\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\n\r\n").is_ok();
    }
    if write!(fluxo, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {de}-{}/{total}\r\n\r\n", ate - de, ate - 1).is_err() { return false; }
    let ritmo = if r.primeira_lenta > 0 && c.primeira.fetch_add(1, SeqCst) == 0 { r.primeira_lenta } else { r.por_conexao };
    let (comeco, mut i) = (Instant::now(), de);
    while i < ate {
        let p = pedaco(n, i);
        let k = p.len().min((ate - i) as usize).min(64 * 1024);
        if fluxo.write_all(&p[..k]).is_err() { return false; }
        i += k as u64;
        if r.cai_depois > 0 && i - de >= r.cai_depois && i < ate { return false; }
        if ritmo > 0 {
            let devia = Duration::from_secs_f64((i - de) as f64 / ritmo as f64);
            if let Some(falta) = devia.checked_sub(comeco.elapsed()).filter(|f| f.as_millis() > 2) { std::thread::sleep(falta); }
        }
    }
    true
}

fn api(fluxo: &mut TcpStream, r: &Regras, c: &Contas, base: &str, metodo: &str, caminho: &str, corpo: &str) -> bool {
    c.api.lock().unwrap().push(Instant::now());
    std::thread::sleep(Duration::from_millis(r.demora_api_ms));
    let passou = |m: &Mutex<Option<Instant>>| m.lock().unwrap().map(|q| q.elapsed().as_millis() as u64);
    let (status, texto) = match (metodo, caminho.split('?').next().unwrap_or("")) {
        ("GET", "/torrents/activeCount") => (200, r#"{"nb":1,"limit":50}"#.to_string()),
        ("GET", "/torrents") => {
            let pagina: usize = caminho.rsplit("page=").next().and_then(|p| p.parse().ok()).unwrap_or(1);
            let v: Vec<_> = (0..r.historico).skip((pagina - 1) * 100).take(100).map(|i| serde_json::json!({"id": format!("H{i}"), "hash": format!("{i:040}"), "status": "downloaded"})).collect();
            (200, serde_json::Value::from(v).to_string())
        }
        ("POST", "/torrents/addMagnet") => {
            *c.adicionado.lock().unwrap() = Some(Instant::now());
            (201, r#"{"id":"T1","uri":""}"#.to_string())
        }
        ("POST", "/torrents/selectFiles/T1") => {
            c.escolhido.lock().unwrap().get_or_insert_with(Instant::now);
            (204, String::new())
        }
        ("GET", "/torrents/info/T1") => {
            let total: u64 = r.arquivos.iter().map(|a| a.1).sum();
            let escolheu = passou(&c.escolhido);
            let files: Vec<_> = r.arquivos.iter().enumerate().map(|(i, a)| serde_json::json!({"id": i + 1, "path": format!("/{}", a.0), "bytes": a.1, "selected": u8::from(escolheu.is_some())})).collect();
            let mut v = serde_json::json!({"id": "T1", "filename": "Jogo", "hash": "0123456789abcdef0123456789abcdef01234567", "bytes": total, "files": files, "links": []});
            let (status, progresso) = match (passou(&c.adicionado).unwrap_or(u64::MAX), escolheu) {
                (t, _) if t < r.converte_ms => ("magnet_conversion", 0),
                (_, None) => ("waiting_files_selection", 0),
                (_, Some(t)) if t < r.prepara_ms => ("downloading", t * 100 / r.prepara_ms),
                _ => ("downloaded", 100),
            };
            v["status"] = status.into();
            v["progress"] = progresso.into();
            if status == "downloading" { v["speed"] = (25 * MB).into(); v["seeders"] = 12.into(); }
            if status == "downloaded" { v["links"] = (0..r.arquivos.len()).map(|i| format!("https://real-debrid.com/d/F{i}")).collect::<Vec<_>>().into(); }
            (200, v.to_string())
        }
        ("POST", "/unrestrict/link") => {
            c.links.fetch_add(1, SeqCst);
            match r.recusa_link {
                Some((http, codigo)) => (http, format!(r#"{{"error":"x","error_code":{codigo}}}"#)),
                None => {
                    let n: usize = corpo.rsplit("%2FF").next().and_then(|n| n.parse().ok()).unwrap_or(0);
                    let nome = r.arquivos[n].0.rsplit('/').next().unwrap_or("").to_string();
                    (200, serde_json::json!({"filename": nome, "filesize": r.arquivos[n].1, "chunks": r.chunks, "download": format!("{base}/arquivo/{n}")}).to_string())
                }
            }
        }
        _ => (404, r#"{"error":"unknown_ressource","error_code":7}"#.to_string()),
    };
    if status == 204 { return write!(fluxo, "HTTP/1.1 204 Ok\r\n\r\n").is_ok(); }
    write!(fluxo, "HTTP/1.1 {status} Ok\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{texto}", texto.len()).is_ok()
}

pub(super) const IMA: &str = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";

pub(super) fn pasta(nome: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("matrix-banco-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) struct Corrida {
    /// Do pedido ao primeiro byte do jogo, e ao fim, em segundos.
    pub primeiro_byte: f64,
    pub fim: f64,
    pub mundo: Mundo,
    pub id: u64,
    /// Os (rótulo, motivo, caminho) diferentes que a linha mostrou, na ordem.
    pub vistas: Vec<Linha>,
}

/// O laço do serviço, sem a thread dele: põe o jogo na fila e anda até `para` dizer que chega.
pub(super) fn correr(raiz: &Path, base: &str, segundos: u64, mut para: impl FnMut(&mut Mundo, u64) -> bool) -> Corrida {
    let (eu, mut caixa) = tokio::sync::mpsc::unbounded_channel();
    let mut mundo = Mundo::novo(raiz.to_path_buf(), Prefs::default(), eu.clone());
    mundo.rd = Some(debrid::Client::em("chave-de-mentira", base).into());
    mundo.rd_checked = true;
    mundo.olhando = true;
    // Aberto há um tempo, como no dia a dia: nos primeiros segundos do programa os relógios
    // da fila ainda estão perto do zero, e a medida seria outra.
    if std::env::var_os("MEDE_RECEM_ABERTO").is_none() {
        mundo.inicio -= Duration::from_secs(600);
    }
    let shared = Arc::new(Shared { version: AtomicU64::new(0), snapshot: Default::default() });
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let comeco = Instant::now();
    let (mut primeiro_byte, mut fim, mut vistas) = (0.0, 0.0, Vec::<Linha>::new());
    let id = queue::identidade(IMA).0;
    rt.block_on(async {
        enfileirar(&mut mundo, "Jogo", IMA, None, 0);
        agendar(&mut mundo, &shared, &eu).await;
        while comeco.elapsed().as_secs() < segundos {
            let prazo = proximo_prazo(&mundo).unwrap_or(Duration::from_secs(1)).min(Duration::from_millis(100));
            match tokio::time::timeout(prazo, caixa.recv()).await {
                Ok(Some(comando)) => { tratar(&mut mundo, &shared, &eu, comando).await; agendar(&mut mundo, &shared, &eu).await; }
                _ => tique(&mut mundo, &shared, &eu).await,
            }
            if primeiro_byte == 0.0 && mundo.progresso.values().any(|b| b.load(SeqCst) > 0) { primeiro_byte = comeco.elapsed().as_secs_f64(); }
            if let Some(l) = montar_linhas(&mundo).into_iter().find(|l| l.id == id) {
                if vistas.last().is_none_or(|v| (&v.rotulo, &v.motivo) != (&l.rotulo, &l.motivo)) { vistas.push(l); }
            }
            if para(&mut mundo, id) { fim = comeco.elapsed().as_secs_f64(); break; }
        }
    });
    Corrida { primeiro_byte, fim, mundo, id, vistas }
}

pub(super) fn pronta(m: &mut Mundo, id: u64) -> bool {
    m.fila.get(id).is_some_and(|j| j.state == State::Pronta)
}

/* ------------------------------------------------------------------ */
/* Os testes                                                          */
/* ------------------------------------------------------------------ */

fn arquivo_de(c: &Corrida, n: usize) -> PathBuf {
    let job = c.mundo.fila.get(c.id).unwrap();
    job.pasta.join(&job.slots[n].nome)
}

/// Baixa tudo com estas regras e confere cada byte.
fn baixa_certo(nome: &str, regras: Regras) -> (Corrida, Servidor) {
    let raiz = pasta(nome);
    let s = servir(regras.clone());
    let c = correr(&raiz, &s.base, 50, pronta);
    assert!(c.fim > 0.0, "{nome}: não terminou: {:?}", c.vistas.last());
    for (n, (_, tamanho)) in regras.arquivos.iter().enumerate() {
        assert!(confere(&arquivo_de(&c, n), n, *tamanho), "{nome}: arquivo {n} errado");
    }
    let _ = std::fs::remove_dir_all(&raiz);
    (c, s)
}

#[test]
fn varias_conexoes_sem_passar_do_que_o_link_aceita() {
    for (chunks, no_maximo) in [(16, 16), (2, 2), (1, 1), (0, 1)] {
        let (_, s) = baixa_certo(&format!("chunks{chunks}"), Regras { chunks, por_conexao: 20 * MB, ..Default::default() });
        let pico = s.contas.pico.load(SeqCst);
        assert!(pico <= no_maximo && (no_maximo == 1 || pico > 1), "o link aceita {chunks}: {pico} conexões");
    }
}

/// A conexão que cai continua do byte em que parou, sem voltar para a fila e esperar cinco segundos.
#[test]
fn queda_no_meio_nao_para_o_download() {
    let (c, _) = baixa_certo("quedas", Regras { cai_depois: 3 * MB, por_conexao: 20 * MB, ..Default::default() });
    assert!(c.vistas.iter().all(|l| l.rotulo != "ESPERANDO"), "passou pela fila de espera");
}

/// O servidor que aceita três conexões fica com três, em vez de levar pedido recusado sem parar.
#[test]
fn conexao_demais_recusada_diminui() {
    let (_, s) = baixa_certo("cheio", Regras { max_conexoes: 3, por_conexao: 20 * MB, ..Default::default() });
    let n = s.contas.recusadas.load(SeqCst);
    assert!((1..=4).contains(&n), "{n} recusadas");
}

/// Uma conexão quase parada no pedaço da frente não segura as outras até o fim.
#[test]
fn a_conexao_que_fica_para_tras_e_trocada() {
    let (c, _) = baixa_certo("lenta", Regras { primeira_lenta: 100 * 1024, por_conexao: 20 * MB, ..Default::default() });
    assert!(c.fim < 15.0, "4 MB a 100 KB/s seriam 40 s: {:.1}", c.fim);
}

/// Parar no meio deixa no disco só o começo do arquivo, sem buraco, e a volta continua dele.
#[test]
fn parar_no_meio_e_voltar_continua_do_que_tem() {
    let raiz = pasta("pausa");
    let s = servir(Regras { por_conexao: 10 * MB, ..Default::default() });
    let c = correr(&raiz, &s.base, 30, |m, id| m.progresso.get(&id).is_some_and(|b| b.load(SeqCst) > 20 * MB) && {
        marcar_cancelamento(m, id);
        true
    });
    let parcial = c.mundo.fila.get(c.id).unwrap().parcial().unwrap();
    drop(c);
    // A thread que grava termina o que recebeu antes de soltar o arquivo.
    std::thread::sleep(Duration::from_millis(500));
    let ja = std::fs::metadata(&parcial).unwrap().len();
    assert!(ja >= 8 * MB && ja < 40 * MB, "{ja}");
    assert!(confere(&parcial, 0, ja), "o que está no disco é o começo do arquivo, sem buraco");
    let c = correr(&raiz, &s.base, 30, pronta);
    assert!(c.fim > 0.0 && confere(&arquivo_de(&c, 0), 0, 40 * MB));
    let inteiro = c.vistas.iter().find(|l| l.rotulo == "BAIXANDO").unwrap();
    assert!(inteiro.fracao >= 0.19, "recomeçou do zero: {}", inteiro.fracao);
    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn pausar_solta_o_arquivo_e_retomar_termina() {
    let raiz = pasta("pausar");
    let s = servir(Regras { por_conexao: 10 * MB, ..Default::default() });
    let (mut fase, mut quando) = (0, Instant::now());
    let c = correr(&raiz, &s.base, 40, |m, id| {
        match fase {
            0 if m.progresso.get(&id).is_some_and(|b| b.load(SeqCst) > 12 * MB) => {
                marcar_cancelamento(m, id);
                m.fila.ceder_a_vaga(id, State::Pausada, 0);
                (fase, quando) = (1, Instant::now());
            }
            1 if !m.cancelar.contains_key(&id) => {
                assert!(quando.elapsed().as_millis() < 1500, "a pausa demorou {:?}", quando.elapsed());
                assert_eq!(m.fila.get(id).unwrap().state, State::Pausada);
                retomar(m, id);
                fase = 2;
            }
            _ => {}
        }
        pronta(m, id)
    });
    assert!(fase == 2 && c.fim > 0.0 && confere(&arquivo_de(&c, 0), 0, 40 * MB));
    let _ = std::fs::remove_dir_all(&raiz);
}

/// Cada fase do Real-Debrid aparece, na ordem, com o que ela tem para dizer.
#[test]
fn a_linha_acompanha_o_real_debrid() {
    let (c, s) = baixa_certo("fases", Regras { demora_api_ms: 60, converte_ms: 1200, prepara_ms: 6000, por_conexao: 5 * MB, ..Default::default() });
    let mut rotulos: Vec<&str> = c.vistas.iter().map(|l| l.rotulo.as_str()).collect();
    rotulos.dedup();
    let ordem = ["ENVIANDO AO REAL-DEBRID", "LENDO O LINK NO REAL-DEBRID", "BAIXANDO NO REAL-DEBRID", "BAIXANDO", "PRONTA"];
    let mut resto = rotulos.iter();
    assert!(ordem.iter().all(|r| resto.any(|v| v == r)), "{rotulos:?}");
    let la = c.vistas.iter().find(|l| l.rotulo == "BAIXANDO NO REAL-DEBRID").unwrap();
    assert_eq!((la.velocidade.as_str(), la.caminho.as_str()), ("25,0 MB/s", "pelo Real-Debrid · 12 fontes"));
    // O ritmo deles: quatro por segundo é o teto.
    let api = s.contas.api.lock().unwrap();
    let durou = api.last().unwrap().duration_since(api[0]).as_secs_f64();
    assert!(durou >= (api.len() - 1) as f64 * 0.25 - 0.05, "{} pedidos em {durou:.1} s", api.len());
}

/// Quarenta partes não são quarenta paradas: o link da próxima já está na mão, e cada um é
/// pedido uma vez só.
#[test]
fn o_link_do_proximo_sai_adiantado_e_uma_vez_so() {
    let arquivos: Vec<_> = (0..6).map(|i| (format!("Jogo/p{i}.bin"), 3 * MB)).collect();
    let (_, s) = baixa_certo("partes", Regras { arquivos, ..Default::default() });
    assert_eq!(s.contas.links.load(SeqCst), 6);
    // Um `info` por escolha e um com os links; nenhum por arquivo.
    assert!(s.contas.api.lock().unwrap().len() <= 6 + 7, "{}", s.contas.api.lock().unwrap().len());
}

/// O que deu errado, com o nome dele.
#[test]
fn cada_recusa_diz_o_motivo() {
    for (recusa, espera, frase) in [
        ((503, 24), false, "o link foi removido"),
        ((403, 35), false, "não aceita este arquivo"),
        ((403, 20), false, "assinatura do Real-Debrid venceu"),
        ((503, 23), true, "limite de tráfego"),
        ((503, 25), true, "fora do ar"),
        ((429, 34), true, "pedidos demais"),
    ] {
        let raiz = pasta(&format!("recusa{}", recusa.1));
        let s = servir(Regras { recusa_link: Some(recusa), ..Default::default() });
        let c = correr(&raiz, &s.base, 20, |m, id| {
            // Sem o torrent: ele abriria o motor de verdade.
            if let Some(j) = m.fila.get_mut(id) { j.degraus = vec![Degrau::Debrid, Degrau::Entregar]; }
            m.fila.get(id).is_some_and(|j| !j.caiu.is_empty() || matches!(j.state, State::Esperando { .. }))
        });
        let linha = montar_linhas(&c.mundo).into_iter().find(|l| l.id == c.id).unwrap();
        assert!(linha.motivo.contains(frase), "{recusa:?}: {}", linha.motivo);
        assert_eq!(matches!(c.mundo.fila.get(c.id).unwrap().state, State::Esperando { .. }), espera, "{recusa:?}");
        // E continua dizendo depois de fechar e abrir.
        let volta = queue::parse(&queue::render_one(c.mundo.fila.get(c.id).unwrap())).unwrap();
        assert_eq!(volta.caiu, c.mundo.fila.get(c.id).unwrap().caiu);
        let _ = std::fs::remove_dir_all(&raiz);
    }
}

/// O arquivo que saiu do servidor não fica em laço: volta para a fila com o motivo.
#[test]
fn arquivo_que_saiu_do_servidor_volta_para_a_fila() {
    let raiz = pasta("404");
    let s = servir(Regras { status_fixo: 404, ..Default::default() });
    let c = correr(&raiz, &s.base, 20, |m, id| m.fila.get(id).is_some_and(|j| matches!(j.state, State::Esperando { .. })));
    assert!(c.vistas.iter().any(|l| l.motivo.contains("o arquivo saiu do servidor")), "{:?}", c.vistas.last());
    assert!(!alvo_parcial(&arquivo_de(&c, 0)).exists(), "a página de erro não vira arquivo");
    let _ = std::fs::remove_dir_all(&raiz);
}

/// Quanto processador este processo já gastou, em segundos.
fn processador() -> f64 {
    use windows::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentThread, GetThreadTimes}};
    let (mut a, mut b, mut nucleo, mut nosso) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { let _ = GetThreadTimes(GetCurrentThread(), &mut a, &mut b, &mut nucleo, &mut nosso); }
    let s = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 1e7;
    s(nucleo) + s(nosso)
}

/* A MEDIÇÃO, à mão: `--ignored --nocapture medicao_do_real_debrid`. Cada linha é um defeito da
 * vida real, e o mesmo código mede o antes e o depois. */
#[test]
#[ignore = "medição: leva minutos e grava alguns GB no disco"]
fn medicao_do_real_debrid() {
    let um = |mb: u64| vec![("Jogo/jogo.bin".to_string(), mb * MB)];
    let casos: Vec<(&str, u32, Regras)> = vec![
        ("1 arquivo 400 MB, 10 MB/s por conexao, 100 ms", 3, Regras { por_conexao: 10 * MB, demora_ms: 100, demora_api_ms: 150, arquivos: um(400), ..Default::default() }),
        ("1 arquivo 2 GB, sem limite", 3, Regras { demora_api_ms: 150, arquivos: um(2048), ..Default::default() }),
        ("40 arquivos de 8 MB, 20 MB/s por conexao, 100 ms", 3, Regras { por_conexao: 20 * MB, demora_ms: 100, demora_api_ms: 150, arquivos: (0..40).map(|i| (format!("Jogo/p{i:02}.bin"), 8 * MB)).collect(), ..Default::default() }),
        ("1 arquivo 200 MB, cai a cada 60 MB, 20 MB/s", 1, Regras { por_conexao: 20 * MB, demora_ms: 100, demora_api_ms: 150, cai_depois: 60 * MB, arquivos: um(200), ..Default::default() }),
        ("1 arquivo 200 MB, 503 acima de 3 conexoes, 10 MB/s", 1, Regras { por_conexao: 10 * MB, demora_ms: 100, demora_api_ms: 150, max_conexoes: 3, arquivos: um(200), ..Default::default() }),
        ("1 arquivo 40 MB, 250 torrents na conta", 3, Regras { demora_ms: 100, demora_api_ms: 150, historico: 250, ..Default::default() }),
    ];
    // `MEDE_CASO=0,2` mede só esses.
    let so = std::env::var("MEDE_CASO").unwrap_or_default();
    let so: Vec<usize> = so.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    for (_, (nome, vezes, regras)) in casos.into_iter().enumerate().filter(|(i, _)| so.is_empty() || so.contains(i)) {
        let total: u64 = regras.arquivos.iter().map(|a| a.1).sum();
        let mut v = Vec::new();
        for _ in 0..vezes {
            let s = servir(regras.clone());
            let raiz = pasta("medicao");
            let cpu = processador();
            let c = correr(&raiz, &s.base, 400, pronta);
            let cpu = processador() - cpu;
            let pasta_do_jogo = c.mundo.fila.get(c.id).unwrap().pasta.clone();
            let certo = c.fim > 0.0 && c.mundo.fila.get(c.id).unwrap().slots.iter().enumerate().all(|(n, sl)| confere(&pasta_do_jogo.join(&sl.nome), n, regras.arquivos[n].1));
            v.push((c.fim, c.primeiro_byte, cpu, certo, s.contas.pico.load(SeqCst), s.contas.api.lock().unwrap().len(), s.contas.recusadas.load(SeqCst)));
            let _ = std::fs::remove_dir_all(&raiz);
        }
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (fim, byte, cpu, _, pico, api, recusadas) = v[v.len() / 2];
        println!("MEDE {nome}: primeiro byte {byte:.1} s; fim {fim:.1} s (pior {:.1}); {:.0} MB/s depois do primeiro byte; rede {cpu:.2} s de processador; {pico} conexoes; {api} pedidos a API; {recusadas} recusadas; certo {}",
            v.last().unwrap().0, total as f64 / MB as f64 / (fim - byte).max(0.001), v.iter().all(|x| x.3));
    }
}
