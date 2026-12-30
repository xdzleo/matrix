//! ATUALIZAR AS FONTES É PERGUNTAR O QUE MUDOU. Antes cada uma era baixada inteira, uma atrás da outra, e o
//! catálogo era montado de novo mesmo com tudo igual. Agora vai junto a marca (ETag) que o servidor deu da última
//! vez: ele responde "não mudou" sem mandar nada. As perguntas saem juntas; os arquivos que mudaram vêm um por vez,
//! com a rede inteira para cada um, como antes.
//!
//! A MARCA SÓ VALE COM A CÓPIA QUE ELA DESCREVE. Vai guardada com o tamanho e a conta do arquivo: apagado, cortado
//! ou trocado, a pergunta sai sem marca e a fonte vem inteira. Servidor sem ETag: vem inteira, como sempre.
use super::*;
use crate::mapa_junto::conta;
use std::collections::BTreeMap;
use std::time::Duration;

/// Perguntas ao mesmo tempo.
const JUNTAS: usize = 8;
/// O limite da resposta, e o de cada arquivo contado de quando chega a vez dele.
const LIMITE: Duration = Duration::from_secs(60);
/// O servidor que nem abre a conexão. O Windows insiste por 21 s, em cada fonte morta.
const CONEXAO: Duration = Duration::from_secs(15);
/// E o que já não abriu da última vez, na atualização de todas: dá para uma segunda tentativa do Windows (3 s).
const CONEXAO_MORTA: Duration = Duration::from_secs(5);
const MUDA: &str = "não consegui baixar a fonte: sem resposta do servidor";

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, Deserialize)]
#[serde(default)]
struct Marca { etag: String, tamanho: u64, conta: u64 }

pub(super) enum Veio { Igual, Bytes(Vec<u8>, Option<String>) }

/// A frase para a tela, e se vale pedir de novo sem outras fontes disputando a rede.
pub(super) struct Falha { pub frase: String, de_novo: bool }
impl From<String> for Falha { fn from(frase: String) -> Self { Self { frase, de_novo: false } } }

fn arquivo(raiz: &std::path::Path) -> PathBuf { raiz.join("fontes-marcas.json") }

fn ler_marcas(raiz: &std::path::Path) -> BTreeMap<String, Marca> {
    std::fs::read(arquivo(raiz)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn gravar_marcas(raiz: &std::path::Path, marcas: &BTreeMap<String, Marca>) {
    let destino = arquivo(raiz);
    let parcial = destino.with_extension("parcial");
    if std::fs::write(&parcial, serde_json::to_vec_pretty(marcas).unwrap_or_default()).is_ok() { let _ = std::fs::rename(&parcial, &destino); }
}

pub(super) fn cliente() -> Result<reqwest::Client, String> { cliente_com(CONEXAO) }

fn cliente_com(conexao: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(conexao)
        .user_agent(concat!("Vitrine/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "não consegui preparar a conexão".to_string())
}

/// Um pedido. Com `etag`, o servidor pode responder que a cópia daqui é a de agora.
pub(super) async fn pedir(cliente: &reqwest::Client, url: &str, etag: Option<&str>, vez: &tokio::sync::Semaphore) -> Result<Veio, Falha> {
    if let Some(path) = local_path(url) {
        return std::fs::read(&path).map(|b| Veio::Bytes(b, None)).map_err(|e| format!("não li o arquivo da fonte: {e}").into());
    }
    let mudo = || MUDA.to_string();
    let mut pedido = cliente.get(url);
    if let Some(etag) = etag { pedido = pedido.header("If-None-Match", etag); }
    let mut response = match tokio::time::timeout(LIMITE, pedido.send()).await {
        Err(_) => return Err(mudo().into()),
        Ok(Err(e)) => return Err(Falha { frase: mudo(), de_novo: !e.is_connect() && !e.is_builder() }),
        Ok(Ok(r)) => r,
    };
    let status = response.status().as_u16();
    if status == 304 && etag.is_some() { return Ok(Veio::Igual); }
    /* UM TETO. "Adicionar fonte" abre com o endereço copiado, e o copiado pode ser o
     * link direto de um jogo de dezenas de GB: ele vinha inteiro para a memória (60 s
     * de download, gigabytes numa rede rápida) e a falta de memória fecha o Tungsten.
     * A maior fonte conhecida tem dezenas de MB. */
    let grande = || Falha::from(format!("isso não é uma fonte: o endereço entrega um arquivo de mais de {} MB", FONTE_MAX >> 20));
    if response.content_length().is_some_and(|n| n > FONTE_MAX) { return Err(grande()); }
    let nova = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
    let mut body = Vec::new();
    {
        // Um arquivo por vez: juntos, numa rede lenta, todos passariam do limite.
        let _vez = vez.acquire().await;
        let caiu = || Falha { frase: "a conexão caiu no meio da fonte".to_string(), de_novo: true };
        let fim = tokio::time::Instant::now() + LIMITE;
        while let Some(pedaco) = tokio::time::timeout_at(fim, response.chunk()).await.map_err(|_| caiu())?.map_err(|_| caiu())? {
            if (body.len() + pedaco.len()) as u64 > FONTE_MAX { return Err(grande()); }
            body.extend_from_slice(&pedaco);
        }
    }
    if (200..300).contains(&status) {
        Ok(Veio::Bytes(body, nova))
    } else if is_bot_challenge(status, &body) {
        Err(CHALLENGE.to_string().into())
    } else if status == 404 || status == 410 {
        Err(format!("a fonte não existe mais nesse endereço ({status})").into())
    } else {
        Err(format!("o servidor da fonte recusou ({status})").into())
    }
}

/// O que veio de uma fonte. `da_copia`: da cópia pública, porque o endereço dela pede verificação.
type Resultado = Result<(Veio, bool), Falha>;

async fn uma(cliente: reqwest::Client, url: String, cache: PathBuf, marca: Option<Marca>, vez: std::sync::Arc<tokio::sync::Semaphore>) -> Resultado {
    // A marca só vai com a cópia que ela descreve ainda inteira no disco.
    let etag = marca.filter(|m| std::fs::read(&cache).is_ok_and(|b| b.len() as u64 == m.tamanho && conta(&b) == m.conta)).map(|m| m.etag);
    match pedir(&cliente, &url, etag.as_deref(), &vez).await {
        Ok(veio) => Ok((veio, false)),
        Err(f) if f.frase == CHALLENGE => {
            if let Some(copia) = copia_publica(&url) {
                if let Ok(Veio::Bytes(bytes, _)) = pedir(&cliente, &copia, None, &vez).await {
                    if Source::parse(&bytes).is_ok() { return Ok((Veio::Bytes(bytes, None), true)); }
                }
            }
            Err(f)
        }
        Err(f) => Err(f),
    }
}

/// Atualiza estas fontes no disco. Quem chama decide se o catálogo precisa ser montado (`marca_das_fontes`).
pub(super) async fn atualizar(shared: &std::sync::Arc<Shared>, catalogue: &Catalogue, urls: &[String]) {
    let total = urls.len();
    shared.publish(|s| {
        s.working = true;
        s.status = if total == 1 { "baixando a fonte".into() } else { format!("conferindo {total} fontes") };
    });
    let antes = ler_marcas(catalogue.root());
    let mut marcas = antes.clone();
    let estados = catalogue.states();
    match cliente().and_then(|c| Ok((c, cliente_com(CONEXAO_MORTA)?))) {
        Err(frase) => for url in urls { guardar(shared, catalogue, url, Err(frase.clone().into()), &mut marcas); },
        Ok((cliente, da_morta)) => {
            let vez = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
            let morta = |url: &String| total > 1 && estados.get(url).is_some_and(|e| e.problem == MUDA);
            let pedido = |url: &String| uma(if morta(url) { da_morta.clone() } else { cliente.clone() }, url.clone(), catalogue.cache_path(url), antes.get(url).cloned(), vez.clone());
            let mut fila = urls.iter();
            let mut em_curso = tokio::task::JoinSet::new();
            let mut de_novo = Vec::new();
            let mut feitas = 0;
            loop {
                while em_curso.len() < JUNTAS {
                    let Some(url) = fila.next() else { break };
                    let (url, pedido) = (url.clone(), pedido(url));
                    em_curso.spawn(async move { (url, pedido.await) });
                }
                let Some(pronta) = em_curso.join_next().await else { break };
                let Ok((url, resultado)) = pronta else { continue };
                feitas += 1;
                // Caiu com outras na mesma rede: mais uma vez no fim, sozinha.
                if total > 1 && matches!(&resultado, Err(f) if f.de_novo) { de_novo.push(url); } else { guardar(shared, catalogue, &url, resultado, &mut marcas); }
                if total > 1 && feitas < total { shared.publish(|s| s.status = format!("conferindo as fontes: {feitas} de {total}")); }
            }
            for url in de_novo {
                let resultado = pedido(&url).await;
                guardar(shared, catalogue, &url, resultado, &mut marcas);
            }
        }
    }
    if marcas != antes { gravar_marcas(catalogue.root(), &marcas); }
    shared.publish(|s| s.working = false);
}

fn guardar(shared: &std::sync::Arc<Shared>, catalogue: &Catalogue, url: &str, resultado: Resultado, marcas: &mut BTreeMap<String, Marca>) {
    let challenged = matches!(&resultado, Err(f) if f.frase == CHALLENGE);
    mark_protected(shared, url, challenged);
    match resultado {
        Ok((Veio::Igual, _)) => {
            catalogue.record(url, None);
            shared.publish(|s| if let Some(r) = s.rows.iter().find(|r| r.url == url) { s.status = format!("{}: {} títulos", r.name, r.titles); });
        }
        Ok((Veio::Bytes(bytes, etag), da_copia)) => {
            /* Interpretar ANTES de guardar. Gravar um arquivo que depois não
             * abre trocaria uma falha visível agora por uma falha silenciosa
             * na próxima abertura. */
            match Source::parse(&bytes) {
                Ok(source) => {
                    let count = source.usable().count();
                    let name = source.name.clone();
                    // Igual à que já está no disco: não regrava, e o catálogo continua valendo.
                    let igual = std::fs::read(catalogue.cache_path(url)).is_ok_and(|b| b == bytes);
                    if let Err(error) = if igual { Ok(()) } else { catalogue.store(url, &bytes) } {
                        shared.publish(move |s| s.status = format!("não gravei: {error}"));
                    } else {
                        match etag {
                            Some(etag) => { marcas.insert(url.to_string(), Marca { etag, tamanho: bytes.len() as u64, conta: conta(&bytes) }); }
                            None => { marcas.remove(url); }
                        }
                        catalogue.record(url, da_copia.then_some(AVISO_COPIA));
                        shared.publish(move |s| s.status = format!("{name}: {count} títulos"));
                    }
                }
                Err(error) => {
                    let frase = format!("a fonte não é um JSON válido: {error}");
                    catalogue.record(url, Some(&frase));
                    shared.publish(move |s| s.status = frase);
                }
            }
        }
        // A cópia importada pelo navegador continua valendo; só não atualiza.
        Err(_) if challenged && catalogue.cached(url).is_some() => {
            catalogue.record(url, Some(CHALLENGE));
            let name = catalogue.cached(url).map(|s| s.name).unwrap_or_default();
            shared.publish(move |s| s.status = format!("{name}: usando a cópia importada; o site pede verificação para atualizar"));
        }
        Err(f) => {
            catalogue.record(url, Some(&f.frase));
            shared.publish(move |s| s.status = f.frase);
        }
    }
}

/// Esquece a marca de uma fonte tirada da lista.
pub(super) fn esquecer(raiz: &std::path::Path, url: &str) {
    let mut marcas = ler_marcas(raiz);
    if marcas.remove(url).is_some() { gravar_marcas(raiz, &marcas); }
}

/// De que o catálogo na tela foi montado: o índice da Steam e os arquivos, com o estado das fontes à parte.
pub(super) type Montado = Option<(bool, Vec<(PathBuf, Option<(u64, std::time::SystemTime)>)>)>;

/// Atualiza e só monta o catálogo se algo mudou. `montado` é o disco de que saiu o que está na tela.
pub(super) async fn atualizar_e_mostrar(shared: &std::sync::Arc<Shared>, catalogue: &Catalogue, urls: &[String], steam: &mut Option<crate::steam::Index>, montado: &mut Montado) {
    let estado = catalogue.states_path();
    let agora = |steam: &Option<crate::steam::Index>| Some((steam.is_some(), catalogue.marca()));
    let sem_estado = |m: Montado| m.map(|(s, mut v)| { v.retain(|(a, _)| *a != estado); (s, v) });
    let antes = sem_estado(agora(steam));
    let em_dia = sem_estado(montado.clone()) == antes;
    atualizar(shared, catalogue, urls).await;
    ensure_steam(shared, catalogue, steam).await;
    let depois = agora(steam);
    if em_dia && sem_estado(depois.clone()) == antes {
        so_as_linhas(shared, catalogue);
    } else {
        publish_cached(shared, catalogue, steam.as_ref());
    }
    *montado = depois;
}

/// Os jogos são os mesmos: só a hora e o problema de cada fonte mudam na lista.
fn so_as_linhas(shared: &std::sync::Arc<Shared>, catalogue: &Catalogue) {
    let estados = catalogue.states();
    shared.publish(|s| {
        for r in &mut s.rows {
            let e = estados.get(&r.url).cloned().unwrap_or_default();
            (r.protected, r.updated, r.problem) = (e.problem == CHALLENGE, e.updated, e.problem);
        }
        s.protected = s.rows.iter().filter(|r| r.protected).map(|r| r.url.clone()).collect();
        s.status = match s.titles.len() { 0 => String::new(), n => format!("{n} no catálogo") };
    });
}

#[cfg(test)]
#[path = "fontes_novidade_testes.rs"]
mod testes;
