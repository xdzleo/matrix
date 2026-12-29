//! Um arquivo por várias conexões, gravado como se viesse por uma só.
//!
//! O QUE SEGURAVA: uma conexão com o Real-Debrid tem um teto (o do servidor, ou o que a
//! distância deixa), e o arquivo inteiro vinha por ela. A internet sobrava. O próprio
//! Real-Debrid diz, em cada link, quantas conexões aceita no arquivo (`chunks`): aqui se usam
//! várias, sem passar do que ele disse.
//!
//! O ARQUIVO NO DISCO NÃO MUDA DE FORMATO. Os pedaços chegam fora de ordem e esperam na
//! memória até o de antes chegar: o `.parcial` continua sendo o começo do arquivo, sem buraco.
//! É por isso que pausar, fechar, voltar para uma versão antiga e conferir o que baixou
//! continuam valendo como sempre: o tamanho dele diz até onde está certo. Gravar cada pedaço
//! no seu lugar pediria um mapa ao lado, e um mapa perdido daria um jogo com buraco no meio.
//!
//! QUANTAS CONEXÕES não é um número escolhido aqui: começa com poucas e só abre mais enquanto a
//! velocidade sobe. Com a internet já cheia, conexão a mais só pesa no roteador e no jogo aberto.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;

use super::Parada;
use crate::queue::{self, Why};

/// O máximo por arquivo, mesmo que o Real-Debrid aceite mais.
pub(super) const POR_ARQUIVO: usize = 12;
/// O máximo somando todos os downloads do Real-Debrid que andam juntos.
pub(super) const NO_TOTAL: usize = 16;
const INICIAL: usize = 4;

const MB: u64 = 1024 * 1024;
/// O menor e o maior pedaço pedido de uma vez.
pub(super) const PEDACO_MIN: u64 = 4 * MB;
const PEDACO_MAX: u64 = 16 * MB;
/// Quanto pode estar na memória esperando o pedaço da frente ou o disco. É também o que
/// segura a rede quando o disco não acompanha.
const JANELA: u64 = 128 * MB;
/// A mesma conta para uma conexão só, que nunca espera pedaço nenhum.
const JANELA_DE_UMA: u64 = 32 * MB;

/// Conexão muda: com outras andando, larga esta logo em vez de esperar o prazo do cliente.
const MUDA: Duration = Duration::from_secs(10);
/// Sem um byte por NENHUMA conexão: aí é a rede, e quem decide é a fila.
const SEM_REDE: Duration = Duration::from_secs(15);
/// De quanto em quanto se mede se a última conexão aberta ajudou.
const MEDE: Duration = Duration::from_secs(2);
/// Não ajudou: quanto tempo até tentar outra vez.
const SOSSEGA: Duration = Duration::from_secs(45);

/// O que a fila e a tela sabem das conexões de um download.
pub(super) struct Conexoes {
    /// Quantas ele pode ter agora (a parte dele em `NO_TOTAL`).
    pub teto: AtomicUsize,
    pub abertas: AtomicUsize,
    /// Quantas o Real-Debrid aceita neste arquivo.
    pub do_link: AtomicUsize,
    /// Pedindo o endereço do arquivo ao Real-Debrid; ainda não há o que baixar.
    pub pedindo_link: AtomicBool,
}

impl Conexoes {
    pub fn ate(teto: usize) -> Self {
        Conexoes { teto: AtomicUsize::new(teto), abertas: AtomicUsize::new(0), do_link: AtomicUsize::new(usize::MAX), pedindo_link: AtomicBool::new(false) }
    }

    /// Quantas dá para abrir agora: a parte dele, sem passar do que o link aceita.
    pub fn pode(&self) -> usize {
        self.teto.load(Ordering::Relaxed).min(self.do_link.load(Ordering::Relaxed)).max(1)
    }

    /// Muda quando muda o que a linha mostra delas.
    pub fn assinatura(&self) -> u64 {
        self.abertas.load(Ordering::Relaxed) as u64 * 2 + u64::from(self.pedindo_link.load(Ordering::Relaxed))
    }
}

/* ------------------------------------------------------------------ */
/* Quem grava                                                         */
/* ------------------------------------------------------------------ */

/// A thread que grava. NO FIO DA REDE, cada `sync_data` parava todos os downloads juntos
/// enquanto o disco confirmava 8 MiB.
pub(super) struct Gravador {
    tx: Option<std::sync::mpsc::Sender<Bytes>>,
    estado: Arc<Gravado>,
    fim: Option<tokio::sync::oneshot::Receiver<bool>>,
    mandado: u64,
}

struct Gravado {
    ate: AtomicU64,
    falhou: AtomicBool,
    andou: tokio::sync::Notify,
}

impl Gravador {
    /// `arquivo` já está cortado e posicionado em `de`.
    pub fn novo(arquivo: File, de: u64) -> Result<Self, Parada> {
        let (tx, rx) = std::sync::mpsc::channel::<Bytes>();
        let (avisa, fim) = tokio::sync::oneshot::channel();
        let estado = Arc::new(Gravado { ate: AtomicU64::new(de), falhou: AtomicBool::new(false), andou: tokio::sync::Notify::new() });
        let meu = estado.clone();
        std::thread::Builder::new()
            .name("vitrine-grava".into())
            .spawn(move || {
                /* PRIORIDADE DE SEMPRE. Gravar quase não usa o processador, mas com ele cheio (um jogo pesado, uma
                 * instalação) a prioridade baixa deixava esta thread sem vez, e o download inteiro esperava por ela. */
                let certo = gravar_tudo(arquivo, de, &rx, &meu);
                meu.falhou.store(!certo, Ordering::Release);
                // Quem ainda esperava lugar precisa saber que não vai ter.
                drop(rx);
                meu.andou.notify_one();
                let _ = avisa.send(certo);
            })
            .map_err(|_| Parada::Espera(Why::ArquivoSumiu))?;
        Ok(Gravador { tx: Some(tx), estado, fim: Some(fim), mandado: de })
    }

    pub fn gravado(&self) -> u64 {
        self.estado.ate.load(Ordering::Acquire)
    }

    /// Entrega o que vem logo depois do último entregue. `false`: o disco recusou.
    pub fn mandar(&mut self, dados: Bytes) -> bool {
        self.mandado += dados.len() as u64;
        !self.estado.falhou.load(Ordering::Acquire) && self.tx.as_ref().is_some_and(|tx| tx.send(dados).is_ok())
    }

    /// Espera o disco alcançar, com no máximo `sobra` por gravar.
    async fn alcancar(&self, sobra: u64) {
        while self.mandado.saturating_sub(self.gravado()) > sobra && !self.estado.falhou.load(Ordering::Acquire) {
            let _ = tokio::time::timeout(Duration::from_millis(100), self.estado.andou.notified()).await;
        }
    }

    /// Termina de gravar o que já foi entregue e confirma no disco. `Err`: não coube.
    pub async fn fechar(&mut self) -> Result<u64, Parada> {
        self.tx = None;
        let certo = match self.fim.take() {
            Some(fim) => fim.await.unwrap_or(false),
            None => !self.estado.falhou.load(Ordering::Acquire),
        };
        /* Disco cheio NÃO é falha: é condição do mundo, e a tarefa volta sozinha quando
         * alguém apagar alguma coisa. */
        if certo { Ok(self.gravado()) } else { Err(Parada::Espera(Why::SemEspaco)) }
    }
}

fn gravar_tudo(mut arquivo: File, de: u64, rx: &std::sync::mpsc::Receiver<Bytes>, estado: &Gravado) -> bool {
    let mut ate = de;
    while let Ok(dados) = rx.recv() {
        let mut resto = &dados[..];
        while !resto.is_empty() {
            /* PARA E CONFIRMA EM CADA MÚLTIPLO DE 8 MiB, e não "a cada 8 MiB recebidos": é no
             * múltiplo que a retomada confia (`queue::corte_sincronizado`). */
            let cabe = (queue::SINCRONIZA_BYTES - ate % queue::SINCRONIZA_BYTES).min(resto.len() as u64) as usize;
            if arquivo.write_all(&resto[..cabe]).is_err() {
                let _ = arquivo.sync_data();
                return false;
            }
            ate += cabe as u64;
            resto = &resto[cabe..];
            if ate % queue::SINCRONIZA_BYTES == 0 {
                let _ = arquivo.sync_data();
            }
            estado.ate.store(ate, Ordering::Release);
            estado.andou.notify_one();
        }
    }
    let _ = arquivo.sync_data();
    true
}

/* ------------------------------------------------------------------ */
/* O que as conexões dividem                                          */
/* ------------------------------------------------------------------ */

pub(super) struct Comum<'a> {
    pub progresso: &'a Arc<AtomicU64>,
    pub cancelar: &'a AtomicBool,
    pub limite: &'a AtomicU64,
}

/// Cedendo a internet a outro download: a espera depois de cada pedaço segura o servidor. A
/// hora de seguir é uma só para todas as conexões; cada uma com a sua daria o limite vezes elas.
#[derive(Clone)]
struct Torneira(Arc<Mutex<Instant>>, Arc<AtomicU64>);

impl Torneira {
    fn nova() -> Self {
        Torneira(Arc::new(Mutex::new(Instant::now())), Arc::new(AtomicU64::new(0)))
    }
    async fn passar(&self, bytes: usize) {
        let teto = self.1.load(Ordering::Relaxed);
        if teto == 0 { return; }
        let ate = {
            let mut hora = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *hora = (*hora).max(Instant::now()) + Duration::from_secs_f64(bytes as f64 / teto as f64);
            *hora
        };
        tokio::time::sleep_until(ate.into()).await;
    }
}

/// Uma conexão só, do começo ao fim: o direto, e o servidor que não corta em pedaços.
pub(super) async fn por_uma(mut resposta: reqwest::Response, gravador: &mut Gravador, c: &Comum<'_>) -> Result<(), Parada> {
    let torneira = Torneira::nova();
    let mut recebidos = gravador.gravado();
    loop {
        if c.cancelar.load(Ordering::Acquire) {
            return Err(Parada::Cancelada);
        }
        torneira.1.store(c.limite.load(Ordering::Relaxed), Ordering::Relaxed);
        // O prazo curto é só para olhar a pausa; o da conexão muda é o do cliente.
        let Ok(pedaco) = tokio::time::timeout(Duration::from_millis(250), resposta.chunk()).await else { continue };
        let Some(pedaco) = pedaco.map_err(|_| Parada::Espera(Why::Rede))? else { return Ok(()) };
        let n = pedaco.len();
        recebidos += n as u64;
        c.progresso.store(recebidos, Ordering::Relaxed);
        if !gravador.mandar(pedaco) {
            return Err(Parada::Espera(Why::SemEspaco));
        }
        gravador.alcancar(JANELA_DE_UMA).await;
        torneira.passar(n).await;
    }
}

/* ------------------------------------------------------------------ */
/* Várias conexões                                                    */
/* ------------------------------------------------------------------ */

/// Um pedaço do arquivo, com o que já veio dele: a conexão que cai devolve o que trouxe.
struct Pedaco {
    de: u64,
    ate: u64,
    dados: Vec<u8>,
    /// Quantas vezes já foi trocado de conexão por andar devagar.
    trocas: u8,
}

/// Um pedaço andando.
struct Corre {
    recebido: AtomicU64,
    desde: Instant,
    larga: tokio::sync::Notify,
}

enum Fim {
    Inteiro,
    /// A conexão caiu, calou ou veio pela metade.
    Caiu,
    /// Mandaram largar: outra conexão continua daqui.
    Largou,
    /// O servidor respondeu que não: o status e o `Retry-After`.
    Recusou(u16, Option<u64>),
    /// Respondeu outra coisa que não o pedaço pedido deste arquivo.
    Trocado,
}

/// O tamanho do próximo pedaço: uns dois segundos de uma conexão. Curto demais, ela passa o
/// tempo pedindo; comprido demais, o da frente segura os outros na memória.
fn tamanho_do_pedaco(por_conexao: f64, conexoes: usize) -> u64 {
    let cabe = (JANELA / (2 * conexoes.max(1) as u64)).clamp(PEDACO_MIN, PEDACO_MAX);
    ((por_conexao * 2.0) as u64).clamp(PEDACO_MIN, cabe)
}

/// O que cada conexão precisa saber para pedir um pedaço.
struct Pedido {
    http: reqwest::Client,
    endereco: String,
    total: u64,
    recebidos: AtomicU64,
    torneira: Torneira,
}

/// Traz um pedaço (ou o que falta dele). `pronta`: a resposta que já veio com ele.
async fn trazer(p: Arc<Pedido>, mut b: Pedaco, corre: Arc<Corre>, pronta: Option<reqwest::Response>) -> (Pedaco, Fim) {
    let tamanho = (b.ate - b.de) as usize;
    b.dados.reserve_exact(tamanho.saturating_sub(b.dados.len()));
    let fim = tokio::select! {
        _ = corre.larga.notified() => Fim::Largou,
        fim = trazer_mesmo(&p, &mut b, &corre, pronta) => fim,
    };
    (b, fim)
}

async fn trazer_mesmo(p: &Pedido, b: &mut Pedaco, corre: &Corre, pronta: Option<reqwest::Response>) -> Fim {
    let mut resposta = match pronta {
        Some(r) => r,
        None => {
            let de = b.de + b.dados.len() as u64;
            let pedido = p.http.get(&p.endereco)
                .header("Range", format!("bytes={de}-{}", b.ate - 1))
                .header("Accept-Encoding", "identity")
                .send();
            let r = match tokio::time::timeout(MUDA * 2, pedido).await {
                Ok(Ok(r)) => r,
                _ => return Fim::Caiu,
            };
            let texto = |nome: &str| r.headers().get(nome).and_then(|v| v.to_str().ok()).map(str::to_string);
            let status = r.status().as_u16();
            if status >= 400 {
                return Fim::Recusou(status, texto("retry-after").and_then(|v| v.trim().parse().ok()));
            }
            /* CADA PEDAÇO PROVA QUE É DESTE ARQUIVO E DESTE LUGAR. Um 200 com o arquivo inteiro,
             * ou um começo diferente do pedido, daria um jogo do tamanho certo com o miolo errado. */
            let faixa = texto("content-range");
            let codificado = texto("content-encoding").is_some_and(|e| !e.trim().is_empty() && !e.trim().eq_ignore_ascii_case("identity"));
            if status != 206 || codificado
                || queue::inicio_do_range(faixa.as_deref()) != Some(de)
                || queue::total_da_resposta(status, faixa.as_deref(), None).is_some_and(|t| t != p.total)
            {
                return Fim::Trocado;
            }
            r
        }
    };
    let tamanho = (b.ate - b.de) as usize;
    while b.dados.len() < tamanho {
        let Ok(Ok(Some(pedaco))) = tokio::time::timeout(MUDA, resposta.chunk()).await else { return Fim::Caiu };
        let vale = pedaco.len().min(tamanho - b.dados.len());
        b.dados.extend_from_slice(&pedaco[..vale]);
        corre.recebido.fetch_add(vale as u64, Ordering::Relaxed);
        p.recebidos.fetch_add(vale as u64, Ordering::Relaxed);
        p.torneira.passar(vale).await;
    }
    // O fim da resposta é lido até o fim, senão a conexão não serve para o pedaço seguinte.
    let _ = tokio::time::timeout(Duration::from_millis(200), resposta.chunk()).await;
    Fim::Inteiro
}

/// Quantas conexões querer, medindo.
struct Quantas {
    alvo: usize,
    /// Quantas havia antes da última que se abriu, e a velocidade delas.
    antes: usize,
    velocidade: f64,
    medindo: (Instant, u64),
    /// Até quando não abrir mais nenhuma.
    sossega: Option<Instant>,
}

impl Quantas {
    fn nova(teto: usize) -> Self {
        let alvo = INICIAL.min(teto).max(1);
        Quantas { alvo, antes: alvo, velocidade: 0.0, medindo: (Instant::now(), 0), sossega: None }
    }

    /// Uma medida: `cheias` diz se todas as conexões pedidas estavam mesmo andando.
    fn medir(&mut self, agora: Instant, recebidos: u64, teto: usize, cheias: bool) {
        let dt = agora.duration_since(self.medindo.0);
        if dt < MEDE {
            return;
        }
        let v = recebidos.saturating_sub(self.medindo.1) as f64 / dt.as_secs_f64();
        self.medindo = (agora, recebidos);
        if !cheias {
            return;
        }
        if self.sossega.is_some_and(|ate| agora < ate) {
            return;
        }
        if self.sossega.take().is_some() {
            // Passou o sossego: a rede pode ter mudado. A medida de agora é a nova base.
            self.velocidade = v;
            self.antes = self.alvo;
            self.alvo = (self.alvo + 2).min(teto);
            return;
        }
        if v > self.velocidade * 1.08 {
            self.velocidade = v;
            self.antes = self.alvo;
            self.alvo = (self.alvo + 2).min(teto);
        } else {
            // As duas últimas não trouxeram nada: fecham, e fica assim por um tempo.
            self.alvo = self.antes;
            self.sossega = Some(agora + SOSSEGA);
        }
    }

    /// O servidor recusou uma conexão com `andando` outras de pé: é o tanto que ele aceita.
    fn recusada(&mut self, agora: Instant, andando: usize) {
        self.alvo = andando.max(1);
        self.antes = self.alvo;
        self.sossega = Some(agora + SOSSEGA);
    }
}

/// O arquivo em pedaços, por quantas conexões ajudarem. `primeira` é a resposta do primeiro
/// pedaço (`de..de + PEDACO_MIN`), que já provou que o servidor corta e que o arquivo é este.
#[allow(clippy::too_many_arguments)]
pub(super) async fn por_varias(
    http: &reqwest::Client,
    endereco: &str,
    primeira: reqwest::Response,
    total: u64,
    gravador: &mut Gravador,
    conexoes: &Conexoes,
    c: &Comum<'_>,
) -> Result<(), Parada> {
    /// Fecha a conta das conexões por qualquer saída.
    struct Zera<'a>(&'a AtomicUsize);
    impl Drop for Zera<'_> {
        fn drop(&mut self) { self.0.store(0, Ordering::Relaxed); }
    }
    let _zera = Zera(&conexoes.abertas);

    let de = gravador.gravado();
    let pedido = Arc::new(Pedido {
        http: http.clone(),
        endereco: endereco.to_string(),
        total,
        recebidos: AtomicU64::new(0),
        torneira: Torneira::nova(),
    });
    let mut andando = tokio::task::JoinSet::new();
    let mut correndo: BTreeMap<u64, Arc<Corre>> = BTreeMap::new();
    // Os que voltaram pela metade, e os inteiros esperando o de antes.
    let mut devolvidos: BTreeMap<u64, Pedaco> = BTreeMap::new();
    let mut prontos: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let (mut proximo, mut entregue) = (de, de);
    let mut quantas = Quantas::nova(conexoes.pode());
    // Bytes por segundo de uma conexão, pelos pedaços que terminaram.
    let mut por_conexao = 0.0f64;
    let (mut quedas, mut sozinha_recusada) = (0u32, 0u32);
    let mut segura_ate: Option<Instant> = None;
    let (mut ultimo, mut ultimos_bytes) = (Instant::now(), 0u64);
    let mut primeira = Some(primeira);

    loop {
        if c.cancelar.load(Ordering::Acquire) {
            return Err(Parada::Cancelada);
        }
        let agora = Instant::now();
        let limite = c.limite.load(Ordering::Relaxed);
        pedido.torneira.1.store(limite, Ordering::Relaxed);
        let teto = conexoes.pode();

        while prontos.first_key_value().is_some_and(|(k, _)| *k == entregue) {
            let Some((_, dados)) = prontos.pop_first() else { break };
            entregue += dados.len() as u64;
            if !gravador.mandar(dados.into()) {
                return Err(Parada::Espera(Why::SemEspaco));
            }
        }
        if entregue >= total {
            return Ok(());
        }

        // Abre o que falta abrir. O que voltou vem antes: é ele que segura os outros.
        let mut faltou_o_que_pedir = false;
        while andando.len() < quantas.alvo.min(teto) && segura_ate.is_none_or(|ate| agora >= ate) {
            let b = if let Some((_, b)) = devolvidos.pop_first() {
                b
            } else if proximo < total && proximo < gravador.gravado() + JANELA {
                // O primeiro tem o tamanho do que já foi pedido.
                let n = if primeira.is_some() { PEDACO_MIN } else { tamanho_do_pedaco(por_conexao, quantas.alvo.min(teto)) };
                let ate = (proximo + n).min(total);
                let b = Pedaco { de: proximo, ate, dados: Vec::new(), trocas: 0 };
                proximo = ate;
                b
            } else {
                faltou_o_que_pedir = true;
                break;
            };
            let corre = Arc::new(Corre { recebido: AtomicU64::new(0), desde: agora, larga: tokio::sync::Notify::new() });
            correndo.insert(b.de, corre.clone());
            andando.spawn(trazer(pedido.clone(), b, corre, primeira.take()));
        }
        conexoes.abertas.store(andando.len(), Ordering::Relaxed);

        /* A QUE FICOU PARA TRÁS. Há conexão parada sem nada para pedir (a memória encheu
         * esperando o pedaço da frente, ou o arquivo está no fim) e a da frente anda muito
         * abaixo das outras: larga, e uma conexão nova continua do byte em que ela estava. */
        if faltou_o_que_pedir && por_conexao > 0.0 && limite == 0 {
            if let Some((_, corre)) = correndo.first_key_value() {
                let idade = corre.desde.elapsed().as_secs_f64();
                if idade > 2.0 && (corre.recebido.load(Ordering::Relaxed) as f64) < idade * por_conexao / 3.0 {
                    corre.larga.notify_one();
                }
            }
        }

        tokio::select! {
            Some(veio) = andando.join_next() => {
                // Uma tarefa que quebrou levaria o pedaço junto: a fila recomeça do disco.
                let Ok((mut b, fim)) = veio else { return Err(Parada::Espera(Why::Rede)) };
                let agora = Instant::now();
                if let Some(corre) = correndo.remove(&b.de) {
                    let s = corre.desde.elapsed().as_secs_f64();
                    if matches!(fim, Fim::Inteiro) && s > 0.05 {
                        let v = corre.recebido.load(Ordering::Relaxed) as f64 / s;
                        por_conexao = if por_conexao == 0.0 { v } else { por_conexao * 0.7 + v * 0.3 };
                    }
                    if corre.recebido.load(Ordering::Relaxed) > 0 { quedas = 0; }
                }
                match fim {
                    Fim::Inteiro => {
                        sozinha_recusada = 0;
                        prontos.insert(b.de, b.dados);
                        continue;
                    }
                    Fim::Largou => {
                        b.trocas += 1;
                        // Trocar não resolveu duas vezes: é a internet, e não a conexão.
                        if b.trocas >= 2 { por_conexao = 0.0; }
                    }
                    Fim::Caiu => {
                        quedas += 1;
                        segura_ate = Some(agora + Duration::from_millis(100 << quedas.min(5)));
                    }
                    Fim::Trocado | Fim::Recusou(..) if andando.is_empty() => {
                        let (status, espera) = match fim { Fim::Recusou(s, e) => (s, e), _ => (0, None) };
                        sozinha_recusada += 1;
                        /* 408, 429 E 503 QUEREM DIZER "DE NOVO MAIS TARDE". O resto (link morto,
                         * proibido) não muda esperando: a fila pede um link novo. */
                        if !matches!(status, 408 | 429 | 503) || sozinha_recusada > 4 {
                            let why = if status >= 400 { Why::ServidorRecusou(status) } else { Why::Rede };
                            return Err(Parada::Recusada { why, frase: "o servidor recusou" });
                        }
                        segura_ate = Some(agora + Duration::from_secs(espera.unwrap_or(u64::from(sozinha_recusada)).clamp(1, 30)));
                    }
                    Fim::Trocado | Fim::Recusou(..) => quantas.recusada(agora, andando.len()),
                }
                devolvidos.insert(b.de, b);
            }
            _ = gravador.estado.andou.notified() => {
                if gravador.estado.falhou.load(Ordering::Acquire) {
                    return Err(Parada::Espera(Why::SemEspaco));
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }

        let recebidos = pedido.recebidos.load(Ordering::Relaxed);
        c.progresso.store(de + recebidos, Ordering::Relaxed);
        if recebidos != ultimos_bytes {
            (ultimo, ultimos_bytes) = (Instant::now(), recebidos);
        } else if ultimo.elapsed() > SEM_REDE && quedas > 0 {
            return Err(Parada::Espera(Why::Rede));
        }
        if limite == 0 {
            quantas.medir(Instant::now(), recebidos, teto, !faltou_o_que_pedir && andando.len() >= quantas.alvo.min(teto));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Abre mais enquanto ajuda; não ajudou, fecha as que sobraram e sossega.
    #[test]
    fn conexoes_so_crescem_enquanto_a_velocidade_sobe() {
        let mut q = Quantas::nova(12);
        assert_eq!(q.alvo, INICIAL);
        let (mut t, mut total) = (Instant::now(), 0u64);
        // Cada conexão traz 10 MB/s, até a internet encher em 80.
        let mut passo = |q: &mut Quantas| {
            t += MEDE;
            total += (q.alvo as u64 * 10).min(80) * 2 * MB;
            q.medir(t, total, 12, true);
        };
        for _ in 0..6 { passo(&mut q); }
        assert_eq!(q.alvo, 8, "a nona e a décima não trouxeram nada");
        passo(&mut q);
        assert_eq!(q.alvo, 8, "e não fica abrindo e fechando");
        assert_eq!(Quantas::nova(2).alvo, 2, "nunca acima do que deixaram");
    }

    #[test]
    fn o_servidor_que_recusa_diz_quantas_aceita() {
        let mut q = Quantas::nova(8);
        q.recusada(Instant::now(), 3);
        assert_eq!(q.alvo, 3);
        q.recusada(Instant::now(), 0);
        assert_eq!(q.alvo, 1, "uma sempre fica");
    }

    #[test]
    fn o_pedaco_cabe_na_memoria_combinada() {
        for n in 1..=POR_ARQUIVO {
            for v in [0.0, 1e6, 1e7, 1e9] {
                let p = tamanho_do_pedaco(v, n);
                assert!((PEDACO_MIN..=PEDACO_MAX).contains(&p) && p * n as u64 <= JANELA, "{n} conexões: {p}");
            }
        }
    }
}
