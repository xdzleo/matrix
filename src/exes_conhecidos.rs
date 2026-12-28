//! De que jogo é este executável, quando ele não está na Biblioteca, numa loja nem numa pasta de
//! jogos: a lista pública que o Discord usa para dizer "Jogando ...". Ela é baixada (nada é enviado) e
//! guardada resumida; a consulta lê o arquivo, e só acontece uma vez por executável.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const LISTA: &str = "https://discord.com/api/v9/applications/detectable";
/// Estão na lista e não são jogo: a sessão e o tempo jogado não são para eles.
const FORA: &[&str] = &["rpgmv.exe", "rpgvxace.exe", "aseprite.exe", "sfm.exe"];
/// Chegou uma lista nova: o que se respondeu antes dela não vale mais.
static CHEGOU: AtomicBool = AtomicBool::new(false);
pub fn chegou() -> bool { CHEGOU.swap(false, Ordering::AcqRel) }

fn arquivo() -> PathBuf { crate::session_store::directory().join("exes-conhecidos.txt") }

/// Mantém a lista em dia enquanto o Matrix estiver aberto (dias, às vezes): uma vez por dia pergunta ao
/// Discord se ela mudou, e só então baixa de novo. Sem rede, tenta daí a uma hora.
pub fn manter() {
    let _ = std::thread::Builder::new().name("vitrine-jogos-conhecidos".into()).spawn(|| {
        use windows::Win32::System::Threading::*;
        unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN); }
        loop {
            let hoje = arquivo().metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|i| i.as_secs() < 24 * 3600);
            if !hoje { if let Err(e) = atualizar(&arquivo(), LISTA) { eprintln!("jogos conhecidos: {e}"); } }
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    });
}

/// `Ok(false)`: não mudou desde a última vez.
fn atualizar(arquivo: &Path, endereco: &str) -> Result<bool, String> {
    use std::io::BufRead;
    // A primeira linha guarda a versão que o servidor deu a esta lista.
    let mut versao = String::new();
    if let Ok(f) = std::fs::File::open(arquivo) { let _ = std::io::BufReader::new(f).read_line(&mut versao); }
    let versao = versao.trim_end().strip_prefix("# ").unwrap_or("").to_string();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let (nova, corpo) = rt.block_on(async {
        let cliente = reqwest::Client::builder().timeout(std::time::Duration::from_secs(180)).build()?;
        let mut pedido = cliente.get(endereco);
        if !versao.is_empty() { pedido = pedido.header("If-None-Match", &versao); }
        let r = pedido.send().await?.error_for_status()?;
        if r.status() == reqwest::StatusCode::NOT_MODIFIED { return Ok((String::new(), None)); }
        let nova = r.headers().get("ETag").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        Ok::<_, reqwest::Error>((nova, Some(r.bytes().await?)))
    }).map_err(|e| e.to_string())?;
    let Some(corpo) = corpo else {
        // A data do arquivo é a da última conferência.
        let _ = std::fs::OpenOptions::new().write(true).open(arquivo).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return Ok(false);
    };
    let resumo = resumir(&corpo).ok_or("a lista veio num formato desconhecido")?;
    crate::session_store::atomic_write(arquivo, format!("# {nova}\n{resumo}").as_bytes()).map_err(|e| e.to_string())?;
    CHEGOU.store(true, Ordering::Release);
    eprintln!("jogos conhecidos: {} executáveis", resumo.lines().count());
    Ok(true)
}

/// Uma linha por executável do Windows: `pasta/jogo.exe<TAB>Nome`. Sem nome, sabe-se que é um jogo, e
/// não qual (o mesmo executável de vários, que só os argumentos separam).
fn resumir(json: &[u8]) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct App { name: String, #[serde(default)] executables: Option<Vec<Exe>> }
    #[derive(serde::Deserialize)]
    struct Exe { name: String, #[serde(default)] os: String, #[serde(default)] is_launcher: bool, #[serde(default)] arguments: Option<String> }
    let apps: Vec<App> = serde_json::from_slice(json).ok()?;
    let mut todos = std::collections::BTreeMap::<String, String>::new();
    for app in &apps {
        for e in app.executables.iter().flatten().filter(|e| e.os == "win32" && !e.is_launcher && !e.name.starts_with('>')) {
            let exe = e.name.to_lowercase().replace('\\', "/");
            if !exe.ends_with(".exe") || exe.contains(['\t', '\n']) { continue; }
            let nome = if e.arguments.as_deref().is_some_and(|a| !a.is_empty()) { String::new() } else { app.name.replace(['\t', '\n', '\r'], " ").trim().to_string() };
            todos.entry(exe).and_modify(|n| if *n != nome { n.clear() }).or_insert(nome);
        }
    }
    // Uma resposta estranha não apaga a lista boa.
    (todos.len() >= 1000 || cfg!(test)).then(|| todos.iter().map(|(e, n)| format!("{e}\t{n}\n")).collect())
}

/// O nome do jogo deste executável (vazio: é um jogo, e não se sabe qual). `None`: não é conhecido.
pub fn de_quem(exe: &Path) -> Option<String> { na_lista(&std::fs::read_to_string(arquivo()).ok()?, exe) }

fn na_lista(lista: &str, exe: &Path) -> Option<String> {
    let exe = exe.to_string_lossy().to_lowercase().replace('\\', "/");
    if FORA.contains(&exe.rsplit('/').next()?) { return None; }
    // A lista diz o executável ou as últimas pastas dele: vale a que diz mais.
    lista.lines().filter_map(|l| l.split_once('\t'))
        .filter(|(e, _)| exe.strip_suffix(e).is_some_and(|antes| antes.ends_with('/')))
        .max_by_key(|(e, _)| e.len()).map(|(_, n)| n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn o_executavel_diz_o_jogo() {
        let json = br#"[{"name":"Sekiro","executables":[{"name":"sekiro.exe","os":"win32"},{"name":"Sekiro.app","os":"darwin"}]},
            {"name":"Attack on Titan 2","executables":[{"name":"AOT2/AOT2_EU.exe","os":"win32"}]},
            {"name":"Metro 1","executables":[{"name":"metro.exe","os":"win32"}]},{"name":"Metro 2","executables":[{"name":"metro.exe","os":"win32"},{"name":"metro 2/metro.exe","os":"win32"}]},
            {"name":"Mod","executables":[{"name":"hl2.exe","os":"win32","arguments":"-game mod"},{"name":">javaw.exe","os":"win32"}]},
            {"name":"Loja","executables":[{"name":"loja.exe","os":"win32","is_launcher":true}]},{"name":"Aseprite","executables":[{"name":"aseprite.exe","os":"win32"}]},{"name":"Nada","executables":null}]"#;
        let l = resumir(json).unwrap();
        let q = |e: &str| na_lista(&l, Path::new(e));
        assert_eq!(q(r"D:\Qualquer\Sekiro.exe").as_deref(), Some("Sekiro"));
        assert_eq!(q(r"D:\meusekiro.exe"), None, "o nome inteiro, e não o fim dele");
        assert_eq!(q(r"C:\Jogos\AOT2\AOT2_EU.exe").as_deref(), Some("Attack on Titan 2"));
        assert_eq!(q(r"C:\Jogos\Outra\AOT2_EU.exe"), None, "a lista pede a pasta");
        assert_eq!(q(r"C:\metro.exe").as_deref(), Some(""), "dois jogos com o mesmo: é um jogo, e não se sabe qual");
        assert_eq!(q(r"C:\Metro 2\metro.exe").as_deref(), Some("Metro 2"));
        assert_eq!(q(r"C:\hl2.exe").as_deref(), Some(""));
        for nao in [r"C:\java\javaw.exe", r"C:\loja.exe", r"C:\aseprite.exe", r"C:\blender.exe"] { assert_eq!(q(nao), None, "{nao}"); }
    }
    /// Pela rede, de verdade: baixa, e na segunda vez só pergunta.
    #[test]
    #[ignore]
    fn a_lista_se_atualiza() {
        let f = std::env::temp_dir().join(format!("matrix-lista-{}.txt", std::process::id()));
        assert_eq!(atualizar(&f, LISTA), Ok(true));
        let antes = std::fs::read_to_string(&f).unwrap();
        assert!(antes.starts_with("# ") && na_lista(&antes, Path::new(r"D:\x\sekiro.exe")).is_some());
        let velho = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 24 * 3600);
        std::fs::OpenOptions::new().write(true).open(&f).unwrap().set_modified(velho).unwrap();
        assert_eq!(atualizar(&f, LISTA), Ok(false), "não mudou");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), antes);
        assert!(f.metadata().unwrap().modified().unwrap().elapsed().unwrap().as_secs() < 60, "conferida agora");
        // Sem rede, a guardada fica.
        assert!(atualizar(&f, "http://127.0.0.1:9/").is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), antes);
        let _ = std::fs::remove_file(f);
    }
    /// Com a lista de verdade: `LISTA=<detectable.json> cargo test a_lista_de_verdade -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_lista_de_verdade() {
        let l = resumir(&std::fs::read(std::env::var("LISTA").unwrap()).unwrap()).unwrap();
        let t = std::time::Instant::now();
        assert_eq!(na_lista(&l, Path::new(r"D:\x\sekiro.exe")).as_deref(), Some("Sekiro: Shadows Die Twice"));
        eprintln!("{} executáveis, {} KB, consulta em {:.2} ms", l.lines().count(), l.len() / 1024, t.elapsed().as_secs_f64() * 1000.0);
    }
}
