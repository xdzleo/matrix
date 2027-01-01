//! O CATÁLOGO MONTADO, GUARDADO EM DISCO. Montá-lo custa segundos de processador: limpar o nome de
//! meio milhão de downloads e casar cada um com a Steam e o LaunchBox. O resultado só depende de
//! alguns arquivos e das regras deste programa; enquanto nada disso muda, abrir o Matrix é ler um
//! arquivo só.
//!
//! O ARQUIVO NUNCA É A VERDADE. Ele leva a marca de tudo de que foi feito (ver `marca`) e uma conta
//! de cada pedaço. Marca diferente, arquivo cortado, um byte trocado, outra versão: `ler` devolve
//! nada, e o catálogo é montado das fontes, como sempre foi.
use crate::mapa_junto::{conta, por_tamanho, por_texto, tirar_tamanho, tirar_texto};
use crate::sources::{Catalogue, Entry};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Mudou o jeito de escrever o arquivo: some um.
const FORMATO: u32 = 1;
/// Mudou uma regra de nome, de agrupar ou de capa de um jeito que o catálogo de antes não pode nem aparecer
/// por uns segundos: some um. Esquecer não estraga nada, porque a marca também leva a data e o tamanho do
/// próprio programa, e o de antes é trocado pelo novo assim que este fica pronto (ver `ler_de_antes`).
const REGRAS: u32 = 1;
/// A conta do código que escreve e lê o arquivo. Mudou uma letra dele, e o que outra versão escreveu não é lido.
const ESCRITA: u64 = espalhar(include_bytes!("mapa_junto.rs"), espalhar(include_bytes!("opcoes.rs"), espalhar(include_bytes!("catalogo_guardado.rs"), 0xcbf2_9ce4_8422_2325)));
const fn espalhar(b: &[u8], mut h: u64) -> u64 {
    let mut i = 0;
    while i < b.len() {
        h = (h ^ b[i] as u64).wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    h
}
const COMECO: &[u8; 8] = b"MTXCATAL";
/// Jogos por pedaço: a leitura nunca tem mais do que isto em dobro na memória.
const POR_PEDACO: usize = 4096;
/// Com menos do que isto livre no disco, o arquivo não é escrito: o espaço é da pessoa.
const LIVRE: u64 = 1 << 30;

/// O que cada fonte deu, para a lista das Configurações. Hora e problema vêm do estado, à parte.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fonte {
    pub url: String,
    pub name: String,
    pub titles: usize,
    pub cached: bool,
}

pub fn caminho(raiz: &Path) -> PathBuf { raiz.join("catalogo-pronto.bin") }

/* ---------------- a marca ---------------- */

/// De que o catálogo é feito, e os arquivos abertos enquanto ele é montado.
pub struct Marca {
    pub texto: String,
    /// Aberto aqui, ninguém o tranca: a montagem lê todos, e não um catálogo sem a fonte que o
    /// antivírus segurava naquela hora.
    _abertos: Vec<File>,
}

/// O programa que monta: outra versão, ou outro executável, são outras regras.
pub fn programa() -> Option<String> {
    let m = std::env::current_exe().ok()?.metadata().ok()?;
    Some(format!("{FORMATO} {REGRAS} {ESCRITA:016x} {} {} {}", env!("CARGO_PKG_VERSION"), m.len(), quando(&m)?))
}

/// As duas marcas só diferem na versão do programa: mesmas fontes, mesma Steam, mesmas capas, e escrito
/// do jeito que este programa lê.
fn so_o_programa_mudou(antes: &str, agora: &str) -> bool {
    let partes = |m: &str| {
        let (programa, resto) = m.split_once('\n')?;
        let mut p = programa.split(' ');
        // "programa", o formato, as regras e a escrita.
        let fixas: [String; 4] = [p.next()?.into(), p.next()?.into(), p.next()?.into(), p.next()?.into()];
        (p.count() == 3).then(|| (fixas, resto.to_string()))
    };
    partes(antes).is_some_and(|a| a.0[0] == "programa" && Some(a) == partes(agora))
}

fn quando(m: &std::fs::Metadata) -> Option<u128> { Some(m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos()) }

/// Tamanho e data de um arquivo. Ausente também é resposta; o que existe e não abre, não.
fn retrato(arquivo: &Path, abertos: &mut Vec<File>) -> Option<String> {
    let f = match File::open(arquivo) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some("nada".into()),
        Err(_) => return None,
    };
    let m = f.metadata().ok()?;
    let r = format!("{} {}", m.len(), quando(&m)?);
    abertos.push(f);
    Some(r)
}

/// De que o índice de nomes da Steam é feito: a lista dela e o que a busca da loja já achou. Das
/// buscas vale o conteúdo: cada "não achei" regrava o arquivo e não muda jogo nenhum.
pub fn da_steam(raiz: &Path) -> Option<String> {
    let mut abertos = Vec::new();
    let lista = retrato(&crate::steam::Index::cache_path(raiz), &mut abertos).filter(|r| r != "nada")?;
    let buscas = retrato(&crate::sources::caminho_das_buscas(raiz), &mut abertos)?;
    let mut achados = Vec::new();
    if buscas != "nada" {
        for (titulo, id, nome) in crate::sources::buscas_achadas(raiz) {
            por_texto(&mut achados, &titulo);
            achados.extend_from_slice(&id.to_le_bytes());
            por_texto(&mut achados, &nome);
        }
    }
    Some(format!("{lista} {} {:016x}", achados.len(), conta(&achados)))
}

/// Tudo de que o catálogo depende, em texto. `steam` é o `da_steam` do índice que o monta.
pub fn marca(c: &Catalogue, programa: &str, steam: &str) -> Option<Marca> {
    use crate::launchbox as lb;
    let (mut abertos, raiz) = (Vec::new(), c.root());
    let mut texto = format!("programa {programa}\nsteam {steam}\n");
    for (nome, arquivo) in [("capas", lb::index_path(raiz)), ("consoles", lb::consoles_path(raiz)), ("switch2", lb::switch2_path(raiz)), ("nintendo", raiz.join("capas-switch2.json"))] {
        texto += &format!("{nome} {}\n", retrato(&arquivo, &mut abertos)?);
    }
    for url in c.urls() { texto += &format!("fonte {} {url}\n", retrato(&c.cache_path(&url), &mut abertos)?); }
    Some(Marca { texto, _abertos: abertos })
}

/// A marca do que está no disco agora.
pub fn de_agora(c: &Catalogue) -> Option<String> { Some(marca(c, &programa()?, &da_steam(c.root())?)?.texto) }

/* ---------------- os pedaços ---------------- */

/// Cada pedaço vai com o tamanho e com a conta dele e de todos os de antes: trocado, cortado ou de
/// outro arquivo, a conta não fecha.
pub(crate) struct Escrita<W: Write> { pub em: W, pub soma: u64 }

fn somar(soma: u64, b: &[u8]) -> u64 { conta(&[soma.to_le_bytes(), conta(b).to_le_bytes()].concat()) }

impl<W: Write> Escrita<W> {
    pub fn pedaco(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.soma = somar(self.soma, b);
        self.em.write_all(&(b.len() as u64).to_le_bytes())?;
        self.em.write_all(b)?;
        self.em.write_all(&self.soma.to_le_bytes())
    }
}

pub(crate) struct Leitura<R: Read> { pub de: R, pub soma: u64, pub resta: u64 }

impl<R: Read> Leitura<R> {
    fn oito(&mut self) -> Option<u64> {
        let mut b = [0; 8];
        self.resta = self.resta.checked_sub(8)?;
        self.de.read_exact(&mut b).ok()?;
        Some(u64::from_le_bytes(b))
    }
    pub fn pedaco(&mut self) -> Option<Vec<u8>> {
        let n = self.oito()?;
        // O tamanho estragado não pede memória que o arquivo não tem.
        self.resta = self.resta.checked_sub(n)?;
        let mut b = Vec::with_capacity(n as usize);
        (&mut self.de).take(n).read_to_end(&mut b).ok()?;
        self.soma = somar(self.soma, &b);
        (b.len() as u64 == n && self.oito()? == self.soma).then_some(b)
    }
}

pub fn escrever(em: impl Write, marca: &str, fontes: &[Fonte], titulos: &[Entry]) -> std::io::Result<()> {
    let opcoes: Vec<_> = titulos.iter().map(|e| &e.options).collect();
    let Some(opcoes) = crate::opcoes::Pedacos::de(&opcoes) else { return Err(std::io::ErrorKind::InvalidData.into()) };
    let mut e = Escrita { em, soma: 0 };
    e.em.write_all(COMECO)?;
    e.pedaco(marca.as_bytes())?;
    let mut b = Vec::new();
    por_tamanho(&mut b, fontes.len());
    for Fonte { url, name, titles, cached } in fontes {
        por_texto(&mut b, url);
        por_texto(&mut b, name);
        por_tamanho(&mut b, *titles);
        b.push(*cached as u8);
    }
    por_tamanho(&mut b, titulos.len());
    por_tamanho(&mut b, opcoes.blocos().len());
    e.pedaco(&b)?;
    for parte in titulos.chunks(POR_PEDACO) {
        b.clear();
        // Sem `..`: um campo novo no cartão não compila enquanto não for guardado aqui.
        for Entry { title, cover_url, options: _, appid, platform, juntado } in parte {
            por_texto(&mut b, title);
            por_texto(&mut b, cover_url);
            por_texto(&mut b, platform);
            b.extend_from_slice(&appid.to_le_bytes());
            b.push(*juntado as u8);
        }
        e.pedaco(&b)?;
    }
    for t in opcoes.tabelas() { e.pedaco(&t)?; }
    for bloco in opcoes.blocos() { e.pedaco(bloco)?; }
    e.em.flush()
}

fn decifrar(l: &mut Leitura<impl Read>) -> Option<(Vec<Fonte>, Vec<Entry>)> {
    let b = l.pedaco()?;
    let mut em = 0;
    let fontes = (0..tirar_tamanho(&b, &mut em)).map(|_| {
        let [url, name] = std::array::from_fn(|_| tirar_texto(&b, &mut em).to_string());
        let titles = tirar_tamanho(&b, &mut em);
        em += 1;
        Some(Fonte { url, name, titles, cached: *b.get(em - 1)? == 1 })
    }).collect::<Option<Vec<_>>>()?;
    let (quantos, blocos) = (tirar_tamanho(&b, &mut em), tirar_tamanho(&b, &mut em));
    let mut titulos: Vec<Entry> = Vec::new();
    while titulos.len() < quantos {
        let b = l.pedaco()?;
        let mut em = 0;
        titulos.reserve_exact(if titulos.is_empty() { quantos.min(1 << 24) } else { 0 });
        for _ in 0..POR_PEDACO.min(quantos - titulos.len()) {
            let [title, cover_url, platform] = std::array::from_fn(|_| tirar_texto(&b, &mut em).to_string());
            let fim = b.get(em..em + 5)?;
            em += 5;
            titulos.push(Entry { title, cover_url, platform, appid: u32::from_le_bytes(fim[..4].try_into().ok()?), juntado: fim[4] == 1, options: Default::default() });
        }
        if em != b.len() { return None; }
    }
    let tabelas = [l.pedaco()?, l.pedaco()?, l.pedaco()?];
    let blocos = (0..blocos).map(|_| l.pedaco()).collect::<Option<Vec<_>>>()?;
    // Nada depois do fim.
    if l.resta != 0 { return None; }
    for (e, o) in titulos.iter_mut().zip(crate::opcoes::Pedacos::voltar(quantos, &tabelas, blocos)?) { e.options = o; }
    Some((fontes, titulos))
}

/// Abre o arquivo e confere a marca, sem ler o resto.
fn abrir(raiz: &Path, marca: &str) -> Option<Leitura<BufReader<File>>> {
    let f = File::open(caminho(raiz)).ok()?;
    let resta = f.metadata().ok()?.len().checked_sub(8)?;
    let mut l = Leitura { de: BufReader::with_capacity(1 << 16, f), soma: 0, resta };
    let mut comeco = [0; 8];
    l.de.read_exact(&mut comeco).ok()?;
    (comeco == *COMECO && l.pedaco()? == marca.as_bytes()).then_some(l)
}

/// O CATÁLOGO DE ANTES DA ATUALIZAÇÃO, com a marca dele. Montado pelas regras da versão anterior, serve para a tela
/// não ficar vazia enquanto o novo é montado: quem chama compara a marca e monta (ver `LoadCached`).
pub fn ler_de_antes(raiz: &Path, agora: &str) -> Option<(String, Vec<Fonte>, Vec<Entry>)> {
    let f = File::open(caminho(raiz)).ok()?;
    let resta = f.metadata().ok()?.len().checked_sub(8)?;
    let mut l = Leitura { de: BufReader::with_capacity(1 << 16, f), soma: 0, resta };
    let mut comeco = [0; 8];
    l.de.read_exact(&mut comeco).ok()?;
    if comeco != *COMECO { return None; }
    let marca = String::from_utf8(l.pedaco()?).ok().filter(|m| so_o_programa_mudou(m, agora))?;
    let (fontes, titulos) = decifrar(&mut l)?;
    Some((marca, fontes, titulos))
}

/// O catálogo guardado, se foi feito exatamente do que está no disco agora.
pub fn ler(raiz: &Path, marca: &str) -> Option<(Vec<Fonte>, Vec<Entry>)> {
    let mut l = abrir(raiz, marca)?;
    let r = decifrar(&mut l);
    drop(l);
    // Com a marca certa e o resto estragado, ninguém o escreveria de novo.
    if r.is_none() { apagar(raiz); }
    r
}

pub fn apagar(raiz: &Path) { let _ = std::fs::remove_file(caminho(raiz)); }

/// Escreve ao lado e só então troca: faltando luz, fica o de antes ou o novo, nunca meio arquivo.
pub fn gravar(raiz: &Path, marca: &str, fontes: &[Fonte], titulos: &[Entry]) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let ao_lado = caminho(raiz).with_extension("parcial");
    // Só um escreve por vez, mesmo com dois Matrix abertos.
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(&ao_lado)?;
    let r = escrever(BufWriter::with_capacity(1 << 20, &f), marca, fontes, titulos).and_then(|()| f.sync_all());
    drop(f);
    let r = r.and_then(|()| std::fs::rename(&ao_lado, caminho(raiz)));
    if r.is_err() { let _ = std::fs::remove_file(&ao_lado); }
    r
}

/// Guarda ao fundo, um instante depois: várias fontes seguidas viram uma gravação só, e um jogo
/// aberto passa na frente. O catálogo já trocado por outro não é segurado na memória por isto.
pub fn guardar(raiz: PathBuf, marca: String, fontes: Vec<Fonte>, titulos: &Arc<Vec<Entry>>) {
    static VEZ: AtomicU64 = AtomicU64::new(0);
    static UM_POR_VEZ: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
    let titulos = Arc::downgrade(titulos);
    let _ = std::thread::Builder::new().name("matrix-guarda-catalogo".into()).spawn(move || {
        crate::prioridade::abaixo_da_tela();
        std::thread::sleep(std::time::Duration::from_secs(2));
        crate::prioridade::ceder();
        let _um = UM_POR_VEZ.lock().unwrap_or_else(|e| e.into_inner());
        if VEZ.load(Ordering::Acquire) != vez || abrir(&raiz, &marca).is_some() { return; }
        if crate::download::livre_no_volume(&raiz).is_some_and(|l| l < LIVRE) { return; }
        let Some(titulos) = titulos.upgrade() else { return };
        if let Err(e) = gravar(&raiz, &marca, &fontes, &titulos) { eprintln!("catálogo: não foi guardado ({})", e.kind()); }
    });
}
