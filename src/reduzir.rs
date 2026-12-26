//! REDUÇÃO DE IMAGEM COM LANCZOS.
//!
//! O melhor filtro do WIC é o bicúbico, e ele borra um pouco a letra impressa na capa. O
//! Lanczos de três lóbulos guarda mais do original no mesmo tamanho: em 40 capas da Steam
//! (600x900 para 512x768), 47,4 dB contra 45,7 ao voltar para o tamanho de origem, melhor nas
//! 40 (26/12/2026).
//!
//! Lê a imagem em faixas e só guarda as linhas que o filtro alcança: uma arte de 4000 de
//! largura não passa inteira pela memória.
use std::arch::x86_64::*;
use windows::core::Result;
use windows::Win32::Graphics::Imaging::{IWICBitmapSource, WICRect};

const LOBULOS: f64 = 3.0;
/// Linhas lidas por vez.
const FAIXA: usize = 16;

/// De onde sai cada posição do destino: a primeira da fonte, e o peso dela e das seguintes.
struct Pesos {
    quantos: usize,
    inicio: Vec<usize>,
    pesos: Vec<f32>,
}

impl Pesos {
    fn novo(de: usize, para: usize) -> Self {
        let escala = de as f64 / para as f64;
        let alcance = LOBULOS * escala;
        // Quantos centros de pixel cabem no alcance; par, que é como `estreitar` os lê.
        let quantos = ((2.0 * alcance).floor() as usize + 1).next_multiple_of(2).min(de);
        let sinc = |x: f64| if x == 0.0 { 1.0 } else { (x * std::f64::consts::PI).sin() / (x * std::f64::consts::PI) };
        let (mut inicio, mut pesos) = (Vec::with_capacity(para), Vec::with_capacity(para * quantos));
        for i in 0..para {
            let meio = (i as f64 + 0.5) * escala;
            let primeiro = ((meio - alcance - 0.5).ceil().max(0.0) as usize).min(de - quantos);
            let base = pesos.len();
            let mut soma = 0.0;
            for k in 0..quantos {
                let x = ((primeiro + k) as f64 + 0.5 - meio) / escala;
                let p = if x.abs() < LOBULOS { sinc(x) * sinc(x / LOBULOS) } else { 0.0 };
                soma += p;
                pesos.push(p as f32);
            }
            pesos[base..].iter_mut().for_each(|p| *p /= soma as f32);
            inicio.push(primeiro);
        }
        Self { quantos, inicio, pesos }
    }

    fn de(&self, i: usize) -> (usize, &[f32]) {
        (self.inicio[i], &self.pesos[i * self.quantos..(i + 1) * self.quantos])
    }
}

/// Reduz `fonte` (32 bits por pixel, RGBA) para `w`×`h`. Só reduz: nenhum lado pode crescer.
pub fn reduzir(fonte: &IWICBitmapSource, (de_w, de_h): (usize, usize), (w, h): (usize, usize)) -> Result<Vec<u8>> {
    reduzir_faixas((de_w, de_h), (w, h), |y, linhas, para| unsafe {
        fonte.CopyPixels(&WICRect { X: 0, Y: y as i32, Width: de_w as i32, Height: linhas as i32 }, de_w as u32 * 4, para)
    })
}

fn reduzir_faixas(
    (de_w, de_h): (usize, usize),
    (w, h): (usize, usize),
    mut ler: impl FnMut(usize, usize, &mut [u8]) -> Result<()>,
) -> Result<Vec<u8>> {
    debug_assert!(w <= de_w && h <= de_h && w > 0 && h > 0);
    let (px, py) = (Pesos::novo(de_w, w), Pesos::novo(de_h, h));
    let mut out = vec![0u8; w * h * 4];
    let mut faixa = vec![0u8; de_w * 4 * FAIXA];
    let mut larga = vec![0f32; de_w * 4];
    // As últimas linhas já estreitadas, em roda: a linha `y` da fonte mora em `y % quantos`.
    let mut roda = vec![0f32; w * 4 * py.quantos];
    let mut pronta = 0;
    for y in (0..de_h).step_by(FAIXA) {
        let linhas = FAIXA.min(de_h - y);
        let faixa = &mut faixa[..de_w * 4 * linhas];
        ler(y, linhas, faixa)?;
        for (k, linha) in faixa.chunks_exact(de_w * 4).enumerate() {
            for (o, v) in larga.iter_mut().zip(linha) {
                *o = *v as f32;
            }
            let onde = (y + k) % py.quantos * w * 4;
            estreitar(&larga, &px, &mut roda[onde..onde + w * 4]);
            while pronta < h && py.inicio[pronta] + py.quantos <= y + k + 1 {
                let (inicio, pesos) = py.de(pronta);
                juntar(&roda, inicio, pesos, &mut out[pronta * w * 4..(pronta + 1) * w * 4]);
                pronta += 1;
            }
        }
    }
    Ok(out)
}

/// Uma linha da fonte na largura do destino.
fn estreitar(linha: &[f32], pesos: &Pesos, para: &mut [f32]) {
    for (i, o) in para.chunks_exact_mut(4).enumerate() {
        let (inicio, p) = pesos.de(i);
        let pixels = &linha[inicio * 4..(inicio + p.len()) * 4];
        unsafe {
            let mut dois = _mm256_setzero_ps();
            for (v, p) in pixels.chunks_exact(8).zip(p.chunks_exact(2)) {
                let p = _mm256_set_m128(_mm_set1_ps(p[1]), _mm_set1_ps(p[0]));
                dois = _mm256_fmadd_ps(_mm256_loadu_ps(v.as_ptr()), p, dois);
            }
            let mut um = _mm_add_ps(_mm256_castps256_ps128(dois), _mm256_extractf128_ps::<1>(dois));
            if p.len() % 2 == 1 {
                let v = &pixels[pixels.len() - 4..];
                um = _mm_fmadd_ps(_mm_loadu_ps(v.as_ptr()), _mm_set1_ps(p[p.len() - 1]), um);
            }
            _mm_storeu_ps(o.as_mut_ptr(), um);
        }
    }
}

/// Uma linha do destino, das linhas da roda.
fn juntar(roda: &[f32], inicio: usize, pesos: &[f32], para: &mut [u8]) {
    let largura = para.len();
    let linhas = pesos.len();
    let das_linhas: Vec<(&[f32], f32)> =
        pesos.iter().enumerate().map(|(k, p)| (&roda[(inicio + k) % linhas * largura..][..largura], *p)).collect();
    let inteiros = largura / 16 * 16;
    for x in (0..inteiros).step_by(16) {
        unsafe {
            let mut soma = [_mm256_setzero_ps(); 2];
            for (linha, p) in &das_linhas {
                let p = _mm256_set1_ps(*p);
                let v = &linha[x..x + 16];
                soma[0] = _mm256_fmadd_ps(_mm256_loadu_ps(v.as_ptr()), p, soma[0]);
                soma[1] = _mm256_fmadd_ps(_mm256_loadu_ps(v[8..].as_ptr()), p, soma[1]);
            }
            // O arredondamento é o da instrução; os dois apertos seguram em 0..255.
            let v = _mm256_packs_epi32(_mm256_cvtps_epi32(soma[0]), _mm256_cvtps_epi32(soma[1]));
            let v = _mm256_permute4x64_epi64::<0b11_01_10_00>(v);
            let v = _mm_packus_epi16(_mm256_castsi256_si128(v), _mm256_extracti128_si256::<1>(v));
            _mm_storeu_si128(para[x..x + 16].as_mut_ptr() as *mut __m128i, v);
        }
    }
    for x in inteiros..largura {
        let soma: f32 = das_linhas.iter().map(|(linha, p)| linha[x] * p).sum();
        para[x] = soma.round().clamp(0.0, 255.0) as u8;
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn da_memoria(px: &[u8], de: (usize, usize), para: (usize, usize)) -> Vec<u8> {
        reduzir_faixas(de, para, |y, n, o| {
            o.copy_from_slice(&px[y * de.0 * 4..(y + n) * de.0 * 4]);
            Ok(())
        })
        .unwrap()
    }

    #[test]
    fn cor_lisa_nao_muda_e_o_tamanho_e_o_pedido() {
        for (de, para) in [((600, 900), (512, 768)), ((37, 53), (5, 7)), ((3, 3), (1, 1)), ((17, 40), (17, 3)), ((2000, 9), (3, 9))] {
            let px = [200u8, 0, 255, 90].repeat(de.0 * de.1);
            let o = da_memoria(&px, de, para);
            assert_eq!(o.len(), para.0 * para.1 * 4);
            assert!(o.chunks_exact(4).all(|c| c == [200, 0, 255, 90]), "{de:?} -> {para:?}");
        }
    }

    #[test]
    fn mesmo_tamanho_devolve_a_mesma_imagem() {
        let px: Vec<u8> = (0..40 * 30 * 4).map(|i| (i * 37 % 251) as u8).collect();
        assert_eq!(da_memoria(&px, (40, 30), (40, 30)), px);
    }

    /// Cada pixel contra a conta do filtro feita por extenso, sem faixas nem roda.
    #[test]
    fn bate_com_a_conta_direta() {
        let (dw, dh, w, h) = (61usize, 47usize, 23usize, 19usize);
        let px: Vec<u8> = (0..dw * dh * 4).map(|i| ((i * i / 7 + i * 13) % 256) as u8).collect();
        let o = da_memoria(&px, (dw, dh), (w, h));
        let (a, b) = (Pesos::novo(dw, w), Pesos::novo(dh, h));
        for y in 0..h {
            for x in 0..w {
                for c in 0..4 {
                    let mut s = 0f64;
                    for (j, pj) in b.de(y).1.iter().enumerate() {
                        for (i, pi) in a.de(x).1.iter().enumerate() {
                            s += *pj as f64 * *pi as f64 * px[((b.inicio[y] + j) * dw + a.inicio[x] + i) * 4 + c] as f64;
                        }
                    }
                    assert!((s.clamp(0.0, 255.0) - o[(y * w + x) * 4 + c] as f64).abs() < 0.51, "({x}, {y})");
                }
            }
        }
    }
}
