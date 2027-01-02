//! A SENHA DO ARQUIVO COMPACTADO, quando quem publicou a deixou à vista.
//!
//! Muito `.rar` vem com senha e com ela escrita ao lado: num texto, no nome do arquivo, no comentário
//! do pacote, ou é o endereço do site. Aqui só se lê o que veio NO DOWNLOAD e o que já abriu outro
//! arquivo antes. NADA É ADIVINHADO: sem senha à vista, quem sabe é a pessoa, e a tela pergunta.
//!
//! As que abriram ficam guardadas no cofre do Windows (`secrets`, só este usuário abre): servem para o
//! próximo arquivo da mesma fonte e para retomar uma extração interrompida, que pede a senha de novo.

use std::path::{Path, PathBuf};

/// Quantas se tenta por arquivo: cada uma abre o pacote e confere um arquivo dele.
const MAXIMO: usize = 12;
/// Quantas ficam guardadas.
const GUARDADAS: usize = 20;
const MAIOR_TEXTO: u64 = 64 << 10;
const CHAVES: &[&str] = &["password", "passwort", "passwd", "contraseña", "contrasena", "mot de passe", "пароль", "senha", "pass", "pwd", "pw"];

/// As senhas a tentar neste arquivo, da mais provável para a menos.
pub fn candidatas(arquivo: &Path) -> Vec<String> {
    let mut v = do_download(arquivo);
    v.extend(guardadas());
    unicas(v)
}

fn unicas(v: Vec<String>) -> Vec<String> {
    let mut vistas = std::collections::HashSet::new();
    v.into_iter().filter(|s| (1..=64).contains(&s.chars().count()) && !s.chars().any(char::is_control) && vistas.insert(s.clone())).take(MAXIMO).collect()
}

fn do_download(arquivo: &Path) -> Vec<String> {
    let pasta = arquivo.parent().unwrap_or(Path::new("."));
    let mut v = Vec::new();
    for p in [arquivo, pasta] {
        v.extend(do_nome(&p.file_name().unwrap_or_default().to_string_lossy()));
    }
    v.extend(do_texto(&comentario(arquivo).unwrap_or_default()));
    let mut ao_lado: Vec<PathBuf> = std::fs::read_dir(pasta).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    ao_lado.sort();
    let mut sites = Vec::new();
    for p in ao_lado.iter().take(200) {
        let nome = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let extensao = nome.rsplit('.').next().unwrap_or("");
        if !matches!(extensao, "txt" | "nfo" | "diz" | "md" | "url" | "html" | "htm") || std::fs::metadata(p).map_or(true, |m| m.len() > MAIOR_TEXTO) {
            continue;
        }
        let texto = texto_de(&std::fs::read(p).unwrap_or_default());
        if extensao == "url" {
            sites.extend(do_atalho(&texto));
            continue;
        }
        v.extend(do_texto(&texto));
        v.extend(do_nome(p.file_stem().unwrap_or_default().to_string_lossy().as_ref()));
        // `senha.txt` só com ela dentro.
        let linhas: Vec<&str> = texto.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if let ([so], true) = (&linhas[..], CHAVES.iter().any(|c| nome.contains(c))) {
            v.push(so.to_string());
        }
    }
    v.extend(sites);
    v
}

fn texto_de(b: &[u8]) -> String {
    match b {
        [0xFF, 0xFE, resto @ ..] => String::from_utf16_lossy(&resto.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xEF, 0xBB, 0xBF, resto @ ..] => String::from_utf8_lossy(resto).into_owned(),
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

/// Onde acaba a palavra que anuncia a senha, se a linha tem uma (palavra inteira: "compass" não).
fn depois_da_chave(linha: &str) -> Option<usize> {
    let baixa = linha.to_lowercase();
    // Em minúsculas alguma letra pode mudar de tamanho: aí as posições não serviriam para a linha.
    if baixa.len() != linha.len() {
        return None;
    }
    let letra = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    CHAVES.iter().find_map(|c| {
        baixa.match_indices(c).map(|(i, _)| (i, i + c.len())).find(|&(i, f)| !letra(baixa[..i].chars().next_back()) && !letra(baixa[f..].chars().next())).map(|(_, f)| f)
    })
}

fn limpar(s: &str) -> String {
    s.trim().trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '«' | '»' | '“' | '”' | '|' | '*')).trim().to_string()
}

/// "Password: abc", "senha do arquivo = abc", ou a chave sozinha com a senha na linha de baixo.
fn do_texto(texto: &str) -> Vec<String> {
    let linhas: Vec<&str> = texto.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut v = Vec::new();
    for (i, linha) in linhas.iter().enumerate() {
        let Some(fim) = depois_da_chave(linha) else { continue };
        let resto = &linha[fim..];
        let valor = match resto.char_indices().find(|(_, c)| matches!(c, ':' | '=')) {
            // O separador vem logo: no meio de uma frase comprida, os dois-pontos são de outra coisa.
            Some((onde, c)) if resto[..onde].chars().count() <= 30 => limpar(&resto[onde + c.len_utf8()..]),
            _ if resto.trim().is_empty() => String::new(),
            _ => continue,
        };
        if valor.is_empty() {
            v.extend(linhas.get(i + 1).map(|l| limpar(l)));
            continue;
        }
        // A linha pode continuar depois dela ("abc (sem aspas)"): a inteira, e a primeira palavra.
        let primeira = valor.split_whitespace().next().map(limpar);
        v.push(valor);
        v.extend(primeira);
    }
    v
}

/// "Jogo [senha abc].rar", "Jogo (pass=abc)", "Jogo{{abc}}", "Jogo password abc.rar".
fn do_nome(nome: &str) -> Vec<String> {
    let nome = [".rar", ".zip", ".7z", ".001"].iter().find_map(|e| nome.len().checked_sub(e.len()).filter(|n| nome.is_char_boundary(*n) && nome[*n..].eq_ignore_ascii_case(e)).map(|n| &nome[..n])).unwrap_or(nome);
    let nome = nome.rsplit_once(".part").filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map_or(nome, |(t, _)| t);
    if let Some((_, resto)) = nome.split_once("{{") {
        return resto.split_once("}}").map(|(s, _)| limpar(s)).into_iter().collect();
    }
    nome.split(['[', ']', '(', ')'])
        .filter_map(|p| {
            let resto = &p[depois_da_chave(p)?..];
            let valor = limpar(resto.trim_start_matches([' ', '=', ':', '-', '_', '.']));
            (!valor.is_empty()).then_some(valor)
        })
        .collect()
}

/// O site do atalho que veio junto: em muitos, o endereço é a senha.
fn do_atalho(texto: &str) -> Vec<String> {
    let Some(url) = texto.lines().find_map(|l| l.trim().strip_prefix("URL=")) else { return Vec::new() };
    let site = url.split_once("://").map_or(url, |(_, r)| r).split(['/', '?', '#', ':']).next().unwrap_or("").to_lowercase();
    if !site.contains('.') {
        return Vec::new();
    }
    let sem = site.trim_start_matches("www.").to_string();
    vec![sem.clone(), format!("www.{sem}")]
}

/// O comentário do pacote: o do ZIP, no fim dele, e o do RAR 5, no começo.
fn comentario(arquivo: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(arquivo).ok()?;
    let mut cabeca = Vec::new();
    (&mut f).take(4096).read_to_end(&mut cabeca).ok()?;
    if cabeca.starts_with(b"PK") {
        let z = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
        return Some(texto_de(z.comment()));
    }
    if cabeca.starts_with(b"Rar!\x1a\x07\x01\0") {
        let onde = memchr::memmem::find(&cabeca, b"CMT")? + 3;
        return Some(texto_de(&cabeca[onde..]).replace('\0', "\n"));
    }
    None
}

fn cofre() -> Option<PathBuf> {
    #[cfg(test)]
    return None;
    #[cfg(not(test))]
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Vitrine").join("senhas-de-arquivos.dpapi"))
}

fn guardadas() -> Vec<String> {
    cofre().map(|c| guardadas_em(&c)).unwrap_or_default()
}

fn guardadas_em(cofre: &Path) -> Vec<String> {
    crate::secrets::load_large(cofre).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Esta abriu: vai para a frente das guardadas.
pub fn lembrar(senha: &str) {
    if let Some(c) = cofre() {
        lembrar_em(&c, senha);
    }
}

fn lembrar_em(cofre: &Path, senha: &str) {
    let mut v = guardadas_em(cofre);
    if v.first().is_some_and(|s| s == senha) {
        return;
    }
    v.retain(|s| s != senha);
    v.insert(0, senha.to_string());
    v.truncate(GUARDADAS);
    if let Ok(b) = serde_json::to_vec(&v) {
        let _ = crate::secrets::save_large(cofre, &b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_senha_escrita_no_texto() {
        assert_eq!(do_texto("Bem-vindo!\r\nPassword: abc123\r\n"), ["abc123", "abc123"]);
        assert_eq!(do_texto("senha do arquivo = \"Jogo Bom\"")[0], "Jogo Bom");
        assert_eq!(do_texto("PASSWORD\n\n  site.com  \n"), ["site.com"]);
        assert_eq!(do_texto("Пароль: лето")[0], "лето");
        assert!(do_texto("pass the compass: north").iter().all(|s| s != "compass"));
        assert!(do_texto("You need no password to play, and here is a long explanation about it: none").is_empty(), "frase comum");
        assert!(do_texto("compasso: 3/4").is_empty());
    }

    #[test]
    fn o_que_nao_se_digita_nao_e_senha() {
        assert_eq!(unicas(vec!["a\0b".into(), "boa".into(), String::new(), "x".repeat(65), "boa".into()]), ["boa"]);
    }

    #[test]
    fn a_senha_no_nome() {
        assert_eq!(do_nome("Jogo v1.2 [senha abc].rar"), ["abc"]);
        assert_eq!(do_nome("Jogo (pass=x-y).part1.rar"), ["x-y"]);
        assert_eq!(do_nome("Jogo{{s3nha}}.7z"), ["s3nha"]);
        assert_eq!(do_nome("Jogo password abc.zip"), ["abc"]);
        assert!(do_nome("Compass Adventure (2024).zip").is_empty());
        assert!(do_nome("ação.ra").is_empty(), "letra de dois bytes perto do fim");
    }

    #[test]
    fn o_site_do_atalho() {
        assert_eq!(do_atalho("[InternetShortcut]\r\nURL=https://www.Exemplo.com/jogo?x=1\r\n"), ["exemplo.com", "www.exemplo.com"]);
        assert!(do_atalho("[InternetShortcut]\nURL=steam\n").is_empty());
    }

    #[test]
    fn so_o_que_veio_no_download_e_sem_repetir() {
        let d = std::env::temp_dir().join(format!("matrix-senhas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("leia-me.txt"), "Senha: um").unwrap();
        std::fs::write(d.join("senha.txt"), "dois\n").unwrap();
        std::fs::write(d.join("site.url"), "[InternetShortcut]\nURL=http://tres.com/").unwrap();
        std::fs::write(d.join("grande.txt"), format!("senha: quatro\n{}", "x".repeat(70_000))).unwrap();
        let z = d.join("jogo.zip");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
            w.set_comment("Password: zero");
            w.finish().unwrap();
        }
        let v = candidatas(&z);
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(v, ["zero", "um", "dois", "tres.com", "www.tres.com"]);
    }

    #[test]
    fn a_que_abriu_fica_no_cofre() {
        let c = std::env::temp_dir().join(format!("matrix-senhas-{}.dpapi", std::process::id()));
        let _ = std::fs::remove_file(&c);
        for s in ["a", "b", "a"] { lembrar_em(&c, s); }
        assert_eq!(guardadas_em(&c), ["a", "b"]);
        assert!(!String::from_utf8_lossy(&std::fs::read(&c).unwrap()).contains("[\"a\""), "cifrado no disco");
        let _ = std::fs::remove_file(&c);
    }
}
