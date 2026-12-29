//! A MESMA PERGUNTA, MILHARES DE VEZES. Procurando controles, o DirectInput, o driver da placa e o jogo perguntam ao Windows
//! os dados fixos de cada aparelho: no Attack on Titan 2, 2.970 vezes para 249 aparelhos, 50 ms antes do primeiro quadro.
//! A primeira resposta de cada um vale pelos segundos da abertura; depois disso, cada pergunta volta a ir ao Windows.
//!
//! SÓ O QUE NÃO MUDA com o aparelho ligado (os códigos, a descrição, a classe). Estado, energia e nome dado pela pessoa, não.
use std::{collections::HashMap, ffi::c_void, ptr::null_mut, sync::{atomic::{AtomicPtr, AtomicU64, Ordering::*}, RwLock}};
use windows_sys::Win32::{Devices::DeviceAndDriverInstallation::SP_DEVINFO_DATA, Foundation::*, System::SystemInformation::GetTickCount64};

pub static PELO_SETUP: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
pub static PELO_CM: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
/// Quanto dura, em ms, desde que a peça entrou.
const VALE: u64 = 8_000;
static DESDE: AtomicU64 = AtomicU64::new(0);
pub fn comecar() { DESDE.store(unsafe { GetTickCount64() }, SeqCst); }
fn vale() -> bool { let d = DESDE.load(Relaxed); d != 0 && unsafe { GetTickCount64() } - d < VALE }
/// Descrição, códigos, códigos compatíveis, serviço, classe e o GUID dela, no número do `SetupDi`.
fn fixa(p: u32) -> bool { matches!(p, 0 | 1 | 2 | 4 | 7 | 8) }

/// `erro` zero: há dados. Senão, o que o Windows respondeu.
struct Dita { tipo: u32, dados: Box<[u8]>, erro: u32 }
/// (de quem é a pergunta, aparelho, propriedade)
type Ditas = RwLock<Option<HashMap<(u8, u32, u32), Dita>>>;
static DITAS: Ditas = RwLock::new(None);
fn achar<T>(k: (u8, u32, u32), f: impl FnOnce(&Dita) -> T) -> Option<T> { DITAS.read().ok()?.as_ref()?.get(&k).map(f) }
fn anotar(k: (u8, u32, u32), d: Dita) { if let Ok(mut m) = DITAS.write() { m.get_or_insert_with(HashMap::new).insert(k, d); } }

type Setup = unsafe extern "system" fn(isize, *const SP_DEVINFO_DATA, u32, *mut u32, *mut u8, u32, *mut u32) -> i32;
pub unsafe extern "system" fn pelo_setup(lista: isize, quem: *const SP_DEVINFO_DATA, prop: u32, tipo: *mut u32, onde: *mut u8, tam: u32, quer: *mut u32) -> i32 {
    let real: Setup = std::mem::transmute(PELO_SETUP.load(Relaxed));
    let fim = GetLastError();
    if !fixa(prop) || quem.is_null() || (*quem).DevInst == 0 || !vale() { return real(lista, quem, prop, tipo, onde, tam, quer); }
    let k = (0, (*quem).DevInst, prop);
    let dita = achar(k, |d| {
        if d.erro != 0 { return Err(d.erro); }
        if !tipo.is_null() { *tipo = d.tipo; }
        if !quer.is_null() { *quer = d.dados.len() as u32; }
        if onde.is_null() || (tam as usize) < d.dados.len() { return Err(ERROR_INSUFFICIENT_BUFFER); }
        std::ptr::copy_nonoverlapping(d.dados.as_ptr(), onde, d.dados.len());
        Ok(())
    });
    match dita {
        Some(Ok(())) => { SetLastError(fim); return 1; }
        Some(Err(e)) => { SetLastError(e); return 0; }
        None => {}
    }
    let r = real(lista, quem, prop, tipo, onde, tam, quer);
    let erro = GetLastError();
    // O que se guarda vem de uma pergunta nossa, com lugar de sobra: a dele pode ter vindo sem lugar ou sem pedir o tamanho.
    let (mut b, mut t, mut n) = ([0u8; 4096], 0, 0);
    if real(lista, quem, prop, &mut t, b.as_mut_ptr(), 4096, &mut n) != 0 { if n as usize <= 4096 { anotar(k, Dita { tipo: t, dados: b[..n as usize].into(), erro: 0 }); } }
    else if GetLastError() == ERROR_INVALID_DATA { anotar(k, Dita { tipo: 0, dados: Box::new([]), erro: ERROR_INVALID_DATA }); }
    SetLastError(erro);
    r
}
/// Os códigos do `CM_`: deu certo, falta lugar, e o aparelho não tem isso.
const CERTO: u32 = 0;
const FALTA_LUGAR: u32 = 0x1A;
const NAO_TEM: u32 = 0x25;
type Cm = unsafe extern "system" fn(u32, u32, *mut u32, *mut u8, *mut u32, u32) -> u32;
pub unsafe extern "system" fn pelo_cm(quem: u32, prop: u32, tipo: *mut u32, onde: *mut u8, tam: *mut u32, jeito: u32) -> u32 {
    let real: Cm = std::mem::transmute(PELO_CM.load(Relaxed));
    // Aqui os números começam em um.
    if prop == 0 || !fixa(prop - 1) || quem == 0 || jeito != 0 || tam.is_null() || !vale() { return real(quem, prop, tipo, onde, tam, jeito); }
    let k = (1, quem, prop);
    let dita = achar(k, |d| {
        if d.erro != 0 { if d.tipo != 0 { *tam = 0; } return d.erro; }
        let cabe = !onde.is_null() && *tam as usize >= d.dados.len();
        if !tipo.is_null() { *tipo = d.tipo; }
        *tam = d.dados.len() as u32;
        if !cabe { return FALTA_LUGAR; }
        std::ptr::copy_nonoverlapping(d.dados.as_ptr(), onde, d.dados.len());
        CERTO
    });
    if let Some(r) = dita { return r; }
    let r = real(quem, prop, tipo, onde, tam, jeito);
    let (mut b, mut t, mut n) = ([0u8; 4096], 0, 4096u32);
    match real(quem, prop, &mut t, b.as_mut_ptr(), &mut n, 0) {
        CERTO if n as usize <= 4096 => anotar(k, Dita { tipo: t, dados: b[..n as usize].into(), erro: 0 }),
        // Em umas propriedades o Windows zera o tamanho ao dizer que não há, em outras o deixa como veio.
        NAO_TEM => anotar(k, Dita { tipo: u32::from(n == 0), dados: Box::new([]), erro: NAO_TEM }),
        _ => {}
    }
    r
}
