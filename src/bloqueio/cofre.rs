//! O que a entrada do Matrix no login do Windows guarda no PC: de quem é, e a senha dessa conta.
//!
//! A SENHA fica num segredo do próprio Windows (LSA), que só o sistema e um administrador leem: o
//! mesmo lugar da entrada automática do Windows. O resto fica numa pasta que só eles escrevem.
//!
//! Usado pela DLL (`native/entrada`), que roda como sistema, e por `entrada`, que a instala.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use windows::core::{w, Result, PCWSTR, PWSTR};
use windows::Win32::Security::Authentication::Identity::*;
use zeroize::Zeroizing;

/// O nome da DLL no registro do Windows. Nunca muda: é por ele que ela sai.
pub const CLSID: windows::core::GUID = windows::core::GUID::from_u128(0x6d617472_6978_4b1e_9d2a_e27a0b10c0e1);

/// A conta que entra pelo Matrix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dono {
    pub usuario: String,
    pub dominio: String,
    pub sid: String,
    /// Entrar sem PIN: qualquer tecla. Quem escolhe é um administrador, ao instalar.
    #[serde(default)]
    pub livre: bool,
}

pub fn pasta() -> PathBuf {
    std::env::var_os("ProgramData").map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from).join("MatrixEntrada")
}

pub fn arquivo_do_dono() -> PathBuf {
    pasta().join("dono.json")
}
/// Os `Ajustes` da tela, copiados: na entrada ainda não há a pasta da pessoa.
pub fn arquivo_dos_ajustes() -> PathBuf {
    pasta().join("ajustes.json")
}
pub fn arquivo_do_pin() -> PathBuf {
    pasta().join("pin.json")
}
/// Quantas vezes seguidas a tela caiu antes de alguém entrar.
pub fn arquivo_das_quedas() -> PathBuf {
    pasta().join("quedas.txt")
}

pub fn dono() -> Option<Dono> {
    serde_json::from_slice(&std::fs::read(arquivo_do_dono()).ok()?).ok()
}

/// `L$`: só se lê neste PC, nunca pela rede.
const SEGREDO: PCWSTR = w!("L$MatrixEntrada");

fn texto(b: &mut [u16]) -> LSA_UNICODE_STRING {
    let n = std::mem::size_of_val(b) as u16;
    LSA_UNICODE_STRING { Length: n, MaximumLength: n, Buffer: PWSTR(b.as_mut_ptr()) }
}

fn com_a_lsa<T>(acesso: i32, f: impl FnOnce(LSA_HANDLE, &LSA_UNICODE_STRING) -> Result<T>) -> Result<T> {
    unsafe {
        let mut h = LSA_HANDLE::default();
        LsaOpenPolicy(None, &LSA_OBJECT_ATTRIBUTES::default(), acesso as u32, &mut h).ok()?;
        let mut nome = SEGREDO.as_wide().to_vec();
        let r = f(h, &texto(&mut nome));
        let _ = LsaClose(h);
        r
    }
}

/// Guarda a senha; `None` a apaga.
pub fn guardar(senha: Option<&str>) -> Result<()> {
    com_a_lsa(POLICY_CREATE_SECRET, |h, nome| unsafe {
        let mut b = Zeroizing::new(senha.unwrap_or_default().encode_utf16().collect::<Vec<u16>>());
        LsaStorePrivateData(h, nome, senha.map(|_| texto(&mut b)).as_ref().map(|t| t as *const _)).ok()
    })
}

/// A senha guardada. `None`: não há, ou quem pede não pode ler.
#[allow(unexpected_cfgs)]
pub fn senha() -> Option<Zeroizing<String>> {
    // Só na bancada de testes, que não toca nos segredos do Windows.
    #[cfg(feature = "bancada_da_entrada")]
    return std::fs::read_to_string(pasta().join("senha-de-teste.txt")).ok().map(Zeroizing::new);
    #[cfg(not(feature = "bancada_da_entrada"))]
    com_a_lsa(POLICY_GET_PRIVATE_INFORMATION, |h, nome| unsafe {
        let mut p: *mut LSA_UNICODE_STRING = std::ptr::null_mut();
        LsaRetrievePrivateData(h, nome, &mut p).ok()?;
        let t = &*p;
        let b = if t.Buffer.is_null() { &mut [][..] } else { std::slice::from_raw_parts_mut(t.Buffer.0, t.Length as usize / 2) };
        let s = Zeroizing::new(String::from_utf16_lossy(b));
        b.fill(0);
        let _ = LsaFreeMemory(Some(p as _));
        Ok(s)
    })
    .ok()
}
