//! OS ARRANJOS DE JANELAS: em que pedaços uma tela se divide, e onde ficam as miniaturas deles na
//! paleta que aparece quando se arrasta uma janela para o alto da tela.
//!
//! Aqui só a conta, sem chamar o Windows: é o que dá para provar sem mexer em janela nenhuma. Quem
//! ouve o arrasto é `arrasto`, quem desenha é `arranjo_vidro` e quem move as janelas é `encaixe`.
use crate::smooth::{rect, Rect};
use windows::Win32::Foundation::{POINT, RECT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arranjo {
    /// Meio a meio.
    Duas,
    /// Dois terços e um terço.
    Principal,
    Tres,
    /// Uma metade, e a outra partida em duas.
    UmaEDuas,
    /// Um quarto de cada lado, a principal no meio.
    Centro,
    Grade,
}

pub const TODOS: [Arranjo; 6] = [Arranjo::Duas, Arranjo::Principal, Arranjo::Tres, Arranjo::UmaEDuas, Arranjo::Centro, Arranjo::Grade];

/// Um pedaço da tela, em doze avos: esquerda, topo, direita, pé.
type Parte = (i32, i32, i32, i32);

impl Arranjo {
    /// O primeiro é o da janela que está sendo arrumada: sempre o maior.
    fn partes(self) -> &'static [Parte] {
        match self {
            Arranjo::Duas => &[(0, 0, 6, 12), (6, 0, 12, 12)],
            Arranjo::Principal => &[(0, 0, 8, 12), (8, 0, 12, 12)],
            Arranjo::Tres => &[(0, 0, 4, 12), (4, 0, 8, 12), (8, 0, 12, 12)],
            Arranjo::UmaEDuas => &[(0, 0, 6, 12), (6, 0, 12, 6), (6, 6, 12, 12)],
            Arranjo::Centro => &[(3, 0, 9, 12), (0, 0, 3, 12), (9, 0, 12, 12)],
            Arranjo::Grade => &[(0, 0, 6, 6), (6, 0, 12, 6), (0, 6, 6, 12), (6, 6, 12, 12)],
        }
    }
    pub fn quantas(self) -> usize {
        self.partes().len()
    }
}

/// Os pedaços da área `t`. As beiras vizinhas são o mesmo número: nem fresta, nem um pixel por cima do
/// outro. Numa tela em pé, o que era lado a lado fica um em cima do outro.
pub fn zonas(t: RECT, a: Arranjo) -> Vec<RECT> {
    let (w, h) = (t.right - t.left, t.bottom - t.top);
    let em_pe = h > w;
    let x = |v: i32| t.left + (w as i64 * v as i64 / 12) as i32;
    let y = |v: i32| t.top + (h as i64 * v as i64 / 12) as i32;
    a.partes()
        .iter()
        .map(|&(e, c, d, b)| if em_pe { (c, e, b, d) } else { (e, c, d, b) })
        .map(|(e, c, d, b)| RECT { left: x(e), top: y(c), right: x(d), bottom: y(b) })
        .collect()
}

/// O arranjo seguinte para `n` janelas: só os que elas enchem. Com uma só, vale o lugar principal de
/// todos. Um passo depois do último volta ao primeiro.
pub fn seguinte(de: Option<Arranjo>, n: usize) -> Arranjo {
    let cabem: Vec<Arranjo> = TODOS.into_iter().filter(|a| n < 2 || a.quantas() <= n).collect();
    let i = de.and_then(|d| cabem.iter().position(|a| *a == d)).map_or(0, |i| (i + 1) % cabem.len());
    cabem[i]
}

/* ---------------- a paleta ---------------- */

/// Um pedaço que se pode escolher na paleta: o lugar na tela e o que ele vale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alvo {
    pub arranjo: Arranjo,
    pub zona: usize,
    pub r: RECT,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paleta {
    pub tudo: RECT,
    pub alvos: Vec<Alvo>,
}

pub fn dentro(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

/// A paleta no alto da área livre, no meio. `k`: a escala da tela (1 em 100%).
pub fn paleta(livre: RECT, k: f32) -> Paleta {
    let u = |v: f32| (v * k).round() as i32;
    let (w, h) = (livre.right - livre.left, livre.bottom - livre.top);
    // Tela em pé: miniatura em pé.
    let (mut mw, mh) = if h > w { (u(46.), u(74.)) } else { (u(104.), u(62.)) };
    let (vao, margem, fresta) = (u(12.), u(14.), u(3.).max(1));
    let n = TODOS.len() as i32;
    // Numa tela estreita, as miniaturas encolhem até caber.
    mw = mw.min((w - margem * 4 - vao * (n - 1)) / n).max(u(30.));
    let largura = mw * n + vao * (n - 1) + margem * 2;
    let left = livre.left + (w - largura) / 2;
    let top = livre.top + u(14.);
    let tudo = RECT { left, top, right: left + largura, bottom: top + mh + margem * 2 };
    let mut alvos = Vec::new();
    for (i, arranjo) in TODOS.into_iter().enumerate() {
        let x = left + margem + (mw + vao) * i as i32;
        let m = RECT { left: x, top: top + margem, right: x + mw, bottom: top + margem + mh };
        for (zona, z) in zonas_da_mini(m, livre, arranjo).into_iter().enumerate() {
            let beira = |a: i32, limite: i32, para: i32| if a == limite { a } else { a + para };
            let meia = (fresta + 1) / 2;
            let r = RECT { left: beira(z.left, m.left, meia), top: beira(z.top, m.top, meia), right: beira(z.right, m.right, -meia), bottom: beira(z.bottom, m.bottom, -meia) };
            alvos.push(Alvo { arranjo, zona, r });
        }
    }
    Paleta { tudo, alvos }
}

/// A miniatura se divide como a tela, mesmo que ela mesma não seja em pé.
fn zonas_da_mini(m: RECT, livre: RECT, a: Arranjo) -> Vec<RECT> {
    let em_pe = livre.bottom - livre.top > livre.right - livre.left;
    let (w, h) = (m.right - m.left, m.bottom - m.top);
    a.partes()
        .iter()
        .map(|&(e, c, d, b)| if em_pe { (c, e, b, d) } else { (e, c, d, b) })
        .map(|(e, c, d, b)| RECT { left: m.left + w * e / 12, top: m.top + h * c / 12, right: m.left + w * d / 12, bottom: m.top + h * b / 12 })
        .collect()
}

/// A paleta deve estar à vista? Aparece com o cursor chegando ao alto da tela, perto do meio, e só vai
/// embora quando ele se afasta de verdade. Os cantos e os lados são de `na_borda`.
pub fn a_vista(ja: bool, c: POINT, p: &Paleta, livre: RECT, k: f32) -> bool {
    let u = |v: f32| (v * k).round() as i32;
    let (lado, baixo) = if ja { (u(140.), u(150.)) } else { (u(40.), u(46.)) };
    c.y >= livre.top - u(8.) && c.y < p.tudo.bottom + baixo && c.x >= p.tudo.left - lado && c.x < p.tudo.right + lado
}

/// O cursor encostou na beira da tela com uma janela na mão: onde ela vai cair. Perto de um canto, o quarto; nos
/// lados, a metade; no alto, a tela toda.
pub fn na_borda(tudo: RECT, c: POINT, k: f32) -> Option<crate::encaixe::Lugar> {
    use crate::encaixe::Lugar::*;
    let u = |v: f32| (v * k).round() as i32;
    let (beira, canto) = (u(3.).max(2), u(110.));
    let (esq, dir) = (c.x < tudo.left + beira, c.x >= tudo.right - beira);
    let (alto, baixo) = (c.y < tudo.top + canto, c.y >= tudo.bottom - canto);
    Some(match () {
        _ if !dentro(&tudo, c) => return None,
        _ if esq && alto => CimaEsquerda,
        _ if esq && baixo => BaixoEsquerda,
        _ if esq => Esquerda,
        _ if dir && alto => CimaDireita,
        _ if dir && baixo => BaixoDireita,
        _ if dir => Direita,
        _ if c.y < tudo.top + beira => Cheia,
        _ => return None,
    })
}

/// O pedaço debaixo do cursor. No vão entre dois do mesmo arranjo, vale o mais perto; fora da paleta, nada.
pub fn alvo_em(p: &Paleta, c: POINT) -> Option<Alvo> {
    if !dentro(&p.tudo, c) {
        return None;
    }
    let longe = |r: &RECT| (r.left - c.x).max(c.x - r.right + 1).max(0).max((r.top - c.y).max(c.y - r.bottom + 1).max(0));
    p.alvos.iter().min_by_key(|a| longe(&a.r)).filter(|a| longe(&a.r) <= (p.tudo.bottom - p.tudo.top) / 12).copied()
}

/* ---------------- os pedaços que sobraram ---------------- */

/// Os pedaços do arranjo que ainda não têm janela: nem a `usada`, nem os que uma já encaixada cobre.
pub fn vazias(livre: RECT, a: Arranjo, usada: usize, ocupadas: &[RECT]) -> Vec<RECT> {
    let area = |r: &RECT| (r.right - r.left).max(0) as i64 * (r.bottom - r.top).max(0) as i64;
    let comum = |a: &RECT, b: &RECT| {
        let r = RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) };
        if r.right > r.left { area(&r) } else { 0 }
    };
    zonas(livre, a).into_iter().enumerate().filter(|(i, z)| *i != usada && !ocupadas.iter().any(|o| comum(z, o) * 2 > area(z))).map(|(_, z)| z).collect()
}

/// A altura do nome embaixo da miniatura.
pub const NOME: f32 = 26.;

/// `n` cartões em `area`: o número de colunas que os deixa maiores, no meio dela. Se nem assim dá para ver
/// alguma coisa, vêm menos que os pedidos.
pub fn cartoes(area: Rect, n: usize, k: f32) -> Vec<Rect> {
    let vao = (10. * k).round();
    for n in (1..=n).rev() {
        let cabe = |c: usize| {
            let l = n.div_ceil(c);
            let (w, h) = ((area.w - vao * (c - 1) as f32) / c as f32, (area.h - vao * (l - 1) as f32) / l as f32);
            // A miniatura tem a forma de uma tela, e o nome fica embaixo.
            w.min((h - NOME * k) * 1.6).min(360. * k)
        };
        let (c, w) = (1..=n).map(|c| (c, cabe(c))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((1, 0.));
        if w < 96. * k && n > 1 {
            continue;
        }
        if w < 40. * k {
            break;
        }
        let (w, h, l) = (w.floor(), (w / 1.6 + NOME * k).floor(), n.div_ceil(c));
        let y0 = area.y + ((area.h - h * l as f32 - vao * (l - 1) as f32) / 2.).floor();
        return (0..n)
            .map(|i| {
                // A última fileira pode ter menos: também no meio.
                let nesta = if i / c == l - 1 { n - c * (l - 1) } else { c };
                let x0 = area.x + ((area.w - w * nesta as f32 - vao * (nesta - 1) as f32) / 2.).floor();
                rect(x0 + (w + vao) * (i % c) as f32, y0 + (h + vao) * (i / c) as f32, w, h)
            })
            .collect();
    }
    Vec::new()
}

/// O cartão mais perto nesta direção; sem nenhum, continua no de agora. Sem foco, o primeiro.
pub fn cartao_ao_lado(v: &[Rect], de: Option<usize>, para: (i32, i32)) -> Option<usize> {
    let Some((i, a)) = de.and_then(|i| v.get(i).map(|a| (i, a))) else { return (!v.is_empty()).then_some(0) };
    let mut melhor = (f32::MAX, i);
    for (j, b) in v.iter().enumerate() {
        let (dx, dy) = (b.cx() - a.cx(), b.cy() - a.cy());
        let (frente, lado) = if para.0 != 0 { (dx * para.0 as f32, dy.abs()) } else { (dy * para.1 as f32, dx.abs()) };
        if frente > 1. && frente + lado * 3. < melhor.0 {
            melhor = (frente + lado * 3., j);
        }
    }
    Some(melhor.1)
}

/* ---------------- a divisa ---------------- */

/// Quanto duas beiras podem diferir e ainda ser a mesma.
const FOLGA: i32 = 3;

/// A janela `qual` foi esticada pela beira, de `lugares[qual]` para `depois`. As vizinhas que encostavam
/// nela acompanham, para não abrir buraco nem ficar uma por cima da outra. Devolve quem muda e para onde.
/// Se alguma ficaria menor que `minimo`, nada muda.
pub fn acompanhar(lugares: &[RECT], qual: usize, depois: RECT, minimo: i32) -> Vec<(usize, RECT)> {
    let Some(&antes) = lugares.get(qual) else { return Vec::new() };
    let mut novas: Vec<RECT> = lugares.to_vec();
    for (de, para, deitada) in [(antes.left, depois.left, false), (antes.right, depois.right, false), (antes.top, depois.top, true), (antes.bottom, depois.bottom, true)] {
        if (de - para).abs() <= FOLGA {
            continue;
        }
        // Só as beiras desta linha, vistas como (começo, fim) na direção da linha.
        let perto = |v: i32| (v - de).abs() <= FOLGA;
        let faixa = |r: &RECT| if deitada { (r.left, r.right) } else { (r.top, r.bottom) };
        let beira = |r: &RECT| match if deitada { (perto(r.top), perto(r.bottom)) } else { (perto(r.left), perto(r.right)) } {
            (true, false) => Some(false),
            (false, true) => Some(true),
            _ => None,
        };
        let Some(minha) = beira(&antes) else { continue };
        let mut presas = vec![(qual, minha)];
        let mut i = 0;
        // Quem encosta na linha do outro lado de alguém que já anda, anda junto; e assim por diante.
        while i < presas.len() {
            let (quem, lado) = presas[i];
            let (a, b) = faixa(&lugares[quem]);
            for (j, r) in lugares.iter().enumerate() {
                let (c, d) = faixa(r);
                if beira(r) == Some(!lado) && a.max(c) + FOLGA < b.min(d) && !presas.iter().any(|p| p.0 == j) {
                    presas.push((j, !lado));
                }
            }
            i += 1;
        }
        for &(j, fim) in presas.iter().skip(1) {
            let r = &mut novas[j];
            *match (deitada, fim) {
                (false, false) => &mut r.left,
                (false, true) => &mut r.right,
                (true, false) => &mut r.top,
                (true, true) => &mut r.bottom,
            } = para;
        }
    }
    let mudou: Vec<(usize, RECT)> = novas.into_iter().enumerate().filter(|(j, r)| *j != qual && *r != lugares[*j]).collect();
    if mudou.iter().any(|(_, r)| r.right - r.left < minimo || r.bottom - r.top < minimo) {
        return Vec::new();
    }
    mudou
}

#[cfg(test)]
mod tests {
    use super::*;
    const fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }
    const TV: RECT = r(0, 0, 3840, 2100);

    #[test]
    fn os_pedacos_enchem_a_tela_sem_fresta_nem_sobra() {
        for t in [TV, r(-1919, 37, 1, 1080), r(3840, -300, 4920, 1620), r(0, 0, 1367, 769)] {
            for a in TODOS {
                let z = zonas(t, a);
                assert_eq!(z.len(), a.quantas());
                let area = |r: &RECT| (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
                assert_eq!(z.iter().map(area).sum::<i64>(), area(&t), "{a:?} em {t:?}");
                for (i, p) in z.iter().enumerate() {
                    assert!(p.left >= t.left && p.top >= t.top && p.right <= t.right && p.bottom <= t.bottom);
                    assert!(z.iter().skip(i + 1).all(|q| p.right <= q.left || q.right <= p.left || p.bottom <= q.top || q.bottom <= p.top), "{a:?}: um por cima do outro");
                    // O primeiro é o da janela arrumada: nenhum é (sensivelmente) maior.
                    assert!(area(&z[0]) + area(&t) / 100 >= area(p));
                }
            }
        }
        // A tela em pé empilha.
        let em_pe = zonas(r(0, 0, 1080, 1920), Arranjo::Duas);
        assert_eq!(em_pe, [r(0, 0, 1080, 960), r(0, 960, 1080, 1920)]);
    }

    #[test]
    fn so_entram_os_arranjos_que_as_janelas_enchem() {
        let volta = |n: usize| {
            let mut v = vec![seguinte(None, n)];
            while v.len() < 10 {
                let p = seguinte(v.last().copied(), n);
                if p == v[0] {
                    break;
                }
                v.push(p);
            }
            v
        };
        assert_eq!(volta(1), TODOS);
        assert_eq!(volta(2), [Arranjo::Duas, Arranjo::Principal]);
        assert_eq!(volta(3), [Arranjo::Duas, Arranjo::Principal, Arranjo::Tres, Arranjo::UmaEDuas, Arranjo::Centro]);
        assert_eq!(volta(9), TODOS);
        // O arranjo de quatro com uma janela a menos: recomeça.
        assert_eq!(seguinte(Some(Arranjo::Grade), 2), Arranjo::Duas);
    }

    #[test]
    fn a_paleta_cabe_no_alto_e_o_cursor_acha_o_pedaco() {
        for (t, k) in [(TV, 2.), (r(0, 0, 1920, 1040), 1.), (r(-1080, 0, 0, 1920), 1.), (r(0, 0, 1280, 720), 1.5)] {
            let p = paleta(t, k);
            assert!(p.tudo.left >= t.left && p.tudo.right <= t.right && p.tudo.top > t.top && p.tudo.bottom < t.bottom, "{t:?}");
            assert_eq!(p.alvos.len(), TODOS.iter().map(|a| a.quantas()).sum::<usize>());
            for a in &p.alvos {
                assert!(a.r.right > a.r.left && a.r.bottom > a.r.top);
                let meio = POINT { x: (a.r.left + a.r.right) / 2, y: (a.r.top + a.r.bottom) / 2 };
                assert_eq!(alvo_em(&p, meio), Some(*a));
            }
            assert_eq!(alvo_em(&p, POINT { x: p.tudo.left - 1, y: p.tudo.top + 5 }), None);
        }
    }

    #[test]
    fn a_paleta_nao_pisca_na_beira_e_deixa_os_cantos_para_o_windows() {
        let p = paleta(TV, 2.);
        let em = |x: i32, y: i32, ja: bool| a_vista(ja, POINT { x, y }, &p, TV, 2.);
        assert!(em(1920, 0, false) && em(1920, p.tudo.bottom + 60, false));
        assert!(!em(1920, p.tudo.bottom + 200, false) && em(1920, p.tudo.bottom + 200, true));
        assert!(!em(1920, p.tudo.bottom + 400, true));
        assert!(!em(0, 0, true) && !em(3839, 0, true) && !em(1920, 1500, false));
    }

    #[test]
    fn a_vizinha_acompanha_a_divisa() {
        let z = zonas(TV, Arranjo::UmaEDuas);
        // A grande encolhe: as duas da direita crescem.
        assert_eq!(acompanhar(&z, 0, r(0, 0, 1500, 2100), 200), [(1, r(1500, 0, 3840, 1050)), (2, r(1500, 1050, 3840, 2100))]);
        // Uma das pequenas puxa a divisa: a grande acompanha, e a outra pequena vai com ela.
        assert_eq!(acompanhar(&z, 1, r(2000, 0, 3840, 1050), 200), [(0, r(0, 0, 2000, 2100)), (2, r(2000, 1050, 3840, 2100))]);
        // A divisa deitada só mexe nas duas pequenas.
        assert_eq!(acompanhar(&z, 1, r(1920, 0, 3840, 700), 200), [(2, r(1920, 700, 3840, 2100))]);
        // Na grade, a linha de cima não puxa a de baixo.
        let g = zonas(TV, Arranjo::Grade);
        assert_eq!(acompanhar(&g, 0, r(0, 0, 2500, 1050), 200), [(1, r(2500, 0, 3840, 1050))]);
        // A quina mexe nas duas direções.
        assert_eq!(acompanhar(&g, 0, r(0, 0, 2500, 900), 200), [(1, r(2500, 0, 3840, 1050)), (2, r(0, 900, 1920, 2100))]);
    }

    #[test]
    fn so_pergunta_pelo_pedaco_vazio() {
        let z = zonas(TV, Arranjo::UmaEDuas);
        assert_eq!(vazias(TV, Arranjo::UmaEDuas, 0, &[]), z[1..]);
        assert_eq!(vazias(TV, Arranjo::UmaEDuas, 1, &[]), [z[0], z[2]]);
        // Um já encaixado ali, mesmo que a divisa tenha andado; um encostado de leve não conta.
        assert_eq!(vazias(TV, Arranjo::UmaEDuas, 0, &[r(1800, 0, 3840, 1000)]), [z[2]]);
        assert_eq!(vazias(TV, Arranjo::Duas, 0, &[r(0, 0, 2100, 2100)]), [r(1920, 0, 3840, 2100)]);
        // Uma janela que cobre os dois pedaços da direita: nada a perguntar.
        assert!(vazias(TV, Arranjo::UmaEDuas, 0, &[r(1920, 0, 3840, 2100)]).is_empty());
    }

    #[test]
    fn os_cartoes_cabem_sem_se_tocar() {
        for (area, k) in [(rect(20., 90., 1880., 1980.), 2.), (rect(12., 50., 600., 940.), 1.), (rect(12., 50., 900., 420.), 1.), (rect(0., 0., 300., 200.), 1.)] {
            for n in 1..=9 {
                let v = cartoes(area, n, k);
                assert!(!v.is_empty() && v.len() <= n, "{area:?} {n}");
                for (i, a) in v.iter().enumerate() {
                    assert!(a.x >= area.x && a.y >= area.y && a.right() <= area.right() + 0.1 && a.bottom() <= area.bottom() + 0.1, "{area:?} {n}: {a:?}");
                    assert!(v[..i].iter().all(|b| a.x >= b.right() || b.x >= a.right() || a.y >= b.bottom() || b.y >= a.bottom()));
                }
            }
        }
        assert_eq!(cartoes(rect(20., 90., 1880., 1980.), 9, 2.).len(), 9);
        assert!(cartoes(rect(0., 0., 30., 30.), 3, 1.).is_empty(), "sem espaço nenhum");
        assert!(cartoes(rect(0., 0., 900., 900.), 0, 1.).is_empty());
    }

    #[test]
    fn as_setas_andam_pelos_cartoes_e_param_na_beira() {
        // Três em cima, dois embaixo.
        let v: Vec<Rect> = [(0., 0.), (110., 0.), (220., 0.), (55., 90.), (165., 90.)].map(|(x, y)| rect(x, y, 100., 80.)).to_vec();
        assert_eq!(cartao_ao_lado(&v, None, (1, 0)), Some(0));
        assert_eq!(cartao_ao_lado(&v, Some(0), (1, 0)), Some(1));
        assert_eq!(cartao_ao_lado(&v, Some(2), (1, 0)), Some(2));
        assert_eq!(cartao_ao_lado(&v, Some(0), (0, 1)), Some(3));
        assert_eq!(cartao_ao_lado(&v, Some(4), (0, -1)), Some(1));
        assert_eq!(cartao_ao_lado(&[], Some(3), (0, 1)), None);
    }

    #[test]
    fn a_vizinha_nunca_some_e_quem_nao_encosta_fica() {
        let z = zonas(TV, Arranjo::Duas);
        assert!(acompanhar(&z, 0, r(0, 0, 3800, 2100), 200).is_empty(), "a outra ficaria com 40 px");
        assert!(acompanhar(&z, 0, z[0], 200).is_empty());
        assert!(acompanhar(&[z[0], r(2500, 0, 3000, 900)], 0, r(0, 0, 1500, 2100), 200).is_empty());
        assert!(acompanhar(&z, 9, z[0], 200).is_empty());
    }
}
