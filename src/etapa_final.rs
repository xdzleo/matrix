//! A ÚLTIMA ETAPA DE UM REPACK DA FITGIRL, feita aqui em vez de pelo setup dele.
//!
//! O QUE É: alguns repacks saem das partes ainda incompletos. O instalador recomprime arquivos
//! (`work\fgpack.exe`), aplica correções (`X.x5` refaz `X`) e abre um pacote dentro do pacote
//! (`eng.fgpack`). Por isso o caminho direto os recusava, e eles iam pelo setup: uma parte por vez, e
//! esta etapa só depois de cada uma.
//!
//! COMO SE SABE QUE SAIU CERTO: o setup traz a soma MD5 de cada arquivo do jogo pronto (é a lista que o
//! QuickSFV dele confere). Aqui ela é obrigatória: todo arquivo é conferido, nada do repack sai antes, e
//! qualquer diferença desfaz tudo e entrega o repack inteiro ao setup, como sempre foi.
//!
//! SÓ O QUE SE CONHECE: o roteiro (`.bat` e a lista que ele roda) não é executado, é lido, e cada linha
//! tem de ser exatamente a conhecida. Uma diferente, e quem instala é o setup.
//!
//! JUNTO COM O DESEMPACOTAR: cada arquivo é terminado assim que a parte dele sai, nos núcleos que o
//! desempacotador deixa parados.

use crate::freearc::Indice;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Fica no destino do começo até tudo conferir: com ela ali, o jogo não está pronto.
pub const MARCA: &str = "vitrine.por-terminar";

pub fn por_terminar(destino: &Path) -> bool {
    destino.join(MARCA).is_file()
}

/// Apaga o jogo pela metade, e a marca por último: uma queda no meio disto ainda deixa dito que a pasta
/// é nossa, e a próxima vez acaba de limpar.
pub fn apagar_pela_metade(destino: &Path) {
    for _ in 0..40 {
        let mut resta = false;
        for e in std::fs::read_dir(destino).into_iter().flatten().flatten().filter(|e| e.file_name() != MARCA) {
            let pasta = e.file_type().is_ok_and(|t| t.is_dir());
            resta |= if pasta { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) }.is_err();
        }
        if !resta {
            let _ = std::fs::remove_dir_all(destino);
            return;
        }
        // Um processo que acabou de cair ainda segura arquivos por um instante.
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// Fica no lugar da outra enquanto o repack sai: o jogo já está inteiro e conferido, e uma queda aqui
/// não pode mandar instalar de novo a partir de metade das partes.
pub const CONFERIDO: &str = "vitrine.conferido";

pub fn conferido(destino: &Path) -> bool {
    destino.join(CONFERIDO).is_file()
}

/// O que há por fazer, tirado só dos índices das partes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plano {
    /// A parte que só traz a pasta `work`: sai primeiro, porque é ela que diz o resto.
    pub roteiro: Option<usize>,
    /// Os arquivos do jogo de cada parte, com `/`.
    partes: Vec<Vec<String>>,
    /// Arquivo que uma correção refaz → a parte em que a correção vem.
    correcoes: HashMap<String, usize>,
    /// O disco a mais que esta etapa pede no caminho.
    pub a_mais: u64,
}

/// Caminho de dentro do repack que só pode cair na pasta do jogo.
fn seguro(nome: &str) -> bool {
    !nome.contains(':') && Path::new(nome).components().all(|c| matches!(c, Component::Normal(_)))
}

/// `None`: esta etapa tem algo que não se conhece, e o setup é quem faz.
pub fn reconhecer(indices: &[Option<Indice>]) -> Option<Plano> {
    let mut plano = Plano::default();
    let mut donos: HashMap<String, usize> = HashMap::new();
    let mut correcoes = Vec::new();
    for (i, indice) in indices.iter().enumerate() {
        let arquivos = &indice.as_ref()?.arquivos;
        let e_roteiro = |n: &str| n.to_ascii_lowercase().starts_with("work/");
        if arquivos.iter().any(|(n, _)| e_roteiro(n)) {
            if plano.roteiro.replace(i).is_some() || !arquivos.iter().all(|(n, _)| e_roteiro(n) && seguro(n)) {
                return None;
            }
            plano.partes.push(Vec::new());
            continue;
        }
        let mut daqui = Vec::new();
        for (nome, tamanho) in arquivos {
            if !seguro(nome) || donos.insert(nome.to_lowercase(), i).is_some() {
                return None;
            }
            if nome.to_ascii_lowercase().ends_with(".x5") {
                correcoes.push((nome[..nome.len() - 3].to_string(), i));
                continue;
            }
            if e_pacote(nome) {
                plano.a_mais += tamanho;
            }
            daqui.push(nome.clone());
        }
        plano.partes.push(daqui);
    }
    for (alvo, parte) in correcoes {
        // A correção sem o arquivo dela, e o nome que a etapa usa no meio do caminho já ocupado.
        if !donos.contains_key(&alvo.to_lowercase()) || donos.contains_key(&format!("{}_", alvo.to_lowercase())) {
            return None;
        }
        plano.correcoes.insert(alvo.to_lowercase(), parte);
    }
    Some(plano)
}

fn e_pacote(nome: &str) -> bool {
    nome.to_ascii_lowercase().ends_with(".fgpack")
}

/// Uma linha da lista que o `.bat` roda: o arquivo, e o jeito de recomprimir.
fn linha_do_roteiro(linha: &str) -> Option<(&str, &str)> {
    let mut palavras = linha.strip_prefix(r#"cmd /c ""fitgirl2-path\work\fgpack.exe" "#)?.split(' ');
    let (jeito, nome) = (palavras.next()?, palavras.next()?);
    let simples = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
    let igual = format!(
        r#"cmd /c ""fitgirl2-path\work\fgpack.exe" {jeito} {nome} {nome}_&&del {nome}&&"fitgirl2-path\x5.exe" {nome}_ {nome}.x5 {nome}&&del {nome}_&&del {nome}.x5""#
    );
    (simples(jeito) && simples(nome) && linha == igual).then_some((nome, jeito))
}

/// Uma linha do `.bat`: a lista que ele roda, ou `Some(None)` se só limpa.
fn linha_do_bat(linha: &str) -> Option<Option<&str>> {
    let nome = |t: &str| !t.is_empty() && !t.contains(['\\', '/', '"', '%', '&', '|']);
    if let Some(t) = linha.strip_prefix(r#"del "fitgirl2-path\work\"#).and_then(|t| t.strip_suffix('"')) {
        return nome(t).then_some(None);
    }
    // O título e o endereço que a janela dele mostra não contam.
    let (antes, lista) = linha.strip_prefix(r#""fitgirl2-path\work\run.exe" "#)?.strip_suffix(r#"" 0"#)?.split_once(r#""fitgirl2-path\work\"#)?;
    (nome(lista) && !antes.contains(['&', '|', '>', '<'])).then_some(Some(lista))
}

/// O roteiro inteiro, da pasta em que ele saiu: onde está o `fgpack.exe`, e o jeito de cada arquivo.
fn ler_roteiro(pasta: &Path) -> Option<(PathBuf, HashMap<String, String>)> {
    let mut bats = Vec::new();
    let mut pilha = vec![pasta.to_path_buf()];
    while let Some(p) = pilha.pop() {
        for e in std::fs::read_dir(p).ok()?.flatten().map(|e| e.path()) {
            if e.is_dir() {
                pilha.push(e);
            } else if e.extension().is_some_and(|x| x.eq_ignore_ascii_case("bat")) {
                bats.push(e);
            }
        }
    }
    let onde = bats.first()?.parent()?.to_path_buf();
    let mut jeitos = HashMap::new();
    for bat in bats {
        if bat.parent() != Some(&onde) {
            return None;
        }
        for linha in std::fs::read_to_string(bat).ok()?.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
            let Some(lista) = linha_do_bat(linha)? else { continue };
            for linha in std::fs::read_to_string(onde.join(lista)).ok()?.lines().filter(|l| !l.is_empty()) {
                let (nome, jeito) = linha_do_roteiro(linha)?;
                if jeitos.insert(nome.to_lowercase(), jeito.to_string()).is_some() {
                    return None;
                }
            }
        }
    }
    let fgpack = onde.join("fgpack.exe");
    (fgpack.is_file() && !jeitos.is_empty()).then_some((fgpack, jeitos))
}

/// A soma de cada arquivo do jogo pronto: a lista do jogo e, à parte, as de cada idioma.
#[derive(Default)]
struct Somas {
    todas: HashMap<String, [u8; 16]>,
    /// Um grupo por lista: a do jogo tem de estar inteira; a de um idioma, inteira ou ausente.
    grupos: Vec<(bool, Vec<String>)>,
}

fn ler_somas(pasta: &Path) -> Option<Somas> {
    let mut somas = Somas::default();
    let mut listas = vec![(true, pasta.join("fitgirl.md5"))];
    listas.extend(
        std::fs::read_dir(pasta).ok()?.flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("addon"))).map(|p| (false, p)),
    );
    for (obrigatoria, lista) in listas {
        let mut nomes = Vec::new();
        for linha in std::fs::read_to_string(lista).ok()?.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(';')) {
            let (soma, nome) = (linha.get(..32)?, linha.get(32..)?);
            let nome = nome.trim_start().trim_start_matches('*').replace('\\', "/");
            let nome = nome.strip_prefix("../")?.to_lowercase();
            let mut bytes = [0u8; 16];
            for (i, b) in bytes.iter_mut().enumerate() {
                *b = u8::from_str_radix(soma.get(i * 2..i * 2 + 2)?, 16).ok()?;
            }
            if somas.todas.insert(nome.clone(), bytes).is_some_and(|antes| antes != bytes) {
                return None;
            }
            nomes.push(nome);
        }
        somas.grupos.push((obrigatoria, nomes));
    }
    (!somas.grupos[0].1.is_empty()).then_some(somas)
}

#[derive(Debug)]
struct Tarefa {
    alvo: String,
    tamanho: u64,
    /// Recomprimir antes, deste jeito.
    jeito: Option<String>,
    /// Há um `alvo.x5` a aplicar.
    corrigir: bool,
}

impl Tarefa {
    /// Os programas da etapa leem o arquivo inteiro e guardam o resultado; conferir não ocupa nada.
    fn memoria(&self) -> u64 {
        if self.corrigir { self.tamanho.saturating_mul(3) } else { 0 }
    }
}

#[derive(Default)]
struct Mesa {
    fila: Vec<Tarefa>,
    vivos: usize,
    memoria: u64,
    feitos: u64,
    /// O que está sendo feito agora: desde quando, e o tamanho.
    andando: Vec<(std::time::Instant, u64)>,
    conferidos: HashSet<String>,
    acabou: bool,
    erro: Option<String>,
}

struct Oficina {
    destino: PathBuf,
    x5: PathBuf,
    /// Onde está o `fgpack.exe`: só se sabe depois de o roteiro sair.
    fgpack: Mutex<PathBuf>,
    somas: Somas,
    teto: u64,
    mesa: Mutex<Mesa>,
    mudou: Condvar,
    parar: AtomicBool,
    preso: Preso,
}

impl Mesa {
    /// Os bytes prontos, com uma ESTIMATIVA dos que estão em curso: as ferramentas não contam o andamento, e
    /// a correção de um pacote grande deixava a barra parada em 99% por vários segundos. A estimativa anda
    /// cada vez mais devagar e nunca chega ao tamanho do arquivo: a barra não passa do que vai estar pronto.
    fn ate_agora(&self) -> f64 {
        const RITMO: f64 = 80e6;
        let em_curso = |(desde, tamanho): &(std::time::Instant, u64)| {
            let tamanho = *tamanho as f64;
            0.95 * tamanho * (1.0 - (-desde.elapsed().as_secs_f64() * RITMO / tamanho.max(1.0)).exp())
        };
        self.feitos as f64 + self.andando.iter().map(em_curso).sum::<f64>()
    }
}

/// A etapa andando, ao lado do desempacotador.
pub struct Obra {
    oficina: Arc<Oficina>,
    equipe: Vec<std::thread::JoinHandle<()>>,
    plano: Plano,
    tamanhos: HashMap<String, u64>,
    prontas: Vec<bool>,
    lancadas: HashSet<String>,
    jeitos: HashMap<String, String>,
    sabe: bool,
    trabalho: PathBuf,
    total: u64,
}

const TROCADO: &str = "um arquivo do jogo não bateu com a soma do repack";

impl Obra {
    /// `somas`: a pasta em que saiu o `fitgirl.md5`. `None`: falta o que é preciso, e o setup é quem faz.
    pub fn comecar(plano: Plano, indices: &[Option<Indice>], destino: &Path, ferramentas: &Path, somas: &Path, trabalho: &Path, livre: u64) -> Option<Self> {
        let x5 = ferramentas.join("x5.exe");
        if !plano.correcoes.is_empty() && !x5.is_file() {
            return None;
        }
        let tamanhos: HashMap<String, u64> =
            indices.iter().flatten().flat_map(|i| i.arquivos.iter().map(|(n, t)| (n.to_lowercase(), *t))).collect();
        let oficina = Arc::new(Oficina {
            destino: destino.to_path_buf(),
            x5,
            fgpack: Mutex::default(),
            somas: ler_somas(somas)?,
            teto: livre / 2,
            mesa: Mutex::default(),
            mudou: Condvar::new(),
            parar: AtomicBool::new(false),
            preso: Preso::novo()?,
        });
        // Três quartos dos núcleos: com todos, o áudio (que está saindo ao lado, num só) atrasava mais do
        // que esta etapa ganhava.
        let quantos = std::thread::available_parallelism().map_or(3, |n| (n.get() * 3 / 4).max(1));
        let equipe = (0..quantos)
            .filter_map(|n| {
                let oficina = oficina.clone();
                std::thread::Builder::new().name("vitrine-etapa-final".into()).spawn(move || oficina.trabalhar(n)).ok()
            })
            .collect();
        let total = plano.partes.iter().flatten().filter_map(|n| tamanhos.get(&n.to_lowercase())).sum();
        Some(Self {
            oficina,
            equipe,
            tamanhos,
            prontas: vec![false; plano.partes.len()],
            lancadas: HashSet::new(),
            jeitos: HashMap::new(),
            sabe: plano.roteiro.is_none(),
            trabalho: trabalho.to_path_buf(),
            total,
            plano,
        })
    }

    /// Quanto desta etapa já foi, de 0 a 1.
    pub fn fracao(&self) -> f64 {
        (self.oficina.mesa().ate_agora() / self.total.max(1) as f64).min(1.0)
    }

    pub fn erro(&self) -> Option<String> {
        self.oficina.mesa().erro.clone()
    }

    /// Uma parte saiu inteira: o que já tem tudo o que precisa entra na fila.
    pub fn parte_pronta(&mut self, i: usize) -> Result<(), String> {
        self.prontas[i] = true;
        if self.plano.roteiro == Some(i) {
            let pasta = self.trabalho.join("roteiro");
            std::fs::rename(self.oficina.destino.join("work"), &pasta).or_else(|_| mover(&self.oficina.destino.join("work"), &pasta))
                .map_err(|e| format!("não consegui guardar o roteiro da última etapa: {e}"))?;
            let (fgpack, jeitos) = ler_roteiro(&pasta).ok_or("não conheço o roteiro da última etapa deste repack")?;
            // Cada nome do roteiro é uma correção só, e uma só: ele não diz a pasta.
            let mut por_nome: HashMap<&str, Vec<&String>> = HashMap::new();
            for alvo in self.plano.correcoes.keys() {
                por_nome.entry(alvo.rsplit('/').next().unwrap_or(alvo)).or_default().push(alvo);
            }
            for (nome, jeito) in jeitos {
                match por_nome.get(nome.as_str()).map(Vec::as_slice) {
                    Some([alvo]) => self.jeitos.insert((*alvo).clone(), jeito),
                    _ => return Err("o roteiro da última etapa fala de um arquivo que não veio".into()),
                };
            }
            *self.oficina.fgpack.lock().unwrap_or_else(|e| e.into_inner()) = fgpack;
            self.sabe = true;
        }
        if !self.sabe {
            return Ok(());
        }
        let mut novas = Vec::new();
        for nomes in self.plano.partes.iter().zip(&self.prontas).filter(|(_, pronta)| **pronta).map(|(nomes, _)| nomes) {
            for nome in nomes {
                let chave = nome.to_lowercase();
                let correcao = self.plano.correcoes.get(&chave);
                if correcao.is_some_and(|p| !self.prontas[*p]) || self.lancadas.contains(&chave) {
                    continue;
                }
                novas.push(Tarefa {
                    alvo: nome.clone(),
                    tamanho: self.tamanhos.get(&chave).copied().unwrap_or(0),
                    jeito: self.jeitos.get(&chave).cloned(),
                    corrigir: correcao.is_some(),
                });
                self.lancadas.insert(chave);
            }
        }
        let mut mesa = self.oficina.mesa();
        mesa.fila.extend(novas);
        // A maior sai primeiro (é tirada do fim): por último, ela seguraria o jogo num núcleo só.
        mesa.fila.sort_by_key(|t| (t.corrigir, t.tamanho));
        drop(mesa);
        self.oficina.mudou.notify_all();
        Ok(())
    }

    /// Espera o resto e diz se o jogo está inteiro. `None` se mandaram parar.
    pub fn terminar(&mut self, parar: &AtomicBool, andou: impl Fn(f64)) -> Option<Result<(), String>> {
        loop {
            if parar.load(Ordering::Acquire) {
                return None;
            }
            let mesa = self.oficina.mesa();
            if let Some(erro) = &mesa.erro {
                return Some(Err(erro.clone()));
            }
            if mesa.fila.is_empty() && mesa.vivos == 0 {
                return Some(self.oficina.somas.completas(&mesa.conferidos));
            }
            let feitos = mesa.ate_agora();
            let _ = self.oficina.mudou.wait_timeout(mesa, std::time::Duration::from_millis(250));
            andou((feitos / self.total.max(1) as f64).min(1.0));
        }
    }
}

impl Drop for Obra {
    fn drop(&mut self) {
        self.oficina.parar.store(true, Ordering::Release);
        self.oficina.mesa().acabou = true;
        self.oficina.preso.encerrar();
        self.oficina.mudou.notify_all();
        for um in self.equipe.drain(..) {
            let _ = um.join();
        }
    }
}

impl Somas {
    fn completas(&self, conferidos: &HashSet<String>) -> Result<(), String> {
        for (obrigatoria, nomes) in &self.grupos {
            let tem = nomes.iter().filter(|n| conferidos.contains(*n)).count();
            if tem != nomes.len() && (*obrigatoria || tem > 0) {
                return Err(format!("o repack não trouxe {} dos arquivos do jogo", nomes.len() - tem));
            }
        }
        Ok(())
    }
}

impl Oficina {
    fn mesa(&self) -> MutexGuard<'_, Mesa> {
        self.mesa.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn trabalhar(&self, n: usize) {
        while let Some(tarefa) = self.pegar(n) {
            let agora = (std::time::Instant::now(), tarefa.tamanho);
            self.mesa().andando.push(agora);
            let feito = self.fazer(&tarefa);
            let mut mesa = self.mesa();
            if let Some(i) = mesa.andando.iter().position(|a| *a == agora) {
                mesa.andando.swap_remove(i);
            }
            mesa.vivos -= 1;
            mesa.memoria -= tarefa.memoria();
            mesa.feitos += tarefa.tamanho;
            match feito {
                Ok(nomes) => mesa.conferidos.extend(nomes),
                Err(erro) => {
                    mesa.erro.get_or_insert(erro);
                    mesa.fila.clear();
                }
            }
            drop(mesa);
            self.mudou.notify_all();
        }
    }

    /// A próxima que cabe na memória. Com um jogo à vista, uma de cada vez.
    fn pegar(&self, n: usize) -> Option<Tarefa> {
        let mut mesa = self.mesa();
        loop {
            if mesa.acabou {
                return None;
            }
            if n == 0 || !crate::prioridade::jogo_a_vista() {
                let cabe = mesa.fila.iter().rposition(|t| mesa.vivos == 0 || mesa.memoria + t.memoria() <= self.teto);
                if let Some(i) = cabe {
                    let tarefa = mesa.fila.remove(i);
                    mesa.vivos += 1;
                    mesa.memoria += tarefa.memoria();
                    return Some(tarefa);
                }
            }
            mesa = self.mudou.wait_timeout(mesa, std::time::Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Termina um arquivo e confere; devolve o que ficou conferido (o pacote vira vários).
    fn fazer(&self, t: &Tarefa) -> Result<Vec<String>, String> {
        let alvo = self.destino.join(&t.alvo);
        let ao_lado = |sufixo: &str| {
            let mut nome = alvo.clone().into_os_string();
            nome.push(sufixo);
            PathBuf::from(nome)
        };
        let disco = |e: std::io::Error| format!("{}: {e}", t.alvo);
        if t.corrigir {
            let (meio, correcao) = (ao_lado("_"), ao_lado(".x5"));
            if let Some(jeito) = &t.jeito {
                let fgpack = self.fgpack.lock().unwrap_or_else(|e| e.into_inner()).clone();
                self.rodar(&fgpack, &[jeito.as_ref(), alvo.as_os_str(), meio.as_os_str()])?;
                std::fs::remove_file(&alvo).map_err(disco)?;
            } else {
                std::fs::rename(&alvo, &meio).map_err(disco)?;
            }
            self.rodar(&self.x5, &[meio.as_os_str(), correcao.as_os_str(), alvo.as_os_str()])?;
            std::fs::remove_file(&meio).map_err(disco)?;
            std::fs::remove_file(&correcao).map_err(disco)?;
        }
        if e_pacote(&t.alvo) {
            return self.abrir_pacote(&alvo);
        }
        self.conferir(&t.alvo, &soma(&alvo, &self.parar).map_err(disco)?)
    }

    fn conferir(&self, nome: &str, soma: &[u8; 16]) -> Result<Vec<String>, String> {
        let chave = nome.to_lowercase();
        if self.somas.todas.get(&chave) == Some(soma) { Ok(vec![chave]) } else { Err(format!("{TROCADO}: {nome}")) }
    }

    /// O pacote dentro do pacote: um FreeArc sem compressão nenhuma, porque quem comprimia era a parte.
    fn abrir_pacote(&self, pacote: &Path) -> Result<Vec<String>, String> {
        let nao = || "o pacote de dentro do repack não é do jeito que conheço".to_string();
        let indice = crate::freearc::ler(pacote).ok_or_else(nao)?;
        if !indice.blocos.iter().all(|b| b.metodo == "storing" && b.guardado == b.aberto) || !indice.arquivos.iter().all(|(n, _)| seguro(n)) {
            return Err(nao());
        }
        let mut entrada = std::fs::File::open(pacote).map_err(|e| e.to_string())?;
        let mut nomes = Vec::new();
        let mut arquivos = indice.arquivos.iter();
        for bloco in &indice.blocos {
            std::io::Seek::seek(&mut entrada, std::io::SeekFrom::Start(bloco.onde)).map_err(|e| e.to_string())?;
            for (nome, tamanho) in arquivos.by_ref().take(bloco.arquivos) {
                let destino = self.destino.join(nome);
                if let Some(pasta) = destino.parent() {
                    std::fs::create_dir_all(pasta).map_err(|e| e.to_string())?;
                }
                let mut saida = std::fs::OpenOptions::new().write(true).create_new(true).open(&destino).map_err(|e| format!("{nome}: {e}"))?;
                let soma = copiar(&mut (&mut entrada).take(*tamanho), Some(&mut saida), &self.parar).map_err(|e| format!("{nome}: {e}"))?;
                saida.sync_data().map_err(|e| format!("{nome}: {e}"))?;
                nomes.extend(self.conferir(nome, &soma)?);
            }
        }
        drop(entrada);
        std::fs::remove_file(pacote).map_err(|e| e.to_string())?;
        Ok(nomes)
    }

    fn rodar(&self, programa: &Path, args: &[&std::ffi::OsStr]) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        const SEM_JANELA: u32 = 0x0800_0000;
        const ABAIXO: u32 = 0x4000;
        const OCIOSO: u32 = 0x40;
        let nome = programa.file_name().unwrap_or_default().to_string_lossy();
        let prioridade = if crate::prioridade::jogo_a_vista() { OCIOSO } else { ABAIXO };
        let nada = std::process::Stdio::null;
        let mut filho = std::process::Command::new(programa).args(args).creation_flags(SEM_JANELA | prioridade)
            .stdin(nada()).stdout(nada()).stderr(nada()).spawn().map_err(|e| format!("{nome} não abriu: {e}"))?;
        // Preso, ele morre junto com o Matrix; e quem manda parar não espera ele acabar.
        self.preso.prender(&filho);
        if self.parar.load(Ordering::Acquire) {
            let _ = filho.kill();
        }
        match filho.wait() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("{nome} falhou ({})", s.code().unwrap_or(-1))),
            Err(e) => Err(format!("{nome}: {e}")),
        }
    }
}

/// Copia (ou só lê) somando.
fn copiar(de: &mut impl Read, mut para: Option<&mut std::fs::File>, parar: &AtomicBool) -> std::io::Result<[u8; 16]> {
    use md5::Digest;
    let mut conta = md5::Md5::new();
    let mut bloco = vec![0u8; 1 << 20];
    loop {
        if parar.load(Ordering::Acquire) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let n = de.read(&mut bloco)?;
        if n == 0 {
            return Ok(conta.finalize().into());
        }
        conta.update(&bloco[..n]);
        if let Some(para) = para.as_mut() {
            para.write_all(&bloco[..n])?;
        }
    }
}

/// A soma do arquivo, já com ele no disco de verdade: depois daqui o repack pode sair.
fn soma(caminho: &Path, parar: &AtomicBool) -> std::io::Result<[u8; 16]> {
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(caminho)?;
    let conta = copiar(&mut f, None, parar)?;
    f.sync_data()?;
    Ok(conta)
}

/// A pasta de trabalho pode estar em outro disco: aí não é só trocar o nome.
fn mover(de: &Path, para: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(para)?;
    for e in std::fs::read_dir(de)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            mover(&e.path(), &para.join(e.file_name()))?;
        } else {
            std::fs::copy(e.path(), para.join(e.file_name()))?;
        }
    }
    std::fs::remove_dir_all(de)
}

/// Um objeto de tarefa do Windows: o que entra nele acaba junto com o Matrix.
struct Preso(windows::Win32::Foundation::HANDLE);
unsafe impl Send for Preso {}
unsafe impl Sync for Preso {}

impl Preso {
    fn novo() -> Option<Self> {
        use windows::Win32::System::JobObjects::*;
        unsafe {
            let preso = Self(CreateJobObjectW(None, None).ok()?);
            let mut limites = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limites.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(preso.0, JobObjectExtendedLimitInformation, &limites as *const _ as _, std::mem::size_of_val(&limites) as u32).ok()?;
            Some(preso)
        }
    }
    fn prender(&self, filho: &std::process::Child) {
        use std::os::windows::io::AsRawHandle;
        unsafe {
            let _ = windows::Win32::System::JobObjects::AssignProcessToJobObject(self.0, windows::Win32::Foundation::HANDLE(filho.as_raw_handle()));
        }
    }
    fn encerrar(&self) {
        unsafe {
            let _ = windows::Win32::System::JobObjects::TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for Preso {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pasta_de_teste(nome: &str) -> PathBuf {
        let pasta = std::env::temp_dir().join(format!("vitrine-etapa-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pasta);
        std::fs::create_dir_all(&pasta).unwrap();
        pasta
    }

    fn indice(arquivos: &[(&str, u64)]) -> Option<Indice> {
        Some(Indice { arquivos: arquivos.iter().map(|(n, t)| (n.to_string(), *t)).collect(), ..Default::default() })
    }

    const LINHA: &str = r#"cmd /c ""fitgirl2-path\work\fgpack.exe" c10 som som_&&del som&&"fitgirl2-path\x5.exe" som_ som.x5 som&&del som_&&del som.x5""#;

    /// A estimativa do que está em curso faz a barra andar, sem passar do que vai estar pronto.
    #[test]
    fn a_barra_anda_sem_se_adiantar() {
        let ha = |s: f64| std::time::Instant::now() - std::time::Duration::from_secs_f64(s);
        let mesa = |s: f64| Mesa { feitos: 1_000, andando: vec![(ha(s), 600_000_000)], ..Default::default() }.ate_agora();
        let pontos = [0.0, 1.0, 5.0, 30.0, 600.0].map(mesa);
        assert!(pontos.windows(2).all(|p| p[1] > p[0]), "{pontos:?}");
        assert!(pontos[4] < 600_001_000.0, "{pontos:?}");
    }

    /// Um arquivo preso não deixa a marca sair antes dele; solto, a pasta sai inteira.
    #[test]
    fn a_marca_e_a_ultima_a_sair() {
        use std::os::windows::fs::OpenOptionsExt;
        let pasta = pasta_de_teste("marca");
        for n in [MARCA, "zz.dat"] { std::fs::write(pasta.join(n), b"1").unwrap(); }
        std::fs::create_dir_all(pasta.join("Dados")).unwrap();
        let preso = std::fs::OpenOptions::new().read(true).share_mode(1).open(pasta.join("zz.dat")).unwrap();
        let p = pasta.clone();
        let apagando = std::thread::spawn(move || apagar_pela_metade(&p));
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(por_terminar(&pasta) && !pasta.join("Dados").exists());
        drop(preso);
        apagando.join().unwrap();
        assert!(!pasta.exists());
    }

    #[test]
    fn so_a_linha_conhecida_vale() {
        assert_eq!(linha_do_roteiro(LINHA), Some(("som", "c10")));
        for outra in [
            LINHA.replace("&&del som.x5", "&&del C:\\*"),
            LINHA.replace("fgpack.exe", "outro.exe"),
            LINHA.replace(" som ", " so&m "),
            LINHA.replace("som", "..\\som"),
            format!("{LINHA}&&notepad"),
            "del /q *".into(),
        ] {
            assert_eq!(linha_do_roteiro(&outra), None, "{outra}");
        }
        assert_eq!(linha_do_bat(r#""fitgirl2-path\work\run.exe" " " http://exemplo "fitgirl2-path\work\lista01.txt" 0"#), Some(Some("lista01.txt")));
        assert_eq!(linha_do_bat(r#"del "fitgirl2-path\work\lista01.txt""#), Some(None));
        for outra in [r#"del "C:\jogo""#, r#""fitgirl2-path\work\run.exe" " " x & y "fitgirl2-path\work\l.txt" 0"#, "start x", r#"del "fitgirl2-path\work\..\x""#] {
            assert_eq!(linha_do_bat(outra), None, "{outra}");
        }
    }

    #[test]
    fn o_plano_sai_dos_indices_ou_nao_sai() {
        let bom = [
            indice(&[("Dados/som", 100), ("Dados/som.x5", 5), ("jogo.exe", 9)]),
            indice(&[("work/work/build01.bat", 1), ("work/work/fgpack.exe", 1)]),
            indice(&[("eng.fgpack", 70), ("eng.fgpack.x5", 3)]),
        ];
        let plano = reconhecer(&bom).unwrap();
        assert_eq!((plano.roteiro, plano.a_mais), (Some(1), 70));
        assert_eq!(plano.partes, [vec!["Dados/som".to_string(), "jogo.exe".into()], vec![], vec!["eng.fgpack".into()]]);
        assert_eq!(plano.correcoes, HashMap::from([("dados/som".to_string(), 0), ("eng.fgpack".into(), 2)]));
        for (porque, ruim) in [
            ("índice que não abriu", vec![None]),
            ("correção sem o arquivo", vec![indice(&[("som.x5", 1)])]),
            ("o mesmo arquivo em duas partes", vec![indice(&[("a", 1)]), indice(&[("A", 1)])]),
            ("dois roteiros", vec![indice(&[("work/a.bat", 1)]), indice(&[("work/b.bat", 1)])]),
            ("roteiro misturado com o jogo", vec![indice(&[("work/a.bat", 1), ("jogo.exe", 1)])]),
            ("nome do meio do caminho ocupado", vec![indice(&[("a", 1), ("a.x5", 1), ("a_", 1)])]),
            ("caminho que sai da pasta", vec![indice(&[("../a", 1)])]),
            ("caminho absoluto", vec![indice(&[("C:/a", 1)])]),
        ] {
            assert_eq!(reconhecer(&ruim), None, "{porque}");
        }
    }

    #[test]
    fn o_roteiro_e_lido_e_nao_rodado() {
        let pasta = pasta_de_teste("roteiro");
        let onde = pasta.join("work");
        std::fs::create_dir_all(&onde).unwrap();
        std::fs::write(onde.join("fgpack.exe"), b"MZ").unwrap();
        std::fs::write(onde.join("build01.bat"), "\"fitgirl2-path\\work\\run.exe\" \" \" x \"fitgirl2-path\\work\\l.txt\" 0\r\ndel \"fitgirl2-path\\work\\l.txt\"").unwrap();
        std::fs::write(onde.join("l.txt"), format!("{LINHA}\r\n{}\r\n", LINHA.replace("som", "Voz").replace("c10", "c9"))).unwrap();
        let (fgpack, jeitos) = ler_roteiro(&pasta).unwrap();
        assert_eq!(fgpack, onde.join("fgpack.exe"));
        assert_eq!(jeitos, HashMap::from([("som".to_string(), "c10".to_string()), ("voz".into(), "c9".into())]));
        std::fs::write(onde.join("l.txt"), format!("{LINHA}\r\nformat c:\r\n")).unwrap();
        assert!(ler_roteiro(&pasta).is_none(), "uma linha estranha recusa o roteiro inteiro");
        let _ = std::fs::remove_dir_all(pasta);
    }

    fn md5_de(b: &[u8]) -> String {
        use md5::Digest;
        md5::Md5::digest(b).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Um jogo de mentira já desempacotado em `jogo`, com a lista de somas em `somas`.
    fn montar(nome: &str, arquivos: &[(&str, &[u8])], somas: &[(&str, &[u8])], idioma: &[(&str, &[u8])]) -> (PathBuf, Vec<Option<Indice>>) {
        let raiz = pasta_de_teste(nome);
        let lista = |l: &[(&str, &[u8])]| l.iter().map(|(n, b)| format!("{} *..\\{}\r\n", md5_de(b), n.replace('/', "\\"))).collect::<String>();
        for p in ["jogo", "ferramentas", "somas", "trabalho"] { std::fs::create_dir_all(raiz.join(p)).unwrap(); }
        for (n, b) in arquivos {
            let p = raiz.join("jogo").join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        }
        std::fs::write(raiz.join("somas/fitgirl.md5"), lista(somas)).unwrap();
        std::fs::write(raiz.join("somas/eng.addon"), lista(idioma)).unwrap();
        let tamanhos: Vec<(&str, u64)> = arquivos.iter().map(|(n, b)| (*n, b.len() as u64)).collect();
        (raiz, vec![indice(&tamanhos)])
    }

    fn rodar(raiz: &Path, indices: &[Option<Indice>]) -> Result<(), String> {
        let plano = reconhecer(indices).unwrap();
        let p = |n: &str| raiz.join(n);
        let mut obra = Obra::comecar(plano, indices, &p("jogo"), &p("ferramentas"), &p("somas"), &p("trabalho"), 1 << 30).unwrap();
        obra.parte_pronta(0)?;
        obra.terminar(&AtomicBool::new(false), |_| {}).unwrap()
    }

    #[test]
    fn o_pacote_de_dentro_abre_e_tudo_confere() {
        let pacote = crate::freearc::testes::guardado("Dados\\voz", &[("ola", b"bom dia"), ("tchau", b"ate mais")]);
        let voz: [(&str, &[u8]); 2] = [("Dados/voz/ola", b"bom dia"), ("Dados/voz/tchau", b"ate mais")];
        let (raiz, indices) = montar("pacote", &[("Jogo.exe", b"MZ"), ("eng.fgpack", &pacote)], &[("Jogo.exe", b"MZ")], &voz);
        assert_eq!(rodar(&raiz, &indices), Ok(()));
        assert_eq!(std::fs::read(raiz.join("jogo/Dados/voz/tchau")).unwrap(), b"ate mais");
        assert!(!raiz.join("jogo/eng.fgpack").exists(), "o pacote aberto sai");
        let _ = std::fs::remove_dir_all(raiz);
    }

    #[test]
    fn qualquer_diferenca_recusa_o_jogo() {
        let jogo: [(&str, &[u8]); 1] = [("jogo.exe", b"MZ")];
        // Um byte trocado; um arquivo que ninguém trouxe; um a mais, que a lista não conhece; um idioma pela metade.
        let casos: [(&str, &[(&str, &[u8])], &[(&str, &[u8])], &[(&str, &[u8])]); 4] = [
            ("trocado", &jogo, &[("jogo.exe", b"MX")], &[]),
            ("faltando", &jogo, &[("jogo.exe", b"MZ"), ("dados", b"1")], &[]),
            ("a-mais", &[("jogo.exe", b"MZ"), ("dados", b"1")], &jogo, &[]),
            ("idioma", &[("jogo.exe", b"MZ"), ("a", b"1")], &jogo, &[("a", b"1"), ("b", b"2")]),
        ];
        for (nome, arquivos, somas, idioma) in casos {
            let (raiz, indices) = montar(nome, arquivos, somas, idioma);
            assert!(rodar(&raiz, &indices).is_err(), "{nome}");
            let _ = std::fs::remove_dir_all(raiz);
        }
        // E o idioma que não foi baixado não falta.
        let (raiz, indices) = montar("sem-idioma", &jogo, &jogo, &[("a", b"1")]);
        assert_eq!(rodar(&raiz, &indices), Ok(()));
        let _ = std::fs::remove_dir_all(raiz);
    }

    /// A ferramenta que falha (aqui, o `where.exe` no lugar dela) recusa; mandar parar também sai na hora.
    #[test]
    fn ferramenta_que_falha_e_parada() {
        let (raiz, indices) = montar("falha", &[("som", b"velho"), ("som.x5", b"HDIFF13")], &[("som", b"novo")], &[]);
        let sistema = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        std::fs::copy(sistema.join("System32/where.exe"), raiz.join("ferramentas/x5.exe")).unwrap();
        let erro = rodar(&raiz, &indices).unwrap_err();
        assert!(erro.contains("x5.exe falhou"), "{erro}");
        let plano = reconhecer(&indices).unwrap();
        let p = |n: &str| raiz.join(n);
        let mut obra = Obra::comecar(plano, &indices, &p("jogo"), &p("ferramentas"), &p("somas"), &p("trabalho"), 1 << 30).unwrap();
        assert!(obra.terminar(&AtomicBool::new(true), |_| {}).is_none());
        drop(obra);
        // Sem a lista de somas não há como saber se saiu certo: nem começa.
        std::fs::remove_file(raiz.join("somas/fitgirl.md5")).unwrap();
        assert!(Obra::comecar(reconhecer(&indices).unwrap(), &indices, &p("jogo"), &p("ferramentas"), &p("somas"), &p("trabalho"), 1 << 30).is_none());
        let _ = std::fs::remove_dir_all(raiz);
    }
}
