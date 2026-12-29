//! O jogo sendo montado no Real-Debrid, e os links dele.
//!
//! O QUE SEGURAVA A LARGADA: cada pedido esperava o de antes voltar, a primeira pergunta só saía
//! três segundos depois de adicionar, outra três segundos depois de escolher os arquivos, e o
//! relógio da fila arredondava tudo para cima. Um jogo que o Real-Debrid JÁ TEM pronto levava
//! uns dez segundos para dar o primeiro byte. Aqui a pergunta seguinte sai assim que a resposta
//! anterior permite, e só espaça quando ele está mesmo trabalhando.
//!
//! FORA DO LAÇO DA FILA: a espera por uma resposta (até trinta segundos) parava também a pausa,
//! os outros downloads e a tela.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{debrid, Fim};
use crate::queue::{self, Why};
use debrid::{Client, Erro, Info, Status, Unrestricted};

/* ------------------------------------------------------------------ */
/* O que a linha diz                                                  */
/* ------------------------------------------------------------------ */

pub(super) const ROTULO_PREPARANDO: &str = "PREPARANDO NO REAL-DEBRID";
pub(super) const ROTULO_LINK: &str = "GERANDO O LINK";
/// Todos os rótulos desta parte, para quem precisa saber se a linha está andando.
pub(super) const ROTULOS: [&str; 8] = [
    ROTULO_PREPARANDO, ROTULO_LINK, "ENVIANDO AO REAL-DEBRID", "LENDO O LINK NO REAL-DEBRID", "ESCOLHENDO OS ARQUIVOS",
    "NA FILA DO REAL-DEBRID", "BAIXANDO NO REAL-DEBRID", "GUARDANDO NO REAL-DEBRID",
];
pub(super) const TRAVOU: &str = "o Real-Debrid ficou meia hora sem andar com este jogo · A tenta de novo";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Fase {
    #[default]
    Enviando,
    Lendo,
    Escolhendo,
    NaFila,
    Baixando,
    Guardando,
    /// Um estado que não estava na lista deles.
    Outra,
}

/// O que o Real-Debrid disse por último.
#[derive(Clone, Debug, Default)]
pub(super) struct Visto {
    pub fase: Fase,
    pub desde: Option<Instant>,
    pub progresso: u8,
    /// Bytes por segundo do lado DELES.
    pub velocidade: u64,
    pub fontes: u32,
    pub bytes: u64,
}

pub(super) struct DaLinha {
    pub rotulo: &'static str,
    pub motivo: String,
    pub fracao: f32,
    pub tamanho: String,
    pub velocidade: String,
    pub falta: String,
    pub fontes: String,
}

fn fontes_texto(n: u32) -> String {
    match n {
        0 => String::new(),
        1 => "1 fonte".into(),
        n => format!("{n} fontes"),
    }
}

/// "há 3 min". Vazio no primeiro minuto: aí ainda não é espera.
fn ha_quanto(desde: Option<Instant>) -> String {
    match desde.map_or(0, |d| d.elapsed().as_secs() / 60) {
        0 => String::new(),
        m @ 1..=59 => format!(" · há {m} min"),
        m => format!(" · há {} h", m / 60),
    }
}

impl Visto {
    fn de(info: &Info) -> Self {
        let fase = match info.status {
            Status::MagnetConversion => Fase::Lendo,
            Status::WaitingFilesSelection => Fase::Escolhendo,
            Status::Queued => Fase::NaFila,
            Status::Downloading => Fase::Baixando,
            Status::Compressing | Status::Uploading | Status::Downloaded => Fase::Guardando,
            _ => Fase::Outra,
        };
        Visto { fase, desde: None, progresso: info.progress, velocidade: info.velocidade, fontes: info.seeders, bytes: info.bytes }
    }

    /// Muda quando muda o que a linha mostra.
    pub fn assinatura(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (self.fase, self.progresso, self.velocidade, self.fontes, self.bytes, self.desde.map(|d| d.elapsed().as_secs() / 60)).hash(&mut h);
        h.finish()
    }

    /// O que a linha da tela de Downloads diz. `total`: o que a tarefa já sabia do tamanho.
    pub fn linha(&self, total: u64) -> DaLinha {
        let total = if total > 0 { total } else { self.bytes };
        let la = self.fase == Fase::Baixando;
        let fracao = if matches!(self.fase, Fase::Baixando | Fase::Guardando) { f32::from(self.progresso) / 100.0 } else { 0.0 };
        let vindo = (total as f64 * f64::from(self.progresso) / 100.0) as u64;
        let (rotulo, motivo) = match self.fase {
            Fase::Enviando => ("ENVIANDO AO REAL-DEBRID", "mandando o link do jogo para a sua conta".to_string()),
            Fase::Lendo => ("LENDO O LINK NO REAL-DEBRID", format!("procurando os dados do jogo{}", ha_quanto(self.desde))),
            Fase::Escolhendo => ("ESCOLHENDO OS ARQUIVOS", "marcando no Real-Debrid o que o jogo precisa".to_string()),
            Fase::NaFila => ("NA FILA DO REAL-DEBRID", format!("ele começa quando chegar a vez{}", ha_quanto(self.desde))),
            // Parado do lado deles não é a internet daqui: a pessoa precisa saber qual das duas.
            Fase::Baixando if self.velocidade == 0 && self.fontes == 0 => {
                ("BAIXANDO NO REAL-DEBRID", format!("ninguém está enviando o jogo ao Real-Debrid agora{}", ha_quanto(self.desde)))
            }
            Fase::Baixando => ("BAIXANDO NO REAL-DEBRID", "etapa 1 de 2: ele baixa primeiro, depois vem para este PC".to_string()),
            Fase::Guardando => ("GUARDANDO NO REAL-DEBRID", "quase lá: ele já baixou e está gerando os links".to_string()),
            Fase::Outra => (ROTULO_PREPARANDO, "o Real-Debrid está preparando o jogo".to_string()),
        };
        DaLinha {
            rotulo,
            motivo,
            fracao,
            tamanho: match (total, la) {
                (0, _) => String::new(),
                (t, true) => format!("{} de {}", queue::tamanho(vindo), queue::tamanho(t)),
                (t, false) => queue::tamanho(t),
            },
            velocidade: if la && self.velocidade > 0 { format!("{}/s", queue::tamanho(self.velocidade)) } else { String::new() },
            falta: if la { queue::falta_texto(total.saturating_sub(vindo), self.velocidade) } else { String::new() },
            fontes: if la || self.fase == Fase::Lendo { fontes_texto(self.fontes) } else { String::new() },
        }
    }
}

/* ------------------------------------------------------------------ */
/* A preparação                                                       */
/* ------------------------------------------------------------------ */

/// O que a preparação descobre. O laço da fila é quem muda a tarefa.
#[derive(Debug)]
pub enum Evento {
    Adicionado { debrid_id: String, de_novo: bool },
    /// Tudo no Real-Debrid, com os links.
    Pronto(Box<Info>),
    /// Era um link de hospedagem, e já veio o endereço.
    Arquivo(Box<Unrestricted>),
    Sumiu,
    ContaCheia,
    Morreu(Status),
    Erro(Erro),
}

pub(super) struct Preparo {
    pub vez: u64,
    pub rd: Arc<Client>,
    visto: Arc<Mutex<Visto>>,
    /// Segundos entre as perguntas, no mínimo (ver `ritmo`).
    espaco: Arc<AtomicUsize>,
    fase: Fase,
    tarefa: tokio::task::AbortHandle,
}

/// Pausar ou tirar da fila larga a preparação: ninguém mais pergunta por ela.
impl Drop for Preparo {
    fn drop(&mut self) {
        self.tarefa.abort();
    }
}

/// Com a tela de Downloads na frente, e sem ela.
const OLHANDO_S: usize = 4;
const LONGE_S: usize = 10;

/// Segundos entre duas perguntas sobre o mesmo jogo. Todos juntos nunca passam de uma pergunta
/// por segundo, contra as quatro que o Real-Debrid aceita: sobram as outras para os links.
fn espaco_entre_perguntas(quantos: usize, olhando: bool) -> usize {
    quantos.max(if olhando { OLHANDO_S } else { LONGE_S })
}

impl Preparo {
    pub fn comecar(vez: u64, rd: Arc<Client>, uri: String, debrid_id: String, pode_de_novo: bool, avisar: impl Fn(Evento) + Send + Sync + 'static) -> Self {
        let visto = Arc::new(Mutex::new(Visto { desde: Some(Instant::now()), ..Default::default() }));
        let espaco = Arc::new(AtomicUsize::new(OLHANDO_S));
        let (meu, passo, cliente) = (visto.clone(), espaco.clone(), rd.clone());
        let tarefa = tokio::spawn(async move {
            let fim = preparar(&cliente, &uri, debrid_id, pode_de_novo, &meu, &passo, &avisar).await;
            avisar(fim);
        }).abort_handle();
        Preparo { vez, rd, visto, espaco, fase: Fase::Enviando, tarefa }
    }

    pub fn visto(&self) -> Visto {
        self.visto.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn ritmo(&self, quantos: usize, olhando: bool) {
        self.espaco.store(espaco_entre_perguntas(quantos, olhando), Ordering::Relaxed);
    }

    pub fn mudou_de_fase(&mut self, fase: Fase) -> bool {
        std::mem::replace(&mut self.fase, fase) != fase
    }
}

async fn adicionar(rd: &Client, uri: &str) -> Result<String, Erro> {
    if uri.starts_with("http") {
        rd.add_torrent_url(uri).await
    } else if let Some(hash) = uri.strip_prefix("btih:") {
        rd.add_magnet(&format!("magnet:?xt=urn:btih:{hash}")).await
    } else {
        rd.add_magnet(uri).await
    }
}

/// O torrent na conta: o que já está lá, ou um novo.
async fn por_na_conta(rd: &Client, uri: &str) -> Result<String, Evento> {
    /* JÁ ESTÁ LÁ? Sem procurar, toda retomada re-adiciona o torrent e come vaga. E o teto da
     * conta vem dela, não de um número inventado: um pedido barato antes de gastar o
     * `addMagnet`, trocando um erro ambíguo por uma frase. OS DOIS LADO A LADO; o segundo só
     * vale se o primeiro não achou, porque o torrent que já está lá ocupa a própria vaga. */
    let hash = queue::infohash_de_magnet(uri).or_else(|| uri.strip_prefix("btih:").map(str::to_string));
    let procurar = async {
        match &hash {
            Some(hash) => rd.find_by_hash(hash).await,
            None => Ok(None),
        }
    };
    match tokio::join!(procurar, rd.active_count()) {
        (Ok(Some(achado)), _) => Ok(achado),
        (Err(erro), _) | (_, Err(erro)) => Err(Evento::Erro(erro)),
        (_, Ok((nb, limite))) if limite > 0 && nb >= limite => Err(Evento::ContaCheia),
        _ => adicionar(rd, uri).await.map_err(Evento::Erro),
    }
}

async fn preparar(rd: &Client, uri: &str, mut debrid_id: String, mut pode_de_novo: bool, visto: &Mutex<Visto>, espaco: &AtomicUsize, avisar: &(impl Fn(Evento) + Sync)) -> Evento {
    let de_hospedagem = uri.starts_with("http") && !uri.split('?').next().unwrap_or("").ends_with(".torrent");
    if de_hospedagem {
        return match rd.unrestrict(uri).await {
            Ok(file) => Evento::Arquivo(Box::new(file)),
            Err(erro) => Evento::Erro(erro),
        };
    }
    let mut refeito = debrid_id.is_empty();
    if debrid_id.is_empty() {
        debrid_id = match por_na_conta(rd, uri).await {
            Ok(novo) => novo,
            Err(fim) => return fim,
        };
        avisar(Evento::Adicionado { debrid_id: debrid_id.clone(), de_novo: false });
    }

    // Quantas perguntas nesta fase: as primeiras são seguidas, porque o que ele já tem fica
    // pronto na hora.
    let (mut fase, mut perguntas) = (Fase::Enviando, 0u32);
    loop {
        let info = match rd.info(&debrid_id).await {
            Ok(info) => info,
            /* O `id` GUARDADO É DICA, NÃO VERDADE. Não se sabe quanto tempo um registro
             * sobrevive do lado deles (os 30 dias documentados são dos LINKS). Refazer o
             * `addMagnet` é a resposta certa, uma vez; falhar a tarefa não é. */
            Err(Erro::NaoAchei) if !refeito => {
                refeito = true;
                debrid_id = match por_na_conta(rd, uri).await {
                    Ok(novo) => novo,
                    Err(fim) => return fim,
                };
                avisar(Evento::Adicionado { debrid_id: debrid_id.clone(), de_novo: false });
                continue;
            }
            Err(Erro::NaoAchei) => return Evento::Sumiu,
            Err(erro) => return Evento::Erro(erro),
        };
        let agora = Visto::de(&info);
        if agora.fase != fase {
            (fase, perguntas) = (agora.fase, 0);
        }
        {
            let mut v = visto.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let desde = if v.fase == agora.fase { v.desde } else { Some(Instant::now()) };
            *v = Visto { desde, ..agora };
        }

        let caminhos: Vec<&str> = info.arquivos.iter().map(|f| f.path.as_str()).collect();
        let valem = queue::escolher_arquivos(&caminhos);
        if info.status == Status::WaitingFilesSelection {
            let escolhidos: Vec<u32> = info.arquivos.iter().zip(&valem).filter(|(_, vale)| **vale).map(|(f, _)| f.id).collect();
            if let Err(erro) = rd.select(&debrid_id, &escolhidos).await {
                return Evento::Erro(erro);
            }
            // A escolha às vezes demora a valer: insiste, mas cada vez mais devagar.
            if perguntas > 0 {
                tokio::time::sleep(espera_da_pergunta(perguntas, espaco)).await;
            }
            perguntas += 1;
            continue;
        }

        /* O TORRENT JÁ ESTAVA NA CONTA COM ARQUIVOS DE FORA (a pessoa escolheu só alguns no
         * site, ou uma versão antiga daqui escolheu menos): o jogo viria pela metade e diria
         * "pronto". Adiciona de novo e escolhe tudo. Uma vez por tarefa. */
        let falta_arquivo = info.arquivos.iter().zip(&valem).any(|(f, vale)| *vale && !f.selected);
        if info.status == Status::Downloaded && falta_arquivo && pode_de_novo {
            pode_de_novo = false;
            if let Ok(novo) = adicionar(rd, uri).await {
                debrid_id = novo;
                avisar(Evento::Adicionado { debrid_id: debrid_id.clone(), de_novo: true });
                continue;
            }
        }
        if info.status.terminal_ruim() {
            return Evento::Morreu(info.status);
        }
        if info.status == Status::Downloaded && !info.links.is_empty() {
            // O número que perguntamos é o que vale, mesmo que a resposta não o repita.
            return Evento::Pronto(Box::new(Info { id: debrid_id, ..info }));
        }
        tokio::time::sleep(espera_da_pergunta(perguntas, espaco)).await;
        perguntas += 1;
    }
}

/// Meio segundo, um, dois, e daí no passo de sempre.
fn espera_da_pergunta(perguntas: u32, espaco: &AtomicUsize) -> Duration {
    let sempre = Duration::from_secs(espaco.load(Ordering::Relaxed) as u64);
    match perguntas {
        0..=2 => Duration::from_millis(500 << perguntas).min(sempre),
        _ => sempre,
    }
}

/* ------------------------------------------------------------------ */
/* Os links                                                           */
/* ------------------------------------------------------------------ */

/// Um link pedido adiantado vale por este tempo. Depois, outro: o de verdade dura mais, mas
/// "without any uptime guarantee".
const LINK_VALE: Duration = Duration::from_secs(30 * 60);

type Guardado = Arc<tokio::sync::Mutex<Option<(Instant, Unrestricted)>>>;

/// Os links de uma tarefa. SÓ NA MEMÓRIA: o endereço final dá acesso à conta paga.
pub(super) struct Links {
    debrid_id: String,
    /// Os da conta, um por arquivo. Vazio depois de reabrir o programa: aí pergunta de novo.
    da_conta: tokio::sync::Mutex<Vec<String>>,
    finais: Mutex<HashMap<usize, Guardado>>,
}

/// Por que um arquivo ficou sem endereço.
pub(super) enum SemLink {
    Erro(Erro),
    /// O torrent não está mais na conta.
    Sumiu,
    /// O torrent está lá, e este arquivo não tem link.
    NaoTem,
}

impl SemLink {
    pub fn para_a_fila(self, rd: &Arc<Client>) -> Fim {
        match self {
            SemLink::Erro(erro) => Fim::SemLink(erro, rd.clone()),
            SemLink::Sumiu => Fim::SumiuDaConta,
            SemLink::NaoTem => Fim::Degrau(Why::SemCaminho),
        }
    }
}

impl Links {
    pub fn novo(debrid_id: &str, da_conta: Vec<String>) -> Self {
        Links { debrid_id: debrid_id.to_string(), da_conta: tokio::sync::Mutex::new(da_conta), finais: Mutex::default() }
    }

    pub fn sao_de(&self, debrid_id: &str) -> bool {
        self.debrid_id == debrid_id
    }

    fn lugar(&self, i: usize) -> Guardado {
        self.finais.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(i).or_default().clone()
    }

    /// O que já veio com a preparação não se pede de novo.
    pub fn guardar(&self, i: usize, link: Unrestricted) {
        let pronto = Arc::new(tokio::sync::Mutex::new(Some((Instant::now(), link))));
        self.finais.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(i, pronto);
    }

    async fn pedir(&self, rd: &Client, i: usize) -> Result<Unrestricted, SemLink> {
        let da_conta = {
            let mut todos = self.da_conta.lock().await;
            if todos.is_empty() {
                *todos = match rd.info(&self.debrid_id).await {
                    Ok(info) => info.links,
                    Err(Erro::NaoAchei) => return Err(SemLink::Sumiu),
                    Err(erro) => return Err(SemLink::Erro(erro)),
                };
            }
            todos.get(i).cloned().filter(|l| !l.is_empty()).ok_or(SemLink::NaoTem)?
        };
        let pedido = rd.unrestrict(&da_conta).await;
        if matches!(pedido, Err(Erro::NaoAchei | Erro::Recusado { .. })) && self.debrid_id != "hoster" {
            // O link da conta também vence: a próxima tentativa pergunta os de agora.
            self.da_conta.lock().await.clear();
        }
        pedido.map_err(SemLink::Erro)
    }

    /// O endereço do arquivo `i`. USA UMA VEZ: se o download falhar, a tentativa seguinte pede
    /// outro. Quem chega com o pedido adiantado no ar espera por ele, em vez de pedir dois.
    pub async fn pegar(&self, rd: &Client, i: usize) -> Result<Unrestricted, SemLink> {
        let lugar = self.lugar(i);
        let mut guardado = lugar.lock().await;
        match guardado.take() {
            Some((quando, link)) if quando.elapsed() < LINK_VALE => Ok(link),
            _ => self.pedir(rd, i).await,
        }
    }

    async fn adiantar_um(&self, rd: &Client, i: usize) {
        let lugar = self.lugar(i);
        let mut guardado = lugar.lock().await;
        if guardado.as_ref().is_none_or(|(quando, _)| quando.elapsed() >= LINK_VALE) {
            // Falhou, falhou: quando chegar a vez, o pedido de verdade diz por quê.
            *guardado = self.pedir(rd, i).await.ok().map(|l| (Instant::now(), l));
        }
    }
}

/// Com pouco por baixar deste arquivo, pede o endereço dos seguintes. Nunca termina: quem
/// termina é o download, e larga isto.
pub(super) async fn adiantar(links: Arc<Links>, rd: Arc<Client>, seguintes: Vec<usize>, progresso: &AtomicU64, total: u64) {
    const PERTO_DO_FIM: u64 = 256 * 1024 * 1024;
    while total.saturating_sub(progresso.load(Ordering::Relaxed)) > PERTO_DO_FIM {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    // Numa tarefa solta: o arquivo que acaba antes da resposta não pode jogar o pedido fora.
    tokio::spawn(async move {
        for i in seguintes {
            links.adiantar_um(&rd, i).await;
        }
    });
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Requisição recusada CONTA no limite de 250 por minuto, então estourar prolonga o castigo.
    #[test]
    fn as_perguntas_cabem_no_ritmo() {
        for quantos in 1..=60 {
            for olhando in [false, true] {
                let por_segundo = quantos as f64 / espaco_entre_perguntas(quantos, olhando) as f64;
                assert!(por_segundo <= 1.0, "{quantos}: {por_segundo} por segundo, e o teto é 4,16");
            }
        }
    }

    #[test]
    fn cada_fase_diz_o_que_acontece() {
        let linha = |status: &str, v: serde_json::Value| {
            let mut corpo = serde_json::json!({"id": "T", "status": status, "bytes": 10_737_418_240u64});
            for (k, x) in v.as_object().unwrap() { corpo[k] = x.clone(); }
            Visto::de(&debrid::parse_info(corpo.to_string().as_bytes()).unwrap()).linha(0)
        };
        let nada = || serde_json::json!({});
        assert_eq!(Visto::default().linha(0).rotulo, "ENVIANDO AO REAL-DEBRID");
        assert_eq!(linha("queued", nada()).rotulo, "NA FILA DO REAL-DEBRID");
        let l = linha("downloading", serde_json::json!({"progress": 40, "speed": 26_214_400, "seeders": 12}));
        assert_eq!((l.rotulo, l.velocidade.as_str(), l.fontes.as_str(), l.fracao), ("BAIXANDO NO REAL-DEBRID", "25,0 MB/s", "12 fontes", 0.4));
        assert!(l.falta.starts_with("faltam ") && l.tamanho.contains(" de "), "{} / {}", l.falta, l.tamanho);
        let parado = linha("downloading", serde_json::json!({"progress": 40, "speed": 0, "seeders": 0}));
        assert!(parado.motivo.contains("ninguém"), "{}", parado.motivo);
        assert!(parado.velocidade.is_empty() && parado.falta.is_empty());
        for s in ["magnet_conversion", "waiting_files_selection", "queued", "downloading", "compressing", "uploading", "estado_novo"] {
            let l = linha(s, nada());
            assert!(ROTULOS.contains(&l.rotulo) && super::super::da_para_pausar(l.rotulo), "{s}: o A pausa");
            assert!(!l.motivo.is_empty(), "{s}");
        }
    }
}
