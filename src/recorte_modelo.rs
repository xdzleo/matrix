//! O que o recorte faz com cada gesto, sem nada do Windows: ver `recorte`.
use crate::input::Direction;
use crate::recorte_imagem::cruza;
use windows::Win32::Foundation::RECT;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Modo {
    #[default]
    Retangulo,
    Janela,
    Tela,
}

pub const MODOS: [Modo; 3] = [Modo::Retangulo, Modo::Janela, Modo::Tela];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesto {
    Mover(i32, i32),
    Apertar(i32, i32),
    Soltar(i32, i32),
    /// As setas e o direcional: tantos pontos, ou a vizinha para aquele lado.
    Andar(Direction, i32),
    /// O analógico.
    Deslizar(i32, i32),
    /// Enter, ou o A.
    Confirmar,
    /// Esc, o B ou o botão direito.
    Voltar,
    Modo(Modo),
    OutroModo(i32),
    Salvar,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fim {
    Continua,
    Pronto(RECT),
    Cancelado,
}

/// Uma tela, e quanto o Windows aumenta tudo nela.
#[derive(Clone, Copy, Debug)]
pub struct Tela {
    pub r: RECT,
    pub escala: f32,
}

pub struct Modelo {
    pub telas: Vec<Tela>,
    /// Da mais à frente para a mais ao fundo.
    pub janelas: Vec<RECT>,
    pub modo: Modo,
    pub cursor: (i32, i32),
    pub ancora: Option<(i32, i32)>,
    /// A janela ou a tela que as setas escolheram: vale até o mouse andar.
    pub escolhida: Option<usize>,
    pub salvar: bool,
    /// A última mão foi o teclado ou o controle: a mira aparece desenhada.
    pub sem_mouse: bool,
}

pub enum Botao {
    Modo(Modo),
    Salvar,
    Sair,
}

pub const BOTOES: usize = 5;

pub fn botao(i: usize) -> Botao {
    match i {
        0..=2 => Botao::Modo(MODOS[i]),
        3 => Botao::Salvar,
        _ => Botao::Sair,
    }
}

/// Os botões no alto da tela, no meio.
pub fn botoes(t: Tela) -> [RECT; BOTOES] {
    let p = |v: f32| (v * t.escala).round() as i32;
    let larguras = [p(116.0), p(96.0), p(82.0), p(176.0), p(44.0)];
    let vao = p(4.0);
    let total: i32 = larguras.iter().sum::<i32>() + vao * (BOTOES as i32 - 1);
    let (mut x, y) = ((t.r.left + t.r.right - total) / 2, t.r.top + p(28.0));
    larguras.map(|w| {
        let r = RECT { left: x, top: y, right: x + w, bottom: y + p(40.0) };
        x += w + vao;
        r
    })
}

fn dentro(r: &RECT, (x, y): (i32, i32)) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

impl Modelo {
    pub fn novo(telas: Vec<Tela>, janelas: Vec<RECT>, cursor: (i32, i32)) -> Self {
        // A parte da janela que está fora das telas não tem imagem.
        let tudo = envolve(telas.iter().map(|t| t.r));
        let mut a_vista: Vec<RECT> = Vec::new();
        for j in janelas.into_iter().filter_map(|j| cruza(j, tudo)) {
            // Uma inteira atrás de outra não aparece na foto.
            if !a_vista.iter().any(|f| cruza(*f, j) == Some(j)) {
                a_vista.push(j);
            }
        }
        let mut m = Self { telas, janelas: a_vista, modo: Modo::default(), cursor, ancora: None, escolhida: None, salvar: false, sem_mouse: false };
        m.cursor = m.preso(cursor);
        m
    }

    /// O ponto mais perto que está numa tela.
    fn preso(&self, (x, y): (i32, i32)) -> (i32, i32) {
        self.telas.iter().map(|t| (x.clamp(t.r.left, t.r.right - 1), y.clamp(t.r.top, t.r.bottom - 1)))
            .min_by_key(|p| (p.0 as i64 - x as i64).pow(2) + (p.1 as i64 - y as i64).pow(2)).unwrap_or((x, y))
    }

    pub fn tela_do_cursor(&self) -> usize {
        self.telas.iter().position(|t| dentro(&t.r, self.cursor)).unwrap_or(0)
    }

    fn lista(&self) -> Vec<RECT> {
        if self.modo == Modo::Janela { self.janelas.clone() } else { self.telas.iter().map(|t| t.r).collect() }
    }

    fn alvo(&self) -> Option<usize> {
        self.escolhida.or_else(|| self.lista().iter().position(|r| dentro(r, self.cursor)))
    }

    /// O que sairia agora.
    pub fn selecao(&self) -> Option<RECT> {
        if self.modo != Modo::Retangulo {
            return self.alvo().and_then(|i| self.lista().get(i).copied());
        }
        let ((ax, ay), (cx, cy)) = (self.ancora?, self.cursor);
        // Os dois pontos contam: do canto ao canto, a tela inteira.
        Some(RECT { left: ax.min(cx), top: ay.min(cy), right: ax.max(cx) + 1, bottom: ay.max(cy) + 1 })
    }

    pub fn botao_em(&self, p: (i32, i32)) -> Option<usize> {
        // Puxando um retângulo por cima deles, eles não atrapalham.
        if self.ancora.is_some() {
            return None;
        }
        botoes(*self.telas.get(self.tela_do_cursor())?).iter().position(|r| dentro(r, p))
    }

    fn mudar(&mut self, m: Modo) {
        (self.modo, self.ancora, self.escolhida) = (m, None, None);
    }

    fn acabar(&self) -> Fim {
        // Um clique sem puxar não é um recorte.
        match self.selecao() {
            Some(r) if r.right - r.left > 2 && r.bottom - r.top > 2 => Fim::Pronto(r),
            _ => Fim::Continua,
        }
    }

    pub fn gesto(&mut self, g: Gesto) -> Fim {
        match g {
            Gesto::Mover(x, y) => {
                self.cursor = self.preso((x, y));
                (self.escolhida, self.sem_mouse) = (None, false);
            }
            Gesto::Apertar(x, y) => {
                self.gesto(Gesto::Mover(x, y));
                match self.botao_em((x, y)).map(botao) {
                    Some(Botao::Modo(m)) => self.mudar(m),
                    Some(Botao::Salvar) => self.salvar = !self.salvar,
                    Some(Botao::Sair) => return Fim::Cancelado,
                    None if self.modo == Modo::Retangulo => self.ancora = Some(self.cursor),
                    None => return self.acabar(),
                }
            }
            Gesto::Soltar(x, y) => {
                self.gesto(Gesto::Mover(x, y));
                if self.modo == Modo::Retangulo {
                    let f = self.acabar();
                    self.ancora = None;
                    return f;
                }
            }
            Gesto::Deslizar(dx, dy) => {
                self.cursor = self.preso((self.cursor.0 + dx, self.cursor.1 + dy));
                (self.escolhida, self.sem_mouse) = (None, true);
            }
            Gesto::Andar(d, quanto) => {
                self.sem_mouse = true;
                if self.modo == Modo::Retangulo {
                    let (dx, dy) = passo(d);
                    self.cursor = self.preso((self.cursor.0 + dx * quanto, self.cursor.1 + dy * quanto));
                } else {
                    let l = self.lista();
                    self.escolhida = match self.alvo() {
                        Some(i) => vizinha(&l, i, d).or(Some(i)),
                        None => (!l.is_empty()).then_some(0),
                    };
                }
            }
            Gesto::Confirmar => {
                self.sem_mouse = true;
                if self.modo == Modo::Retangulo && self.ancora.is_none() {
                    self.ancora = Some(self.cursor);
                } else {
                    return self.acabar();
                }
            }
            Gesto::Voltar if self.ancora.take().is_some() => {}
            Gesto::Voltar => return Fim::Cancelado,
            Gesto::Modo(m) => self.mudar(m),
            Gesto::OutroModo(n) => {
                let i = MODOS.iter().position(|m| *m == self.modo).unwrap_or(0) as i32;
                self.mudar(MODOS[(i + n).rem_euclid(3) as usize]);
            }
            Gesto::Salvar => self.salvar = !self.salvar,
        }
        Fim::Continua
    }
}

fn passo(d: Direction) -> (i32, i32) {
    match d {
        Direction::Up => (0, -1),
        Direction::Down => (0, 1),
        Direction::Left => (-1, 0),
        Direction::Right => (1, 0),
    }
}

pub fn envolve(v: impl Iterator<Item = RECT>) -> RECT {
    v.reduce(|a, b| RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }).unwrap_or_default()
}

/// A mais perto para aquele lado, pelo meio de cada uma; o desvio para o outro eixo pesa em dobro.
fn vizinha(l: &[RECT], de: usize, d: Direction) -> Option<usize> {
    let meio = |r: &RECT| ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let ((ox, oy), (dx, dy)) = (meio(l.get(de)?), passo(d));
    l.iter().enumerate().filter(|(i, _)| *i != de).filter_map(|(i, r)| {
        let (x, y) = meio(r);
        let (frente, lado) = ((x - ox) * dx + (y - oy) * dy, ((x - ox) * dy + (y - oy) * dx).abs());
        (frente > 0).then_some((frente + lado * 2, i))
    }).min().map(|v| v.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT { RECT { left, top, right, bottom } }
    fn m() -> Modelo {
        let telas = vec![Tela { r: r(0, 0, 3840, 2160), escala: 1.5 }, Tela { r: r(-1920, 200, 0, 1280), escala: 1.0 }];
        Modelo::novo(telas, vec![r(100, 600, 900, 1400), r(1000, 600, 5000, 1500), r(200, 700, 800, 900), r(-1800, 300, -900, 900)], (500, 1000))
    }

    #[test]
    fn puxar_com_o_mouse_atravessa_as_telas_e_o_clique_seco_nao_recorta() {
        let mut m = m();
        m.gesto(Gesto::Apertar(300, 900));
        assert_eq!(m.gesto(Gesto::Soltar(300, 900)), Fim::Continua);
        assert_eq!(m.selecao(), None);
        m.gesto(Gesto::Apertar(300, 900));
        m.gesto(Gesto::Mover(-500, 400));
        assert_eq!(m.gesto(Gesto::Soltar(-500, 400)), Fim::Pronto(r(-500, 400, 301, 901)));
    }

    #[test]
    fn o_cursor_nao_sai_das_telas() {
        let mut m = m();
        m.gesto(Gesto::Mover(-1000, 0));
        assert!(m.telas.iter().any(|t| dentro(&t.r, m.cursor)));
        m.gesto(Gesto::Mover(9999, 9999));
        assert_eq!(m.cursor, (3839, 2159));
        // Do canto ao canto, a tela inteira.
        m.gesto(Gesto::Confirmar);
        m.gesto(Gesto::Mover(0, 0));
        assert_eq!(m.gesto(Gesto::Confirmar), Fim::Pronto(r(0, 0, 3840, 2160)));
    }

    #[test]
    fn so_teclado_ou_controle() {
        let mut m = m();
        assert_eq!(m.gesto(Gesto::Confirmar), Fim::Continua);
        m.gesto(Gesto::Andar(Direction::Right, 10));
        m.gesto(Gesto::Deslizar(0, 19));
        assert!(m.sem_mouse);
        assert_eq!(m.gesto(Gesto::Confirmar), Fim::Pronto(r(500, 1000, 511, 1020)));
        assert_eq!(m.gesto(Gesto::Voltar), Fim::Continua, "o primeiro B só solta o canto");
        assert_eq!(m.gesto(Gesto::Voltar), Fim::Cancelado);
    }

    #[test]
    fn janela_e_tela() {
        let mut m = m();
        assert_eq!(m.janelas.len(), 3, "a que está inteira atrás de outra não conta");
        m.gesto(Gesto::OutroModo(1));
        assert_eq!(m.selecao(), Some(r(100, 600, 900, 1400)));
        m.gesto(Gesto::Andar(Direction::Right, 1));
        assert_eq!(m.gesto(Gesto::Confirmar), Fim::Pronto(r(1000, 600, 3840, 1500)), "só a parte que está na tela");
        m.gesto(Gesto::Andar(Direction::Right, 1));
        assert_eq!(m.escolhida, Some(1), "sem vizinha, fica");
        m.gesto(Gesto::Mover(-1000, 500));
        assert_eq!(m.gesto(Gesto::Apertar(-1000, 500)), Fim::Pronto(r(-1800, 300, -900, 900)));
        m.gesto(Gesto::OutroModo(1));
        assert_eq!(m.selecao(), Some(r(-1920, 200, 0, 1280)));
        m.gesto(Gesto::OutroModo(1));
        assert_eq!(m.modo, Modo::Retangulo);
    }

    #[test]
    fn os_botoes_do_alto() {
        let mut m = m();
        let b = botoes(m.telas[0]);
        let meio = |r: RECT| ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        for (i, modo) in MODOS.into_iter().enumerate().rev() {
            let (x, y) = meio(b[i]);
            assert_eq!(m.gesto(Gesto::Apertar(x, y)), Fim::Continua);
            m.gesto(Gesto::Soltar(x, y));
            assert_eq!(m.modo, modo);
        }
        assert!(!m.salvar, "arquivo, só se a pessoa pedir");
        let (x, y) = meio(b[3]);
        m.gesto(Gesto::Apertar(x, y));
        assert!(m.salvar && m.ancora.is_none());
        let (x, y) = meio(b[4]);
        assert_eq!(m.gesto(Gesto::Apertar(x, y)), Fim::Cancelado);
        assert!(b[0].left > 0 && b[4].right < 3840 && b.windows(2).all(|p| p[0].right < p[1].left));
    }
}
