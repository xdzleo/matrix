//! Lê o nome dos aparelhos USB que ainda não estão guardados. Ver `src/aparelhos.rs`.
use crate::aparelhos::{self, Nomes};
use std::{ffi::c_void, ptr::{null, null_mut}};
use windows_sys::Win32::{Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*}, Foundation::*, Storage::FileSystem::*};

pub fn caminhos() -> Vec<Vec<u16>> {
    unsafe {
        let mut g = std::mem::zeroed();
        HidD_GetHidGuid(&mut g);
        let s = SetupDiGetClassDevsW(&g, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if s == -1 { return Vec::new(); }
        let (mut i, mut v): (SP_DEVICE_INTERFACE_DATA, _) = (std::mem::zeroed(), Vec::new());
        i.cbSize = std::mem::size_of_val(&i) as u32;
        while SetupDiEnumDeviceInterfaces(s, null(), &g, v.len() as u32, &mut i) != 0 && v.len() < 512 {
            let mut b = [0u32; 512];
            b[0] = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            let ok = SetupDiGetDeviceInterfaceDetailW(s, &i, b.as_mut_ptr().cast(), 2048, null_mut(), null_mut()) != 0;
            let t = std::slice::from_raw_parts((b.as_ptr() as *const u16).add(2), 1022);
            v.push(if ok { t.iter().copied().take_while(|c| *c != 0).chain([0]).collect() } else { vec![0] });
        }
        SetupDiDestroyDeviceInfoList(s);
        v
    }
}
unsafe fn nome(h: HANDLE, f: unsafe extern "system" fn(HANDLE, *mut c_void, u32) -> bool) -> Option<String> {
    let mut b = [0u16; 127];
    f(h, b.as_mut_ptr().cast(), 254).then(|| String::from_utf16(&b[..b.iter().position(|c| *c == 0).unwrap_or(126)]).ok())?
}
/// Só os novos são perguntados; os que saíram do PC saem da lista.
pub fn atualizar() {
    let velho = aparelhos::ler();
    let (mut novo, mut mudou) = (std::collections::HashMap::<String, Nomes>::new(), false);
    for c in caminhos() {
        unsafe {
            // Sem pedir leitura nem escrita: não incomoda quem está usando o aparelho.
            let mut h = CreateFileW(c.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
            if h == INVALID_HANDLE_VALUE { continue; }
            if let Some(k) = aparelhos::chave(h) {
                // Um aparelho sem fio que dormiu pode prender a resposta por muitos segundos: os outros não esperam por ele, e
                // o que não respondeu fica de fora, para ser perguntado de novo na próxima.
                let n = velho.get(&k).cloned().or_else(|| {
                    let (diz, ouve) = std::sync::mpsc::channel();
                    let dele = h as usize;
                    std::thread::spawn(move || { let h = dele as HANDLE; let _ = diz.send([nome(h, HidD_GetProductString), nome(h, HidD_GetManufacturerString)]); CloseHandle(h); });
                    let n = ouve.recv_timeout(std::time::Duration::from_millis(250)).ok().filter(|n| n[0].is_some());
                    mudou |= n.is_some();
                    h = INVALID_HANDLE_VALUE;
                    n
                });
                if let Some(n) = n { novo.insert(k, n); }
            }
            if h != INVALID_HANDLE_VALUE { CloseHandle(h); }
        }
    }
    if mudou || novo.len() != velho.len() { aparelhos::guardar(&novo); }
}
