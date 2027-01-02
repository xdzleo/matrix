//! Os jogos que já estão instalados nesta máquina.
//!
//! POR QUE ISTO EXISTE: um menu de console mostra o que dá para jogar AGORA. A
//! conta do Xbox diz o que a pessoa possui, e o catálogo diz o que ela pode
//! baixar — nenhum dos dois sabe o que está no disco. Sem esta varredura, a
//! grade de quem tem cinquenta jogos na Steam aparece vazia, e o programa é uma
//! vitrine de coisas que não abrem.
//!
//! ONDE OS JOGOS ESTÃO, e não é num lugar só: cada loja guarda a própria lista,
//! no próprio formato, em lugares diferentes. Ninguém publica um índice comum.
//! O jeito de saber é ler o que cada uma escreve.
//!
//! A STEAM É A PRIMEIRA porque é onde está a maior parte dos jogos de PC, e
//! porque ela escreve tudo em texto: `libraryfolders.vdf` lista as pastas de
//! biblioteca, e cada pasta tem um `appmanifest_<id>.acf` por jogo instalado.
//! Os dois arquivos são do mesmo formato, o VDF da Valve.
//!
//! POR QUE LER O ARQUIVO E NÃO PERGUNTAR À STEAM: perguntar exigiria a Steam
//! aberta, e a graça de um menu de console é ele abrir antes de tudo. O arquivo
//! está lá com a Steam fechada, e a leitura custa menos de um milissegundo.
//!
//! NUMA THREAD PRÓPRIA, como o Xbox: a varredura toca o disco dezenas de vezes
//! — uma por manifesto — e nada que toca disco pode acontecer entre dois
//! quadros. O laço só olha para o resultado pronto.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// Um jogo encontrado no disco.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    pub name: String,
    /// Identificador na loja de origem. Para a Steam é o appid.
    pub app_id: u32,
    /// O que abrir. Para a Steam é `steam://rungameid/<appid>`.
    pub target: String,
    /// Endereço da arte de capa, quando a loja publica uma previsível.
    pub cover_url: String,
    pub store: Store,
    /// Onde os arquivos estão. Só para diagnóstico; nada depende disso.
    pub install_dir: PathBuf,
    /// Clássico baixado pela Vitrine: o nome do cartão de onde ele veio, quando não é o que aparece.
    pub baixado_como: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Store {
    #[default]
    Steam,
    /// O que a própria Vitrine baixou. Ver `vitrine_games`.
    Vitrine,
    Classics,
}

/* ------------------------------------------------------------------ */
/* VDF: o formato de texto da Valve                                   */
/* ------------------------------------------------------------------ */

/* O FORMATO É SIMPLES E TEM UMA ARMADILHA. Ele é uma árvore de
 * `"chave" "valor"` e `"chave" { ... }`, o que um leitor de pares resolve em
 * vinte linhas. A armadilha é a ESCAPA: nome de jogo com aspas dentro vem como
 * `\"`, e um leitor que procure a próxima aspa para fechar a string corta o
 * nome no meio e desalinha todo o resto do arquivo a partir dali.
 *
 * Isso não daria erro. Daria um jogo com nome truncado e, pior, os pares
 * seguintes lidos deslocados — o `appid` de um virando o `name` de outro. É o
 * tipo de defeito que aparece como "um jogo estranho na grade" meses depois.
 *
 * Por isso a leitura trata `\` como escapa, e por isso existe um teste com
 * aspas no nome. */

/// Um par `chave = valor` do VDF, com a profundidade em que ele estava.
#[derive(Debug, PartialEq, Eq)]
pub struct Pair {
    pub depth: usize,
    pub key: String,
    pub value: String,
}

/// Lê todos os pares de um texto VDF, em ordem.
///
/// Blocos viram profundidade, não estrutura: quem chama sabe o que procura, e
/// montar uma árvore para depois descê-la seria trabalho para nada.
pub fn parse_vdf(text: &str) -> Vec<Pair> {
    let bytes = text.as_bytes();
    let mut at = 0usize;
    let mut depth = 0usize;
    let mut pending: Option<String> = None;
    let mut out = Vec::new();

    while at < bytes.len() {
        match bytes[at] {
            b'{' => {
                /* A CHAVE QUE ABRE UM BLOCO SAI COMO PAR DE VALOR VAZIO.
                 *
                 * Ela não tem valor — ela É o bloco — e a primeira versão daqui
                 * simplesmente a descartava. Só que em `loginusers.vdf` o
                 * identificador da conta É a chave do bloco, e nada mais no
                 * arquivo o repete: descartá-la fazia o identificador da conta
                 * ser impossível de ler, e o sintoma foi um campo vazio sem
                 * nenhum erro em lugar nenhum.
                 *
                 * Sai na profundidade de FORA, que é onde ela está escrita. */
                if let Some(key) = pending.take() {
                    out.push(Pair {
                        depth,
                        key,
                        value: String::new(),
                    });
                }
                depth += 1;
                at += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                pending = None;
                at += 1;
            }
            b'"' => {
                let (token, next) = read_quoted(bytes, at);
                at = next;
                match pending.take() {
                    Some(key) => out.push(Pair {
                        depth,
                        key,
                        value: token,
                    }),
                    None => pending = Some(token),
                }
            }
            b'/' if at + 1 < bytes.len() && bytes[at + 1] == b'/' => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
            }
            _ => at += 1,
        }
    }

    out
}

/// Lê uma string entre aspas a partir da aspa de abertura em `start`.
///
/// Devolve o conteúdo já sem escapas e a posição logo depois da aspa final.
fn read_quoted(bytes: &[u8], start: usize) -> (String, usize) {
    let mut at = start + 1;
    let mut out = Vec::new();

    while at < bytes.len() {
        match bytes[at] {
            b'\\' if at + 1 < bytes.len() => {
                // `\"` é aspa literal, `\\` é barra, e o resto passa como veio.
                let next = bytes[at + 1];
                out.push(match next {
                    b'n' => b'\n',
                    b't' => b'\t',
                    other => other,
                });
                at += 2;
            }
            b'"' => {
                at += 1;
                break;
            }
            other => {
                out.push(other);
                at += 1;
            }
        }
    }

    (String::from_utf8_lossy(&out).into_owned(), at)
}

/* ------------------------------------------------------------------ */
/* Steam                                                              */
/* ------------------------------------------------------------------ */

/// Onde a Steam está instalada.
///
/// O REGISTRO PRIMEIRO, o caminho padrão depois: quem instalou noutro disco não
/// aparece no caminho padrão, e supor que todo mundo instalou em
/// `Program Files (x86)` é o tipo de suposição que só falha na máquina dos
/// outros.
pub fn steam_root() -> Option<PathBuf> {
    if let Some(path) = registry_string("Software\\Valve\\Steam", "SteamPath") {
        let path = PathBuf::from(path.replace('/', "\\"));
        if path.join("steamapps").is_dir() {
            return Some(path);
        }
    }

    for guess in [
        "C:\\Program Files (x86)\\Steam",
        "C:\\Program Files\\Steam",
    ] {
        let path = PathBuf::from(guess);
        if path.join("steamapps").is_dir() {
            return Some(path);
        }
    }
    None
}

/// As pastas de biblioteca da Steam, incluindo as de outros discos.
///
/// A PRÓPRIA PASTA DA STEAM CONTA, e nem sempre está no arquivo: em instalação
/// antiga o `libraryfolders.vdf` lista só as bibliotecas extras. Incluí-la
/// sempre e remover repetição é mais barato que descobrir qual versão escreveu
/// o arquivo.
pub fn steam_libraries(root: &Path) -> Vec<PathBuf> {
    let mut out = steam_bibliotecas_ditas(root);
    out.retain(|path| path.is_dir());
    out
}

/// As mesmas, só pelo que está escrito: não pergunta a nenhuma se ela existe.
fn steam_bibliotecas_ditas(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.join("steamapps")];

    let list = root.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(&list) {
        for pair in parse_vdf(&text) {
            if pair.key.eq_ignore_ascii_case("path") {
                // As barras já vêm simples do `parse_vdf`: trocar de novo comia uma do `\\pc\jogos`.
                let apps = PathBuf::from(&pair.value).join("steamapps");
                if !out.contains(&apps) {
                    out.push(apps);
                }
            }
        }
    }
    out
}

/// As dos discos daqui e as de outro PC, só pelo que está escrito: não pergunta a nenhuma.
pub fn steam_bibliotecas_separadas(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (fora, daqui) = steam_bibliotecas_ditas(root).into_iter().partition(|b| crate::jogos_no_disco::em_outro_pc(b));
    (daqui, fora)
}

/// Por quanto tempo vale o que uma pasta de outro PC respondeu, e quanto se espera pela resposta.
const VALE: std::time::Duration = std::time::Duration::from_secs(60);
const PACIENCIA: std::time::Duration = std::time::Duration::from_millis(500);

/// AS QUE RESPONDEM AGORA, sem ficar presa a um PC desligado (o Windows só desiste dele em 21 s). A pergunta às de
/// outro PC é feita à parte; a que não responde a tempo fica de fora, e entra quando responder. O segundo valor diz
/// se alguma ainda está sendo esperada: vale a pena olhar de novo logo.
pub fn steam_bibliotecas_que_respondem(root: &Path) -> (Vec<PathBuf>, bool) {
    let (mut daqui, fora) = steam_bibliotecas_separadas(root);
    daqui.retain(|b| b.is_dir());
    let (mut v, falta) = que_respondem(fora, |p| p.is_dir());
    daqui.append(&mut v);
    (daqui, falta)
}

fn que_respondem(pastas: Vec<PathBuf>, existe: fn(&Path) -> bool) -> (Vec<PathBuf>, bool) {
    use std::collections::HashMap;
    use std::sync::{Condvar, Mutex};
    use std::time::Instant;
    /// A última resposta e quando; e se há uma pergunta no ar.
    #[derive(Default)]
    struct Sabe { disse: Option<(bool, Instant)>, perguntando: bool }
    static SABE: Mutex<Option<HashMap<PathBuf, Sabe>>> = Mutex::new(None);
    static CHEGOU: Condvar = Condvar::new();
    if pastas.is_empty() { return (pastas, false); }
    let mut g = SABE.lock().unwrap_or_else(|e| e.into_inner());
    let velho = |s: &Sabe| s.disse.is_none_or(|(_, q)| q.elapsed() > VALE);
    for p in &pastas {
        let s = g.get_or_insert_with(HashMap::new).entry(p.clone()).or_default();
        if s.perguntando || !velho(s) { continue; }
        s.perguntando = true;
        let p = p.clone();
        let perguntar = move || {
            let r = existe(&p);
            let mut g = SABE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = g.as_mut().and_then(|m| m.get_mut(&p)) { *s = Sabe { disse: Some((r, Instant::now())), perguntando: false }; }
            CHEGOU.notify_all();
        };
        if std::thread::Builder::new().name("matrix-outro-pc".into()).stack_size(128 << 10).spawn(perguntar).is_err() { s.perguntando = false; }
    }
    // Quem já se sabe que não responde é perguntado de novo sem ninguém esperar por ele.
    let espera = |m: &Option<HashMap<PathBuf, Sabe>>| pastas.iter().any(|p| m.as_ref().and_then(|m| m.get(p)).is_some_and(|s| s.perguntando && !matches!(s.disse, Some((false, _)))));
    let (g, _) = CHEGOU.wait_timeout_while(g, PACIENCIA, |m| espera(m)).unwrap_or_else(|e| e.into_inner());
    let falta = espera(&g);
    let vivas = pastas.iter().filter(|p| g.as_ref().and_then(|m| m.get(*p)).is_some_and(|s| !s.perguntando && matches!(s.disse, Some((true, _))))).cloned().collect();
    (vivas, falta)
}

/// Um jogo está instalado de verdade quando o bit 4 está ligado.
///
/// `StateFlags` é um conjunto de bits, e 4 é `StateFullyInstalled`. Um jogo
/// baixando pela metade tem manifesto, tem nome e tem pasta — e abrir seria
/// mandar a Steam falhar na frente da pessoa.
const STATE_FULLY_INSTALLED: u32 = 4;

/// Coisas que a Steam instala e que não são jogos.
///
/// É UMA LISTA E NÃO UMA REGRA, e vale dizer por quê: eu procurei o campo que
/// separasse ferramenta de jogo no `appmanifest` e ele não existe. O manifesto
/// dos redistribuíveis é idêntico ao de um jogo — mesmo `LauncherPath`, mesmo
/// `StateFlags`, mesmo tudo. O tipo do aplicativo vive no `appinfo.vdf`, que é
/// binário, versionado pela Valve e muda de formato sem aviso; ler aquilo para
/// filtrar meia dúzia de entradas seria trocar um problema pequeno e estável
/// por um grande e frágil.
///
/// Os de Proton e das runtimes de Linux não aparecem numa máquina Windows, e
/// estão aqui porque custam um número cada e evitam a pergunta de quem abrir
/// isto num Steam Deck.
const NOT_GAMES: &[u32] = &[
    228980,  // Steamworks Common Redistributables
    1070560, // Steam Linux Runtime
    1391110, // Steam Linux Runtime 1.0 (scout)
    1628350, // Steam Linux Runtime 3.0 (sniper)
    1493710, // Proton Experimental
    2180100, // Proton Hotfix
    858280, 930400, 961940, 1054830, 1113280, 1245040, 1420170, 1580130, 1887720,
];

/// Redistribuível, runtime ou Proton: a Steam instala e atualiza, mas não é jogo.
pub fn steam_ferramenta(app_id: u32) -> bool {
    NOT_GAMES.contains(&app_id)
}

/// Lê um `appmanifest_*.acf`.
fn steam_game(path: &Path) -> Option<Game> {
    let text = std::fs::read_to_string(path).ok()?;
    let pairs = parse_vdf(&text);

    let mut app_id = 0u32;
    let mut name = String::new();
    let mut install_dir = String::new();
    let mut flags = 0u32;

    for pair in &pairs {
        match pair.key.as_str() {
            "appid" => app_id = pair.value.parse().unwrap_or(0),
            "name" => name = pair.value.clone(),
            "installdir" => install_dir = pair.value.clone(),
            "StateFlags" => flags = pair.value.parse().unwrap_or(0),
            _ => {}
        }
    }

    if app_id == 0
        || name.is_empty()
        || install_dir.is_empty()
        || flags & STATE_FULLY_INSTALLED == 0
        || NOT_GAMES.contains(&app_id)
    {
        return None;
    }

    let install_dir = path.parent()?.join("common").join(&install_dir);
    if !install_dir.is_dir() { return None; }
    Some(jogo_da_steam(app_id, name, install_dir))
}

/// O manifesto deste jogo, ao lado do `common`: a Steam o apaga quando termina de desinstalar.
pub fn manifesto_da_steam(g: &Game) -> Option<PathBuf> {
    let common = g.install_dir.parent().filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("common")))?;
    Some(common.parent()?.join(format!("appmanifest_{}.acf", g.app_id))).filter(|p| p.is_file())
}

/// O tamanho que a Steam anotou, sem percorrer a pasta (que pode estar em outro PC).
pub fn tamanho_da_steam(g: &Game) -> Option<u64> {
    let texto = std::fs::read_to_string(manifesto_da_steam(g)?).ok()?;
    parse_vdf(&texto).into_iter().find(|p| p.key == "SizeOnDisk")?.value.parse().ok().filter(|t| *t > 0)
}

/// O jogo da Steam a partir do que só ela sabe: o resto sai do número.
pub fn jogo_da_steam(app_id: u32, name: String, install_dir: PathBuf) -> Game {
    // "Sekiro™: Shadows Die Twice": a fonte não tem o ™, que virava um espaço
    // antes dos dois-pontos.
    let name: String = name.chars().filter(|c| !matches!(c, '™' | '®' | '©' | '℠')).collect();
    Game {
        name,
        app_id,
        /* `rungameid` E NÃO `launch`: o primeiro é o que a própria Steam usa
         * nos atalhos que ela cria, funciona com a Steam fechada (ela abre
         * sozinha) e respeita a configuração de inicialização do jogo. */
        target: format!("steam://rungameid/{app_id}"),
        cover_url: crate::steam::cover_url(app_id),
        store: Store::Steam,
        install_dir,
        baixado_como: String::new(),
    }
}

/// `f` em cada item, até oito ao mesmo tempo, com as respostas na ordem dos itens.
pub fn em_paralelo<T: Sync, R: Send>(itens: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    const JUNTOS: usize = 8;
    if itens.len() < 2 { return itens.iter().map(f).collect(); }
    let proximo = std::sync::atomic::AtomicUsize::new(0);
    let mut feitos: Vec<(usize, R)> = std::thread::scope(|s| {
        let maos: Vec<_> = (0..JUNTOS.min(itens.len())).map(|_| s.spawn(|| {
            let mut meus = Vec::new();
            loop {
                let i = proximo.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = itens.get(i) else { break meus };
                meus.push((i, f(item)));
            }
        })).collect();
        maos.into_iter().flat_map(|m| m.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    feitos.sort_unstable_by_key(|(i, _)| *i);
    feitos.into_iter().map(|(_, r)| r).collect()
}

/// Todos os jogos instalados pela Steam nesta máquina.
pub fn steam_games() -> Vec<Game> {
    steam_root().map(|root| steam_games_em(&steam_libraries(&root))).unwrap_or_default()
}

/// O mesmo, com as bibliotecas (`steam_libraries`) já conhecidas.
pub fn steam_games_em(bibliotecas: &[PathBuf]) -> Vec<Game> {
    let listas = em_paralelo(bibliotecas, |library| -> Vec<PathBuf> {
        std::fs::read_dir(library).map(|e| e.flatten().map(|e| e.path()).filter(|path| {
            path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("appmanifest_") && n.ends_with(".acf"))
        }).collect()).unwrap_or_default()
    });
    /* OITO MANIFESTOS POR VEZ. No disco daqui não faz diferença; numa biblioteca em outro PC
     * cada um é uma ida à rede, e em fila 38 jogos somavam uns 200 ms. */
    let manifestos: Vec<PathBuf> = listas.into_iter().flatten().collect();
    let mut out: Vec<Game> = em_paralelo(&manifestos, |m| steam_game(m)).into_iter().flatten().collect();

    /* MESMO JOGO EM DUAS BIBLIOTECAS acontece quando a pessoa move e a Steam
     * deixa o manifesto velho para trás. Fica um. */
    out.sort_by(|a, b| a.app_id.cmp(&b.app_id));
    out.dedup_by_key(|game| game.app_id);
    // A ordem final é a alfabética, que é a que a grade mostra.
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// UM jogo da Steam pelo appid, lendo só o manifesto dele em cada biblioteca.
///
/// PARA QUEM PRECISA DE UM SÓ (a ficha do jogo, na thread da tela): `steam_games` lê o
/// manifesto de todos os jogos de todos os discos, e cada ficha aberta de um jogo da
/// Steam pagava essa varredura inteira antes do quadro seguinte. Mesmas regras de
/// `steam_games`: instalado por inteiro, com a pasta no disco, e não ferramenta.
pub fn steam_game_by_id(app_id: u32) -> Option<Game> {
    if app_id == 0 {
        return None;
    }
    steam_game_nas(steam_bibliotecas_ditas(&steam_root()?), app_id)
}

/// PRIMEIRO OS DISCOS DAQUI. Uma biblioteca em outro PC que está desligado prende por 21 s quem pergunta
/// por ela (medido: é o prazo do Windows), e o jogo quase sempre está num disco deste. Ela só é
/// consultada quando ele não está em nenhum.
fn steam_game_nas(bibliotecas: Vec<PathBuf>, app_id: u32) -> Option<Game> {
    let (fora, daqui) = separar(bibliotecas);
    steam_game_in(&daqui, app_id).or_else(|| steam_game_in(&fora, app_id))
}

/// O jogo da Steam de que este executável é. `dele`: o executável está nesta pasta de instalação?
///
/// O OUTRO PC SÓ É PERGUNTADO SE O JOGO ESTÁ NELE: um executável de um disco daqui não é de uma biblioteca de lá, e
/// desligado ele prenderia esta resposta por uns 20 s.
pub fn steam_game_do_exe(exe: &Path, dele: impl Fn(&Path, &Path) -> bool) -> Option<Game> {
    steam_game_do_exe_nas(steam_bibliotecas_ditas(&steam_root()?), exe, dele)
}

fn steam_game_do_exe_nas(bibliotecas: Vec<PathBuf>, exe: &Path, dele: impl Fn(&Path, &Path) -> bool) -> Option<Game> {
    let (fora, daqui) = separar(bibliotecas);
    let achar = |b: &[PathBuf]| steam_games_em(b).into_iter().find(|g| dele(&g.install_dir, exe));
    achar(&daqui).or_else(|| if !fora.is_empty() && crate::jogos_no_disco::em_outro_pc(exe) { achar(&fora) } else { None })
}

/// As que estão em outro PC e as dos discos daqui, sem perguntar a nenhuma.
fn separar(bibliotecas: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    bibliotecas.into_iter().partition(|b| crate::jogos_no_disco::em_outro_pc(b))
}

/// As pastas dos jogos da Steam, as de outro PC à parte: dessas, nem se existem foi perguntado.
pub fn steam_pastas_de_jogos(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (fora, mut daqui) = separar(steam_bibliotecas_ditas(root));
    daqui.retain(|b| b.is_dir());
    let jogos = |v: Vec<PathBuf>| v.into_iter().map(|b| b.join("common")).collect();
    (jogos(daqui), jogos(fora))
}

/// A primeira biblioteca (na ordem de `steam_libraries`) com o jogo instalado.
fn steam_game_in(libraries: &[PathBuf], app_id: u32) -> Option<Game> {
    libraries.iter().find_map(|library| steam_game(&library.join(format!("appmanifest_{app_id}.acf"))))
}

/// Os jogos que a própria Vitrine baixou.
///
/// É ISTO QUE FECHA O CICLO DEPOIS DE FECHAR E ABRIR. Sem este segundo dono,
/// `Source::Local` existiria na biblioteca sem NENHUM produtor em toda a
/// árvore, e um jogo baixado ontem voltaria hoje mostrando "BAIXAR".
///
/// Uma listagem de diretório e uma leitura de texto por pasta: microssegundos
/// ao lado dos 3 ms medidos da varredura da Steam.
pub fn vitrine_games(pasta: &std::path::Path) -> Vec<Game> {
    let Ok(entradas) = std::fs::read_dir(pasta) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entrada in entradas.flatten() {
        let dir = entrada.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(texto) = std::fs::read_to_string(dir.join("vitrine.jogo")) else {
            continue;
        };
        let mut nome = String::new();
        let mut alvo = String::new();
        let mut capa = String::new();
        let mut estado = String::new();
        for linha in texto.lines() {
            let linha = linha.trim();
            if linha.is_empty() || linha.starts_with('#') {
                continue;
            }
            let Some((chave, valor)) = linha.split_once('=') else {
                continue;
            };
            match chave.trim() {
                "titulo" => nome = valor.trim().to_string(),
                "alvo" => alvo = valor.trim().to_string(),
                "capa" => capa = valor.trim().to_string(),
                "estado" => estado = valor.trim().to_string(),
                _ => {}
            }
        }
        /* ALVO QUE NÃO É O JOGO, gravado por uma versão com a regra antiga (o
         * instalador do anti-cheat, por exemplo): escolhe de novo e corrige o
         * marcador, para o jogo abrir sem reinstalar. */
        let nome_do_alvo = std::path::Path::new(&alvo).file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if texto.contains("estado=jogavel") && crate::instalador::nao_e_o_jogo(&nome_do_alvo) {
            if let Some(certo) = crate::instalador::executavel(&dir) {
                let certo = certo.to_string_lossy().to_string();
                let novo = texto.replace(&format!("alvo={alvo}"), &format!("alvo={certo}"));
                let _ = crate::update_store::atomic(&dir.join("vitrine.jogo"), novo.as_bytes());
                alvo = certo;
            }
        }
        /* "CLÁSSICO" SEM ROM: uma versão antiga lia o `ThirdPartyNotices.md` de
         * um jogo de PC como Mega Drive. Varre de novo e grava o que a pasta é. */
        let mut texto = texto;
        if texto.contains("estado=classico") && crate::emulators::has_rom(&dir).is_none() {
            let (certo, estado) = crate::download::varrer_pasta(&dir);
            if estado != "classico" {
                texto = texto
                    .replace(&format!("alvo={alvo}"), &format!("alvo={certo}"))
                    .replace("estado=classico", &format!("estado={estado}"));
                let _ = crate::update_store::atomic(&dir.join("vitrine.jogo"), texto.as_bytes());
                alvo = certo;
            }
        }
        // Instalador de nome qualquer ("Jogo-v1.2.exe"): o cartão diz "Instalar".
        if estado == "instalar" {
            crate::instalador::lembrar_instalador(&alvo);
        }
        /* Marcador sem nome ou sem alvo é marcador estragado, e ele descarta
         * SÓ ESTA pasta. Erro nunca derruba a abertura. */
        if nome.is_empty() || !is_local_target(&alvo) {
            continue;
        }
        out.push(Game {
            name: nome,
            // Não há loja de origem, então não há identificador dela. Zero é o
            // valor honesto — inventar um appid faria a ficha pedir conquistas
            // da Steam de um jogo que a Steam não conhece.
            app_id: 0,
            target: alvo,
            cover_url: capa,
            store: Store::Vitrine,
            install_dir: dir,
            baixado_como: String::new(),
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Tudo o que está instalado, de todas as lojas conhecidas.
pub fn scan() -> Vec<Game> {
    scan_com(&[])
}

/// Um download completo ainda pode ser só um instalador ou arquivo compactado.
/// Um alvo que a biblioteca mostra: jogo para jogar ou instalador para
/// instalar (o botão vira "Instalar").
pub fn is_local_target(target: &str) -> bool {
    is_playable_local_target(target) || is_installer_target(target)
}

pub fn is_installer_target(target: &str) -> bool {
    let path = Path::new(target);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    path.is_file() && crate::layout::rotulo_local(target) == "INSTALAR"
}

pub fn is_playable_local_target(target: &str) -> bool {
    let path = Path::new(target);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    path.is_file() && name.ends_with(".exe")
        && !name.starts_with("setup") && !name.starts_with("install") && !name.starts_with("unins")
        && !crate::instalador::instalador_lembrado(target)
}

/// A varredura, com as pastas de downloads da Vitrine quando elas são conhecidas (a de
/// agora e as de antes de uma troca: ver `download::Prefs::pastas_de_jogos`).
pub fn scan_com(pastas_vitrine: &[std::path::PathBuf]) -> Vec<Game> {
    juntar(steam_games(), daqui(pastas_vitrine))
}

/// Tudo menos a Steam: as outras lojas, os clássicos e o que a Vitrine baixou.
pub fn daqui(pastas_vitrine: &[std::path::PathBuf]) -> Vec<Game> {
    let mut out = crate::lojas_pc::jogos();
    out.extend(crate::emulators::cached());
    /* O GTA VI DO VODKA mora numa pasta qualquer (a que o launcher dele aponta), sem o
     * `vitrine.jogo`: entra pela configuração do launcher. Uma vez só, mesmo que a pasta
     * também esteja entre as da Vitrine. */
    if let Some(gta) = crate::conquistas_gta6::jogo_instalado() {
        out.push(gta);
    }
    for pasta in pastas_vitrine {
        out.extend(vitrine_games(pasta));
    }
    out
}

/// A lista da grade: uma vez cada jogo, por nome.
pub fn juntar(mut steam: Vec<Game>, daqui: Vec<Game>) -> Vec<Game> {
    steam.extend(daqui);
    let mut vistos = std::collections::HashSet::new();
    steam.retain(|g| vistos.insert(g.target.to_lowercase()));
    steam.sort_by_cached_key(|g| g.name.to_lowercase());
    steam
}

/* ------------------------------------------------------------------ */
/* Registro                                                           */
/* ------------------------------------------------------------------ */

/// Lê um texto de `HKEY_CURRENT_USER`.
pub(crate) fn registry_string(subkey: &str, value: &str) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_VALUE_TYPE,
    };

    unsafe {
        let mut key = HKEY::default();
        let path = HSTRING::from(subkey);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &path,
            0,
            KEY_READ,
            &mut key,
        )
        .is_err()
        {
            return None;
        }

        let name = HSTRING::from(value);
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let read = RegQueryValueExW(
            key,
            &name,
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        );
        if read.is_err() || size == 0 {
            let _ = RegCloseKey(key);
            return None;
        }

        let mut buffer = vec![0u8; size as usize];
        let read = RegQueryValueExW(
            key,
            &name,
            None,
            Some(&mut kind),
            Some(buffer.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if read.is_err() {
            return None;
        }

        // O valor vem em UTF-16 com terminador; o terminador não faz parte.
        let wide: Vec<u16> = buffer
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&wide))
    }
}

/// Anota a capa no marcador do jogo, para ela já estar na tela na próxima abertura. O
/// marcador fica na pasta do jogo, acima do executável.
pub fn guardar_capa(alvo: &std::path::Path, capa: &str) {
    let Some(marcador) = alvo.ancestors().skip(1).take(8).map(|p| p.join("vitrine.jogo")).find(|p| p.is_file()) else { return };
    let Ok(texto) = std::fs::read_to_string(&marcador) else { return };
    if texto.lines().any(|l| l.trim_start().starts_with("capa=")) { return; }
    let fim = if texto.is_empty() || texto.ends_with('\n') { "" } else { "\n" };
    // Com a luz caindo no meio, o arquivo cortado tirava o jogo da biblioteca.
    let _ = crate::update_store::atomic(&marcador, format!("{texto}{fim}capa={capa}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn em_paralelo_devolve_na_ordem() {
        let itens: Vec<u64> = (0..100).collect();
        let r = em_paralelo(&itens, |&n| { std::thread::sleep(std::time::Duration::from_micros((n * 37) % 300)); n * 2 });
        assert_eq!(r, itens.iter().map(|n| n * 2).collect::<Vec<_>>());
        assert_eq!(em_paralelo(&[7], |n| n + 1), [8]);
        assert!(em_paralelo(&[], |n: &u8| *n).is_empty());
    }

    #[test]
    fn a_capa_fica_no_marcador_uma_vez_so() {
        let dir = std::env::temp_dir().join(format!("tungsten-capa-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("vitrine.jogo"), "titulo=Jogo\nestado=jogavel").unwrap();
        for capa in ["https://a/1.jpg", "https://a/2.jpg"] { guardar_capa(&dir.join("sub").join("jogo.exe"), capa); }
        assert_eq!(std::fs::read_to_string(dir.join("vitrine.jogo")).unwrap(), "titulo=Jogo\nestado=jogavel\ncapa=https://a/1.jpg\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn le_pares_e_profundidade() {
        let pairs = parse_vdf(
            r#"
            "libraryfolders"
            {
                "0"
                {
                    "path"  "C:\\Steam"
                    "apps"  {  "440"  "123"  }
                }
            }
            "#,
        );

        let path = pairs.iter().find(|p| p.key == "path").expect("path");
        assert_eq!(path.value, "C:\\Steam");
        assert_eq!(path.depth, 2);
        // O appid dentro de `apps` está mais fundo, e é assim que se sabe que
        // ele não é um `path` solto.
        let app = pairs.iter().find(|p| p.key == "440").expect("app");
        assert_eq!(app.depth, 3);
    }

    /// A ARMADILHA DO FORMATO, num teste próprio.
    ///
    /// Sem tratar a escapa, o leitor fecharia a string na aspa de dentro do
    /// nome e leria o resto do arquivo deslocado — o campo seguinte viraria
    /// valor do anterior. Não daria erro: daria um jogo errado na grade.
    #[test]
    fn aspas_dentro_do_nome_nao_desalinham_o_resto() {
        let pairs = parse_vdf(
            r#"
            "AppState"
            {
                "appid"   "12345"
                "name"    "Marvel\"s Guardians"
                "installdir"  "Guardians"
            }
            "#,
        );

        let name = pairs.iter().find(|p| p.key == "name").expect("name");
        assert_eq!(name.value, "Marvel\"s Guardians");
        // O campo DEPOIS do nome com aspas continua no lugar certo. É isto que
        // o teste existe para provar.
        let dir = pairs.iter().find(|p| p.key == "installdir").expect("dir");
        assert_eq!(dir.value, "Guardians");
    }

    #[test]
    fn comentario_nao_vira_par() {
        let pairs = parse_vdf(
            r#"
            // "falso" "par"
            "real"  "valor"
            "#,
        );
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].key, "real");
    }

    /// Jogo baixando pela metade não entra.
    ///
    /// Ele tem manifesto, nome e pasta — só não tem os arquivos. Mostrá-lo na
    /// grade seria oferecer um botão que manda a Steam falhar na frente da
    /// pessoa.
    #[test]
    fn so_entra_o_que_esta_inteiro() {
        let dir = std::env::temp_dir().join("vitrine-teste-steam");
        let _ = std::fs::create_dir_all(&dir);

        let inteiro = dir.join("appmanifest_1.acf");
        std::fs::create_dir_all(dir.join("common/Pronto")).unwrap();
        std::fs::write(
            &inteiro,
            "\"AppState\" { \"appid\" \"1\" \"name\" \"Pronto\" \"installdir\" \"Pronto\" \"StateFlags\" \"4\" }",
        )
        .unwrap();

        let pela_metade = dir.join("appmanifest_2.acf");
        std::fs::write(
            &pela_metade,
            "\"AppState\" { \"appid\" \"2\" \"name\" \"Baixando\" \"StateFlags\" \"1026\" }",
        )
        .unwrap();

        assert!(steam_game(&inteiro).is_some());
        assert!(steam_game(&pela_metade).is_none());
        std::fs::remove_dir(dir.join("common/Pronto")).unwrap();
        assert!(steam_game(&inteiro).is_none(), "manifesto antigo sem pasta não é instalação");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// O alvo é o que a própria Steam usa nos atalhos dela.
    #[test]
    fn o_alvo_abre_pela_steam() {
        let dir = std::env::temp_dir().join("vitrine-teste-alvo");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("appmanifest_292030.acf");
        std::fs::create_dir_all(dir.join("common/Witcher3")).unwrap();
        std::fs::write(
            &path,
            "\"AppState\" { \"appid\" \"292030\" \"name\" \"The Witcher 3\" \"installdir\" \"Witcher3\" \"StateFlags\" \"4\" }",
        )
        .unwrap();

        let game = steam_game(&path).expect("jogo");
        assert_eq!(game.target, "steam://rungameid/292030");
        assert!(game.cover_url.contains("292030"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Um jogo pelo appid lê só o manifesto dele e pula a biblioteca com o manifesto
    /// velho (sem a pasta), como a lista inteira faria.
    #[test]
    fn um_jogo_pelo_appid_acha_a_biblioteca_certa() {
        let base = std::env::temp_dir().join(format!("vitrine-teste-um-jogo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (velha, nova) = (base.join("a").join("steamapps"), base.join("b").join("steamapps"));
        let manifesto = "\"AppState\" { \"appid\" \"70\" \"name\" \"Half-Life\" \"installdir\" \"Half-Life\" \"StateFlags\" \"4\" }";
        for lib in [&velha, &nova] {
            std::fs::create_dir_all(lib).unwrap();
            std::fs::write(lib.join("appmanifest_70.acf"), manifesto).unwrap();
        }
        std::fs::create_dir_all(nova.join("common").join("Half-Life")).unwrap();
        let libs = vec![velha.clone(), nova.clone()];
        let jogo = steam_game_in(&libs, 70).expect("instalado na segunda");
        assert_eq!(jogo.install_dir, nova.join("common").join("Half-Life"));
        assert!(steam_game_in(&libs, 71).is_none());
        assert!(steam_game_by_id(0).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// `cargo test ... medida_do_pc_desligado -- --ignored --nocapture`: cinco PCs que não existem, um por
    /// vez para cada jeito de procurar (o Windows lembra por uns segundos do que não respondeu).
    #[test]
    #[ignore]
    fn medida_do_pc_desligado() {
        let raiz = std::env::temp_dir().join(format!("matrix-steam-medida-{}", std::process::id()));
        std::fs::create_dir_all(raiz.join("steamapps")).unwrap();
        let medir = |de: u8, f: fn(Vec<PathBuf>)| -> Vec<u128> {
            (0..5u8).map(|n| std::thread::spawn({
                let v = vec![raiz.join("steamapps"), PathBuf::from(format!(r"\\192.0.2.{}\jogos\steamapps", de + n))];
                move || { let t = std::time::Instant::now(); f(v); t.elapsed().as_millis() }
            })).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect()
        };
        println!("perguntar a todas: {:?} ms", medir(10, |mut v| v.retain(|p| p.is_dir())));
        println!("separar as daqui:  {:?} ms", medir(30, |v| { let _ = v.into_iter().partition::<Vec<_>, _>(|b| crate::jogos_no_disco::em_outro_pc(b)); }));
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn a_pasta_que_demora_nao_prende_e_entra_quando_responde() {
        use std::time::{Duration, Instant};
        fn existe(p: &Path) -> bool {
            let n = p.to_string_lossy().into_owned();
            if n.contains("lenta") { std::thread::sleep(Duration::from_millis(1500)); }
            !n.contains("nada")
        }
        let p = |s: &str| PathBuf::from(format!(r"\\teste-{}\{s}", std::process::id()));
        let pedir = |v: &[&str]| que_respondem(v.iter().map(|s| p(s)).collect(), existe);
        assert_eq!(pedir(&[]), (vec![], false));
        assert_eq!(pedir(&["boa", "nada"]), (vec![p("boa")], false));
        let t = Instant::now();
        assert_eq!(pedir(&["boa", "lenta"]), (vec![p("boa")], true), "a que demora fica de fora, e a outra não");
        assert!(t.elapsed() < Duration::from_millis(1200), "{:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(1600));
        let t = Instant::now();
        assert_eq!(pedir(&["lenta", "boa"]), (vec![p("lenta"), p("boa")], false), "respondeu: entra, na ordem");
        assert!(t.elapsed() < Duration::from_millis(200), "a resposta é lembrada");
    }

    /// Com uma biblioteca num PC que não responde (192.0.2.1 é reservado: não existe), o jogo dos discos
    /// daqui é achado na hora, e nos dois jeitos de ordenar.
    #[test]
    fn o_pc_desligado_nao_atrasa_o_jogo_daqui() {
        let raiz = std::env::temp_dir().join(format!("matrix-steam-rede-{}", std::process::id()));
        let apps = raiz.join("steamapps");
        std::fs::create_dir_all(apps.join("common").join("Daqui")).unwrap();
        std::fs::write(apps.join("appmanifest_77.acf"), "\"AppState\"\n{\n\"appid\" \"77\"\n\"name\" \"Daqui\"\n\"installdir\" \"Daqui\"\n\"StateFlags\" \"4\"\n}\n").unwrap();
        std::fs::write(apps.join("libraryfolders.vdf"), "\"libraryfolders\"\n{\n\"0\"\n{\n\"path\" \"\\\\\\\\192.0.2.1\\\\jogos\"\n}\n}\n").unwrap();
        let ditas = steam_bibliotecas_ditas(&raiz);
        assert_eq!(ditas.len(), 2, "{ditas:?}");
        assert!(crate::jogos_no_disco::em_outro_pc(&ditas[1]), "{ditas:?}");
        for b in [ditas.clone(), ditas.into_iter().rev().collect()] {
            let t = std::time::Instant::now();
            assert_eq!(steam_game_nas(b, 77).map(|g| g.name).as_deref(), Some("Daqui"));
            assert!(t.elapsed() < std::time::Duration::from_secs(2), "esperou a rede: {:?}", t.elapsed());
        }
        let _ = std::fs::remove_dir_all(&raiz);
    }

    fn com_biblioteca_la(nome: &str) -> (PathBuf, PathBuf) {
        let raiz = std::env::temp_dir().join(format!("matrix-steam-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        let apps = raiz.join("steamapps");
        for (id, jogo) in [(77, "Daqui"), (78, "Outro")] {
            std::fs::create_dir_all(apps.join("common").join(jogo)).unwrap();
            std::fs::write(apps.join(format!("appmanifest_{id}.acf")), format!("\"AppState\"\n{{\n\"appid\" \"{id}\"\n\"name\" \"{jogo}\"\n\"installdir\" \"{jogo}\"\n\"StateFlags\" \"4\"\n}}\n")).unwrap();
        }
        std::fs::write(apps.join("libraryfolders.vdf"), "\"libraryfolders\"\n{\n\"0\"\n{\n\"path\" \"\\\\\\\\192.0.2.1\\\\jogos\"\n}\n}\n").unwrap();
        (apps.join("common").join("Outro").join("bin").join("outro.exe"), raiz)
    }

    #[test]
    fn o_pc_desligado_nao_atrasa_quem_reconhece_o_jogo_aberto() {
        let (exe, raiz) = com_biblioteca_la("aberto");
        let t = std::time::Instant::now();
        let achado = |exe: &Path| steam_game_do_exe_nas(steam_bibliotecas_ditas(&raiz), exe, |p, e| e.starts_with(p));
        assert_eq!(achado(&exe).map(|g| g.app_id), Some(78));
        // Nem para o programa daqui que não é da Steam, que era quem mais esperava.
        assert!(achado(Path::new(r"C:\Jogos\Solto\solto.exe")).is_none());
        let (daqui, fora) = steam_pastas_de_jogos(&raiz);
        assert_eq!((daqui, fora), (vec![raiz.join("steamapps").join("common")], vec![PathBuf::from(r"\\192.0.2.1\jogos\steamapps\common")]));
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "esperou a rede: {:?}", t.elapsed());
        let _ = std::fs::remove_dir_all(&raiz);
    }

    /// Com todas as bibliotecas respondendo, o jogo achado é o mesmo de antes, para cada um deste PC. Só lê.
    #[test]
    #[ignore = "a Steam deste PC"]
    fn o_jogo_achado_e_o_mesmo_de_antes() {
        let jogos = steam_games();
        let dele = |p: &Path, e: &Path| e.starts_with(p);
        for g in &jogos {
            let exe = g.install_dir.join("jogo.exe");
            assert_eq!(steam_game_do_exe(&exe, dele).map(|g| (g.app_id, g.install_dir)), Some((g.app_id, g.install_dir.clone())));
        }
        let fora = jogos.iter().filter(|g| crate::jogos_no_disco::em_outro_pc(&g.install_dir)).count();
        println!("{} jogos iguais, {fora} deles em outro PC", jogos.len());
    }

    #[test]
    #[ignore = "mede: espera a rede por uns 21 s"]
    fn medir_o_jogo_aberto_com_o_pc_desligado() {
        let (exe, raiz) = com_biblioteca_la("medida");
        // Um endereço de cada vez: por uns segundos o Windows lembra do que não respondeu, e a conta sairia errada.
        let fim = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() % 200 + 20;
        let vdf = raiz.join("steamapps").join("libraryfolders.vdf");
        std::fs::write(&vdf, std::fs::read_to_string(&vdf).unwrap().replace("192.0.2.1", &format!("192.0.2.{fim}"))).unwrap();
        let ditas = steam_bibliotecas_ditas(&raiz);
        let t = std::time::Instant::now();
        println!("{:?}: {:?} em {} ms", ditas[1], std::fs::metadata(&ditas[1]).err(), t.elapsed().as_millis());
        std::fs::write(&vdf, std::fs::read_to_string(&vdf).unwrap().replace(&format!("192.0.2.{fim}"), &format!("198.51.100.{fim}"))).unwrap();
        let dele = |p: &Path, e: &Path| e.starts_with(p);
        let t = std::time::Instant::now();
        let velho = steam_games_em(&steam_libraries(&raiz)).into_iter().find(|g| dele(&g.install_dir, &exe));
        let antes = t.elapsed().as_secs_f64() * 1e3;
        let mut v: Vec<f64> = (0..9).map(|_| {
            let t = std::time::Instant::now();
            assert_eq!(steam_game_do_exe_nas(steam_bibliotecas_ditas(&raiz), &exe, dele).map(|g| g.app_id), velho.as_ref().map(|g| g.app_id));
            t.elapsed().as_secs_f64() * 1e3
        }).collect();
        v.sort_by(f64::total_cmp);
        println!("MEDIDA reconhecer o jogo: antes {antes:.0} ms, agora {:.2} ms (pior {:.2}), {:.0}x", v[4], v[8], antes / v[4]);
        let _ = std::fs::remove_dir_all(&raiz);
    }
}

#[cfg(test)]
mod blocos {
    use super::*;

    /// A CHAVE QUE ABRE UM BLOCO TEM QUE APARECER.
    ///
    /// Em `loginusers.vdf` o identificador da conta é a chave do bloco e nada
    /// no arquivo o repete. Descartá-la — que era o comportamento — fazia o
    /// identificador da conta ficar vazio, sem erro nenhum: só um campo em
    /// branco que ninguém sabe explicar.
    #[test]
    fn a_chave_que_abre_bloco_vira_par_de_valor_vazio() {
        let pairs = parse_vdf(
            r#"
            "users"
            {
                "76561199565807491"
                {
                    "AccountName"  "alguem"
                    "MostRecent"   "1"
                }
            }
            "#,
        );

        let id = pairs
            .iter()
            .find(|p| p.key == "76561199565807491")
            .expect("o identificador da conta tem que sair");
        assert!(id.value.is_empty(), "chave de bloco nao tem valor");
        // Na profundidade de FORA, que é onde ela está escrita.
        assert_eq!(id.depth, 1);

        // E o que está dentro continua um nível mais fundo.
        let name = pairs.iter().find(|p| p.key == "AccountName").expect("nome");
        assert_eq!(name.value, "alguem");
        assert_eq!(name.depth, 2);
    }

    /// E isso não pode ter mexido na leitura da Steam.
    #[test]
    fn os_manifestos_continuam_lendo_igual() {
        let pairs = parse_vdf(
            r#"
            "libraryfolders" { "0" { "path" "D:\\SteamLibrary" "apps" { "440" "1" } } }
            "#,
        );
        let path = pairs.iter().find(|p| p.key == "path").expect("path");
        assert_eq!(path.value, r"D:\SteamLibrary");
        let app = pairs.iter().find(|p| p.key == "440").expect("app");
        assert_eq!(app.value, "1");
    }
}
