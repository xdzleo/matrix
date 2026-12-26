//! Compressão BC7.
//!
//! POR QUE COMPRIMIR: quinhentas capas a 512x768 em quatro bytes por pixel são
//! 860 MB de memória de vídeo. A mesma coisa em BC7 são 215 MB, e a placa
//! descomprime no próprio hardware de amostragem, sem custo de shader. Não é
//! uma otimização: sem isso a grade não cabe.
//!
//! POR QUE BC7 E NÃO BC1: BC1 custa metade (4 bits por pixel contra 8), mas
//! trabalha com endpoints de 5-6-5 bits e quatro níveis de interpolação. Em
//! arte de capa, que é fotográfica e cheia de degradê, isso vira faixas
//! visíveis no céu e no metal.
//!
//! QUAIS MODOS: o BC7 tem oito. O 6 é uma reta só com dezesseis níveis, o melhor em
//! foto e degradê, e serve sozinho a maior parte de uma capa. Em borda de letra e de
//! logotipo a reta única mistura as duas cores; ali entram os modos que dividem o bloco,
//! cada região com a sua reta: 1 e 3 (duas), 0 (três) e 7 (duas, com alfa). O 4 e o 5 guardam o alfa à parte, que é a
//! borda de um logotipo sobre o vazio; e o 5 guarda também o
//! bloco de uma cor só sem erro nenhum.
//!
//! MEDIDO em 26/12/2026 (uma thread; antes, só o modo 6):
//!
//!     40 capas da Steam, 512x768 ... 42,3 -> 47,5 dB, a pior 34,5 -> 41,3; 36 -> 13 ms
//!     71 logos com alfa, 512x256 ... 28,4 -> 40,8 dB, o pior 20,7 -> 32,9; 11 -> 4,7 ms
//!      9 ícones com alfa, 128x128 .. 27,9 -> 36,4 dB, o pior 24,1 -> 30,3; 1,5 -> 0,8 ms
//!
//! Nenhuma das 120 imagens piorou. Ficaram fora o modo 2 (0,1 dB na referência, o codificador
//! da Intel) e separar um canal de cor nas capas (0,06 dB por mais tempo).

#![allow(dead_code)]

use std::arch::x86_64::*;

/// Um bloco cobre 4x4 texels e ocupa 16 bytes, sempre.
pub const BLOCK_TEXELS: usize = 16;
pub const BLOCK_BYTES: usize = 16;

/// Pesos de interpolação, em 64 avos, por tamanho do índice.
const WEIGHTS2: [i32; 4] = [0, 21, 43, 64];
const WEIGHTS3: [i32; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
const WEIGHTS4: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// As 64 divisões do bloco em duas regiões: o bit de cada texel diz se ele é da segunda.
const REGIOES: [u16; 64] = [
    0xCCCC, 0x8888, 0xEEEE, 0xECC8, 0xC880, 0xFEEC, 0xFEC8, 0xEC80,
    0xC800, 0xFFEC, 0xFE80, 0xE800, 0xFFE8, 0xFF00, 0xFFF0, 0xF000,
    0xF710, 0x008E, 0x7100, 0x08CE, 0x008C, 0x7310, 0x3100, 0x8CCE,
    0x088C, 0x3110, 0x6666, 0x366C, 0x17E8, 0x0FF0, 0x718E, 0x399C,
    0xAAAA, 0xF0F0, 0x5A5A, 0x33CC, 0x3C3C, 0x55AA, 0x9696, 0xA55A,
    0x73CE, 0x13C8, 0x324C, 0x3BDC, 0x6996, 0xC33C, 0x9966, 0x0660,
    0x0272, 0x04E4, 0x4E40, 0x2720, 0xC936, 0x936C, 0x39C6, 0x639C,
    0x9336, 0x9CC6, 0x817E, 0xE718, 0xCCF0, 0x0FCC, 0x7744, 0xEE22,
];
/// O texel da segunda região cujo índice perde o bit de cima.
const ANCORAS: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15,
    15, 2, 8, 2, 2, 8, 8, 15, 2, 8, 2, 2, 8, 8, 2, 2,
    15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6,
    6, 2, 6, 8, 15, 15, 2, 2, 15, 15, 15, 15, 15, 2, 2, 15,
];

/// As 16 divisões em três regiões do modo 0: os texels da segunda e os da terceira.
const REGIOES3: [[u16; 2]; 16] = [
    [0x08CC, 0xF600], [0x8CC8, 0x7300], [0xCC80, 0x3310], [0xEC00, 0x00CE],
    [0x3300, 0xCC00], [0x00CC, 0xCC00], [0xFF00, 0x00CC], [0xCCCC, 0x3300],
    [0x0F00, 0xF000], [0x0FF0, 0xF000], [0x00F0, 0xFF00], [0x4444, 0x8888],
    [0x6666, 0x8888], [0x2222, 0xCCCC], [0x136C, 0xEC80], [0x008C, 0x7310],
];
const ANCORAS3: [[u8; 2]; 16] = [
    [3, 15], [3, 8], [15, 8], [15, 3], [8, 15], [3, 15], [15, 3], [15, 8],
    [8, 15], [8, 15], [6, 15], [6, 15], [6, 15], [5, 15], [3, 15], [3, 8],
];

/// Erro (soma dos quadrados do bloco) até onde o modo 6 basta: 1,5 por canal de cada texel,
/// uns 46 dB. Abaixo disso as duas regiões ganham o que não se vê e custam tempo.
const MODO6_BASTA: f32 = 48.0;
/// Quantas das 64 divisões são experimentadas de verdade, das mais promissoras.
const TENTATIVAS: usize = 4;
const TENTATIVAS3: usize = 2;
/// Erro a partir do qual vale tentar três regiões: 6 por canal de cada texel, uns 40 dB.
const DUAS_BASTAM: f32 = 288.0;

/// Comprime uma imagem RGBA em blocos BC7.
///
/// A largura e a altura precisam ser múltiplos de quatro. Não é limitação de
/// preguiça: é o formato — cada bloco cobre exatamente 4x4 texels, e uma imagem
/// que não fecha em blocos exigiria uma borda de preenchimento que depois
/// apareceria na amostragem.
pub fn encode(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    assert!(width % 4 == 0 && height % 4 == 0, "dimensao nao fecha em blocos de 4");
    assert_eq!(rgba.len(), width * height * 4, "buffer nao casa com as dimensoes");

    let mut out = Vec::with_capacity(width * height);
    let mut texels = [[0u8; 4]; BLOCK_TEXELS];
    for faixa in rgba.chunks_exact(width * 16) {
        for bx in 0..width / 4 {
            for y in 0..4 {
                let de = y * width * 4 + bx * 16;
                texels[y * 4..y * 4 + 4].as_flattened_mut().copy_from_slice(&faixa[de..de + 16]);
            }
            out.extend_from_slice(&encode_block(&texels));
        }
    }
    out
}

/// Descomprime de volta para RGBA. Existe para a medição de qualidade poder
/// comparar o resultado com o original — sem isto, "ficou bom" seria opinião.
/// Lê os modos que `encode` escreve.
pub fn decode(blocks: &[u8], width: usize, height: usize) -> Vec<u8> {
    let blocks_x = width / 4;
    let mut out = vec![0u8; width * height * 4];
    for (n, block) in blocks.chunks_exact(BLOCK_BYTES).take(blocks_x * (height / 4)).enumerate() {
        let texels = decode_block(block);
        let (bx, by) = (n % blocks_x, n / blocks_x);
        for y in 0..4 {
            let para = ((by * 4 + y) * width + bx * 4) * 4;
            out[para..para + 16].copy_from_slice(texels[y * 4..y * 4 + 4].as_flattened());
        }
    }
    out
}

/* ------------------------------------------------------------------ */
/* Oito números de uma vez                                            */
/* ------------------------------------------------------------------ */

/// Oito `f32`. O programa inteiro é compilado para AVX2 (`.cargo/config.toml`).
#[derive(Clone, Copy)]
struct V(__m256);

macro_rules! conta {
    ($traco:ident, $nome:ident, $instrucao:ident) => {
        impl std::ops::$traco for V {
            type Output = V;
            #[inline(always)]
            fn $nome(self, o: V) -> V {
                V(unsafe { $instrucao(self.0, o.0) })
            }
        }
    };
}
conta!(Add, add, _mm256_add_ps);
conta!(Sub, sub, _mm256_sub_ps);
conta!(Mul, mul, _mm256_mul_ps);
conta!(Div, div, _mm256_div_ps);
conta!(BitAnd, bitand, _mm256_and_ps);

impl V {
    #[inline(always)]
    fn um(v: f32) -> V {
        V(unsafe { _mm256_set1_ps(v) })
    }
    #[inline(always)]
    fn de(v: &[f32; 8]) -> V {
        V(unsafe { _mm256_loadu_ps(v.as_ptr()) })
    }
    #[inline(always)]
    fn solto(self) -> [f32; 8] {
        let mut o = [0f32; 8];
        unsafe { _mm256_storeu_ps(o.as_mut_ptr(), self.0) };
        o
    }
    #[inline(always)]
    fn min(self, o: V) -> V {
        V(unsafe { _mm256_min_ps(self.0, o.0) })
    }
    #[inline(always)]
    fn max(self, o: V) -> V {
        V(unsafe { _mm256_max_ps(self.0, o.0) })
    }
    #[inline(always)]
    fn piso(self) -> V {
        V(unsafe { _mm256_floor_ps(self.0) })
    }
    #[inline(always)]
    fn menor(self, o: V) -> V {
        V(unsafe { _mm256_cmp_ps::<_CMP_LT_OQ>(self.0, o.0) })
    }
    /// `sim` onde a máscara está acesa, `nao` no resto.
    #[inline(always)]
    fn escolhe(mascara: V, sim: V, nao: V) -> V {
        V(unsafe { _mm256_blendv_ps(nao.0, sim.0, mascara.0) })
    }
    #[inline(always)]
    fn soma(self) -> f32 {
        unsafe {
            let q = _mm_add_ps(_mm256_castps256_ps128(self.0), _mm256_extractf128_ps::<1>(self.0));
            let d = _mm_add_ps(q, _mm_movehl_ps(q, q));
            _mm_cvtss_f32(_mm_add_ss(d, _mm_shuffle_ps::<1>(d, d)))
        }
    }
    /// A tabela lida em cada posição (posições inteiras, dentro dela).
    #[inline(always)]
    fn tabela(self, t: &[f32; 16], maior_que_oito: bool) -> V {
        unsafe {
            let i = _mm256_cvttps_epi32(self.0);
            let baixo = _mm256_permutevar8x32_ps(_mm256_loadu_ps(t.as_ptr()), i);
            if !maior_que_oito {
                return V(baixo);
            }
            let alto = _mm256_permutevar8x32_ps(_mm256_loadu_ps(t.as_ptr().add(8)), i);
            V(_mm256_blendv_ps(baixo, alto, _mm256_castsi256_ps(_mm256_slli_epi32::<28>(i))))
        }
    }
}

/// Os texels do bloco, canal a canal, em duas metades de oito.
type Canais = [[V; 2]; 4];

/* ------------------------------------------------------------------ */
/* Os modos                                                           */
/* ------------------------------------------------------------------ */

/// Um dos modos do BC7 em que a cor inteira anda num índice só.
struct Modo {
    numero: u32,
    /// Em quantas regiões ele divide o bloco, e os bits que dizem qual das divisões.
    regioes: usize,
    bits_da_divisao: u32,
    /// Bits de cada canal da ponta, sem o de paridade.
    bits: u32,
    /// Uma paridade para as duas pontas da região, em vez de uma para cada.
    paridade_junta: bool,
    /// O canal inteiro vai gravado, sem bit de paridade.
    sem_paridade: bool,
    alfa: bool,
    bits_do_indice: u32,
    pesos: [f32; 16],
}

const fn pesos<const N: usize>(t: [i32; N]) -> [f32; 16] {
    let mut o = [0f32; 16];
    let mut i = 0;
    while i < N {
        o[i] = t[i] as f32 / 64.0;
        i += 1;
    }
    o
}
const MODO0: Modo = Modo { numero: 0, regioes: 3, bits_da_divisao: 4, bits: 4, paridade_junta: false, sem_paridade: false, alfa: false, bits_do_indice: 3, pesos: pesos(WEIGHTS3) };
const MODO1: Modo = Modo { numero: 1, regioes: 2, bits_da_divisao: 6, bits: 6, paridade_junta: true, sem_paridade: false, alfa: false, bits_do_indice: 3, pesos: pesos(WEIGHTS3) };
const MODO3: Modo = Modo { numero: 3, regioes: 2, bits_da_divisao: 6, bits: 7, paridade_junta: false, sem_paridade: false, alfa: false, bits_do_indice: 2, pesos: pesos(WEIGHTS2) };
const MODO6: Modo = Modo { numero: 6, regioes: 1, bits_da_divisao: 0, bits: 7, paridade_junta: false, sem_paridade: false, alfa: true, bits_do_indice: 4, pesos: pesos(WEIGHTS4) };
/// Uma das metades dos modos 4 e 5, que guardam o alfa à parte da cor: cada uma com as suas
/// pontas e os seus índices.
const fn metade(numero: u32, bits: u32, bits_do_indice: u32) -> Modo {
    let pesos = if bits_do_indice == 3 { pesos(WEIGHTS3) } else { pesos(WEIGHTS2) };
    Modo { numero, regioes: 1, bits_da_divisao: 0, bits, paridade_junta: false, sem_paridade: true, alfa: false, bits_do_indice, pesos }
}
/// A cor e o alfa do modo 5 e das duas formas do modo 4 (qual deles fica com o índice maior).
const SEPARADOS: [[Modo; 2]; 3] =
    [[metade(5, 7, 2), metade(5, 8, 2)], [metade(4, 5, 2), metade(4, 6, 3)], [metade(4, 5, 3), metade(4, 6, 2)]];
const MODO7: Modo = Modo { numero: 7, regioes: 2, bits_da_divisao: 6, bits: 5, paridade_junta: false, sem_paridade: false, alfa: true, bits_do_indice: 2, pesos: pesos(WEIGHTS2) };

/// As duas pontas de cada região, em 0..255: `[região][ponta][canal]`.
type Pontas = [[[f32; 4]; 2]; 3];

/// Os texels da segunda e da terceira região, acesos. O resto é da primeira.
type Regioes = [[V; 2]; 2];

/// O valor da região de cada texel, com `R` regiões.
#[inline(always)]
fn da_regiao<const R: usize>(r: &Regioes, h: usize, v: [f32; 3]) -> V {
    let mut o = V::um(v[0]);
    if R > 1 {
        o = V::escolhe(r[0][h], V::um(v[1]), o);
    }
    if R > 2 {
        o = V::escolhe(r[1][h], V::um(v[2]), o);
    }
    o
}

/// O bloco num modo, já quantizado.
#[derive(Clone, Copy)]
struct Tentativa {
    erro: f32,
    modo: &'static Modo,
    divisao: usize,
    /// O valor gravado de cada canal, com a paridade no bit de baixo.
    gravado: [[[u32; 4]; 2]; 3],
    indices: [V; 2],
}

/// Uma ponta no que o modo consegue guardar. A paridade é o bit de baixo de todos os canais
/// de uma vez: as duas são medidas, e fica a que erra menos.
#[inline(always)]
fn quantizar(modo: &Modo, p: &[[f32; 4]; 2]) -> ([[u32; 4]; 2], [[f32; 4]; 2]) {
    unsafe {
        let v = _mm256_loadu_ps(p.as_ptr() as *const f32);
        if modo.sem_paridade {
            let teto = ((1u32 << modo.bits) - 1) as f32;
            let q = _mm256_cvtps_epi32(_mm256_mul_ps(v, _mm256_set1_ps(teto / 255.0)));
            let sobe = _mm_cvtsi32_si128(8 - modo.bits as i32);
            let desce = _mm_cvtsi32_si128(2 * modo.bits as i32 - 8);
            let cheio = _mm256_cvtepi32_ps(_mm256_or_si256(_mm256_sll_epi32(q, sobe), _mm256_srl_epi32(q, desce)));
            let mut g = [[0u32; 4]; 2];
            let mut volta = [[0f32; 4]; 2];
            _mm256_storeu_si256(g.as_mut_ptr() as *mut __m256i, q);
            _mm256_storeu_ps(volta.as_mut_ptr() as *mut f32, cheio);
            return (g, volta);
        }
        let total = modo.bits + 1;
        let teto = ((1u32 << modo.bits) - 1) as f32;
        let escala = _mm256_set1_ps(((1u32 << total) - 1) as f32 / 255.0);
        let valem = if modo.alfa { _mm256_set1_ps(1.0) } else { _mm256_setr_ps(1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0) };
        let sobe = _mm_cvtsi32_si128(8 - total as i32);
        let desce = _mm_cvtsi32_si128(2 * total as i32 - 8);
        let tentar = |paridade: i32| {
            let x = _mm256_mul_ps(_mm256_sub_ps(_mm256_mul_ps(v, escala), _mm256_set1_ps(paridade as f32)), _mm256_set1_ps(0.5));
            let q = _mm256_cvtps_epi32(_mm256_min_ps(_mm256_max_ps(x, _mm256_setzero_ps()), _mm256_set1_ps(teto)));
            let g = _mm256_or_si256(_mm256_slli_epi32::<1>(q), _mm256_set1_epi32(paridade));
            let volta = _mm256_cvtepi32_ps(_mm256_or_si256(_mm256_sll_epi32(g, sobe), _mm256_srl_epi32(g, desce)));
            let d = _mm256_mul_ps(_mm256_sub_ps(volta, v), valem);
            let e = _mm256_mul_ps(d, d);
            let e = _mm256_hadd_ps(e, e);
            let e = _mm256_hadd_ps(e, e);
            (g, volta, _mm_cvtss_f32(_mm256_castps256_ps128(e)), _mm_cvtss_f32(_mm256_extractf128_ps::<1>(e)))
        };
        let (z, u) = (tentar(0), tentar(1));
        let (a, b) = if modo.paridade_junta {
            let um = u.2 + u.3 < z.2 + z.3;
            (um, um)
        } else {
            (u.2 < z.2, u.3 < z.3)
        };
        let qual = _mm256_set_m128i(_mm_set1_epi32(-(b as i32)), _mm_set1_epi32(-(a as i32)));
        let mut g = [[0u32; 4]; 2];
        let mut volta = [[0f32; 4]; 2];
        _mm256_storeu_si256(g.as_mut_ptr() as *mut __m256i, _mm256_blendv_epi8(z.0, u.0, qual));
        _mm256_storeu_ps(volta.as_mut_ptr() as *mut f32, _mm256_blendv_ps(z.1, u.1, _mm256_castsi256_ps(qual)));
        (g, volta)
    }
}

/// O índice que menos erra em cada texel, e o erro do bloco.
///
/// A posição do texel na reta entre as pontas dá os dois índices vizinhos; os dois são
/// reconstruídos com a conta da placa e o melhor fica.
#[inline(always)]
fn indices<const C: usize, const R: usize>(modo: &Modo, px: &Canais, regiao: &Regioes, volta: &Pontas) -> (f32, [V; 2]) {
    let ultimo = ((1u32 << modo.bits_do_indice) - 1) as f32;
    let mut inv = [0f32; 3];
    for s in 0..R {
        let mut d2 = 0f32;
        for c in 0..C {
            let d = volta[s][1][c] - volta[s][0][c];
            d2 += d * d;
        }
        inv[s] = if d2 > 0.0 { ultimo / d2 } else { 0.0 };
    }
    let quatro = modo.bits_do_indice == 4;
    let mut erro = V::um(0.0);
    let mut melhores = [V::um(0.0); 2];
    for h in 0..2 {
        let mut a = [V::um(0.0); C];
        let mut d = [V::um(0.0); C];
        let mut t = V::um(0.0);
        for c in 0..C {
            a[c] = da_regiao::<R>(regiao, h, [volta[0][0][c], volta[1][0][c], volta[2][0][c]]);
            d[c] = da_regiao::<R>(regiao, h, [volta[0][1][c], volta[1][1][c], volta[2][1][c]]) - a[c];
            t = t + (px[c][h] - a[c]) * d[c];
        }
        t = t * da_regiao::<R>(regiao, h, inv);
        let i0 = t.piso().max(V::um(0.0)).min(V::um(ultimo - 1.0));
        let i1 = i0 + V::um(1.0);
        let w0 = i0.tabela(&modo.pesos, quatro);
        let w1 = i1.tabela(&modo.pesos, quatro);
        let (mut e0, mut e1) = (V::um(0.0), V::um(0.0));
        for c in 0..C {
            let base = px[c][h] - a[c];
            let r0 = base - (d[c] * w0 + V::um(0.5)).piso();
            let r1 = base - (d[c] * w1 + V::um(0.5)).piso();
            e0 = e0 + r0 * r0;
            e1 = e1 + r1 * r1;
        }
        melhores[h] = V::escolhe(e1.menor(e0), i1, i0);
        erro = erro + e0.min(e1);
    }
    (erro.soma(), melhores)
}

/// A soma dos dezesseis, separada por região.
#[inline(always)]
fn por_regiao<const R: usize>(v: [V; 2], regiao: &Regioes) -> [f32; 3] {
    let mut o = [(v[0] + v[1]).soma(), 0.0, 0.0];
    for s in 1..R {
        o[s] = ((v[0] & regiao[s - 1][0]) + (v[1] & regiao[s - 1][1])).soma();
        o[0] -= o[s];
    }
    o
}

/// As pontas que, com estes índices, dão o menor erro (mínimos quadrados, região a região).
#[inline(always)]
fn ajustar<const C: usize, const R: usize>(modo: &Modo, px: &Canais, regiao: &Regioes, idx: &[V; 2], p: &Pontas) -> Pontas {
    let quatro = modo.bits_do_indice == 4;
    let w = [idx[0].tabela(&modo.pesos, quatro), idx[1].tabela(&modo.pesos, quatro)];
    let u = [V::um(1.0) - w[0], V::um(1.0) - w[1]];
    let aa = por_regiao::<R>([u[0] * u[0], u[1] * u[1]], regiao);
    let ab = por_regiao::<R>([u[0] * w[0], u[1] * w[1]], regiao);
    let bb = por_regiao::<R>([w[0] * w[0], w[1] * w[1]], regiao);
    let mut novo = *p;
    let mut inv = [0f32; 3];
    for s in 0..R {
        let det = aa[s] * bb[s] - ab[s] * ab[s];
        inv[s] = if det < 1e-3 { 0.0 } else { 1.0 / det };
    }
    for c in 0..C {
        let x = por_regiao::<R>([u[0] * px[c][0], u[1] * px[c][1]], regiao);
        let y = por_regiao::<R>([w[0] * px[c][0], w[1] * px[c][1]], regiao);
        for s in 0..R {
            if inv[s] != 0.0 {
                novo[s][0][c] = ((bb[s] * x[s] - ab[s] * y[s]) * inv[s]).clamp(0.0, 255.0);
                novo[s][1][c] = ((aa[s] * y[s] - ab[s] * x[s]) * inv[s]).clamp(0.0, 255.0);
            }
        }
    }
    novo
}

/// Mede o bloco neste modo, partindo destas pontas, e fica com o melhor de `voltas` ajustes.
#[inline(always)]
fn tentar<const C: usize, const R: usize>(modo: &'static Modo, px: &Canais, regiao: &Regioes, divisao: usize, inicio: &Pontas, voltas: usize, melhor: &mut Tentativa) {
    let mut p = *inicio;
    let mut meu = f32::MAX;
    for v in 0..=voltas {
        let mut gravado = [[[0u32; 4]; 2]; 3];
        let mut volta = [[[0f32; 4]; 2]; 3];
        for s in 0..R {
            (gravado[s], volta[s]) = quantizar(modo, &p[s]);
        }
        let (erro, idx) = indices::<C, R>(modo, px, regiao, &volta);
        if erro < melhor.erro {
            *melhor = Tentativa { erro, modo, divisao, gravado, indices: idx };
        }
        // Piorou ou empatou: outro ajuste andaria em círculo.
        if v == voltas || erro >= meu {
            return;
        }
        meu = erro;
        p = ajustar::<C, R>(modo, px, regiao, &idx, &p);
    }
}

/* ------------------------------------------------------------------ */
/* Onde dividir                                                       */
/* ------------------------------------------------------------------ */

/// As somas de um grupo de texels: cada canal, e cada produto de dois canais.
type Somas = [V; 2];
/// Onde está o produto dos canais `i` e `j` nas somas, com `C` canais.
const fn produto<const C: usize>(i: usize, j: usize) -> usize {
    let (i, j) = if i < j { (i, j) } else { (j, i) };
    C + i * C - i * (i + 1) / 2 + j
}

/// As somas de qualquer grupo de texels saem de quatro leituras: uma por linha do bloco, com
/// os dezesseis grupos possíveis dela já somados.
struct Grupos {
    linhas: [[Somas; 16]; 4],
    todos: Somas,
}

impl Grupos {
    #[inline(always)]
    fn novo<const C: usize>(texels: &[[u8; 4]; BLOCK_TEXELS]) -> Self {
        let nada = [V::um(0.0); 2];
        let mut linhas = [[nada; 16]; 4];
        for y in 0..4 {
            for x in 0..4 {
                let t = texels[y * 4 + x];
                let mut m = [0f32; 16];
                for i in 0..C {
                    m[i] = t[i] as f32;
                    for j in i..C {
                        m[produto::<C>(i, j)] = (t[i] as u32 * t[j] as u32) as f32;
                    }
                }
                let m = [V::de(m[..8].try_into().unwrap()), V::de(m[8..].try_into().unwrap())];
                for g in 0..1 << x {
                    let antes = linhas[y][g];
                    linhas[y][g | 1 << x] = [antes[0] + m[0], antes[1] + m[1]];
                }
            }
        }
        let mut g = Self { linhas, todos: nada };
        g.todos = g.de(0xFFFF);
        g
    }

    #[inline(always)]
    fn de(&self, texels: u16) -> Somas {
        let l = |y: usize| &self.linhas[y][(texels >> (y * 4)) as usize & 15];
        let (a, b, c, d) = (l(0), l(1), l(2), l(3));
        [(a[0] + b[0]) + (c[0] + d[0]), (a[1] + b[1]) + (c[1] + d[1])]
    }
}

/// A matriz de covariância de oito grupos de uma vez, e a quarta potência dela: é nela que a
/// direção em que as cores mais variam fica sozinha, sem depender de um chute inicial.
#[inline(always)]
fn espalhamento<const C: usize>(m: &[V; 16], n: V) -> ([[V; C]; C], [[V; C]; C]) {
    let inv = V::um(1.0) / n;
    let mut a = [[V::um(0.0); C]; C];
    for i in 0..C {
        for j in i..C {
            a[i][j] = m[produto::<C>(i, j)] - m[i] * m[j] * inv;
            a[j][i] = a[i][j];
        }
    }
    let quadrado = |a: &[[V; C]; C]| {
        let mut o = [[V::um(0.0); C]; C];
        for i in 0..C {
            for j in i..C {
                let mut s = a[i][0] * a[0][j];
                for k in 1..C {
                    s = s + a[i][k] * a[k][j];
                }
                o[i][j] = s;
                o[j][i] = s;
            }
        }
        o
    };
    (a, quadrado(&quadrado(&a)))
}

/// Quanto sobra de oito grupos depois da melhor reta por dentro de cada um.
#[inline(always)]
fn sobra<const C: usize>(m: &[V; 16], n: V) -> V {
    let (a, a4) = espalhamento::<C>(m, n);
    let (mut total, mut t4, mut t5) = (V::um(0.0), V::um(1e-6), V::um(0.0));
    for i in 0..C {
        total = total + a[i][i];
        t4 = t4 + a4[i][i];
        for j in 0..C {
            t5 = t5 + a[i][j] * a4[i][j];
        }
    }
    (total - t5 / t4).max(V::um(0.0))
}

#[inline(always)]
fn deitar(v: &[V; 8]) -> [V; 8] {
    unsafe {
        let p = |a: V, b: V| (_mm256_unpacklo_ps(a.0, b.0), _mm256_unpackhi_ps(a.0, b.0));
        let ((a0, a1), (a2, a3)) = (p(v[0], v[1]), p(v[2], v[3]));
        let ((a4, a5), (a6, a7)) = (p(v[4], v[5]), p(v[6], v[7]));
        let b = [
            _mm256_shuffle_ps::<0x44>(a0, a2),
            _mm256_shuffle_ps::<0xEE>(a0, a2),
            _mm256_shuffle_ps::<0x44>(a1, a3),
            _mm256_shuffle_ps::<0xEE>(a1, a3),
            _mm256_shuffle_ps::<0x44>(a4, a6),
            _mm256_shuffle_ps::<0xEE>(a4, a6),
            _mm256_shuffle_ps::<0x44>(a5, a7),
            _mm256_shuffle_ps::<0xEE>(a5, a7),
        ];
        let mut o = [V::um(0.0); 8];
        for i in 0..4 {
            o[i] = V(_mm256_permute2f128_ps::<0x20>(b[i], b[i + 4]));
            o[i + 4] = V(_mm256_permute2f128_ps::<0x31>(b[i], b[i + 4]));
        }
        o
    }
}

/// As divisões mais promissoras, da melhor para a pior, com o que sobra em cada uma.
#[inline(always)]
fn divisoes<const C: usize, const R: usize, const N: usize>(g: &Grupos, quantas: usize) -> [(f32, usize); N] {
    let mut melhores = [(f32::MAX, 0usize); N];
    let todos = [g.todos[0].solto(), g.todos[1].solto()];
    for base in (0..quantas).step_by(8) {
        let mut primeira = [V::um(0.0); 16];
        for i in 0..16 {
            primeira[i] = V::um(todos[i / 8][i % 8]);
        }
        let mut n0 = V::um(16.0);
        let mut resta = V::um(0.0);
        for r in 1..R {
            let mut baixo = [V::um(0.0); 8];
            let mut alto = [V::um(0.0); 8];
            let mut n = [0f32; 8];
            for k in 0..8 {
                let texels = if R == 2 { REGIOES[base + k] } else { REGIOES3[base + k][r - 1] };
                [baixo[k], alto[k]] = g.de(texels);
                n[k] = texels.count_ones() as f32;
            }
            let mut somas = [V::um(0.0); 16];
            somas[..8].copy_from_slice(&deitar(&baixo));
            somas[8..].copy_from_slice(&deitar(&alto));
            for i in 0..16 {
                primeira[i] = primeira[i] - somas[i];
            }
            let n = V::de(&n);
            n0 = n0 - n;
            resta = resta + sobra::<C>(&somas, n);
        }
        let s = (resta + sobra::<C>(&primeira, n0)).solto();
        for (k, e) in s.into_iter().enumerate() {
            if e < melhores[N - 1].0 {
                melhores[N - 1] = (e, base + k);
                let mut i = N - 1;
                while i > 0 && melhores[i].0 < melhores[i - 1].0 {
                    melhores.swap(i, i - 1);
                    i -= 1;
                }
            }
        }
    }
    melhores
}

/// Os dois extremos de cada região ao longo da direção em que as cores dela mais variam.
///
/// POR QUE NÃO A CAIXA ENVOLVENTE: pegar o mínimo e o máximo de cada canal é mais simples, mas
/// produz uma reta que não passa pelas cores do bloco quando elas variam em diagonal. Num
/// degradê de azul para laranja — céu de capa, exatamente — ela devolve os cantos do cubo, e a
/// reta entre eles passa longe do cinza por onde o degradê de fato anda.
#[inline(always)]
fn extremos<const C: usize, const R: usize>(g: &Grupos, px: &Canais, texels: [u16; 2], regiao: &Regioes) -> Pontas {
    // As regiões lado a lado: cada uma numa posição.
    let mut somas = [[0f32; 16]; 3];
    let mut n = [16f32, 1.0, 1.0];
    let mut resto = g.todos;
    let solta = |v: Somas, o: &mut [f32; 16]| {
        o[..8].copy_from_slice(&v[0].solto());
        o[8..].copy_from_slice(&v[1].solto());
    };
    for s in 1..R {
        let v = g.de(texels[s - 1]);
        resto = [resto[0] - v[0], resto[1] - v[1]];
        solta(v, &mut somas[s]);
        n[s] = texels[s - 1].count_ones() as f32;
        n[0] -= n[s];
    }
    solta(resto, &mut somas[0]);
    let junta = |v: [f32; 3]| V(unsafe { _mm256_setr_ps(v[0], v[1], v[2], 0.0, 0.0, 0.0, 0.0, 0.0) });
    let mut m = [V::um(0.0); 16];
    for i in 0..C + C * (C + 1) / 2 {
        m[i] = junta([somas[0][i], somas[1][i], somas[2][i]]);
    }
    let a4 = espalhamento::<C>(&m, V::um(1.0).max(junta(n))).1.map(|l| l.map(V::solto));
    let mut media = [[0f32; 3]; 4];
    let mut eixo = [[0f32; 3]; 4];
    for s in 0..R {
        let mut k = 0;
        for c in 0..C {
            media[c][s] = somas[s][c] / n[s];
            if a4[c][c][s] > a4[k][k][s] {
                k = c;
            }
        }
        // A coluna da maior diagonal já aponta para a direção dominante.
        let maior = a4[k][k][s];
        if maior > 1e-3 {
            let mut c2 = 0f32;
            for c in 0..C {
                eixo[c][s] = a4[k][c][s] / maior;
                c2 += eixo[c][s] * eixo[c][s];
            }
            let i = 1.0 / c2.sqrt();
            for c in 0..C {
                eixo[c][s] *= i;
            }
        }
    }
    let mut t = [V::um(0.0); 2];
    for h in 0..2 {
        for c in 0..C {
            t[h] = t[h] + (px[c][h] - da_regiao::<R>(regiao, h, media[c])) * da_regiao::<R>(regiao, h, eixo[c]);
        }
    }
    let grande = V::um(f32::MAX);
    let mut p = [[[255f32; 4]; 2]; 3];
    for s in 0..R {
        let (mut menor, mut maior) = (grande, V::um(f32::MIN));
        for h in 0..2 {
            let mut fora = V::um(0.0);
            for o in 0..R {
                if s == 0 && o > 0 {
                    fora = V::escolhe(regiao[o - 1][h], grande, fora);
                }
            }
            let (dentro_menor, dentro_maior) = if s == 0 {
                (t[h] + fora, t[h] - fora)
            } else {
                (V::escolhe(regiao[s - 1][h], t[h], grande), V::escolhe(regiao[s - 1][h], t[h], V::um(f32::MIN)))
            };
            menor = menor.min(dentro_menor);
            maior = maior.max(dentro_maior);
        }
        let menor = menor.solto().into_iter().fold(f32::MAX, f32::min);
        let maior = maior.solto().into_iter().fold(f32::MIN, f32::max);
        for c in 0..C {
            p[s][0][c] = (media[c][s] + eixo[c][s] * menor).clamp(0.0, 255.0);
            p[s][1][c] = (media[c][s] + eixo[c][s] * maior).clamp(0.0, 255.0);
        }
    }
    p
}

/* ------------------------------------------------------------------ */
/* Um bloco                                                           */
/* ------------------------------------------------------------------ */

fn encode_block(texels: &[[u8; 4]; BLOCK_TEXELS]) -> [u8; BLOCK_BYTES] {
    let cor = u32::from_le_bytes(texels[0]);
    let mut todas = u32::MAX;
    let mut iguais = true;
    for t in texels {
        let t = u32::from_le_bytes(*t);
        todas &= t;
        iguais &= t == cor;
    }
    if iguais {
        return cor_unica(texels[0]);
    }
    let mut px = [[V::um(0.0); 2]; 4];
    for (h, metade) in texels.chunks_exact(8).enumerate() {
        unsafe {
            let v = _mm256_loadu_si256(metade.as_ptr() as *const __m256i);
            let byte = _mm256_set1_epi32(255);
            px[0][h] = V(_mm256_cvtepi32_ps(_mm256_and_si256(v, byte)));
            px[1][h] = V(_mm256_cvtepi32_ps(_mm256_and_si256(_mm256_srli_epi32::<8>(v), byte)));
            px[2][h] = V(_mm256_cvtepi32_ps(_mm256_and_si256(_mm256_srli_epi32::<16>(v), byte)));
            px[3][h] = V(_mm256_cvtepi32_ps(_mm256_srli_epi32::<24>(v)));
        }
    }
    if todas >> 24 == 255 {
        dividir::<3>(texels, &px, &[&MODO1, &MODO3])
    } else {
        dividir::<4>(texels, &px, &[&MODO7])
    }
}

/// O modo 6, de uma reta só, e, onde ele não basta, as duas regiões.
///
/// POR QUE OS DOIS: o modo 6 tem dezesseis níveis numa reta e é o melhor em foto e degradê. Num
/// bloco com duas cores separadas, que é toda borda de letra e de logotipo, a reta única
/// mistura as duas; aí cada região ganha a sua reta.
#[inline(always)]
fn dividir<const C: usize>(texels: &[[u8; 4]; BLOCK_TEXELS], px: &Canais, modos: &[&'static Modo]) -> [u8; BLOCK_BYTES] {
    let g = Grupos::novo::<C>(texels);
    let inteiro = [[V::um(0.0); 2]; 2];
    let mut melhor = Tentativa { erro: f32::MAX, modo: &MODO6, divisao: 0, gravado: [[[0; 4]; 2]; 3], indices: inteiro[0] };
    // O alfa entra na conta do modo 6 mesmo no bloco opaco: a paridade dele é a das cores.
    tentar::<4, 1>(&MODO6, px, &inteiro, 0, &extremos::<C, 1>(&g, px, [0; 2], &inteiro), 1, &mut melhor);
    if melhor.erro > MODO6_BASTA {
        for (resta, divisao) in divisoes::<C, 2, TENTATIVAS>(&g, 64) {
            if resta >= melhor.erro {
                break;
            }
            let regiao = [mascara(REGIOES[divisao]), inteiro[0]];
            let p = extremos::<C, 2>(&g, px, [REGIOES[divisao], 0], &regiao);
            for modo in modos {
                tentar::<C, 2>(modo, px, &regiao, divisao, &p, 1, &mut melhor);
            }
        }
    }
    if C == 3 && melhor.erro > DUAS_BASTAM {
        for (resta, divisao) in divisoes::<C, 3, TENTATIVAS3>(&g, 16) {
            if resta >= melhor.erro {
                break;
            }
            let regiao = REGIOES3[divisao].map(mascara);
            let p = extremos::<C, 3>(&g, px, REGIOES3[divisao], &regiao);
            tentar::<C, 3>(&MODO0, px, &regiao, divisao, &p, 1, &mut melhor);
        }
    }
    if C == 4 && melhor.erro > MODO6_BASTA {
        if let Some(bloco) = separar(texels, px, melhor.erro) {
            return bloco;
        }
    }
    gravar(&melhor)
}

/// O alfa à parte da cor, se assim o bloco erra menos que `teto`.
///
/// É a borda de um logotipo sobre o vazio: a cor não muda e o alfa vai de 0 a 255, ou os dois
/// mudam cada um para um lado, e numa reta só um puxa o outro.
fn separar(texels: &[[u8; 4]; BLOCK_TEXELS], px: &Canais, teto: f32) -> Option<[u8; BLOCK_BYTES]> {
    let inteiro = [[V::um(0.0); 2]; 2];
    let cor = extremos::<3, 1>(&Grupos::novo::<3>(texels), px, [0; 2], &inteiro);
    let so_alfa: Canais = [px[3], inteiro[0], inteiro[0], inteiro[0]];
    let menor = texels.iter().map(|t| t[3]).min()? as f32;
    let maior = texels.iter().map(|t| t[3]).max()? as f32;
    let alfa = [[[menor; 4], [maior; 4]]; 3];
    let vazia = |modo| Tentativa { erro: f32::MAX, modo, divisao: 0, gravado: [[[0; 4]; 2]; 3], indices: inteiro[0] };
    let mut melhor = None;
    let mut erro = teto;
    for [modo_cor, modo_alfa] in &SEPARADOS {
        let mut c = vazia(modo_cor);
        tentar::<3, 1>(modo_cor, px, &inteiro, 0, &cor, 1, &mut c);
        if c.erro >= erro {
            continue;
        }
        let mut a = vazia(modo_alfa);
        tentar::<1, 1>(modo_alfa, &so_alfa, &inteiro, 0, &alfa, 2, &mut a);
        if c.erro + a.erro < erro {
            erro = c.erro + a.erro;
            melhor = Some((c, a));
        }
    }
    let (c, a) = melhor?;
    let mut bits = BitWriter::default();
    bits.put(1 << c.modo.numero, c.modo.numero + 1);
    // Rotação zero: o canal à parte é mesmo o alfa.
    bits.put(0, 2);
    if c.modo.numero == 4 {
        bits.put((c.modo.bits_do_indice == 3) as u32, 1);
    }
    let mut lados = [(c, [0u32; BLOCK_TEXELS]), (a, [0u32; BLOCK_TEXELS])];
    for (t, indices) in &mut lados {
        *indices = inteiros(&t.indices);
        let ultimo = (1u32 << t.modo.bits_do_indice) - 1;
        if indices[0] > ultimo / 2 {
            t.gravado[0].swap(0, 1);
            indices.iter_mut().for_each(|i| *i = ultimo - *i);
        }
    }
    for canal in 0..3 {
        for ponta in &lados[0].0.gravado[0] {
            bits.put(ponta[canal], c.modo.bits);
        }
    }
    for ponta in &lados[1].0.gravado[0] {
        bits.put(ponta[0], a.modo.bits);
    }
    // Os índices de dois bits vêm sempre primeiro.
    lados.sort_by_key(|(t, _)| t.modo.bits_do_indice);
    for (t, indices) in &lados {
        for (i, indice) in indices.iter().enumerate() {
            bits.put(*indice, t.modo.bits_do_indice - (i == 0) as u32);
        }
    }
    Some(bits.finish())
}

#[inline(always)]
fn inteiros(v: &[V; 2]) -> [u32; BLOCK_TEXELS] {
    let mut o = [0u32; BLOCK_TEXELS];
    unsafe {
        for h in 0..2 {
            _mm256_storeu_si256(o.as_mut_ptr().add(h * 8) as *mut __m256i, _mm256_cvttps_epi32(v[h].0));
        }
    }
    o
}

/// As regiões de uma divisão, texel a texel, e o primeiro índice de cada uma.
fn desenho(modo: &Modo, divisao: usize) -> ([u16; 2], [usize; 3]) {
    match modo.regioes {
        1 => ([0; 2], [0; 3]),
        2 => ([REGIOES[divisao], 0], [0, ANCORAS[divisao] as usize, 0]),
        _ => (REGIOES3[divisao], [0, ANCORAS3[divisao][0] as usize, ANCORAS3[divisao][1] as usize]),
    }
}

/// Os bits de uma divisão, acesos texel a texel.
#[inline(always)]
fn mascara(texels: u16) -> [V; 2] {
    unsafe {
        let bits = _mm256_setr_epi32(1, 2, 4, 8, 16, 32, 64, 128);
        let m = |v: i32| V(_mm256_castsi256_ps(_mm256_cmpeq_epi32(_mm256_and_si256(_mm256_set1_epi32(v), bits), bits)));
        [m(texels as i32 & 255), m(texels as i32 >> 8)]
    }
}

/// Monta os 128 bits do bloco.
///
/// A ÂNCORA: o primeiro índice de cada região é gravado sem o bit mais alto, que é
/// implicitamente zero. Quando ele não é, as pontas trocam de lugar e os índices se invertem:
/// a mesma cor por outro caminho.
fn gravar(t: &Tentativa) -> [u8; BLOCK_BYTES] {
    let modo = t.modo;
    let (regioes, ancoras) = desenho(modo, t.divisao);
    let ultimo = (1u32 << modo.bits_do_indice) - 1;
    let indices = inteiros(&t.indices);
    let mut gravado = t.gravado;
    let mut vira = [false; 3];
    for s in 0..modo.regioes {
        vira[s] = indices[ancoras[s]] > ultimo / 2;
        if vira[s] {
            gravado[s].swap(0, 1);
        }
    }

    let mut bits = BitWriter::default();
    bits.put(1 << modo.numero, modo.numero + 1);
    bits.put(t.divisao as u32, modo.bits_da_divisao);
    let gravado = &gravado[..modo.regioes];
    for c in 0..3 + modo.alfa as usize {
        for ponta in gravado.as_flattened() {
            bits.put(ponta[c] >> 1, modo.bits);
        }
    }
    for regiao in gravado {
        bits.put(regiao[0][0] & 1, 1);
        if !modo.paridade_junta {
            bits.put(regiao[1][0] & 1, 1);
        }
    }
    for (i, indice) in indices.iter().enumerate() {
        let s = (regioes[0] >> i & 1 | (regioes[1] >> i & 1) << 1) as usize;
        let indice = if vira[s] { ultimo - indice } else { *indice };
        bits.put(indice, modo.bits_do_indice - (i == ancoras[s]) as u32);
    }
    bits.finish()
}

/// Para cada valor, as duas pontas de sete bits que o dão exato no índice 1 do modo 5.
const EXATOS: [[u8; 2]; 256] = {
    let mut t = [[255u8; 2]; 256];
    let mut a = 0u32;
    while a < 128 {
        let mut b = a;
        while b < 128 && b < a + 4 {
            let (x, y) = (a << 1 | a >> 6, b << 1 | b >> 6);
            let v = (x * 43 + y * 21 + 32) >> 6;
            t[v as usize] = [a as u8, b as u8];
            b += 1;
        }
        a += 1;
    }
    t
};

/// O bloco de uma cor só volta exato, alfa junto: é o fundo liso, onde um degrau apareceria.
fn cor_unica(cor: [u8; 4]) -> [u8; BLOCK_BYTES] {
    let mut bits = BitWriter::default();
    bits.put(1 << 5, 6);
    bits.put(0, 2);
    for v in &cor[..3] {
        bits.put(EXATOS[*v as usize][0] as u32, 7);
        bits.put(EXATOS[*v as usize][1] as u32, 7);
    }
    bits.put(cor[3] as u32, 8);
    bits.put(cor[3] as u32, 8);
    // Todos os índices de cor em 1 (o primeiro tem um bit só); os do alfa ficam em zero.
    bits.put(0b0101_0101_0101_0101_0101_0101_0101_011, 31);
    bits.finish()
}

fn decode_block(block: &[u8]) -> [[u8; 4]; BLOCK_TEXELS] {
    let mut bits = BitReader::new(block);
    let numero = block[0].trailing_zeros();
    // Só estes modos são gerados aqui; qualquer outro é dado corrompido, e
    // devolver preto é melhor que interpretar lixo como cor.
    let nada = [[0, 0, 0, 255]; BLOCK_TEXELS];
    bits.get(numero + 1);
    let mistura = |a: u32, b: u32, w: i32| ((a * (64 - w as u32) + b * w as u32 + 32) >> 6) as u8;
    if numero == 4 || numero == 5 {
        bits.get(2);
        let forma = if numero == 5 { 0 } else { 1 + bits.get(1) as usize };
        let lados = &SEPARADOS[forma];
        let mut p = [[0u32; 4]; 2];
        for c in 0..4 {
            let largura = lados[c / 3].bits;
            for ponta in &mut p {
                let v = bits.get(largura);
                ponta[c] = v << (8 - largura) | v >> (2 * largura - 8);
            }
        }
        let mut out = nada;
        let ordem = if forma == 2 { [1, 0] } else { [0, 1] };
        for lado in ordem {
            let largura = lados[lado].bits_do_indice;
            for (i, texel) in out.iter_mut().enumerate() {
                let indice = bits.get(largura - (i == 0) as u32) as usize;
                let w = if largura == 3 { WEIGHTS3[indice] } else { WEIGHTS2[indice] };
                for c in if lado == 0 { 0..3 } else { 3..4 } {
                    texel[c] = mistura(p[0][c], p[1][c], w);
                }
            }
        }
        return out;
    }
    let Some(modo) = [&MODO0, &MODO1, &MODO3, &MODO6, &MODO7].into_iter().find(|m| m.numero == numero) else {
        return nada;
    };
    let divisao = bits.get(modo.bits_da_divisao) as usize;
    let (regioes, ancoras) = desenho(modo, divisao);
    let mut p = [[0u32; 4]; 6];
    let p = &mut p[..modo.regioes * 2];
    for c in 0..3 + modo.alfa as usize {
        for ponta in p.iter_mut() {
            ponta[c] = bits.get(modo.bits) << 1;
        }
    }
    for i in 0..p.len() {
        let paridade = if modo.paridade_junta && i % 2 == 1 { p[i - 1][0] & 1 } else { bits.get(1) };
        p[i].iter_mut().for_each(|v| *v |= paridade);
    }
    let total = modo.bits + 1;
    for ponta in p.iter_mut() {
        for v in ponta.iter_mut() {
            *v = *v << (8 - total) | *v >> (2 * total - 8);
        }
        if !modo.alfa {
            ponta[3] = 255;
        }
    }
    let mut out = nada;
    for (i, texel) in out.iter_mut().enumerate() {
        let s = (regioes[0] >> i & 1 | (regioes[1] >> i & 1) << 1) as usize;
        let indice = bits.get(modo.bits_do_indice - (i == ancoras[s]) as u32) as usize;
        let w = match modo.bits_do_indice {
            2 => WEIGHTS2[indice],
            3 => WEIGHTS3[indice],
            _ => WEIGHTS4[indice],
        };
        for c in 0..4 {
            texel[c] = mistura(p[s * 2][c], p[s * 2 + 1][c], w);
        }
    }
    out
}

/* ------------------------------------------------------------------ */
/* Bits                                                               */
/* ------------------------------------------------------------------ */

/// Escreve campos de largura arbitrária num bloco de 128 bits, do menos
/// significativo para o mais, que é a ordem da especificação.
#[derive(Default)]
struct BitWriter {
    bits: u128,
    position: u32,
}

impl BitWriter {
    #[inline(always)]
    fn put(&mut self, value: u32, width: u32) {
        self.bits |= (value as u128) << self.position;
        self.position += width;
    }

    fn finish(self) -> [u8; BLOCK_BYTES] {
        self.bits.to_le_bytes()
    }
}

struct BitReader(u128);

impl BitReader {
    fn new(block: &[u8]) -> Self {
        Self(u128::from_le_bytes(block[..16].try_into().unwrap()))
    }

    fn get(&mut self, width: u32) -> u32 {
        let value = (self.0 & ((1u128 << width) - 1)) as u32;
        self.0 >>= width;
        value
    }
}

/* ------------------------------------------------------------------ */
/* Qualidade                                                          */
/* ------------------------------------------------------------------ */

/// Relação sinal-ruído de pico, em decibéis.
///
/// É a régua padrão para comparar compressão com perda. Acima de 40 dB a
/// diferença para o original deixa de ser perceptível em conteúdo fotográfico;
/// abaixo de 35 dB começa a aparecer. O número existe aqui para que a escolha
/// de modo seja decidida por medição e não por impressão.
pub fn psnr(original: &[u8], reconstructed: &[u8]) -> f64 {
    assert_eq!(original.len(), reconstructed.len());

    let mut sum = 0f64;
    for (a, b) in original.iter().zip(reconstructed) {
        let delta = *a as f64 - *b as f64;
        sum += delta * delta;
    }

    let mse = sum / original.len() as f64;
    if mse == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (255.0f64 * 255.0 / mse).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma imagem sintética que se parece com capa: degradê em duas direções,
    /// mais um disco de cor forte e uma barra dura. O degradê exercita a
    /// interpolação, o disco exercita a direção principal, e a barra é o caso
    /// que o modo 6 tem mais dificuldade — está aí de propósito.
    fn cover_like(width: usize, height: usize) -> Vec<u8> {
        let mut out = vec![0u8; width * height * 4];
        let cx = width as f32 * 0.5;
        let cy = height as f32 * 0.35;
        let radius = width as f32 * 0.25;

        for y in 0..height {
            for x in 0..width {
                let fx = x as f32 / width as f32;
                let fy = y as f32 / height as f32;

                let mut r = (30.0 + fx * 90.0) as u8;
                let mut g = (40.0 + fy * 120.0) as u8;
                let mut b = (140.0 - fy * 90.0) as u8;

                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                if (dx * dx + dy * dy).sqrt() < radius {
                    r = 230;
                    g = 180;
                    b = 40;
                }
                if y > height * 4 / 5 {
                    r = 250;
                    g = 250;
                    b = 250;
                }

                let px = (y * width + x) * 4;
                out[px] = r;
                out[px + 1] = g;
                out[px + 2] = b;
                out[px + 3] = 255;
            }
        }
        out
    }

    #[test]
    fn tamanho_e_de_um_byte_por_pixel() {
        let image = cover_like(64, 96);
        let blocks = encode(&image, 64, 96);
        // Dezesseis bytes por bloco de dezesseis texels: exatamente 8 bits por
        // pixel, que é metade do RGBA e o dobro do BC1.
        assert_eq!(blocks.len(), 64 * 96);
    }

    #[test]
    fn qualidade_fica_na_faixa_imperceptivel() {
        let image = cover_like(128, 192);
        let blocks = encode(&image, 128, 192);
        let back = decode(&blocks, 128, 192);

        let quality = psnr(&image, &back);
        assert!(
            quality > 40.0,
            "qualidade caiu para {quality:.1} dB; abaixo de 40 a perda comeca a aparecer"
        );
    }

    #[test]
    fn cor_unica_volta_exata() {
        // Bloco de cor constante é o caso em que compressão nenhuma pode errar,
        // e é onde um erro de bit de paridade apareceria na hora.
        let image = vec![[90u8, 140, 200, 255]; 16 * 16]
            .into_iter()
            .flatten()
            .collect::<Vec<u8>>();
        let blocks = encode(&image, 16, 16);
        let back = decode(&blocks, 16, 16);

        for (original, reconstructed) in image.iter().zip(&back) {
            assert!(
                original.abs_diff(*reconstructed) <= 1,
                "cor constante saiu diferente: {original} contra {reconstructed}"
            );
        }
    }

    #[test]
    fn ida_e_volta_preserva_o_alfa_opaco() {
        let image = cover_like(32, 32);
        let back = decode(&encode(&image, 32, 32), 32, 32);
        for pixel in back.chunks_exact(4) {
            assert!(pixel[3] >= 254, "alfa opaco virou {}", pixel[3]);
        }
    }

    /// Blocos lidos por outro decodificador (o do `block_compression`, port do da Intel): os
    /// dois lados daqui errarem juntos não passa despercebido.
    #[test]
    fn cada_modo_se_le_como_manda_o_formato() {
        let blocos: [(u128, [u32; 16]); 7] = [
            (0x082f7e6fbf64c066822266822466a74d, [
                0xa51010ff, 0x771313ff, 0x291808ff, 0x2e2620ff, 0x571616ff, 0x391818ff, 0x2b1f14ff, 0x302d2bff,
                0x313131ff, 0x313131ff, 0x373535ff, 0x493f3fff, 0x544646ff, 0x5a4a4aff, 0x544646ff, 0x5a4a4aff,
            ]),
            (0x99ef9c78a08d48e1d05102536132d70e, [
                0x4a3d33ff, 0x5e4e42ff, 0x57483dff, 0x4c4038ff, 0x3c3128ff, 0x5e4e42ff, 0x605048ff, 0x4f423aff,
                0x352c23ff, 0x57483dff, 0x605048ff, 0x54473fff, 0x2e261eff, 0x4f423aff, 0x54473fff, 0x52453dff,
            ]),
            (0x86c6f8f23979fbeb775f3db7f6efd028, [
                0xe8ecf4ff, 0xe3e1e9ff, 0xdfdde5ff, 0xe8e6eeff, 0xe8ecf4ff, 0xdfdde5ff, 0xdfdde5ff, 0xe8e6eeff,
                0xeef2faff, 0xeceaf2ff, 0xe3e1e9ff, 0xe8e6eeff, 0xeef2faff, 0xeceaf2ff, 0xeceaf2ff, 0xe8e6eeff,
            ]),
            (0xe80600000001e1800003c03609800010, [
                0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000,
                0x00000000, 0x00000000, 0x00000000, 0x009cde67, 0x00000000, 0x00000000, 0x009cde44, 0x009cdef3,
            ]),
            (0x00000000aaaaaaaffffc489244909f20, [
                0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff,
                0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff, 0x3f2412ff,
            ]),
            (0x1133788a0003353effffbb673e5d7a40, [
                0xe9e5daff, 0xe9e5daff, 0xe9e5daff, 0xe9e5daff, 0xe9e5daff, 0xe9e5d9ff, 0xe9e5d9ff, 0xe9e5d9ff,
                0xeae6dbfe, 0xeae6dbfe, 0xeae6dbfe, 0xe9e5daff, 0xe9e5daff, 0xe9e5daff, 0xe9e5d9ff, 0xe9e5d9ff,
            ]),
            (0x34d77f723b2ffc00a700075000000980, [
                0x00a2e3fb, 0x0081b7fb, 0x040404ef, 0x030303d0, 0x0071a2fb, 0x040404ef, 0x040404ef, 0x030303d0,
                0x040404ef, 0x030303d0, 0x030303d0, 0x010101b1, 0x030303d0, 0x030303d0, 0x010101b1, 0x00000092,
            ]),
        ];
        for (bloco, cores) in blocos {
            let bloco = bloco.to_le_bytes();
            let lido = decode_block(&bloco).map(u32::from_be_bytes);
            assert_eq!(lido, cores, "modo {}", bloco[0].trailing_zeros());
        }
    }

    /// Letras: duas ou três cores bem separadas no mesmo bloco, com e sem alfa.
    fn letreiro(alfa: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 * 64 * 4);
        for y in 0..64usize {
            for x in 0..64usize {
                let traco = (x + y / 3) % 11 < 3 || y % 13 < 2;
                let contorno = (x + y / 3) % 11 == 3;
                out.extend_from_slice(&match (traco, contorno, alfa) {
                    (true, _, _) => [235, 40, 30, 255],
                    (_, true, _) => [250, 240, 90, 255],
                    (_, _, true) => [10, 20, 120, 0],
                    _ => [10, 20 + x as u8, 120, 255],
                });
            }
        }
        out
    }

    #[test]
    fn letra_sai_nitida() {
        // Só com o modo 6 davam 22,0 e 21,2 dB.
        for (alfa, minimo) in [(false, 38.0), (true, 33.0)] {
            let image = letreiro(alfa);
            let blocks = encode(&image, 64, 64);
            let quality = psnr(&image, &decode(&blocks, 64, 64));
            assert!(quality > minimo, "letra com alfa {alfa}: {quality:.1} dB");
        }
    }

    #[test]
    fn toda_cor_lisa_volta_exata() {
        for v in 0..=255u8 {
            let cor = [v, 255 - v, v ^ 0x55, v];
            assert_eq!(decode_block(&encode_block(&[cor; 16])), [cor; 16]);
        }
    }
}
