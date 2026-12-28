//! As fichas de quem a Steam não tem: a base pública do LaunchBox (o `Metadata.xml` que
//! `launchbox.rs` já baixa para as capas).
//!
//! POR QUE: a ficha do Tungsten vinha toda da loja da Steam, pelo número do jogo lá. Jogo de
//! console do catálogo (PS2, PS1, Switch, Xbox 360…) não tem esse número, e a ficha ficava
//! vazia. O LaunchBox tem, para quase todos, a descrição, a data, a desenvolvedora, a
//! publicadora, os gêneros, a nota da comunidade, as capturas de tela e a arte de fundo.
//!
//! ONDE FICA: `launchbox-fichas.zip`, montado junto com o índice das capas. Dentro dele,
//! `indice.tsv` (nome → plataforma → número do jogo) e um `<número>.json` por jogo. O zip
//! deixa ler UMA ficha sem carregar as dezenas de milhares.
//!
//! O NÚMERO NA FICHA: `PRIMEIRO_NUMERO + número do LaunchBox`, para não bater com nenhum da
//! Steam (que estão bem abaixo). Quem vê um número desses sabe que a ficha é daqui.

use crate::mapa_junto::MapaJunto;
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

/// Os números de ficha a partir daqui são do LaunchBox (os da Steam estão abaixo de 4 milhões).
pub const PRIMEIRO_NUMERO: u32 = 0xF000_0000;

pub fn e_do_launchbox(numero: u32) -> bool {
    numero >= PRIMEIRO_NUMERO
}

/// Os números de ficha da loja da Microsoft (jogos que não estão na Steam, como o GTA VI).
pub const LOJA_MS: u32 = 0xE000_0000;
/// A ficha do GTA VI, da loja da Microsoft (produto 9NL3WWNZLZZN).
pub const FICHA_GTA6: u32 = LOJA_MS + 1;

/// A ficha não é da Steam (LaunchBox ou loja da Microsoft): a arte vem do `fundo` dela, e
/// nada é pedido à Steam por este número.
pub fn fora_da_steam(numero: u32) -> bool {
    numero >= LOJA_MS
}

pub fn path(root: &Path) -> PathBuf {
    root.join("launchbox-fichas.zip")
}

const IMAGENS: &str = "https://images.launchbox-app.com/";
/// Quantas capturas de tela entram na ficha.
const MAX_CAPTURAS: usize = 8;

/// A ficha de um jogo, como o LaunchBox descreve.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FichaLb {
    pub nome: String,
    pub plataforma: String,
    pub resumo: String,
    /// "2007-03-13" (o começo da data ISO).
    pub lancamento: String,
    pub desenvolvedora: String,
    pub publicadora: String,
    /// "Action; Fighting".
    pub generos: String,
    /// Nota da comunidade, de 0 a 5, e quantas pessoas votaram.
    pub nota: f32,
    pub votos: u32,
    pub jogadores: String,
    /// Endereços completos das imagens.
    pub fundo: String,
    pub logo: String,
    pub capturas: Vec<String>,
}

/// O código de plataforma das fontes (`ps2`, `ns`, `x360`…) no nome que o LaunchBox usa.
pub fn plataforma_do_codigo(codigo: &str) -> Option<&'static str> {
    Some(match codigo.trim().to_ascii_lowercase().as_str() {
        "pc" | "windows" => "Windows",
        "ps1" | "psx" | "psx_psp" => "Sony Playstation",
        "ps2" => "Sony Playstation 2",
        "ps3" => "Sony Playstation 3",
        "ps4" => "Sony Playstation 4",
        "ps5" => "Sony Playstation 5",
        "psp" => "Sony PSP",
        "psv" | "vita" => "Sony Playstation Vita",
        "ns" | "switch" => "Nintendo Switch",
        "ns2" | "switch2" => "Nintendo Switch 2",
        "wii" => "Nintendo Wii",
        "wiiu" => "Nintendo Wii U",
        "gc" | "ngc" => "Nintendo GameCube",
        "n64" => "Nintendo 64",
        "nds" => "Nintendo DS",
        "3ds" | "n3ds" => "Nintendo 3DS",
        "gba" => "Nintendo Game Boy Advance",
        "snes" => "Super Nintendo Entertainment System",
        "nes" => "Nintendo Entertainment System",
        "xbox" => "Microsoft Xbox",
        "x360" | "xbox360" => "Microsoft Xbox 360",
        "xone" | "xbo" => "Microsoft Xbox One",
        "dc" => "Sega Dreamcast",
        "md" | "genesis" => "Sega Genesis",
        "saturn" => "Sega Saturn",
        // Os consoles dos Clássicos, pelo nome que a Biblioteca mostra (`emulators::System::label`).
        "playstation" => "Sony Playstation",
        "playstation 2" => "Sony Playstation 2",
        "playstation 3" => "Sony Playstation 3",
        "xbox 360" => "Microsoft Xbox 360",
        "nintendo switch" => "Nintendo Switch",
        "nintendo switch 2" => "Nintendo Switch 2",
        "atari 2600" => "Atari 2600",
        "atari 7800" => "Atari 7800",
        "atari lynx" => "Atari Lynx",
        "atari jaguar" => "Atari Jaguar",
        "colecovision" => "ColecoVision",
        "intellivision" => "Mattel Intellivision",
        "famicom disk system" => "Nintendo Famicom Disk System",
        "super nintendo" => "Super Nintendo Entertainment System",
        "nintendo 64" => "Nintendo 64",
        "virtual boy" => "Nintendo Virtual Boy",
        "game boy" => "Nintendo Game Boy",
        "game boy color" => "Nintendo Game Boy Color",
        "game boy advance" => "Nintendo Game Boy Advance",
        "nintendo ds" => "Nintendo DS",
        "sg-1000" => "Sega SG-1000",
        "master system" => "Sega Master System",
        "game gear" => "Sega Game Gear",
        "mega drive" => "Sega Genesis",
        "sega 32x" => "Sega 32X",
        "sega cd" => "Sega CD",
        "sega saturn" => "Sega Saturn",
        "dreamcast" => "Sega Dreamcast",
        "pc engine" => "NEC TurboGrafx-16",
        "pc engine cd" => "NEC TurboGrafx-CD",
        "neo geo pocket" => "SNK Neo Geo Pocket",
        "neo geo pocket color" => "SNK Neo Geo Pocket Color",
        "wonderswan" => "WonderSwan",
        "wonderswan color" => "WonderSwan Color",
        "3do" => "3DO Interactive Multiplayer",
        "playstation 4" => "Sony Playstation 4",
        "playstation 5" => "Sony Playstation 5",
        "ps vita" => "Sony Playstation Vita",
        "xbox one" => "Microsoft Xbox One",
        "wii u" => "Nintendo Wii U",
        "gamecube" => "Nintendo GameCube",
        "nintendo 3ds" => "Nintendo 3DS",
        "arcade" => "Arcade",
        // Um código que só as fontes usam ("gbc", "Sega Mega Drive/Genesis"): pelo nome que a
        // Biblioteca dá a ele. Sem isto, a ficha do jogo de Game Boy era a de outro console.
        outro => {
            let nome = crate::library::console_do_codigo(outro).to_ascii_lowercase();
            return if nome.is_empty() || nome == outro { None } else { plataforma_do_codigo(&nome) };
        }
    })
}

/// Uma plataforma do LaunchBox que é um dos consoles da Biblioteca.
pub fn e_de_console(plataforma: &str) -> bool {
    const FORA_DOS_EMULADORES: [&str; 10] = ["PlayStation 4", "PlayStation 5", "PS Vita", "Xbox", "Xbox One", "Wii", "Wii U", "GameCube", "Nintendo 3DS", "Arcade"];
    crate::emulators::System::ALL.iter().map(|s| s.label()).chain(FORA_DOS_EMULADORES)
        .any(|nome| plataforma_do_codigo(nome) == Some(plataforma))
}

/// Sem plataforma pedida (ou sem o jogo nela): PC primeiro, console atual antes de antigo.
fn ordem_da_plataforma(p: &str) -> u8 {
    match p {
        "Windows" => 0,
        "Nintendo Switch" | "Nintendo Switch 2" | "Sony Playstation 4" | "Sony Playstation 5" | "Microsoft Xbox One" | "Microsoft Xbox Series X/S" => 1,
        "Microsoft Xbox 360" | "Sony Playstation 3" | "Nintendo Wii U" | "Nintendo 3DS" => 2,
        "Sony Playstation 2" | "Nintendo GameCube" | "Nintendo Wii" | "Microsoft Xbox" | "Sony PSP" => 3,
        _ => 4,
    }
}

/* ------------------------------ montar ------------------------------ */

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#xD;", "").replace("&#xA;", "\n").replace("&amp;", "&")
}

/// O valor de `<Tag>valor</Tag>`, ou o começo de um que continua nas linhas seguintes.
fn abre(linha: &str) -> Option<(&str, &str, bool)> {
    let resto = linha.strip_prefix('<')?;
    let (tag, resto) = resto.split_once('>')?;
    if tag.starts_with('/') || tag.ends_with('/') || tag.contains(' ') { return None; }
    let fecho = format!("</{tag}>");
    match resto.strip_suffix(fecho.as_str()) {
        Some(v) => Some((tag, v, true)),
        None => Some((tag, resto, false)),
    }
}

/// Uma passada pelo `Metadata.xml`: o índice (chave do nome, plataforma, número) e as fichas.
pub fn montar(reader: impl BufRead) -> (Vec<(String, String, u32)>, HashMap<u32, FichaLb>) {
    #[derive(Default)]
    struct Bloco { campos: HashMap<String, String> }
    let mut fichas: HashMap<u32, FichaLb> = HashMap::new();
    let mut indice: Vec<(String, String, u32)> = Vec::new();
    let mut extras: Vec<(u32, String)> = Vec::new();
    // Por jogo: (capturas, fundo, logo), com a região de cada uma.
    let mut imagens: HashMap<u32, (Vec<(u8, String)>, Option<(u8, String)>, Option<(u8, String)>)> = HashMap::new();
    let mut atual: Option<(u8, Bloco)> = None;
    // Um campo que continua nas próximas linhas (a sinopse).
    let mut aberto: Option<(String, String)> = None;
    let regiao = |r: &str| -> u8 { match r { "" | "North America" | "World" | "United States" => 0, "Europe" | "United Kingdom" => 1, _ => 2 } };
    for linha in reader.split(b'\n') {
        crate::prioridade::ceder();
        let Ok(linha) = linha else { break };
        let linha = String::from_utf8_lossy(&linha);
        if let Some((tag, mut valor)) = aberto.take() {
            let fecho = format!("</{tag}>");
            match linha.trim_end().strip_suffix(fecho.as_str()) {
                Some(fim) => {
                    valor.push('\n');
                    valor.push_str(fim);
                    if let Some((_, b)) = atual.as_mut() { b.campos.insert(tag, valor); }
                }
                None => { valor.push('\n'); valor.push_str(&linha); aberto = Some((tag, valor)); }
            }
            continue;
        }
        let t = linha.trim();
        match t {
            "<Game>" => { atual = Some((0, Bloco::default())); continue; }
            "<GameAlternateName>" => { atual = Some((1, Bloco::default())); continue; }
            "<GameImage>" => { atual = Some((2, Bloco::default())); continue; }
            "</Game>" | "</GameAlternateName>" | "</GameImage>" => {
                let Some((tipo, b)) = atual.take() else { continue };
                let c = |k: &str| b.campos.get(k).map(|v| unescape(v.trim())).unwrap_or_default();
                let Ok(id) = c("DatabaseID").parse::<u32>() else { continue };
                match tipo {
                    0 => {
                        let nome = c("Name");
                        if nome.is_empty() { continue; }
                        let plataforma = c("Platform");
                        let chave = crate::steam::chave(&nome);
                        if !chave.is_empty() { indice.push((chave, plataforma.clone(), id)); }
                        let data = c("ReleaseDate");
                        fichas.insert(id, FichaLb {
                            nome,
                            plataforma,
                            resumo: c("Overview"),
                            lancamento: data.get(..10).unwrap_or("").to_string(),
                            desenvolvedora: c("Developer"),
                            publicadora: c("Publisher"),
                            generos: c("Genres"),
                            nota: c("CommunityRating").parse().unwrap_or(0.0),
                            votos: c("CommunityRatingCount").parse().unwrap_or(0),
                            jogadores: c("MaxPlayers"),
                            ..Default::default()
                        });
                    }
                    1 => { let n = c("AlternateName"); if !n.is_empty() { extras.push((id, n)); } }
                    _ => {
                        let arquivo = c("FileName");
                        if arquivo.is_empty() || arquivo.len() > 128 || !arquivo.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/')) { continue; }
                        let r = regiao(&c("Region"));
                        let e = imagens.entry(id).or_default();
                        match c("Type").as_str() {
                            "Screenshot - Gameplay" => e.0.push((r, arquivo)),
                            "Fanart - Background" => if e.1.as_ref().is_none_or(|(rr, _)| r < *rr) { e.1 = Some((r, arquivo)) },
                            "Clear Logo" => if e.2.as_ref().is_none_or(|(rr, _)| r < *rr) { e.2 = Some((r, arquivo)) },
                            _ => {}
                        }
                    }
                }
                continue;
            }
            _ => {}
        }
        let Some((_, b)) = atual.as_mut() else { continue };
        let Some((tag, valor, fechado)) = abre(t) else { continue };
        if fechado { b.campos.insert(tag.to_string(), valor.to_string()); } else { aberto = Some((tag.to_string(), valor.to_string())); }
    }
    for (id, nome) in extras {
        let (Some(f), chave) = (fichas.get(&id), crate::steam::chave(&nome)) else { continue };
        if !chave.is_empty() { indice.push((chave, f.plataforma.clone(), id)); }
    }
    for (id, (mut capturas, fundo, logo)) in imagens {
        let Some(f) = fichas.get_mut(&id) else { continue };
        capturas.sort_by_key(|(r, _)| *r);
        f.capturas = capturas.into_iter().take(MAX_CAPTURAS).map(|(_, a)| format!("{IMAGENS}{a}")).collect();
        f.fundo = fundo.map(|(_, a)| format!("{IMAGENS}{a}")).unwrap_or_default();
        f.logo = logo.map(|(_, a)| format!("{IMAGENS}{a}")).unwrap_or_default();
    }
    // Ficha sem nada para mostrar não vale o espaço.
    fichas.retain(|_, f| !f.resumo.is_empty() || !f.capturas.is_empty() || !f.fundo.is_empty());
    indice.retain(|(_, _, id)| fichas.contains_key(id));
    (indice, fichas)
}

/// Grava o zip das fichas (em nome temporário e renomeado).
pub fn gravar(destino: &Path, indice: &[(String, String, u32)], fichas: &HashMap<u32, FichaLb>) -> Option<()> {
    let temp = destino.with_extension("parcial");
    let arquivo = std::fs::File::create(&temp).ok()?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(arquivo));
    let opcoes = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("indice.tsv", opcoes).ok()?;
    let mut texto = String::with_capacity(indice.len() * 48);
    for (k, p, id) in indice { texto.push_str(k); texto.push('\t'); texto.push_str(p); texto.push('\t'); texto.push_str(&id.to_string()); texto.push('\n'); }
    zip.write_all(texto.as_bytes()).ok()?;
    for (id, f) in fichas {
        zip.start_file(format!("{id}.json"), opcoes).ok()?;
        zip.write_all(&serde_json::to_vec(f).ok()?).ok()?;
    }
    zip.finish().ok()?;
    std::fs::rename(&temp, destino).ok()?;
    let _ = Lugares::abrir(destino);
    Some(())
}

/* ---------------------- onde cada ficha está ---------------------- */

/// ONDE CADA FICHA ESTÁ DENTRO DO ZIP, num arquivo ao lado (`launchbox-fichas.pos`), em ordem de
/// número. O zip só tem a lista dele no fim, e abrir uma ficha lia e montava a lista inteira: com
/// 189 mil fichas, medido, 0,9 s por ficha. Aqui são umas vinte leituras de 20 bytes, e nada fica
/// na memória. O arquivo é refeito quando o zip muda, e a ficha é conferida pelo nome ao ler.
struct Lugares {
    zip: std::fs::File,
    onde: Tabela,
    quantas: usize,
}
enum Tabela {
    Disco(std::fs::File),
    /// O arquivo não pôde ser gravado: vale só desta vez.
    Memoria(Vec<u8>),
}

const MARCA_POS: &[u8; 8] = b"MxFicha1";
/// Marca, tamanho e data do zip, e quantas.
const CABECA_POS: usize = 32;
/// Número, começo no zip e tamanhos (comprimida e aberta); o tipo de compressão vai junto do começo.
const ITEM_POS: usize = 20;
/// O número da lista de nomes (`indice.tsv`), que não é ficha.
const DO_INDICE: u32 = u32::MAX;

fn u16_em(b: &[u8], i: usize) -> Option<usize> { Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize) }
fn u32_em(b: &[u8], i: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?)) }
fn u64_em(b: &[u8], i: usize) -> Option<u64> { Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?)) }

fn ler_em(f: &std::fs::File, onde: u64, quanto: usize) -> Option<Vec<u8>> {
    use std::os::windows::fs::FileExt;
    let mut b = vec![0u8; quanto];
    let mut lido = 0;
    while lido < quanto {
        match f.seek_read(&mut b[lido..], onde + lido as u64).ok()? { 0 => return None, n => lido += n }
    }
    Some(b)
}

impl Lugares {
    fn abrir(zip: &Path) -> Option<Self> {
        let arquivo = std::fs::File::open(zip).ok()?;
        let dados = arquivo.metadata().ok()?;
        let quando = dados.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64;
        let pos = zip.with_extension("pos");
        if let Ok(f) = std::fs::File::open(&pos) {
            let tamanho = f.metadata().map_or(0, |m| m.len());
            if let Some(c) = ler_em(&f, 0, CABECA_POS) {
                let quantas = u64_em(&c, 24)? as usize;
                let inteiro = tamanho == (CABECA_POS as u64).saturating_add((quantas as u64).saturating_mul(ITEM_POS as u64));
                if c[..8] == *MARCA_POS && u64_em(&c, 8) == Some(dados.len()) && u64_em(&c, 16) == Some(quando) && inteiro {
                    return Some(Self { zip: arquivo, onde: Tabela::Disco(f), quantas });
                }
            }
        }
        let itens = Self::da_lista_do_zip(&arquivo, dados.len())?;
        let mut tudo = Vec::with_capacity(CABECA_POS + itens.len() * ITEM_POS);
        tudo.extend(MARCA_POS);
        for v in [dados.len(), quando, itens.len() as u64] { tudo.extend(v.to_le_bytes()); }
        for i in &itens { tudo.extend(i); }
        // Um nome por processo e por vez: duas fichas pedidas juntas não escrevem no mesmo rascunho.
        static VEZ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let temp = zip.with_extension(format!("pos-{}-{}", std::process::id(), VEZ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        if std::fs::write(&temp, &tudo).and_then(|_| std::fs::rename(&temp, &pos)).is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        Some(Self { zip: arquivo, quantas: itens.len(), onde: Tabela::Memoria(tudo) })
    }

    /// Lê a lista do fim do zip (a parte central do formato, com a extensão de 64 bits que passa
    /// de 65 mil arquivos). `None` quando ela não é a que `gravar` escreve.
    fn da_lista_do_zip(f: &std::fs::File, tamanho: u64) -> Option<Vec<[u8; ITEM_POS]>> {
        let fim = ler_em(f, tamanho.checked_sub(22)?, 22)?;
        if u32_em(&fim, 0)? != 0x0605_4b50 { return None; }
        let (mut quantas, mut bytes, mut onde) = (u16_em(&fim, 10)? as u64, u64::from(u32_em(&fim, 12)?), u64::from(u32_em(&fim, 16)?));
        if quantas == 0xffff || bytes == u64::from(u32::MAX) || onde == u64::from(u32::MAX) {
            let l = ler_em(f, tamanho.checked_sub(42)?, 20)?;
            if u32_em(&l, 0)? != 0x0706_4b50 { return None; }
            let g = ler_em(f, u64_em(&l, 8)?, 56)?;
            if u32_em(&g, 0)? != 0x0606_4b50 { return None; }
            (quantas, bytes, onde) = (u64_em(&g, 32)?, u64_em(&g, 40)?, u64_em(&g, 48)?);
        }
        if onde.checked_add(bytes)? > tamanho { return None; }
        let lista = ler_em(f, onde, bytes as usize)?;
        let mut itens: Vec<(u32, [u8; ITEM_POS])> = Vec::with_capacity(quantas.min(1 << 20) as usize);
        let mut i = 0;
        for _ in 0..quantas {
            if u32_em(&lista, i)? != 0x0201_4b50 { return None; }
            let (tipo, comprimida, aberta) = (u16_em(&lista, i + 10)?, u32_em(&lista, i + 20)?, u32_em(&lista, i + 24)?);
            let (nome, extra, nota) = (u16_em(&lista, i + 28)?, u16_em(&lista, i + 30)?, u16_em(&lista, i + 32)?);
            let comeco = u32_em(&lista, i + 42)?;
            let qual = std::str::from_utf8(lista.get(i + 46..i + 46 + nome)?).ok()?;
            let id = if qual == "indice.tsv" { Some(DO_INDICE) } else { qual.strip_suffix(".json").and_then(|n| n.parse().ok()) };
            if comeco == u32::MAX || comprimida == u32::MAX || aberta == u32::MAX { return None; }
            if let Some(id) = id {
                let mut b = [0u8; ITEM_POS];
                b[..4].copy_from_slice(&id.to_le_bytes());
                b[4..8].copy_from_slice(&comeco.to_le_bytes());
                b[8..12].copy_from_slice(&comprimida.to_le_bytes());
                b[12..16].copy_from_slice(&aberta.to_le_bytes());
                b[16..20].copy_from_slice(&(tipo as u32).to_le_bytes());
                itens.push((id, b));
            }
            i += 46 + nome + extra + nota;
        }
        itens.sort_unstable_by_key(|i| i.0);
        Some(itens.into_iter().map(|i| i.1).collect())
    }

    fn item(&self, n: usize) -> Option<Vec<u8>> {
        let onde = CABECA_POS + n * ITEM_POS;
        match &self.onde { Tabela::Disco(f) => ler_em(f, onde as u64, ITEM_POS), Tabela::Memoria(m) => m.get(onde..onde + ITEM_POS).map(<[u8]>::to_vec) }
    }

    fn ler(&self, id: u32) -> Option<Vec<u8>> {
        let (mut a, mut b) = (0, self.quantas);
        while a < b {
            let meio = (a + b) / 2;
            let item = self.item(meio)?;
            match u32_em(&item, 0)?.cmp(&id) {
                std::cmp::Ordering::Less => a = meio + 1,
                std::cmp::Ordering::Greater => b = meio,
                std::cmp::Ordering::Equal => return self.abrir_item(&item, id),
            }
        }
        None
    }

    fn abrir_item(&self, item: &[u8], id: u32) -> Option<Vec<u8>> {
        let (comeco, comprimida, aberta, tipo) = (u64::from(u32_em(item, 4)?), u32_em(item, 8)? as usize, u32_em(item, 12)? as usize, u32_em(item, 16)?);
        let nome = if id == DO_INDICE { "indice.tsv".to_string() } else { format!("{id}.json") };
        let c = ler_em(&self.zip, comeco, 30 + nome.len())?;
        // O arquivo mudou por baixo, ou o lugar não é o dela: não vale.
        if u32_em(&c, 0)? != 0x0403_4b50 || u16_em(&c, 26)? != nome.len() || c[30..] != *nome.as_bytes() { return None; }
        let dados = ler_em(&self.zip, comeco + 30 + nome.len() as u64 + u16_em(&c, 28)? as u64, comprimida)?;
        let abertos = match tipo {
            0 => dados,
            8 => {
                let mut v = Vec::with_capacity(aberta);
                flate2::read::DeflateDecoder::new(&dados[..]).take(aberta as u64 + 1).read_to_end(&mut v).ok()?;
                v
            }
            _ => return None,
        };
        (abertos.len() == aberta).then_some(abertos)
    }
}

/// Um arquivo do zip das fichas; pelo caminho comprido só se o curto não servir.
fn do_zip(root: &Path, id: u32) -> Option<Vec<u8>> {
    if let Some(l) = Lugares::abrir(&path(root)) { return l.ler(id); }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path(root)).ok()?).ok()?;
    let mut bytes = Vec::new();
    let nome = if id == DO_INDICE { "indice.tsv".to_string() } else { format!("{id}.json") };
    zip.by_name(&nome).ok()?.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/* ------------------------------ ler ------------------------------ */

/// O índice das fichas: nome → (plataforma, número).
pub struct Indice {
    /// Nome → o último jogo dele em `jogos`.
    nomes: MapaJunto,
    jogos: Vec<JogoDoNome>,
    plataformas: Vec<String>,
}

/// Um jogo com aquele nome, e o anterior com o mesmo nome (mais um; zero é o fim).
struct JogoDoNome { id: u32, antes: u32, plataforma: u16 }

impl Indice {
    pub fn load(root: &Path) -> Option<Self> {
        let texto = String::from_utf8(do_zip(root, DO_INDICE)?).ok()?;
        let mut i = Self { nomes: MapaJunto::default(), jogos: Vec::new(), plataformas: Vec::new() };
        for linha in texto.lines() {
            let mut p = linha.split('\t');
            let (Some(k), Some(plat), Some(id)) = (p.next(), p.next(), p.next().and_then(|i| i.parse().ok())) else { continue };
            // São umas duzentas, e a de uma linha costuma ser a da anterior.
            let plataforma = i.plataformas.iter().rposition(|x| x == plat).unwrap_or_else(|| { i.plataformas.push(plat.to_string()); i.plataformas.len() - 1 });
            let Ok(plataforma) = u16::try_from(plataforma) else { continue };
            let mut antes = 0;
            i.nomes.por(k, i.jogos.len() as u32 + 1, |velho, novo| { antes = velho; novo });
            i.jogos.push(JogoDoNome { id, antes, plataforma });
        }
        i.nomes.enxugar();
        i.jogos.shrink_to_fit();
        (!i.nomes.is_empty()).then_some(i)
    }

    /// Os jogos com esta chave: (plataforma, número).
    fn da_chave(&self, chave: &str) -> impl Iterator<Item = (&str, u32)> {
        let mut em = self.nomes.get(chave).unwrap_or(0);
        std::iter::from_fn(move || {
            let j = self.jogos.get(em.checked_sub(1)? as usize)?;
            em = j.antes;
            Some((self.plataformas[j.plataforma as usize].as_str(), j.id))
        })
    }

    /// O jogo pelo nome, na plataforma pedida quando ela existe (senão a de PC, a atual…).
    pub fn achar(&self, titulo: &str, plataforma: Option<&str>) -> Option<u32> {
        /* As formas do nome: como veio; sem as marcas entre colchetes do começo
         * ("[PS2-PS3] God of War II"); e com "and" e "&" trocados ("Hit And Run" é
         * "Hit & Run" no LaunchBox). Só o nome muda: o casamento continua exato. */
        let sem_marca = {
            let mut t = titulo.trim();
            while let Some(resto) = t.strip_prefix('[').and_then(|r| r.split_once(']')).map(|(_, r)| r.trim_start()) { t = resto; }
            t.to_string()
        };
        let mut formas = vec![titulo.to_string()];
        for base in [titulo.to_string(), sem_marca] {
            for f in [base.clone(), base.replace(" And ", " & ").replace(" and ", " & "), base.replace(" & ", " and ")] {
                if !formas.contains(&f) { formas.push(f); }
            }
        }
        let de_console = plataforma.is_some_and(|p| p != "Windows");
        let achadas: Vec<_> = formas.iter().flat_map(|f| self.das_formas(f, de_console)).collect();
        /* A PLATAFORMA PEDIDA PRIMEIRO, EM TODAS AS FORMAS DO NOME: a forma mais fiel que
         * casava com outro console encerrava a busca, e a do console certo nem era olhada. */
        plataforma
            .and_then(|p| achadas.iter().find_map(|l| l.iter().filter(|(pp, _)| *pp == p).map(|(_, id)| *id).min()))
            .or_else(|| achadas.first()?.iter().min_by_key(|(pp, id)| (ordem_da_plataforma(pp), *id)).map(|(_, id)| *id))
    }

    /// TODOS os jogos com este nome exato nesta plataforma. Mais de um é sinal de dúvida: há um
    /// "Prey" de 2006 e outro de 2017.
    pub fn todos(&self, titulo: &str, plataforma: &str) -> Vec<u32> {
        let mut v: Vec<u32> = self.da_chave(&crate::steam::chave(titulo)).filter(|(p, _)| *p == plataforma).map(|(_, id)| id).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Este nome é, no LaunchBox, o jogo `id`: o nome dele ou um dos nomes alternativos
    /// ("A.O.T. 2" é o Attack on Titan 2 de PC na Europa).
    pub fn e_o_mesmo(&self, nome: &str, id: u32) -> bool {
        let chaves: Vec<String> = std::iter::once(crate::steam::chave(nome))
            .chain(crate::steam::candidatos(nome).iter().map(|c| crate::steam::chave(c)))
            .filter(|c| !c.is_empty())
            .collect();
        chaves.iter().any(|c| self.da_chave(c).any(|(_, i)| i == id))
    }

    /// Os jogos de cada forma do nome, da mais fiel para a mais curta.
    fn das_formas(&self, titulo: &str, de_console: bool) -> Vec<Vec<(&str, u32)>> {
        let formas = if de_console { crate::steam::candidatos_de_console(titulo) } else { crate::steam::candidatos(titulo) };
        formas.iter().map(|c| self.da_chave(&crate::steam::chave(c)).collect::<Vec<_>>()).filter(|l| !l.is_empty()).collect()
    }
}

/// A ficha de um jogo pelo número do LaunchBox.
pub fn ficha(root: &Path, id: u32) -> Option<FichaLb> {
    serde_json::from_slice(&do_zip(root, id)?).ok()
}

/// "2007-03-13" → "13/mar./2007", como a loja da Steam escreve em português.
pub fn data_por_extenso(iso: &str) -> String {
    const MESES: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
    let mut p = iso.split('-');
    match (p.next(), p.next().and_then(|m| m.parse::<usize>().ok()), p.next().and_then(|d| d.parse::<u32>().ok())) {
        (Some(a), Some(m @ 1..=12), Some(d)) if a.len() == 4 => format!("{d:02}/{}/{a}", MESES[m - 1]),
        (Some(a), _, _) if a.len() == 4 => a.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game>
    <Name>God of War II</Name>
    <ReleaseDate>2007-03-13T00:00:00-03:00</ReleaseDate>
    <Overview>Kratos is back.
He wants revenge &amp; more.</Overview>
    <DatabaseID>10</DatabaseID>
    <Platform>Sony Playstation 2</Platform>
    <Developer>SCE Santa Monica</Developer>
    <Publisher>Sony</Publisher>
    <Genres>Action; Adventure</Genres>
    <CommunityRating>4.6</CommunityRating>
    <CommunityRatingCount>120</CommunityRatingCount>
  </Game>
  <Game>
    <Name>God of War II</Name>
    <Overview>Remaster.</Overview>
    <DatabaseID>11</DatabaseID>
    <Platform>Sony Playstation 3</Platform>
  </Game>
  <Game>
    <Name>Sem nada</Name>
    <DatabaseID>12</DatabaseID>
    <Platform>Windows</Platform>
  </Game>
  <GameAlternateName>
    <AlternateName>Kratos Returns</AlternateName>
    <DatabaseID>10</DatabaseID>
  </GameAlternateName>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>a-b.jpg</FileName>
    <Type>Screenshot - Gameplay</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>fundo.jpg</FileName>
    <Type>Fanart - Background</Type>
    <Region>Europe</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>..\evil.jpg</FileName>
    <Type>Screenshot - Gameplay</Type>
  </GameImage>
</LaunchBox>"#;

    #[test]
    fn monta_e_acha_pela_plataforma() {
        let (indice, fichas) = montar(XML.as_bytes());
        assert!(!fichas.contains_key(&12), "sem resumo nem imagem fica de fora");
        let f = &fichas[&10];
        assert_eq!(f.resumo, "Kratos is back.\nHe wants revenge & more.", "sinopse de várias linhas");
        assert_eq!(f.lancamento, "2007-03-13");
        assert_eq!(f.capturas, vec![format!("{IMAGENS}a-b.jpg")], "nome de arquivo estranho não vira endereço");
        assert_eq!(f.fundo, format!("{IMAGENS}fundo.jpg"));
        assert_eq!(f.nota, 4.6);

        let dir = std::env::temp_dir().join(format!("vitrine-lb-fichas-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        gravar(&path(&dir), &indice, &fichas).expect("zip");
        let i = Indice::load(&dir).expect("índice");
        assert_eq!(i.achar("God of War II [PAL/NTSC-J] [Multi+RUS]", Some("Sony Playstation 2")), Some(10));
        assert_eq!(i.achar("God of War II", Some("Sony Playstation 3")), Some(11));
        assert_eq!(i.achar("Kratos Returns", None), Some(10), "pelo nome alternativo");
        assert_eq!(ficha(&dir, 10).as_ref(), Some(f));
        assert!(i.achar("Jogo Que Não Existe", None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Com mais de 65 mil fichas (o zip troca de formato), todas saem certas; o arquivo dos lugares
    /// velho, cortado ou de outro zip não vale, e é refeito.
    #[test]
    fn cada_ficha_sai_do_lugar_dela() {
        let dir = std::env::temp_dir().join(format!("matrix-fichas-pos-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let nova = |n: u32, volta: u32| FichaLb { nome: format!("Jogo {n}"), resumo: format!("volta {volta} ").repeat((n % 7) as usize), ..Default::default() };
        let fichas: HashMap<u32, FichaLb> = (1..=66_000).map(|n| (n * 3, nova(n * 3, 1))).collect();
        gravar(&path(&dir), &[(crate::steam::chave("Jogo 3"), "Windows".into(), 3)], &fichas).unwrap();
        let pos = path(&dir).with_extension("pos");
        assert!(pos.is_file(), "fica pronto junto com o zip");
        for n in [3, 6, 999, 100_002, 198_000] { assert_eq!(ficha(&dir, n).as_ref(), fichas.get(&n), "{n}"); }
        for n in [0, 1, 4, 198_001, u32::MAX - 1] { assert!(ficha(&dir, n).is_none(), "{n}"); }
        assert_eq!(Indice::load(&dir).unwrap().achar("Jogo 3", None), Some(3));
        for estraga in [&b"lixo"[..], &std::fs::read(&pos).unwrap()[..5000]] {
            std::fs::write(&pos, estraga).unwrap();
            assert_eq!(ficha(&dir, 999).as_ref(), fichas.get(&999));
            assert!(std::fs::metadata(&pos).unwrap().len() > 1_000_000, "foi refeito");
        }
        let outras: HashMap<u32, FichaLb> = (1..=50).map(|n| (n, nova(n, 2))).collect();
        gravar(&path(&dir), &[], &outras).unwrap();
        assert_eq!(ficha(&dir, 5).as_ref(), outras.get(&5));
        assert!(ficha(&dir, 999).is_none());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "sobrou rascunho");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// As fichas de verdade desta máquina, pelos dois caminhos, e quanto cada um custa. Grava só o
    /// arquivo dos lugares, numa pasta de teste.
    #[test]
    #[ignore = "lê as fichas desta máquina"]
    fn custo_da_ficha() {
        let raiz = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Vitrine");
        let dir = std::env::temp_dir().join(format!("matrix-fichas-custo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(path(&raiz), path(&dir)).unwrap();
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
        let t = std::time::Instant::now();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path(&dir)).unwrap()).unwrap();
        eprintln!("antes, por ficha: {:.1} ms ({} arquivos no zip)", ms(t), zip.len());
        let t = std::time::Instant::now();
        drop(Lugares::abrir(&path(&dir)).unwrap());
        eprintln!("montar os lugares, uma vez só: {:.1} ms", ms(t));
        let nomes: Vec<u32> = zip.file_names().filter_map(|n| n.strip_suffix(".json")?.parse().ok()).collect();
        let mut tempos = Vec::new();
        for id in nomes.iter().step_by(nomes.len() / 3000) {
            let t = std::time::Instant::now();
            let nova = do_zip(&dir, *id).unwrap();
            tempos.push(ms(t));
            let mut velha = Vec::new();
            zip.by_name(&format!("{id}.json")).unwrap().read_to_end(&mut velha).unwrap();
            assert_eq!(nova, velha, "{id}");
        }
        tempos.sort_by(f64::total_cmp);
        eprintln!("agora, por ficha: mediana {:.3} ms, p99 {:.3} ({} conferidas)", tempos[tempos.len() / 2], tempos[tempos.len() * 99 / 100], tempos.len());
        let t = std::time::Instant::now();
        let i = Indice::load(&dir).unwrap();
        eprintln!("a lista de nomes: {:.1} ms, {} nomes", ms(t), i.nomes.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn data_e_plataforma() {
        assert_eq!(data_por_extenso("2007-03-13"), "13/mar./2007");
        assert_eq!(data_por_extenso("2007"), "2007");
        assert_eq!(data_por_extenso(""), "");
        assert_eq!(plataforma_do_codigo("ps2"), Some("Sony Playstation 2"));
        assert_eq!(plataforma_do_codigo("psx_psp"), Some("Sony Playstation"), "o jogo de PS1 no PSP");
        assert_eq!(plataforma_do_codigo("ZZZ"), None);
        assert!(e_do_launchbox(PRIMEIRO_NUMERO + 10) && !e_do_launchbox(1_627_720));
    }
}

#[cfg(test)]
mod cobertura {
    /// Quantos jogos de console do catálogo (a fonte com plataforma) acham ficha. SÓ LÊ.
    #[test]
    #[ignore = "lê o catálogo e o índice desta máquina"]
    fn cobertura_do_catalogo() {
        let raiz = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Vitrine");
        let indice = super::Indice::load(&raiz).expect("índice");
        let mut por: std::collections::BTreeMap<String, (u32, u32, Vec<String>)> = Default::default();
        for f in std::fs::read_dir(raiz.join("fontes")).unwrap().flatten() {
            let Ok(b) = std::fs::read(f.path()) else { continue };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else { continue };
            for d in v["downloads"].as_array().into_iter().flatten() {
                let plat = d["platform"].as_str().unwrap_or("");
                if plat.is_empty() { continue; }
                let titulo = crate::steam::strip_repack_noise(d["title"].as_str().unwrap_or(""));
                let achou = indice.achar(&titulo, super::plataforma_do_codigo(plat)).is_some();
                let e = por.entry(plat.to_string()).or_default();
                e.0 += 1;
                if achou { e.1 += 1 } else if e.2.len() < 4 { e.2.push(titulo) }
            }
        }
        for (p, (n, a, faltam)) in &por {
            println!("{p:8} {a:5}/{n:5} ({:.0}%)  ex.: {:?}", *a as f32 * 100.0 / *n as f32, faltam);
        }
    }
}

#[cfg(test)]
mod amostra {
    /// A ficha que a tela mostraria para alguns jogos de console. SÓ LÊ.
    #[test]
    #[ignore = "lê o índice desta máquina"]
    fn fichas_de_exemplo() {
        let raiz = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Vitrine");
        let i = super::Indice::load(&raiz).expect("índice");
        for (nome, plat) in [("Shadow of the Colossus", "ps2"), ("[PS2-PS3] God of War II", "ps3"), ("God of War II [PAL/NTSC-J] [Multi+RUS] [1.00]", "ps2"), ("The Simpsons: Hit And Run", "ps2"), ("Dragon Ball Z: Budokai Tenkaichi 3", "ps2")] {
            let titulo = crate::steam::strip_repack_noise(nome);
            match i.achar(&titulo, super::plataforma_do_codigo(plat)) {
                None => println!("{nome} [{plat}] -> NADA (limpo: {titulo:?})"),
                Some(id) => {
                    let f = super::ficha(&raiz, id).unwrap();
                    let g = crate::sources::ficha_do_launchbox(super::PRIMEIRO_NUMERO + id, f);
                    println!("{nome} [{plat}] -> {} | {} | {} | {} | {} capturas | fundo {} | {:.70}", g.name, g.release, g.developers, g.genres, g.screenshots.len(), !g.fundo.is_empty(), g.description.replace('\n', " "));
                }
            }
        }
    }
}

#[cfg(test)]
mod extras_de_verdade {
    /// Metacritic, tempo para zerar e conquistas de alguns jogos de console, pela rede.
    #[test]
    #[ignore = "rede e o índice desta máquina"]
    fn extras_de_exemplo() {
        let raiz = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Vitrine");
        let i = super::Indice::load(&raiz).expect("índice");
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build().unwrap();
        for (nome, plat) in [("The Last of Us", "PlayStation 3"), ("Red Dead Redemption", "PlayStation 3"), ("Demon's Souls", "PlayStation 3"),
            ("Halo 3", "Xbox 360"), ("Gears of War 2", "Xbox 360"), ("Forza Horizon", "Xbox 360"),
            ("Super Mario Odyssey", "Nintendo Switch"), ("The Legend of Zelda: Breath of the Wild", "Nintendo Switch"), ("Mario Kart 8 Deluxe", "Nintendo Switch"),
            ("Mario Kart World", "Nintendo Switch 2"), ("Donkey Kong Bananza", "Nintendo Switch 2"), ("Pokémon Legends: Z-A", "Nintendo Switch 2")] {
            let Some(id) = i.achar(nome, super::plataforma_do_codigo(plat)) else { println!("{nome}: sem ficha"); continue };
            let mut g = crate::sources::ficha_do_launchbox(super::PRIMEIRO_NUMERO + id, super::ficha(&raiz, id).unwrap());
            rt.block_on(crate::sources::extras_de_console(&client, &mut g));
            println!("{nome} [{}] meta={} ({} criticas) usuarios={} | comunidade {} {}% de {} | jogadores {:?} | hltb={:?} | conquistas={}", g.plataforma, g.metacritic, g.meta_criticas, g.meta_usuarios, g.reviews, g.reviews_pct, g.reviews_total, g.jogadores, g.hltb, g.achievements_total);
        }
    }
}


#[cfg(test)]
mod aot2 {
    /// O que cada versão do Attack on Titan 2 do catálogo recebe: Steam ou LaunchBox. SÓ LÊ.
    #[test]
    #[ignore = "lê o catálogo e os índices desta máquina"]
    fn attack_on_titan_2() {
        let raiz = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Vitrine");
        let steam = crate::steam::Index::parse(&std::fs::read(crate::steam::Index::cache_path(&raiz)).unwrap()).unwrap();
        let lb = super::Indice::load(&raiz).unwrap();
        for (t, p) in [("Attack on Titan 2 – Final Battle [All DLCs + MULTi9] - [DODI Repack]", ""), ("Attack on Titan 2: Final Battle + All DLCs", ""), ("Attack on Titan 2 Build 19112019", ""),
                       ("A.O.T. 2 / Attack on Titan 2 [EUR/ENG] (v1.00)", "ps4"), ("Attack on Titan 2 Final Battle + 58 DLC [NSZ][RUS (Mod.)/ENG]", "ns")] {
            let limpo = crate::steam::strip_repack_noise(t);
            let appid = steam.find(t);
            let ficha = lb.achar(&limpo, super::plataforma_do_codigo(p)).and_then(|id| super::ficha(&raiz, id)).map(|f| format!("{} [{}] {} capturas", f.nome, f.plataforma, f.capturas.len()));
            println!("{t:.60} | limpo {limpo:?} | steam {appid:?} | launchbox {ficha:?}");
            if let Some(id) = lb.achar(&limpo, super::plataforma_do_codigo(p)) {
                let mut g = crate::sources::ficha_do_launchbox(super::PRIMEIRO_NUMERO + id, super::ficha(&raiz, id).unwrap());
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
                let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build().unwrap();
                rt.block_on(crate::sources::extras_de_console(&client, &mut g));
                println!("   -> resumo {} letras · fundo {} · {} · meta {} · hltb {:?} · conquistas {}", g.description.len(), !g.fundo.is_empty(), g.release, g.metacritic, g.hltb, g.achievements_total);
            }
        }
    }
}
