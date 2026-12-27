//! O papel de parede da tela de bloqueio: qual é, no tamanho da tela, e a versão borrada que fica
//! atrás dos vidros. O borrado é calculado uma vez, pequeno, e o compositor o estica.
use crate::smooth::pincel::Bitmap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::{GENERIC_READ, RECT};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

pub enum Papel {
    Arquivo(PathBuf),
    Cor([u8; 3]),
}

const SEM_PAPEL: Papel = Papel::Cor([20, 22, 30]);

// Adaptado do Smooth, de fursonek (https://github.com/fursonek/smooth): `crates/platform/src/wallpaper.rs`
// Copyright (c) 2026 Smooth contributors. Licença: GPL-3.0-only
/// O papel de parede que está num ponto da área de trabalho.
pub fn atual(x: i32, y: i32) -> Papel {
    let texto = |p: PWSTR| unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    };
    let ler = || -> Result<Papel> {
        unsafe {
            let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            let mut arquivo = String::new();
            for i in 0..d.GetMonitorDevicePathCount()? {
                let m = d.GetMonitorDevicePathAt(i)?;
                let r: RECT = d.GetMonitorRECT(PCWSTR(m.0)).unwrap_or_default();
                let aqui = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                if aqui {
                    arquivo = d.GetWallpaper(PCWSTR(m.0)).map(texto).unwrap_or_default();
                }
                CoTaskMemFree(Some(m.0 as _));
                if aqui {
                    break;
                }
            }
            if arquivo.is_empty() {
                arquivo = d.GetWallpaper(PCWSTR::null()).map(texto).unwrap_or_default();
            }
            if Path::new(&arquivo).is_file() {
                return Ok(Papel::Arquivo(arquivo.into()));
            }
            // Os papéis animados deixam aqui a cópia de um quadro, e o próprio Windows também.
            let copia = std::env::var_os("APPDATA").map(|a| Path::new(&a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper"));
            if let Some(c) = copia.filter(|c| !arquivo.is_empty() && c.is_file()) {
                return Ok(Papel::Arquivo(c));
            }
            let c = d.GetBackgroundColor()?.0;
            Ok(Papel::Cor([c as u8, (c >> 8) as u8, (c >> 16) as u8]))
        }
    };
    ler().unwrap_or(SEM_PAPEL)
}

fn fabrica() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// A imagem enchendo `w`×`h`, cortada no meio, como o Windows faz com o papel de parede.
fn encher(f: &IWICImagingFactory, d: &IWICBitmapDecoder, w: u32, h: u32) -> Result<Rc<Bitmap>> {
    unsafe {
        let q = d.GetFrame(0)?;
        let (mut iw, mut ih) = (0, 0);
        q.GetSize(&mut iw, &mut ih)?;
        let (sw, sh) = corte(iw, ih, w, h);
        let c = f.CreateBitmapClipper()?;
        c.Initialize(&q, &WICRect { X: ((iw - sw) / 2) as i32, Y: ((ih - sh) / 2) as i32, Width: sw as i32, Height: sh as i32 })?;
        let e = f.CreateBitmapScaler()?;
        e.Initialize(&c, w, h, WICBitmapInterpolationModeFant)?;
        let v = f.CreateFormatConverter()?;
        v.Initialize(&e, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        v.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        Ok(Bitmap::new(w, h, px))
    }
}

/// O pedaço de uma imagem com a forma de `w`×`h`.
fn corte(iw: u32, ih: u32, w: u32, h: u32) -> (u32, u32) {
    if iw as u64 * h as u64 > ih as u64 * w as u64 {
        (((ih as u64 * w as u64 / h as u64) as u32).clamp(1, iw), ih)
    } else {
        (iw, ((iw as u64 * h as u64 / w as u64) as u32).clamp(1, ih))
    }
}

pub fn pontos(p: &Papel, w: u32, h: u32) -> Rc<Bitmap> {
    let liso = |[r, g, b]: [u8; 3]| Bitmap::new(w, h, [b, g, r, 255].repeat((w * h) as usize));
    match p {
        Papel::Cor(c) => liso(*c),
        Papel::Arquivo(a) => fabrica()
            .and_then(|f| {
                let d = unsafe { f.CreateDecoderFromFilename(&HSTRING::from(a.as_path()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)? };
                encher(&f, &d, w, h)
            })
            .unwrap_or_else(|_| pontos(&SEM_PAPEL, w, h)),
    }
}

/// Uma imagem que já está na memória (a capa da música).
pub fn de_bytes(b: &[u8], lado: u32) -> Option<Rc<Bitmap>> {
    let f = fabrica().ok()?;
    unsafe {
        let s = f.CreateStream().ok()?;
        s.InitializeFromMemory(b).ok()?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnLoad).ok()?;
        encher(&f, &d, lado, lado).ok()
    }
}

/// Quantas vezes menor é a versão borrada.
const MENOR: usize = 8;

/// A mesma imagem, pequena e borrada. `raio` em pontos da grande.
pub fn borrar(b: &Bitmap, raio: f32) -> Rc<Bitmap> {
    let (w, h) = ((b.w as usize).div_ceil(MENOR), (b.h as usize).div_ceil(MENOR));
    let mut px = vec![0u8; w * h * 4];
    for (n, p) in px.chunks_exact_mut(4).enumerate() {
        let (x0, y0) = (n % w * MENOR, n / w * MENOR);
        let (x1, y1) = ((x0 + MENOR).min(b.w as usize), (y0 + MENOR).min(b.h as usize));
        let mut soma = [0u32; 4];
        for y in y0..y1 {
            for q in b.bgra[(y * b.w as usize + x0) * 4..(y * b.w as usize + x1) * 4].chunks_exact(4) {
                soma.iter_mut().zip(q).for_each(|(s, c)| *s += *c as u32);
            }
        }
        let quantos = ((x1 - x0) * (y1 - y0)) as u32;
        p.iter_mut().zip(soma).for_each(|(c, s)| *c = (s / quantos) as u8);
    }
    // Três caixas em cada direção já são quase uma gaussiana.
    let r = ((raio / MENOR as f32) as usize).max(1);
    let mut de = px;
    let mut para = vec![0u8; de.len()];
    for _ in 0..3 {
        caixa(&de, &mut para, (h, w), (w * 4, 4), r);
        caixa(&para, &mut de, (w, h), (4, w * 4), r);
    }
    Bitmap::new(w as u32, h as u32, de)
}

/// A média de `2r + 1` pontos ao longo de cada linha. Fora da imagem vale o ponto da beirada.
fn caixa(de: &[u8], para: &mut [u8], (linhas, n): (usize, usize), (pula, passo): (usize, usize), r: usize) {
    let cheio = (2 * r + 1) as u32;
    for l in 0..linhas {
        for c in 0..4 {
            let v = |i: isize| de[l * pula + i.clamp(0, n as isize - 1) as usize * passo + c] as u32;
            let mut soma: u32 = (-(r as isize)..=r as isize).map(v).sum();
            for i in 0..n {
                para[l * pula + i * passo + c] = ((soma + cheio / 2) / cheio) as u8;
                soma = soma + v(i as isize + r as isize + 1) - v(i as isize - r as isize);
            }
        }
    }
}

/// O quanto a imagem é clara, de 0 a 1.
pub fn luz(b: &Bitmap) -> f32 {
    let n = (b.w * b.h) as f32;
    b.bgra.chunks_exact(4).map(|p| 0.0722 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.2126 * p[2] as f32).sum::<f32>() / n / 255.
}

/// A sombra de um texto: o alfa dele espalhado, em preto (ou branco), com `folga` de cada lado.
pub fn sombra(b: &Bitmap, folga: usize, forca: f32, branca: bool) -> Rc<Bitmap> {
    let (w, h) = (b.w as usize + folga * 2, b.h as usize + folga * 2);
    let mut a = vec![0u8; w * h * 4];
    for y in 0..b.h as usize {
        for x in 0..b.w as usize {
            let v = b.bgra[(y * b.w as usize + x) * 4 + 3];
            a[((y + folga) * w + x + folga) * 4 + 3] = v;
        }
    }
    let mut t = vec![0u8; a.len()];
    let r = (folga / 3).max(1);
    for _ in 0..2 {
        caixa(&a, &mut t, (h, w), (w * 4, 4), r);
        caixa(&t, &mut a, (w, h), (4, w * 4), r);
    }
    for p in a.chunks_exact_mut(4) {
        let v = (p[3] as f32 * forca).min(255.) as u8;
        let cor = if branca { v } else { 0 };
        p.copy_from_slice(&[cor, cor, cor, v]);
    }
    Bitmap::new(w as u32, h as u32, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_corte_enche_a_tela_sem_esticar() {
        assert_eq!(corte(3840, 2160, 1920, 1080), (3840, 2160));
        assert_eq!(corte(4000, 1000, 1920, 1080), (1777, 1000), "larga demais: corta dos lados");
        assert_eq!(corte(1000, 4000, 1920, 1080), (1000, 562), "alta demais: corta em cima e embaixo");
        assert_eq!(corte(1, 1, 3840, 100), (1, 1));
    }

    #[test]
    fn borrar_nao_muda_uma_cor_lisa_nem_a_luz() {
        let b = pontos(&Papel::Cor([200, 100, 50]), 130, 70);
        let q = borrar(&b, 60.);
        assert_eq!((q.w, q.h), (17, 9));
        assert!(q.bgra.chunks_exact(4).all(|p| p == [50, 100, 200, 255]), "nem escurece na beirada");
        assert!((luz(&b) - luz(&q)).abs() < 1e-3);
    }

    #[test]
    fn a_sombra_e_so_alfa_e_maior_que_o_texto() {
        let b = Bitmap::new(4, 4, [255; 64].to_vec());
        let s = sombra(&b, 6, 1., false);
        assert_eq!((s.w, s.h), (16, 16));
        assert!(s.bgra.chunks_exact(4).all(|p| p[..3] == [0; 3]) && s.bgra.chunks_exact(4).any(|p| p[3] > 0));
    }
}
