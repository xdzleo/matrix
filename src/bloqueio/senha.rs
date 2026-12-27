//! O PIN do Matrix e a senha do Windows.
//!
//! O PIN nunca é guardado: fica só uma conta dele que não volta atrás (PBKDF2 com SHA-256, sal
//! sorteado), e o arquivo ainda vai cifrado para esta conta do Windows (DPAPI). Errar demais faz
//! esperar, cada vez mais, e reiniciar a tela não zera a espera.
//!
//! A senha do Windows é entregue ao próprio Windows para conferir, e apagada da memória em seguida.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCOUNT_RESTRICTION, HANDLE};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Security::{LogonUserW, LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT};

pub const MINIMO: usize = 4;
pub const MAXIMO: usize = 12;
/// Quantas voltas a conta dá. Cada tentativa custa isto a quem tentar adivinhar com o arquivo na mão.
const VOLTAS: u32 = 600_000;
/// Erros de graça antes da espera.
const DE_GRACA: u32 = 5;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Guardado {
    sal: Vec<u8>,
    voltas: u32,
    resumo: Vec<u8>,
    #[serde(default)]
    erros: u32,
    /// Até quando esperar, em segundos desde 1970.
    #[serde(default)]
    ate: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resposta {
    Certa,
    /// Errada, e quantos erros faltam para começar a espera.
    Errada(u32),
    /// Só depois de tantos segundos.
    Espere(u64),
    /// O arquivo do PIN sumiu ou não se lê: só com a senha do Windows.
    SemPin,
}

pub fn arquivo() -> PathBuf {
    super::ajustes::pasta().join("bloqueio-pin.bin")
}

fn ler(p: &Path) -> Option<Guardado> {
    let b = crate::secrets::load_large(p).ok()?;
    serde_json::from_slice::<Guardado>(&b).ok().filter(|g| g.sal.len() == 16 && g.resumo.len() == 32 && g.voltas >= 1000)
}

fn gravar(p: &Path, g: &Guardado) -> Result<(), String> {
    let b = serde_json::to_vec(g).map_err(|e| e.to_string())?;
    crate::secrets::save_large(p, &b).map_err(|e| e.to_string())
}

pub fn tem_pin() -> bool {
    ler(&arquivo()).is_some()
}

pub fn tirar_pin() -> std::io::Result<()> {
    match std::fs::remove_file(arquivo()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// O que está errado com um PIN novo; `None` se ele serve.
pub fn defeito(pin: &str) -> Option<&'static str> {
    let d: Vec<i32> = pin.bytes().map(|b| b as i32).collect();
    if !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Some("Só números");
    }
    if d.len() < MINIMO {
        return Some("Use pelo menos 4 números");
    }
    if d.len() > MAXIMO {
        return Some("Use até 12 números");
    }
    let passo = d[1] - d[0];
    // 0000, 1234 e 4321 são os primeiros que alguém tenta.
    (passo.abs() <= 1 && d.windows(2).all(|p| p[1] - p[0] == passo)).then_some("Fácil demais: evite 1234 e números repetidos")
}

fn conta(pin: &str, sal: &[u8], voltas: u32) -> Result<[u8; 32], String> {
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, PCWSTR::null(), BCRYPT_ALG_HANDLE_HMAC_FLAG).ok().map_err(|e| e.message())?;
        let mut r = [0u8; 32];
        let feito = BCryptDeriveKeyPBKDF2(alg, Some(pin.as_bytes()), Some(sal), voltas as u64, &mut r, 0).ok();
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        feito.map(|_| r).map_err(|e| e.message())
    }
}

/// O tempo da resposta não diz onde está a diferença.
fn iguais(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

pub fn definir(pin: &str) -> Result<(), String> {
    definir_em(&arquivo(), pin, VOLTAS)
}

fn definir_em(p: &Path, pin: &str, voltas: u32) -> Result<(), String> {
    if let Some(d) = defeito(pin) {
        return Err(d.into());
    }
    let mut sal = vec![0u8; 16];
    unsafe { BCryptGenRandom(None, &mut sal, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().map_err(|e| e.message())?;
    let resumo = conta(pin, &sal, voltas)?.to_vec();
    gravar(p, &Guardado { sal, voltas, resumo, erros: 0, ate: 0 })
}

/// Quanto esperar depois de tantos erros seguidos: 30 s, 1 min, 2 min… até 15 min.
fn espera(erros: u32) -> u64 {
    if erros < DE_GRACA { 0 } else { (30u64 << (erros - DE_GRACA).min(5)).min(900) }
}

/// O mesmo PIN noutro lugar, sem a cifra desta conta: para a entrada do Windows, em que ela ainda não
/// existe. Quem protege o arquivo é a pasta.
pub fn copiar(para: &Path) -> Result<(), String> {
    let g = ler(&arquivo()).ok_or("Não há PIN")?;
    super::ajustes::gravar_json(para, &Guardado { erros: 0, ate: 0, ..g }).map_err(|e| e.to_string())
}

pub fn conferir(pin: &str) -> Resposta {
    conferir_em(&arquivo(), pin, agora())
}

/// Segundos desde 1970.
pub fn agora() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn conferir_em(p: &Path, pin: &str, agora: u64) -> Resposta {
    let Some(mut g) = ler(p) else { return Resposta::SemPin };
    // O relógio atrasado não faz esperar mais que o castigo inteiro.
    let falta = g.ate.saturating_sub(agora).min(espera(g.erros));
    if falta > 0 {
        return Resposta::Espere(falta);
    }
    // O erro é anotado ANTES da conta: desligar o PC no meio não dá uma tentativa de graça.
    g.erros += 1;
    g.ate = match espera(g.erros) { 0 => 0, e => agora + e };
    if gravar(p, &g).is_err() {
        return Resposta::SemPin;
    }
    if conta(pin, &g.sal, g.voltas).is_ok_and(|r| iguais(&r, &g.resumo)) {
        (g.erros, g.ate) = (0, 0);
        let _ = gravar(p, &g);
        return Resposta::Certa;
    }
    match espera(g.erros) { 0 => Resposta::Errada(DE_GRACA - g.erros), e => Resposta::Espere(e) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoWindows {
    Certa,
    Errada,
    /// A conta não tem senha: não há o que conferir.
    Vazia,
    /// O Windows não respondeu nem sim nem não (conta bloqueada, servidor fora…), com o código dele.
    Recusou(u32),
}

/// A conta desta sessão, como o Windows a chama.
pub fn usuario() -> String {
    let mut b = [0u16; 257];
    let mut n = b.len() as u32;
    let _ = unsafe { windows::Win32::System::WindowsProgramming::GetUserNameW(windows::core::PWSTR(b.as_mut_ptr()), &mut n) };
    String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1).min(256)])
}

/// Confere a senha da conta desta sessão. Leva o tempo que o Windows quiser: fora da janela.
pub fn conferir_no_windows(senha: &str) -> DoWindows {
    use windows::Win32::Foundation::{ERROR_LOGON_FAILURE, ERROR_PASSWORD_EXPIRED};
    let (quem, mut texto) = (HSTRING::from(usuario()), zeroize::Zeroizing::new(senha.encode_utf16().chain(Some(0)).collect::<Vec<u16>>()));
    let dominio = std::env::var("USERDOMAIN").unwrap_or_else(|_| ".".into());
    let mut token = HANDLE::default();
    let r = unsafe { LogonUserW(&quem, &HSTRING::from(dominio), PCWSTR(texto.as_mut_ptr()), LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, &mut token) };
    match r {
        Ok(()) => {
            unsafe { let _ = CloseHandle(token); }
            // Uma conta sem senha com a política antiga aceita a vazia: não é senha.
            if senha.is_empty() { DoWindows::Vazia } else { DoWindows::Certa }
        }
        Err(e) if e.code() == ERROR_ACCOUNT_RESTRICTION.to_hresult() && senha.is_empty() => DoWindows::Vazia,
        Err(e) if e.code() == ERROR_LOGON_FAILURE.to_hresult() => DoWindows::Errada,
        // Certa, mas vencida: é a senha da pessoa.
        Err(e) if e.code() == ERROR_PASSWORD_EXPIRED.to_hresult() => DoWindows::Certa,
        Err(e) => DoWindows::Recusou(e.code().0 as u32 & 0xffff),
    }
}

/// Esta conta não tem senha? Só pergunta ao Windows se ele diz que ela pode não ter: numa conta com
/// senha, cada pergunta contaria como um erro.
pub fn conta_sem_senha() -> bool {
    #[repr(C)]
    struct Info1 {
        nome: *mut u16,
        senha: *mut u16,
        idade: u32,
        nivel: u32,
        casa: *mut u16,
        nota: *mut u16,
        marcas: u32,
        roteiro: *mut u16,
    }
    #[link(name = "netapi32")]
    extern "system" {
        fn NetUserGetInfo(servidor: PCWSTR, quem: PCWSTR, nivel: u32, saida: *mut *mut Info1) -> u32;
        fn NetApiBufferFree(b: *mut Info1) -> u32;
    }
    const PODE_NAO_TER: u32 = 0x20;
    let (quem, mut i) = (HSTRING::from(usuario()), std::ptr::null_mut());
    let pode = unsafe {
        let pode = NetUserGetInfo(PCWSTR::null(), PCWSTR(quem.as_ptr()), 1, &mut i) == 0 && !i.is_null() && (*i).marcas & PODE_NAO_TER != 0;
        if !i.is_null() {
            NetApiBufferFree(i);
        }
        pode
    };
    pode && conferir_no_windows("") == DoWindows::Vazia
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arquivo_de_teste(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("matrix-pin-{n}-{}.bin", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn o_pin_certo_entra_e_o_errado_espera_cada_vez_mais() {
        let p = arquivo_de_teste("espera");
        assert_eq!(conferir_em(&p, "2580", 100), Resposta::SemPin);
        definir_em(&p, "2580", 1000).unwrap();
        assert_eq!(conferir_em(&p, "2580", 100), Resposta::Certa);
        for falta in [4, 3, 2, 1] {
            assert_eq!(conferir_em(&p, "1111", 100), Resposta::Errada(falta));
        }
        assert_eq!(conferir_em(&p, "1111", 100), Resposta::Espere(30));
        // Na espera nem o certo entra, e tentar não a aumenta.
        assert_eq!(conferir_em(&p, "2580", 110), Resposta::Espere(20));
        assert_eq!(conferir_em(&p, "1111", 130), Resposta::Espere(60));
        assert_eq!(conferir_em(&p, "2580", 189), Resposta::Espere(1));
        assert_eq!(conferir_em(&p, "2580", 190), Resposta::Certa);
        assert_eq!(conferir_em(&p, "1111", 190), Resposta::Errada(4), "acertar zera");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn relogio_mexido_nao_tranca_para_sempre() {
        let p = arquivo_de_teste("relogio");
        definir_em(&p, "2580", 1000).unwrap();
        for _ in 0..5 {
            conferir_em(&p, "1111", 1_000_000);
        }
        assert_eq!(conferir_em(&p, "2580", 10), Resposta::Espere(30), "nunca mais que o castigo");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn a_espera_cresce_e_para_em_quinze_minutos() {
        assert_eq!([4, 5, 6, 7, 8, 9, 10, 99].map(espera), [0, 30, 60, 120, 240, 480, 900, 900]);
    }

    #[test]
    fn o_arquivo_nao_mostra_o_pin_nem_se_repete() {
        let (a, b) = (arquivo_de_teste("a"), arquivo_de_teste("b"));
        definir_em(&a, "2580", 1000).unwrap();
        definir_em(&b, "2580", 1000).unwrap();
        assert_ne!(ler(&a).unwrap().resumo, ler(&b).unwrap().resumo, "o sal muda");
        assert!(!std::fs::read(&a).unwrap().windows(4).any(|j| j == b"2580"));
        std::fs::write(&a, b"estragado").unwrap();
        assert_eq!(conferir_em(&a, "2580", 1), Resposta::SemPin, "estragado não abre");
        let _ = (std::fs::remove_file(&a), std::fs::remove_file(&b));
    }

    #[test]
    fn pin_facil_nao_serve() {
        for ruim in ["", "123", "1234", "4321", "0000", "777777", "12a4", "1234567890123"] {
            assert!(defeito(ruim).is_some(), "{ruim}");
        }
        for bom in ["2580", "1123", "908070"] {
            assert_eq!(defeito(bom), None, "{bom}");
        }
    }

    #[test]
    fn a_conta_e_a_do_padrao() {
        // PBKDF2-HMAC-SHA256, "password"/"salt", 4096 voltas.
        let r = conta("password", b"salt", 4096).unwrap();
        assert_eq!(r.iter().map(|b| format!("{b:02x}")).collect::<String>(), "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a");
    }
}
