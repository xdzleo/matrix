//! A FOTO DO RECORTE: tira a de cada monitor, guarda na própria placa de vídeo, e só traz para a memória o
//! pedaço escolhido. Ver `recorte`.
//!
//! QUEM TIRA É O WINDOWS (Desktop Duplication), que já tem a tela montada: a foto é uma cópia de textura.
//! Num monitor em pé, ou com um jogo noutra resolução, a duplicação vem deitada ou de outro tamanho; aí, e se
//! ela for recusada, quem tira é o Windows.Graphics.Capture. A janela protegida (filme, senha) sai preta nos
//! dois, e assim fica.
//!
//! EM HDR a foto vem em ponto flutuante, e a mesma textura volta para a tela sem perder nada. Para a área de
//! transferência, que é de 8 bits, o que está até o branco do Windows sai com o valor exato que o programa
//! pintou. Só quando há luz acima dele (um jogo em HDR, um vídeo) as partes claras são comprimidas.
use windows::core::{w, Error, Interface, Result};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{Common::*, *};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, STREAM_SEEK_SET};
use windows::Win32::System::WinRT::{Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop};

pub struct Placa {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
}

pub struct Foto {
    pub placa: std::rc::Rc<Placa>,
    pub monitor: HMONITOR,
    /// O monitor na área de trabalho inteira, em pontos.
    pub tela: RECT,
    pub textura: ID3D11Texture2D,
    pub formato: DXGI_FORMAT,
    /// Por quanto multiplicar para o branco do Windows dar 1; 0 fora do HDR (ver `jogo_atras`).
    pub branco: f32,
}

/// Uma imagem pronta, BGRA de 8 bits e sem transparência.
pub struct Imagem {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// Os monitores e as placas deles, à espera da foto (ver `recorte::aquecer`).
pub struct Pronto(Vec<(std::rc::Rc<Placa>, IDXGIOutput, DXGI_OUTPUT_DESC1)>);

pub unsafe fn preparar() -> Result<Pronto> {
    // A duplicação que diz os formatos só atende a quem entende o DPI de cada monitor; aos outros, "não há".
    use windows::Win32::UI::HiDpi::*;
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    // Uma fábrica nova a cada vez: a antiga não vê o monitor nem o HDR ligados depois dela.
    let fabrica: IDXGIFactory1 = CreateDXGIFactory1()?;
    let mut saidas = Vec::new();
    let mut a = 0;
    while let Ok(adaptador) = fabrica.EnumAdapters1(a) {
        a += 1;
        let (mut placa, mut s) = (None, 0);
        while let Ok(saida) = adaptador.EnumOutputs(s) {
            s += 1;
            let r = saida.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()).and_then(|d| {
                if !d.AttachedToDesktop.as_bool() {
                    return Ok(());
                }
                if placa.is_none() {
                    placa = Some(std::rc::Rc::new(Placa::nova(&adaptador)?));
                }
                saidas.push((placa.clone().ok_or(E_FAIL)?, saida, d));
                Ok(())
            });
            if let Err(e) = r {
                eprintln!("recorte: um monitor sem placa: {e}");
            }
        }
    }
    Ok(Pronto(saidas))
}

/// A foto de todos os monitores, na hora. Um que não deixa se fotografar fica de fora, sem levar os outros.
pub unsafe fn fotografar(p: &Pronto) -> Result<Vec<Foto>> {
    let (mut fotos, mut erro) = (Vec::new(), Error::from(DXGI_ERROR_NOT_FOUND));
    for (placa, saida, d) in &p.0 {
        match placa.clone().monitor(saida, d) {
            Ok(f) => fotos.push(f),
            Err(e) => {
                eprintln!("recorte: um monitor sem foto: {e}");
                erro = e;
            }
        }
    }
    if fotos.is_empty() { Err(erro) } else { Ok(fotos) }
}

impl Placa {
    pub unsafe fn nova(adaptador: &IDXGIAdapter1) -> Result<Self> {
        let (mut dev, mut ctx) = (None, None);
        D3D11CreateDevice(adaptador, D3D_DRIVER_TYPE_UNKNOWN, None, D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
        let ctx: ID3D11DeviceContext = ctx.ok_or(E_FAIL)?;
        ctx.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        Ok(Self { dev: dev.ok_or(E_FAIL)?, ctx })
    }

    unsafe fn monitor(self: std::rc::Rc<Self>, saida: &IDXGIOutput, d: &DXGI_OUTPUT_DESC1) -> Result<Foto> {
        let hdr = d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
        let r = d.DesktopCoordinates;
        let em_pe = !matches!(d.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED);
        let textura = (if em_pe { Err(E_NOTIMPL.into()) } else { self.duplicar(saida, hdr, r) }).or_else(|e: Error| {
            if !em_pe {
                eprintln!("recorte: a duplicação não veio ({e}); vai pela captura");
            }
            self.capturar(d.Monitor, hdr, r)
        })?;
        let mut t = D3D11_TEXTURE2D_DESC::default();
        textura.GetDesc(&mut t);
        Ok(Foto { placa: self, monitor: d.Monitor, tela: r, textura, formato: t.Format, branco: if hdr { crate::jogo_atras::branco_do_monitor(d.Monitor) } else { 0.0 } })
    }

    unsafe fn duplicar(&self, saida: &IDXGIOutput, hdr: bool, r: RECT) -> Result<ID3D11Texture2D> {
        // Sem dizer os formatos, a tela em HDR viria em 8 bits, com o claro estourado.
        let formatos: &[DXGI_FORMAT] = if hdr { &[DXGI_FORMAT_R16G16B16A16_FLOAT] } else { &[DXGI_FORMAT_B8G8R8A8_UNORM] };
        let dup = saida.cast::<IDXGIOutput5>()?.DuplicateOutput1(&self.dev, 0, formatos)?;
        let (mut info, mut recurso) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
        dup.AcquireNextFrame(120, &mut info, &mut recurso)?;
        let copia = recurso.ok_or(Error::from(E_FAIL)).and_then(|q| self.copiar(&q.cast()?, r));
        let _ = dup.ReleaseFrame();
        copia
    }

    unsafe fn capturar(&self, monitor: HMONITOR, hdr: bool, r: RECT) -> Result<ID3D11Texture2D> {
        let dev: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&self.dev.cast::<IDXGIDevice>()?)?.cast()?;
        let item: GraphicsCaptureItem = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(monitor)?;
        let pixel = if hdr { DirectXPixelFormat::R16G16B16A16Float } else { DirectXPixelFormat::B8G8R8A8UIntNormalized };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&dev, pixel, 1, item.Size()?)?;
        let sessao = pool.CreateCaptureSession(&item)?;
        let _ = sessao.SetIsCursorCaptureEnabled(false);
        let _ = sessao.SetIsBorderRequired(false);
        let feito = sessao.StartCapture().and_then(|_| {
            let ate = std::time::Instant::now() + std::time::Duration::from_millis(400);
            loop {
                if let Ok(q) = pool.TryGetNextFrame() {
                    let t: ID3D11Texture2D = q.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
                    let copia = self.copiar(&t, r);
                    let _ = q.Close();
                    return copia;
                }
                if std::time::Instant::now() > ate {
                    return Err(DXGI_ERROR_WAIT_TIMEOUT.into());
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });
        let _ = sessao.Close();
        let _ = pool.Close();
        feito
    }

    unsafe fn copiar(&self, t: &ID3D11Texture2D, r: RECT) -> Result<ID3D11Texture2D> {
        let mut d = D3D11_TEXTURE2D_DESC::default();
        t.GetDesc(&mut d);
        if (d.Width as i32, d.Height as i32) != (r.right - r.left, r.bottom - r.top) {
            return Err(Error::new(DXGI_ERROR_UNSUPPORTED, format!("a foto veio {}x{}", d.Width, d.Height)));
        }
        (d.MipLevels, d.ArraySize, d.Usage, d.MiscFlags, d.CPUAccessFlags, d.BindFlags) = (1, 1, D3D11_USAGE_DEFAULT, 0, 0, D3D11_BIND_SHADER_RESOURCE.0 as u32);
        let mut c = None;
        self.dev.CreateTexture2D(&d, None, Some(&mut c))?;
        let c = c.ok_or(E_FAIL)?;
        self.ctx.CopyResource(&c, t);
        Ok(c)
    }

    /// Um pedaço da textura na memória, linha por linha.
    unsafe fn ler(&self, t: &ID3D11Texture2D, r: RECT, mut linha: impl FnMut(usize, *const u8)) -> Result<()> {
        let mut d = D3D11_TEXTURE2D_DESC::default();
        t.GetDesc(&mut d);
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        (d.Width, d.Height, d.Usage, d.BindFlags, d.MiscFlags, d.CPUAccessFlags) = (w, h, D3D11_USAGE_STAGING, 0, 0, D3D11_CPU_ACCESS_READ.0 as u32);
        let mut c = None;
        self.dev.CreateTexture2D(&d, None, Some(&mut c))?;
        let c = c.ok_or(E_FAIL)?;
        self.ctx.CopySubresourceRegion(&c, 0, 0, 0, 0, t, 0, Some(&D3D11_BOX { left: r.left as u32, top: r.top as u32, front: 0, right: r.right as u32, bottom: r.bottom as u32, back: 1 }));
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        self.ctx.Map(&c, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        for y in 0..h as usize {
            linha(y, (m.pData as *const u8).add(y * m.RowPitch as usize));
        }
        self.ctx.Unmap(&c, 0);
        Ok(())
    }
}

pub fn cruza(a: RECT, b: RECT) -> Option<RECT> {
    let r = RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) };
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

/// O retângulo `r` da área de trabalho, juntando os monitores que ele pega. Fora deles, preto.
pub unsafe fn recortar(fotos: &[Foto], r: RECT) -> Result<Imagem> {
    let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
    let mut px = [0u8, 0, 0, 255].repeat(w * h);
    // Os pontos em HDR esperam: a compressão do claro é uma só para a imagem inteira.
    let mut luz: Vec<(RECT, Vec<[f32; 3]>)> = Vec::new();
    for f in fotos {
        let Some(c) = cruza(r, f.tela) else { continue };
        let local = RECT { left: c.left - f.tela.left, top: c.top - f.tela.top, right: c.right - f.tela.left, bottom: c.bottom - f.tela.top };
        let largura = (c.right - c.left) as usize;
        if f.formato == DXGI_FORMAT_R16G16B16A16_FLOAT {
            let tabela = de_meio();
            let mut v = Vec::with_capacity(largura * (c.bottom - c.top) as usize);
            f.placa.ler(&f.textura, local, |_, p| {
                v.extend(std::slice::from_raw_parts(p as *const [u16; 4], largura).iter().map(|c| [0, 1, 2].map(|k| (tabela[c[k] as usize] * f.branco).max(0.0))));
            })?;
            luz.push((c, v));
        } else {
            f.placa.ler(&f.textura, local, |y, p| {
                let d = (((c.top - r.top) as usize + y) * w + (c.left - r.left) as usize) * 4;
                let destino = &mut px[d..d + largura * 4];
                destino.copy_from_slice(std::slice::from_raw_parts(p, largura * 4));
                destino.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
            })?;
        }
    }
    if !luz.is_empty() {
        let curva = Curva::de(luz.iter().flat_map(|l| l.1.iter()));
        let tabela = para_srgb();
        for (c, v) in &luz {
            let largura = (c.right - c.left) as usize;
            for (y, linha) in v.chunks_exact(largura).enumerate() {
                let d = (((c.top - r.top) as usize + y) * w + (c.left - r.left) as usize) * 4;
                for (p, cor) in px[d..d + largura * 4].chunks_exact_mut(4).zip(linha) {
                    let [r, g, b] = curva.aplicar(*cor).map(|v| tabela[(v * 65535.0 + 0.5) as usize]);
                    p[..3].copy_from_slice(&[b, g, r]);
                }
            }
        }
    }
    Ok(Imagem { w: w as u32, h: h as u32, px })
}

/// De onde o claro começa a ser comprimido, com o branco do Windows em 1.
const JOELHO: f32 = 0.75;

/// Como a luz de uma imagem em HDR cabe em 8 bits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curva {
    /// Nada passa do branco do Windows: cada cor sai como o programa a pintou.
    Exata,
    /// Até o joelho, exata; dali até o ponto mais claro da imagem, comprimida sem mudar o tom.
    Comprime(f32),
}

impl Curva {
    pub fn de<'a>(cores: impl Iterator<Item = &'a [f32; 3]>) -> Self {
        let (mut n, mut acima, mut pico) = (0usize, 0usize, 1.0f32);
        for c in cores {
            let m = c[0].max(c[1]).max(c[2]);
            n += 1;
            // A folga é o arredondamento do Windows ao somar as janelas em ponto flutuante.
            if m > 1.02 {
                acima += 1;
                pico = pico.max(m);
            }
        }
        // Um brilho perdido num canto não vale escurecer o branco da imagem toda.
        if acima * 1000 > n { Self::Comprime(pico.min(125.0)) } else { Self::Exata }
    }

    pub fn aplicar(self, c: [f32; 3]) -> [f32; 3] {
        let m = c[0].max(c[1]).max(c[2]);
        match self {
            Self::Comprime(pico) if m > JOELHO => {
                let (t, fim) = ((m.min(pico) - JOELHO) / (1.0 - JOELHO), (pico - JOELHO) / (1.0 - JOELHO));
                let novo = JOELHO + (1.0 - JOELHO) * t * (1.0 + t / (fim * fim)) / (1.0 + t);
                c.map(|v| (v * novo / m).clamp(0.0, 1.0))
            }
            _ => c.map(|v| v.clamp(0.0, 1.0)),
        }
    }
}

/// O valor de cada meio-flutuante. O que não é número vira zero.
fn de_meio() -> Vec<f32> {
    (0..=u16::MAX).map(|b| {
        let (e, f) = ((b >> 10 & 31) as i32, (b & 1023) as f32);
        let v = match e { 0 => f / 1024.0 * 2f32.powi(-14), 31 => if f == 0.0 { 65504.0 } else { 0.0 }, _ => (1.0 + f / 1024.0) * 2f32.powi(e - 15) };
        if b >> 15 != 0 { -v } else { v }
    }).collect()
}

/// De luz linear (0 a 65535) para o byte do sRGB.
fn para_srgb() -> Vec<u8> {
    (0..=65535u32).map(|v| {
        let v = v as f32 / 65535.0;
        ((if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
    }).collect()
}

/// A imagem em PNG, na memória.
pub unsafe fn png(i: &Imagem) -> Result<Vec<u8>> {
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let fluxo = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
    let e = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    e.Initialize(&fluxo, WICBitmapEncoderNoCache)?;
    let (mut quadro, mut opcoes) = (None, None);
    e.CreateNewFrame(&mut quadro, &mut opcoes)?;
    let quadro = quadro.ok_or(E_FAIL)?;
    quadro.Initialize(opcoes.as_ref())?;
    quadro.SetSize(i.w, i.h)?;
    let mut formato = GUID_WICPixelFormat24bppBGR;
    quadro.SetPixelFormat(&mut formato)?;
    let fonte = wic.CreateBitmapFromMemory(i.w, i.h, &GUID_WICPixelFormat32bppBGR, i.w * 4, &i.px)?;
    quadro.WriteSource(&fonte, std::ptr::null())?;
    quadro.Commit()?;
    e.Commit()?;
    let mut s = Default::default();
    fluxo.Stat(&mut s, windows::Win32::System::Com::STATFLAG_NONAME)?;
    let mut v = vec![0u8; s.cbSize as usize];
    fluxo.Seek(0, STREAM_SEEK_SET, None)?;
    let mut lidos = 0;
    fluxo.Read(v.as_mut_ptr().cast(), v.len() as u32, Some(&mut lidos)).ok()?;
    v.truncate(lidos as usize);
    Ok(v)
}

/// Põe a imagem na área de transferência: o PNG, que os navegadores e o Discord preferem, e o bitmap, que todo
/// programa entende.
pub unsafe fn para_a_area(janela: HWND, i: &Imagem, png: &[u8]) -> Result<()> {
    use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    let cab = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: i.w as i32, biHeight: i.h as i32, biPlanes: 1, biBitCount: 32, biSizeImage: i.w * i.h * 4, ..Default::default() };
    let linha = i.w as usize * 4;
    crate::arquivos_acoes::por_imagem(janela, RegisterClipboardFormatW(w!("PNG")), png, size_of_val(&cab) + i.px.len(), |d| {
        let (c, d) = d.split_at_mut(size_of_val(&cab));
        c.copy_from_slice(std::slice::from_raw_parts(&cab as *const _ as *const u8, c.len()));
        // De baixo para cima: há programa antigo que ignora a altura negativa.
        for (de, para) in i.px.chunks_exact(linha).rev().zip(d.chunks_exact_mut(linha)) {
            para.copy_from_slice(de);
        }
    })
}
