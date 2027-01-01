//! O PAPEL DE PAREDE DE CADA TELA, com o ajuste que a pessoa escolheu no Windows. Só lê e corta a imagem.
//!
//! A APRESENTAÇÃO DE SLIDES continua sendo do Windows: é ele que troca a imagem na hora certa, e aqui se
//! mostra a que ele pôs. Duas contas de tempo acabariam mostrando uma imagem em cada área de trabalho.
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::core::*;
use windows::Win32::Foundation::{GENERIC_READ, RECT};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

/// O que o Windows diz de uma tela.
#[derive(Clone, Debug, PartialEq)]
pub struct Papel {
    /// Em ordem: a imagem escolhida e as cópias que o Windows guarda, para quando ela não existe mais.
    pub arquivos: Vec<(PathBuf, Option<SystemTime>)>,
    pub posicao: i32,
    pub cor: [u8; 3],
    pub tela: (i32, i32, i32, i32),
    /// O retângulo de todas as telas juntas, para a imagem estendida.
    pub tudo: (i32, i32, i32, i32),
}

/// A imagem pronta: só o pedaço da tela que ela ocupa. Três bytes por ponto, e não quatro: o papel de parede
/// não tem transparência, e numa tela 4K são 8 MB a menos parados na memória.
pub struct Pintura {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

fn quatro(r: &RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

/// Os bytes de uma linha: o Windows as quer em múltiplos de quatro.
pub fn passo(w: u32) -> usize {
    (w as usize * 3 + 3) & !3
}

/// O papel de cada uma destas telas, na mesma ordem.
pub fn quais(telas: &[RECT]) -> Vec<Papel> {
    let texto = |p: PWSTR| unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    };
    let tudo = telas.iter().fold(None, |a: Option<RECT>, t| Some(a.map_or(*t, |a| RECT { left: a.left.min(t.left), top: a.top.min(t.top), right: a.right.max(t.right), bottom: a.bottom.max(t.bottom) }))).unwrap_or_default();
    let mut v: Vec<Papel> = telas.iter().map(|t| Papel { arquivos: Vec::new(), posicao: DWPOS_FILL.0, cor: [0; 3], tela: quatro(t), tudo: quatro(&tudo) }).collect();
    let mut ler = || -> Result<()> {
        unsafe {
            let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            let (posicao, cor) = (d.GetPosition()?.0, d.GetBackgroundColor()?.0);
            let temas = std::env::var_os("APPDATA").map(|a| Path::new(&a).join(r"Microsoft\Windows\Themes")).unwrap_or_default();
            for p in &mut v {
                (p.posicao, p.cor) = (posicao, [cor as u8, (cor >> 8) as u8, (cor >> 16) as u8]);
            }
            for i in 0..d.GetMonitorDevicePathCount()? {
                let m = d.GetMonitorDevicePathAt(i)?;
                let r = d.GetMonitorRECT(PCWSTR(m.0)).unwrap_or_default();
                let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                if let Some(n) = telas.iter().position(|t| r.right > r.left && x >= t.left && x < t.right && y >= t.top && y < t.bottom) {
                    let a = d.GetWallpaper(PCWSTR(m.0)).map(texto).unwrap_or_default();
                    // Sem imagem é a cor lisa.
                    if !a.is_empty() {
                        v[n].arquivos = [PathBuf::from(a), temas.join(format!("Transcoded_{i:03}")), temas.join("TranscodedWallpaper")]
                            .into_iter()
                            .map(|a| {
                                let quando = std::fs::metadata(&a).and_then(|m| m.modified()).ok();
                                (a, quando)
                            })
                            .collect();
                    }
                }
                CoTaskMemFree(Some(m.0 as _));
            }
            Ok(())
        }
    };
    if let Err(e) = ler() {
        eprintln!("area: o Windows não disse o papel de parede ({e})");
    }
    v
}

/// Não é do Windows: a imagem inteira, e nunca maior do que ela é (ver `area_espiar`).
pub const CABER: DESKTOP_WALLPAPER_POSITION = DESKTOP_WALLPAPER_POSITION(100);

/// O pedaço da imagem que aparece, e onde ele fica na tela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corte {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub para: (i32, i32, u32, u32),
}

/// `imagem` nesta posição do Windows. A lado a lado repete o corte até encher a tela.
pub fn cortar(posicao: i32, (iw, ih): (u32, u32), tela: (i32, i32, i32, i32), tudo: (i32, i32, i32, i32)) -> Corte {
    let (w, h) = ((tela.2 - tela.0).max(1) as u32, (tela.3 - tela.1).max(1) as u32);
    let (iw, ih) = (iw.max(1), ih.max(1));
    let cheio = Corte { x: 0, y: 0, w: iw, h: ih, para: (0, 0, w, h) };
    // O meio da imagem com a forma de `w` por `h`.
    let encher = |w: u32, h: u32| {
        let (cw, ch) = if iw as u64 * h as u64 > ih as u64 * w as u64 { (((ih as u64 * w as u64 / h as u64) as u32).clamp(1, iw), ih) } else { (iw, ((iw as u64 * h as u64 / w as u64) as u32).clamp(1, ih)) };
        ((iw - cw) / 2, (ih - ch) / 2, cw, ch)
    };
    match DESKTOP_WALLPAPER_POSITION(posicao) {
        DWPOS_STRETCH => cheio,
        DWPOS_FIT | CABER => {
            let maior = if posicao == CABER.0 { 1. } else { f64::MAX };
            let k = (w as f64 / iw as f64).min(h as f64 / ih as f64).min(maior);
            let (nw, nh) = (((iw as f64 * k).round() as u32).clamp(1, w), ((ih as f64 * k).round() as u32).clamp(1, h));
            Corte { para: (((w - nw) / 2) as i32, ((h - nh) / 2) as i32, nw, nh), ..cheio }
        }
        DWPOS_CENTER => {
            let (cw, ch) = (iw.min(w), ih.min(h));
            Corte { x: (iw - cw) / 2, y: (ih - ch) / 2, w: cw, h: ch, para: (((w - cw) / 2) as i32, ((h - ch) / 2) as i32, cw, ch) }
        }
        DWPOS_TILE => {
            let (cw, ch) = (iw.min(w), ih.min(h));
            Corte { x: 0, y: 0, w: cw, h: ch, para: (0, 0, cw, ch) }
        }
        DWPOS_SPAN => {
            let (tw, th) = ((tudo.2 - tudo.0).max(1) as u32, (tudo.3 - tudo.1).max(1) as u32);
            let (x, y, cw, ch) = encher(tw, th);
            let em = |v: i32, de: u32, quanto: u32, t: u32| de + (v.max(0) as u64 * quanto as u64 / t as u64) as u32;
            let (x0, y0) = (em(tela.0 - tudo.0, x, cw, tw).min(iw - 1), em(tela.1 - tudo.1, y, ch, th).min(ih - 1));
            let (x1, y1) = (em(tela.2 - tudo.0, x, cw, tw).clamp(x0 + 1, iw), em(tela.3 - tudo.1, y, ch, th).clamp(y0 + 1, ih));
            Corte { x: x0, y: y0, w: x1 - x0, h: y1 - y0, para: (0, 0, w, h) }
        }
        _ => {
            let (x, y, cw, ch) = encher(w, h);
            Corte { x, y, w: cw, h: ch, para: (0, 0, w, h) }
        }
    }
}

/// Lê a imagem já no tamanho da tela. `None`: só a cor.
pub fn ler(p: &Papel) -> Option<Pintura> {
    p.arquivos.iter().filter(|a| a.1.is_some()).find_map(|(a, _)| unsafe { abrir(a, p) }.inspect_err(|e| eprintln!("area: o papel de parede não abriu ({e})")).ok())
}

unsafe fn abrir(a: &Path, p: &Papel) -> Result<Pintura> {
    let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let d = f.CreateDecoderFromFilename(&HSTRING::from(a), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
    let quadro = d.GetFrame(0)?;
    let mut fonte: IWICBitmapSource = quadro.cast()?;
    // A foto de celular deitada vem com a marca de como virá-la.
    let vira = quadro.GetMetadataQueryReader().and_then(|m| {
        let mut v = windows::core::PROPVARIANT::default();
        m.GetMetadataByName(w!("System.Photo.Orientation"), &mut v)?;
        u16::try_from(&v)
    });
    let vira = match vira.unwrap_or(1) {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    };
    if vira != WICBitmapTransformRotate0 {
        // Virar lê fora de ordem, e sem a cópia o JPEG seria aberto de novo a cada linha.
        let copia = f.CreateBitmapFromSource(&fonte, WICBitmapCacheOnLoad)?;
        let r = f.CreateBitmapFlipRotator()?;
        r.Initialize(&copia, vira)?;
        fonte = r.cast()?;
    }
    let (mut iw, mut ih) = (0, 0);
    fonte.GetSize(&mut iw, &mut ih)?;
    let c = cortar(p.posicao, (iw, ih), p.tela, p.tudo);
    let corte = f.CreateBitmapClipper()?;
    corte.Initialize(&fonte, &WICRect { X: c.x as i32, Y: c.y as i32, Width: c.w as i32, Height: c.h as i32 })?;
    let (x, y, w, h) = c.para;
    let mut fonte: IWICBitmapSource = corte.cast()?;
    if (w, h) != (c.w, c.h) {
        let e = f.CreateBitmapScaler()?;
        e.Initialize(&fonte, w, h, WICBitmapInterpolationModeHighQualityCubic)?;
        fonte = e.cast()?;
    }
    let v = f.CreateFormatConverter()?;
    v.Initialize(&fonte, &GUID_WICPixelFormat24bppBGR, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
    let mut px = vec![0u8; passo(w) * h as usize];
    v.CopyPixels(std::ptr::null(), passo(w) as u32, &mut px)?;
    let tela = ((p.tela.2 - p.tela.0) as u32, (p.tela.3 - p.tela.1) as u32);
    if p.posicao == DWPOS_TILE.0 && (w, h) != tela {
        return Ok(Pintura { x: 0, y: 0, w: tela.0, h: tela.1, px: repetir(&px, (w, h), tela) });
    }
    Ok(Pintura { x, y, w, h, px })
}

fn repetir(px: &[u8], (w, h): (u32, u32), (tw, th): (u32, u32)) -> Vec<u8> {
    let (cheia, uma) = (passo(tw), w as usize * 3);
    let mut v = vec![0u8; cheia * th as usize];
    for (y, l) in v.chunks_exact_mut(cheia).enumerate() {
        let de = &px[(y % h as usize) * passo(w)..][..uma];
        l[..tw as usize * 3].chunks_mut(uma).for_each(|p| p.copy_from_slice(&de[..p.len()]));
    }
    v
}

#[cfg(test)]
mod testes {
    use super::*;

    const TV: (i32, i32, i32, i32) = (0, 0, 3840, 2160);

    #[test]
    fn cada_ajuste_do_windows() {
        let c = |p: DESKTOP_WALLPAPER_POSITION, i| cortar(p.0, i, TV, TV);
        assert_eq!(c(DWPOS_FILL, (1920, 1080)), Corte { x: 0, y: 0, w: 1920, h: 1080, para: (0, 0, 3840, 2160) });
        assert_eq!(c(DWPOS_FILL, (4000, 1000)), Corte { x: 1111, y: 0, w: 1777, h: 1000, para: (0, 0, 3840, 2160) });
        assert_eq!(c(DWPOS_FIT, (1000, 1000)).para, (840, 0, 2160, 2160));
        assert_eq!(c(DWPOS_STRETCH, (7, 9)), Corte { x: 0, y: 0, w: 7, h: 9, para: (0, 0, 3840, 2160) });
        assert_eq!(c(DWPOS_CENTER, (1000, 500)).para, (1420, 830, 1000, 500));
        assert_eq!(c(DWPOS_CENTER, (5000, 5000)), Corte { x: 580, y: 1420, w: 3840, h: 2160, para: (0, 0, 3840, 2160) });
        assert_eq!(c(DWPOS_TILE, (100, 5000)), Corte { x: 0, y: 0, w: 100, h: 2160, para: (0, 0, 100, 2160) });
    }

    #[test]
    fn estendida_as_telas_se_completam() {
        // Um monitor à esquerda, mais baixo, com coordenada negativa.
        let (a, b, tudo) = ((-1920, 540, 0, 1620), TV, (-1920, 0, 3840, 2160));
        let (ca, cb) = (cortar(DWPOS_SPAN.0, (5760, 2160), a, tudo), cortar(DWPOS_SPAN.0, (5760, 2160), b, tudo));
        assert_eq!(ca, Corte { x: 0, y: 540, w: 1920, h: 1080, para: (0, 0, 1920, 1080) });
        assert_eq!(cb, Corte { x: 1920, y: 0, w: 3840, h: 2160, para: (0, 0, 3840, 2160) });
        // Uma imagem minúscula não passa da beirada.
        for i in [(1, 1), (2, 3), (3, 1)] {
            for t in [a, b] {
                let c = cortar(DWPOS_SPAN.0, i, t, tudo);
                assert!(c.w > 0 && c.h > 0 && c.x + c.w <= i.0 && c.y + c.h <= i.1, "{i:?} {c:?}");
            }
        }
    }

    #[test]
    fn le_repete_e_nao_abre_o_que_nao_e_imagem() {
        crate::covers::init_com();
        let p = std::env::temp_dir().join(format!("matrix-papel-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        let (a, torta) = (p.join("a.png"), p.join("torta.jpg"));
        // Vermelho em cima, azul embaixo.
        let px: Vec<u8> = (0..4).flat_map(|y| (0..4).flat_map(move |_| if y < 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] })).collect();
        std::fs::write(&a, crate::cartuchos_arte::png(4, 4, &px)).unwrap();
        std::fs::write(&torta, b"nada").unwrap();
        let papel = |arquivos: &[&PathBuf], posicao: DESKTOP_WALLPAPER_POSITION| Papel { arquivos: arquivos.iter().map(|a| (a.to_path_buf(), std::fs::metadata(a).and_then(|m| m.modified()).ok())).collect(), posicao: posicao.0, cor: [0; 3], tela: (0, 0, 10, 6), tudo: (0, 0, 10, 6) };
        let t = ler(&papel(&[&torta, &a], DWPOS_TILE)).expect("a cópia serve quando a escolhida não abre");
        assert_eq!((t.w, t.h, t.px.len()), (10, 6, 32 * 6));
        let em = |t: &Pintura, x: u32, y: u32| t.px[y as usize * passo(t.w) + x as usize * 3..][..3].to_vec();
        assert!(em(&t, 9, 0) == [0, 0, 255] && em(&t, 9, 3) == [255, 0, 0] && em(&t, 0, 5) == [0, 0, 255]);
        let m = ler(&papel(&[&a], DWPOS_CENTER)).unwrap();
        assert_eq!((m.x, m.y, m.w, m.h), (3, 1, 4, 4));
        assert!(ler(&papel(&[&torta, &p.join("nao ha")], DWPOS_FILL)).is_none() && ler(&papel(&[], DWPOS_FILL)).is_none());
        let _ = std::fs::remove_dir_all(p);
    }

    #[test]
    fn o_windows_responde() {
        crate::covers::init_com();
        assert_eq!(quais(&[RECT { left: 0, top: 0, right: 10, bottom: 10 }]).len(), 1);
    }
}
