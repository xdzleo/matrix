//! Instalar repacks (FitGirl, DODI e afins) pelo controle, sem tela de setup.
//!
//! A RECEITA VEM DO FORK DO HYDRA (`Hydra-xbox-steam`, `services/installer`),
//! onde foi verificada num repack de verdade (Solo Leveling, FitGirl, Inno
//! 5.5.1.ee2) e no instalador offline do GOG:
//!
//! - a FAMÍLIA vem do binário, não do nome: "setup.exe" pode ser qualquer
//!   coisa. Só o que é reconhecido roda em silêncio; o resto não roda sozinho;
//! - Inno: `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /LOG= /DIR=`;
//! - sucesso é o código 0/3010/1641 OU o log dizendo
//!   `Installation process succeeded` (o setup do GOG instala e morre depois);
//! - a pasta do jogo é a linha `Directory for uninstall files:` do log;
//! - apagar o que foi baixado tem travas próprias, e na dúvida NÃO apaga.
//!
//! O QUE É DESTA CASA, no espírito do HatchZip: o repack não precisa ficar
//! inteiro no disco até o fim. O instalador lê os `.bin` em ordem; quando ele
//! já está firme no próximo e largou o anterior há um tempo, o anterior sai.
//! Quem está usando cada arquivo vem do Gerenciador de Reinicialização do
//! Windows, que pergunta ao sistema sem abrir o arquivo — abrir para testar
//! poderia negar o acesso ao próprio instalador no mesmo instante.
//!
//! O RISCO, ESCOLHIDO E ESCRITO: se o instalador falhar depois que partes já
//! saíram, o repack precisa ser baixado de novo. A tela diz isso.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

/* ------------------------------------------------------------------ */
/* Família do instalador                                              */
/* ------------------------------------------------------------------ */

/* TODO TIPO DE INSTALADOR RODA SEM NINGUÉM CLICAR. A família vem do binário (nunca
 * do nome: "setup.exe" pode ser qualquer coisa) e decide os argumentos calados. O
 * que sobra — família sem modo calado, ou que não obedeceu a ele — roda o assistente
 * inteiro numa área de trabalho invisível, com o piloto respondendo as telas (ver
 * `piloto.rs`). Autoextraíveis e imagens de disco são abertos primeiro, e o que
 * está dentro passa pelo mesmo caminho. */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Familia {
    Inno,
    Nsis,
    Msi,
    InstallShield,
    AdvancedInstaller,
    /// O "Burn" do WiX: um pacote que instala MSIs.
    Burn,
    Wise,
    SetupFactory,
    InstallAware,
    /// O InstallBuilder da BitRock.
    InstallBuilder,
    Install4j,
    /// O Install Creator da Clickteam (muito jogo indie e de fã).
    Clickteam,
    /// O Squirrel (o Squirrel.Windows e o Clowd.Squirrel) de apps .NET e Electron, como o
    /// Mudlet: instala na pasta do usuário, sem perguntar nada, e não aceita outra pasta.
    Squirrel,
    /// O Velopack, sucessor do Squirrel (o osu!): aceita a pasta.
    Velopack,
    /// Autoextraível do 7-Zip.
    Sfx7z,
    /// Autoextraível do WinRAR.
    SfxRar,
    /// O IExpress do próprio Windows (`wextract`).
    IExpress,
    /// Imagem de disco (`.iso`): montada, instalada de dentro e desmontada.
    Imagem,
    Desconhecida,
}

impl Familia {
    /// Autoextraível: os arquivos saem numa pasta, e depois se vê o que eles são.
    pub fn extrai(self) -> bool {
        matches!(self, Familia::Sfx7z | Familia::SfxRar | Familia::IExpress)
    }

    /// Quem instala de verdade é o serviço do Windows Installer, fora do job do piloto.
    fn pelo_windows_installer(self) -> bool {
        matches!(self, Familia::Msi | Familia::InstallShield | Familia::AdvancedInstaller | Familia::Burn)
    }
}

/// As assinaturas moram no começo do executável.
const CABECA: usize = 8 * 1024 * 1024;

/// O que o binário diz de si.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exame {
    pub familia: Familia,
    /// O nome, a descrição ou o manifesto dizem "setup" ou "instalador", mesmo sem
    /// família conhecida.
    pub cara_de_instalador: bool,
    /// Autoextraível que roda um programa depois de extrair (o `RunProgram` do 7-Zip):
    /// é o embrulho de um instalador, e não um pacote de arquivos.
    pub roda_programa: bool,
    /// Executável de 16 bits (Windows 3.1) ou de DOS: o Windows de 64 bits não roda, a não
    /// ser os poucos que ele mesmo troca por um de 32 (o InstallShield 5, o Setup antigo da
    /// Microsoft: a lista `NtVdm64` do registro).
    pub dezesseis_bits: bool,
}

/// A família pelo binário. `Desconhecida` não recebe argumento nenhum: roda o
/// assistente, respondido pelo piloto.
pub fn familia(caminho: &Path) -> Familia {
    examinar(caminho).familia
}

/// "setup", "install", "instalador" no nome. Desinstalador nunca.
pub fn nome_de_instalador(nome: &str) -> bool {
    let n = nome.to_lowercase();
    (n.contains("setup") || n.contains("instal")) && !recusado(&n)
}

/// As seções do executável e onde termina a última: o que vem depois (a "cauda") é
/// onde os empacotadores guardam a carga.
struct Pe {
    secoes: Vec<[u8; 8]>,
    fim_das_secoes: u64,
}

fn ler_pe(cabeca: &[u8]) -> Option<Pe> {
    let u16_em = |o: usize| cabeca.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_em = |o: usize| cabeca.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let pe = u32_em(0x3C)? as usize;
    if cabeca.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let quantas = u16_em(pe + 6)? as usize;
    let tabela = pe + 24 + u16_em(pe + 20)? as usize;
    let mut secoes = Vec::new();
    let mut fim = 0u64;
    for i in 0..quantas.min(96) {
        let s = tabela + i * 40;
        let nome: [u8; 8] = cabeca.get(s..s + 8)?.try_into().ok()?;
        let (tamanho, ponteiro) = (u32_em(s + 16)? as u64, u32_em(s + 20)? as u64);
        if ponteiro > 0 {
            fim = fim.max(ponteiro + tamanho);
        }
        secoes.push(nome);
    }
    Some(Pe { secoes, fim_das_secoes: fim })
}

fn utf16(texto: &str) -> Vec<u8> {
    texto.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Um valor do recurso de versão (`StringFileInfo`, em UTF-16): a chave, o alinhamento
/// em zeros e o valor até o zero final.
fn texto_da_versao(cabeca: &[u8], chave: &str) -> Option<String> {
    let mut agulha = utf16(chave);
    agulha.extend([0, 0]);
    let mut i = memchr::memmem::find(cabeca, &agulha)? + agulha.len();
    for _ in 0..2 {
        if cabeca.get(i..i + 2) == Some(&[0, 0]) {
            i += 2;
        }
    }
    let mut valor = Vec::new();
    while let Some(par) = cabeca.get(i..i + 2) {
        let c = u16::from_le_bytes([par[0], par[1]]);
        if c == 0 || valor.len() >= 128 {
            break;
        }
        valor.push(c);
        i += 2;
    }
    let s = String::from_utf16_lossy(&valor);
    (!s.trim().is_empty()).then_some(s)
}

/// O manifesto se apresenta como instalador (o do Clickteam é "InstallProgram").
fn manifesto_de_instalador(cabeca: &[u8]) -> bool {
    let Some(i) = memchr::memmem::find(cabeca, b"<assemblyIdentity") else { return false };
    let trecho = String::from_utf8_lossy(&cabeca[i..(i + 2048).min(cabeca.len())]);
    let nome = trecho.split("name=\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or("");
    let descricao = trecho.split("<description>").nth(1).and_then(|r| r.split('<').next()).unwrap_or("");
    nome_de_instalador(nome) || nome_de_instalador(descricao)
}

/// O exame lê o começo do arquivo e o começo da cauda, nada mais.
pub fn examinar(caminho: &Path) -> Exame {
    use std::io::{Read, Seek, SeekFrom};
    let nome = caminho.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut exame = Exame { familia: Familia::Desconhecida, cara_de_instalador: nome_de_instalador(&nome), roda_programa: false, dezesseis_bits: false };
    let ext = caminho.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if ext == "msi" || ext == "iso" {
        exame.familia = if ext == "msi" { Familia::Msi } else { Familia::Imagem };
        exame.cara_de_instalador = true;
        return exame;
    }
    let Ok(mut arquivo) = std::fs::File::open(caminho) else { return exame };
    let mut cabeca = Vec::with_capacity(CABECA);
    if (&mut arquivo).take(CABECA as u64).read_to_end(&mut cabeca).is_err() || cabeca.len() < 0x40 || &cabeca[..2] != b"MZ" {
        return exame;
    }
    let pe = ler_pe(&cabeca);
    // Sem cabeçalho PE: o "NE" do Windows 3.1 (ou o "LE"/"LX" de outros), ou DOS puro.
    exame.dezesseis_bits = pe.is_none();
    let mut cauda = Vec::new();
    if let Some(inicio) = pe.as_ref().map(|p| p.fim_das_secoes).filter(|&f| f > 0) {
        if arquivo.seek(SeekFrom::Start(inicio)).is_ok() {
            let _ = (&mut arquivo).take(64 * 1024).read_to_end(&mut cauda);
        }
    }
    // Quem manda é a casca de fora. Um instalador embrulhado por outro (um setup dentro
    // de um 7-Zip, de um IExpress) aparece cru no meio da carga, com os textos dele: as
    // marcas valem no próprio executável (código e recursos, antes da cauda) e no
    // começo da cauda, nunca no meio dela.
    // Sem seções legíveis, o arquivo inteiro faz as vezes das duas.
    let fim = pe.as_ref().map(|p| p.fim_das_secoes as usize).filter(|&f| f > 0);
    let imagem = &cabeca[..fim.map_or(cabeca.len(), |f| f.min(cabeca.len()))];
    let comeco_da_cauda: &[u8] = if fim.is_some() { &cauda[..cauda.len().min(4096)] } else { &cabeca };
    let tem = |agulha: &str| memchr::memmem::find(imagem, agulha.as_bytes()).is_some();
    let tem16 = |agulha: &str| memchr::memmem::find(imagem, &utf16(agulha)).is_some();
    let na_cauda = |agulha: &[u8]| memchr::memmem::find(comeco_da_cauda, agulha).is_some();
    let secao = |nome: &[u8]| pe.as_ref().is_some_and(|p| p.secoes.iter().any(|s| s.starts_with(nome)));
    const SETE_Z: &[u8] = b"7z\xBC\xAF\x27\x1C";
    const CONFIG_7Z: &[u8] = b";!@Install@!UTF-8!";
    exame.familia = if cauda.starts_with(b"wwgT)H") {
        Familia::Clickteam
    } else if cauda.starts_with(SETE_Z) || cauda.starts_with(CONFIG_7Z) {
        // A configuração do módulo instalador do 7-Zip vem antes do arquivo: com
        // `RunProgram`, ele extrai para a pasta temporária e roda o setup de dentro.
        if cauda.starts_with(CONFIG_7Z) {
            let fim = memchr::memmem::find(&cauda, b";!@InstallEnd@!").unwrap_or(cauda.len());
            let conf = String::from_utf8_lossy(&cauda[..fim]);
            exame.roda_programa = conf.contains("RunProgram") || conf.contains("ExecuteFile");
        }
        Familia::Sfx7z
    } else if cauda.starts_with(b"Rar!\x1a\x07") {
        // O roteiro do autoextraível do WinRAR é o comentário, cru no começo do arquivo (no
        // RAR5): uma linha `Setup=` roda o instalador de dentro depois de extrair.
        let roteiro = cauda[..cauda.len().min(4096)].to_ascii_lowercase();
        exame.roda_programa = memchr::memmem::find_iter(&roteiro, b"setup=")
            .any(|i| i == 0 || roteiro[i - 1] == b'\n' || roteiro[..i].ends_with(b"cmt"));
        Familia::SfxRar
    } else if na_cauda(b"\xEF\xBE\xAD\xDENullsoftInst") {
        // O primeiro cabeçalho do NSIS abre a cauda.
        Familia::Nsis
    } else if secao(b".wixburn") {
        Familia::Burn
    } else if tem16("WEXTRACT.EXE") || (tem16("RUNPROGRAM") && tem16("POSTRUNPROGRAM")) {
        // Os nomes dos recursos do IExpress vêm antes do gabinete, que mora nos recursos
        // e pode trazer outro instalador cru.
        Familia::IExpress
    } else if tem("Inno Setup Setup Data") || tem("JR.Inno.Setup") || na_cauda(b"Inno Setup Setup Data") {
        Familia::Inno
    } else {
        primeira_marca(&cabeca)
    };
    if exame.familia != Familia::Desconhecida {
        exame.cara_de_instalador = true;
    } else if !exame.cara_de_instalador {
        exame.cara_de_instalador = ["FileDescription", "ProductName", "OriginalFilename", "InternalName"]
            .iter()
            .filter_map(|chave| texto_da_versao(imagem, chave))
            .any(|v| nome_de_instalador(&v))
            || manifesto_de_instalador(imagem);
    }
    exame
}

/// As famílias que só se dizem num texto do executável: (família, texto, em ASCII, em UTF-16).
const MARCAS: &[(Familia, &str, bool, bool)] = &[
    (Familia::InstallShield, "InstallShield", true, true),
    (Familia::AdvancedInstaller, "Advanced Installer", true, true),
    (Familia::AdvancedInstaller, "Caphyon", false, true),
    (Familia::InstallAware, "InstallAware", true, true),
    (Familia::SetupFactory, "Setup Factory", true, true),
    (Familia::SetupFactory, "Indigo Rose", false, true),
    (Familia::Wise, "Wise Installation", true, true),
    (Familia::Wise, "WiseMain", true, false),
    (Familia::InstallBuilder, "InstallBuilder", true, true),
    (Familia::InstallBuilder, "BitRock", false, true),
    (Familia::Install4j, "install4j", true, false),
    // A pasta temporária do `Setup.exe` (o do Clowd.Squirrel é "SquirrelClowdTemp").
    (Familia::Squirrel, "\\SquirrelTemp", false, true),
    (Familia::Squirrel, "SquirrelClowdTemp", false, true),
    (Familia::Velopack, "Velopack Setup", true, false),
];

/// A marca que aparece primeiro no arquivo: a da casca vem no código e nos recursos dela,
/// antes da carga, onde um instalador embrulhado traria a dele.
fn primeira_marca(cabeca: &[u8]) -> Familia {
    MARCAS
        .iter()
        .flat_map(|&(familia, texto, ascii, largo)| {
            let em_ascii = ascii.then(|| memchr::memmem::find(cabeca, texto.as_bytes())).flatten();
            let em_utf16 = largo.then(|| memchr::memmem::find(cabeca, &utf16(texto))).flatten();
            em_ascii.into_iter().chain(em_utf16).map(move |onde| (onde, familia))
        })
        .min_by_key(|&(onde, _)| onde)
        .map_or(Familia::Desconhecida, |(_, familia)| familia)
}

/// Repack da DODI: `data*.doi` ao lado do instalador. Reconhecido pelo formato, não
/// pelo nome da pasta, como no fork do Hydra (`installer/dodi.ts`).
pub fn e_dodi(setup: &Path) -> bool {
    !arquivos_dodi(setup).is_empty()
}

/// `data1.doi`, `data2.doi`... em ordem natural. Os outros `.doi` (a trilha
/// sonora, por exemplo) são componentes opcionais e ficam de fora.
///
/// OS REPACKS MAIS ANTIGOS DA DODI USAM `data1.dd`: mesmo FreeArc, outra
/// extensão (medido no Attack on Titan 2: caiu no setup silencioso e ficou
/// parado na tela dela, sem porcentagem). Como `.dd` é um nome qualquer, só vale
/// com a assinatura do FreeArc no começo.
fn arquivos_dodi(setup: &Path) -> Vec<PathBuf> {
    let Some(pasta) = setup.parent() else { return Vec::new() };
    let Ok(entradas) = std::fs::read_dir(pasta) else { return Vec::new() };
    let numerado = |n: &str, cauda: &str| {
        n.strip_prefix("data").and_then(|r| r.strip_suffix(cauda)).is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut lista: Vec<PathBuf> = entradas
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            numerado(&n, ".doi") || (numerado(&n, ".dd") && e_freearc(p))
        })
        .collect();
    lista.sort_by_cached_key(|p| chave_natural(&p.file_name().unwrap_or_default().to_string_lossy()));
    lista
}

/* ------------------------------------------------------------------ */
/* DODI pelo caminho direto                                           */
/* ------------------------------------------------------------------ */

/* O SETUP DA DODI NÃO INSTALA EM SILÊNCIO: é Inno por fora, mas abre uma tela
 * própria que ignora `/VERYSILENT` e espera para sempre (medido no Hollow Knight
 * da DODI: 12 min parado, nem clique nem tecla). O conteúdo está em arquivos
 * FreeArc comuns, e o fork do Hydra (`installer/dodi.ts`) mostrou o caminho:
 * chamar o `unarc.dll` direto.
 *
 * O `unarc.dll` é GPL e NÃO vem com a Vitrine. Ele está dentro do próprio
 * `Setup.exe`, junto com o `arc.ini` e os descompactadores externos (srep, lolz,
 * xtool); o innoextract os tira de lá sem rodar o setup. Como o `unarc.dll` é de
 * 32 bits, quem o carrega é o `unarc_host.exe`, um processo à parte.
 *
 * IGUAL AO HATCHZIP, que não lê FreeArc: o disco nunca precisa de mais que o
 * espaço do jogo. O `.doi` que não vai ser instalado (a trilha sonora) sai antes
 * de começar; o que está sendo lido devolve ao disco, enquanto é lido, o trecho
 * que já ficou para trás (arquivo esparso do NTFS: `FSCTL_SET_ZERO_DATA` desaloca
 * o começo); e cada `.doi` sai inteiro quando termina. O risco é o mesmo das
 * partes `.bin`: se a instalação falhar no meio, o repack precisa ser baixado de
 * novo. */

/// Quanto fica para trás da posição de leitura antes de ser liberado. O FreeArc
/// lê o índice no fim do arquivo e depois os blocos em ordem; a margem cobre o
/// que estiver em trânsito entre o descompactador e os auxiliares.
const MARGEM_LEITURA: u64 = 32 << 20;
/// De quanto em quanto liberar: uma chamada por passo, não por evento.
const PASSO_LIBERAR: u64 = 16 << 20;
/// O arquivo da vez só é gasto por dentro com menos que isto livre no disco.
const APERTADO: u64 = 8 << 30;

/* O ARQUIVO DA VEZ SÓ É GASTO SE FALTAR DISCO. Liberar o começo dele enquanto era lido valia
 * para todo mundo, e quem desligava o PC no meio perdia o download: a continuação lê o arquivo
 * do começo, que já eram zeros. Com espaço sobrando ele fica inteiro até o fim. */
fn falta_disco(arquivo: &Path, destino: &Path) -> bool {
    arquivo.components().next() == destino.components().next()
        && crate::download::livre_no_volume(destino).is_some_and(|livre| livre < APERTADO)
}

/// O desempacotador de uma abertura anterior que trabalhou nestes arquivos: a pasta de trabalho
/// dele, e se chegou ao fim. Elevado, ele não morre com a Tungsten: continua sozinho.
fn desempacotador_de_antes(temporaria: &Path, arquivos: &[PathBuf]) -> Vec<(PathBuf, bool)> {
    let texto = |p: &Path| p.to_string_lossy().to_lowercase();
    let nossos: Vec<String> = arquivos.iter().map(|a| texto(a)).collect();
    let Ok(entradas) = std::fs::read_dir(temporaria) else { return Vec::new() };
    entradas
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("vitrine-dodi-"))
        .filter_map(|e| {
            let diario = std::fs::read_to_string(e.path().join("progresso.jsonl")).ok()?;
            let (mut daqui, mut fim) = (false, false);
            for linha in diario.lines() {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(linha) else { continue };
                match v["event"].as_str() {
                    Some("archive") => daqui |= v["path"].as_str().is_some_and(|p| nossos.contains(&texto(Path::new(p)))),
                    Some("done") => fim = true,
                    _ => {}
                }
            }
            daqui.then(|| (e.path(), fim))
        })
        .collect()
}

/// Marca o arquivo como esparso. Antes de o descompactador abrir: aqui o arquivo
/// ainda é só nosso.
fn tornar_esparso(caminho: &Path) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
    use windows::Win32::System::IO::DeviceIoControl;
    let Ok(arquivo) = std::fs::OpenOptions::new().read(true).write(true).open(caminho) else { return false };
    let mut devolvidos = 0u32;
    unsafe { DeviceIoControl(HANDLE(arquivo.as_raw_handle()), FSCTL_SET_SPARSE, None, 0, None, 0, Some(&mut devolvidos), None).is_ok() }
}

/// Devolve ao disco os primeiros `ate` bytes do arquivo. O tamanho do arquivo não
/// muda e o resto continua legível; o que foi liberado passa a ler como zeros.
fn liberar_ate(caminho: &Path, ate: u64) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Ioctl::{FILE_ZERO_DATA_INFORMATION, FSCTL_SET_ZERO_DATA};
    use windows::Win32::System::IO::DeviceIoControl;
    // Compartilha tudo: o descompactador está com o arquivo aberto agora.
    let Ok(arquivo) = std::fs::OpenOptions::new().write(true).share_mode(7).open(caminho) else { return false };
    let faixa = FILE_ZERO_DATA_INFORMATION { FileOffset: 0, BeyondFinalZero: ate as i64 };
    let mut devolvidos = 0u32;
    unsafe {
        DeviceIoControl(
            HANDLE(arquivo.as_raw_handle()),
            FSCTL_SET_ZERO_DATA,
            Some(&faixa as *const _ as *const _),
            std::mem::size_of::<FILE_ZERO_DATA_INFORMATION>() as u32,
            None,
            0,
            Some(&mut devolvidos),
            None,
        )
        .is_ok()
    }
}

/// Até onde liberar, dado o que já foi lido: nunca a margem final, sempre em MB
/// inteiros, e só quando andou um passo desde a última vez.
fn proxima_liberacao(lido: u64, liberado: u64) -> Option<u64> {
    let alvo = lido.checked_sub(MARGEM_LEITURA)? & !((1 << 20) - 1);
    (alvo >= liberado + PASSO_LIBERAR).then_some(alvo)
}

/* ------------------------------------------------------------------ */
/* FitGirl pelo caminho direto                                        */
/* ------------------------------------------------------------------ */

/* O SETUP DA FITGIRL TAMBÉM NÃO SERVE EM SILÊNCIO: ele marca por padrão
 * componentes que BAIXA da internet (Visual C++, .NET) numa página do
 * assistente que o modo silencioso pula, e aborta quando o arquivo não chega
 * (medido no 9 Monkeys of Shaolin: "vc_redist.x86.exe does not exist", 11 ms
 * depois de começar). E esses componentes nunca valem nada aqui. Os `fg-NN.bin`
 * são FreeArc comuns, como os `.doi` da DODI, desempacotados pelo mesmo
 * `unarc.dll` que vem dentro do `setup.exe` — o mesmo caminho direto. */

/// Partes principais da FitGirl: `fg-01.bin`, `fg-02.bin`...
fn principal_fitgirl(nome: &str) -> bool {
    let n = nome.to_ascii_lowercase();
    n.len() > 7 && n.starts_with("fg-") && n.ends_with(".bin") && n[3..n.len() - 4].bytes().all(|b| b.is_ascii_digit())
}

/// Idioma ou conteúdo escolhido no download (`fg-selective-english.bin`): se veio, entra.
fn selecionavel_fitgirl(nome: &str) -> bool {
    let n = nome.to_ascii_lowercase();
    n.starts_with("fg-selective-") && n.ends_with(".bin")
}

/// Bônus (`fg-optional-bonus.bin`, trilha sonora): fica de fora, como os `.doi` opcionais.
fn opcional_fitgirl(nome: &str) -> bool {
    let n = nome.to_ascii_lowercase();
    n.starts_with("fg-optional-") && n.ends_with(".bin")
}

fn e_freearc(caminho: &Path) -> bool {
    use std::io::Read;
    let mut cabeca = [0u8; 4];
    std::fs::File::open(caminho).and_then(|mut f| f.read_exact(&mut cabeca)).is_ok() && &cabeca == b"ArC\x01"
}

/// Os `.bin` da FitGirl a desempacotar, em ordem: principais, depois os
/// escolhidos. Vazio se não é FitGirl ou se alguma parte não é FreeArc (aí
/// vale o setup).
fn arquivos_fitgirl(setup: &Path) -> Vec<PathBuf> {
    let Some(pasta) = setup.parent() else { return Vec::new() };
    let Ok(entradas) = std::fs::read_dir(pasta) else { return Vec::new() };
    let todos: Vec<PathBuf> = entradas.flatten().map(|e| e.path()).collect();
    let nome = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut principais: Vec<PathBuf> = todos.iter().filter(|p| principal_fitgirl(&nome(p))).cloned().collect();
    let mut escolhidos: Vec<PathBuf> = todos.iter().filter(|p| selecionavel_fitgirl(&nome(p))).cloned().collect();
    if principais.is_empty() { return Vec::new(); }
    principais.sort_by_cached_key(|p| chave_natural(&nome(p)));
    escolhidos.sort_by_cached_key(|p| chave_natural(&nome(p)));
    principais.extend(escolhidos);
    if !principais.iter().all(|p| e_freearc(p)) { return Vec::new(); }
    principais
}

/// Repack da FitGirl que o caminho direto sabe desempacotar.
pub fn e_fitgirl(setup: &Path) -> bool {
    !arquivos_fitgirl(setup).is_empty()
}

/* ------------------------------------------------------------------ */
/* Os outros repacks de FreeArc                                       */
/* ------------------------------------------------------------------ */

/* MUITOS REPACKS SÃO A MESMA RECEITA COM OUTROS NOMES: um setup de Inno que traz o `unarc.dll` e, ao
 * lado, arquivos FreeArc (`data1.arc`, `game-01.bin`, `setup-1.pak`...). Vale o CONTEÚDO, nunca o nome
 * de quem fez.
 *
 * COMO NINGUÉM DISSE O QUE É OPCIONAL, só entra o que não deixa dúvida: uma série numerada sem
 * buracos (ou um arquivo só), todos os índices abertos, um executável de jogo entre o que vai sair e
 * nada grande ao lado que não se saiba ler. Qualquer outra coisa é do instalador do repack, como
 * antes. E aqui nada do repack é gasto antes de o jogo estar inteiro e conferido: se algo não bater, o
 * instalador dele ainda tem tudo. */

/// Extensões que pedem mais uma etapa depois de desempacotar: correções e fluxos pela metade.
const PEDE_ETAPA: &[&str] = &["fgpack", "x5", "hdiff", "xdelta", "xdelta3", "vcdiff", "bsdiff", "srep", "pcf"];
/// O que costuma vir ao lado e não é parte do jogo.
const AO_LADO: &[&str] = &["txt", "nfo", "url", "md5", "sfv", "jpg", "jpeg", "png", "ico", "pdf", "mp3", "mp4", "html", "torrent"];

/// Um roteiro que o instalador rodaria no fim. Muito jogo traz o seu `.bat` (o Teeworlds abre a pasta de
/// configuração com um): só conta o que está na pasta de trabalho do repack ou diz que termina a instalação.
fn roteiro_do_repack(caminho: &str) -> bool {
    let n = caminho.to_lowercase();
    let Some(tronco) = n.strip_suffix(".bat").or_else(|| n.strip_suffix(".cmd")) else { return false };
    let (pasta, nome) = tronco.rsplit_once('/').unwrap_or(("", tronco));
    matches!(pasta, "work" | "tmp" | "temp") || ["patch", "unpack", "extract", "decode", "decomp", "rebuild", "restore", "setup", "install", "convert"].iter().any(|p| nome.contains(p))
}

/// São uma série só (`data1`, `data2`...), com o mesmo começo e a mesma extensão, desde 0 ou 1 e sem
/// buracos? Um arquivo sozinho serve, se o nome não diz que é opcional.
fn serie_inteira(nomes: &[String]) -> bool {
    let partir = |n: &String| {
        let n = n.to_lowercase();
        let (tronco, extensao) = n.rsplit_once('.').map(|(t, e)| (t.to_string(), e.to_string())).unwrap_or((n, String::new()));
        let comeco = tronco.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
        let numero = tronco[comeco.len()..].parse::<u32>().ok();
        (comeco, extensao, numero)
    };
    let partes: Vec<_> = nomes.iter().map(partir).collect();
    let Some((comeco, extensao, _)) = partes.first() else { return false };
    if ["option", "bonus", "select", "lang", "ost", "sound", "extra", "credit", "video"].iter().any(|p| comeco.contains(p)) {
        return false;
    }
    if partes.len() == 1 {
        // `data2` sozinho é o resto de uma série.
        return partes[0].2.is_none_or(|n| n <= 1);
    }
    let mut numeros: Vec<u32> = partes.iter().filter(|p| &p.0 == comeco && &p.1 == extensao).filter_map(|p| p.2).collect();
    numeros.sort_unstable();
    numeros.len() == partes.len() && numeros[0] <= 1 && numeros.windows(2).all(|d| d[1] == d[0] + 1)
}

fn arquivos_de_outros(setup: &Path) -> Vec<PathBuf> {
    outros_com_certeza(setup).unwrap_or_default()
}

fn outros_com_certeza(setup: &Path) -> Option<Vec<PathBuf>> {
    const GRANDE: u64 = 1 << 20;
    let extensao = |p: &Path| p.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let nome = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // Algo grande ao lado que não se sabe o que é? O instalador do repack sabe.
    let estranho = |p: &Path| {
        std::fs::metadata(p).map_or(0, |m| m.len()) >= GRANDE && !AO_LADO.contains(&extensao(p).as_str()) && !e_redistribuivel(&nome(p))
    };
    let mut partes = Vec::new();
    for p in std::fs::read_dir(setup.parent()?).ok()?.flatten().map(|e| e.path()) {
        if p == setup {
            continue;
        }
        if p.is_dir() {
            if !nome(&p).to_lowercase().contains("redist") && std::fs::read_dir(&p).ok()?.flatten().any(|e| e.path().is_dir() || estranho(&e.path()) || e_freearc(&e.path())) {
                return None;
            }
        } else if e_freearc(&p) {
            partes.push(p);
        } else if estranho(&p) {
            return None;
        }
    }
    if !serie_inteira(&partes.iter().map(|p| nome(p)).collect::<Vec<_>>()) || familia(setup) != Familia::Inno {
        return None;
    }
    partes.sort_by_cached_key(|p| chave_natural(&nome(p)));
    let indices = partes.iter().map(|p| crate::freearc::ler(p)).collect::<Option<Vec<_>>>()?;
    let mut vistos = std::collections::HashSet::new();
    let mut tem_jogo = false;
    for (n, _) in indices.iter().flat_map(|i| &i.arquivos) {
        let caminho = Path::new(n);
        // Sai da pasta do jogo, sai duas vezes, ou ainda falta uma etapa nele.
        let fora = n.contains(':') || caminho.has_root() || caminho.components().any(|c| !matches!(c, std::path::Component::Normal(_)));
        if fora || !vistos.insert(n.to_lowercase()) || PEDE_ETAPA.contains(&extensao(caminho).as_str()) || roteiro_do_repack(n) {
            return None;
        }
        tem_jogo |= extensao(caminho) == "exe" && !nao_e_o_jogo(&nome(caminho));
    }
    tem_jogo.then_some(partes)
}

/// Repack de FreeArc que não é da DODI nem da FitGirl, reconhecido pelo conteúdo.
pub fn e_de_outro_repack(setup: &Path) -> bool {
    !e_dodi(setup) && !e_fitgirl(setup) && !arquivos_de_outros(setup).is_empty()
}

/// Os arquivos soltos que o próprio setup põe no jogo (`app`). `Err` se ele também mexe fora da pasta do
/// jogo ou traz um arquivo que as partes trazem: só ele sabe qual vale.
fn soltos_do_setup(innoextract: &Path, setup: &Path, pasta: &Path, indices: &[Option<crate::freearc::Indice>]) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    let chamar = |args: &[&str]| {
        std::process::Command::new(innoextract)
            .args(args)
            .arg(pasta)
            .arg(setup)
            .creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|s| s.status.success())
    };
    let lista = chamar(&["--list", "-d"]).ok_or("a lista do setup deste repack não abriu")?;
    if instala_fora(&String::from_utf8_lossy(&lista.stdout)) {
        return Err("o setup deste repack também instala fora da pasta do jogo".into());
    }
    // Nas ferramentas (`tmp`) o mesmo nome se repete, e vale a última; no jogo, não se adivinha.
    chamar(&["-e", "-q", "-s", "--collisions", "error", "-I", "app", "-d"]).ok_or("o setup deste repack tem mais de um jeito de instalar")?;
    let app = pasta.join("app");
    let das_partes: std::collections::HashSet<String> = indices.iter().flatten().flat_map(|i| &i.arquivos).map(|(n, _)| n.to_lowercase()).collect();
    if arquivos_em(&app).iter().any(|a| das_partes.contains(&a.to_string_lossy().replace('\\', "/").to_lowercase())) {
        return Err("o setup deste repack troca arquivos que as partes trazem".into());
    }
    Ok(app)
}

/// Na lista do innoextract (` - "app\\jogo.exe" (1 MiB)`), algo vai para outro lugar que não o jogo (`app`)
/// nem a pasta temporária do setup (`tmp`)?
fn instala_fora(lista: &str) -> bool {
    lista.lines()
        .filter_map(|l| l.trim_start().strip_prefix("- \"")?.split('"').next())
        .any(|c| !matches!(c.split(['\\', '/']).next().unwrap_or("").to_ascii_lowercase().as_str(), "app" | "tmp"))
}

/// Todo arquivo debaixo desta pasta, com o caminho a partir dela.
fn arquivos_em(raiz: &Path) -> Vec<PathBuf> {
    let (mut achados, mut pilha) = (Vec::new(), vec![raiz.to_path_buf()]);
    while let Some(p) = pilha.pop() {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()) {
            if e.is_dir() { pilha.push(e); } else if let Ok(r) = e.strip_prefix(raiz) { achados.push(r.to_path_buf()); }
        }
    }
    achados
}

/// O jogo inteiro: o que os índices prometeram está no disco, no tamanho certo, e há o que abrir.
/// Depois entram os soltos do setup.
fn fechar_de_outro(indices: &[Option<crate::freearc::Indice>], soltos: &Path, destino: &Path) -> Result<(), String> {
    for (n, tamanho) in indices.iter().flatten().flat_map(|i| &i.arquivos) {
        if std::fs::metadata(destino.join(n)).map(|m| m.len()).ok() != Some(*tamanho) {
            return Err(format!("o repack não deixou {n} como devia"));
        }
    }
    for a in arquivos_em(soltos) {
        let para = destino.join(&a);
        if let Some(pasta) = para.parent() { std::fs::create_dir_all(pasta).map_err(|e| e.to_string())?; }
        std::fs::copy(soltos.join(&a), para).map_err(|e| e.to_string())?;
    }
    executavel(destino).map(|_| ()).ok_or_else(|| "as partes do repack não trazem o jogo".into())
}

/// DODI, FitGirl ou outro repack de FreeArc: vão pelo caminho direto.
pub fn e_direto(setup: &Path) -> bool {
    e_dodi(setup) || e_fitgirl(setup) || e_de_outro_repack(setup)
}

fn arquivos_diretos(setup: &Path) -> Vec<PathBuf> {
    let conhecidos = if e_dodi(setup) { arquivos_dodi(setup) } else { arquivos_fitgirl(setup) };
    if conhecidos.is_empty() { arquivos_de_outros(setup) } else { conhecidos }
}

/// O que veio no download mas o caminho direto não instala.
fn opcionais_diretos(setup: &Path) -> Vec<PathBuf> {
    if e_dodi(setup) { return opcionais_dodi(setup); }
    let Some(pasta) = setup.parent() else { return Vec::new() };
    std::fs::read_dir(pasta)
        .map(|e| e.flatten().map(|e| e.path()).filter(|p| opcional_fitgirl(&p.file_name().unwrap_or_default().to_string_lossy())).collect())
        .unwrap_or_default()
}

/// O setup expande `{app}` e `{tmp}` nos `.ini` dos descompactadores antes de
/// chamá-los (o `CLS.ini` da FitGirl tem `TempPath={app}`); sem o setup, quem
/// expande é a Vitrine, para a pasta de trabalho.
fn expandir_constantes(pasta_ferramentas: &Path, trabalho: &Path) {
    let Ok(entradas) = std::fs::read_dir(pasta_ferramentas) else { return };
    let alvo = trabalho.display().to_string();
    for caminho in entradas.flatten().map(|e| e.path()) {
        if !caminho.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini")) { continue; }
        let Ok(bytes) = std::fs::read(&caminho) else { continue };
        // Latin-1 de ida e volta: o .ini não é necessariamente UTF-8.
        let texto: String = bytes.iter().map(|&b| b as char).collect();
        if !texto.contains("{app}") && !texto.contains("{tmp}") { continue; }
        let novo = texto.replace("{app}", &alvo).replace("{tmp}", &alvo);
        let _ = std::fs::write(&caminho, novo.chars().map(|c| c as u32).map(|c| if c < 256 { c as u8 } else { b'?' }).collect::<Vec<u8>>());
    }
}

/// Os `.doi` que não são `data*.doi`: componentes opcionais que o caminho direto
/// não instala.
fn opcionais_dodi(setup: &Path) -> Vec<PathBuf> {
    let dados = arquivos_dodi(setup);
    let Some(pasta) = setup.parent() else { return Vec::new() };
    std::fs::read_dir(pasta)
        .map(|e| {
            e.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("doi")) && !dados.contains(p))
                .collect()
        })
        .unwrap_or_default()
}

/// O componente em `media`, só se for byte a byte o de `provenance.json`.
fn componente(nome: &str, procedencia: &str) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let exe = std::env::current_exe().ok()?;
    let caminho = exe
        .ancestors()
        .skip(1)
        .take(2)
        .map(|p| p.join("media").join(nome))
        .find(|p| p.is_file())?;
    let esperado: serde_json::Value = serde_json::from_str(procedencia).ok()?;
    let hash = format!("{:x}", Sha256::digest(std::fs::read(&caminho).ok()?));
    (hash == esperado["files"][nome]["sha256"].as_str()?).then_some(caminho)
}

fn innoextract() -> Option<PathBuf> {
    componente("innoextract.exe", include_str!("../vendor/innoextract/provenance.json"))
}

fn unarc_host() -> Option<PathBuf> {
    componente("unarc_host.exe", include_str!("../vendor/unarc-host/provenance.json"))
}

/* O DESCOMPACTADOR DO REPACK PODE PRECISAR DO VISUAL C++ 2013, e sem ele falha
 * calado. Medido no Attack on Titan 2 da DODI: o `xtool.exe` (64 bits) recria os
 * blocos com o `zlibwapi.dll` do repack, que importa o `MSVCR120.dll`; num
 * Windows sem esse runtime o zlib não carrega, o xtool devolve os dados sem
 * recriar e o unarc para em "failed CRC check" no primeiro arquivo do bloco. O
 * setup conta com o redistribuível que ele mesmo instala — e que a Vitrine não
 * roda.
 *
 * O WINDOWS JÁ TRAZ ESSE RUNTIME com outro nome: `msvcr120_clr0400.dll`, a cópia
 * que o .NET 4 usa, com as mesmas funções. Ela vai para a pasta das ferramentas
 * com o nome que o zlib procura — só ali, só quando o sistema não tem o
 * verdadeiro, e a pasta some no fim. Nada é instalado no sistema. */
fn emprestar_runtime(ferramentas: &Path, sistema: &Path) {
    for versao in ["100", "120"] {
        let nome = format!("msvcr{versao}.dll");
        if ferramentas.join(&nome).exists() || sistema.join(&nome).exists() {
            continue;
        }
        let do_clr = sistema.join(format!("msvcr{versao}_clr0400.dll"));
        if do_clr.is_file() {
            let _ = std::fs::copy(do_clr, ferramentas.join(&nome));
        }
    }
}

/// `C:\Windows\System32`: a Vitrine é de 64 bits, então é a pasta de 64 bits.
fn pasta_do_sistema() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32")
}

/// A Vitrine tem com o que instalar pelo caminho direto (DODI e FitGirl)?
pub fn direto_disponivel() -> bool {
    innoextract().is_some() && unarc_host().is_some()
}

/* A ETAPA QUE SÓ O SETUP FAZ. Alguns repacks deixam no destino um pacote e uma correção (HDiffPatch)
 * que o instalador deles ainda aplica depois de desempacotar. O caminho direto parava antes disso, as
 * partes já tinham saído e o jogo ia para a biblioteca sem os sons e os carros: o Burnout Paradise
 * ficava para sempre na tela de carregar. */
const CORRECAO: &[&[u8]] = &[b"HDIFF13", b"HDIFF19"];

/// Entre as ferramentas do setup há uma que aplica correções: nada do repack sai antes do fim.
fn traz_etapa_final(ferramentas: &Path) -> bool {
    std::fs::read_dir(ferramentas).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() < 64 << 20))
        .filter_map(|p| std::fs::read(p).ok())
        .any(|t| CORRECAO.iter().any(|c| memchr::memmem::find(&t, c).is_some()))
}

/// O que ficou por aplicar no jogo desempacotado: a correção, pelo começo dela, ou o pacote, pelo nome.
fn etapa_por_fazer(destino: &Path) -> Option<PathBuf> {
    use std::io::Read;
    let pendente = |p: &Path| {
        let nome = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let mut cabeca = [0u8; 7];
        nome.ends_with(".fgpack") || nome.contains(".fgpack.")
            || std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut cabeca)).is_ok() && CORRECAO.contains(&&cabeca[..])
    };
    let mut pastas = vec![destino.to_path_buf()];
    for nivel in 0..2 {
        let mut dentro = Vec::new();
        for p in pastas.iter().filter_map(|p| std::fs::read_dir(p).ok()).flat_map(|e| e.flatten().map(|e| e.path())) {
            if p.is_dir() { dentro.push(p); } else if pendente(&p) { return Some(p); }
        }
        if nivel == 0 { pastas = dentro; }
    }
    None
}
/* A MESMA ETAPA, VISTA ANTES DE DESEMPACOTAR. Descobri-la só no fim custava uma instalação inteira:
 * o caminho direto desempacotava tudo, via a sobra, apagava o que fez e chamava o setup, que
 * desempacotava tudo outra vez. O índice de cada parte já traz os nomes (ver `freearc`):
 * - `.fgpack`: o pacote que o instalador ainda junta ou abre;
 * - só na FitGirl, `X.x5`: a correção que refaz o arquivo `X`, a qualquer profundidade (a busca no
 *   disco só desce uma pasta, e o jogo passava por pronto com os arquivos errados);
 * - só na FitGirl, um `.bat` na pasta `work`: o roteiro que o setup roda no fim. No AI: The Somnium Files são
 *   uns 1.250 comandos, um por arquivo do jogo. */
fn etapa_no_indice(indice: &crate::freearc::Indice, fitgirl: bool) -> Option<&str> {
    indice.arquivos.iter().map(|(n, _)| n.as_str()).find(|n| {
        let n = n.to_ascii_lowercase();
        n.ends_with(".fgpack") || n.contains(".fgpack.")
            || fitgirl && (n.ends_with(".x5") || n.starts_with("work/") && n.ends_with(".bat"))
    })
}

/// O primeiro arquivo do repack que só o setup dele sabe terminar; `None` se não há (ou se o
/// índice não abriu: aí vale a conferência do fim, como sempre).
fn pede_o_setup(setup: &Path, destino: &Path) -> Option<String> {
    let fitgirl = e_fitgirl(setup);
    let indices: Vec<_> = arquivos_diretos(setup).iter().map(|a| crate::freearc::ler(a)).collect();
    let sobra = indices.iter().flatten().find_map(|i| etapa_no_indice(i, fitgirl).map(str::to_string));
    sobra.filter(|_| de_outro(destino) || etapa_daqui(&indices, fitgirl, livre_para(destino).unwrap_or(0)).is_none())
}

/// Há na pasta algo que a etapa final não pôs ali. Ela apaga a pasta ao recomeçar, e por isso só trabalha
/// numa que nasceu vazia.
fn de_outro(destino: &Path) -> bool {
    !vazia(destino) && !crate::etapa_final::por_terminar(destino)
}

fn livre_para(destino: &Path) -> Option<u64> {
    #[cfg(test)]
    if let Some(n) = ensaio::livre(destino) {
        return Some(n);
    }
    crate::download::livre_no_volume(destino)
}

fn memoria_para(_destino: &Path) -> u64 {
    #[cfg(test)]
    if let Some(n) = ensaio::memoria(_destino) {
        return n;
    }
    let (usada, memoria) = crate::processos::memoria_total();
    memoria.saturating_sub(usada)
}

/// Um processo que acabou de cair ainda segura arquivos por um instante.
fn apagar_pasta(pasta: &Path) {
    for _ in 0..40 {
        if std::fs::remove_dir_all(pasta).is_ok() || !pasta.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// Para o desempacotador e só volta quando ele e os filhos largaram o repack: depois daqui a pasta é
/// apagada e quem escreve nela pode ser o setup.
fn parar_e_esperar(filho: &Processo, ceder: &Path, arquivos: &[PathBuf]) {
    let mut recado = ceder.as_os_str().to_os_string();
    recado.push(".parar");
    let _ = std::fs::write(recado, b"");
    filho.matar();
    while filho.esperar(250).is_none() {}
    for _ in 0..40 {
        if !arquivos.iter().any(|a| em_uso(a) == Some(true)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// A última etapa, quando é das que se sabe fazer aqui (ver `etapa_final`) e há disco para ela com o
/// repack inteiro ao lado: ele só sai depois de cada arquivo do jogo conferido.
fn etapa_daqui(indices: &[Option<crate::freearc::Indice>], fitgirl: bool, livre: u64) -> Option<crate::etapa_final::Plano> {
    indices.iter().flatten().find_map(|i| etapa_no_indice(i, fitgirl)).filter(|_| fitgirl)?;
    let plano = crate::etapa_final::reconhecer(indices)?;
    let aberto: u64 = indices.iter().flatten().map(|i| i.aberto()).sum();
    (livre >= aberto.saturating_add(plano.a_mais).saturating_add(APERTADO)).then_some(plano)
}

/* PARTES LADO A LADO. O `unarc.dll` abre uma de cada vez, e muitas usam um núcleo só (ver
 * `native/unarc-host/src/lanes.rs`). Medido no AI: The Somnium Files, num Ryzen de 8 núcleos: a parte
 * do áudio leva 70 s em um núcleo, a maior 29 s em três, e a memória não passa de 2,2 GB. Três
 * faixas cabem; antes de começar cada parte, o desempacotador ainda confere a memória livre. */
const FAIXAS: usize = 3;
/// Com oito núcleos ou mais, uma quarta: num repack com dois idiomas, três faixas ficavam só com áudio
/// (um núcleo cada), e a parte principal esperava uma delas acabar.
const FAIXAS_LARGO: usize = 4;
const NUCLEOS_LARGO: usize = 8;
/// Memória livre para abrir mais de uma faixa.
const MEMORIA_LIVRE: u64 = 8 << 30;
/// Instalações pelo caminho direto agora: com outra andando, cada uma fica com uma faixa só.
static DIRETAS: AtomicU32 = AtomicU32::new(0);
struct Direta(u32);
impl Direta {
    fn comecar() -> Self {
        Self(DIRETAS.fetch_add(1, Ordering::AcqRel))
    }
}
impl Drop for Direta {
    fn drop(&mut self) {
        DIRETAS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Quantas faixas esta instalação pode usar. UMA, COMO SEMPRE FOI, sempre que algo não é certo: um
/// índice que não abriu, duas partes que escrevem o mesmo arquivo (vale a última, e a ordem
/// importa), disco sem lugar para o jogo com o repack inteiro ao lado, pouca memória, outra
/// instalação andando.
fn faixas(indices: &[Option<crate::freearc::Indice>], livre: u64, memoria: u64, sozinha: bool, nucleos: usize) -> usize {
    if indices.len() < 2 || !sozinha || memoria < MEMORIA_LIVRE {
        return 1;
    }
    let mut vistos = std::collections::HashSet::new();
    let mut aberto = 0u64;
    for indice in indices {
        let Some(indice) = indice else { return 1 };
        aberto = aberto.saturating_add(indice.aberto());
        if !indice.arquivos.iter().all(|(n, _)| vistos.insert(n.to_lowercase())) {
            return 1;
        }
    }
    if livre < aberto.saturating_add(APERTADO) { 1 } else {
        (if nucleos >= NUCLEOS_LARGO { FAIXAS_LARGO } else { FAIXAS }).min(indices.len())
    }
}

fn nucleos() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Uma segunda pasta com as mesmas ferramentas. Só os `.ini` são copiados (cada faixa escreve a
/// sua pasta de trabalho neles); o resto é o mesmo arquivo com outro nome.
fn repetir_ferramentas(de: &Path, para: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(para)?;
    for e in std::fs::read_dir(de)? {
        let origem = e?.path();
        let Some(nome) = origem.file_name().filter(|_| origem.is_file()) else { continue };
        let destino = para.join(nome);
        let ini = origem.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini"));
        if ini || std::fs::hard_link(&origem, &destino).is_err() {
            std::fs::copy(&origem, &destino)?;
        }
    }
    Ok(())
}

/// Por qual parte começar: a do roteiro da última etapa, que diz o que fazer com o resto, e depois a
/// mais demorada. O TAMANHO NÃO DIZ A DEMORA: o áudio (`mpzz`) sai a 13 MB/s num núcleo só, e o resto a
/// centenas; a parte dele, menor que as outras, começava por último e as faixas esperavam por ela. E o
/// que ainda tem correção a aplicar (`X.x5`) tem a última etapa atrás de si: quanto antes sair, melhor.
fn ordem_das_partes(indices: &[Option<crate::freearc::Indice>], tamanhos: &[u64], roteiro: Option<usize>) -> String {
    let demora = |i: usize| match &indices[i] {
        Some(indice) => {
            let sair: u64 = indice.blocos.iter().map(|b| b.aberto / if b.metodo.contains("mpzz") { 13 } else { 400 }).sum();
            let correcoes: std::collections::HashSet<&str> = indice.arquivos.iter().filter_map(|(n, _)| n.strip_suffix(".x5")).collect();
            sair + indice.arquivos.iter().filter(|(n, _)| correcoes.contains(n.as_str())).map(|(_, t)| t / 330).sum::<u64>()
        }
        None => tamanhos[i] / 100,
    };
    let mut ordem: Vec<usize> = (0..indices.len()).collect();
    ordem.sort_by_key(|&i| (Some(i) != roteiro, std::cmp::Reverse(demora(i))));
    ordem.iter().map(usize::to_string).collect::<Vec<_>>().join(",")
}
const POR_FAZER: &str = "este repack tem uma última etapa que só o instalador dele faz";

/// Instala um repack da DODI, da FitGirl ou de outro que use FreeArc, sem o setup dele.
///
/// CADA `.doi` SAI ASSIM QUE TERMINA DE SER DESEMPACOTADO, e aqui isso é certeza,
/// não dedução: é o próprio descompactador que diz que passou para o próximo.
/// Se a Vitrine fechar no meio, os que já saíram estão inteiros no destino; a
/// próxima abertura desempacota só os que restam.
pub fn instalar_direto(setup: &Path, destino: &Path, apagar_partes: bool, progresso: &Arc<Progresso>) -> Resultado {
    use std::io::BufRead;
    use std::os::windows::process::CommandExt;
    let falha = |motivo: String| {
        progresso.fase.store(2, Ordering::Release);
        Resultado { motivo, ..Default::default() }
    };
    let (Some(innoextract), Some(unarc_host)) = (innoextract(), unarc_host()) else {
        return falha("faltam componentes do Matrix para instalar pelo caminho direto".into());
    };
    let arquivos = arquivos_diretos(setup);
    // Caiu enquanto o repack saía: o jogo já estava inteiro e conferido. Só falta acabar de tirar as partes.
    if crate::etapa_final::conferido(destino) {
        for a in arquivos.iter().filter(|_| apagar_partes).chain(&opcionais_diretos(setup)) {
            let bytes = std::fs::metadata(a).map_or(0, |m| m.len());
            if apagar_partes && std::fs::remove_file(a).is_ok() {
                progresso.apagadas.fetch_add(1, Ordering::Relaxed);
                progresso.liberados.fetch_add(bytes, Ordering::Relaxed);
            }
        }
        // A marca fica: quem a tira é quem registra o jogo (`download::instalacao_terminou`).
        progresso.fase.store(1, Ordering::Release);
        return Resultado { ok: true, codigo: Some(0), pasta: Some(destino.to_path_buf()), ..Default::default() };
    }
    if arquivos.is_empty() {
        return falha("as partes do repack não estão mais na pasta".into());
    }
    /* O DE ANTES AINDA PODE ESTAR TRABALHANDO. Fechada a Tungsten, o desempacotador continua;
     * na abertura seguinte um segundo começava por cima dos mesmos arquivos. Espera ele sair;
     * se ele terminou, o jogo está pronto e nada é desempacotado outra vez. */
    while arquivos.iter().any(|a| em_uso(a) == Some(true)) {
        if progresso.parar.load(Ordering::Acquire) {
            return Resultado { motivo: FECHOU.into(), ..Default::default() };
        }
        if let Ok(mut v) = progresso.vendo.lock() {
            *v = "o desempacotador continuou com o Matrix fechado; esperando ele terminar".into();
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    if let Ok(mut v) = progresso.vendo.lock() {
        v.clear();
    }
    let de_antes = desempacotador_de_antes(&std::env::temp_dir(), &arquivos);
    // Desempacotado, mas parado no meio da última etapa: não é um jogo pronto.
    let por_terminar = crate::etapa_final::por_terminar(destino);
    // Nos outros repacks falta conferir e pôr os soltos do setup: o fim do desempacotador não basta.
    let ja_terminou = !por_terminar && !e_de_outro_repack(setup) && de_antes.iter().any(|(_, fim)| *fim) && executavel(destino).is_some();
    for (pasta, _) in &de_antes {
        let _ = std::fs::remove_dir_all(pasta);
    }
    if ja_terminou && etapa_por_fazer(destino).is_some() {
        return falha(format!("{POR_FAZER}, e o jogo ficou incompleto"));
    }
    if ja_terminou {
        progresso.fase.store(1, Ordering::Release);
        return Resultado { ok: true, codigo: Some(0), pasta: Some(destino.to_path_buf()), ..Default::default() };
    }
    /* A ÚLTIMA ETAPA RECOMEÇA DO ZERO: ela troca arquivos no lugar, e os da outra vez podem estar em
     * qualquer ponto. Nada do repack saiu, e a marca diz que ali só há o que nós pusemos. */
    if por_terminar {
        crate::etapa_final::apagar_pela_metade(destino);
    }
    let trabalho = std::env::temp_dir().join(format!(
        "vitrine-dodi-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    ));
    let resultado = (|| -> Result<(), String> {
        let ferramentas = std::process::Command::new(&innoextract)
            .args(["-e", "-q", "-s", "-I", "tmp", "-d"])
            .arg(&trabalho)
            .arg(setup)
            .creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|_| "o innoextract não abriu".to_string())?;
        let dll = trabalho.join("tmp").join("unarc.dll");
        if !ferramentas.success() || !dll.is_file() {
            return Err("o setup deste repack não traz o descompactador (unarc.dll)".into());
        }
        emprestar_runtime(&trabalho.join("tmp"), &pasta_do_sistema());
        let era_de_outro = de_outro(destino);
        let _ = std::fs::create_dir_all(destino);
        let indices: Vec<_> = arquivos.iter().map(|a| crate::freearc::ler(a)).collect();
        let (livre, memoria) = (livre_para(destino).unwrap_or(0), memoria_para(destino));
        let fitgirl = e_fitgirl(setup);
        let soltos = if fitgirl || e_dodi(setup) { None } else {
            if traz_etapa_final(&trabalho.join("tmp")) { return Err(POR_FAZER.into()); }
            let soltos = soltos_do_setup(&innoextract, setup, &trabalho.join("setup"), &indices)?;
            if era_de_outro {
                return Err("a pasta do jogo já tinha outras coisas".into());
            }
            // O repack fica inteiro até o fim: sem lugar para os dois, o instalador dele, que gasta as partes.
            let aberto: u64 = indices.iter().flatten().map(|i| i.aberto()).sum();
            if livre < aberto.saturating_add(APERTADO) {
                return Err("não há disco para o jogo com o repack inteiro ao lado".into());
            }
            // Parado no meio, recomeça do zero: enquanto a marca estiver ali, isto não é um jogo.
            std::fs::write(destino.join(crate::etapa_final::MARCA), b"").map_err(|e| e.to_string())?;
            Some(soltos)
        };
        let mut obra = None;
        if indices.iter().flatten().any(|i| etapa_no_indice(i, fitgirl).is_some()) {
            let plano = etapa_daqui(&indices, fitgirl, livre).filter(|_| !era_de_outro).ok_or(POR_FAZER)?;
            let _ = std::process::Command::new(&innoextract)
                .args(["-e", "-q", "-s", "-I", "app\\_Redist", "-d"])
                .arg(trabalho.join("setup"))
                .arg(setup)
                .creation_flags(0x0800_0000)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            #[cfg(test)]
            ensaio::trocar_somas(setup, &trabalho.join("setup").join("app").join("_Redist"));
            std::fs::write(destino.join(crate::etapa_final::MARCA), b"").map_err(|e| e.to_string())?;
            let roteiro = plano.roteiro;
            let nova = crate::etapa_final::Obra::comecar(
                plano, &indices, destino, &trabalho.join("tmp"), &trabalho.join("setup").join("app").join("_Redist"), &trabalho, memoria,
            );
            obra = Some((nova.ok_or(POR_FAZER)?, roteiro));
        }
        // Com a etapa final à vista, o repack fica inteiro até o fim (ver `traz_etapa_final`).
        let ate_o_fim = apagar_partes && (obra.is_some() || soltos.is_some() || traz_etapa_final(&trabalho.join("tmp")));
        let apagar_partes = apagar_partes && !ate_o_fim;
        /* OS OPCIONAIS SAEM QUANDO O CAMINHO DIRETO SE COMPROMETE, na primeira parte
         * liberada, e não antes de o descompactador mostrar que abre o repack: se ele não
         * abrir, quem tenta é o instalador do próprio repack, que precisa de tudo inteiro
         * (ver `instalar_tudo`). */
        let opcionais_fora = std::cell::Cell::new(!apagar_partes && !ate_o_fim);
        let tirar_opcionais = || {
            if opcionais_fora.replace(true) {
                return;
            }
            // O que não vai ser instalado não ocupa espaço durante a instalação.
            for opcional in opcionais_diretos(setup) {
                let bytes = std::fs::metadata(&opcional).map_or(0, |m| m.len());
                if std::fs::remove_file(&opcional).is_ok() {
                    progresso.liberados.fetch_add(bytes, Ordering::Relaxed);
                }
            }
        };
        let esparsos: Vec<bool> = arquivos.iter().map(|a| apagar_partes && tornar_esparso(a)).collect();
        let direta = Direta::comecar();
        let quantas = faixas(&indices, livre, memoria, direta.0 == 0, nucleos());
        // As pastas das outras faixas, antes de os `.ini` ganharem a pasta de trabalho da primeira.
        let mut outras = Vec::new();
        for n in 2..=quantas {
            let (ferramentas, temporaria) = (trabalho.join(format!("tmp{n}")), trabalho.join(format!("w{n}")));
            if repetir_ferramentas(&trabalho.join("tmp"), &ferramentas).is_err() || std::fs::create_dir_all(&temporaria).is_err() {
                break;
            }
            expandir_constantes(&ferramentas, &temporaria);
            outras.push((ferramentas.join("unarc.dll"), temporaria));
        }
        let temporario = trabalho.join("w");
        let _ = std::fs::create_dir_all(&temporario);
        expandir_constantes(&trabalho.join("tmp"), &temporario);
        let tamanhos: Vec<u64> = arquivos.iter().map(|p| std::fs::metadata(p).map_or(0, |m| m.len())).collect();
        progresso.partes.store(arquivos.len() as u32, Ordering::Relaxed);
        // A última etapa vale um quinto da barra: sem isso ela chegava aos 100% antes de o jogo existir.
        let quinto = if obra.is_some() { tamanhos.iter().sum::<u64>() / 4 } else { 0 };
        progresso.total.store(tamanhos.iter().sum::<u64>() + quinto, Ordering::Relaxed);
        /* ELEVADO, COMO O PRÓPRIO SETUP DA DODI (que pede administrador no
         * manifesto): o `cls-lolz` cria memória compartilhada em `Global\`, e sem
         * elevação ele para numa caixa "Can't create read mapping!". Medido. O
         * progresso vem por arquivo: elevado, ele não devolve a saída padrão. */
        let progresso_arquivo = trabalho.join("progresso.jsonl");
        let aspas = |p: &Path| format!("\"{}\"", p.display());
        let mut parametros = format!(
            "--dll {} --dest {} --temp {} --progresso {}",
            aspas(&dll),
            aspas(destino),
            aspas(&temporario),
            aspas(&progresso_arquivo)
        );
        for (dll, temporaria) in &outras {
            parametros.push_str(&format!(" --lane {} {}", aspas(dll), aspas(temporaria)));
        }
        /* COM UM JOGO ABERTO, a instalação fica só com o processador que sobra e com uma faixa. O
         * recado é um arquivo: o desempacotador é elevado, e daqui não há como mexer nele. */
        let ceder = trabalho.join("jogo");
        let mut cedendo = false;
        let mut avisar_do_jogo = || {
            let jogo = crate::prioridade::jogo_a_vista();
            if jogo != cedendo {
                let feito = if jogo { std::fs::write(&ceder, b"") } else { std::fs::remove_file(&ceder) };
                if feito.is_ok() {
                    cedendo = jogo;
                }
            }
        };
        avisar_do_jogo();
        parametros.push_str(&format!(" --yield {}", aspas(&ceder)));
        parametros.push_str(&format!(" --order {}", ordem_das_partes(&indices, &tamanhos, obra.as_ref().and_then(|(_, r)| *r))));
        for arquivo in &arquivos {
            parametros.push(' ');
            parametros.push_str(&aspas(arquivo));
        }
        #[cfg(test)]
        let (unarc_host, parametros) = ensaio::desempacotador(setup, unarc_host.clone(), parametros);
        let filho = abrir_como(&unarc_host, &parametros, dll.parent().unwrap_or(&trabalho), "runas", false)
            .ok_or("o Windows não deixou o desempacotador rodar como administrador")?;
        // Quanto de cada arquivo já voltou ao disco antes de ele sair inteiro.
        let mut liberado = vec![0u64; arquivos.len()];
        let mut atual = 0usize;
        let mut comecadas = 0u32;
        // Quais já saíram inteiras. A última a acabar só é apagada no fim, com tudo conferido.
        let mut prontas = vec![false; arquivos.len()];
        // Só libera um arquivo cujo total, segundo o FreeArc, é o tamanho dele no
        // disco: aí o "lido" é posição no arquivo, e o que ficou para trás não
        // volta a ser lido.
        let mut confere = vec![false; arquivos.len()];
        let pronto = std::cell::Cell::new(false);
        let apagar = |i: usize, liberado: &[u64]| {
            // A sobra pode aparecer sem a ferramenta ter sido reconhecida: daí em diante nada sai.
            if !pronto.get() && (ate_o_fim || apagar_partes && etapa_por_fazer(destino).is_some()) {
                return;
            }
            tirar_opcionais();
            if (apagar_partes || ate_o_fim) && std::fs::remove_file(&arquivos[i]).is_ok() {
                progresso.apagadas.fetch_add(1, Ordering::Relaxed);
                progresso.liberados.fetch_add(tamanhos[i].saturating_sub(liberado[i]), Ordering::Relaxed);
            }
        };
        let mut erro = None;
        let mut causa: Option<String> = None;
        let mut terminou = false;
        let mut lidos = 0usize;
        let mut codigo = None;
        let mut pendentes: std::collections::VecDeque<String> = Default::default();
        let mut lido_das_partes = 0u64;
        // A barra soma as duas contas, e só anda para a frente.
        let andou = |partes: u64, obra: &Option<(crate::etapa_final::Obra, Option<usize>)>| {
            let da_etapa = obra.as_ref().map_or(0, |(o, _)| (o.fracao() * quinto as f64) as u64);
            progresso.lido.fetch_max(partes + da_etapa, Ordering::Relaxed);
        };
        loop {
            if progresso.parar.load(Ordering::Acquire) {
                parar_e_esperar(&filho, &ceder, &arquivos);
                return Err(String::new());
            }
            if let Some(motivo) = obra.as_ref().and_then(|(o, _)| o.erro()) {
                parar_e_esperar(&filho, &ceder, &arquivos);
                return Err(motivo);
            }
            if pendentes.is_empty() {
                if codigo.is_some() {
                    break;
                }
                avisar_do_jogo();
                codigo = filho.esperar(250);
                // Lê só linhas inteiras: a última pode estar no meio da escrita.
                let texto = std::fs::read_to_string(&progresso_arquivo).unwrap_or_default();
                let inteiras = texto.rfind('\n').map_or(0, |i| i + 1);
                if inteiras > lidos {
                    pendentes.extend(texto[lidos..inteiras].lines().map(str::to_string));
                    lidos = inteiras;
                }
                // Uma parte pode ficar muito tempo sem contar nada, com a última etapa andando ao lado.
                andou(lido_das_partes, &obra);
                continue;
            }
            let linha = pendentes.pop_front().unwrap_or_default();
            let Ok(valor) = serde_json::from_str::<serde_json::Value>(&linha) else { continue };
            match valor["event"].as_str() {
                Some("archive") => {
                    let i = valor["index"].as_u64().unwrap_or(0) as usize;
                    atual = i.min(arquivos.len() - 1);
                    comecadas += 1;
                    progresso.atual.store(comecadas, Ordering::Relaxed);
                }
                // É o próprio descompactador que diz que esta parte saiu inteira.
                Some("archive_done") => {
                    let i = (valor["index"].as_u64().unwrap_or(0) as usize).min(arquivos.len() - 1);
                    prontas[i] = true;
                    if let Some(Err(motivo)) = obra.as_mut().map(|(o, _)| o.parte_pronta(i)) {
                        parar_e_esperar(&filho, &ceder, &arquivos);
                        return Err(motivo);
                    }
                    if prontas.iter().any(|p| !p) {
                        apagar(i, &liberado);
                    }
                }
                Some("total") => {
                    let i = valor["index"].as_u64().map_or(atual, |i| i as usize).min(arquivos.len() - 1);
                    confere[i] = valor["bytes"].as_u64() == Some(tamanhos[i]);
                }
                Some("progress") => {
                    let lido = valor["read"].as_u64().unwrap_or(0);
                    lido_das_partes = lido;
                    andou(lido, &obra);
                    // Lado a lado, a linha diz de que parte é e onde ela está; uma por vez, é a conta.
                    let (atual, dentro) = match (valor["index"].as_u64(), valor["inside"].as_u64()) {
                        (Some(i), Some(dentro)) => ((i as usize).min(arquivos.len() - 1), dentro),
                        _ => (atual, lido.saturating_sub(tamanhos[..atual].iter().sum())),
                    };
                    let dentro = dentro.min(tamanhos[atual]);
                    if esparsos[atual] && confere[atual] {
                        if let Some(ate) = proxima_liberacao(dentro, liberado[atual]).filter(|_| falta_disco(&arquivos[atual], destino)) {
                            tirar_opcionais();
                            if liberar_ate(&arquivos[atual], ate) {
                                progresso.liberados.fetch_add(ate - liberado[atual], Ordering::Relaxed);
                                liberado[atual] = ate;
                                progresso.gasto.store(true, Ordering::Release);
                            }
                        }
                    }
                }
                Some("file") => {
                    progresso.arquivos.fetch_add(1, Ordering::Relaxed);
                }
                Some("error") => erro = Some(valor["message"].as_str().unwrap_or("o desempacotador falhou").to_string()),
                // A causa dita pelo próprio unarc ("unsupported compression method"):
                // a primeira é a que vale, as seguintes são consequência dela.
                Some("unarc_error") => if causa.is_none() {
                    causa = valor["message"].as_str().filter(|m| !m.is_empty()).map(|m| m.trim_start_matches("ERROR: ").to_string());
                },
                Some("done") => terminou = true,
                _ => {}
            }
        }
        if !terminou || codigo != Some(0) {
            let geral = erro.unwrap_or_else(|| "o desempacotador parou no meio".into());
            // A causa de verdade, e não "falhou com código -11".
            if livre_para(destino).is_some_and(|livre| livre < 256 << 20) {
                return Err("acabou o espaço no disco".into());
            }
            return Err(match causa { Some(causa) => format!("{geral}: {causa}"), None => geral });
        }
        if let Some((mut obra, _)) = obra.take() {
            let partes: u64 = tamanhos.iter().sum();
            let andou = |f: f64| { progresso.lido.fetch_max(partes + (f * quinto as f64) as u64, Ordering::Relaxed); };
            obra.terminar(&progresso.parar, andou).ok_or(String::new())??;
            progresso.lido.store(partes + quinto, Ordering::Relaxed);
        }
        if etapa_por_fazer(destino).is_some() {
            return Err(POR_FAZER.into());
        }
        if let Some(soltos) = &soltos {
            fechar_de_outro(&indices, soltos, destino)?;
        }
        let conferido = destino.join(crate::etapa_final::CONFERIDO);
        /* DITO ANTES DE A ÚLTIMA PARTE SAIR, e só tirado quando o jogo entra na biblioteca: entre um e outro
         * ainda há runtimes a baixar, e fechar o Matrix ali dava o jogo pronto por não instalado. */
        if crate::etapa_final::por_terminar(destino) {
            std::fs::rename(destino.join(crate::etapa_final::MARCA), &conferido).map_err(|e| e.to_string())?;
        } else {
            let _ = std::fs::write(&conferido, b"");
        }
        pronto.set(true);
        for i in 0..arquivos.len() {
            if arquivos[i].exists() {
                apagar(i, &liberado);
            }
        }
        Ok(())
    })();
    apagar_pasta(&trabalho);
    // Pela metade não serve a ninguém: a próxima vez começa do zero, e o repack está inteiro.
    if resultado.is_err() && crate::etapa_final::por_terminar(destino) {
        crate::etapa_final::apagar_pela_metade(destino);
    }
    match resultado {
        Ok(()) => {
            progresso.fase.store(1, Ordering::Release);
            Resultado { ok: true, codigo: Some(0), pasta: Some(destino.to_path_buf()), ..Default::default() }
        }
        // A Vitrine fechando não é falha: a próxima abertura continua.
        Err(motivo) if motivo.is_empty() => Resultado { motivo: FECHOU.into(), ..Default::default() },
        Err(motivo) => falha(motivo),
    }
}

/// Nomes que jamais rodam sozinhos. `unins000.exe` É Inno e aceita
/// `/VERYSILENT` com prazer — num desinstalador, isso é desinstalar calado.
fn recusado(nome: &str) -> bool {
    let n = nome.to_ascii_lowercase();
    n.starts_with("unins") || n.contains("uninstall") || n.starts_with("remove") || n.starts_with("cleanup")
}

/// O instalador de uma pasta baixada, descendo pastas que só embrulham outra.
///
/// Desce só quando não há escolha (uma subpasta e nenhum instalador ali). Com
/// mais de um instalador, só age se um se chamar `setup.exe`.
pub fn achar(pasta: &Path) -> Option<PathBuf> {
    let mut dir = pasta.to_path_buf();
    for _ in 0..=2 {
        let mut instaladores: Vec<PathBuf> = std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("msi") || e.eq_ignore_ascii_case("iso")))
            .filter(|p| !recusado(&p.file_stem().unwrap_or_default().to_string_lossy()))
            // O Visual C++ ao lado do jogo também é "Burn": é reconhecido, e não roda.
            .filter(|p| !e_redistribuivel(&p.file_name().unwrap_or_default().to_string_lossy()))
            .filter(|p| familia(p) != Familia::Desconhecida)
            .collect();
        instaladores.sort();
        match instaladores.len() {
            0 => {}
            1 => return instaladores.pop(),
            _ => {
                return instaladores
                    .into_iter()
                    .find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("setup.exe")));
            }
        }
        let subpastas: Vec<PathBuf> = std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        if subpastas.len() != 1 {
            return None;
        }
        dir = subpastas.into_iter().next()?;
    }
    None
}

/// O programa e os argumentos que fazem a família instalar sem perguntar, mostrando
/// a barra de progresso quando ela sabe (a janela nasce na área invisível do piloto, e
/// a barra vira a porcentagem da tela de Downloads). `None`: não há modo calado
/// confiável, e quem instala é o assistente respondido pelo piloto.
fn argumentos(familia: Familia, setup: &Path, destino: &Path, log: &Path) -> Option<(PathBuf, String)> {
    let aspas = |p: &Path| format!("\"{}\"", p.display());
    let d = aspas(destino);
    let proprio = |args: String| Some((setup.to_path_buf(), args));
    match familia {
        // `/SILENT` (o "calado com progresso" do winget), e não `/VERYSILENT`: a barra
        // é a porcentagem. `/NOCANCEL` tira o Cancelar da janela.
        // `/SAVEINF`: o Inno grava ali as escolhas (os componentes inclusive)
        // ANTES de copiar o primeiro arquivo — é o que permite uma segunda
        // tentativa sem os componentes de download (ver `sem_extras_de_sistema`).
        Familia::Inno => proprio(format!(
            "/SP- /SILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /LOG={} /DIR={d} /SAVEINF={}",
            aspas(log),
            aspas(&log.with_extension("inf"))
        )),
        // `/D=` do NSIS: último argumento e SEM aspas, mesmo com espaço.
        Familia::Nsis => proprio(format!("/S /D={}", destino.display())),
        // `/passive`: a barra do Windows Installer e pergunta nenhuma (o mesmo do winget).
        Familia::Msi => Some((pasta_do_sistema().join("msiexec.exe"), format!(
            "/i {} /passive /norestart INSTALLDIR={d} INSTALLFOLDER={d} APPLICATIONFOLDER={d}",
            aspas(setup)
        ))),
        // O `/v` vai inteiro para o Windows Installer, com as aspas de dentro escapadas.
        Familia::InstallShield => proprio(format!("/s /v\"/passive /norestart INSTALLDIR=\\\"{}\\\"\"", destino.display())),
        Familia::AdvancedInstaller => proprio(format!("/exenoui /passive /norestart APPDIR={d}")),
        // `InstallFolder` é a variável da pasta na tela padrão do WiX. O Burn 4 em diante só
        // aceita a variável que o pacote declara como mudável; a que não é, ele ignora (e
        // anota no log dele), e vale a pasta padrão, que a foto acha.
        Familia::Burn => proprio(format!("/passive /norestart InstallFolder={d}")),
        Familia::Wise | Familia::InstallAware => proprio("/s".into()),
        Familia::SetupFactory => proprio("/S".into()),
        // `minimal`: sem pergunta, só a barra.
        Familia::InstallBuilder => proprio(format!("--mode unattended --unattendedmodeui minimal --prefix {d}")),
        Familia::Install4j => proprio(format!("-q -dir {d}")),
        Familia::Clickteam => proprio("/q".into()),
        // O Squirrel aceita `--installto` e o ignora: vai sempre para a pasta do usuário.
        Familia::Squirrel => proprio("--silent".into()),
        Familia::Velopack => proprio(format!("--silent --installto {d}")),
        Familia::Sfx7z | Familia::SfxRar | Familia::IExpress | Familia::Imagem | Familia::Desconhecida => None,
    }
}

/// Os argumentos que fazem o autoextraível despejar tudo numa pasta e sair.
fn argumentos_de_extracao(familia: Familia, pasta: &Path) -> Option<String> {
    match familia {
        // `-y`: sim para tudo; `-o`: a pasta.
        Familia::Sfx7z => Some(format!("-y -o\"{}\"", pasta.display())),
        // `-s2`: sem a tela de início (a de progresso fica, e é dela a porcentagem).
        Familia::SfxRar => Some(format!("-s2 -d\"{}\"", pasta.display())),
        // `/C` junto com `/T`: só extrai, sem rodar o comando do pacote.
        Familia::IExpress => Some(format!("/Q /T:\"{}\" /C", pasta.display())),
        _ => None,
    }
}

/* ------------------------------------------------------------------ */
/* Os .bin de um repack                                               */
/* ------------------------------------------------------------------ */

/// Ordem natural: `fg-2.bin` antes de `fg-10.bin`.
fn chave_natural(nome: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut texto = String::new();
    let mut numero = String::new();
    for c in nome.chars() {
        if c.is_ascii_digit() {
            numero.push(c);
        } else {
            if !numero.is_empty() {
                out.push((std::mem::take(&mut texto), numero.parse().unwrap_or(0)));
                numero.clear();
            }
            texto.push(c.to_ascii_lowercase());
        }
    }
    out.push((texto, numero.parse().unwrap_or(0)));
    out
}

/// As partes que o instalador lê em sequência, em ordem.
///
/// OPCIONAIS FICAM DE FORA (`fg-optional-*`, `fg-selective-*`): são lidas só
/// se aquele idioma/extra for instalado, e em qualquer ordem. Saem no fim.
pub fn partes_principais(pasta: &Path) -> Vec<PathBuf> {
    let Ok(entradas) = std::fs::read_dir(pasta) else {
        return Vec::new();
    };
    let mut bins: Vec<PathBuf> = entradas
        .flatten()
        .map(|e| e.path())
        // `.bin` da FitGirl, `.doi` da DODI.
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bin") || e.eq_ignore_ascii_case("doi")))
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            !n.contains("optional") && !n.contains("selective")
        })
        .collect();
    bins.sort_by_cached_key(|p| chave_natural(&p.file_name().unwrap_or_default().to_string_lossy()));
    bins
}

/* ------------------------------------------------------------------ */
/* Quando uma parte pode sair                                         */
/* ------------------------------------------------------------------ */

/// O instalador precisa estar firme numa parte por este tempo antes de ela
/// valer como "a atual" — uma olhada rápida em todas no começo não conta.
pub const FIRME_S: f64 = 8.0;
/// E a anterior precisa estar largada há este tempo antes de sair.
pub const LARGADA_S: f64 = 10.0;

/// A decisão de quando apagar, sem tocar em disco nem em processo.
#[derive(Default)]
pub struct Consumo {
    usada: Vec<bool>,
    em_uso_desde: Vec<Option<f64>>,
    ultimo_uso: Vec<f64>,
    apagada: Vec<bool>,
}

impl Consumo {
    pub fn new(partes: usize) -> Self {
        Self {
            usada: vec![false; partes],
            em_uso_desde: vec![None; partes],
            ultimo_uso: vec![f64::NEG_INFINITY; partes],
            apagada: vec![false; partes],
        }
    }

    /// A parte em que o instalador está firme agora.
    pub fn atual(&self, agora: f64) -> Option<usize> {
        (0..self.usada.len())
            .rev()
            .find(|&i| self.em_uso_desde[i].is_some_and(|desde| agora - desde >= FIRME_S))
    }

    /// Quais partes olhar neste giro: da primeira não apagada até duas depois
    /// da atual. Perguntar por todas a cada segundo seria trabalho à toa.
    pub fn janela(&self, agora: f64) -> std::ops::Range<usize> {
        let inicio = self.apagada.iter().position(|a| !a).unwrap_or(self.usada.len());
        let fim = match self.atual(agora) {
            Some(i) => (i + 3).min(self.usada.len()),
            None => self.usada.len(),
        };
        inicio..fim.max(inicio)
    }

    /// Registra quem está em uso agora (`None`: não perguntado neste giro) e
    /// devolve as partes que podem sair.
    pub fn giro(&mut self, em_uso: &[Option<bool>], agora: f64) -> Vec<usize> {
        for (i, uso) in em_uso.iter().enumerate().take(self.usada.len()) {
            match uso {
                Some(true) => {
                    self.usada[i] = true;
                    self.ultimo_uso[i] = agora;
                    self.em_uso_desde[i].get_or_insert(agora);
                }
                Some(false) => self.em_uso_desde[i] = None,
                None => {}
            }
        }
        let Some(atual) = self.atual(agora) else {
            return Vec::new();
        };
        (0..atual)
            .filter(|&i| {
                !self.apagada[i]
                    && self.usada[i]
                    && em_uso.get(i).copied().flatten() == Some(false)
                    && agora - self.ultimo_uso[i] >= LARGADA_S
            })
            .collect()
    }

    pub fn marcar_apagada(&mut self, i: usize) {
        if let Some(a) = self.apagada.get_mut(i) {
            *a = true;
        }
    }

    pub fn apagadas(&self) -> usize {
        self.apagada.iter().filter(|a| **a).count()
    }
}

/// Algum processo está com o arquivo aberto? Pergunta ao Gerenciador de
/// Reinicialização, que não abre o arquivo. `None`: não deu para saber — e
/// "não sei" nunca vira "pode apagar".
pub fn em_uso(caminho: &Path) -> Option<bool> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows::Win32::System::RestartManager::*;
    let largo: Vec<u16> = caminho.as_os_str().encode_wide_nul();
    let mut chave = [0u16; (CCH_RM_SESSION_KEY + 1) as usize];
    let mut sessao = 0u32;
    unsafe {
        if RmStartSession(&mut sessao, 0, PWSTR(chave.as_mut_ptr())) != ERROR_SUCCESS {
            return None;
        }
        let nomes = [PCWSTR(largo.as_ptr())];
        let resposta = if RmRegisterResources(sessao, Some(&nomes), None, None) == ERROR_SUCCESS {
            let (mut preciso, mut quantos, mut motivos) = (0u32, 0u32, 0u32);
            let r = RmGetList(sessao, &mut preciso, &mut quantos, None, &mut motivos);
            if r == ERROR_MORE_DATA {
                Some(true)
            } else if r == ERROR_SUCCESS {
                Some(preciso > 0)
            } else {
                None
            }
        } else {
            None
        };
        let _ = RmEndSession(sessao);
        resposta
    }
}

/// Quem está com o arquivo aberto, pelo mesmo Gerenciador de Reinicialização de `em_uso`:
/// os PIDs. `None`: não deu para saber.
pub fn processos_usando(caminho: &Path) -> Option<Vec<u32>> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows::Win32::System::RestartManager::*;
    let largo: Vec<u16> = caminho.as_os_str().encode_wide_nul();
    let mut chave = [0u16; (CCH_RM_SESSION_KEY + 1) as usize];
    let mut sessao = 0u32;
    unsafe {
        if RmStartSession(&mut sessao, 0, PWSTR(chave.as_mut_ptr())) != ERROR_SUCCESS {
            return None;
        }
        let nomes = [PCWSTR(largo.as_ptr())];
        let mut resposta = None;
        if RmRegisterResources(sessao, Some(&nomes), None, None) == ERROR_SUCCESS {
            let mut lugares = 8usize;
            // A lista pode crescer entre a pergunta do tamanho e a da lista: três voltas.
            for _ in 0..3 {
                let mut lista = vec![RM_PROCESS_INFO::default(); lugares];
                let (mut preciso, mut quantos, mut motivos) = (0u32, lugares as u32, 0u32);
                let r = RmGetList(sessao, &mut preciso, &mut quantos, Some(lista.as_mut_ptr()), &mut motivos);
                if r == ERROR_SUCCESS {
                    lista.truncate(quantos as usize);
                    resposta = Some(lista.iter().map(|p| p.Process.dwProcessId).collect());
                    break;
                }
                if r != ERROR_MORE_DATA {
                    break;
                }
                lugares = preciso as usize + 4;
            }
        }
        let _ = RmEndSession(sessao);
        resposta
    }
}

/// O processo `pid`, aberto para esperar e ler o código de saída, se a imagem dele for
/// `exe`. Aberto ANTES de ele sair: depois, o PID não diz mais nada.
fn abrir_se_for(pid: u32, exe: &Path) -> Option<Processo> {
    use windows::core::PWSTR;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).ok()?;
        let processo = Processo(h);
        let mut caminho = vec![0u16; 32768];
        let mut n = caminho.len() as u32;
        QueryFullProcessImageNameW(processo.0, PROCESS_NAME_WIN32, PWSTR(caminho.as_mut_ptr()), &mut n).ok()?;
        let imagem = PathBuf::from(String::from_utf16_lossy(&caminho[..n as usize]));
        // O mesmo arquivo, escrito igual ou não (maiúsculas, o nome curto `ADMIN~1`).
        let texto = |p: &Path| p.to_string_lossy().to_lowercase();
        let canonico = |p: &Path| std::fs::canonicalize(p).ok().map(|c| texto(&c));
        let igual = texto(&imagem) == texto(exe) || canonico(&imagem).is_some_and(|c| Some(c) == canonico(exe));
        igual.then_some(processo)
    }
}

/* O INSTALADOR QUE CONTINUOU COM A TUNGSTEN FECHADA. A instalação calada segue sozinha
 * quando a Tungsten fecha (ver `instalar_aqui`); na abertura seguinte, ela ainda pode
 * estar rodando. */
/// Espera até ninguém mais usar o `setup` e devolve o código de saída do próprio setup,
/// quando é ele quem roda (um `.exe`; o MSI roda pelo `msiexec`, e aí quem diz é o log).
/// `None` se a Tungsten fechou antes.
pub fn esperar_o_de_fora(setup: &Path, parar: &AtomicBool) -> Option<Option<u32>> {
    let proprio = processos_usando(setup).unwrap_or_default().into_iter().find_map(|pid| abrir_se_for(pid, setup));
    loop {
        if parar.load(Ordering::Acquire) {
            return None;
        }
        let saiu = proprio.as_ref().is_none_or(|p| p.esperar(0).is_some());
        if saiu && em_uso(setup) != Some(true) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    Some(proprio.and_then(|p| p.esperar(0)))
}

/// Como terminou a instalação que a Tungsten não viu acabar: pelo código do setup, quando
/// ela o tem, e pelo log; a pasta, pelo log ou pelo destino com jogo dentro.
pub fn resultado_de_fora(log: &str, destino: &Path, codigo: Option<u32>, motivo: &str) -> Resultado {
    let ok = codigo_de_sucesso(codigo) || sucesso_no_log(log);
    Resultado {
        ok,
        codigo,
        // Pasta vazia não é jogo instalado (ver `instalar`).
        pasta: pasta_do_log(log).or_else(|| executavel(destino).is_some().then(|| destino.to_path_buf())),
        exe: None,
        motivo: if ok { String::new() } else { motivo.to_string() },
        na_tela: false,
        notas: Vec::new(),
    }
}

trait Largo {
    fn encode_wide_nul(&self) -> Vec<u16>;
}
impl Largo for std::ffi::OsStr {
    fn encode_wide_nul(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}

/* ------------------------------------------------------------------ */
/* Instalar                                                           */
/* ------------------------------------------------------------------ */

/// O motivo de quando a Vitrine fecha no meio: não é falha, é pausa. Quem recebe
/// não mexe em nada, e a próxima abertura continua pelo bilhete.
pub const FECHOU: &str = "o Matrix fechou durante a instalação";

/// O que a tela lê enquanto instala.
#[derive(Default)]
pub struct Progresso {
    /// 0 instalando, 1 instalou, 2 falhou.
    pub fase: AtomicU8,
    pub partes: AtomicU32,
    pub atual: AtomicU32,
    pub apagadas: AtomicU32,
    pub liberados: AtomicU64,
    /// Um arquivo do repack já não está inteiro (o começo dele voltou ao disco), mesmo sem
    /// nenhum apagado: instalar de novo dele não tem como.
    pub gasto: AtomicBool,
    pub arquivos: AtomicU32,
    /// Bytes já lidos dos `.doi` e o total deles. Só no caminho direto da DODI,
    /// onde o próprio descompactador conta; zero nos outros.
    pub lido: AtomicU64,
    pub total: AtomicU64,
    pub parar: AtomicBool,
    /// A porcentagem quando não há total em bytes: a barra do próprio instalador, ou a
    /// estimativa pelo que ele já leu do pacote. Milésimos mais um; zero: não se sabe.
    fracao: AtomicU32,
    /// De onde vem a fração: 1 a barra do instalador, 2 a estimativa pela leitura, 3 o
    /// download de um runtime.
    pub fonte: AtomicU8,
    /// 0 calado, 1 o assistente respondido pelo piloto, 2 na tela.
    pub modo: AtomicU8,
    /// O que o instalador mostra agora (o título e o primeiro texto da janela).
    pub vendo: std::sync::Mutex<String>,
    /// 0 o jogo, 1 os runtimes que ele pede (o jogo já está no disco).
    pub etapa: AtomicU8,
    /// Na fila de um instalador por vez (ver `vez`): o de outro jogo ainda está rodando.
    pub esperando: AtomicBool,
}

impl Progresso {
    /// Outro caminho vai tentar do começo: o que o anterior contou não vale mais.
    fn recomecar(&self) {
        for n in [&self.partes, &self.atual, &self.arquivos] {
            n.store(0, Ordering::Relaxed);
        }
        self.lido.store(0, Ordering::Relaxed);
        self.total.store(0, Ordering::Relaxed);
        self.modo.store(0, Ordering::Relaxed);
        self.limpar_fracao();
        if let Ok(mut v) = self.vendo.lock() {
            v.clear();
        }
        self.fase.store(0, Ordering::Release);
    }

    /// A fração da barra do instalador, ou a estimada; `None` quando não se sabe.
    pub fn fracao(&self) -> Option<f32> {
        let f = self.fracao.load(Ordering::Relaxed);
        (f > 0).then(|| (f - 1) as f32 / 1000.0)
    }

    fn marcar_fracao(&self, f: f32, fonte: u8) {
        self.fracao.store((f.clamp(0.0, 1.0) * 1000.0) as u32 + 1, Ordering::Relaxed);
        self.fonte.store(fonte, Ordering::Relaxed);
    }

    fn limpar_fracao(&self) {
        self.fracao.store(0, Ordering::Relaxed);
        self.fonte.store(0, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Resultado {
    pub ok: bool,
    pub codigo: Option<u32>,
    /// Onde o jogo ficou, lido do log; o `/DIR` pedido quando o log não diz.
    pub pasta: Option<PathBuf>,
    /// O executável do atalho que o instalador criou dentro de `pasta`, quando há.
    pub exe: Option<PathBuf>,
    pub motivo: String,
    /// O piloto não soube responder (número de série, senha, uma tela que ele não lê):
    /// o próximo pedido abre o instalador na tela de verdade.
    pub na_tela: bool,
    /// O que mais aconteceu e a pessoa precisa saber: os runtimes instalados, o jogo tirado
    /// do pacote sem o instalador.
    pub notas: Vec<String>,
}

/// Um log novo para cada instalação. Único: um log órfão de outra sessão faria
/// a primeira leitura relatar o progresso de outra instalação.
pub fn novo_log() -> PathBuf {
    std::env::temp_dir().join(format!(
        "vitrine-instalacao-{}-{}.log",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
    ))
}

/// O próprio instalador disse que terminou? O setup do GOG instala tudo e só
/// depois morre, então o código de saída sozinho não decide.
pub fn sucesso_no_log(log: &str) -> bool {
    log.contains("Installation process succeeded")
}

/* ------------------------------------------------------------------ */
/* Depois de instalar: os extras do script                            */
/* ------------------------------------------------------------------ */

/* O JOGO JÁ ESTÁ INSTALADO E O SETUP AINDA NÃO SAIU. Depois do "Installation
 * process succeeded", o script da FitGirl roda extras com tela e ESPERA cada um:
 * o QuickSFV conferindo os arquivos (não fecha sozinho quando termina) e o
 * `dxwebsetup.exe` sem `/Q` (fica no contrato). Medido no Hollow Knight da
 * FitGirl: o setup ficaria parado para sempre atrás da janela.
 *
 * Quem diz o que está rodando é o próprio log ("-- Run entry --", com o arquivo e
 * os parâmetros). O conferidor e os redistribuíveis (DirectX, Visual C++) são
 * fechados: o do script roda tudo o que traz, com tela, e reinstala o que o Windows já
 * tem. No lugar dele, com o jogo no disco, `depois_de_instalar` lê o que o jogo importa
 * e instala calado SÓ o runtime que falta (escolha do dono, 17/12/2026). O resto fica
 * como está. */

/// O que fazer com um passo pós-instalação do script.
#[derive(Debug, PartialEq, Eq)]
pub enum Extra {
    /// Conferência ou redistribuível: fecha (o runtime que faltar vem depois, pelo `runtimes`).
    Fechar,
    /// Desconhecido: fica.
    Deixar,
}

pub fn extra(arquivo: &str) -> Extra {
    let nome = arquivo.rsplit(['\\', '/']).next().unwrap_or(arquivo).to_ascii_lowercase();
    let fechar = nome.starts_with("quicksfv")
        || nome == "dxwebsetup.exe"
        || nome == "dxsetup.exe"
        || nome.starts_with("vcredist")
        || nome.starts_with("vc_redist");
    if fechar { Extra::Fechar } else { Extra::Deixar }
}

/// O último passo pós-instalação do log: (arquivo, parâmetros).
pub fn ultimo_extra(log: &str) -> Option<(String, String)> {
    let depois = &log[log.find("Installation process succeeded")?..];
    let bloco = depois.rsplit("-- Run entry --").next().filter(|_| depois.contains("-- Run entry --"))?;
    let valor = |chave: &str| {
        bloco.lines().find_map(|l| l.split_once(chave).map(|(_, v)| v.trim().to_string())).unwrap_or_default()
    };
    let arquivo = valor("Filename:");
    (!arquivo.is_empty()).then(|| (arquivo, valor("Parameters:")))
}

/// Os processos que descendem de `raiz`: (pid, nome do executável).
pub(crate) fn descendentes(raiz: u32) -> Vec<(u32, String)> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut todos = Vec::new();
    unsafe {
        let Ok(foto) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return Vec::new() };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(foto, &mut e).is_ok() {
            loop {
                let fim = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
                todos.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..fim])));
                if Process32NextW(foto, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(foto);
    }
    let mut achados: Vec<(u32, String)> = Vec::new();
    let mut fila = vec![raiz];
    while let Some(pai) = fila.pop() {
        for (pid, ppid, nome) in &todos {
            if *ppid == pai && *pid != raiz && !achados.iter().any(|(p, _)| p == pid) {
                achados.push((*pid, nome.clone()));
                fila.push(*pid);
            }
        }
    }
    achados
}

pub(crate) fn encerrar(pid: u32) {
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 0);
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }
}

/// Cuida do passo pós-instalação que estiver rodando agora, uma vez por passo.
fn cuidar_dos_extras(setup_pid: u32, log: &str, tratado: &mut String) {
    let Some((arquivo, parametros)) = ultimo_extra(log) else { return };
    let chave = format!("{arquivo}|{parametros}|{}", log.matches("-- Run entry --").count());
    if *tratado == chave {
        return;
    }
    let acao = extra(&arquivo);
    if acao == Extra::Deixar {
        *tratado = chave;
        return;
    }
    let nome = Path::new(&arquivo).file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let filhos: Vec<u32> = descendentes(setup_pid).into_iter().filter(|(_, n)| n.to_ascii_lowercase() == nome).map(|(p, _)| p).collect();
    if filhos.is_empty() {
        // Ainda não abriu: a próxima volta pega.
        return;
    }
    for pid in descendentes(setup_pid).into_iter().filter(|(p, _)| filhos.contains(p) || descendentes(filhos[0]).iter().any(|(d, _)| d == p)).map(|(p, _)| p) {
        encerrar(pid);
    }
    for pid in &filhos {
        encerrar(*pid);
    }
    *tratado = chave;
}

/// Instala sem ninguém clicar e acompanha até o fim. BLOQUEIA: roda numa thread.
///
/// `apagar_partes`: apaga cada `.bin` assim que o instalador o larga.
pub fn instalar(setup: &Path, destino: &Path, log: &Path, apagar_partes: bool, progresso: &Arc<Progresso>) -> Resultado {
    let Some(_vez) = vez(progresso) else { return Resultado { motivo: FECHOU.into(), ..Default::default() } };
    instalar_aqui(setup, destino, log, apagar_partes, progresso, 0)
}

/// A instalação inteira, como a aba Downloads pede: na tela (quando a pessoa pediu),
/// pelo caminho direto (DODI, FitGirl) ou pelo instalador; e, com o jogo no disco, os
/// runtimes que ele pede e o Windows não tem. BLOQUEIA: roda numa thread.
pub fn instalar_tudo(setup: &Path, destino: &Path, log: &Path, na_tela: bool, progresso: &Arc<Progresso>) -> Resultado {
    let mut resultado = if na_tela {
        instalar_na_tela(setup, progresso)
    } else if let Some(sobra) = (e_direto(setup) && direto_disponivel() && !crate::etapa_final::conferido(destino)).then(|| pede_o_setup(setup, destino)).flatten() {
        crate::piloto::anotar(&format!("[direto] {POR_FAZER} ({sobra}); vou direto por ele"));
        instalar(setup, destino, log, true, progresso)
    } else if e_direto(setup) && direto_disponivel() {
        // Pasta com jogo: é a continuação de um caminho direto interrompido.
        let do_zero = vazia(destino) || crate::etapa_final::por_terminar(destino);
        let direto = instalar_direto(setup, destino, true, progresso);
        let intacto = progresso.apagadas.load(Ordering::Relaxed) == 0 && progresso.liberados.load(Ordering::Relaxed) == 0;
        if direto.ok || direto.motivo == FECHOU || !do_zero || !intacto {
            direto
        } else {
            /* O CAMINHO DIRETO NÃO ABRIU ESTE REPACK (um setup de Inno novo demais para o
             * innoextract, um método de compressão que o unarc não tem) e não tocou em
             * nada: as partes estão inteiras, e quem tenta é o instalador do repack. O que
             * o descompactador escreveu no destino, que estava vazio, sai antes. */
            crate::piloto::anotar(&format!("[direto] {}; vou pelo instalador do repack", direto.motivo));
            apagar_pasta(destino);
            progresso.recomecar();
            let mut r = instalar(setup, destino, log, true, progresso);
            if !r.ok && r.motivo != FECHOU {
                r.motivo = format!("{} (antes, pelo caminho direto: {})", r.motivo, direto.motivo);
            }
            r
        }
    } else {
        instalar(setup, destino, log, true, progresso)
    };
    if resultado.ok {
        depois_de_instalar(&mut resultado, setup, progresso);
    }
    resultado
}

/* O QUE O JOGO PEDE DO WINDOWS. O instalador do repack traz o Visual C++ e o DirectX, e a
 * Tungsten fecha os dele (ver `extra`). No lugar, com o jogo no disco, lê o que os
 * executáveis importam e instala, calado, só o runtime que o Windows não tem: o que veio
 * com o jogo primeiro (com a assinatura conferida), senão o oficial, de quem publica. O
 * que o PC já tem nunca roda de novo. */
/// Os runtimes que faltam ao jogo instalado em `resultado.pasta`; o que fez vai para as notas.
pub fn depois_de_instalar(resultado: &mut Resultado, setup: &Path, progresso: &Arc<Progresso>) {
    let Some(pasta) = resultado.pasta.clone().filter(|p| p.is_dir()) else { return };
    let principal = resultado.exe.clone().filter(|e| e.is_file()).or_else(|| executavel(&pasta));
    let exame = crate::runtimes::examinar_jogo(&pasta, principal.as_deref());
    if !exame.ausentes.is_empty() {
        crate::piloto::anotar(&format!(
            "[runtimes] o jogo em {} importa e não está em lugar nenhum: {}",
            pasta.display(),
            exame.ausentes.join(", ")
        ));
    }
    if exame.faltam.is_empty() {
        return;
    }
    // O Visual C++ é MSI por dentro: na fila com os instaladores. A etapa muda antes, para a
    // espera dizer que o jogo já está no disco.
    progresso.etapa.store(1, Ordering::Release);
    progresso.limpar_fracao();
    if let Ok(mut v) = progresso.vendo.lock() {
        v.clear();
    }
    let Some(_vez) = vez(progresso) else { return };
    let onde: Vec<PathBuf> = std::iter::once(pasta.clone()).chain(setup.parent().map(Path::to_path_buf)).collect();
    let passo = |texto: String, fracao: Option<f32>| {
        if let Ok(mut v) = progresso.vendo.lock() {
            *v = texto;
        }
        match fracao {
            Some(f) => progresso.marcar_fracao(f, 3),
            None => progresso.limpar_fracao(),
        }
    };
    let relatorio = crate::runtimes::instalar(&exame, &onde, &progresso.parar, &passo);
    resultado.notas.extend(relatorio.instalados.iter().map(|nome| format!("instalei o {nome}, que o jogo pede")));
    resultado.notas.extend(
        relatorio.falharam.iter().map(|(nome, motivo)| format!("o jogo pede o {nome} e não consegui instalar: {motivo}")),
    );
}

/* UM INSTALADOR DE CADA VEZ. Dois juntos (cinco downloads terminando no mesmo minuto)
 * faziam a comparação "antes e depois" de um ver o atalho do outro: o OpenRA entrou na
 * biblioteca abrindo o Luanti. E o Windows Installer recusa dois MSI ao mesmo tempo
 * (código 1618), o que vale também para os runtimes (o Visual C++ é MSI por dentro). */
static UM_POR_VEZ: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Para os testes: a vez tomada, como se outro instalador estivesse rodando.
#[cfg(test)]
pub fn segurar_a_vez() -> std::sync::MutexGuard<'static, ()> {
    UM_POR_VEZ.lock().unwrap_or_else(|e| e.into_inner())
}

/// A vez na fila, esperada na thread da instalação; `None` se a Vitrine fechou na espera.
fn vez(progresso: &Progresso) -> Option<std::sync::MutexGuard<'static, ()>> {
    let vez = loop {
        match UM_POR_VEZ.try_lock() {
            Ok(g) => break Some(g),
            Err(std::sync::TryLockError::Poisoned(e)) => break Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => {
                if progresso.parar.load(Ordering::Acquire) {
                    break None;
                }
                // A linha diz "na fila", e não "0%": este ainda nem começou.
                progresso.esperando.store(true, Ordering::Release);
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
    };
    progresso.esperando.store(false, Ordering::Release);
    vez
}

/// Quantos embrulhos, um dentro do outro (o autoextraível que traz uma imagem que traz
/// o setup), a Tungsten abre.
const EMBRULHOS: u32 = 3;

fn nao_abriu() -> Resultado {
    Resultado { motivo: "o Windows não abriu o instalador (permissão recusada?)".into(), ..Default::default() }
}

/// 0, 3010 (pede reinício) e 1641 (reinício começado): instalou.
fn codigo_de_sucesso(codigo: Option<u32>) -> bool {
    matches!(codigo, Some(0) | Some(3010) | Some(1641))
}

/// Uma rodada calada que não instalou merece o assistente? O MSI e o Burn não:
/// repetidos, abrem a tela de manutenção (reparar, remover), e não a de instalar.
fn assistente_depois(familia: Familia) -> bool {
    !matches!(familia, Familia::Msi | Familia::Burn | Familia::Imagem) && !familia.extrai()
}

fn instalar_aqui(setup: &Path, destino: &Path, log: &Path, apagar_partes: bool, progresso: &Arc<Progresso>, nivel: u32) -> Resultado {
    let exame = examinar(setup);
    let familia = exame.familia;
    crate::piloto::tirar_marca_da_internet(setup);
    crate::piloto::anotar(&format!(
        "[{}] família {familia:?}{}",
        setup.display(),
        if exame.roda_programa { ", embrulho que roda um programa" } else { "" }
    ));
    if nivel < EMBRULHOS {
        if familia == Familia::Imagem {
            return instalar_imagem(setup, destino, progresso, nivel);
        }
        if familia.extrai() && !exame.roda_programa {
            return instalar_extraindo(setup, familia, destino, progresso, nivel);
        }
    }
    let pasta_repack = setup.parent().unwrap_or(Path::new(".")).to_path_buf();
    let _ = std::fs::create_dir_all(destino);
    // O que já existia: é a diferença que diz onde o jogo foi parar (ver `instalado_onde`).
    let foto = crate::instalado_onde::Foto::tirar();
    let partes = partes_principais(&pasta_repack);
    let tamanhos: Vec<u64> = partes.iter().map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).collect();
    progresso.partes.store(partes.len() as u32, Ordering::Relaxed);
    let carga = carga_do_pacote(setup, familia);

    /* AS RODADAS: a calada, com os argumentos da família; depois, se ela não instalou
     * e o repack está inteiro, o assistente inteiro respondido pelo piloto. Família
     * sem modo calado conhecido começa direto pelo assistente. Nas duas o piloto está
     * lá: o instalador que ignora o modo calado e abre o assistente mesmo assim é
     * respondido do mesmo jeito. */
    use crate::piloto::Modo;
    let mut rodadas: Vec<(PathBuf, String, Modo)> = Vec::new();
    if let Some((programa, args)) = argumentos(familia, setup, destino, log) {
        rodadas.push((programa, args, Modo::Calado));
    }
    // O WinRAR com `Setup=`: os arquivos dele vão para a pasta de extração (o `Path=` do
    // roteiro os deixaria em Arquivos de Programas, ou o `TempMode` na temporária), e o
    // instalador de dentro recebe a pasta do jogo pelo piloto.
    let extracao = (familia == Familia::SfxRar && exame.roda_programa).then(|| pasta_de_extracao(destino));
    if let Some(p) = &extracao {
        let _ = std::fs::remove_dir_all(p);
        rodadas.push((setup.to_path_buf(), argumentos_de_extracao(familia, p).unwrap_or_default(), Modo::Assistente));
    } else if rodadas.is_empty() || assistente_depois(familia) {
        rodadas.push((setup.to_path_buf(), String::new(), Modo::Assistente));
    }
    let mut log = log.to_path_buf();
    let mut ultima: Option<(Rodada, String)> = None;
    let mut consumidas = 0usize;
    let mut recusa: Option<String> = None;
    for (programa, args, modo) in &rodadas {
        if let Some((r, _)) = &ultima {
            if consumidas > 0 || r.codigo.is_none() || pede_segredo(r) {
                break;
            }
            crate::piloto::anotar(&format!("[{}] a rodada calada não instalou ({:?}): agora o assistente", setup.display(), r.codigo));
            progresso.fase.store(0, Ordering::Release);
            progresso.limpar_fracao();
        }
        // No assistente nada é apagado: se o piloto desistir no meio, o repack continua inteiro.
        let apagar = apagar_partes && *modo == Modo::Calado;
        let mut r = match executar(programa, args, &pasta_repack, &log, &partes, &tamanhos, apagar, progresso, *modo, Some(destino), carga, familia) {
            Ok(r) => r,
            Err(motivo) => {
                if ultima.is_none() {
                    recusa = Some(motivo);
                }
                break;
            }
        };
        consumidas += r.consumidas;
        let mut texto = std::fs::read_to_string(&log).unwrap_or_default();

        /* SEGUNDA TENTATIVA DO INNO, SEM OS COMPONENTES DE DOWNLOAD. Repacks da
         * FitGirl marcam por padrão componentes que o setup BAIXA da internet (Visual
         * C++, .NET) numa página do assistente; em silêncio a página não existe, o
         * arquivo não chega à pasta temporária e o Inno aborta na hora (medido no 9
         * Monkeys of Shaolin: "vc_redist.x86.exe does not exist", 11 ms depois de
         * começar). Os componentes vêm do `/SAVEINF`, gravado antes da cópia; sai só o
         * que é redistribuível do sistema — o mesmo que a Vitrine já não roda depois de
         * instalar. Só tenta de novo se nenhuma parte do repack foi apagada. */
        if familia == Familia::Inno
            && *modo == Modo::Calado
            && !codigo_de_sucesso(r.codigo)
            && !sucesso_no_log(&texto)
            && r.codigo.is_some()
            && consumidas == 0
            && faltou_arquivo_temporario(&texto)
        {
            let inf = std::fs::read_to_string(log.with_extension("inf")).unwrap_or_default();
            if let Some(manter) = componentes_do_inf(&inf).and_then(|todos| sem_extras_de_sistema(&todos)) {
                let segundo = log.with_file_name(format!("{}-sem-extras.log", log.file_stem().unwrap_or_default().to_string_lossy()));
                if let Some((programa, args)) = argumentos(familia, setup, destino, &segundo) {
                    let args = format!("{args} /COMPONENTS=\"{}\"", manter.join(","));
                    progresso.fase.store(0, Ordering::Release);
                    if let Ok(r2) = executar(&programa, &args, &pasta_repack, &segundo, &partes, &tamanhos, apagar, progresso, *modo, Some(destino), carga, familia) {
                        consumidas += r2.consumidas;
                        r = r2;
                        log = segundo;
                        texto = std::fs::read_to_string(&log).unwrap_or_default();
                    }
                }
            }
        }
        let instalou = codigo_de_sucesso(r.codigo) || sucesso_no_log(&texto);
        ultima = Some((r, texto));
        if instalou {
            break;
        }
    }
    let Some((rodada, texto)) = ultima else {
        // Nem abriu: o motivo vem do Windows (16 bits, antivírus, política).
        let _ = std::fs::remove_dir(destino);
        if let Some(p) = &extracao {
            let _ = std::fs::remove_dir_all(p);
        }
        let motivo = recusa.unwrap_or_else(|| "o Windows não abriu o instalador".into());
        return quando_nao_abre(setup, &exame, destino, progresso, nivel, motivo);
    };
    let codigo = rodada.codigo;
    let ok = codigo_de_sucesso(codigo) || sucesso_no_log(&texto);
    /* O DESTINO SÓ VALE COM JOGO DENTRO: a pasta é criada antes do setup, então
     * existir não prova nada — o NSIS do Luanti e o MSI do Unciv a deixam vazia e
     * instalam em outro lugar. Aí vale o que o instalador acrescentou ao Windows. */
    let pasta = pasta_do_log(&texto)
        .filter(|p| p.is_dir())
        .or_else(|| executavel(destino).is_some().then(|| destino.to_path_buf()))
        .or_else(|| if ok { foto.onde() } else { None });
    if pasta.as_deref() != Some(destino) {
        // Só sai vazia: `remove_dir` recusa pasta com conteúdo.
        let _ = std::fs::remove_dir(destino);
    }
    if let Some(p) = extracao.filter(|p| !pasta.as_deref().is_some_and(|q| dentro(p, q))) {
        let _ = std::fs::remove_dir_all(p);
    }
    let motivo = if ok {
        String::new()
    } else if codigo.is_none() {
        FECHOU.into()
    } else if let Some(desistiu) = &rodada.desistiu {
        desistiu.clone()
    } else if faltou_arquivo_temporario(&texto) {
        format!("o instalador precisava baixar um componente e não conseguiu em modo silencioso (log em {})", log.display())
    } else if texto.is_empty() {
        format!("o instalador saiu com o código {}", codigo.unwrap_or(0) as i32)
    } else {
        format!("o instalador saiu com o código {} (log em {})", codigo.unwrap_or(0) as i32, log.display())
    };
    // Não instalou, sem ter gasto nada do repack e sem pedir o que só a pessoa sabe: o jogo
    // tirado do pacote, sem o instalador.
    if !ok && codigo.is_some() && consumidas == 0 && !pede_segredo(&rodada) && pasta.is_none() {
        if let Some(r) = sem_o_instalador(setup, familia, destino, progresso, &motivo) {
            return r;
        }
    }
    // O jogo que o instalador abriu sozinho no fim (o do Luanti faz isso) fecha.
    if let (true, Some(p), Some(desde)) = (ok, pasta.as_deref(), foto.quando) {
        for espera in [0u64, 2000] {
            std::thread::sleep(std::time::Duration::from_millis(espera));
            crate::instalado_onde::fechar_o_que_abriu(p, desde);
        }
    }
    let exe = pasta.as_deref().and_then(|p| foto.alvos_novos().into_iter().find(|a| dentro(p, a)));
    progresso.fase.store(if ok { 1 } else { 2 }, Ordering::Release);
    // O log fica quando deu errado: é o único rastro de onde o instalador parou.
    if ok {
        if pasta.as_deref() == Some(destino) {
            let _ = std::fs::write(destino.join(crate::etapa_final::CONFERIDO), b"");
        }
        let _ = std::fs::remove_file(&log);
        let _ = std::fs::remove_file(log.with_extension("inf"));
    }
    Resultado { ok, codigo, pasta, exe, motivo, na_tela: !ok && rodada.desistiu.is_some(), notas: Vec::new() }
}

/// O piloto desistiu porque o instalador pede o que só a pessoa sabe.
fn pede_segredo(r: &Rodada) -> bool {
    r.desistiu.as_deref().is_some_and(|m| m.contains("número de série") || m.contains("senha"))
}

/// O Windows não abriu o instalador. O de 16 bits ainda tem saída: o Inno antigo se abre por
/// fora, e o disco costuma trazer um instalador de 32 bits ao lado (`SETUP32.EXE`, `WIN32\`).
/// Os outros motivos (o antivírus, uma política do Windows) só se dizem: contornar um bloqueio
/// não é papel da Tungsten.
fn quando_nao_abre(setup: &Path, exame: &Exame, destino: &Path, progresso: &Arc<Progresso>, nivel: u32, motivo: String) -> Resultado {
    crate::piloto::anotar(&format!("[{}] não abriu: {motivo}", setup.display()));
    if exame.dezesseis_bits {
        if let Some(r) = sem_o_instalador(setup, exame.familia, destino, progresso, "o instalador é de 16 bits") {
            return r;
        }
        if nivel < EMBRULHOS {
            if let Some(outro) = outro_instalador(setup) {
                crate::piloto::anotar(&format!("[{}] 16 bits: vou pelo {}", setup.display(), outro.display()));
                return instalar_aqui(&outro, destino, &novo_log(), false, progresso, nivel + 1);
            }
        }
        progresso.fase.store(2, Ordering::Release);
        return Resultado {
            motivo: "o instalador é de 16 bits (Windows 3.1 ou DOS), e o Windows de 64 bits não roda esse tipo de programa; \
                     não achei outro instalador no disco"
                .into(),
            ..Default::default()
        };
    }
    progresso.fase.store(2, Ordering::Release);
    Resultado { motivo, ..Default::default() }
}

/// Outro instalador do mesmo disco, que não seja de 16 bits: na mesma pasta ou até duas
/// abaixo, `setup`/`install` no nome primeiro.
fn outro_instalador(setup: &Path) -> Option<PathBuf> {
    let raiz = setup.parent()?;
    let mut achados: Vec<(bool, usize, PathBuf)> = Vec::new();
    let mut pilha = vec![(raiz.to_path_buf(), 0usize)];
    while let Some((dir, nivel)) = pilha.pop() {
        let Ok(entradas) = std::fs::read_dir(&dir) else { continue };
        for p in entradas.flatten().map(|e| e.path()) {
            if p.is_dir() {
                if nivel < 2 {
                    pilha.push((p, nivel + 1));
                }
                continue;
            }
            let nome = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            if p == setup || !(nome.ends_with(".exe") || nome.ends_with(".msi")) || recusado(&nome) || e_redistribuivel(&nome) {
                continue;
            }
            let exame = examinar(&p);
            if exame.dezesseis_bits || !(exame.cara_de_instalador || exame.familia != Familia::Desconhecida) {
                continue;
            }
            let pelo_nome = nome.starts_with("setup") || nome.starts_with("install");
            achados.push((!pelo_nome, nivel, p));
        }
    }
    achados.sort();
    achados.into_iter().next().map(|(_, _, p)| p)
}

/* O ÚLTIMO RECURSO SEM A PESSOA: o jogo tirado do pacote, sem o instalador rodar. Vale
 * quando o instalador não instala (um teste dele que falha, uma tela que o piloto não lê, um
 * instalador de 16 bits) e o pacote se abre por fora: o Inno até a 6.1 (o que o innoextract
 * lê; os repacks da FitGirl e o GOG antigo são desses) e o MSI (a "instalação
 * administrativa", do próprio Windows Installer, que só copia os arquivos). O que o
 * instalador faria além de copiar (registro, atalhos) fica de fora; os runtimes que o jogo
 * pede vêm depois, como em toda instalação.
 *
 * A CASCA NÃO É O JOGO: repack com os dados em arquivos à parte (o FreeArc dos `.bin`, que o
 * script do setup abre) daria só os arquivos soltos do setup. O que sai precisa ter ao menos
 * metade do tamanho do pacote. */
fn sem_o_instalador(setup: &Path, familia: Familia, destino: &Path, progresso: &Arc<Progresso>, porque: &str) -> Option<Resultado> {
    if !matches!(familia, Familia::Inno | Familia::Msi) {
        return None;
    }
    let pasta = pasta_de_extracao(destino);
    let _ = std::fs::remove_dir_all(&pasta);
    std::fs::create_dir_all(&pasta).ok()?;
    crate::piloto::anotar(&format!("[{}] tirando o jogo do pacote, sem o instalador ({porque})", setup.display()));
    if let Ok(mut v) = progresso.vendo.lock() {
        *v = "tirando o jogo do pacote, sem o instalador".into();
    }
    progresso.limpar_fracao();
    progresso.fase.store(0, Ordering::Release);
    let raiz = match familia {
        Familia::Inno => tirar_do_inno(setup, &pasta, progresso).then(|| pasta.join("app")),
        _ => tirar_do_msi(setup, &pasta, progresso).then(|| raiz_do_msi(&pasta)).flatten(),
    };
    let pacote = carga_do_pacote(setup, Familia::Desconhecida);
    let raiz = raiz.filter(|r| r.is_dir() && executavel(r).is_some() && tamanho_da_pasta(r).saturating_mul(2) >= pacote);
    let Some(raiz) = raiz else {
        crate::piloto::anotar(&format!("[{}] o pacote não deu o jogo sozinho", setup.display()));
        let _ = std::fs::remove_dir_all(&pasta);
        return None;
    };
    let _ = std::fs::remove_dir(destino);
    let final_ = if std::fs::rename(&raiz, destino).is_ok() {
        let _ = std::fs::remove_dir_all(&pasta);
        destino.to_path_buf()
    } else {
        raiz
    };
    crate::piloto::anotar(&format!("[{}] jogo tirado do pacote para {}", setup.display(), final_.display()));
    progresso.fase.store(1, Ordering::Release);
    Some(Resultado {
        ok: true,
        codigo: Some(0),
        pasta: Some(final_),
        notas: vec![format!("o instalador não instalou ({porque}); o jogo foi tirado do pacote, sem o instalador")],
        ..Default::default()
    })
}

/// O `{app}` do Inno sai em `app`, sem rodar o setup.
fn tirar_do_inno(setup: &Path, pasta: &Path, progresso: &Progresso) -> bool {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    let Some(innoextract) = innoextract() else { return false };
    // A porcentagem: o innoextract lê o setup e os `.bin` ao lado uma vez, do começo ao fim.
    let carga = carga_do_pacote(setup, Familia::Inno);
    let Ok(mut filho) = std::process::Command::new(innoextract)
        .args(["-e", "-q", "-s", "-I", "app", "-d"])
        .arg(pasta)
        .arg(setup)
        .creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    loop {
        match filho.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) => {}
            Err(_) => return false,
        }
        if progresso.parar.load(Ordering::Acquire) {
            let _ = filho.kill();
            return false;
        }
        let lido = crate::piloto::lido_pelo_processo(filho.as_raw_handle());
        if carga > 0 && lido > 0 {
            progresso.marcar_fracao((lido as f64 / carga as f64).min(0.99) as f32, 2);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// A instalação administrativa: o Windows Installer só copia os arquivos para `pasta`.
fn tirar_do_msi(msi: &Path, pasta: &Path, progresso: &Arc<Progresso>) -> bool {
    let args = format!("/a \"{}\" /qn /norestart TARGETDIR=\"{}\"", msi.display(), pasta.display());
    let origem = msi.parent().unwrap_or(Path::new(".")).to_path_buf();
    let carga = carga_do_pacote(msi, Familia::Msi);
    executar(&pasta_do_sistema().join("msiexec.exe"), &args, &origem, &novo_log(), &[], &[], false, progresso, crate::piloto::Modo::Calado, Some(pasta), carga, Familia::Msi)
        .is_ok_and(|r| codigo_de_sucesso(r.codigo))
}

/// A instalação administrativa reproduz as pastas de destino (`Program Files\Empresa\Jogo`):
/// o jogo é a primeira pasta com arquivos. A cópia do `.msi` que ela deixa na raiz não conta.
fn raiz_do_msi(pasta: &Path) -> Option<PathBuf> {
    let mut dir = pasta.to_path_buf();
    for _ in 0..8 {
        let entradas: Vec<PathBuf> = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).collect();
        let arquivos = entradas.iter().filter(|p| p.is_file() && !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("msi"))).count();
        let pastas: Vec<&PathBuf> = entradas.iter().filter(|p| p.is_dir()).collect();
        if arquivos > 0 || pastas.len() != 1 {
            break;
        }
        dir = pastas[0].clone();
    }
    Some(dir)
}

pub(crate) fn tamanho_da_pasta(pasta: &Path) -> u64 {
    let mut total = 0u64;
    let mut pilha = vec![pasta.to_path_buf()];
    while let Some(dir) = pilha.pop() {
        let Ok(entradas) = std::fs::read_dir(&dir) else { continue };
        for e in entradas.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => pilha.push(e.path()),
                Ok(_) => total += e.metadata().map_or(0, |m| m.len()),
                Err(_) => {}
            }
        }
    }
    total
}

/// Quantas vezes a família lê o próprio pacote do começo ao fim, medido em instaladores
/// de verdade (o diário anota quanto cada rodada leu): o NSIS confere o arquivo inteiro
/// antes de extrair; o Windows Installer (e quem instala por ele) copia o pacote para o
/// cache e lê a cópia; o install4j e o Squirrel extraem para a pasta temporária e leem
/// tudo de novo, junto com o Java ou o .NET (TripleA: 4,3; Mudlet: 7,2); o InstallShield
/// lê ainda o motor dele (FFXIV: 9,7). Errar para mais só deixa a barra mais lenta; para
/// menos, ela para em 99% esperando o fim.
fn leituras_do_pacote(familia: Familia) -> f64 {
    match familia {
        Familia::Nsis | Familia::InstallBuilder => 2.0,
        Familia::SetupFactory => 1.5,
        Familia::Msi | Familia::Burn | Familia::AdvancedInstaller | Familia::InstallAware => 3.0,
        Familia::Install4j => 4.0,
        Familia::InstallShield => 6.0,
        Familia::Squirrel => 7.0,
        // O Velopack lê o pacote mapeado na memória, e o Windows não conta isso como
        // leitura: a régua dele é o que grava, o jogo descompactado (osu!: 2,6 vezes).
        Familia::Velopack => 2.5,
        _ => 1.0,
    }
}

/// Quanto o instalador vai ler, para a porcentagem estimada: ele mesmo, tantas vezes
/// quanto a família costuma ler, e os arquivos de dados ao lado (as partes `.bin`, os
/// `.cab`), uma vez.
fn carga_do_pacote(setup: &Path, familia: Familia) -> u64 {
    let proprio = (std::fs::metadata(setup).map_or(0, |m| m.len()) as f64 * leituras_do_pacote(familia)) as u64;
    let Some(pasta) = setup.parent() else { return proprio };
    let ao_lado: u64 = std::fs::read_dir(pasta)
        .map(|e| {
            e.flatten()
                .map(|e| e.path())
                .filter(|p| p != setup && p.is_file())
                .filter(|p| {
                    let nome = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
                    let ext = nome.rsplit('.').next().unwrap_or("");
                    !nome.contains("optional")
                        && !matches!(ext, "exe" | "txt" | "nfo" | "md5" | "sfv" | "url" | "ico" | "ini" | "inf" | "log" | "jpg"
                            | "png" | "htm" | "html" | "pdf" | "jogo" | "instalando" | "hatchzip" | "bat" | "cmd")
                })
                .map(|p| std::fs::metadata(p).map_or(0, |m| m.len()))
                .sum()
        })
        .unwrap_or(0);
    proprio + ao_lado
}

/// Uma rodada do instalador.
struct Rodada {
    /// O código de saída; `None` se a Vitrine parou de vigiar (fechando).
    codigo: Option<u32>,
    /// Partes do repack apagadas no caminho.
    consumidas: usize,
    /// Por que o piloto desistiu, quando desistiu.
    desistiu: Option<String>,
}

/// Roda o instalador pelo piloto e vigia as partes até ele (e tudo o que ele abriu)
/// sair. O erro é o motivo de o Windows não o ter aberto.
#[allow(clippy::too_many_arguments)]
fn executar(programa: &Path, args: &str, pasta_repack: &Path, log: &Path, partes: &[PathBuf], tamanhos: &[u64],
    apagar_partes: bool, progresso: &Arc<Progresso>, modo: crate::piloto::Modo, destino: Option<&Path>, carga: u64,
    familia: Familia) -> Result<Rodada, String> {
    #[cfg(test)]
    if let Some(recusa) = ensaio::abertura(programa, args, partes, destino, progresso) {
        return Err(recusa);
    }
    // O serviço do Windows Installer, medido desde antes de o instalador abrir.
    let windows_installer = familia.pelo_windows_installer().then(crate::piloto::LeituraDoWindowsInstaller::comecar);
    let mut execucao = crate::piloto::abrir(programa, args, pasta_repack, modo, destino)?;
    progresso.modo.store(
        if execucao.na_tela { 2 } else if modo == crate::piloto::Modo::Assistente { 1 } else { 0 },
        Ordering::Relaxed,
    );
    let inicio = std::time::Instant::now();
    let mut consumo = Consumo::new(partes.len());
    let setup_pid = execucao.pid();
    let mut extra_tratado = String::new();
    let mut desistiu = None;
    let mut cedendo = false;
    let codigo = loop {
        // Com um jogo aberto, o instalador fica com o processador que sobra (ver `Execucao::ceder`).
        if cedendo != crate::prioridade::jogo_a_vista() {
            cedendo = !cedendo;
            execucao.ceder(cedendo);
        }
        if let Some(codigo) = execucao.esperar(1000) {
            break Some(codigo);
        }
        if progresso.parar.load(Ordering::Acquire) {
            // A Vitrine fechando NÃO derruba a instalação calada: o instalador segue
            // sozinho. Só o vigia para — e então para de apagar. (O assistente morre
            // junto: sem o piloto, ninguém responderia as telas dele.)
            break None;
        }
        if let Some(motivo) = execucao.desistiu() {
            execucao.matar();
            let c = execucao.esperar(5000);
            // Um "vou reiniciar [OK]" depois de instalar: instalou, e o reinício fica para
            // depois. Antes de instalar qualquer coisa, é só uma tela que não sei responder.
            if motivo == crate::piloto::PEDE_REINICIO && execucao.instalou_algo() {
                break Some(3010);
            }
            desistiu = Some(motivo);
            break Some(c.unwrap_or(1));
        }
        let agora = inicio.elapsed().as_secs_f64();
        if apagar_partes && !partes.is_empty() {
            let janela = consumo.janela(agora);
            let mut uso = vec![None; partes.len()];
            for i in janela {
                uso[i] = em_uso(&partes[i]);
            }
            for i in consumo.giro(&uso, agora) {
                if std::fs::remove_file(&partes[i]).is_ok() {
                    consumo.marcar_apagada(i);
                    progresso.liberados.fetch_add(tamanhos[i], Ordering::Relaxed);
                }
            }
            progresso.apagadas.store(consumo.apagadas() as u32, Ordering::Relaxed);
            if let Some(i) = consumo.atual(agora) {
                progresso.atual.store(i as u32 + 1, Ordering::Relaxed);
            }
        }
        if let Ok(texto) = std::fs::read_to_string(log) {
            progresso.arquivos.store(texto.matches("Successfully installed the file").count() as u32, Ordering::Relaxed);
            if sucesso_no_log(&texto) {
                cuidar_dos_extras(setup_pid, &texto, &mut extra_tratado);
            }
        }
        /* A PORCENTAGEM: a barra do próprio instalador, lida da janela dele; sem barra
         * (o NSIS calado não mostra nenhuma), quanto ele já leu do pacote. No MSI quem
         * lê é o serviço do Windows Installer, então a leitura dele entra na conta. */
        if let Some(b) = execucao.barra() {
            progresso.marcar_fracao(b, 1);
        } else if execucao.perguntou() {
            // Abriu o assistente: o que leu até aqui foi para se abrir (extrair o motor, o
            // instalador de dentro de um embrulho) e não diz quanto falta. A porcentagem
            // volta com a barra da página de instalar.
            if progresso.fonte.load(Ordering::Relaxed) == 2 {
                progresso.limpar_fracao();
            }
        } else if carga > 0 {
            let mut lido = if familia == Familia::Velopack { execucao.gravado() } else { execucao.lido() };
            if let Some(w) = &windows_installer {
                lido += w.lido();
            }
            if lido > 0 {
                progresso.marcar_fracao((lido as f64 / carga as f64).min(0.99) as f32, 2);
            }
        }
        if let (Ok(v), Ok(mut p)) = (execucao.estado.vendo.lock(), progresso.vendo.lock()) {
            p.clone_from(&v);
        }
    };
    // Quanto a rodada leu perto do tamanho do pacote: é a régua da porcentagem estimada.
    let lido = execucao.lido() + windows_installer.as_ref().map_or(0, |w| w.lido());
    crate::piloto::anotar(&format!(
        "[{}] fim da rodada: código {codigo:?} em {:.1} s; leu {} MB e gravou {} MB (a régua da estimativa: {} MB)",
        programa.file_name().unwrap_or_default().to_string_lossy(),
        inicio.elapsed().as_secs_f64(),
        lido >> 20,
        execucao.gravado() >> 20,
        carga >> 20
    ));
    Ok(Rodada { codigo, consumidas: consumo.apagadas(), desistiu })
}

/* ------------------------------------------------------------------ */
/* Autoextraíveis e imagens de disco                                  */
/* ------------------------------------------------------------------ */

/// A pasta onde um autoextraível despeja os arquivos: ao lado do destino, no mesmo disco.
fn pasta_de_extracao(destino: &Path) -> PathBuf {
    let nome = destino.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Jogo".into());
    destino.with_file_name(format!("{nome} (extraindo)"))
}

fn vazia(pasta: &Path) -> bool {
    std::fs::read_dir(pasta).map_or(true, |mut e| e.next().is_none())
}

/// O instalador de uma pasta pelo nome (`setup.exe` primeiro, depois `install*.exe`),
/// quando o binário não diz a família. Desce pastas que só embrulham outra, como o `achar`.
fn instalador_pelo_nome(pasta: &Path) -> Option<PathBuf> {
    let mut dir = pasta.to_path_buf();
    for _ in 0..=2 {
        let mut achados: Vec<(bool, String, PathBuf)> = std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
            .filter_map(|p| {
                let n = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
                ((n.starts_with("setup") || n.starts_with("install")) && !recusado(&n) && !e_redistribuivel(&n))
                    .then(|| (n != "setup.exe", n, p))
            })
            .collect();
        achados.sort();
        if let Some((_, _, p)) = achados.into_iter().next() {
            return Some(p);
        }
        let sub: Vec<PathBuf> = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        if sub.len() != 1 {
            return None;
        }
        dir = sub.into_iter().next()?;
    }
    None
}

/// Autoextraível (7-Zip, WinRAR, IExpress): os arquivos saem numa pasta ao lado do
/// destino, e então se vê o que são. Um instalador lá dentro instala, e a pasta sai;
/// um jogo lá dentro vira o destino.
fn instalar_extraindo(setup: &Path, familia: Familia, destino: &Path, progresso: &Arc<Progresso>, nivel: u32) -> Resultado {
    let falha = |motivo: String| {
        progresso.fase.store(2, Ordering::Release);
        Resultado { motivo, ..Default::default() }
    };
    let pasta = pasta_de_extracao(destino);
    // Sobra de uma extração interrompida: é desta casa, e recomeça do zero.
    let _ = std::fs::remove_dir_all(&pasta);
    if std::fs::create_dir_all(&pasta).is_err() {
        return falha(format!("não consegui criar a pasta {}", pasta.display()));
    }
    let foto = crate::instalado_onde::Foto::tirar();
    let args = argumentos_de_extracao(familia, &pasta).unwrap_or_default();
    let carga = std::fs::metadata(setup).map_or(0, |m| m.len());
    let origem = setup.parent().unwrap_or(Path::new(".")).to_path_buf();
    let rodada = match executar(setup, &args, &origem, &novo_log(), &[], &[], false, progresso, crate::piloto::Modo::Calado, Some(&pasta), carga, familia) {
        Ok(r) => r,
        Err(motivo) => {
            let _ = std::fs::remove_dir_all(&pasta);
            return falha(motivo);
        }
    };
    if rodada.codigo.is_none() {
        return Resultado { motivo: FECHOU.into(), ..Default::default() };
    }
    if vazia(&pasta) {
        let _ = std::fs::remove_dir(&pasta);
        // O embrulho rodou um instalador de dentro (o `Setup=` do WinRAR): vale onde ele pôs.
        if codigo_de_sucesso(rodada.codigo) {
            if let Some(onde) = foto.onde() {
                progresso.fase.store(1, Ordering::Release);
                let exe = foto.alvos_novos().into_iter().find(|a| dentro(&onde, a));
                return Resultado { ok: true, codigo: rodada.codigo, pasta: Some(onde), exe, ..Default::default() };
            }
        }
        let mut r = falha(rodada.desistiu.clone().unwrap_or_else(|| {
            format!("o autoextraível não extraiu nada (código {})", rodada.codigo.unwrap_or(0) as i32)
        }));
        r.na_tela = rodada.desistiu.is_some();
        return r;
    }
    crate::piloto::anotar(&format!("[{}] extraído em {}", setup.display(), pasta.display()));
    let instalar_de_dentro = |de_dentro: &Path| {
        progresso.limpar_fracao();
        let r = instalar_aqui(de_dentro, destino, &novo_log(), false, progresso, nivel + 1);
        // O jogo instalado dentro da própria pasta extraída (um setup que ignora o
        // destino e instala "ao lado") fica com ela.
        if !r.pasta.as_deref().is_some_and(|p| dentro(&pasta, p)) {
            let _ = std::fs::remove_dir_all(&pasta);
        }
        r
    };
    if let Some(de_dentro) = achar(&pasta) {
        return instalar_de_dentro(&de_dentro);
    }
    if executavel(&pasta).is_some() {
        // Pacote de arquivos: a pasta extraída é o jogo.
        let _ = std::fs::remove_dir(destino);
        let final_ = if std::fs::rename(&pasta, destino).is_ok() { destino.to_path_buf() } else { pasta.clone() };
        progresso.fase.store(1, Ordering::Release);
        return Resultado { ok: true, codigo: rodada.codigo, pasta: Some(final_), ..Default::default() };
    }
    if let Some(de_dentro) = instalador_pelo_nome(&pasta) {
        return instalar_de_dentro(&de_dentro);
    }
    let _ = std::fs::remove_dir_all(&pasta);
    falha("o autoextraível não trouxe jogo nem instalador".into())
}

/// Imagem de disco: o Windows monta (o mesmo do duplo clique no Explorer), o instalador
/// de dentro roda pelo caminho de sempre, e ela é desmontada no fim. Jogo pronto no
/// disco, sem instalador: a cópia é a instalação.
fn instalar_imagem(iso: &Path, destino: &Path, progresso: &Arc<Progresso>, nivel: u32) -> Resultado {
    let falha = |motivo: String| {
        progresso.fase.store(2, Ordering::Release);
        Resultado { motivo, ..Default::default() }
    };
    // A marca da internet passaria para cada arquivo de dentro.
    crate::piloto::tirar_marca_da_internet(iso);
    // Montada até o fim desta função: soltar é desmontar (ver `imagem_disco`).
    let montada = match crate::imagem_disco::montar(iso) {
        Ok(m) => m,
        Err(e) => return falha(e),
    };
    let raiz = montada.raiz();
    crate::piloto::anotar(&format!("[{}] montada em {}", iso.display(), raiz.display()));
    // O autorun por último: costuma ser um menu desenhado, e não o instalador.
    let de_dentro = achar(raiz).or_else(|| instalador_pelo_nome(raiz)).or_else(|| do_autorun(raiz));
    match de_dentro {
        Some(setup) => instalar_aqui(&setup, destino, &novo_log(), false, progresso, nivel + 1),
        None if executavel(raiz).is_some() => match copiar_pasta(raiz, destino, progresso) {
            Ok(()) => {
                progresso.fase.store(1, Ordering::Release);
                Resultado { ok: true, codigo: Some(0), pasta: Some(destino.to_path_buf()), ..Default::default() }
            }
            Err(e) => falha(format!("não consegui copiar o jogo do disco: {e}")),
        },
        None => falha("a imagem de disco não tem instalador nem jogo".into()),
    }
}

/// O `open=` do `autorun.inf` de um disco: o programa que o Windows rodaria ao inserir.
fn do_autorun(raiz: &Path) -> Option<PathBuf> {
    let texto = std::fs::read(raiz.join("autorun.inf")).ok()?;
    let texto = String::from_utf8_lossy(&texto);
    let valor = texto.lines().find_map(|l| {
        let (chave, valor) = l.trim().split_once('=')?;
        chave.trim().eq_ignore_ascii_case("open").then(|| valor.trim().to_string())
    })?;
    let exe = valor.trim_start_matches('"').split(['"', ' ']).next()?.trim_start_matches(['\\', '/']).to_string();
    let caminho = raiz.join(exe);
    let nome = caminho.file_name()?.to_string_lossy().to_ascii_lowercase();
    (caminho.is_file() && nome.ends_with(".exe") && !recusado(&nome) && !e_redistribuivel(&nome)).then_some(caminho)
}

/// Copia o disco inteiro para o destino, contando os bytes na porcentagem. O que vem
/// de um CD chega "somente leitura", e o jogo precisa gravar nos próprios arquivos.
#[allow(clippy::permissions_set_readonly_false)]
fn copiar_pasta(origem: &Path, destino: &Path, progresso: &Arc<Progresso>) -> std::io::Result<()> {
    let mut arquivos = Vec::new();
    let mut pilha = vec![origem.to_path_buf()];
    while let Some(dir) = pilha.pop() {
        for e in std::fs::read_dir(&dir)?.flatten() {
            let p = e.path();
            if p.is_dir() {
                pilha.push(p);
            } else {
                arquivos.push((p, e.metadata().map_or(0, |m| m.len())));
            }
        }
    }
    progresso.total.store(arquivos.iter().map(|(_, t)| t).sum(), Ordering::Relaxed);
    let mut feito = 0u64;
    for (p, t) in arquivos {
        if progresso.parar.load(Ordering::Acquire) {
            return Err(std::io::Error::other("interrompido"));
        }
        let alvo = destino.join(p.strip_prefix(origem).unwrap_or(&p));
        if let Some(pai) = alvo.parent() {
            std::fs::create_dir_all(pai)?;
        }
        std::fs::copy(&p, &alvo)?;
        if let Ok(meta) = std::fs::metadata(&alvo) {
            let mut permissao = meta.permissions();
            if permissao.readonly() {
                permissao.set_readonly(false);
                let _ = std::fs::set_permissions(&alvo, permissao);
            }
        }
        feito += t;
        progresso.lido.store(feito, Ordering::Relaxed);
    }
    Ok(())
}

/// O último recurso, quando a pessoa pede depois de o piloto desistir (um número de
/// série, uma senha): o instalador na tela de verdade, como um duplo clique. A foto
/// diz depois onde ele pôs o jogo.
pub fn instalar_na_tela(setup: &Path, progresso: &Arc<Progresso>) -> Resultado {
    /* NA TELA TAMBÉM ESPERA A VEZ. A foto de antes e depois é a mesma dos calados: com
     * outro instalador rodando junto, o atalho e a desinstalação DELE apareciam como o
     * lugar deste jogo, o cartão abria o outro jogo, e o marcador ia parar na pasta dele. */
    let Some(_vez) = vez(progresso) else { return Resultado { motivo: FECHOU.into(), ..Default::default() } };
    let foto = crate::instalado_onde::Foto::tirar();
    let pasta_setup = setup.parent().unwrap_or(Path::new(".")).to_path_buf();
    progresso.modo.store(2, Ordering::Relaxed);
    let Some(mut execucao) = crate::piloto::abrir_na_tela(setup, "", &pasta_setup) else { return nao_abriu() };
    let codigo = loop {
        if let Some(c) = execucao.esperar(1000) {
            break Some(c);
        }
        if progresso.parar.load(Ordering::Acquire) {
            break None;
        }
        // Quem responde é a pessoa; a Tungsten só lê a barra da janela dele (e o título).
        if let Some(b) = execucao.barra() {
            progresso.marcar_fracao(b, 1);
        }
        if let (Ok(v), Ok(mut p)) = (execucao.estado.vendo.lock(), progresso.vendo.lock()) {
            p.clone_from(&v);
        }
    };
    let ok = codigo_de_sucesso(codigo);
    progresso.fase.store(if ok { 1 } else { 2 }, Ordering::Release);
    let pasta = if ok { foto.onde() } else { None };
    let exe = pasta.as_deref().and_then(|p| foto.alvos_novos().into_iter().find(|a| dentro(p, a)));
    let motivo = match codigo {
        None => FECHOU.into(),
        Some(_) if ok => String::new(),
        Some(c) => format!("o instalador saiu com o código {}", c as i32),
    };
    Resultado { ok, codigo, pasta, exe, motivo, na_tela: false, notas: Vec::new() }
}

/// O setup abortou porque um arquivo da pasta temporária dele (`is-XXXX.tmp`)
/// não existia: o sintoma de um componente que seria baixado numa página do
/// assistente que o modo silencioso pula.
pub fn faltou_arquivo_temporario(log: &str) -> bool {
    log.contains("User canceled the installation process")
        && log.lines().any(|l| l.contains("does not exist") && l.contains("\\is-") && l.contains(".tmp\\"))
}

/// A linha `Components=` do INF do `/SAVEINF`.
pub fn componentes_do_inf(inf: &str) -> Option<Vec<String>> {
    let linha = inf.lines().find_map(|l| l.trim().strip_prefix("Components="))?;
    let todos: Vec<String> = linha.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    (!todos.is_empty()).then_some(todos)
}

/// Componente que é redistribuível do sistema (Visual C++, DirectX, .NET,
/// PhysX, XNA, OpenAL, pré-requisitos da Unreal), pelo nome.
pub fn extra_de_sistema(nome: &str) -> bool {
    let nome = nome.to_ascii_lowercase();
    nome.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).any(|t| {
        let digitos = |resto: &str| !resto.is_empty() && resto.chars().all(|c| c.is_ascii_digit());
        matches!(t, "vc" | "vcredist" | "vcrt" | "msvc" | "redist" | "redists" | "redistributable" | "directx" | "dx"
            | "dotnet" | "netfx" | "physx" | "xna" | "openal" | "prereq" | "prereqs" | "ue4prereq" | "ue5prereq")
            || t.starts_with("vcredist") || t.starts_with("directx") || t.starts_with("dotnet") || t.starts_with("physx")
            || t.strip_prefix("dx").is_some_and(digitos) || t.strip_prefix("net").is_some_and(digitos)
            || t.strip_prefix("vc").is_some_and(digitos)
    })
}

/// Os componentes sem os extras de sistema; `None` se não sobra nada ou se nada sai.
pub fn sem_extras_de_sistema(todos: &[String]) -> Option<Vec<String>> {
    let manter: Vec<String> = todos.iter().filter(|c| !extra_de_sistema(c)).cloned().collect();
    (!manter.is_empty() && manter.len() < todos.len()).then_some(manter)
}

/// O processo do desempacotador do caminho direto. `ShellExecuteEx`, e não
/// `CreateProcess`: ele precisa de administrador, e só o shell sabe pedir a elevação.
struct Processo(windows::Win32::Foundation::HANDLE);

impl Processo {
    fn matar(&self) {
        unsafe {
            let _ = windows::Win32::System::Threading::TerminateProcess(self.0, 1);
        }
    }
    fn esperar(&self, ms: u32) -> Option<u32> {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
        unsafe {
            if WaitForSingleObject(self.0, ms) != WAIT_OBJECT_0 {
                return None;
            }
            let mut codigo = 0u32;
            GetExitCodeProcess(self.0, &mut codigo).ok()?;
            Some(codigo)
        }
    }
}

impl Drop for Processo {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// `runas` pede a elevação (o aviso do UAC, onde o Windows mostra um).
fn abrir_como(setup: &Path, args: &str, pasta: &Path, verbo: &str, visivel: bool) -> Option<Processo> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
    let arquivo = setup.as_os_str().encode_wide_nul();
    let parametros = std::ffi::OsStr::new(args).encode_wide_nul();
    let diretorio = pasta.as_os_str().encode_wide_nul();
    let verbo = std::ffi::OsStr::new(verbo).encode_wide_nul();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verbo.as_ptr()),
        lpFile: PCWSTR(arquivo.as_ptr()),
        lpParameters: PCWSTR(parametros.as_ptr()),
        // O diretório de trabalho é a pasta do instalador: SFX sem destino
        // extrai no diretório de trabalho, que poderia ser qualquer lugar.
        lpDirectory: PCWSTR(diretorio.as_ptr()),
        nShow: if visivel { SW_SHOWNORMAL.0 } else { SW_HIDE.0 },
        ..Default::default()
    };
    unsafe {
        crate::foco_trava::liberar();
        ShellExecuteExW(&mut info).ok()?;
    }
    (!info.hProcess.is_invalid()).then_some(Processo(info.hProcess))
}

/* ------------------------------------------------------------------ */
/* Onde o jogo ficou                                                  */
/* ------------------------------------------------------------------ */

/// A pasta do jogo pelo log do Inno: `Directory for uninstall files:`.
pub fn pasta_do_log(log: &str) -> Option<PathBuf> {
    let linha = log.lines().find_map(|l| l.split_once("Directory for uninstall files:").map(|(_, d)| d.trim()))?;
    let pasta = PathBuf::from(linha);
    (pasta.is_dir() && pasta.parent().is_some() && !de_sistema(&pasta)).then_some(pasta)
}

fn de_sistema(p: &Path) -> bool {
    let p = p.to_string_lossy().to_ascii_lowercase();
    [std::env::temp_dir(), PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())),
        PathBuf::from(std::env::var_os("PROGRAMDATA").unwrap_or_default()),
        PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())]
        .iter()
        .map(|r| r.to_string_lossy().to_ascii_lowercase())
        .any(|r| !r.is_empty() && p.starts_with(&r))
}

const PASTAS_REDIST: [&str; 14] = ["_commonredist", "commonredist", "steamworks shared", "redist", "redists", "_redist",
    "directx", "dotnet", "dotnetfx", "vcredist", "openal", "physx", "prerequisites", "prereq"];
const EXE_REDIST: [&str; 11] = ["vcredist", "vc_redist", "dotnetfx", "dxsetup", "dxwebsetup", "directx", "oalinst",
    "xnafx", "physx", "ue4prereqsetup", "uninstall"];
const EXE_AUXILIAR: [&str; 11] = [crate::dlss5::AJUDANTE, "quicksfv.exe", "unitycrashhandler32.exe", "unitycrashhandler64.exe", "crashreportclient.exe",
    "crashpad_handler.exe", "unrealcefsubprocess.exe", "epicwebhelper.exe", "dotnet.exe", "javaw.exe", "java.exe"];
/// Pastas que nunca têm o jogo: anti-cheat (o crack roda o jogo sem ele), os cracks
/// alternativos que a FitGirl deixa ao lado (`NoDVD`) e as ferramentas do motor.
const PASTAS_NAO_JOGO: [&str; 7] = ["easyanticheat", "battleye", "nodvd", "crack", "cracks", "thirdparty", "__installer"];
/// Começos de nome de executável que não são o jogo.
const EXE_NAO_JOGO: [&str; 9] = ["easyanticheat", "eac_", "battleye", "beservice", "be_service", "language selector",
    "languageselector", "language changer", "start_protected_game"];

/// Redistribuível do sistema pelo nome do executável (Visual C++, DirectX, .NET, PhysX,
/// OpenAL, XNA, os pré-requisitos da Unreal) e o conferidor da FitGirl. O do instalador
/// não roda (ver `extra`): depois de instalar, `runtimes` instala só o que o jogo pede e
/// o Windows não tem.
pub fn e_redistribuivel(nome: &str) -> bool {
    let n = nome.to_ascii_lowercase();
    let n = n.rsplit(['\\', '/']).next().unwrap_or(&n);
    EXE_REDIST.iter().filter(|r| **r != "uninstall").any(|r| n.starts_with(r))
        || ["vc_", "ndp4", "ndp3", "ndp2", "windowsdesktop-runtime", "aspnetcore-runtime", "dotnet-runtime", "netfx",
            "dxwebsetup", "oalinst", "ue5prereq", "ueprereq", "quicksfv", "msxml"]
            .iter()
            .any(|r| n.starts_with(r))
}

/// Instaladores com nome qualquer, reconhecidos pelo binário quando o download
/// terminou: o cartão deles diz "Instalar", e não "Jogar".
static LEMBRADOS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

pub fn lembrar_instalador(alvo: &str) {
    let chave = alvo.to_lowercase();
    if let Ok(mut lista) = LEMBRADOS.write() {
        if !lista.contains(&chave) {
            lista.push(chave);
        }
    }
}

pub fn instalador_lembrado(alvo: &str) -> bool {
    LEMBRADOS.read().is_ok_and(|lista| !lista.is_empty() && lista.contains(&alvo.to_lowercase()))
}

/// O nome (em minúsculas) é de uma pasta que nunca tem o jogo: os redistribuíveis, o
/// anti-cheat, os cracks alternativos.
pub fn pasta_sem_jogo(nome: &str) -> bool {
    PASTAS_REDIST.contains(&nome) || PASTAS_NAO_JOGO.contains(&nome)
}

/// O nome (em minúsculas) é de um executável que com certeza não é o jogo.
pub fn nao_e_o_jogo(nome: &str) -> bool {
    recusado(nome) || nome.starts_with("setup") || nome.starts_with("install")
        || EXE_AUXILIAR.contains(&nome) || EXE_REDIST.iter().any(|r| nome.starts_with(r))
        || EXE_NAO_JOGO.iter().any(|r| nome.starts_with(r))
}

/// O executável do jogo numa pasta instalada.
///
/// O DA UNREAL GANHA (`*-Win64-Shipping.exe`): é o jogo, e o lançador da raiz só o abre.
/// Depois, o MAIOR: o jogo pesa mais que o lançador de configurações ao lado. A regra
/// antiga era "o mais raso primeiro", e com ela o Dragon Ball FighterZ abria o
/// instalador do EasyAntiCheat (0,8 MB, uma pasta abaixo) no lugar do jogo (178 MB, três).
pub fn executavel(pasta: &Path) -> Option<PathBuf> {
    let mut melhor: Option<(bool, u64, std::cmp::Reverse<usize>, PathBuf)> = None;
    let mut pilha = vec![(pasta.to_path_buf(), 0usize)];
    while let Some((dir, nivel)) = pilha.pop() {
        let Ok(entradas) = std::fs::read_dir(&dir) else { continue };
        for entrada in entradas.flatten() {
            let p = entrada.path();
            let nome = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            if p.is_dir() {
                if nivel < 4 && !PASTAS_REDIST.contains(&nome.as_str()) && !PASTAS_NAO_JOGO.contains(&nome.as_str()) {
                    pilha.push((p, nivel + 1));
                }
                continue;
            }
            if !nome.ends_with(".exe") || nao_e_o_jogo(&nome) {
                continue;
            }
            let unreal = nome.ends_with("-shipping.exe");
            let bytes = entrada.metadata().map(|m| m.len()).unwrap_or(0);
            let chave = (unreal, bytes, std::cmp::Reverse(nivel));
            if melhor.as_ref().is_none_or(|(u, b, n, _)| chave > (*u, *b, *n)) {
                melhor = Some((unreal, bytes, std::cmp::Reverse(nivel), p));
            }
        }
    }
    melhor.map(|(_, _, _, p)| p)
}

/* ------------------------------------------------------------------ */
/* Apagar o que foi baixado                                           */
/* ------------------------------------------------------------------ */

/// `filho` está dentro de `pai` (ou é ele)? Por componentes, para que
/// `Jogos\Hades` não pareça conter `Jogos\Hades2`.
pub fn dentro(pai: &Path, filho: &Path) -> bool {
    let a: Vec<String> = pai.components().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).collect();
    let b: Vec<String> = filho.components().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).collect();
    b.len() >= a.len() && a == b[..a.len()]
}

/// Por que NÃO apagar a pasta baixada, ou `None` quando pode. Na dúvida, não.
pub fn recusa_apagar(baixado: &Path, raiz: &Path, instalado: Option<&Path>) -> Option<&'static str> {
    let Some(instalado) = instalado else {
        return Some("não sei em que pasta o jogo foi instalado");
    };
    if dentro(baixado, instalado) {
        return Some("o jogo foi instalado dentro da própria pasta baixada");
    }
    if dentro(baixado, raiz) {
        return Some("a pasta baixada contém a raiz de downloads");
    }
    if !dentro(raiz, baixado) {
        return Some("a pasta baixada não está dentro da pasta de downloads do Matrix");
    }
    if !baixado.exists() {
        return Some("a pasta já não existe");
    }
    None
}

/// Há na pasta baixada outro instalador que ainda não rodou (a expansão, a correção)? O GOG entrega tudo
/// lado a lado, e só o principal é instalado: apagar a pasta levava o resto sem uso.
pub fn outro_por_instalar(baixado: &Path, setup: &Path) -> bool {
    let mut pastas = vec![baixado.to_path_buf()];
    for nivel in 0..3 {
        let mut dentro = Vec::new();
        for p in pastas.iter().filter_map(|p| std::fs::read_dir(p).ok()).flat_map(|e| e.flatten().map(|e| e.path())) {
            let nome = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            if p.is_dir() {
                if !nome.contains("redist") && nome != "directx" { dentro.push(p); }
                continue;
            }
            let extensao = nome.rsplit('.').next().unwrap_or("");
            let instala = matches!(extensao, "msi" | "iso") || extensao == "exe" && (nome_de_instalador(&nome) || nome.starts_with("patch"));
            if instala && p != setup && !e_redistribuivel(&nome) && std::fs::metadata(&p).is_ok_and(|m| m.len() >= 1 << 20) {
                return true;
            }
        }
        if nivel < 2 { pastas = dentro; }
    }
    false
}

/// O instalador principal entre vários: o que traz mais bytes, contando os `nome-1.bin` dele. O
/// GOG entrega o jogo, as expansões e as correções lado a lado, todos chamados `setup_...`.
pub fn principal(mut instaladores: Vec<PathBuf>) -> Option<PathBuf> {
    let peso = |p: &PathBuf| -> (bool, u64) {
        let nome = p.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let partes: u64 = std::fs::read_dir(p.parent().unwrap_or(Path::new(".")))
            .map(|e| {
                e.flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                        n.ends_with(".bin") && n.strip_prefix(&nome).is_some_and(|r| r.starts_with('-'))
                    })
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum()
            })
            .unwrap_or(0);
        (!nome.starts_with("patch"), std::fs::metadata(p).map_or(0, |m| m.len()) + partes)
    };
    // Empate: o primeiro pelo nome, sempre o mesmo.
    instaladores.sort_by(|a, b| b.cmp(a));
    instaladores.into_iter().max_by_key(peso)
}

#[cfg(test)]
#[path = "instalador_ensaio.rs"]
mod ensaio;

#[cfg(test)]
mod tests {
    use super::*;

    /// O jogo pronto dentro de uma imagem: monta, copia e desmonta. A que não presta diz por quê.
    #[test]
    #[ignore = "monta um disco de verdade (uma imagem de 400 KB, por instantes)"]
    fn o_jogo_da_imagem_e_copiado_e_ela_sai() {
        use crate::imagem_disco::tests::{imagem, Pasta, SEM_AVISO};
        let d = Pasta::nova("instala");
        let iso = d.gravar("Jogo do João.iso", &imagem(&[("JOGO.EXE", b"o jogo"), SEM_AVISO]));
        let destino = d.0.join("instalado");
        let discos = || unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        let antes = discos();
        let r = instalar_imagem(&iso, &destino, &Arc::new(Progresso::default()), 0);
        assert!(r.ok, "{}", r.motivo);
        assert_eq!(std::fs::read(destino.join("JOGO.EXE")).unwrap(), b"o jogo");
        // A letra some um instante depois da desmontagem.
        let t = std::time::Instant::now();
        while discos() != antes && t.elapsed().as_secs() < 5 { std::thread::sleep(std::time::Duration::from_millis(5)); }
        assert_eq!(discos(), antes);
        let ruim = d.gravar("ruim.iso", &[0x55; 100_000]);
        let r = instalar_imagem(&ruim, &destino, &Arc::new(Progresso::default()), 0);
        assert!(!r.ok && r.motivo.contains("corrompida"), "{}", r.motivo);
    }

    /// O jogo, e não a expansão nem a correção, seja qual for a ordem da pasta.
    #[test]
    fn entre_varios_instaladores_vale_o_do_jogo() {
        let dir = std::env::temp_dir().join(format!("vitrine-principal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (nome, bytes) in [("setup_jogo_1.0.exe", 10usize), ("setup_jogo_1.0-1.bin", 5000), ("setup_jogo_dlc_1.0.exe", 900), ("patch_jogo_1.1.exe", 9000)] {
            std::fs::write(dir.join(nome), vec![0u8; bytes]).unwrap();
        }
        let todos = ["patch_jogo_1.1.exe", "setup_jogo_1.0.exe", "setup_jogo_dlc_1.0.exe"].map(|n| dir.join(n)).to_vec();
        assert_eq!(principal(todos).unwrap().file_name().unwrap(), "setup_jogo_1.0.exe");
        assert_eq!(principal(Vec::new()), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// O desempacotador que terminou com o Tungsten fechado é reconhecido pelos arquivos dele.
    #[test]
    fn acha_o_desempacotador_que_terminou_sozinho() {
        let temp = std::env::temp_dir().join(format!("vitrine-antes-{}", std::process::id()));
        let (a, b) = (temp.join("vitrine-dodi-1-1"), temp.join("vitrine-dodi-2-2"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let linha = |p: &str| format!("{}\n", serde_json::json!({"event": "archive", "index": 0, "path": p}));
        std::fs::write(a.join("progresso.jsonl"), linha("D:\\Jogos\\X\\data1.doi") + "{\"event\":\"done\",\"code\":0}\n").unwrap();
        std::fs::write(b.join("progresso.jsonl"), linha("D:\\Jogos\\Y\\data1.doi")).unwrap();
        assert_eq!(desempacotador_de_antes(&temp, &[PathBuf::from("d:\\jogos\\x\\DATA1.doi")]), vec![(a.clone(), true)]);
        assert_eq!(desempacotador_de_antes(&temp, &[PathBuf::from("D:\\Jogos\\Y\\data1.doi")]), vec![(b.clone(), false)]);
        assert!(desempacotador_de_antes(&temp, &[PathBuf::from("D:\\Jogos\\Z\\data1.doi")]).is_empty());
        let _ = std::fs::remove_dir_all(temp);
    }


    /// O instalador na tela também espera a vez: com outro rodando, a foto de antes e depois
    /// veria o jogo dele. Fechando na espera, sai sem abrir nada.
    #[test]
    fn na_tela_espera_a_vez() {
        let _outro = segurar_a_vez();
        let progresso = Arc::new(Progresso::default());
        progresso.parar.store(true, Ordering::Release);
        let r = instalar_na_tela(Path::new(r"C:\nao-existe\setup.exe"), &progresso);
        assert_eq!(r.motivo, FECHOU, "esperou a vez, e não tentou abrir o setup");
    }

    /// O setup rodando é achado pelo arquivo, e o código de saída dele é lido depois que ele
    /// sai, mesmo sem ser filho da Tungsten (o `cmd` do Windows, copiado como `setup.exe`; o
    /// `ping` sai com erro no PC em que a própria máquina não responde).
    #[test]
    fn o_de_fora_e_esperado_ate_sair_com_o_codigo() {
        let pasta = pasta_de_teste("de-fora");
        let setup = pasta.join("setup.exe");
        let sistema = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        std::fs::copy(sistema.join("System32").join("cmd.exe"), &setup).unwrap();
        use std::os::windows::process::CommandExt;
        let mut filho = std::process::Command::new(&setup)
            .raw_arg("/d /c ping -n 3 127.0.0.1 >nul & exit 0")
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let pids = processos_usando(&setup).unwrap_or_default();
        assert!(pids.contains(&filho.id()), "{pids:?} sem {}", filho.id());
        let codigo = esperar_o_de_fora(&setup, &AtomicBool::new(false));
        assert_eq!(codigo, Some(Some(0)));
        assert_eq!(em_uso(&setup), Some(false));
        let _ = filho.wait();
        let r = resultado_de_fora("", &pasta, Some(0), "x");
        assert!(r.ok && r.motivo.is_empty());
        let r = resultado_de_fora("", &pasta, Some(1), "saiu sem terminar");
        assert!(!r.ok && r.motivo == "saiu sem terminar" && r.pasta.is_none(), "pasta sem jogo não é jogo instalado");
        let _ = std::fs::remove_dir_all(&pasta);
    }

    fn pasta_de_teste(nome: &str) -> PathBuf {
        let pasta = std::env::temp_dir().join(format!("vitrine-teste-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pasta);
        std::fs::create_dir_all(&pasta).unwrap();
        pasta
    }

    #[test]
    fn fitgirl_vai_pelo_caminho_direto_e_deixa_os_bonus() {
        let pasta = pasta_de_teste("fitgirl");
        let arc = |nome: &str| std::fs::write(pasta.join(nome), b"ArC\x01resto").unwrap();
        std::fs::write(pasta.join("setup.exe"), b"MZ").unwrap();
        for nome in ["fg-10.bin", "fg-02.bin", "fg-01.bin", "fg-selective-english.bin", "fg-optional-bonus.bin"] { arc(nome); }
        let setup = pasta.join("setup.exe");
        let nomes: Vec<String> = arquivos_fitgirl(&setup).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(nomes, ["fg-01.bin", "fg-02.bin", "fg-10.bin", "fg-selective-english.bin"], "ordem natural, escolhidos depois, bônus fora");
        assert!(e_fitgirl(&setup) && e_direto(&setup) && !e_dodi(&setup));
        let opcionais: Vec<String> = opcionais_diretos(&setup).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(opcionais, ["fg-optional-bonus.bin"]);
        // Uma parte que não é FreeArc: o caminho direto não sabe, vale o setup.
        std::fs::write(pasta.join("fg-03.bin"), b"Rar!").unwrap();
        assert!(!e_fitgirl(&setup));
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn so_a_serie_inteira_dispensa_o_instalador() {
        let s = |v: &[&str]| serie_inteira(&v.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        assert!(s(&["data1.arc", "data2.arc"]) && s(&["Game-02.bin", "Game-01.bin", "Game-03.bin"]) && s(&["jogo.arc"]) && s(&["p0.bin", "p1.bin"]));
        assert!(!s(&["data1.arc", "data3.arc"]), "falta uma parte");
        assert!(!s(&["data2.arc", "data3.arc"]) && !s(&["data2.arc"]), "falta a primeira");
        assert!(!s(&["data1.arc", "data2.bin"]) && !s(&["data1.arc", "russian.arc"]) && !s(&["bonus1.arc"]) && !s(&[]));
    }

    #[test]
    fn outro_repack_de_freearc_e_reconhecido_pelo_conteudo() {
        use crate::freearc::testes::guardado;
        let pasta = pasta_de_teste("outro-repack");
        let setup = pasta.join("setup.exe");
        let jogo: &[(&str, &[u8])] = &[("jogo.exe", b"MZ"), ("dados.pak", b"dados")];
        let som: &[(&str, &[u8])] = &[("som.pak", b"som")];
        std::fs::write(&setup, pe_de_teste(b".text\0\0\0", b"Inno Setup Setup Data (5.5.1)", b"")).unwrap();
        std::fs::write(pasta.join("data1.arc"), guardado("", jogo)).unwrap();
        std::fs::write(pasta.join("data2.arc"), guardado("som", som)).unwrap();
        std::fs::write(pasta.join("leia.txt"), b"oi").unwrap();
        assert_eq!(familia(&setup), Familia::Inno);
        let nomes = || arquivos_diretos(&setup).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(nomes(), ["data1.arc", "data2.arc"]);
        assert!(e_de_outro_repack(&setup) && e_direto(&setup) && !e_dodi(&setup) && !e_fitgirl(&setup));
        // Cada dúvida devolve o repack ao instalador dele.
        let com = |nome: &str, dado: &[u8]| {
            std::fs::write(pasta.join(nome), dado).unwrap();
            let direto = e_direto(&setup);
            std::fs::remove_file(pasta.join(nome)).unwrap();
            direto
        };
        assert!(!com("russian.arc", &guardado("", &[("ru.pak", b"ru")])), "um idioma à parte: quem escolhe é o instalador");
        assert!(!com("setup-1.bin", &vec![7u8; 2 << 20]), "uma parte grande que não se sabe ler");
        assert!(!com("data3.arc", &guardado("", &[("jogo.exe.xdelta", b"c")])), "falta aplicar a correção");
        assert!(!com("data3.arc", &guardado("work", &[("fim.bat", b"x")])) && !com("data3.arc", &guardado("", &[("Unpack audio.bat", b"x")])), "o roteiro que o instalador roda");
        assert!(com("data3.arc", &guardado("", &[("config_directory.bat", b"x")])), "o do próprio jogo não atrapalha");
        assert!(!com("data3.arc", &guardado("", &[("JOGO.exe", b"MZ")])), "duas partes com o mesmo arquivo");
        assert!(!com("data3.arc", &guardado("..", &[("fora.dll", b"MZ")])), "escreveria fora da pasta do jogo");
        assert!(!com("data3.arc", b"ArC\x01estragado"), "o índice não abre");
        assert!(e_direto(&setup));
        std::fs::write(&setup, pe_de_teste(b".text\0\0\0", b"outro instalador", b"")).unwrap();
        assert!(!e_direto(&setup), "não é Inno");
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn a_lista_do_setup_diz_se_ele_sai_da_pasta_do_jogo() {
        assert!(!instala_fora("Listing \"Jogo\"\n - \"tmp\\unarc.dll\" [temp] (300 KiB)\n - \"app\\cfg\\a.ini\" (1 KiB)\nDone."));
        assert!(instala_fora(" - \"tmp\\unarc.dll\" [temp] (300 KiB)\n - \"userdocs\\Jogo\\save.dat\" (1 KiB)"));
        assert!(!instala_fora(""));
    }

    #[test]
    fn o_jogo_de_outro_repack_so_vale_conferido() {
        let pasta = pasta_de_teste("outro-conferido");
        let (soltos, destino) = (pasta.join("app"), pasta.join("jogo"));
        std::fs::create_dir_all(soltos.join("cfg")).unwrap();
        std::fs::create_dir_all(destino.join("som")).unwrap();
        std::fs::write(soltos.join("cfg/idioma.ini"), b"pt").unwrap();
        std::fs::write(destino.join("jogo.exe"), vec![0u8; 300]).unwrap();
        let indices = [Some(crate::freearc::Indice { arquivos: vec![("jogo.exe".into(), 300), ("som/a.pak".into(), 3)], ..Default::default() })];
        assert!(fechar_de_outro(&indices, &soltos, &destino).is_err(), "falta um arquivo");
        std::fs::write(destino.join("som/a.pak"), b"12").unwrap();
        assert!(fechar_de_outro(&indices, &soltos, &destino).is_err(), "saiu pela metade");
        assert!(!destino.join("cfg").exists());
        std::fs::write(destino.join("som/a.pak"), b"123").unwrap();
        assert_eq!(fechar_de_outro(&indices, &soltos, &destino), Ok(()));
        assert_eq!(std::fs::read(destino.join("cfg/idioma.ini")).unwrap(), b"pt", "os soltos do setup entram");
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn a_expansao_ao_lado_segura_a_pasta() {
        let pasta = pasta_de_teste("expansao-ao-lado");
        let grande = vec![0u8; 1 << 20];
        let setup = pasta.join("setup_jogo.exe");
        std::fs::create_dir_all(pasta.join("_Redist")).unwrap();
        for n in ["setup_jogo.exe", "setup_jogo-1.bin", "QuickSFV.exe", "_Redist/vc_redist.x64.exe", "_Redist/setup_dx.exe"] { std::fs::write(pasta.join(n), &grande).unwrap(); }
        std::fs::write(pasta.join("setup_pequeno.exe"), b"MZ").unwrap();
        assert!(!outro_por_instalar(&pasta, &setup), "só o repack");
        for n in ["setup_jogo_dlc.exe", "patch_jogo_1.1.exe", "extra.iso"] {
            std::fs::write(pasta.join(n), &grande).unwrap();
            assert!(outro_por_instalar(&pasta, &setup), "{n}");
            std::fs::remove_file(pasta.join(n)).unwrap();
        }
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn a_etapa_final_do_repack_e_vista_antes_e_depois() {
        let pasta = pasta_de_teste("etapa-final");
        std::fs::create_dir_all(pasta.join("tmp")).unwrap();
        std::fs::write(pasta.join("tmp/unarc.dll"), b"MZ nada demais").unwrap();
        assert!(!traz_etapa_final(&pasta.join("tmp")));
        std::fs::write(pasta.join("tmp/hp.exe"), b"MZ....HDIFF13....").unwrap();
        assert!(traz_etapa_final(&pasta.join("tmp")));
        // O Burnout Paradise, na forma: o jogo com a sobra na raiz, ou uma pasta abaixo.
        let jogo = pasta.join("jogo");
        std::fs::create_dir_all(jogo.join("SOUND")).unwrap();
        std::fs::write(jogo.join("BurnoutPR.exe"), b"MZ").unwrap();
        std::fs::write(jogo.join("leia HDIFF13.txt"), b"fala de HDIFF13").unwrap();
        assert_eq!(etapa_por_fazer(&jogo), None);
        for (nome, dado) in [("inner.fgpack", &b"som"[..]), ("SOUND/a.x5", b"HDIFF13&\0resto"), ("b.diff", b"HDIFF19&\0")] {
            std::fs::write(jogo.join(nome), dado).unwrap();
            assert_eq!(etapa_por_fazer(&jogo), Some(jogo.join(nome)), "{nome}");
            std::fs::remove_file(jogo.join(nome)).unwrap();
        }
        let _ = std::fs::remove_dir_all(&pasta);
    }

    fn indice(arquivos: &[(&str, u64)]) -> crate::freearc::Indice {
        crate::freearc::Indice { blocos: Vec::new(), arquivos: arquivos.iter().map(|(n, t)| (n.to_string(), *t)).collect() }
    }

    #[test]
    fn a_etapa_final_aparece_no_indice() {
        // Os nomes do AI: The Somnium Files (FitGirl): fundo na árvore, na raiz e na pasta do roteiro.
        for nome in ["Dados/StreamingAssets/StandaloneWindows64/audio.x5", "eng.fgpack", "eng.fgpack.x5", "work/work/build01.bat"] {
            assert_eq!(etapa_no_indice(&indice(&[("jogo.exe", 1), (nome, 2)]), true), Some(nome));
        }
        assert_eq!(etapa_no_indice(&indice(&[("jogo.exe", 1), ("Language Changer.bat", 1), ("a.x5.txt", 1)]), true), None);
        // Na DODI o setup não é saída: só o que é certo.
        assert_eq!(etapa_no_indice(&indice(&[("som/a.x5", 1), ("work/a.bat", 1)]), false), None);
        assert_eq!(etapa_no_indice(&indice(&[("inner.fgpack", 1)]), false), Some("inner.fgpack"));
    }

    #[test]
    fn a_mais_demorada_comeca_primeiro() {
        let parte = |metodo: &str, aberto: u64| {
            let bloco = crate::freearc::Bloco { metodo: metodo.into(), aberto, ..Default::default() };
            Some(crate::freearc::Indice { blocos: vec![bloco], ..Default::default() })
        };
        // O vídeo, o jogo, o áudio (a menor das três no disco) e o roteiro.
        let indices = [parte("srep+4x4:tor", 2_100_000_000), parte("srep+magic2", 12_500_000_000), parte("mpzz+srep", 900_000_000), parte("lollypop", 600_000)];
        let tamanhos = [2_095_000_000, 1_838_000_000, 838_000_000, 115_000];
        assert_eq!(ordem_das_partes(&indices, &tamanhos, None), "2,1,0,3");
        assert_eq!(ordem_das_partes(&indices, &tamanhos, Some(3)), "3,2,1,0", "o roteiro da última etapa antes de tudo");
        // Dois idiomas de áudio, e a parte principal com a última etapa atrás dela: ela não espera por eles.
        let mut principal = parte("srep+magic2", 12_500_000_000).unwrap();
        principal.arquivos = vec![("som".into(), 12_200_000_000), ("som.x5".into(), 9)];
        let idiomas = [parte("mpzz", 480_000_000), Some(principal), parte("mpzz", 620_000_000)];
        assert_eq!(ordem_das_partes(&idiomas, &[1, 1, 1], None), "1,2,0");
        assert_eq!(ordem_das_partes(&[None, None], &[5_000, 9_000], None), "1,0", "sem índice, vale o tamanho");
    }

    /// A última etapa só é nossa na FitGirl, conhecida, e com disco para o jogo ao lado do repack inteiro.
    #[test]
    fn a_ultima_etapa_so_com_disco_e_conhecida() {
        let bom = [Some(indice(&[("jogo.exe", 100), ("eng.fgpack", 50), ("eng.fgpack.x5", 5)]))];
        let precisa = 155 + 50 + APERTADO;
        assert!(etapa_daqui(&bom, true, precisa).is_some());
        assert!(etapa_daqui(&bom, true, precisa - 1).is_none(), "disco apertado: o setup libera cada parte lida");
        assert!(etapa_daqui(&bom, false, u64::MAX).is_none(), "DODI não traz a lista de somas");
        assert!(etapa_daqui(&[Some(indice(&[("jogo.exe", 100)]))], true, u64::MAX).is_none(), "nada por fazer");
        assert!(etapa_daqui(&[Some(indice(&[("som.x5", 1)]))], true, u64::MAX).is_none(), "correção de quem não veio");
    }

    /// O que o índice decide num repack de verdade, sem desempacotar nada: `VITRINE_DIRETO_SETUP`.
    #[test]
    #[ignore = "VITRINE_DIRETO_SETUP aponta para o setup de um repack"]
    fn decisao_num_repack_de_verdade() {
        let setup = PathBuf::from(std::env::var("VITRINE_DIRETO_SETUP").unwrap());
        let comeco = std::time::Instant::now();
        let etapa = pede_o_setup(&setup, &std::env::temp_dir());
        println!("só o setup termina: {etapa:?}, em {:?}", comeco.elapsed());
        let indices: Vec<_> = arquivos_diretos(&setup).iter().map(|a| crate::freearc::ler(a)).collect();
        println!("faixas: {}", faixas(&indices, u64::MAX, u64::MAX, true, nucleos()));
        assert!(indices.iter().all(Option::is_some), "todo índice abriu");
    }

    #[test]
    fn partes_lado_a_lado_so_na_certeza() {
        let (a, b) = (Some(indice(&[("a.pak", 10 << 30)])), Some(indice(&[("b.pak", 5 << 30)])));
        let (disco, memoria) = (100 << 30, 20 << 30);
        assert_eq!(faixas(&[a.clone(), b.clone()], disco, memoria, true, 16), 2, "nunca mais faixas que partes");
        let muitas: Vec<_> = (0..5).map(|n| Some(indice(&[(format!("{n}.pak").as_str(), 1)]))).collect();
        assert_eq!(faixas(&muitas, disco, memoria, true, 4), 3);
        assert_eq!(faixas(&muitas, disco, memoria, true, 8), 4, "com núcleos de sobra, uma a mais");
        assert_eq!(faixas(&[a.clone()], disco, memoria, true, 16), 1, "uma parte só");
        assert_eq!(faixas(&[a.clone(), None], disco, memoria, true, 16), 1, "índice que não abriu");
        assert_eq!(faixas(&[a.clone(), b.clone()], disco, memoria, false, 16), 1, "outra instalação andando");
        assert_eq!(faixas(&[a.clone(), b.clone()], disco, 4 << 30, true, 16), 1, "pouca memória");
        assert_eq!(faixas(&[a.clone(), b.clone()], 16 << 30, memoria, true, 16), 1, "disco apertado");
        let mesmo = Some(indice(&[("A.PAK", 1)]));
        assert_eq!(faixas(&[a, b, mesmo], disco, memoria, true, 16), 1, "o mesmo arquivo em duas partes: a ordem importa");
    }

    #[test]
    fn cada_faixa_com_o_seu_ini() {
        let pasta = pasta_de_teste("faixas");
        std::fs::create_dir_all(pasta.join("tmp")).unwrap();
        std::fs::write(pasta.join("tmp/CLS.ini"), "TempPath={app}").unwrap();
        std::fs::write(pasta.join("tmp/unarc.dll"), b"MZ").unwrap();
        repetir_ferramentas(&pasta.join("tmp"), &pasta.join("tmp2")).unwrap();
        expandir_constantes(&pasta.join("tmp2"), Path::new(r"C:\T\w2"));
        expandir_constantes(&pasta.join("tmp"), Path::new(r"C:\T\w"));
        let ler = |p: &str| std::fs::read_to_string(pasta.join(p)).unwrap();
        assert_eq!((ler("tmp/CLS.ini"), ler("tmp2/CLS.ini")), (r"TempPath=C:\T\w".into(), r"TempPath=C:\T\w2".into()));
        assert_eq!(ler("tmp2/unarc.dll"), "MZ");
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn constantes_do_inno_nos_ini_viram_a_pasta_de_trabalho() {
        let pasta = pasta_de_teste("cls-ini");
        std::fs::write(pasta.join("CLS.ini"), concat!("[Srep]\n", "TempPath={app}\n", "[x]\n", "ldmfTempPath={tmp}\n")).unwrap();
        std::fs::write(pasta.join("arc.ini"), "sem constante").unwrap();
        let trabalho = Path::new(r"C:\T\w");
        expandir_constantes(&pasta, trabalho);
        let texto = std::fs::read_to_string(pasta.join("CLS.ini")).unwrap_or_default();
        assert!(texto.contains(r"TempPath=C:\T\w") && texto.contains(r"ldmfTempPath=C:\T\w") && !texto.contains("{app}"));
        assert_eq!(std::fs::read_to_string(pasta.join("arc.ini")).unwrap(), "sem constante");
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn download_que_o_silencio_pulou_e_os_componentes_de_sistema() {
        // O log real do 9 Monkeys of Shaolin (FitGirl), trecho do aborto.
        let log = concat!(
            "2026-11-07 04:14:48.284   Defaulting to Abort for suppressed message box (Abort/Retry/Ignore):\n",
            "                          The source file \"C:\\Users\\admin\\AppData\\Local\\Temp\\is-GGIB8.tmp\\vc_redist.x86.exe\" does not exist.\n",
            "2026-11-07 04:14:48.284   User canceled the installation process.\n");
        assert!(faltou_arquivo_temporario(log));
        assert!(!faltou_arquivo_temporario("Installation process succeeded"));
        let todos = componentes_do_inf("[Setup]\nLang=en\nComponents=text,directx,vc_2019_x86,vc_2019_x64,dotnet471\n").unwrap();
        assert_eq!(sem_extras_de_sistema(&todos).unwrap(), ["text"]);
        for nome in ["vcredist2015", "dx9", "net48", "physx", "ue4prereq", "redist\\vc"] { assert!(extra_de_sistema(nome), "{nome}"); }
        for nome in ["text", "english", "bonus", "hd_textures", "dlc_voices", "vcomic"] { assert!(!extra_de_sistema(nome), "{nome}"); }
        assert!(sem_extras_de_sistema(&["text".to_string()]).is_none(), "nada a tirar: sem segunda tentativa");
    }

    /// O Dragon Ball FighterZ da FitGirl, na forma: o jogo três pastas abaixo, o
    /// instalador do anti-cheat uma abaixo e um crack alternativo em `NoDVD`.
    #[test]
    fn o_executavel_e_o_jogo_e_nao_o_anti_cheat() {
        let dir = std::env::temp_dir().join(format!("vitrine-exe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let arquivo = |rel: &str, bytes: usize| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0u8; bytes]).unwrap();
        };
        arquivo("EasyAntiCheat/EasyAntiCheat_Setup.exe", 800);
        arquivo("NoDVD/Steamworks Fix/RED/Binaries/Win64/RED-Win64-Shipping.exe", 9000);
        arquivo("RED/Binaries/Win64/RED-Win64-Shipping.exe", 9000);
        arquivo("Engine/Binaries/ThirdParty/Steamworks/Steamv141/Win64/Language Selector.exe", 20000);
        arquivo("unins000.exe", 30000);
        let exe = executavel(&dir).unwrap();
        assert!(exe.ends_with("RED/Binaries/Win64/RED-Win64-Shipping.exe"), "{exe:?}");
        assert!(!exe.to_string_lossy().contains("NoDVD"));
        // Sem Unreal: o maior, mesmo mais fundo que um lançador pequeno na raiz.
        let _ = std::fs::remove_dir_all(&dir);
        arquivo("Launcher.exe", 500);
        arquivo("bin/x64/Game.exe", 7000);
        assert!(executavel(&dir).unwrap().ends_with("bin/x64/Game.exe"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn partes_em_ordem_natural_sem_opcionais() {
        let dir = std::env::temp_dir().join("vitrine-instalador-partes");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["fg-10.bin", "fg-2.bin", "fg-01.bin", "fg-optional-bonus.bin", "fg-selective-english.bin", "setup.exe"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let nomes: Vec<String> = partes_principais(&dir).iter().map(|p| p.file_name().unwrap().to_string_lossy().into()).collect();
        assert_eq!(nomes, ["fg-01.bin", "fg-2.bin", "fg-10.bin"]);
    }

    /// Um repack da DODI de verdade, pelo caminho direto, numa pasta temporária e
    /// sem apagar nada. `VITRINE_DODI_SETUP` aponta para o `Setup.exe` dele (o da FitGirl também
    /// serve); com `VITRINE_DODI_DESTINO`, o jogo fica lá, para conferir.
    #[test]
    #[ignore = "VITRINE_DODI_SETUP aponta para o Setup.exe de um repack da DODI"]
    fn dodi_real_pelo_caminho_direto() {
        let setup = PathBuf::from(std::env::var("VITRINE_DODI_SETUP").unwrap());
        assert!(direto_disponivel(), "innoextract e unarc_host em media/");
        let ficar = std::env::var_os("VITRINE_DODI_DESTINO").map(PathBuf::from);
        let destino = ficar.clone().unwrap_or_else(|| std::env::temp_dir().join(format!("vitrine-dodi-real-{}", std::process::id())));
        if ficar.is_none() { let _ = std::fs::remove_dir_all(&destino); }
        let progresso = Arc::new(Progresso::default());
        let comeco = std::time::Instant::now();
        let r = instalar_direto(&setup, &destino, false, &progresso);
        println!("instalado em {:.1} s", comeco.elapsed().as_secs_f64());
        let exe = executavel(&destino);
        println!("{r:?} | exe {exe:?} | {} de {} bytes | {} arquivos", progresso.lido.load(Ordering::Relaxed), progresso.total.load(Ordering::Relaxed), progresso.arquivos.load(Ordering::Relaxed));
        if ficar.is_none() { let _ = std::fs::remove_dir_all(&destino); }
        assert!(r.ok, "{}", r.motivo);
        assert!(exe.is_some(), "o jogo instalado tem executável");
        assert_eq!(progresso.lido.load(Ordering::Relaxed), progresso.total.load(Ordering::Relaxed));
        assert!(!arquivos_diretos(&setup).is_empty(), "sem apagar_partes, nada sai");
    }

    /// A procedência abre e bate com o binário. Um BOM no JSON já fez a Vitrine
    /// achar que o componente não era confiável e não instalar nada.
    #[test]
    fn componentes_da_dodi_batem_com_a_procedencia() {
        use sha2::{Digest, Sha256};
        for (pasta, nome, texto) in [
            ("innoextract", "innoextract.exe", include_str!("../vendor/innoextract/provenance.json")),
            ("unarc-host", "unarc_host.exe", include_str!("../vendor/unarc-host/provenance.json")),
        ] {
            let esperado: serde_json::Value = serde_json::from_str(texto).unwrap_or_else(|e| panic!("{pasta}: {e}"));
            let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor").join(pasta).join(nome)).unwrap();
            assert_eq!(format!("{:x}", Sha256::digest(bytes)), esperado["files"][nome]["sha256"].as_str().unwrap(), "{nome}");
        }
    }

    /// O CENÁRIO DO HATCHZIP: disco com pouco mais que o espaço do jogo final, e o
    /// repack apagado enquanto instala. `VITRINE_DODI_SETUP` aponta para o
    /// `Setup.exe` de um repack que PODE SER APAGADO, `VITRINE_DODI_DESTINO` para a
    /// pasta do jogo no mesmo disco. Imprime o menor espaço livre visto.
    #[test]
    #[ignore = "VITRINE_DODI_SETUP e VITRINE_DODI_DESTINO; apaga o repack"]
    fn dodi_real_com_o_disco_cheio() {
        let setup = PathBuf::from(std::env::var("VITRINE_DODI_SETUP").unwrap());
        let destino = PathBuf::from(std::env::var("VITRINE_DODI_DESTINO").unwrap());
        let livre = || crate::download::livre_no_volume(&setup.parent().unwrap().to_path_buf()).unwrap_or(0);
        let inicio = livre();
        let menor = Arc::new(AtomicU64::new(inicio));
        let fim = Arc::new(AtomicBool::new(false));
        let vigia = {
            let (menor, fim, setup) = (menor.clone(), fim.clone(), setup.clone());
            std::thread::spawn(move || {
                while !fim.load(Ordering::Relaxed) {
                    let agora = crate::download::livre_no_volume(&setup.parent().unwrap().to_path_buf()).unwrap_or(0);
                    menor.fetch_min(agora, Ordering::Relaxed);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            })
        };
        let progresso = Arc::new(Progresso::default());
        let r = instalar_direto(&setup, &destino, true, &progresso);
        fim.store(true, Ordering::Relaxed);
        let _ = vigia.join();
        println!(
            "{r:?}\nlivre no inicio {} MB, menor {} MB, no fim {} MB | liberados durante {} MB | arquivos {}",
            inicio >> 20,
            menor.load(Ordering::Relaxed) >> 20,
            livre() >> 20,
            progresso.liberados.load(Ordering::Relaxed) >> 20,
            progresso.arquivos.load(Ordering::Relaxed)
        );
        assert!(r.ok, "{}", r.motivo);
        assert!(executavel(&destino).is_some());
        assert!(arquivos_diretos(&setup).is_empty(), "as partes do repack saem");
    }

    /// O log de verdade do Hollow Knight da FitGirl, no trecho que importa.
    #[test]
    fn extras_depois_de_instalar_saem_da_frente() {
        let log = "x Dest filename: C:\\J\\_Redist\\QuickSFV.EXE\n\
            2026 Installation process succeeded.\n\
            2026   -- Run entry --\n2026   Run as: Original user\n2026   Type: Exec\n\
            2026   Filename: C:\\J\\_Redist\\QuickSFV.exe\n2026   Parameters: fitgirl.md5\n";
        assert_eq!(ultimo_extra(log), Some(("C:\\J\\_Redist\\QuickSFV.exe".into(), "fitgirl.md5".into())));
        let depois = format!("{log}2026   -- Run entry --\n2026   Filename: C:\\J\\_Redist\\dxwebsetup.exe\n");
        assert_eq!(ultimo_extra(&depois), Some(("C:\\J\\_Redist\\dxwebsetup.exe".into(), String::new())));
        assert_eq!(ultimo_extra("2026   -- Run entry --\nFilename: antes.exe\nInstallation process succeeded."), None, "antes do sucesso não conta");
        // Nenhum redistribuível roda: nem com tela, nem em silêncio.
        for arquivo in ["C:\\J\\_Redist\\QuickSFV.exe", "C:\\J\\dxwebsetup.exe", "C:\\J\\DXSETUP.exe", "C:\\J\\VC_redist.x64.exe", "C:\\J\\vcredist_x86.exe"] {
            assert_eq!(extra(arquivo), Extra::Fechar, "{arquivo}");
        }
        assert_eq!(extra("C:\\J\\Jogo.exe"), Extra::Deixar);
    }

    #[test]
    fn libera_so_o_que_ficou_para_tras_da_margem() {
        const MB: u64 = 1 << 20;
        assert_eq!(proxima_liberacao(20 * MB, 0), None, "dentro da margem nada sai");
        assert_eq!(proxima_liberacao(40 * MB, 0), None, "menos de um passo além da margem");
        assert_eq!(proxima_liberacao(50 * MB, 0), Some(18 * MB));
        assert_eq!(proxima_liberacao(50 * MB + 12345, 0), Some(18 * MB), "sempre em MB inteiros");
        assert_eq!(proxima_liberacao(60 * MB, 18 * MB), None, "ainda não andou um passo");
        assert_eq!(proxima_liberacao(70 * MB, 18 * MB), Some(38 * MB));
    }

    /// O NTFS devolve o começo e o resto continua legível, com o arquivo aberto por
    /// outro processo, como o descompactador estaria.
    #[test]
    fn arquivo_esparso_devolve_o_comeco_e_o_resto_fica() {
        use std::io::{Read, Seek, SeekFrom, Write};
        let caminho = std::env::temp_dir().join(format!("vitrine-esparso-{}.doi", std::process::id()));
        let mut f = std::fs::File::create(&caminho).unwrap();
        for i in 0..8u8 {
            f.write_all(&vec![i + 1; 1 << 20]).unwrap();
        }
        drop(f);
        assert!(tornar_esparso(&caminho));
        let mut leitor = std::fs::File::open(&caminho).unwrap();
        assert!(liberar_ate(&caminho, 4 << 20));
        let mut byte = [0u8; 1];
        leitor.seek(SeekFrom::Start((4 << 20) + 10)).unwrap();
        leitor.read_exact(&mut byte).unwrap();
        assert_eq!(byte[0], 5, "o que não foi liberado continua igual");
        leitor.seek(SeekFrom::Start(10)).unwrap();
        leitor.read_exact(&mut byte).unwrap();
        assert_eq!(byte[0], 0, "o começo foi devolvido");
        assert_eq!(std::fs::metadata(&caminho).unwrap().len(), 8 << 20, "o tamanho não muda");
        drop(leitor);
        let _ = std::fs::remove_file(&caminho);
    }

    #[test]
    fn partes_da_dodi_tambem_contam() {
        let dir = std::env::temp_dir().join(format!("vitrine-dodi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["data2.doi", "data1.doi", "OST.doi", "Setup.exe"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let nomes: Vec<String> = partes_principais(&dir).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        let dodi = e_dodi(&dir.join("Setup.exe"));
        let dados: Vec<String> = arquivos_dodi(&dir.join("Setup.exe")).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(dados, ["data1.doi", "data2.doi"], "a trilha sonora é opcional");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(nomes, ["data1.doi", "data2.doi", "OST.doi"]);
        assert!(dodi, "data*.doi ao lado do Setup.exe e repack da DODI");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn runtime_emprestado_so_quando_falta() {
        let dir = std::env::temp_dir().join(format!("vitrine-runtime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (ferramentas, sistema) = (dir.join("tmp"), dir.join("System32"));
        std::fs::create_dir_all(&ferramentas).unwrap();
        std::fs::create_dir_all(&sistema).unwrap();
        std::fs::write(sistema.join("msvcr120_clr0400.dll"), b"clr120").unwrap();
        std::fs::write(sistema.join("msvcr100_clr0400.dll"), b"clr100").unwrap();
        // O sistema tem o 100 de verdade: esse não é emprestado.
        std::fs::write(sistema.join("msvcr100.dll"), b"de verdade").unwrap();
        emprestar_runtime(&ferramentas, &sistema);
        let emprestado = std::fs::read(ferramentas.join("msvcr120.dll")).ok();
        let sobrou = ferramentas.join("msvcr100.dll").exists();
        // O repack que traz o seu fica com o seu.
        std::fs::write(ferramentas.join("msvcr120.dll"), b"do repack").unwrap();
        emprestar_runtime(&ferramentas, &sistema);
        let do_repack = std::fs::read(ferramentas.join("msvcr120.dll")).ok();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(emprestado.as_deref(), Some(&b"clr120"[..]));
        assert!(!sobrou);
        assert_eq!(do_repack.as_deref(), Some(&b"do repack"[..]));
    }

    #[test]
    fn dodi_antiga_com_partes_dd() {
        let dir = std::env::temp_dir().join(format!("vitrine-dodi-dd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let setup = dir.join("Setup.exe");
        std::fs::write(&setup, b"x").unwrap();
        // `.dd` sem a assinatura do FreeArc é um arquivo qualquer.
        std::fs::write(dir.join("data1.dd"), b"imagem de disco").unwrap();
        assert!(!e_dodi(&setup));
        for n in ["data2.dd", "data1.dd"] {
            std::fs::write(dir.join(n), b"ArC\x01\0\0\x06\x07").unwrap();
        }
        let dados: Vec<String> = arquivos_dodi(&setup).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        let direto = e_direto(&setup);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(dados, ["data1.dd", "data2.dd"]);
        assert!(direto, "vai pelo caminho direto, o que mostra a porcentagem");
    }

    fn uso(n: usize, abertos: &[usize]) -> Vec<Option<bool>> {
        (0..n).map(|i| Some(abertos.contains(&i))).collect()
    }

    /// Leitura em sequência: a parte 0 só sai quando a 1 está firme e a 0 foi
    /// largada há tempo.
    #[test]
    fn apaga_so_o_que_ficou_para_tras() {
        let mut c = Consumo::new(4);
        let mut t = 0.0;
        while t < 30.0 {
            assert!(c.giro(&uso(4, &[0]), t).is_empty(), "lendo a primeira: nada sai");
            t += 1.0;
        }
        // Passa para a parte 1. Antes de ela ficar firme e da 0 esfriar, nada.
        let mut saiu = Vec::new();
        while saiu.is_empty() {
            saiu = c.giro(&uso(4, &[1]), t);
            if saiu.is_empty() {
                assert!(t - 30.0 < LARGADA_S.max(FIRME_S) + 0.5, "demorou demais para liberar");
            }
            t += 1.0;
        }
        assert_eq!(saiu, [0]);
        assert!(t - 30.0 >= LARGADA_S, "a 0 ficou largada pelo tempo minimo");
    }

    /// Uma olhada rápida em todas no começo (verificação) não apaga nada.
    #[test]
    fn olhada_rapida_nao_conta() {
        let mut c = Consumo::new(5);
        for t in 0..5 {
            let aberto = [t as usize];
            assert!(c.giro(&uso(5, &aberto), t as f64).is_empty());
        }
        for t in 5..20 {
            assert!(c.giro(&uso(5, &[]), t as f64).is_empty(), "sem parte firme, nada sai");
        }
        assert!(c.atual(20.0).is_none());
    }

    /// Não saber (consulta falhou) nunca vira "pode apagar".
    #[test]
    fn nao_sei_nao_apaga() {
        let mut c = Consumo::new(2);
        for t in 0..20 {
            c.giro(&uso(2, &[0]), t as f64);
        }
        for t in 20..60 {
            let r = c.giro(&[None, Some(true)], t as f64);
            assert!(r.is_empty(), "a 0 nao foi confirmada como largada");
        }
    }

    #[test]
    fn travas_de_apagar() {
        let raiz = Path::new("D:\\Vitrine\\Jogos");
        let baixado = Path::new("D:\\Vitrine\\Jogos\\Hades [3f2a91c4]");
        assert_eq!(recusa_apagar(baixado, raiz, None), Some("não sei em que pasta o jogo foi instalado"));
        assert_eq!(recusa_apagar(baixado, raiz, Some(Path::new("D:\\Vitrine\\Jogos\\Hades [3f2a91c4]\\Jogo"))),
            Some("o jogo foi instalado dentro da própria pasta baixada"));
        assert_eq!(recusa_apagar(raiz, raiz, Some(Path::new("D:\\Games\\Hades"))),
            Some("a pasta baixada contém a raiz de downloads"));
        assert!(!dentro(Path::new("D:\\Jogos\\Hades"), Path::new("D:\\Jogos\\Hades2")));
        assert_eq!(recusa_apagar(Path::new("C:\\Windows"), raiz, Some(Path::new("D:\\Games\\X"))),
            Some("a pasta baixada não está dentro da pasta de downloads do Matrix"));
    }

    #[test]
    fn nunca_roda_desinstalador() {
        for n in ["unins000", "Uninstall", "uninstall_game", "remove", "cleanup"] {
            assert!(recusado(n), "{n}");
        }
        assert!(!recusado("setup"));
    }

    #[test]
    fn argumentos_do_inno_e_do_nsis() {
        let setup = Path::new("D:\\R\\setup.exe");
        let (programa, a) = argumentos(Familia::Inno, setup, Path::new("D:\\Jogos\\Hades II"), Path::new("C:\\T\\l.log")).unwrap();
        assert_eq!(programa, setup);
        assert!(a.contains("/SILENT") && !a.contains("/VERYSILENT"), "a janela de progresso é a porcentagem");
        assert!(a.contains("/DIR=\"D:\\Jogos\\Hades II\"") && a.contains("/LOG=\"C:\\T\\l.log\""));
        let (_, n) = argumentos(Familia::Nsis, setup, Path::new("D:\\Jogos\\Hades II"), Path::new("x")).unwrap();
        assert!(n.ends_with("/D=D:\\Jogos\\Hades II"), "NSIS: /D= por ultimo e sem aspas");
        let (msi, m) = argumentos(Familia::Msi, Path::new("D:\\R\\j.msi"), Path::new("D:\\J"), Path::new("x")).unwrap();
        assert_eq!(msi, pasta_do_sistema().join("msiexec.exe"), "o do sistema, pelo caminho inteiro");
        assert!(m.contains("/i \"D:\\R\\j.msi\"") && m.contains("/passive"));
        assert!(argumentos(Familia::Desconhecida, setup, Path::new("a"), Path::new("b")).is_none());
        let (_, is) = argumentos(Familia::InstallShield, setup, Path::new("D:\\Jogos\\Hades II"), Path::new("x")).unwrap();
        assert_eq!(is, "/s /v\"/passive /norestart INSTALLDIR=\\\"D:\\Jogos\\Hades II\\\"\"");
        assert_eq!(argumentos_de_extracao(Familia::Sfx7z, Path::new("D:\\J (extraindo)")).unwrap(), "-y -o\"D:\\J (extraindo)\"");
    }

    /// Um executável mínimo: cabeçalho PE com uma seção e o que vier depois dela.
    fn pe_de_teste(secao: &[u8; 8], corpo: &[u8], cauda: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; 0x400];
        v[0] = b'M';
        v[1] = b'Z';
        v[0x3C] = 0x80;
        v[0x80..0x84].copy_from_slice(b"PE\0\0");
        v[0x86] = 1; // uma seção
        v[0x94] = 0; // sem cabeçalho opcional
        let s = 0x80 + 24;
        v[s..s + 8].copy_from_slice(secao);
        v[s + 16..s + 20].copy_from_slice(&0x200u32.to_le_bytes());
        v[s + 20..s + 24].copy_from_slice(&0x200u32.to_le_bytes());
        v[0x200..0x200 + corpo.len()].copy_from_slice(corpo);
        v.extend_from_slice(cauda);
        v
    }

    #[test]
    fn familias_pelo_binario() {
        let dir = pasta_de_teste("familias");
        let exame = |nome: &str, bytes: Vec<u8>| {
            let p = dir.join(nome);
            std::fs::write(&p, bytes).unwrap();
            examinar(&p)
        };
        assert_eq!(exame("a.exe", pe_de_teste(b".text\0\0\0", b"", b"wwgT)H\0\0dados")).familia, Familia::Clickteam);
        assert_eq!(exame("b.exe", pe_de_teste(b".wixburn", b"", b"")).familia, Familia::Burn);
        let sete = exame("c.exe", pe_de_teste(b".text\0\0\0", b"", b"7z\xBC\xAF\x27\x1C\0\x04"));
        assert_eq!((sete.familia, sete.roda_programa), (Familia::Sfx7z, false), "pacote de arquivos");
        let embrulho = exame("d.exe", pe_de_teste(b".text\0\0\0", b"", b";!@Install@!UTF-8!\nRunProgram=\"setup.exe\"\n;!@InstallEnd@!7z\xBC\xAF\x27\x1C"));
        assert_eq!((embrulho.familia, embrulho.roda_programa), (Familia::Sfx7z, true), "embrulho de instalador");
        assert_eq!(exame("e.exe", pe_de_teste(b".text\0\0\0", b"", b"Rar!\x1a\x07\x01\0")).familia, Familia::SfxRar);
        // O roteiro do WinRAR vem no comentário: com `Setup=`, é embrulho de instalador.
        let rar_setup = exame("e2.exe", pe_de_teste(b".text\0\0\0", b"", b"Rar!\x1a\x07\x01\0\x8a\x95\x03CMTSetup=JogoTeste-Setup.exe\r\nTempMode\r\nSilent=1\r\n"));
        assert_eq!((rar_setup.familia, rar_setup.roda_programa), (Familia::SfxRar, true));
        let rar_gui = exame("e3.exe", pe_de_teste(b".text\0\0\0", b"", b"Rar!\x1a\x07\x01\0\x03CMT;The comment below contains SFX script commands\r\n\r\nPath=Jogo\r\nsetup=jogo\\setup.exe\r\n"));
        assert!(rar_gui.roda_programa, "o roteiro escrito pelo WinRAR, em minúsculas");
        let rar_jogo = exame("e4.exe", pe_de_teste(b".text\0\0\0", b"", b"Rar!\x1a\x07\x01\0\x03CMTPath=Jogo\r\nOverwrite=1\r\n\x02\x03Jogo.exe"));
        assert_eq!((rar_jogo.familia, rar_jogo.roda_programa), (Familia::SfxRar, false), "pacote de arquivos");
        let is: Vec<u8> = "InstallShield".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(exame("f.exe", pe_de_teste(b".rsrc\0\0\0", &is, b"")).familia, Familia::InstallShield);
        // Um setup dentro de um 7-Zip aparece cru na carga: quem manda é o 7-Zip.
        let mut sete_com_inno = b"7z\xBC\xAF\x27\x1C\0\x04".to_vec();
        sete_com_inno.extend_from_slice(b"\0\0Inno Setup Setup Data (6.4.0)\0JR.Inno.Setup");
        assert_eq!(exame("g.exe", pe_de_teste(b".text\0\0\0", b"", &sete_com_inno)).familia, Familia::Sfx7z);
        // O IExpress guarda o gabinete nos próprios recursos, depois dos nomes deles: um
        // Inno ou um NSIS cru lá dentro não engana.
        let mut iexpress = utf16("CABINET");
        iexpress.extend(utf16("POSTRUNPROGRAM"));
        iexpress.extend(utf16("RUNPROGRAM"));
        iexpress.extend_from_slice(b"MSCF\0\0\0\0Inno Setup Setup Data (6.4.0)\0\0\0\0\xEF\xBE\xAD\xDENullsoftInst");
        assert_eq!(exame("h.exe", pe_de_teste(b".rsrc\0\0\0", &iexpress, b"")).familia, Familia::IExpress);
        // O NSIS abre a cauda com o primeiro cabeçalho; o Inno se diz no próprio executável.
        let nsis = exame("i.exe", pe_de_teste(b".text\0\0\0", b"", b"\0\0\0\0\xEF\xBE\xAD\xDENullsoftInst\0"));
        assert_eq!(nsis.familia, Familia::Nsis);
        let inno = exame("j.exe", pe_de_teste(b".rsrc\0\0\0", b"<assemblyIdentity name=\"JR.Inno.Setup\"/>", b"zlb\x1a"));
        assert_eq!(inno.familia, Familia::Inno);
        // Entre as marcas de texto, vale a primeira do arquivo: a da casca, não a da carga.
        let casca = exame("k.exe", pe_de_teste(b".rsrc\0\0\0", &utf16("Advanced Installer"), b"\0InstallShield"));
        assert_eq!(casca.familia, Familia::AdvancedInstaller);
        // O Squirrel e o Velopack se dizem no próprio setup, antes do pacote do app.
        let squirrel = utf16("There may be more detailed information in '%localappdata%\\SquirrelClowdTemp\\Squirrel.log'");
        assert_eq!(exame("l.exe", pe_de_teste(b".rsrc\0\0\0", &squirrel, b"PK\x03\x04")).familia, Familia::Squirrel);
        assert_eq!(exame("m.exe", pe_de_teste(b".rsrc\0\0\0", &utf16("\\SquirrelTemp"), b"")).familia, Familia::Squirrel);
        let velopack = exame("n.exe", pe_de_teste(b".rdata\0\0", b"SetupVelopack Setup (1.2.0) installs applications.", b""));
        assert_eq!(velopack.familia, Familia::Velopack);
        let (_, v) = argumentos(Familia::Velopack, Path::new("install.exe"), Path::new("D:\\Jogos\\osu!"), Path::new("x")).unwrap();
        assert_eq!(v, "--silent --installto \"D:\\Jogos\\osu!\"");
        // Um zip colado no fim é jogo (LÖVE, NW.js), não instalador.
        let love = exame("jogo.exe", pe_de_teste(b".text\0\0\0", b"", b"PK\x03\x04resto"));
        assert_eq!((love.familia, love.cara_de_instalador), (Familia::Desconhecida, false));
        // Sem família, mas a descrição diz: tem cara de instalador.
        let mut versao: Vec<u8> = "FileDescription".encode_utf16().flat_map(u16::to_le_bytes).collect();
        versao.extend([0, 0, 0, 0]);
        versao.extend("Jogo Setup".encode_utf16().flat_map(u16::to_le_bytes));
        versao.extend([0, 0]);
        let desc = exame("Jogo-1.2.exe", pe_de_teste(b".rsrc\0\0\0", &versao, b""));
        assert_eq!((desc.familia, desc.cara_de_instalador), (Familia::Desconhecida, true));
        assert_eq!(exame("x.iso", b"CD001".to_vec()).familia, Familia::Imagem);
        assert!(exame("Setup.exe", b"MZ".to_vec()).cara_de_instalador, "pelo nome");
        assert!(!exame("unins000.exe", b"MZ".to_vec()).cara_de_instalador);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redistribuivel_nao_e_o_instalador_do_jogo() {
        let dir = pasta_de_teste("achar-redist");
        std::fs::write(dir.join("VC_redist.x64.exe"), pe_de_teste(b".wixburn", b"", b"")).unwrap();
        std::fs::write(dir.join("Jogo.exe"), pe_de_teste(b".text\0\0\0", b"", b"")).unwrap();
        assert_eq!(achar(&dir), None, "o Visual C++ é Burn, mas não roda");
        std::fs::write(dir.join("Jogo_Installer.exe"), pe_de_teste(b".text\0\0\0", b"", b"wwgT)H")).unwrap();
        assert_eq!(achar(&dir), Some(dir.join("Jogo_Installer.exe")));
        for n in ["vc_redist.x86.exe", "DXSETUP.exe", "dxwebsetup.exe", "NDP472-KB4054530-x86-x64-AllOS-ENU.exe", "oalinst.exe", "QuickSFV.EXE"] {
            assert!(e_redistribuivel(n), "{n}");
        }
        for n in ["setup.exe", "Jogo.exe", "vcmi.exe"] {
            assert!(!e_redistribuivel(n), "{n}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn autorun_do_disco_e_instalador_pelo_nome() {
        let dir = pasta_de_teste("autorun");
        std::fs::write(dir.join("autorun.inf"), "[AutoRun]\r\nopen=\"\\Instalar\\Setup.exe\" /x\r\nicon=jogo.ico\r\n").unwrap();
        std::fs::create_dir_all(dir.join("Instalar")).unwrap();
        std::fs::write(dir.join("Instalar").join("Setup.exe"), b"MZ").unwrap();
        assert_eq!(do_autorun(&dir), Some(dir.join("Instalar").join("Setup.exe")));
        assert_eq!(instalador_pelo_nome(&dir), Some(dir.join("Instalar").join("Setup.exe")), "desce a pasta única");
        std::fs::write(dir.join("install.exe"), b"MZ").unwrap();
        std::fs::write(dir.join("setup.exe"), b"MZ").unwrap();
        assert_eq!(instalador_pelo_nome(&dir), Some(dir.join("setup.exe")), "setup.exe primeiro");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// O exame de arquivos de verdade, sem rodar nada: `VITRINE_EXAMINAR` com os caminhos
    /// separados por `;`.
    #[test]
    #[ignore = "VITRINE_EXAMINAR aponta para executáveis de verdade"]
    fn exame_de_arquivos_reais() {
        for caminho in std::env::var("VITRINE_EXAMINAR").unwrap().split(';').filter(|c| !c.is_empty()) {
            println!("{caminho}: {:?}", examinar(Path::new(caminho)));
        }
    }

    /// Imprime o que a tela de Downloads mostraria, até `acabou`.
    fn vigiar(p: Arc<Progresso>, acabou: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let comeco = std::time::Instant::now();
            let mut ultima = String::new();
            while !acabou.load(Ordering::Relaxed) {
                let total = p.total.load(Ordering::Relaxed);
                let f = if total > 0 { Some(p.lido.load(Ordering::Relaxed) as f32 / total as f32) } else { p.fracao() };
                let linha = format!(
                    "{} fonte {} modo {} etapa {} «{}»",
                    f.map_or("--".into(), |f| format!("{:.0}%", f * 100.0)),
                    p.fonte.load(Ordering::Relaxed),
                    p.modo.load(Ordering::Relaxed),
                    p.etapa.load(Ordering::Relaxed),
                    p.vendo.lock().map(|v| v.clone()).unwrap_or_default()
                );
                if linha != ultima {
                    println!("{:>6.1}s {linha}", comeco.elapsed().as_secs_f32());
                    ultima = linha;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        })
    }

    /// Um instalador de verdade, do começo ao fim, sem ninguém clicar: o mesmo caminho do
    /// A no cartão. `VITRINE_INSTALADOR` aponta para ele; `VITRINE_INSTALADOR_DESTINO`,
    /// para a pasta do jogo.
    #[test]
    #[ignore = "VITRINE_INSTALADOR aponta para um instalador de verdade"]
    fn instalador_real_sem_clique() {
        let setup = PathBuf::from(std::env::var("VITRINE_INSTALADOR").unwrap());
        let destino = std::env::var("VITRINE_INSTALADOR_DESTINO")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join(format!("vitrine-inst-{}", std::process::id())));
        println!("{setup:?}: {:?}", examinar(&setup));
        let progresso = Arc::new(Progresso::default());
        let acabou = Arc::new(AtomicBool::new(false));
        let vigia = vigiar(progresso.clone(), acabou.clone());
        let r = instalar(&setup, &destino, &novo_log(), false, &progresso);
        acabou.store(true, Ordering::Relaxed);
        let _ = vigia.join();
        println!("RESULTADO {r:?}");
        assert!(r.ok, "{}", r.motivo);
        assert!(r.pasta.is_some(), "achou onde o jogo ficou");
    }

    /// A instalação inteira, como a aba Downloads faz: o caminho direto, o instalador, o
    /// pacote aberto por fora, e os runtimes que faltarem (de verdade, neste PC).
    /// `VITRINE_TUDO` é o instalador; `VITRINE_TUDO_DESTINO`, a pasta do jogo.
    #[test]
    #[ignore = "VITRINE_TUDO aponta para um instalador de verdade"]
    fn instalacao_inteira_de_verdade() {
        let setup = PathBuf::from(std::env::var("VITRINE_TUDO").unwrap());
        let destino = PathBuf::from(std::env::var("VITRINE_TUDO_DESTINO").unwrap());
        println!("{setup:?}: {:?} · direto {} · disponível {}", examinar(&setup), e_direto(&setup), direto_disponivel());
        let progresso = Arc::new(Progresso::default());
        let acabou = Arc::new(AtomicBool::new(false));
        let vigia = vigiar(progresso.clone(), acabou.clone());
        let r = instalar_tudo(&setup, &destino, &novo_log(), false, &progresso);
        acabou.store(true, Ordering::Relaxed);
        let _ = vigia.join();
        println!("RESULTADO {r:#?}");
        assert!(r.ok, "{}", r.motivo);
    }

    /// O jogo tirado do pacote sem rodar o instalador (`VITRINE_TIRAR`: um Inno até a 6.1 ou
    /// um MSI), para `VITRINE_TIRAR_DESTINO`.
    #[test]
    #[ignore = "VITRINE_TIRAR aponta para um instalador de verdade"]
    fn pacote_aberto_sem_o_instalador() {
        let setup = PathBuf::from(std::env::var("VITRINE_TIRAR").unwrap());
        let destino = PathBuf::from(std::env::var("VITRINE_TIRAR_DESTINO").unwrap());
        let progresso = Arc::new(Progresso::default());
        let r = sem_o_instalador(&setup, familia(&setup), &destino, &progresso, "teste").expect("o pacote não deu o jogo");
        println!("RESULTADO {r:#?}");
        assert_eq!(r.pasta.as_deref(), Some(destino.as_path()));
        assert!(executavel(&destino).is_some());
    }

    /// O assistente inteiro respondido pelo piloto, sem argumento nenhum, num instalador
    /// de verdade (`VITRINE_ASSISTENTE`), para a pasta `VITRINE_ASSISTENTE_DESTINO`.
    #[test]
    #[ignore = "VITRINE_ASSISTENTE aponta para um instalador com assistente"]
    fn assistente_real_respondido_pelo_piloto() {
        let setup = PathBuf::from(std::env::var("VITRINE_ASSISTENTE").unwrap());
        let destino = PathBuf::from(std::env::var("VITRINE_ASSISTENTE_DESTINO").unwrap());
        let progresso = Arc::new(Progresso::default());
        let acabou = Arc::new(AtomicBool::new(false));
        let vigia = vigiar(progresso.clone(), acabou.clone());
        let familia = familia(&setup);
        let pasta = setup.parent().unwrap().to_path_buf();
        let r = executar(&setup, "", &pasta, &novo_log(), &[], &[], false, &progresso, crate::piloto::Modo::Assistente, Some(&destino), carga_do_pacote(&setup, familia), familia);
        acabou.store(true, Ordering::Relaxed);
        let _ = vigia.join();
        let r = r.expect("o instalador não abriu");
        println!("RESULTADO código {:?} desistiu {:?} | jogo {:?}", r.codigo, r.desistiu, executavel(&destino));
        assert!(codigo_de_sucesso(r.codigo), "{:?}", r.desistiu);
        assert!(executavel(&destino).is_some(), "instalou na pasta que o piloto escreveu");
    }

    /// Um desinstalador de verdade respondido pelo piloto, para limpar o que os testes ao
    /// vivo instalaram: `VITRINE_DESINSTALAR` é o programa e `VITRINE_DESINSTALAR_ARGS`, os
    /// argumentos (o "-removeonly" do InstallShield, o log do Wise).
    #[test]
    #[ignore = "VITRINE_DESINSTALAR aponta para um desinstalador de verdade"]
    fn desinstalador_respondido_pelo_piloto() {
        let programa = PathBuf::from(std::env::var("VITRINE_DESINSTALAR").unwrap());
        let args = std::env::var("VITRINE_DESINSTALAR_ARGS").unwrap_or_default();
        let progresso = Arc::new(Progresso::default());
        let pasta = std::env::temp_dir();
        let r = executar(&programa, &args, &pasta, &novo_log(), &[], &[], false, &progresso, crate::piloto::Modo::Assistente, None, 0, Familia::Desconhecida);
        let r = r.expect("o desinstalador não abriu");
        println!("RESULTADO código {:?} desistiu {:?}", r.codigo, r.desistiu);
        assert!(codigo_de_sucesso(r.codigo), "{:?}", r.desistiu);
    }

    #[test]
    fn fracao_sabida_e_nao_sabida() {
        let p = Progresso::default();
        assert_eq!(p.fracao(), None);
        p.marcar_fracao(0.0, 1);
        assert_eq!(p.fracao(), Some(0.0), "zero por cento é sabido");
        p.marcar_fracao(0.456, 2);
        assert!((p.fracao().unwrap() - 0.456).abs() < 0.002);
        p.limpar_fracao();
        assert_eq!(p.fracao(), None);
    }

    #[test]
    fn pasta_lida_do_log() {
        let dir = std::env::temp_dir().join("vitrine-instalador-log");
        std::fs::create_dir_all(&dir).unwrap();
        let log = format!("2026-10-31 Log opened.\nDirectory for uninstall files: {}\nInstallation process succeeded.\n", dir.display());
        assert_eq!(pasta_do_log(&log), None, "pasta dentro do temporario nunca e a do jogo");
        assert_eq!(pasta_do_log("nada aqui"), None);
    }

    /// Um executável do Windows 3.1: o "NE" no lugar do "PE".
    fn exe_de_16_bits() -> Vec<u8> {
        let mut f = vec![0u8; 0x100];
        f[..2].copy_from_slice(b"MZ");
        f[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        f[0x80..0x82].copy_from_slice(b"NE");
        f
    }

    /// Um PE mínimo, sem seção nenhuma.
    fn exe_de_32_bits() -> Vec<u8> {
        let mut f = vec![0u8; 0x200];
        f[..2].copy_from_slice(b"MZ");
        f[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        f
    }

    #[test]
    fn de_16_bits_e_de_dos_se_reconhecem() {
        let pasta = pasta_de_teste("16bits");
        std::fs::write(pasta.join("SETUP.EXE"), exe_de_16_bits()).unwrap();
        assert!(examinar(&pasta.join("SETUP.EXE")).dezesseis_bits);
        // DOS puro: nada depois do MZ.
        let mut dos = vec![0u8; 0x80];
        dos[..2].copy_from_slice(b"MZ");
        std::fs::write(pasta.join("INSTALL.EXE"), dos).unwrap();
        assert!(examinar(&pasta.join("INSTALL.EXE")).dezesseis_bits);
        std::fs::write(pasta.join("SETUP32.EXE"), exe_de_32_bits()).unwrap();
        assert!(!examinar(&pasta.join("SETUP32.EXE")).dezesseis_bits);
        // Um texto qualquer não é executável de época nenhuma.
        std::fs::write(pasta.join("LEIAME.TXT"), b"leia-me").unwrap();
        assert!(!examinar(&pasta.join("LEIAME.TXT")).dezesseis_bits);
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn disco_de_16_bits_tem_outro_instalador_ao_lado() {
        let pasta = pasta_de_teste("outro-instalador");
        let setup = pasta.join("SETUP.EXE");
        std::fs::write(&setup, exe_de_16_bits()).unwrap();
        std::fs::create_dir_all(pasta.join("WIN32")).unwrap();
        std::fs::create_dir_all(pasta.join("REDIST")).unwrap();
        // Os que não servem: outro de 16 bits, um desinstalador, um redistribuível, um que
        // não é instalador.
        std::fs::write(pasta.join("INSTALL.EXE"), exe_de_16_bits()).unwrap();
        std::fs::write(pasta.join("unins000.exe"), exe_de_32_bits()).unwrap();
        std::fs::write(pasta.join("REDIST").join("vcredist_x86.exe"), exe_de_32_bits()).unwrap();
        std::fs::write(pasta.join("jogo.exe"), exe_de_32_bits()).unwrap();
        assert_eq!(outro_instalador(&setup), None);
        std::fs::write(pasta.join("WIN32").join("SETUP32.EXE"), exe_de_32_bits()).unwrap();
        assert_eq!(outro_instalador(&setup), Some(pasta.join("WIN32").join("SETUP32.EXE")));
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn instalacao_administrativa_desce_ate_o_jogo() {
        let pasta = pasta_de_teste("msi-admin");
        // A cópia do .msi fica na raiz; o jogo, em Arquivos de Programas\Empresa\Jogo.
        std::fs::write(pasta.join("jogo.msi"), b"x").unwrap();
        let fundo = pasta.join("PFiles").join("Empresa").join("Jogo");
        std::fs::create_dir_all(fundo.join("data")).unwrap();
        std::fs::write(fundo.join("jogo.exe"), b"MZ").unwrap();
        assert_eq!(raiz_do_msi(&pasta), Some(fundo.clone()));
        // Duas pastas lado a lado: o jogo é o conjunto, para de descer.
        std::fs::create_dir_all(pasta.join("PFiles").join("Outra")).unwrap();
        assert_eq!(raiz_do_msi(&pasta), Some(pasta.join("PFiles")));
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn segredo_nao_se_contorna() {
        let rodada = |desistiu: Option<&str>| Rodada { codigo: Some(1), consumidas: 0, desistiu: desistiu.map(String::from) };
        assert!(pede_segredo(&rodada(Some("o instalador pede um número de série: «CD-Key»"))));
        assert!(pede_segredo(&rodada(Some("o instalador pede uma senha: «Password»"))));
        assert!(!pede_segredo(&rodada(Some("o instalador parou numa tela que não sei responder"))));
        assert!(!pede_segredo(&rodada(None)));
    }

    #[test]
    fn burn_recebe_a_pasta() {
        let destino = Path::new(r"D:\Jogos\Um Jogo");
        let (programa, args) = argumentos(Familia::Burn, Path::new(r"C:\baixados\setup.exe"), destino, Path::new(r"C:\t\x.log")).unwrap();
        assert_eq!(programa, Path::new(r"C:\baixados\setup.exe"));
        assert_eq!(args, r#"/passive /norestart InstallFolder="D:\Jogos\Um Jogo""#);
    }

    #[test]
    fn outro_caminho_recomeca_a_contagem() {
        let p = Progresso::default();
        p.partes.store(3, Ordering::Relaxed);
        p.atual.store(2, Ordering::Relaxed);
        p.lido.store(50, Ordering::Relaxed);
        p.total.store(100, Ordering::Relaxed);
        p.modo.store(1, Ordering::Relaxed);
        p.fase.store(2, Ordering::Relaxed);
        p.apagadas.store(0, Ordering::Relaxed);
        p.marcar_fracao(0.5, 1);
        *p.vendo.lock().unwrap() = "Instalando".into();
        p.recomecar();
        assert_eq!((p.partes.load(Ordering::Relaxed), p.atual.load(Ordering::Relaxed)), (0, 0));
        assert_eq!((p.lido.load(Ordering::Relaxed), p.total.load(Ordering::Relaxed)), (0, 0));
        assert_eq!((p.modo.load(Ordering::Relaxed), p.fase.load(Ordering::Relaxed)), (0, 0));
        assert_eq!(p.fracao(), None);
        assert!(p.vendo.lock().unwrap().is_empty());
    }
}
