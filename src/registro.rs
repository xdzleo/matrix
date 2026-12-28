//! Leitura e gravação simples no registro do Windows, sem abrir o `reg.exe`.
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Registry::*;

fn nome(n: &str) -> HSTRING { HSTRING::from(n) }

/// Esta chave existe.
pub fn tem(raiz: HKEY, chave: &str) -> bool {
    let mut k = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(raiz, &nome(chave), 0, KEY_READ, &mut k).is_ok();
        if ok { let _ = RegCloseKey(k); }
        ok
    }
}

/// Um texto (`valor` vazio: o padrão da chave).
pub fn ler(raiz: HKEY, chave: &str, valor: &str) -> Option<String> {
    let mut buf = vec![0u16; 2048];
    let mut n = (buf.len() * 2) as u32;
    unsafe { RegGetValueW(raiz, &nome(chave), &nome(valor), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut n)) }.is_ok()
        .then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())]))
}

/// Grava, criando a chave se ela falta.
fn gravar(raiz: HKEY, chave: &str, valor: &str, tipo: REG_VALUE_TYPE, dados: &[u8]) -> bool {
    unsafe { RegSetKeyValueW(raiz, &nome(chave), PCWSTR(nome(valor).as_ptr()), tipo.0, Some(dados.as_ptr().cast()), dados.len() as u32) }.is_ok()
}
pub fn texto(raiz: HKEY, chave: &str, valor: &str, t: &str) -> bool {
    let largo: Vec<u8> = t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    gravar(raiz, chave, valor, REG_SZ, &largo)
}
pub fn numero(raiz: HKEY, chave: &str, valor: &str, n: u32) -> bool { gravar(raiz, chave, valor, REG_DWORD, &n.to_le_bytes()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grava_e_le_de_volta() {
        let casa = format!("Software\\MatrixTeste{}", std::process::id());
        let chave = format!("{casa}\\shell\\open\\command");
        let t = std::time::Instant::now();
        assert!(!tem(HKEY_CURRENT_USER, &chave));
        assert!(texto(HKEY_CURRENT_USER, &chave, "", "\"C:\\João\\x.exe\" \"%1\"") && texto(HKEY_CURRENT_USER, &chave, "vazio", "") && numero(HKEY_CURRENT_USER, &chave, "n", 7));
        assert_eq!(ler(HKEY_CURRENT_USER, &chave, "").as_deref(), Some("\"C:\\João\\x.exe\" \"%1\""));
        assert_eq!(ler(HKEY_CURRENT_USER, &chave, "vazio").as_deref(), Some(""));
        assert_eq!(ler(HKEY_CURRENT_USER, &chave, "nada"), None);
        println!("registro: {:?} as sete chamadas", t.elapsed());
        unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &nome(&casa)); }
        assert!(!tem(HKEY_CURRENT_USER, &casa));
    }
}
