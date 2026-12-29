//! A busca de controles que os jogos fazem ao abrir, antes e depois da peça: as respostas têm de ser iguais.
//! controles <matrix_retomar.dll>. Rode `matrix_retomar_host` num jogo antes, ou a lista de nomes estará vazia.
use std::{collections::BTreeSet, time::Instant};
use windows::{core::*, Win32::{Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*}, Foundation::*, Storage::FileSystem::*, System::{Com::*, LibraryLoader::*, Rpc::*, Variant::*, Wmi::*}}};
unsafe fn wmi() -> Result<(BTreeSet<String>, String, f64)> {
    let t = Instant::now();
    let l: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
    let s = l.ConnectServer(&BSTR::from("\\\\.\\root\\cimv2"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
    CoSetProxyBlanket(&s, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
    let e = s.CreateInstanceEnum(&BSTR::from("Win32_PNPEntity"), WBEM_GENERIC_FLAG_TYPE(0), None)?;
    CoSetProxyBlanket(&e, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
    let (mut v, mut ms, mut mais) = (BTreeSet::new(), 0., None);
    loop {
        let (mut o, mut n) = ([const { None }; 20], 0);
        let r = e.Next(10000, &mut o, &mut n);
        if r.is_err() || n == 0 { break; }
        for o in o.into_iter().flatten() {
            let mut x = VARIANT::default();
            o.Get(w!("DeviceID"), 0, &mut x, None, None)?;
            let id = BSTR::try_from(&x)?.to_string();
            if id.contains("IG_") && mais.is_none() { ms = t.elapsed().as_secs_f64() * 1e3; let mut y = VARIANT::default(); o.Get(w!("Name"), 0, &mut y, None, None)?; mais = Some((format!("{id} = {}", BSTR::try_from(&y)?), o)); }
            v.insert(id);
        }
    }
    let ms = ms.max(t.elapsed().as_secs_f64() * 1e3);
    Ok((v, mais.map(|m| m.0).unwrap_or_default(), ms))
}
unsafe fn hid() -> (Vec<(String, bool, String, bool, String)>, f64) {
    let t = Instant::now();
    let g = HidD_GetHidGuid();
    let s = SetupDiGetClassDevsW(Some(&g), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).unwrap();
    let (mut i, mut v) = (SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() }, Vec::new());
    while SetupDiEnumDeviceInterfaces(s, None, &g, v.len() as u32, &mut i).is_ok() {
        let mut b = [0u32; 512]; b[0] = 8;
        let _ = SetupDiGetDeviceInterfaceDetailW(s, &i, Some(b.as_mut_ptr().cast()), 2048, None, None);
        let p = PCWSTR((b.as_ptr() as *const u16).add(2));
        let mut l = (p.to_string().unwrap(), false, String::new(), false, String::new());
        if let Ok(h) = CreateFileW(p, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) {
            let le = |f: unsafe fn(HANDLE, *mut core::ffi::c_void, u32) -> BOOLEAN| { let mut b = [0u16; 127]; let ok = f(h, b.as_mut_ptr().cast(), 254).as_bool(); (ok, if ok { String::from_utf16_lossy(&b).split('\0').next().unwrap().to_string() } else { String::new() }) };
            (l.1, l.2) = le(|h, b, n| HidD_GetProductString(h, b, n)); (l.3, l.4) = le(|h, b, n| HidD_GetManufacturerString(h, b, n));
            let _ = CloseHandle(h);
        }
        v.push(l);
    }
    let _ = SetupDiDestroyDeviceInfoList(s);
    (v, t.elapsed().as_secs_f64() * 1e3)
}
fn main() -> Result<()> { unsafe {
    CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    let _ = wmi()?;
    let (w1, h1) = (wmi()?, hid());
    LoadLibraryW(&HSTRING::from(std::env::args().nth(1).unwrap()))?;
    std::thread::sleep(std::time::Duration::from_millis(700));
    let (w2, h2) = (wmi()?, hid());
    println!("lista do PC : Windows {:.1} ms, pronta {:.1} ms; {} e {} aparelhos", w1.2, w2.2, w1.0.len(), w2.0.len());
    for d in w1.0.symmetric_difference(&w2.0) { println!("  DIFERENTE {} {d}", if w1.0.contains(d) { "falta" } else { "sobra" }); }
    println!("  com IG_: {:?}\n           {:?}", w1.1, w2.1);
    println!("nomes USB   : Windows {:.1} ms, prontos {:.1} ms; {} aparelhos, {}", h1.1, h2.1, h1.0.len(), if h1.0 == h2.0 { "iguais" } else { "DIFERENTES" });
    let ig = |s: &BTreeSet<String>| s.iter().filter(|d| d.contains("IG_")).cloned().collect::<Vec<_>>();
    std::process::exit(i32::from(ig(&w1.0) != ig(&w2.0) || w1.1 != w2.1 || h1.0 != h2.0));
} }
