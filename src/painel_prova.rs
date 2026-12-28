//! O QUE AS PROVAS DOS PAINÉIS DE VIDRO USAM: o laço de mensagens, a régua do processador e a foto tirada do
//! compositor. Só nos testes, e só na área separada (`scripts/area-separada.py`).
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;

pub fn bombear(ms: u64) {
    let ate = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < ate {
        let mut m = MSG::default();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
pub fn bombear_ate(o_que: &str, f: impl Fn() -> bool) {
    let ate = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < ate, "não aconteceu: {o_que}");
        bombear(20);
    }
}

pub fn medida(nome: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    eprintln!("{nome}: mediana {:.2} ms, pior {:.2} ({} vezes)", v[v.len() / 2], v[v.len() - 1], v.len());
}

/// Milissegundos de processador do teste até aqui, contados em ciclos: o relógio dos processos anda de 15,6 em
/// 15,6 ms, grosso demais para dizer quanto custa ficar parado.
pub fn gasto() -> f64 {
    static POR_MS: std::sync::LazyLock<f64> = std::sync::LazyLock::new(|| unsafe {
        let (c, t) = (std::arch::x86_64::_rdtsc(), Instant::now());
        std::thread::sleep(Duration::from_millis(200));
        (std::arch::x86_64::_rdtsc() - c) as f64 / (t.elapsed().as_secs_f64() * 1e3)
    });
    let por_ms = *POR_MS;
    let mut c = 0;
    unsafe { windows::Win32::System::WindowsProgramming::QueryProcessCycleTime(windows::Win32::System::Threading::GetCurrentProcess(), &mut c).unwrap() };
    c as f64 / por_ms
}

/// O vidro inteiro num arquivo, tirado do compositor: nada passa pela tela.
pub unsafe fn foto(raiz: &ContainerVisual, janela: RECT, arquivo: &std::path::Path) -> Result<()> {
    use windows::Graphics::Capture::*;
    use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat};
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::*;
    let (w, h) = (janela.right - janela.left, janela.bottom - janela.top);
    raiz.SetSize(windows::Foundation::Numerics::Vector2 { X: w as f32, Y: h as f32 })?;
    let (mut d, mut ctx) = (None, None);
    D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d), None, Some(&mut ctx))?;
    let (d, ctx): (ID3D11Device, ID3D11DeviceContext) = (d.unwrap(), ctx.unwrap());
    let dev: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&d.cast::<IDXGIDevice>()?)?.cast()?;
    let item = GraphicsCaptureItem::CreateFromVisual(raiz)?;
    let fila = Direct3D11CaptureFramePool::CreateFreeThreaded(&dev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, item.Size()?)?;
    let s = fila.CreateCaptureSession(&item)?;
    s.StartCapture()?;
    let ate = Instant::now() + Duration::from_secs(5);
    let q = loop {
        if let Ok(q) = fila.TryGetNextFrame() {
            break q;
        }
        if Instant::now() > ate {
            return Err(Error::new(E_FAIL, "o compositor não entregou a imagem"));
        }
        bombear(10);
    };
    let t: ID3D11Texture2D = q.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
    let mut e = D3D11_TEXTURE2D_DESC::default();
    t.GetDesc(&mut e);
    (e.Usage, e.BindFlags, e.CPUAccessFlags, e.MiscFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0);
    let mut c = None;
    d.CreateTexture2D(&e, None, Some(&mut c))?;
    let c = c.unwrap();
    ctx.CopyResource(&c, &t);
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    ctx.Map(&c, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
    // BMP de 32 bits, de cima para baixo.
    let mut a = Vec::from(*b"BM");
    for n in [54 + e.Width * e.Height * 4, 0, 54, 40, e.Width] {
        a.extend(n.to_le_bytes());
    }
    a.extend((-(e.Height as i32)).to_le_bytes());
    a.extend(1u16.to_le_bytes());
    a.extend(32u16.to_le_bytes());
    a.extend([0u8; 24]);
    for y in 0..e.Height as usize {
        a.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), e.Width as usize * 4));
    }
    ctx.Unmap(&c, 0);
    std::fs::write(arquivo, a).unwrap();
    let _ = s.Close();
    Ok(())
}

/// A memória só deste processo, em MB.
pub fn memoria() -> f64 {
    use windows::Win32::System::ProcessStatus::*;
    let mut m = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    unsafe { GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), &mut m as *mut _ as *mut _, m.cb).unwrap() };
    m.PrivateUsage as f64 / 1048576.
}

/// Quantas threads este processo tem.
pub fn threads() -> usize {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut t = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let (mut n, mut ha) = (0, Thread32First(s, &mut t).is_ok());
        while ha {
            n += (t.th32OwnerProcessID == std::process::id()) as usize;
            ha = Thread32Next(s, &mut t).is_ok();
        }
        let _ = CloseHandle(s);
        n
    }
}

/// Os ciclos de cada thread deste processo, com o nome dela, para saber QUEM gasta.
pub fn por_thread() -> std::collections::HashMap<u32, (String, u64)> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::Threading::*;
    let mut v = std::collections::HashMap::new();
    unsafe {
        let foto = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ha = Thread32First(foto, &mut e).is_ok();
        while ha {
            if e.th32OwnerProcessID == GetCurrentProcessId() {
                if let Ok(t) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID) {
                    let mut c = 0;
                    let _ = windows::Win32::System::WindowsProgramming::QueryThreadCycleTime(t, &mut c);
                    let nome = GetThreadDescription(t).map(|n| { let s = n.to_string().unwrap_or_default(); LocalFree(HLOCAL(n.0 as _)); s }).unwrap_or_default();
                    v.insert(e.th32ThreadID, (nome, c));
                    let _ = CloseHandle(t);
                }
            }
            ha = Thread32Next(foto, &mut e).is_ok();
        }
        let _ = CloseHandle(foto);
    }
    v
}
