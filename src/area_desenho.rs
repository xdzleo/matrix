//! A PINTURA DA ÁREA DE TRABALHO, no processador. Ela fica parada quase sempre, e uma placa de vídeo aberta só
//! para isto custaria mais memória do que a área inteira. O Windows guarda o resultado, e só o pedaço que
//! mudou é pintado de novo.
use crate::area_papel::{passo, Pintura};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows::Win32::UI::WindowsAndMessaging::*;

fn cabecalho(w: i32, h: i32, bits: u16) -> BITMAPINFO {
    BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: bits, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() }
}

/// Onde se pinta antes de ir para a janela.
pub struct Folha {
    pub dc: HDC,
    bmp: HBITMAP,
    antes: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
    /// Fora daqui nada é pintado.
    pub corte: RECT,
}

impl Folha {
    pub fn nova(w: i32, h: i32) -> Option<Folha> {
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &cabecalho(w.max(1), h.max(1), 32), DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let dc = CreateCompatibleDC(None);
            let antes = SelectObject(dc, bmp);
            Some(Folha { dc, bmp, antes, bits: bits as *mut u32, w: w.max(1), h: h.max(1), corte: RECT { left: 0, top: 0, right: w.max(1), bottom: h.max(1) } })
        }
    }
    pub fn px(&mut self) -> &mut [u32] {
        unsafe {
            // O que o GDI ainda não escreveu.
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }

    /// A parte à vista de um retângulo: (x0, y0, x1, y1).
    fn dentro(&self, r: &RECT) -> Option<(i32, i32, i32, i32)> {
        let c = &self.corte;
        let v = (r.left.max(c.left).max(0), r.top.max(c.top).max(0), r.right.min(c.right).min(self.w), r.bottom.min(c.bottom).min(self.h));
        (v.0 < v.2 && v.1 < v.3).then_some(v)
    }

    pub fn encher(&mut self, r: RECT, [vermelho, verde, azul]: [u8; 3]) {
        let Some((x0, y0, x1, y1)) = self.dentro(&r) else { return };
        let (w, cor) = (self.w, (vermelho as u32) << 16 | (verde as u32) << 8 | azul as u32);
        let px = self.px();
        for y in y0..y1 {
            px[(y * w + x0) as usize..(y * w + x1) as usize].fill(cor);
        }
    }

    /// O papel de parede, com o canto da tela em (dx, dy).
    pub fn papel(&mut self, p: &Pintura, dx: i32, dy: i32) {
        let r = RECT { left: p.x + dx, top: p.y + dy, right: p.x + dx + p.w as i32, bottom: p.y + dy + p.h as i32 };
        let Some((x0, y0, x1, y1)) = self.dentro(&r) else { return };
        let (w, linha) = (self.w, passo(p.w));
        let px = self.px();
        for y in y0..y1 {
            let de = &p.px[(y - r.top) as usize * linha + (x0 - r.left) as usize * 3..][..(x1 - x0) as usize * 3];
            for (d, s) in px[(y * w + x0) as usize..(y * w + x1) as usize].iter_mut().zip(de.chunks_exact(3)) {
                *d = (s[2] as u32) << 16 | (s[1] as u32) << 8 | s[0] as u32;
            }
        }
    }

    /// Uma cor por cima, com `alfa` de 0 a 255.
    pub fn cobrir(&mut self, r: RECT, cor: u32, alfa: u32) {
        let Some((x0, y0, x1, y1)) = self.dentro(&r) else { return };
        let w = self.w;
        let px = self.px();
        for y in y0..y1 {
            for d in &mut px[(y * w + x0) as usize..(y * w + x1) as usize] {
                *d = entre(*d, cor, alfa);
            }
        }
    }

    /// Como `cobrir`, com os cantos redondos e lisos.
    pub fn redondo(&mut self, r: RECT, raio: i32, cor: u32, alfa: u32) {
        let Some((x0, y0, x1, y1)) = self.dentro(&r) else { return };
        let raio = raio.clamp(0, (r.right - r.left).min(r.bottom - r.top) / 2) as f32;
        let w = self.w;
        let px = self.px();
        for y in y0..y1 {
            // Quanto o canto entra nesta linha.
            let d = (raio - (y - r.top).min(r.bottom - 1 - y) as f32 - 0.5).max(0.);
            let entra = raio - (raio * raio - d * d).max(0.).sqrt();
            for x in x0..x1 {
                let cobre = ((x - r.left).min(r.right - 1 - x) as f32 + 1. - entra).clamp(0., 1.);
                let a = (alfa as f32 * cobre) as u32;
                if a > 0 {
                    let d = &mut px[(y * w + x) as usize];
                    *d = entre(*d, cor, a);
                }
            }
        }
    }

    pub fn moldura(&mut self, r: RECT, grossa: i32, cor: u32, alfa: u32) {
        let g = grossa.max(1);
        self.cobrir(RECT { bottom: r.top + g, ..r }, cor, alfa);
        self.cobrir(RECT { top: r.bottom - g, ..r }, cor, alfa);
        self.cobrir(RECT { right: r.left + g, top: r.top + g, bottom: r.bottom - g, ..r }, cor, alfa);
        self.cobrir(RECT { left: r.right - g, top: r.top + g, bottom: r.bottom - g, ..r }, cor, alfa);
    }

    /// Uma imagem com a cor já multiplicada pelo alfa. `forca`: 256 é inteira.
    pub fn imagem(&mut self, (iw, ih, de): (u32, u32, &[u8]), x: i32, y: i32, forca: u32) {
        let r = RECT { left: x, top: y, right: x + iw as i32, bottom: y + ih as i32 };
        let Some((x0, y0, x1, y1)) = self.dentro(&r) else { return };
        let w = self.w;
        let px = self.px();
        for yy in y0..y1 {
            let s = &de[((yy - y) * iw as i32 + (x0 - x)) as usize * 4..][..(x1 - x0) as usize * 4];
            for (d, s) in px[(yy * w + x0) as usize..(yy * w + x1) as usize].iter_mut().zip(s.chunks_exact(4)) {
                let fica = 256 - (s[3] as u32 * forca >> 8) - (s[3] as u32 * forca >> 15);
                let c = |n: u32, s: u8| (((*d >> n & 255) * fica >> 8) + (s as u32 * forca >> 8)).min(255) << n;
                *d = c(16, s[2]) | c(8, s[1]) | c(0, s[0]);
            }
        }
    }

    /// Uma máscara pintada desta cor. `vezes`: quanto a máscara engrossa (256 é como ela é).
    fn mascara(&mut self, m: &[u8], mw: i32, mh: i32, x: i32, y: i32, cor: u32, vezes: u32) {
        let r = RECT { left: x, top: y, right: x + mw, bottom: y + mh };
        let Some((x0, y0, x1, y1)) = self.dentro(&r) else { return };
        let w = self.w;
        let px = self.px();
        for yy in y0..y1 {
            let s = &m[((yy - y) * mw + (x0 - x)) as usize..][..(x1 - x0) as usize];
            for (d, s) in px[(yy * w + x0) as usize..(yy * w + x1) as usize].iter_mut().zip(s).filter(|(_, s)| **s != 0) {
                *d = entre(*d, cor, (*s as u32 * vezes >> 8).min(255));
            }
        }
    }
}

impl Drop for Folha {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.antes);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bmp);
        }
    }
}

fn entre(a: u32, b: u32, alfa: u32) -> u32 {
    let k = alfa + (alfa >> 7);
    let c = |n: u32| ((a >> n & 255) * (256 - k) + (b >> n & 255) * k >> 8) << n;
    c(16) | c(8) | c(0)
}

/// A letra que a pessoa escolheu para os ícones, no tamanho desta tela.
pub struct Letras {
    pub fonte: HFONT,
    pub linha: i32,
    k: f32,
}

impl Letras {
    pub fn novas(k: f32) -> Letras {
        unsafe {
            let mut l = LOGFONTW::default();
            let dpi = (k * 96.).round() as u32;
            if SystemParametersInfoForDpi(SPI_GETICONTITLELOGFONT.0, std::mem::size_of::<LOGFONTW>() as u32, Some(&mut l as *mut _ as *mut _), 0, dpi).is_err() {
                l.lfHeight = -(12. * k) as i32;
                l.lfFaceName[..8].copy_from_slice(w!("Segoe UI").as_wide());
            }
            // Em cinza: a de subpixel precisa saber o que está atrás, e atrás há uma foto.
            l.lfQuality = ANTIALIASED_QUALITY;
            let fonte = CreateFontIndirectW(&l);
            let dc = CreateCompatibleDC(None);
            let antes = SelectObject(dc, fonte);
            let mut t = TEXTMETRICW::default();
            let _ = GetTextMetricsW(dc, &mut t);
            SelectObject(dc, antes);
            let _ = DeleteDC(dc);
            Letras { fonte, linha: t.tmHeight.max(8), k }
        }
    }

    /// Quanto o nome inteiro ocupa de altura nesta largura.
    pub fn altura(&self, nome: &str, w: i32) -> i32 {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let antes = SelectObject(dc, self.fonte);
            let mut r = RECT { right: w, ..Default::default() };
            let mut s: Vec<u16> = nome.encode_utf16().collect();
            DrawTextW(dc, &mut s, &mut r, DT_CALCRECT | FORMATO);
            SelectObject(dc, antes);
            let _ = DeleteDC(dc);
            r.bottom
        }
    }

    /// O nome em branco com a sombra atrás, legível em cima de qualquer foto.
    pub fn escrever(&self, f: &mut Folha, nome: &str, r: RECT) {
        let folga = (2. * self.k).ceil() as i32;
        let (w, h) = (r.right - r.left + folga * 2, r.bottom - r.top + folga * 2);
        let fora = r.right + folga <= 0 || r.bottom + folga <= 0 || r.left - folga >= f.w || r.top - folga >= f.h;
        if nome.is_empty() || fora || w <= folga * 2 || h <= folga * 2 {
            return;
        }
        let Some(mut rascunho) = Folha::nova(w, h) else { return };
        unsafe {
            let antes = SelectObject(rascunho.dc, self.fonte);
            SetBkMode(rascunho.dc, TRANSPARENT);
            SetTextColor(rascunho.dc, COLORREF(0xffffff));
            let mut s: Vec<u16> = nome.encode_utf16().collect();
            let mut dentro = RECT { left: folga, top: folga, right: w - folga, bottom: h - folga };
            DrawTextW(rascunho.dc, &mut s, &mut dentro, FORMATO | DT_END_ELLIPSIS);
            SelectObject(rascunho.dc, antes);
        }
        let letra: Vec<u8> = rascunho.px().iter().map(|p| (p >> 8) as u8).collect();
        let raio = (1.2 * self.k).round().max(1.) as usize;
        let sombra = borrar(&letra, w as usize, h as usize, raio);
        let (x, y) = (r.left - folga, r.top - folga);
        f.mascara(&sombra, w, h, x, y + (self.k * 0.7).round() as i32, 0, 620);
        f.mascara(&letra, w, h, x, y, 0xffffff, 256);
    }
}

const FORMATO: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_CENTER.0 | DT_WORDBREAK.0 | DT_EDITCONTROL.0 | DT_NOPREFIX.0);

impl Drop for Letras {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.fonte) };
    }
}

/// A média de quem está em volta, nas duas direções.
fn borrar(m: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let uma = |m: &[u8], n: usize, linhas: usize, em: &dyn Fn(usize, usize) -> usize| {
        let mut v = vec![0u8; m.len()];
        for l in 0..linhas {
            let mut soma: u32 = (0..r.min(n)).map(|i| m[em(l, i)] as u32).sum();
            for i in 0..n {
                if i + r < n {
                    soma += m[em(l, i + r)] as u32;
                }
                v[em(l, i)] = (soma / (2 * r as u32 + 1)) as u8;
                if i >= r {
                    soma -= m[em(l, i - r)] as u32;
                }
            }
        }
        v
    };
    let deitada = uma(m, w, h, &|l, i| l * w + i);
    uma(&deitada, h, w, &|l, i| i * w + l)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn mistura_e_nao_sai_da_folha() {
        let mut f = Folha::nova(4, 3).unwrap();
        f.encher(RECT { left: -5, top: -5, right: 50, bottom: 50 }, [10, 20, 30]);
        assert!(f.px().iter().all(|p| *p & 0xffffff == 0x0a141e));
        f.cobrir(RECT { left: 3, top: 2, right: 9, bottom: 9 }, 0xffffff, 255);
        assert_eq!(f.px()[11] & 0xffffff, 0xffffff);
        assert_eq!(f.px()[10] & 0xffffff, 0x0a141e);
        // Um ponto inteiro troca, um transparente deixa, e fora da folha nada acontece.
        let i = [1u8, 2, 3, 255, 0, 0, 0, 0];
        f.imagem((2, 1, &i), 0, 0, 256);
        assert_eq!(f.px()[0] & 0xffffff, 0x030201);
        assert_eq!(f.px()[1] & 0xffffff, 0x0a141e);
        for (x, y) in [(-1, 0), (3, 2), (-9, 0), (0, 77)] {
            f.imagem((2, 1, &i), x, y, 256);
        }
        f.moldura(RECT { left: -3, top: -3, right: 2, bottom: 2 }, 1, 0, 255);
        // Com o corte, só o que está dentro dele muda; o canto redondo não pinta a ponta.
        let toda = RECT { right: 20, bottom: 20, ..Default::default() };
        let mut f = Folha::nova(20, 20).unwrap();
        f.corte = RECT { left: 5, top: 5, right: 7, bottom: 7 };
        f.cobrir(toda, 0xffffff, 255);
        assert_eq!(f.px().iter().filter(|p| **p & 0xffffff != 0).count(), 4);
        let mut f = Folha::nova(20, 20).unwrap();
        f.redondo(toda, 8, 0xffffff, 255);
        assert!([0, 19, 380, 399].iter().all(|i| f.px()[*i] & 0xffffff == 0) && [10, 210].iter().all(|i| f.px()[*i] & 0xffffff == 0xffffff));
    }

    #[test]
    fn o_papel_entra_no_lugar() {
        let p = Pintura { x: 1, y: 1, w: 2, h: 1, px: vec![1, 2, 3, 4, 5, 6, 0, 0] };
        let mut f = Folha::nova(4, 3).unwrap();
        f.papel(&p, 0, 0);
        assert_eq!((f.px()[5], f.px()[6], f.px()[7] & 0xffffff), (0x030201, 0x060504, 0));
        // Só o pedaço que cabe.
        let mut f = Folha::nova(1, 1).unwrap();
        f.papel(&p, -2, -1);
        assert_eq!(f.px()[0], 0x060504);
    }

    #[test]
    fn o_nome_aparece_com_sombra() {
        let l = Letras::novas(1.5);
        let mut f = Folha::nova(160, 80).unwrap();
        f.encher(RECT { right: 160, bottom: 80, ..Default::default() }, [255, 255, 255]);
        l.escrever(&mut f, "Um nome comprido que passa de duas linhas com certeza", RECT { left: 5, top: 5, right: 155, bottom: 5 + l.linha * 2 });
        // No papel branco, é a sombra que se vê.
        assert!(f.px().iter().filter(|p| **p & 255 < 90).count() > 60);
        assert!(l.altura("Um nome comprido que passa de duas linhas com certeza", 150) > l.linha * 2);
        assert_eq!(borrar(&[0, 0, 0, 0, 90, 0, 0, 0, 0], 3, 3, 1), [10; 9]);
        l.escrever(&mut f, "fora", RECT { left: 900, top: 5, right: 990, bottom: 40 });
    }
}
