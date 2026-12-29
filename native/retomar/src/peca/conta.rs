//! SÓ PARA MEDIR (`--features conta`; o Matrix nunca compila assim): quanto o jogo e o driver gastam em cada pergunta sobre
//! aparelhos, até o primeiro quadro.
use crate::diz;
use std::{cell::Cell, ffi::c_void, ptr::null_mut, sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering::*}};
use windows_sys::Win32::System::Performance::*;
pub const QUAIS: [(&str, &std::ffi::CStr); 16] = [
    ("setupapi.dll", c"SetupDiGetClassDevsExW"), ("setupapi.dll", c"SetupDiEnumDeviceInfo"), ("setupapi.dll", c"SetupDiEnumDeviceInterfaces"), ("setupapi.dll", c"SetupDiGetDeviceInterfaceDetailW"),
    ("setupapi.dll", c"SetupDiGetDeviceRegistryPropertyW"), ("setupapi.dll", c"SetupDiGetDeviceInstanceIdW"), ("setupapi.dll", c"SetupDiOpenDevRegKey"), ("setupapi.dll", c"SetupDiGetDevicePropertyW"),
    ("setupapi.dll", c"SetupDiDestroyDeviceInfoList"), ("setupapi.dll", c"SetupDiGetClassDevsW"), ("cfgmgr32.dll", c"CM_Get_DevNode_Registry_PropertyW"), ("cfgmgr32.dll", c"CM_Get_Device_Interface_ListW"),
    ("cfgmgr32.dll", c"CM_Get_Device_ID_ListW"), ("combase.dll", c"CoSetProxyBlanket"), ("hid.dll", c"HidD_GetPreparsedData"), ("cfgmgr32.dll", c"CM_Get_DevNode_PropertyW")];
pub static ANTIGO: [AtomicPtr<c_void>; 16] = [const { AtomicPtr::new(null_mut()) }; 16];
static N: [[AtomicU64; 2]; 16] = [const { [const { AtomicU64::new(0) }; 2] }; 16];
static T: [[AtomicU64; 2]; 16] = [const { [const { AtomicU64::new(0) }; 2] }; 16];
static PROP: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
static INICIO: AtomicU64 = AtomicU64::new(0);
pub static LIGAR: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
thread_local! { static DENTRO: Cell<bool> = const { Cell::new(false) }; }
pub fn agora() -> u64 { let mut q = 0; unsafe { QueryPerformanceCounter(&mut q); } q as u64 }
pub fn comecar() { INICIO.store(agora(), SeqCst); }
unsafe extern "system" fn conta<const I: usize>(a: usize, b: usize, c: usize, d: usize, e: usize, f: usize, g: usize, h: usize, i: usize) -> usize {
    let fun: unsafe extern "system" fn(usize, usize, usize, usize, usize, usize, usize, usize, usize) -> usize = std::mem::transmute(ANTIGO[I].load(Relaxed));
    if DENTRO.replace(true) { return fun(a, b, c, d, e, f, g, h, i); }
    if I == 4 { PROP[c.min(63)].fetch_add(1, Relaxed); }
    let t = agora();
    let r = fun(a, b, c, d, e, f, g, h, i);
    let erro = windows_sys::Win32::Foundation::GetLastError();
    // Antes ou depois de 130 ms da peça: o driver, e a busca de controles do jogo.
    let k = usize::from((t - INICIO.load(Relaxed)) > 1_300_000);
    N[I][k].fetch_add(1, Relaxed); T[I][k].fetch_add(agora() - t, Relaxed);
    DENTRO.set(false);
    windows_sys::Win32::Foundation::SetLastError(erro);
    r
}
pub const MEUS: [*const c_void; 16] = { let _z = 0; [conta::<0> as _, conta::<1> as _, conta::<2> as _, conta::<3> as _, conta::<4> as _, conta::<5> as _, conta::<6> as _, conta::<7> as _, conta::<8> as _, conta::<9> as _, conta::<10> as _, conta::<11> as _, conta::<12> as _, conta::<13> as _, conta::<14> as _, conta::<15> as _] };
pub fn dizer() {
    static JA: AtomicBool = AtomicBool::new(false);
    if (agora() - INICIO.load(Relaxed)) < 4_500_000 || JA.swap(true, SeqCst) { return; }
    let ms = |a: &AtomicU64| a.load(Relaxed) as f64 / 1e4;
    for i in 0..16 { if N[i][0].load(Relaxed) + N[i][1].load(Relaxed) != 0 { diz!("CONTA {:?}: driver {} em {:.1} ms; jogo {} em {:.1} ms", QUAIS[i].1, N[i][0].load(Relaxed), ms(&T[i][0]), N[i][1].load(Relaxed), ms(&T[i][1])); } }
    diz!("CONTA ConnectServer: {:.1} ms; CoCreateInstance dele: {:.1} ms", ms(&LIGAR[0]), ms(&LIGAR[1]));
    for (i, p) in PROP.iter().enumerate() { if p.load(Relaxed) != 0 { diz!("CONTA propriedade {i:#x}: {}", p.load(Relaxed)); } }
}
