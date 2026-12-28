//! DIRETO PARA O JOGO: o launcher que fica entre o "Jogar" e o jogo não aparece.
//!
//! Três caminhos, do melhor para o que sobra:
//!
//! 1. O PRÓPRIO JOGO SABE PULAR. Cyberpunk 2077 e The Witcher 3 (`--launcher-skip`) e Baldur's Gate 3
//!    (`--skip-launcher`) têm um parâmetro para isso: o launcher nem abre.
//! 2. O LAUNCHER É DO JOGO, e não tem parâmetro. Ele abre atrás da arte do jogo que está abrindo, e o
//!    "Jogar" dele é apertado pela acessibilidade do Windows, como faz um leitor de tela.
//! 3. O CLIENTE É DE UMA LOJA (Rockstar, EA, Ubisoft…). Aberto com "abra este jogo", ele segue
//!    sozinho: só precisa ficar atrás da arte. Nele nada é apertado, porque o "Jogar" à vista pode ser
//!    o de outro jogo.
//!
//! NADA É CONTORNADO: o launcher continua rodando, com o login, a licença, a atualização e a nuvem
//! dele. E o que precisa da pessoa aparece: um pedido de senha, uma atualização que demora, um aviso.
//! O Y mostra o launcher na hora, e a chave fica em Configurações, Aplicativos.

use crate::bridge_model::{Action, Row};
use std::collections::HashMap;
use std::sync::{Mutex, atomic::{AtomicBool, Ordering}};
use std::time::Duration;

static LIGADO: AtomicBool = AtomicBool::new(true);
pub fn escolher(ligado: bool) { LIGADO.store(ligado, Ordering::Release); }
pub fn ligado() -> bool { LIGADO.load(Ordering::Acquire) }

/// O parâmetro com que o jogo da Steam pula o launcher dele.
fn da_steam(appid: u32) -> Option<&'static str> {
    match appid {
        1091500 | 292030 => Some("--launcher-skip"), // Cyberpunk 2077, The Witcher 3
        1086940 => Some("--skip-launcher"),          // Baldur's Gate 3
        _ => None,
    }
}

/// O mesmo, para o executável instalado por fora da Steam (GOG).
fn do_executavel(exe: &str) -> Option<&'static str> {
    let nome = exe.rsplit(['/', '\\']).next().unwrap_or(exe).to_ascii_lowercase();
    match nome.as_str() {
        "redprelauncher.exe" | "redlauncher.exe" => Some("--launcher-skip"),
        _ => None,
    }
}

/// Os parâmetros para abrir este executável sem o launcher.
pub fn parametros(exe: &str) -> Option<&'static str> {
    ligado().then(|| do_executavel(exe)).flatten()
}

/// Um jogo da Steam com parâmetro próprio: o que passar ao `steam.exe`.
///
/// PELA LINHA DE COMANDO E NÃO POR `steam://run/…//parâmetros`: pelo endereço a Steam para e pergunta
/// à pessoa se aceita os parâmetros, numa janela dela. As opções de inicialização que a pessoa pôs no
/// jogo continuam valendo.
pub fn pela_steam(alvo: &str) -> Option<String> {
    let id = crate::inicio_steam::appid(alvo)?;
    parametros_da_steam(id).map(|p| format!("-applaunch {id} {p}"))
}
/// Só os parâmetros do jogo, para quem o pede à Steam de outro jeito (`inicio_steam`).
pub fn parametros_da_steam(id: u32) -> Option<&'static str> {
    ligado().then(|| da_steam(id).or_else(|| achados(|a| a.get(&id).copied().flatten()))).flatten()
}

/* O JOGO DIZ QUE SABE PULAR O LAUNCHER DELE. O parâmetro está escrito no executável, inteiro e sozinho
 * ("-nolauncher" no Shadow of the Tomb Raider e nos outros do mesmo estúdio): achado ali, o Matrix o usa.
 * Assim vale para qualquer jogo, sem lista. O executável é lido uma vez por versão, e a resposta guardada. */
const PULAM: [&str; 8] = ["-nolauncher", "-no-launcher", "--no-launcher", "-skiplauncher", "-skip-launcher", "--skip-launcher", "-launcher-skip", "--launcher-skip"];
/// Quem abre o jogo espera a leitura até aqui; passando disto ela segue, e vale da próxima vez.
const LER: Duration = Duration::from_millis(400);
static ACHADOS: Mutex<Option<HashMap<u32, Option<&'static str>>>> = Mutex::new(None);
fn achados<T>(f: impl FnOnce(&mut HashMap<u32, Option<&'static str>>) -> T) -> T {
    f(ACHADOS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// O parâmetro escrito num pedaço de executável, em ASCII ou em UTF-16. Só a palavra inteira.
fn no_pedaco(b: &[u8]) -> Option<&'static str> {
    let ascii = memchr::memmem::find_iter(b, b"launcher").find_map(|i| {
        let de = b[..i].iter().rposition(|c| *c == 0)? + 1;
        let ate = i + b[i..].iter().position(|c| *c == 0)?;
        PULAM.into_iter().find(|p| p.as_bytes() == &b[de..ate])
    });
    ascii.or_else(|| memchr::memmem::find_iter(b, b"l\0a\0u\0n\0c\0h\0e\0r\0").find_map(|i| {
        PULAM.into_iter().find(|p| {
            let quer: Vec<u8> = [0].into_iter().chain(p.encode_utf16()).chain([0]).flat_map(u16::to_le_bytes).collect();
            let antes = 2 * (1 + p.find("launcher").unwrap_or(0));
            i >= antes && b.get(i - antes..i - antes + quer.len()) == Some(&quer[..])
        })
    }))
}
fn no_executavel(exe: &std::path::Path) -> Option<&'static str> {
    use std::io::Read;
    // A sobra leva a palavra cortada entre um pedaço e o outro.
    const PEDACO: usize = 4 << 20;
    const SOBRA: usize = 256;
    let mut f = std::fs::File::open(exe).ok()?;
    let mut b = vec![0u8; SOBRA + PEDACO];
    let mut tem = 0;
    loop {
        let n = f.read(&mut b[tem..]).ok()?;
        if n == 0 { return None; }
        tem += n;
        if let Some(p) = no_pedaco(&b[..tem]) { return Some(p); }
        if tem > SOBRA { b.copy_within(tem - SOBRA..tem, 0); tem = SOBRA; }
    }
}

/// Procura, antes de pedir o jogo `id` à Steam. `numero`: o jeito de abrir escolhido. Lê o disco.
pub fn descobrir(id: u32, numero: Option<u32>) {
    if !ligado() || da_steam(id).is_some() || achados(|a| a.contains_key(&id)) { return; }
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new().name("matrix-sem-launcher".into()).spawn(move || {
        let achado = procurar(id, numero);
        achados(|a| a.insert(id, achado));
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(LER);
}
fn procurar(id: u32, numero: Option<u32>) -> Option<&'static str> {
    let exe = crate::inicio_steam::executavel(id, numero)?;
    let m = std::fs::metadata(&exe).ok()?;
    let quando = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let versao = format!("{}|{}|{quando}", exe.display(), m.len());
    let arquivo = crate::session_store::directory().join("pular-launcher.json");
    let mut lidos: std::collections::BTreeMap<String, (String, String)> = std::fs::read(&arquivo).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if let Some((v, p)) = lidos.get(&id.to_string()) {
        if *v == versao { return PULAM.into_iter().find(|q| q == p); }
    }
    let achado = no_executavel(&exe);
    lidos.insert(id.to_string(), (versao, achado.unwrap_or_default().into()));
    if let Err(e) = serde_json::to_vec(&lidos).map_err(std::io::Error::from).and_then(|b| crate::session_store::atomic_write(&arquivo, &b)) { eprintln!("sem launcher: {e}"); }
    if let Some(p) = achado { eprintln!("sem launcher: {} aceita {p}", exe.display()); }
    achado
}

/// Quanto tempo um launcher fica escondido, à espera de o jogo abrir sozinho.
pub const DO_JOGO: Duration = Duration::from_secs(20);
/// O cliente de uma loja confere a conta, a nuvem e a versão antes de abrir o jogo.
pub const DO_CLIENTE: Duration = Duration::from_secs(45);
/// Depois do "Jogar" apertado.
pub const DEPOIS_DE_APERTAR: Duration = Duration::from_secs(20);

/// Os nomes do botão num launcher sem perfil, dentro da pasta do próprio jogo.
const JOGAR: [&str; 11] = ["jogar", "play", "play game", "start game", "launch game", "launch", "start", "iniciar jogo", "iniciar", "jugar", "jouer"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passo {
    Esperar,
    /// O "Jogar" deste launcher está na linha com este número.
    Apertar(usize),
    /// Ele precisa da pessoa.
    Mostrar,
}

/// O que a janela do Xbox (a que confere a licença antes do jogo da Loja) está dizendo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Xbox {
    /// Ainda conferindo.
    Conferindo,
    /// A conta não tem o jogo: a frase nossa, pronta para a tela.
    SemLicenca(String),
    /// Outra coisa, com botões para a pessoa.
    Pergunta,
}
pub fn janela_do_xbox(exe: &str) -> bool { exe.rsplit(['/', '\\']).next().is_some_and(|n| n.eq_ignore_ascii_case("gamingservicesui.exe")) }
/// PELO CÓDIGO, que não muda de um idioma para outro: 0x803F8xxx e 0x803F9xxx são as recusas de licença da
/// Loja. A janela em inglês dela ficava no meio da tela, com botões que levam ao navegador.
pub fn xbox(linhas: &[Row], textos: &[String]) -> Xbox {
    let codigo = linhas.iter().map(|r| r.name.as_str()).chain(textos.iter().map(String::as_str)).find_map(|t| {
        let t = t.to_ascii_uppercase();
        let i = t.find("0X8")?;
        t.get(i + 2..i + 10).filter(|c| c.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_string)
    });
    match codigo {
        Some(c) if c.starts_with("803F8") || c.starts_with("803F9") => Xbox::SemLicenca(format!(
            "O Xbox não liberou este jogo para a sua conta. Confira se ele foi comprado ou se a assinatura está ativa (código 0x{c}).")),
        Some(_) => Xbox::Pergunta,
        None if linhas.iter().any(|r| r.automation_id.starts_with("CustomButton")) => Xbox::Pergunta,
        None => Xbox::Conferindo,
    }
}

/// O que fazer com o que se leu do launcher escondido. `nomes`: os do perfil dele, se tem.
pub fn decidir(linhas: &[Row], nomes: &[String], apertar: bool, apertou: bool) -> Passo {
    let pede_login = |r: &Row| r.password || r.action == Action::Edit && {
        let n = r.name.to_lowercase();
        ["mail", "senha", "password", "usuário", "username"].iter().any(|p| n.contains(p))
    };
    if linhas.iter().any(pede_login) { return Passo::Mostrar; }
    if !apertar || apertou { return Passo::Esperar; }
    let e_jogar = |r: &&Row| {
        let n = r.name.trim().to_lowercase();
        matches!(r.action, Action::Invoke | Action::Select)
            && if nomes.is_empty() { JOGAR.contains(&n.as_str()) } else { nomes.iter().any(|p| p.to_lowercase() == n) }
    };
    linhas.iter().find(e_jogar).map_or(Passo::Esperar, |r| Passo::Apertar(r.id))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn l(id: usize, nome: &str, action: Action, password: bool) -> Row {
        Row { id, name: nome.into(), automation_id: String::new(), action, password, checked: false }
    }

    #[test]
    fn o_executavel_diz_que_pula_o_launcher() {
        // Como está no Shadow of the Tomb Raider.
        assert_eq!(no_pedaco(b"-benchmark\0\0-nolauncher\0\0-nodriverwarning\0"), Some("-nolauncher"));
        let largo = |t: &str| t.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        assert_eq!(no_pedaco(&largo("x\0--skip-launcher\0y\0")), Some("--skip-launcher"));
        for nao in [&b"\0nolauncher\0"[..], b"\0-nolauncher=1\0", b"\0use -nolauncher\0", b"\0launcher\0", b"-nolauncher", b"launcher", b""] { assert_eq!(no_pedaco(nao), None); }
        assert_eq!(no_pedaco(&largo("\0-nolaunchers\0")), None);
        // Cortado entre dois pedaços da leitura.
        let d = std::env::temp_dir().join(format!("matrix-pula-{}.exe", std::process::id()));
        for de in [(4usize << 20) + 250, (4 << 20) + 256, (8 << 20) + 200, 10] {
            let mut b = vec![b'x'; 9 << 20];
            b[de..de + 13].copy_from_slice(b"\0-nolauncher\0");
            std::fs::write(&d, &b).unwrap();
            assert_eq!(no_executavel(&d), Some("-nolauncher"), "{de}");
        }
        std::fs::write(&d, vec![b'x'; 5 << 20]).unwrap();
        assert_eq!(no_executavel(&d), None);
        let _ = std::fs::remove_file(&d);
    }
    #[test]
    fn a_recusa_do_xbox_vira_frase_nossa() {
        let b = |id: &str, nome: &str| Row { automation_id: id.into(), ..l(0, nome, Action::Invoke, false) };
        let fechar = [b("CloseButton", "Controle sem nome")];
        assert_eq!(xbox(&fechar, &["Checking for updates...".into()]), Xbox::Conferindo);
        // Como a janela veio no Gears of War: E-Day, em 27/12/2026.
        let recusa = [b("", "Close"), b("", "Error code: (0x803f8007)"), b("CustomButton1", "Manage subscription"), b("CustomButton2", "Order history")];
        assert!(matches!(xbox(&recusa, &[]), Xbox::SemLicenca(m) if m.contains("0x803F8007")));
        assert_eq!(xbox(&[b("CustomButton1", "Update")], &[]), Xbox::Pergunta);
        assert_eq!(xbox(&[], &["Error code: 0x87E10BC6".into()]), Xbox::Pergunta);
        assert!(janela_do_xbox(r"C:\Program Files\WindowsApps\x\GamingServicesUI.exe") && !janela_do_xbox("x\\outro.exe"));
    }

    #[test]
    fn os_jogos_que_sabem_pular() {
        assert_eq!(pela_steam("steam://rungameid/1091500").as_deref(), Some("-applaunch 1091500 --launcher-skip"));
        assert_eq!(pela_steam("steam://rungameid/1086940").as_deref(), Some("-applaunch 1086940 --skip-launcher"));
        // O resto abre como sempre abriu, e um endereço com parâmetros não é mexido.
        for a in ["steam://rungameid/35140", "steam://run/1091500//+connect", "C:\\x\\Cyberpunk2077.exe", "steam://rungameid/1091500 -x"] { assert!(pela_steam(a).is_none(), "{a}"); }
        assert_eq!(parametros("D:\\GOG\\Cyberpunk 2077\\REDprelauncher.exe"), Some("--launcher-skip"));
        assert_eq!(parametros("D:\\GOG\\Cyberpunk 2077\\bin\\x64\\Cyberpunk2077.exe"), None);
    }

    #[test]
    fn aperta_so_o_jogar_e_uma_vez() {
        let linhas = [l(0, "Configurações", Action::Invoke, false), l(1, " JOGAR ", Action::Invoke, false), l(2, "Jogar em modo de segurança", Action::Invoke, false)];
        let nomes = ["Jogar".to_string(), "Play".to_string()];
        assert_eq!(decidir(&linhas, &nomes, true, false), Passo::Apertar(1));
        assert_eq!(decidir(&linhas, &nomes, true, true), Passo::Esperar, "não insiste");
        assert_eq!(decidir(&linhas, &nomes, false, false), Passo::Esperar, "no cliente de uma loja, o Jogar pode ser de outro jogo");
        assert_eq!(decidir(&linhas[..1], &nomes, true, false), Passo::Esperar, "atualizando: o botão ainda não está lá");
        assert_eq!(decidir(&[l(4, "Play Game", Action::Invoke, false)], &[], true, false), Passo::Apertar(4));
        // Uma caixa de marcar ou um campo com esse nome não é o botão.
        assert_eq!(decidir(&[l(5, "Play", Action::Toggle, false)], &[], true, false), Passo::Esperar);
    }

    #[test]
    fn o_login_e_sempre_da_pessoa() {
        let jogar = l(0, "Jogar", Action::Invoke, false);
        for campo in [l(1, "Senha", Action::Edit, true), l(1, "E-mail", Action::Edit, false), l(1, "Email address", Action::Edit, false)] {
            for apertar in [true, false] { assert_eq!(decidir(&[jogar.clone(), campo.clone()], &[], apertar, false), Passo::Mostrar); }
        }
        // A busca do cliente não é um login.
        assert_eq!(decidir(&[l(1, "Buscar jogos", Action::Edit, false)], &[], false, false), Passo::Esperar);
    }
}
