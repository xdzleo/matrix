//! O CONTRATO DE USO DOS JOGOS DA STEAM, na tela do Matrix. Na primeira vez a Steam para e pergunta
//! numa janela dela; com ela já aberta, dentro da janela principal, minimizada, e o jogo parecia não
//! abrir. Aqui o texto aparece na tela do jogo e a PESSOA aceita pelo controle. O Matrix nunca aceita
//! nada sozinho: sem o botão, nada é gravado e o jogo não abre.
//!
//! DE ONDE VEM. Quais contratos o jogo tem está na ficha dele (`inicio_steam::ficha`); qual versão já foi
//! aceita, na conta (`localconfig.vdf`, ou a Steam aberta). As regras são as da tela dela, lidas no código
//! em 27/12/2026: falta o que tem versão maior que a aceita, vale no país da conta e não é opcional.
//! O texto é o mesmo endereço que ela abre, em português quando há.
//!
//! O ACEITE é a mesma anotação que o botão dela faz, e é lido de volta: se não ficou, a tela diz.
use crate::inicio_steam::Valor;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Contrato { pub id: String, pub nome: String, pub url: String, pub versao: i32, pub paises: String, pub fora: String }

/// Os aceitos agora: a Steam demora a gravar no disco.
static ACEITOS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Todos os contratos da ficha, antes de saber o que já foi aceito.
fn da_ficha(ficha: &Valor) -> Vec<Contrato> {
    let raiz = ficha.em("appinfo").unwrap_or(ficha);
    let Some(Valor::Grupo(todos)) = raiz.em("common").and_then(|c| c.em("eulas")) else { return Vec::new() };
    todos.iter().filter_map(|(_, e)| {
        let c = Contrato {
            id: e.dito("id"), nome: e.dito("name"), url: e.dito("url"), versao: e.dito("version").parse().unwrap_or(0),
            paises: format!("{} {}", e.dito("countries"), e.dito("allowed_countries")).trim().to_ascii_uppercase(),
            fora: e.dito("disallowed_countries").to_ascii_uppercase(),
        };
        let vale = e.dito("required") != "0" && !c.url.is_empty() && !c.id.is_empty() && c.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        vale.then_some(c)
    }).collect()
}

fn no_pais(c: &Contrato, pais: &str) -> bool {
    let tem = |lista: &str| lista.split([',', ' ', ';']).any(|p| p == pais);
    if !c.paises.is_empty() { tem(&c.paises) } else { !tem(&c.fora) }
}

/// A versão aceita segundo o disco. A Steam grava de tempos em tempos: "não" aqui ainda pode ser "sim".
fn no_disco(conta: &str, id: &str) -> i32 {
    let chave = format!("\"{id}\"");
    conta.match_indices(&chave).find_map(|(i, _)| conta[i + chave.len()..].trim_start().strip_prefix('"')?.split('"').next()?.parse().ok()).unwrap_or(-1)
}

/// O arquivo da conta que está em uso: o mexido por último.
fn conta(steam: &Path) -> String {
    std::fs::read_dir(steam.join("userdata")).ok().into_iter().flatten().flatten()
        .map(|e| e.path().join("config").join("localconfig.vdf"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max().and_then(|(_, p)| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// O país do Windows, para quando a Steam não responde.
fn pais_do_windows() -> String {
    let mut b = [0u16; 16];
    #[link(name = "kernel32")]
    extern "system" { fn GetUserDefaultGeoName(nome: *mut u16, letras: i32) -> i32; }
    let n = unsafe { GetUserDefaultGeoName(b.as_mut_ptr(), b.len() as i32) };
    String::from_utf16_lossy(&b[..(n.max(1) as usize - 1).min(16)])
}

/// O que falta aceitar para abrir este jogo. Lê o disco e pergunta à Steam: nunca no laço da tela.
pub fn faltando(alvo: &str) -> Vec<Contrato> {
    let Some(appid) = crate::inicio_steam::appid(alvo) else { return Vec::new() };
    let Some(steam) = crate::installed::steam_root() else { return Vec::new() };
    let Some(ficha) = crate::inicio_steam::ficha(&steam, appid) else { return Vec::new() };
    let mut todos = da_ficha(&ficha);
    if let Ok(a) = ACEITOS.lock() { todos.retain(|c| !a.contains(&marca(c))); }
    if todos.is_empty() { return todos; }
    let conta = conta(&steam);
    todos.retain(|c| no_disco(&conta, &c.id) < c.versao);
    if todos.is_empty() { return todos; }
    // Só com algum em aberto no disco vale perguntar à Steam, que sabe o de agora e o país da conta.
    let mut pedido = vec!["eula"];
    pedido.extend(todos.iter().map(|c| c.id.as_str()));
    let v = crate::steam_loja::perguntar(&steam.to_string_lossy(), appid, &pedido).unwrap_or_default();
    let pais = v["country"].as_str().filter(|p| p.len() == 2).map_or_else(pais_do_windows, str::to_string).to_ascii_uppercase();
    let aceito = |i: usize| v["accepted"].get(i).and_then(serde_json::Value::as_i64).unwrap_or(-1);
    todos.into_iter().enumerate().filter(|(i, c)| aceito(*i) < c.versao as i64 && no_pais(c, &pais)).map(|(_, c)| c).collect()
}
fn marca(c: &Contrato) -> String { format!("{}:{}", c.id, c.versao) }

/// O texto do contrato, em linhas. Só do endereço da loja da Steam.
pub fn texto(c: &Contrato) -> Result<Vec<String>, String> {
    let resto = c.url.trim_start_matches("https://").trim_start_matches("http://");
    if !resto.starts_with("store.steampowered.com/") || resto.contains(['?', '#']) { return Err("o endereço do contrato não é da loja da Steam".into()); }
    let sem = || "Não deu para baixar o texto do contrato. Confira a internet e tente de novo.".to_string();
    let b = crate::conquistas_extra::http_get(&format!("https://{resto}?eulaLang=brazilian&json=1")).ok_or_else(sem)?;
    let v: serde_json::Value = serde_json::from_slice(&b).map_err(|_| sem())?;
    let linhas = limpar(v["content"].as_str().unwrap_or_default());
    if linhas.is_empty() { Err(sem()) } else { Ok(linhas) }
}

/// Sem as marcas de formatação da loja, e sem os buracos de linhas em branco.
fn limpar(t: &str) -> Vec<String> {
    let mut s = String::with_capacity(t.len());
    let mut resto = t;
    while let Some(i) = resto.find('[') {
        s.push_str(&resto[..i]);
        let depois = &resto[i + 1..];
        let marca = depois.find(']').map(|f| &depois[..f]).filter(|m| {
            let nome = m.trim_start_matches('/').split(['=', ' ']).next().unwrap_or_default().to_ascii_lowercase();
            matches!(nome.as_str(), "*" | "b" | "i" | "u" | "url" | "list" | "olist" | "h1" | "h2" | "h3" | "p" | "strike" | "hr" | "table" | "tr" | "td" | "th" | "img" | "quote" | "code")
        });
        match marca {
            Some(m) => { if m == "*" { s.push_str("\n• "); } resto = &depois[m.len() + 1..]; }
            None => { s.push('['); resto = depois; }
        }
    }
    s.push_str(resto);
    let mut v: Vec<String> = Vec::new();
    for l in s.replace('\t', " ").lines() {
        let l: String = l.trim().chars().filter(|c| !c.is_control()).collect();
        if l.is_empty() && v.last().is_none_or(String::is_empty) { continue; }
        v.push(l);
    }
    while v.last().is_some_and(String::is_empty) { v.pop(); }
    v
}

/// A PESSOA APERTOU ACEITAR. Anota na conta dela, abrindo a Steam se for preciso. Demora: numa thread.
pub fn aceitar(alvo: &str, lista: &[Contrato]) -> Result<(), String> {
    let appid = crate::inicio_steam::appid(alvo).ok_or("este jogo não é da Steam")?;
    let steam = crate::installed::steam_root().ok_or("o cliente Steam não está instalado")?;
    let versoes: Vec<String> = lista.iter().map(|c| c.versao.to_string()).collect();
    let mut pedido = vec!["eula-accept"];
    for (c, v) in lista.iter().zip(&versoes) { pedido.extend([c.id.as_str(), v.as_str()]); }
    let limite = Instant::now() + Duration::from_secs(60);
    let mut chamada = false;
    loop {
        match crate::steam_loja::perguntar(&steam.to_string_lossy(), appid, &pedido) {
            Ok(v) if v["status"] == "eula" => break,
            Ok(_) => return Err("a Steam não guardou o aceite".into()),
            Err(e) if crate::inicio_steam::ainda_nao(&e) && Instant::now() < limite => {
                if !chamada { chamada = true; crate::launch::abrir_steam(&steam); }
                std::thread::sleep(Duration::from_millis(700));
            }
            Err(e) => return Err(e),
        }
    }
    if let Ok(mut a) = ACEITOS.lock() { a.extend(lista.iter().map(marca)); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(s: &str) -> Valor { Valor::Texto(s.into()) }
    fn g(v: Vec<(&str, Valor)>) -> Valor { Valor::Grupo(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect()) }

    #[test]
    fn as_regras_sao_as_da_steam() {
        // Do Elden Ring: um contrato para o mundo, outro só para o Japão. E um que não é obrigatório.
        let f = g(vec![("appinfo", g(vec![("common", g(vec![("eulas", g(vec![
            ("0", g(vec![("id", t("1_eula_0")), ("name", t("A")), ("url", t("https://store.steampowered.com//eula/1_eula_0")), ("version", Valor::Numero(2)), ("countries", t("AD,BR,US"))])),
            ("1", g(vec![("id", t("1_eula_1")), ("url", t("https://x")), ("version", Valor::Numero(1)), ("countries", t("JP"))])),
            ("2", g(vec![("id", t("1_eula_2")), ("url", t("https://x")), ("required", Valor::Numero(0))])),
            ("3", g(vec![("id", t(r"..\outro")), ("url", t("https://x"))])),
            ("4", g(vec![("id", t("1_eula_4")), ("url", t("https://x"))])),
        ]))]))]))]);
        let v = da_ficha(&f);
        assert_eq!(v.iter().map(|c| (c.id.as_str(), c.versao)).collect::<Vec<_>>(), [("1_eula_0", 2), ("1_eula_1", 1), ("1_eula_4", 0)]);
        assert_eq!(v.iter().map(|c| no_pais(c, "BR")).collect::<Vec<_>>(), [true, false, true]);
        assert_eq!(v.iter().map(|c| no_pais(c, "JP")).collect::<Vec<_>>(), [false, true, true]);
        assert!(!no_pais(&Contrato { fora: "BR US".into(), ..Default::default() }, "BR"));
        assert!(da_ficha(&g(vec![])).is_empty());
    }

    #[test]
    fn o_disco_diz_a_versao_aceita() {
        let c = "\t\"1245620_eula_0\"\t\t\"2\"\r\n\t\"35140_eula_0\"\t\t\"0\"\r\n";
        assert_eq!((no_disco(c, "1245620_eula_0"), no_disco(c, "35140_eula_0"), no_disco(c, "1245620_eula_1"), no_disco("", "x")), (2, 0, -1, -1));
        // Sem versão na ficha ela vale 0: aceito uma vez (0) basta, e nunca aceito (-1) falta.
        assert!(no_disco(c, "35140_eula_0") >= 0 && no_disco(c, "391540_eula_0") < 0);
    }

    #[test]
    fn o_texto_sai_limpo() {
        let l = limpar("Título\r\n\r\n\r\n\r\n[list][*]Um [url=https://x]link[/url]\r\n[*]Dois[/list]\r\nEntre \"[]\" e [colchetes]\r\n\r\n");
        assert_eq!(l, ["Título", "", "• Um link", "", "• Dois", "Entre \"[]\" e [colchetes]"]);
        assert!(limpar("").is_empty());
        assert_eq!(limpar("a [b"), ["a [b"]);
        assert!(texto(&Contrato { url: "https://outro.com/eula".into(), ..Default::default() }).is_err());
        assert!(texto(&Contrato { url: "https://store.steampowered.com/x?y".into(), ..Default::default() }).is_err());
    }

    /// Só lê: o que falta nos jogos instalados deste PC, e o texto de um deles.
    #[test]
    #[ignore]
    fn os_deste_pc() {
        for j in crate::installed::steam_games() {
            let q = Instant::now();
            let v = faltando(&format!("steam://rungameid/{}", j.app_id));
            for c in &v { println!("{} | {} | versão {} | {} linhas | {} ms", j.app_id, c.nome, c.versao, texto(c).map_or(0, |t| t.len()), q.elapsed().as_millis()); }
        }
    }
}
