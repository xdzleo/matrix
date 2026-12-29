//! O NOME DE CADA APARELHO USB, já lido. Ao abrir, quase todo jogo (pelo DirectInput) pergunta o nome a cada mouse,
//! teclado, controle e LED do PC, um por um, e cada um leva de 2 a 6 ms para responder a mesma coisa: num PC com 26 deles
//! são 100 ms de tela preta. O condutor lê todos ao pôr a peça e guarda; a peça responde daqui.
//!
//! A chave é o nome do aparelho no Windows (`\Device\000000a5`): religado na tomada, ele ganha outro, e o velho não serve
//! mais. Eles recomeçam a cada vez que o PC liga, e por isso o arquivo diz de qual vez é.
use std::{collections::HashMap, ffi::c_void, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::Foundation::HANDLE;

/// Produto e fabricante. `None`: o aparelho não respondeu, e quem perguntar vai a ele.
pub type Nomes = [Option<String>; 2];
#[link(name = "ntdll")]
extern "system" { fn NtQueryObject(h: HANDLE, qual: i32, onde: *mut c_void, tam: u32, usou: *mut u32) -> i32; }

/// O número desta vez em que o PC ligou, que o Windows mantém à vista de todo processo.
fn vez() -> u32 { unsafe { std::ptr::read_volatile(0x7FFE_02C4 as *const u32) } }
pub fn arquivo() -> Option<PathBuf> { Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Vitrine").join("guardados").join("aparelhos.txt")) }

/// O nome do aparelho aberto em `h`.
pub fn chave(h: HANDLE) -> Option<String> {
    let mut b = [0u64; 80];
    unsafe {
        if NtQueryObject(h, 1, b.as_mut_ptr().cast(), 640, null_mut()) < 0 { return None; }
        let (n, p) = ((b[0] & 0xFFFF) as usize / 2, b[1] as *const u16);
        if n == 0 || p.is_null() { return None; }
        let s = String::from_utf16(std::slice::from_raw_parts(p, n)).ok()?;
        s.starts_with("\\Device\\").then_some(s)
    }
}
pub fn ler() -> HashMap<String, Nomes> { arquivo().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(HashMap::new, |t| de_texto(&t, vez())) }
fn de_texto(t: &str, vez: u32) -> HashMap<String, Nomes> {
    let mut l = t.lines();
    if l.next().and_then(|v| v.parse().ok()) != Some(vez) { return HashMap::new(); }
    let nome = |s: Option<&str>| s.and_then(|s| s.strip_prefix('=')).map(String::from);
    l.filter_map(|l| { let mut c = l.split('\t'); Some((c.next()?.to_string(), [nome(c.next()), nome(c.next())])) }).collect()
}
fn em_texto(m: &HashMap<String, Nomes>, vez: u32) -> String {
    let nome = |n: &Option<String>| n.as_ref().filter(|n| !n.contains(['\t', '\n', '\r'])).map_or("-".into(), |n| format!("={n}"));
    let mut v: Vec<_> = m.iter().map(|(k, n)| format!("{k}\t{}\t{}\n", nome(&n[0]), nome(&n[1]))).collect();
    v.sort();
    format!("{vez}\n{}", v.concat())
}
pub fn guardar(m: &HashMap<String, Nomes>) {
    let Some(p) = arquivo() else { return };
    let _ = p.parent().map(std::fs::create_dir_all);
    // Dois jogos podem abrir juntos: cada um troca o arquivo inteiro.
    let novo = p.with_extension(format!("{}.novo", std::process::id()));
    if std::fs::write(&novo, em_texto(m, vez())).is_ok() && std::fs::rename(&novo, &p).is_err() { let _ = std::fs::remove_file(novo); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vai_e_volta_e_so_vale_nesta_vez() {
        let m: HashMap<String, Nomes> = [("\\Device\\1".into(), [Some("Controle é este".into()), None]), ("\\Device\\2".into(), [Some(String::new()), Some("X".into())])].into();
        assert_eq!(de_texto(&em_texto(&m, 7), 7), m);
        assert!(de_texto(&em_texto(&m, 7), 8).is_empty() && de_texto("", 7).is_empty() && de_texto("lixo\na\tb", 7).is_empty());
        assert!(vez() > 0);
    }
}
