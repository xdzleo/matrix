//! O que as provas dos vidros soltos (`troca_vidro`, `copiados` e `executar`) têm em comum.
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;

pub fn bombear(ms: u64) {
    let ate = Instant::now() + Duration::from_millis(ms);
    loop {
        let mut m = MSG::default();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        if Instant::now() >= ate {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub fn bombear_ate(o_que: &str, f: impl Fn() -> bool) {
    let ate = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < ate, "não aconteceu: {o_que}");
        bombear(0);
        std::thread::yield_now();
    }
}

pub fn medida(nome: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    eprintln!("{nome}: mediana {:.2} ms, pior {:.2} ({} vezes)", v[v.len() / 2], v[v.len() - 1], v.len());
}

/// A memória só deste processo, em MB.
pub fn memoria() -> f64 {
    use windows::Win32::System::ProcessStatus::*;
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe { GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), &mut c as *mut _ as *mut _, std::mem::size_of_val(&c) as u32).unwrap() };
    c.PrivateUsage as f64 / 1048576.
}

/// Milissegundos de processador por segundo, com as mensagens correndo.
pub fn parado(ms: u64) -> f64 {
    let (g, t) = (gasto(), Instant::now());
    let ate = t + Duration::from_millis(ms);
    // Espera como o laço de verdade: sem acordar à toa.
    while let Some(falta) = ate.checked_duration_since(Instant::now()).filter(|f| !f.is_zero()) {
        unsafe { MsgWaitForMultipleObjects(None, false, falta.as_millis() as u32 + 1, QS_ALLINPUT) };
        bombear(0);
    }
    (gasto() - g) / t.elapsed().as_secs_f64()
}

/// Tira as fotos pedidas por `MATRIX_FOTOS`.
pub fn fotografar(raiz: &ContainerVisual, tamanho: (i32, i32), nome: &str) {
    if let Some(p) = std::env::var_os("MATRIX_FOTOS").map(std::path::PathBuf::from) {
        match unsafe { foto(raiz, tamanho, &p.join(nome)) } {
            Ok(()) => eprintln!("foto {nome}"),
            Err(e) => eprintln!("SEM FOTO {nome}: {e}"),
        }
    }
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
pub unsafe fn foto(raiz: &ContainerVisual, (w, h): (i32, i32), arquivo: &std::path::Path) -> Result<()> {
    use windows::Graphics::Capture::*;
    use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::*;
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
