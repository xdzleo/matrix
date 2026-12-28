//! O EXECUTAR (Win+R): entende o que a pessoa escreveu e abre. A tela dele é `executar_vidro`.
//!
//! SEM ADMINISTRADOR. O Matrix é administrador, e o que se abre daqui não: vai por `abrir_direto` ou pelo
//! Explorer, e, se os dois falharem, não abre. Com Ctrl+Shift+Enter o pedido de administrador sai do Explorer,
//! e quem pergunta é o Windows, como sempre.
//!
//! O QUE ELE ENTENDE, nesta ordem: um caminho que existe; um endereço (https:, steam:, ms-settings:, shell:);
//! um programa registrado (`App Paths`) ou de uma pasta do PATH, com o que vier depois como argumentos. Tudo
//! numa thread: um disco de rede que não responde não prende a tela.
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::System::Registry::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Alvo {
    Pasta(PathBuf),
    /// Um endereço, que é de quem o Windows registrou para ele.
    Link(String),
    Programa { caminho: PathBuf, args: String },
}

/// Onde procurar. Nos testes, pastas de mentira.
pub struct Lugares {
    pub casa: PathBuf,
    pub path: Vec<PathBuf>,
    pub extensoes: Vec<String>,
    pub registrado: fn(&str) -> Option<PathBuf>,
}

impl Lugares {
    pub fn do_windows() -> Lugares {
        let var = |n: &str| std::env::var_os(n).unwrap_or_default();
        Lugares {
            casa: var("USERPROFILE").into(),
            path: std::env::split_paths(&var("PATH")).filter(|p| p.is_absolute()).collect(),
            extensoes: var("PATHEXT").to_string_lossy().split(';').filter(|e| e.starts_with('.')).map(str::to_lowercase).collect(),
            registrado,
        }
    }
}

/// O programa registrado com este nome em `App Paths`.
fn registrado(nome: &str) -> Option<PathBuf> {
    if nome.contains(['\\', '/']) {
        return None;
    }
    let nome = if Path::new(nome).extension().is_some() { nome.to_string() } else { format!("{nome}.exe") };
    let chave = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{nome}"));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|raiz| unsafe {
        let mut b = vec![0u16; 32768];
        let mut n = (b.len() * 2) as u32;
        RegGetValueW(raiz, &chave, PCWSTR::null(), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).ok().ok()?;
        let s = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0)?]);
        // Há quem o registre entre aspas.
        let p = PathBuf::from(s.trim().trim_matches('"'));
        p.is_absolute().then_some(p)
    })
}

/// Os nomes registrados, para completar.
fn registrados(v: &mut Vec<String>) {
    for raiz in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        unsafe {
            let mut k = HKEY::default();
            if RegOpenKeyExW(raiz, w!(r"Software\Microsoft\Windows\CurrentVersion\App Paths"), 0, KEY_READ, &mut k).is_err() {
                continue;
            }
            for i in 0..2000 {
                let mut b = [0u16; 260];
                let mut n = b.len() as u32;
                if RegEnumKeyExW(k, i, PWSTR(b.as_mut_ptr()), &mut n, None, PWSTR::null(), None, None).is_err() {
                    break;
                }
                v.push(String::from_utf16_lossy(&b[..n as usize]));
            }
            let _ = RegCloseKey(k);
        }
    }
}

/// Um arquivo que existe, mesmo o atalho dos apps da Loja, que não se deixa abrir para olhar.
fn existe(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

fn com_extensao(p: &Path, l: &Lugares) -> Option<PathBuf> {
    let mais = |e: &str| {
        let mut s = p.as_os_str().to_os_string();
        s.push(e);
        PathBuf::from(s)
    };
    // `cmd` é o cmd.exe, e não uma pasta com esse nome; o que já tem extensão vale como está.
    if p.extension().is_some() && existe(p) && !p.is_dir() {
        return Some(p.into());
    }
    l.extensoes.iter().map(|e| mais(e)).find(|p| existe(p) && !p.is_dir()).or_else(|| (existe(p) && !p.is_dir()).then(|| p.into()))
}

/// O nome sozinho: o caminho dele, o registrado ou o do PATH.
fn achar(nome: &str, l: &Lugares) -> Option<PathBuf> {
    if nome.is_empty() || nome.contains(['<', '>', '|', '?', '*', '"']) {
        return None;
    }
    let p = Path::new(nome);
    if p.is_absolute() {
        return com_extensao(p, l);
    }
    if nome.contains(['\\', '/']) {
        return com_extensao(&l.casa.join(p), l);
    }
    // No PATH, sem extensão não é programa do Windows: o Git tem lá um `notepad` que é um roteiro do bash.
    (l.registrado)(nome).or_else(|| l.path.iter().find_map(|d| com_extensao(&d.join(nome), l).filter(|p| p.extension().is_some()))).or_else(|| com_extensao(&l.casa.join(p), l))
}

/// Uma pasta: absoluta, ou dentro da pasta da pessoa.
fn pasta(s: &str, l: &Lugares) -> Option<PathBuf> {
    if s.trim().is_empty() {
        return None;
    }
    // `C:` sozinho seria a pasta em que o disco está agora.
    let p = match s.as_bytes() {
        [d, b':'] if d.is_ascii_alphabetic() => PathBuf::from(format!("{s}\\")),
        _ if s == "." || s == "~" => l.casa.clone(),
        _ if s == ".." => l.casa.parent()?.into(),
        // `\` é a raiz do disco do Windows.
        _ if s == "\\" || s == "/" => l.casa.ancestors().last()?.into(),
        _ => PathBuf::from(s.replace('/', "\\")),
    };
    [p.clone(), l.casa.join(p)].into_iter().find(|p| p.is_absolute() && p.is_dir())
}

pub fn expandir(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    if !s.contains('%') {
        return s.into();
    }
    let s = HSTRING::from(s);
    unsafe {
        let mut b = vec![0u16; ExpandEnvironmentStringsW(&s, None) as usize + 1];
        ExpandEnvironmentStringsW(&s, Some(&mut b));
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
    }
}

/// O que isto abre. `None`: nada com esse nome.
pub fn entender(texto: &str, l: &Lugares) -> Option<Alvo> {
    let t = expandir(texto.trim());
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    let sem_aspas = t.strip_prefix('"').and_then(|t| t.strip_suffix('"')).filter(|t| !t.contains('"')).unwrap_or(t);
    // Um programa do PATH ganha de uma pasta com o mesmo nome dentro da pasta da pessoa.
    let so_nome = !sem_aspas.contains(['\\', '/', ':', '.', '~']);
    if !so_nome {
        if let Some(p) = pasta(sem_aspas, l) {
            return Some(Alvo::Pasta(p));
        }
    }
    if crate::launch::e_endereco(sem_aspas) {
        return Some(Alvo::Link(sem_aspas.into()));
    }
    if sem_aspas.len() > 4 && sem_aspas.get(..4).is_some_and(|w| w.eq_ignore_ascii_case("www.")) && !sem_aspas.contains(' ') {
        return Some(Alvo::Link(format!("https://{sem_aspas}")));
    }
    let programa = |caminho: PathBuf, args: &str| Some(Alvo::Programa { caminho, args: args.trim().into() });
    if let Some(resto) = t.strip_prefix('"') {
        let (nome, args) = resto.split_once('"')?;
        return achar(nome, l).and_then(|c| programa(c, args)).or_else(|| pasta(nome, l).map(Alvo::Pasta));
    }
    // Sem aspas, um caminho pode ter espaços: vale o pedaço maior que existir (o Windows faz o contrário, e
    // abriria `C:\Program.exe` no lugar de `C:\Program Files\...`).
    let mut cortes: Vec<usize> = t.match_indices(' ').map(|(i, _)| i).collect();
    cortes.push(t.len());
    // Só os primeiros: uma linha com mil palavras não vira mil buscas.
    for i in cortes.into_iter().take(24).rev() {
        if let Some(c) = achar(t[..i].trim_end(), l) {
            return programa(c, &t[i..]);
        }
    }
    pasta(sem_aspas, l).map(Alvo::Pasta)
}

/// Abre. `tela`: onde a janela nasce. `Err`: o que dizer à pessoa. A pasta é de quem chamou (ver `arquivos`).
pub fn abrir(a: &Alvo, admin: bool, tela: isize, casa: &Path) -> std::result::Result<(), &'static str> {
    const NAO: &str = "O Windows não conseguiu abrir";
    let feito = match a {
        Alvo::Pasta(p) => crate::launch::abrir_comando(&p.to_string_lossy(), "", casa, tela, false),
        Alvo::Link(s) => crate::launch::abrir_comando(s, "", casa, tela, false),
        Alvo::Programa { caminho, args } => crate::launch::abrir_comando(&caminho.to_string_lossy(), args, casa, tela, admin),
    };
    feito.then_some(()).ok_or(NAO)
}

/* ---------------- o histórico ---------------- */

const LEMBRA: usize = 30;

fn arquivo() -> PathBuf {
    crate::settings::path().with_file_name("executar.txt")
}

/// O que já se abriu por aqui, o último primeiro. É dos comandos, e não do que foi copiado.
pub fn historico() -> Vec<String> {
    ler_historico(&std::fs::read_to_string(arquivo()).unwrap_or_default())
}

fn ler_historico(s: &str) -> Vec<String> {
    s.lines().map(str::trim).filter(|l| !l.is_empty()).take(LEMBRA).map(Into::into).collect()
}

fn lembrar(mut v: Vec<String>, novo: &str) -> Vec<String> {
    let novo = novo.trim();
    v.retain(|l| !l.eq_ignore_ascii_case(novo));
    v.insert(0, novo.into());
    v.truncate(LEMBRA);
    v
}

fn gravar(v: &[String]) {
    if cfg!(test) {
        return;
    }
    // Inteiro ou nada: o PC pode desligar no meio.
    let (p, novo) = (arquivo(), arquivo().with_extension("novo"));
    if let Err(e) = std::fs::write(&novo, v.join("\r\n")).and_then(|()| std::fs::rename(&novo, &p)) {
        eprintln!("executar: o histórico não foi gravado ({e})");
    }
}

pub fn anotar(texto: &str) {
    gravar(&lembrar(historico(), texto));
}

pub fn esquecer(texto: &str) {
    let mut v = historico();
    v.retain(|l| l != texto);
    gravar(&v);
}

/* ---------------- completar ---------------- */

/// Os programas do PATH e os registrados, lidos ao abrir e soltos ao fechar.
pub fn programas(l: &Lugares) -> Vec<String> {
    let mut v = Vec::new();
    registrados(&mut v);
    for d in &l.path {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let nome = e.file_name().to_string_lossy().into_owned();
            let serve = nome.rsplit_once('.').is_some_and(|(_, e)| l.extensoes.iter().any(|x| x[1..].eq_ignore_ascii_case(e)) || e.eq_ignore_ascii_case("msc"));
            if serve {
                v.push(nome);
            }
        }
    }
    for n in &mut v {
        // O `.exe` ninguém escreve.
        if n.len() > 4 && n.is_char_boundary(n.len() - 4) && n[n.len() - 4..].eq_ignore_ascii_case(".exe") {
            n.truncate(n.len() - 4);
        }
    }
    v.sort_by_cached_key(|n| n.to_lowercase());
    v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    v
}

/// O que oferecer para o que já foi escrito: do histórico, dos programas e, num caminho, do que há na pasta.
pub fn sugerir(texto: &str, historico: &[String], programas: &[String], quantas: usize) -> Vec<String> {
    let t = texto.trim_start().to_lowercase();
    if t.is_empty() {
        return historico.iter().take(quantas).cloned().collect();
    }
    let mut v: Vec<String> = Vec::new();
    let mut mais = |s: String| {
        if v.len() < quantas && !s.eq_ignore_ascii_case(&t) && !v.iter().any(|j| j.eq_ignore_ascii_case(&s)) {
            v.push(s);
        }
    };
    let comeca = |s: &str| s.to_lowercase().starts_with(&t);
    historico.iter().filter(|h| comeca(h)).for_each(|h| mais(h.clone()));
    da_pasta(texto.trim_start(), quantas).into_iter().for_each(&mut mais);
    programas.iter().filter(|p| comeca(p)).take(quantas).for_each(|p| mais(p.clone()));
    historico.iter().filter(|h| t.len() > 1 && h.to_lowercase().contains(&t)).for_each(|h| mais(h.clone()));
    v
}

/// `C:\Pro` oferece `C:\Program Files\`...
fn da_pasta(texto: &str, quantas: usize) -> Vec<String> {
    let texto = texto.trim_start_matches('"');
    let Some(i) = texto.rfind(['\\', '/']) else { return Vec::new() };
    let (antes, parte) = (&texto[..=i], texto[i + 1..].to_lowercase());
    let onde = PathBuf::from(expandir(antes));
    if !onde.is_absolute() {
        return Vec::new();
    }
    let mut v: Vec<(bool, String)> = std::fs::read_dir(onde)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.to_lowercase().starts_with(&parte).then(|| (!e.file_type().is_ok_and(|t| t.is_dir()), n))
        })
        .collect();
    v.sort_by_cached_key(|(arquivo, n)| (*arquivo, n.to_lowercase()));
    v.into_iter().take(quantas).map(|(arquivo, n)| format!("{antes}{n}{}", if arquivo { "" } else { "\\" })).collect()
}

#[cfg(test)]
#[path = "executar_testes.rs"]
mod testes;
