//! OS ARQUIVOS EM VIDRO: o mesmo vidro, a mesma luz e as mesmas molas do menu Iniciar (`iniciar_vidro`).
//! Aqui só se mede e se desenha; quem sabe onde se está e o que fazer é `arquivos`.
//!
//! CADA LINHA À VISTA É UMA FOLHA, e só elas existem: cem mil arquivos custam o mesmo que vinte. Rolar move
//! a lista inteira de uma vez, no compositor do Windows, e só as linhas que entram são desenhadas.
//!
//! A LISTA COMEÇA PERTO DO QUE SE VÊ (`base`): contada do primeiro arquivo, a posição da linha noventa mil
//! passaria do que o compositor sabe dizer sem arredondar, e as letras tremeriam.
use crate::barra_vidro::{escrever, escrever_assim, largura, movimento, Cores, Fontes, Gota, ALTURA};
use crate::controller_glyphs::{Button, Family};
use crate::smooth::cores::{rgb, Color};
use crate::smooth::gfx::{Gfx, Layer, Mark};
use crate::smooth::molas::Motion;
use crate::smooth::pecas::{bloom, glide};
use crate::smooth::pincel::{Bitmap, Painter};
use crate::smooth::vidro::{fade, go, ui_color, Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_EDITCONTROL, DT_WORDBREAK, HFONT};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

/// O painel, nas unidades do desenho da barra.
const LARGURA: f32 = 1320.;
const ALTO: f32 = 860.;
/// O que sobra em volta, para a sombra.
const MARGEM: f32 = 40.;
const RAIO: f32 = 26.;
const BORDA: f32 = 16.;
const LATERAL: f32 = 226.;
const LINHA: f32 = 44.;
const CARTAO: (f32, f32) = (150., 152.);
const PE: f32 = 46.;
/// Depois de tantas linhas longe da base, a lista recomeça a contar daqui.
const LONGE: usize = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Onde {
    Aba(usize),
    Fechar(usize),
    NovaAba,
    Voltar,
    Avancar,
    Subir,
    Trilha(usize),
    Busca,
    Modo,
    Lugar(usize),
    Coluna(usize),
    /// Um item, contado do primeiro da pasta (e não do primeiro à vista).
    Item(usize),
    Rolagem,
    /// Um botão da pergunta.
    Botao(usize),
    /// Os dois de quem está escolhendo um arquivo para o Matrix.
    Confirmar,
    Desistir,
}

/// O lugar de cada coisa, em pixels do painel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Medidas {
    pub k: f32,
    pub w: f32,
    pub h: f32,
    pub canto: (f32, f32),
    pub janela: (f32, f32),
    /// Em cartões, com miniaturas grandes.
    pub grade: bool,
    pub colunas: usize,
    pub linha: f32,
    pub lateral: Rect,
    pub cabecalho: Rect,
    pub lista: Rect,
    pub trilha: Rect,
    pub busca: Rect,
}

impl Medidas {
    /// `altura`: a da barra, que dá o tamanho de tudo. `cabe`: a largura da tela e o que há da barra ao topo.
    pub fn novas(altura: i32, cabe: (f32, f32), grade: bool) -> Medidas {
        let k = altura as f32 / ALTURA;
        let u = |v: f32| (v * k).round();
        let (w, h) = (u(LARGURA.min(cabe.0 / k - 24.)), u(ALTO.min(cabe.1 / k - 20.)));
        let x = u(LATERAL) + u(20.);
        let cabecalho = rect(x, u(104.), w - x - u(BORDA), u(28.));
        let topo = if grade { cabecalho.y + u(4.) } else { cabecalho.bottom() + u(2.) };
        // A barra de rolagem fica na beirada, fora das linhas.
        let lista = rect(x, topo, w - x - u(BORDA) - u(6.), h - u(PE) - topo);
        let colunas = if grade { ((lista.w / u(CARTAO.0)) as usize).max(1) } else { 1 };
        let busca = rect(w - u(BORDA) - u(46.) - u(260.), u(56.), u(260.), u(40.));
        let trilha = rect(u(BORDA) + u(44.) * 3. + u(4.), u(56.), busca.x - u(10.) - u(BORDA) - u(44.) * 3. - u(4.), u(40.));
        Medidas { k, w, h, canto: (u(MARGEM), u(MARGEM)), janela: (w + u(MARGEM) * 2., h + u(MARGEM) * 2.), grade, colunas, linha: u(if grade { CARTAO.1 } else { LINHA }), lateral: rect(u(10.), u(108.), u(LATERAL), h - u(PE) - u(108.)), cabecalho, lista, trilha, busca }
    }
    fn u(&self, v: f32) -> f32 {
        (v * self.k).round()
    }
    /// O lado do ícone, em pixels.
    pub fn icone(&self) -> i32 {
        self.u(if self.grade { 92. } else { 32. }) as i32
    }
    pub fn fileiras(&self, n: usize) -> usize {
        n.div_ceil(self.colunas)
    }
    /// Quantas fileiras inteiras se veem de uma vez.
    pub fn inteiras(&self) -> usize {
        ((self.lista.h / self.linha) as usize).max(1)
    }
    pub fn fim(&self, n: usize) -> usize {
        (self.fileiras(n) as f64 - (self.lista.h / self.linha) as f64).ceil().max(0.) as usize
    }
    /// Quantos pixels da lista já subiram. A última página encosta no fim.
    fn subiu(&self, n: usize, rolagem: usize) -> f64 {
        (rolagem as f64 * self.linha as f64).min((self.fileiras(n) as f64 * self.linha as f64 - self.lista.h as f64).max(0.))
    }
    /// Os itens que se veem, mesmo que só um pedaço.
    pub fn a_vista(&self, n: usize, rolagem: usize) -> std::ops::Range<usize> {
        let (s, l) = (self.subiu(n, rolagem), self.linha as f64);
        let de = (s / l) as usize * self.colunas;
        de.min(n)..(((s + self.lista.h as f64) / l).ceil() as usize * self.colunas).min(n)
    }
    /// A rolagem que põe o item inteiro à vista, mexendo o mínimo.
    pub fn rolar_ate(&self, n: usize, rolagem: usize, i: usize) -> usize {
        let (f, l, s) = (i / self.colunas, self.linha as f64, self.subiu(n, rolagem));
        if (f as f64) * l < s {
            f
        } else if (f + 1) as f64 * l > s + self.lista.h as f64 {
            (((f + 1) as f64 * l - self.lista.h as f64) / l).ceil() as usize
        } else {
            rolagem
        }
    }
    /// O lugar do item no painel, mesmo fora da vista.
    fn item(&self, i: usize, n: usize, rolagem: usize) -> Rect {
        let (f, c) = (i / self.colunas, i % self.colunas);
        let x = |c: usize| (self.lista.w / self.colunas as f32 * c as f32).round();
        rect(self.lista.x + x(c), (self.lista.y as f64 + f as f64 * self.linha as f64 - self.subiu(n, rolagem)) as f32, x(c + 1) - x(c), self.linha)
    }
    /// Onde começa e quanto mede o puxador da rolagem; `None` se tudo cabe.
    fn puxador(&self, n: usize, rolagem: usize) -> Option<Rect> {
        let tudo = self.fileiras(n) as f64 * self.linha as f64;
        let h = self.lista.h as f64;
        (tudo > h + 1.).then(|| {
            let alto = (h * h / tudo).max(self.u(36.) as f64);
            let y = (h - alto) * self.subiu(n, rolagem) / (tudo - h);
            rect(self.w - self.u(13.), self.lista.y + y as f32, self.u(7.), alto as f32)
        })
    }
    /// A rolagem com o meio do puxador em `y`.
    pub fn rolagem_em(&self, n: usize, y: f32) -> usize {
        let Some(p) = self.puxador(n, 0) else { return 0 };
        let parte = ((y - self.lista.y - p.h / 2.) / (self.lista.h - p.h).max(1.)).clamp(0., 1.);
        (parte as f64 * self.fim(n) as f64).round() as usize
    }
    /// Onde começa cada coluna de dados, a partir da direita da linha: tipo, data, tamanho.
    fn colunas_da_linha(&self) -> [Rect; 4] {
        let (w, u) = (self.lista.w, |v: f32| self.u(v));
        let (tam, data) = (u(104.), u(150.));
        let tipo = if w > u(760.) { u(150.) } else { 0. };
        let nome = u(58.);
        let fim = w - u(14.);
        let resto = fim - tam - data - tipo;
        [rect(nome, 0., resto - nome - u(12.), 0.), rect(resto, 0., (tipo - u(12.)).max(0.), 0.), rect(resto + tipo, 0., data - u(12.), 0.), rect(fim - tam, 0., tam, 0.)]
    }
}

/// O ícone de uma linha: de quem ele é, e os pontos só até serem pintados. Depois eles já estão na folha, e
/// guardá-los de novo dobraria a memória.
#[derive(Clone, Default)]
pub struct Imagem {
    /// Zero: ainda não há ícone.
    pub chave: u64,
    pub pontos: Option<Arc<crate::arquivos_icones::Foto>>,
    /// Ele foi pedido e está a caminho.
    pub vem: bool,
}
impl PartialEq for Imagem {
    fn eq(&self, o: &Imagem) -> bool {
        self.chave == o.chave
    }
}

#[derive(Clone, PartialEq, Default)]
pub struct Linha {
    pub nome: String,
    pub tipo: String,
    pub data: String,
    pub tamanho: String,
    /// Oculto: aparece mais fraco.
    pub fraco: bool,
    pub ligacao: bool,
    /// Entre os escolhidos.
    pub escolhida: bool,
    pub icone: Imagem,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Lateral {
    pub nome: String,
    pub sinal: &'static str,
    pub em_baixo: String,
    /// Quanto do disco está cheio.
    pub cheio: Option<f32>,
    /// O lugar que é; `None` no título de um grupo.
    pub qual: Option<usize>,
    pub aqui: bool,
}

impl Lateral {
    fn altura(&self) -> f32 {
        match (self.qual, self.cheio.is_some() || !self.em_baixo.is_empty()) {
            (None, _) => 30.,
            (_, true) => 52.,
            _ => 34.,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pergunta {
    pub titulo: String,
    pub texto: String,
    /// Só os que se veem de uma vez, a partir do `de`.
    pub botoes: Vec<String>,
    pub de: usize,
    /// Quantos há ao todo.
    pub tantos: usize,
}
/// Um menu mais comprido do que isto rola.
pub const BOTOES_A_VISTA: usize = 14;

#[derive(Clone, PartialEq)]
pub struct Cena {
    pub medidas: Medidas,
    pub cores: Cores,
    pub fechado: bool,
    pub abas: Vec<String>,
    pub aba: usize,
    /// Voltar, avançar e subir têm para onde ir.
    pub pode: [bool; 3],
    pub trilha: Vec<String>,
    /// O lugar de cada parte da trilha; as que não couberam têm largura zero (`Painel::medir_trilha`).
    pub trilha_em: Vec<Rect>,
    pub busca: String,
    /// O campo da busca está recebendo outra coisa: o que dizer nele vazio.
    pub nome_de: Option<&'static str>,
    pub lateral: Vec<Lateral>,
    /// Quantos pixels da coluna dos lugares já subiram.
    pub lateral_subiu: f32,
    /// A coluna da ordem, e se está ao contrário.
    pub ordem: (usize, bool),
    /// Muda a cada pasta: a lista nova acende.
    pub pasta: u64,
    pub total: usize,
    pub rolagem: usize,
    pub linhas: Vec<(usize, Linha)>,
    /// O que dizer no lugar da lista.
    pub vazio: Option<(String, String)>,
    pub rodape: String,
    /// Quanto da cópia já foi.
    pub andamento: Option<f32>,
    pub dicas: Vec<(Vec<Button>, &'static str)>,
    pub controle: Family,
    pub foco: Option<Onde>,
    pub pergunta: Option<Pergunta>,
    /// Escolhendo para o Matrix: o que o botão diz, e se já dá para apertá-lo.
    pub confirmar: Option<(String, bool)>,
}

pub const NOMES_DAS_COLUNAS: [&str; 4] = ["Nome", "Tipo", "Data", "Tamanho"];

fn dentro(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom()
}

/// O pedaço de `r` que se vê por `janela`.
fn cortado(r: Rect, janela: Rect) -> Option<Rect> {
    let (de, ate) = (r.y.max(janela.y), r.bottom().min(janela.bottom()));
    (ate - de > 1.).then(|| rect(r.x, de, r.w, ate - de))
}

impl Cena {
    fn aba(&self, i: usize) -> Rect {
        let m = &self.medidas;
        let cabe = m.w - m.u(BORDA) * 2. - m.u(40.);
        let w = (cabe / self.abas.len().max(1) as f32).min(m.u(210.)).floor();
        rect(m.u(BORDA) + w * i as f32, m.u(14.), w - m.u(6.), m.u(34.))
    }

    /// O alto do conteúdo da coluna dos lugares.
    pub fn lateral_alta(&self) -> f32 {
        self.lateral.iter().map(|l| self.medidas.u(l.altura())).sum()
    }

    /// Onde cada linha da coluna fica, contada do começo dela.
    fn lateral_em(&self) -> impl Iterator<Item = (&Lateral, Rect)> {
        let m = self.medidas;
        let mut y = 0.;
        self.lateral.iter().map(move |l| {
            let r = rect(0., y, m.lateral.w, m.u(l.altura()));
            y += r.h;
            (l, r)
        })
    }

    /// O lugar `i` na coluna, contado do começo dela.
    pub fn lugar_na_coluna(&self, i: usize) -> Option<Rect> {
        self.lateral_em().find(|l| l.0.qual == Some(i)).map(|l| l.1)
    }

    fn pergunta_em(&self) -> (Rect, Vec<Rect>) {
        let m = &self.medidas;
        let n = self.pergunta.as_ref().map_or(0, |p| p.botoes.len());
        // Sem texto é um menu; numa tela baixa os botões se apertam para caber.
        let alto = if self.pergunta.as_ref().is_some_and(|p| p.texto.is_empty()) { 54. } else { 120. };
        let passo = 48f32.min(((m.h - m.u(24.)) / m.u(1.) - alto - 16.) / n.max(1) as f32);
        let (w, h) = (m.u(520.).min(m.w - m.u(40.)), m.u(alto + 16. + passo * n as f32));
        let c = rect(((m.w - w) / 2.).round(), ((m.h - h) / 2.).round(), w, h);
        (c, (0..n).map(|i| rect(c.x + m.u(20.), c.y + m.u(alto + passo * i as f32), w - m.u(40.), m.u(passo - 6.))).collect())
    }

    /// O lugar de `o` no painel; `None` com ele fora da vista.
    pub fn lugar(&self, o: Onde) -> Option<Rect> {
        let m = &self.medidas;
        let nav = |i: f32| rect(m.u(BORDA) + m.u(44.) * i, m.u(56.), m.u(40.), m.u(40.));
        match o {
            Onde::Aba(i) => (i < self.abas.len()).then(|| self.aba(i)),
            Onde::Fechar(i) => (i < self.abas.len() && self.abas.len() > 1).then(|| {
                let a = self.aba(i);
                rect(a.right() - m.u(30.), a.y + m.u(4.), m.u(26.), m.u(26.))
            }),
            Onde::NovaAba => {
                let a = self.aba(self.abas.len().max(1) - 1);
                Some(rect(a.right() + m.u(6.), a.y, m.u(34.), a.h))
            }
            Onde::Voltar => Some(nav(0.)),
            Onde::Avancar => Some(nav(1.)),
            Onde::Subir => Some(nav(2.)),
            Onde::Trilha(i) => self.trilha_em.get(i).copied().filter(|r| r.w > 0.),
            Onde::Busca => Some(m.busca),
            Onde::Modo => Some(rect(m.w - m.u(BORDA) - m.u(40.), m.u(56.), m.u(40.), m.u(40.))),
            Onde::Lugar(i) => {
                let r = self.lugar_na_coluna(i)?;
                cortado(rect(m.lateral.x, m.lateral.y + r.y - self.lateral_subiu, r.w, r.h), m.lateral)
            }
            Onde::Coluna(i) => {
                let c = m.colunas_da_linha().get(i).copied().filter(|c| c.w > 0. && !m.grade)?;
                Some(rect(m.lista.x + c.x - if i == 0 { m.u(46.) } else { m.u(8.) }, m.cabecalho.y, c.w + if i == 0 { m.u(46.) } else { m.u(8.) }, m.cabecalho.h))
            }
            Onde::Item(i) => (i < self.total).then(|| m.item(i, self.total, self.rolagem)).and_then(|r| cortado(r, m.lista)),
            Onde::Rolagem => m.puxador(self.total, 0).map(|_| rect(m.lista.right(), m.lista.y, m.w - m.lista.right(), m.lista.h)),
            Onde::Confirmar | Onde::Desistir => {
                self.confirmar.as_ref()?;
                let (w, x) = (m.u(230.), m.w - m.u(BORDA));
                let (w, x) = if o == Onde::Confirmar { (w, x - w) } else { (m.u(110.), x - w - m.u(118.)) };
                Some(rect(x, m.h - m.u(PE) + m.u(6.), w, m.u(PE) - m.u(12.)))
            }
            Onde::Botao(i) => self.pergunta_em().1.get(i.checked_sub(self.pergunta.as_ref()?.de)?).copied(),
        }
    }

    /// O que há neste ponto do painel.
    pub fn em(&self, p: (f32, f32)) -> Option<Onde> {
        if let Some(q) = &self.pergunta {
            return (q.de..q.de + q.botoes.len()).map(Onde::Botao).find(|o| self.lugar(*o).is_some_and(|r| dentro(&r, p)));
        }
        let m = &self.medidas;
        if dentro(&m.lista, p) {
            return m.a_vista(self.total, self.rolagem).map(Onde::Item).find(|o| self.lugar(*o).is_some_and(|r| dentro(&r, p)));
        }
        let n = self.abas.len();
        (0..n)
            .map(Onde::Fechar)
            .chain((0..n).map(Onde::Aba))
            .chain([Onde::NovaAba, Onde::Voltar, Onde::Avancar, Onde::Subir, Onde::Busca, Onde::Modo, Onde::Rolagem, Onde::Confirmar, Onde::Desistir])
            .chain((0..self.trilha.len()).map(Onde::Trilha))
            .chain((0..4).map(Onde::Coluna))
            .chain(self.lateral.iter().filter_map(|l| l.qual).map(Onde::Lugar))
            .find(|o| self.lugar(*o).is_some_and(|r| dentro(&r, p)))
    }

    /// Está no painel, e não na sombra dele?
    pub fn no_painel(&self, p: (f32, f32)) -> bool {
        dentro(&rect(0., 0., self.medidas.w, self.medidas.h), p)
    }
}

/* ---------------- os botões do controle ---------------- */

/// Os desenhos dos botões, tirados da folha deles só quando o controle aparece.
#[derive(Default)]
struct Botoes {
    folha: Option<Option<Vec<u8>>>,
    prontos: HashMap<(u32, bool), Option<Rc<Bitmap>>>,
}

impl Botoes {
    fn pegar(&mut self, b: Button, f: Family) -> Option<Rc<Bitmap>> {
        let folha = &mut self.folha;
        self.prontos
            .entry((b as u32, f == Family::PlayStation))
            .or_insert_with(|| {
                use crate::controller_glyphs::{HEIGHT, WIDTH};
                let folha = folha.get_or_insert_with(|| crate::console_art::cache_sized("controllers", WIDTH, HEIGHT).get(crate::console_art::KEY)).as_ref()?;
                recortar(folha, b.uv(f))
            })
            .clone()
    }
}

/// Um botão da folha: só os blocos dele são desfeitos.
fn recortar(folha: &[u8], uv: [f32; 4]) -> Option<Rc<Bitmap>> {
    use crate::controller_glyphs::{HEIGHT, WIDTH};
    const LADO: usize = 128;
    let (x, y) = ((uv[0] * WIDTH as f32) as usize / LADO * LADO, (uv[1] * HEIGHT as f32) as usize / LADO * LADO);
    let mut blocos = Vec::with_capacity(LADO * LADO);
    for l in 0..LADO / 4 {
        let de = ((y / 4 + l) * (WIDTH as usize / 4) + x / 4) * 16;
        blocos.extend_from_slice(folha.get(de..de + LADO / 4 * 16)?);
    }
    let mut px = crate::bc7::decode(&blocos, LADO, LADO);
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        let c = |v: u8| ((v as u32 * a + 127) / 255) as u8;
        (p[0], p[1], p[2]) = (c(p[2]), c(p[1]), c(p[0]));
    }
    Some(Bitmap::new(LADO as u32, LADO as u32, px))
}

/* ---------------- o painel ---------------- */

struct Viva {
    i: usize,
    linha: Linha,
    folha: Layer,
}

pub struct Painel {
    gfx: Rc<Gfx>,
    alvo: DesktopWindowTarget,
    vidro: Glass,
    luz: CompositionPropertySet,
    aceso: bool,
    gota: Gota,
    anel: Gota,
    topo: Layer,
    cabecalho: Layer,
    vazio: Layer,
    rodape: Layer,
    puxador: Layer,
    pergunta: Layer,
    /// O que se arrasta, junto do cursor.
    levado: Layer,
    lateral: Layer,
    lateral_corte: ContainerVisual,
    corte: ContainerVisual,
    lista: ContainerVisual,
    /// A fileira de que a posição da lista é contada.
    base: usize,
    vivas: Vec<Viva>,
    livres: Vec<Layer>,
    saindo: Vec<(Visual, Instant)>,
    fontes: Fontes,
    botoes: Botoes,
    pub cena: Option<Cena>,
    /// O fim das duas últimas pinturas.
    marcas: VecDeque<Mark>,
    /// Uma linha precisou ser refeita sem os pontos do ícone dela: falta uma volta.
    pub refazer_icones: bool,
    /// Quantas linhas foram desenhadas desde sempre (para medir).
    pub desenhadas: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Lado {
    Esquerda,
    Meio,
    Direita,
}

/// Escreve só o que a letra ocupa: uma folha do tamanho da coluna seria quase toda vazia.
fn letra(p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color, lado: Lado) {
    let w = (largura(f, s) as f32 + 2.).min(r.w);
    if let Some(b) = escrever(f, s, w as i32, r.h as i32, cor, false) {
        let x = match lado {
            Lado::Esquerda => r.x,
            Lado::Meio => r.x + (r.w - w) / 2.,
            Lado::Direita => r.right() - w,
        };
        p.image_at(&b, x.round(), r.y.round());
    }
}

impl Painel {
    /// `fundo`: uma foto no lugar do que está atrás da janela (as fotos de teste).
    pub fn novo(gfx: Rc<Gfx>, janela: HWND, m: &Medidas, cores: &Cores, fechado: bool, fundo: Option<CompositionBrush>) -> Result<Painel> {
        let c = gfx.compositor.clone();
        let (k, area) = (m.k, m.janela);
        let alvo = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(janela, true)? };
        let raiz = c.CreateContainerVisual()?;
        raiz.SetSize(Vector2 { X: area.0, Y: area.1 })?;
        alvo.SetRoot(&raiz)?;
        let fundo = match fundo {
            _ if fechado => Backdrop::Solid,
            Some(b) => Backdrop::Wallpaper(b),
            None => Backdrop::Live,
        };
        let vidro = Glass::new(&gfx, area)?;
        let v = cores.vidro;
        let paleta = Palette { tint: (v.tint.0.alpha(0.5), v.tint.1.alpha(0.66)), ..v };
        vidro.style(&GlassStyle::new(&gfx, fundo, k, 0.8)?, &paleta)?;
        vidro.set_anchor(0.5, 1.)?;
        raiz.Children()?.InsertAtTop(&vidro.root)?;
        vidro.move_to(Shape { rect: rect(m.canto.0, m.canto.1, m.w, m.h), radius: RAIO * k }, None)?;
        let filhos = vidro.content.Children()?;
        // O lustre do alto, como no menu Iniciar.
        let lustre = c.CreateSpriteVisual()?;
        lustre.SetOffset(Vector3 { X: m.canto.0, Y: m.canto.1, Z: 0. })?;
        lustre.SetSize(Vector2 { X: m.w, Y: (90. * k).round() })?;
        let b = c.CreateLinearGradientBrush()?;
        b.SetStartPoint(Vector2 { X: 0., Y: 0. })?;
        b.SetEndPoint(Vector2 { X: 0., Y: 1. })?;
        for (t, a) in [(0., 0.14), (0.45, 0.04), (1., 0.)] {
            b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(t, ui_color(Color::WHITE.alpha(a)))?)?;
        }
        lustre.SetBrush(&b)?;
        filhos.InsertAtTop(&lustre)?;
        let luz = crate::iniciar_vidro::Painel::luz_do_cursor(&gfx, &vidro, area, k)?;
        let branco = Color::WHITE;
        let gota = Gota::nova(&gfx, area, 12. * k, branco.alpha(0.1), branco.alpha(0.26), 1.)?;
        let a = cores.acento;
        let anel = Gota::nova(&gfx, area, 12. * k, a.alpha(0.22), a, (2. * k).round().max(1.))?;
        filhos.InsertAtTop(&gota.visual)?;
        filhos.InsertAtTop(&anel.visual)?;
        // Daqui para dentro, os pontos são os do painel.
        let casa = c.CreateContainerVisual()?;
        casa.SetOffset(Vector3 { X: m.canto.0, Y: m.canto.1, Z: 0. })?;
        filhos.InsertAtTop(&casa)?;
        let janela_de = |r: Rect| -> Result<ContainerVisual> {
            let v = c.CreateContainerVisual()?;
            v.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0. })?;
            v.SetSize(Vector2 { X: r.w, Y: r.h })?;
            v.SetClip(&c.CreateInsetClip()?)?;
            casa.Children()?.InsertAtTop(&v)?;
            Ok(v)
        };
        let (corte, lateral_corte) = (janela_de(m.lista)?, janela_de(m.lateral)?);
        let lista = c.CreateContainerVisual()?;
        corte.Children()?.InsertAtTop(&lista)?;
        let lateral = gfx.layer()?;
        lateral_corte.Children()?.InsertAtTop(&lateral.visual)?;
        let folha = || -> Result<Layer> {
            let l = gfx.layer()?;
            casa.Children()?.InsertAtTop(&l.visual)?;
            Ok(l)
        };
        let (topo, cabecalho, vazio, rodape, puxador, pergunta, levado) = (folha()?, folha()?, folha()?, folha()?, folha()?, folha()?, folha()?);
        let mut fontes = Fontes::default();
        unsafe { fontes.acertar((k * ALTURA).round() as i32) };
        Ok(Painel { gfx, alvo, vidro, luz, aceso: false, gota, anel, topo, cabecalho, vazio, rodape, puxador, pergunta, levado, lateral, lateral_corte, corte, lista, base: 0, vivas: Vec::new(), livres: Vec::new(), saindo: Vec::new(), fontes, botoes: Botoes::default(), cena: None, marcas: VecDeque::new(), refazer_icones: false, desenhadas: 0 })
    }

    pub fn entrar(&self, de: (f32, f32)) {
        let _ = self.vidro.pop_in(de, movimento().popover());
    }

    pub fn sair(&self) -> Duration {
        let t = movimento().popover();
        let _ = self.vidro.pop_out(t);
        t
    }

    /// Tudo o que ele desenha, para uma foto.
    #[cfg(test)]
    pub fn raiz(&self) -> Result<Visual> {
        self.alvo.Root()
    }

    /// O lugar de cada parte do caminho. Não cabendo, saem as do meio: a raiz e o fim é que situam.
    pub fn medir_trilha(&self, partes: &[String], m: &Medidas) -> Vec<Rect> {
        let maior = m.u(260.);
        let w: Vec<f32> = partes.iter().map(|p| (largura(self.fontes.normal, p) as f32 + m.u(16.)).min(maior)).collect();
        let vao = m.u(18.);
        let mut fora = vec![false; w.len()];
        let soma = |fora: &[bool]| w.iter().zip(fora).filter(|x| !x.1).map(|x| x.0 + vao).sum::<f32>();
        for i in 1..w.len().max(1) - 1 + usize::from(w.len() == 1) {
            if soma(&fora) + vao <= m.trilha.w {
                break;
            }
            fora[i] = i + 1 < w.len();
        }
        let mut x = m.trilha.x;
        w.iter()
            .zip(&fora)
            .map(|(w, fora)| {
                if *fora {
                    return rect(x, m.trilha.y, 0., m.trilha.h);
                }
                let r = rect(x, m.trilha.y + m.u(4.), w.min((m.trilha.right() - x).max(0.)), m.trilha.h - m.u(8.));
                x += w + vao;
                r
            })
            .collect()
    }

    /// A linha `i` já está pintada exatamente assim? Então o ícone dela não precisa mais dos pontos.
    pub fn pintada(&self, pasta: u64, medidas: &Medidas, i: usize, l: &Linha) -> bool {
        self.cena.as_ref().is_some_and(|c| (c.pasta, &c.medidas) == (pasta, medidas)) && self.vivas.iter().any(|v| v.i == i && v.linha == *l && !v.folha.stale())
    }

    /// Há duas pinturas ainda sendo feitas? Outra por cima só empilharia folhas à espera.
    pub fn ocupado(&self) -> bool {
        self.marcas.len() == 2 && !self.marcas[0].done()
    }

    /// O aviso de que o que foi pintado até agora chegou ao compositor do Windows.
    pub fn quando_mostrar(&self, avisar: impl Fn() + Send + 'static) -> bool {
        let pedir = || -> Result<()> {
            self.gfx.compositor.RequestCommitAsync()?.SetCompleted(&windows::Foundation::AsyncActionCompletedHandler::new(move |_, _| {
                avisar();
                Ok(())
            }))
        };
        pedir().is_ok()
    }

    /// Nada se mexe há um tempo: o que o pincel guardava para a próxima linha volta para o Windows.
    pub fn descansar(&self) {
        self.gfx.trim();
    }

    pub fn mostrar(&mut self, mut cena: Cena) {
        if self.gfx.recover() {
            self.cena = None;
            self.vivas.iter_mut().for_each(|v| v.linha.nome = "\0".into());
        }
        let agora = Instant::now();
        self.saindo.retain(|(v, quando)| {
            if agora < *quando {
                return true;
            }
            if let Ok(p) = v.Parent() {
                let _ = p.Children().and_then(|c| c.Remove(v));
            }
            false
        });
        if let Err(e) = self.refazer(&cena) {
            eprintln!("arquivos: o painel não se refez ({e})");
        }
        cena.linhas.iter_mut().for_each(|l| l.1.icone.pontos = None);
        self.cena = Some(cena);
        if self.marcas.len() == 2 {
            self.marcas.pop_front();
        }
        self.marcas.extend(self.gfx.mark());
    }

    /// Quantas linhas ainda estão sem o ícone.
    #[cfg(test)]
    pub fn sem_icone(&self) -> usize {
        self.vivas.iter().filter(|v| v.linha.icone.chave == 0).count()
    }

    /// Os pontos das folhas: as linhas à vista, as que esperam outra linha e o resto.
    #[cfg(test)]
    pub fn folhas(&self) -> [usize; 3] {
        let resto = [&self.topo, &self.cabecalho, &self.vazio, &self.rodape, &self.puxador, &self.pergunta, &self.lateral];
        [self.vivas.iter().map(|v| v.folha.bytes()).sum(), self.livres.iter().map(Layer::bytes).sum(), resto.iter().map(|l| l.bytes()).sum()]
    }

    fn refazer(&mut self, c: &Cena) -> Result<()> {
        let m = movimento();
        let antes = self.cena.take();
        let mudou = |f: &dyn Fn(&Cena) -> bool| antes.as_ref().is_none_or(f);
        if mudou(&|a| a.medidas != c.medidas) {
            self.corte.SetOffset(Vector3 { X: c.medidas.lista.x, Y: c.medidas.lista.y, Z: 0. })?;
            self.corte.SetSize(Vector2 { X: c.medidas.lista.w, Y: c.medidas.lista.h })?;
        }
        if mudou(&|a| (&a.abas, a.aba, a.pode, &a.trilha, &a.trilha_em, (&a.busca, a.nome_de), a.medidas) != (&c.abas, c.aba, c.pode, &c.trilha, &c.trilha_em, (&c.busca, c.nome_de), c.medidas)) {
            self.pintar_topo(c)?;
        }
        if mudou(&|a| (a.ordem, a.medidas) != (c.ordem, c.medidas)) {
            self.pintar_cabecalho(c)?;
        }
        if mudou(&|a| a.lateral != c.lateral) {
            self.pintar_lateral(c)?;
        }
        if mudou(&|a| (a.lateral_subiu, a.lateral.is_empty()) != (c.lateral_subiu, c.lateral.is_empty())) {
            glide(&self.lateral.visual, 0., -c.lateral_subiu, m.follow().filter(|_| antes.is_some()))?;
        }
        if mudou(&|a| (&a.rodape, a.andamento, &a.dicas, a.controle, &a.confirmar) != (&c.rodape, c.andamento, &c.dicas, c.controle, &c.confirmar)) {
            self.pintar_rodape(c)?;
        }
        if mudou(&|a| (&a.vazio, a.medidas) != (&c.vazio, c.medidas)) {
            self.pintar_vazio(c)?;
        }
        self.linhas(c, antes.as_ref(), &m)?;
        self.rolar_puxador(c, antes.as_ref(), &m)?;
        if mudou(&|a| (&a.pergunta, a.foco) != (&c.pergunta, c.foco)) {
            self.pintar_pergunta(c, antes.as_ref().is_some_and(|a| a.pergunta.is_some()))?;
        }
        match c.foco.filter(|_| c.pergunta.is_none()).and_then(|f| self.destaque(c, f)) {
            Some(r) => self.anel.ir(r, &m)?,
            None => self.anel.sumir(&m)?,
        }
        Ok(())
    }

    /// O destaque em volta de `o`, já nos pontos da janela.
    fn destaque(&self, c: &Cena, o: Onde) -> Option<Rect> {
        let m = &c.medidas;
        let mut r = c.lugar(o)?;
        if matches!(o, Onde::Item(_) | Onde::Lugar(_)) && r.h > m.u(6.) {
            r = r.inset(m.u(2.), m.u(1.));
        }
        Some(rect(r.x + m.canto.0, r.y + m.canto.1, r.w, r.h))
    }

    fn linhas(&mut self, c: &Cena, antes: Option<&Cena>, m: &Motion) -> Result<()> {
        let med = &c.medidas;
        let outra = antes.is_none_or(|a| (a.pasta, a.medidas) != (c.pasta, c.medidas));
        let rolagem = |c: &Cena| c.medidas.subiu(c.total, c.rolagem);
        let subiu = rolagem(c);
        let fileira = (subiu / med.linha as f64) as usize;
        let no_lugar = |i: usize, base: usize| {
            let y = ((i / med.colunas) as f64 - base as f64) * med.linha as f64;
            Vector3 { X: med.item(i, usize::MAX / 2, 0).x - med.lista.x, Y: y as f32, Z: 0. }
        };
        let em = |base: usize| (base as f64 * med.linha as f64 - subiu) as f32;
        let era = antes.map(rolagem);
        let anda = era.map_or(0., |e| subiu - e);
        // Uma página ou mais: o meio do caminho não está desenhado, e a lista só faz o fim dele.
        let salto = outra || anda.abs() > med.lista.h as f64 * 0.9;
        if salto || fileira.abs_diff(self.base) > LONGE {
            self.base = fileira;
            if outra {
                for v in self.vivas.drain(..) {
                    v.folha.visual.SetIsVisible(false)?;
                    self.livres.push(v.folha);
                }
            }
            // As que continuam à vista só mudam de lugar.
            for v in &self.vivas {
                v.folha.visual.SetOffset(no_lugar(v.i, self.base))?;
            }
            let de = em(self.base) as f64 + if outra { 0. } else if salto { anda.signum() * med.linha as f64 * 1.5 } else { anda };
            match m.follow().filter(|_| !outra) {
                Some(s) => go(&self.lista, h!("Offset.Y"), Some(de as f32), em(self.base), Some(s), Duration::ZERO)?,
                None => glide(&self.lista, 0., em(self.base), None)?,
            }
        } else if anda != 0. {
            glide(&self.lista, 0., em(self.base), m.follow())?;
        }
        if outra && c.total > 0 {
            fade(&self.lista, Some(0.), 1., m.content_in(), Duration::ZERO)?;
        }
        // Quem sai devolve a folha antes de alguém precisar de uma.
        let ficam = c.linhas.first().map_or(0..0, |p| p.0..c.linhas.last().unwrap().0 + 1);
        let mut i = 0;
        while i < self.vivas.len() {
            if ficam.contains(&self.vivas[i].i) {
                i += 1;
            } else {
                let v = self.vivas.swap_remove(i);
                v.folha.visual.SetIsVisible(false)?;
                self.livres.push(v.folha);
            }
        }
        let mut achadas: HashMap<usize, usize> = self.vivas.iter().enumerate().map(|(n, v)| (v.i, n)).collect();
        for (i, l) in &c.linhas {
            let n = match achadas.remove(i) {
                Some(n) if self.vivas[n].linha == *l && !self.vivas[n].folha.stale() => continue,
                // Só o texto mudou, e o ícone está sendo lido de novo: ela espera por ele, sem piscar.
                Some(n) if l.icone.vem && l.icone.chave == 0 && self.vivas[n].linha.icone.chave != 0 && self.vivas[n].linha.nome == l.nome && !self.vivas[n].folha.stale() => continue,
                Some(n) => n,
                None => {
                    let folha = match self.livres.pop() {
                        Some(f) => f,
                        None => {
                            let f = self.gfx.layer()?;
                            self.lista.Children()?.InsertAtTop(&f.visual)?;
                            f
                        }
                    };
                    folha.visual.SetOffset(no_lugar(*i, self.base))?;
                    folha.visual.SetIsVisible(true)?;
                    self.vivas.push(Viva { i: *i, linha: Linha::default(), folha });
                    self.vivas.len() - 1
                }
            };
            let r = med.item(*i, usize::MAX / 2, 0);
            self.pintar_linha(&self.vivas[n].folha, l, r.w, c)?;
            let mut feita = l.clone();
            if feita.icone.chave != 0 && feita.icone.pontos.take().is_none() {
                feita.icone.chave = 0;
                self.refazer_icones = true;
            }
            self.vivas[n].linha = feita;
            self.desenhadas += 1;
        }
        // Rolando, a fileira que sai é a que entra: mais do que isso seria folha parada.
        self.livres.truncate(med.colunas.max(2));
        Ok(())
    }

    fn pintar_linha(&self, folha: &Layer, l: &Linha, w: f32, c: &Cena) -> Result<()> {
        let (m, f, t) = (&c.medidas, &self.fontes, c.cores.texto);
        let forte = if l.fraco { 0.55 } else { 1. };
        let lado = m.icone() as f32;
        folha.paint(w, m.linha, 1., |p: &mut Painter| {
            if l.escolhida {
                let r = rect(0., 0., w, m.linha).inset(m.u(2.), m.u(1.));
                p.fill(r, m.u(10.), c.cores.acento.alpha(0.26));
                p.stroke(r, m.u(10.), 1., c.cores.acento.alpha(0.5));
            }
            let r = if m.grade { rect(((w - lado) / 2.).round(), m.u(10.), lado, lado) } else { rect(m.u(14.), ((m.linha - lado) / 2.).round(), lado, lado) };
            match &l.icone.pontos {
                Some(b) if b.w as f32 <= lado && b.h as f32 <= lado && (b.w.max(b.h)) as f32 >= lado * 0.6 && !l.fraco => p.points_at(b.pontos(), r.x + ((lado - b.w as f32) / 2.).round(), r.y + ((lado - b.h as f32) / 2.).round()),
                Some(b) => p.points_fit(b.pontos(), r, forte),
                // Enquanto o ícone não chega, uma marca do lugar dele.
                None => p.fill(r.inset(lado * 0.14, lado * 0.08), m.u(5.), Color::WHITE.alpha(0.08)),
            }
            if l.ligacao {
                letra(p, f.sinal, "\u{E71B}", rect(r.x - m.u(2.), r.bottom() - m.u(12.), m.u(14.), m.u(14.)), t, Lado::Meio);
            }
            if m.grade {
                let r = rect(m.u(6.), m.u(106.), w - m.u(12.), m.linha - m.u(108.));
                if let Some(b) = escrever_assim(f.pequena, &l.nome, r.w as i32, r.h as i32, t.alpha(forte), DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL) {
                    p.image_at(&b, r.x, r.y);
                }
                return;
            }
            let [nome, tipo, data, tam] = m.colunas_da_linha().map(|c| rect(c.x, 0., c.w, m.linha));
            letra(p, f.normal, &l.nome, nome, t.alpha(forte), Lado::Esquerda);
            if tipo.w > 0. {
                letra(p, f.pequena, &l.tipo, tipo, t.alpha(0.62 * forte), Lado::Esquerda);
            }
            letra(p, f.pequena, &l.data, data, t.alpha(0.62 * forte), Lado::Esquerda);
            letra(p, f.pequena, &l.tamanho, tam, t.alpha(0.78 * forte), Lado::Direita);
        })
    }

    fn pintar_topo(&self, c: &Cena) -> Result<()> {
        let (m, f, cor) = (&c.medidas, &self.fontes, &c.cores);
        let u = |v: f32| m.u(v);
        self.topo.paint(m.w, u(100.), 1., |p: &mut Painter| {
            for (i, nome) in c.abas.iter().enumerate() {
                let r = c.aba(i);
                let nela = i == c.aba;
                p.fill(r, u(12.), if nela { cor.acento.alpha(0.24) } else { Color::WHITE.alpha(0.06) });
                if nela {
                    p.stroke(r, u(12.), 1., cor.acento.alpha(0.6));
                }
                let x = Onde::Fechar(i);
                let fim = if c.abas.len() > 1 { u(34.) } else { u(12.) };
                letra(p, f.pequena, nome, rect(r.x + u(12.), r.y, r.w - u(12.) - fim, r.h), cor.texto.alpha(if nela { 1. } else { 0.75 }), Lado::Esquerda);
                if let Some(x) = c.lugar(x) {
                    letra(p, f.sinal, "\u{E711}", x, cor.texto.alpha(0.6), Lado::Meio);
                }
            }
            for (o, sinal, pode) in [(Onde::NovaAba, "\u{E710}", true), (Onde::Voltar, "\u{E72B}", c.pode[0]), (Onde::Avancar, "\u{E72A}", c.pode[1]), (Onde::Subir, "\u{E74A}", c.pode[2]), (Onde::Modo, if m.grade { "\u{E8FD}" } else { "\u{F0E2}" }, true)] {
                if let Some(r) = c.lugar(o) {
                    letra(p, if o == Onde::NovaAba { f.sinal } else { f.sinal_maior }, sinal, r, cor.texto.alpha(if pode { 0.9 } else { 0.28 }), Lado::Meio);
                }
            }
            p.fill(m.trilha, u(14.), Color::WHITE.alpha(0.05));
            let mut pulou = false;
            for (i, (nome, r)) in c.trilha.iter().zip(&c.trilha_em).enumerate() {
                if r.w <= 0. {
                    pulou = true;
                    continue;
                }
                if i > 0 {
                    // Um pedaço do meio não coube: as reticências dizem que há mais.
                    let sinal = if std::mem::take(&mut pulou) { "\u{E712}" } else { "\u{E76C}" };
                    letra(p, f.sinal, sinal, rect(r.x - u(18.), r.y, u(18.), r.h), cor.fraco, Lado::Meio);
                }
                let ultima = i + 1 == c.trilha.len();
                letra(p, f.normal, nome, rect(r.x + u(8.), r.y, r.w - u(16.), r.h), cor.texto.alpha(if ultima { 1. } else { 0.72 }), Lado::Esquerda);
            }
            let b = m.busca;
            p.fill(b, u(14.), Color::WHITE.alpha(0.08));
            p.stroke(b, u(14.), 1., if c.nome_de.is_some() { cor.acento } else { Color::WHITE.alpha(0.15) });
            letra(p, f.sinal_maior, if c.nome_de.is_some() { "\u{E70F}" } else { "\u{E721}" }, rect(b.x, b.y, u(42.), b.h), cor.texto.alpha(0.72), Lado::Meio);
            let r = rect(b.x + u(42.), b.y, b.w - u(56.), b.h);
            // Longo demais, mostra o fim: é onde se está digitando.
            let mut dito = c.busca.as_str();
            while largura(f.normal, dito) as f32 > r.w {
                let Some((n, _)) = dito.char_indices().nth(1) else { break };
                dito = &dito[n..];
            }
            if dito.is_empty() {
                letra(p, f.normal, c.nome_de.unwrap_or("Buscar nesta pasta"), r, cor.texto.alpha(0.5), Lado::Esquerda);
            } else {
                letra(p, f.normal, dito, r, cor.texto, Lado::Esquerda);
            }
            let x = if dito.is_empty() { -u(4.) } else { largura(f.normal, dito) as f32 + u(1.) };
            p.fill(rect(r.x + x, b.y + u(11.), u(2.).max(1.), b.h - u(22.)), 1., cor.acento);
        })
    }

    fn pintar_cabecalho(&self, c: &Cena) -> Result<()> {
        let (m, f, cor) = (&c.medidas, &self.fontes, &c.cores);
        self.cabecalho.visual.SetIsVisible(!m.grade)?;
        if m.grade {
            return Ok(());
        }
        let r = m.cabecalho;
        self.cabecalho.visual.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0. })?;
        self.cabecalho.paint(r.w, r.h + 1., 1., |p: &mut Painter| {
            for (i, nome) in NOMES_DAS_COLUNAS.iter().enumerate() {
                let Some(l) = c.lugar(Onde::Coluna(i)) else { continue };
                let l = rect(l.x - r.x + if i == 0 { m.u(4.) } else { m.u(8.) }, 0., l.w - m.u(8.), r.h);
                let nela = c.ordem.0 == i;
                let tinta = if nela { cor.acento } else { cor.texto.alpha(0.6) };
                let seta = if c.ordem.1 { "\u{E70D}" } else { "\u{E70E}" };
                let w = largura(f.pequena, nome) as f32 + 2.;
                if i == 3 {
                    letra(p, f.pequena, nome, l, tinta, Lado::Direita);
                } else {
                    letra(p, f.pequena, nome, l, tinta, Lado::Esquerda);
                }
                if nela {
                    let x = if i == 3 { l.right() - w - m.u(18.) } else { l.x + w + m.u(2.) };
                    letra(p, f.sinal, seta, rect(x, 0., m.u(16.), r.h), tinta, Lado::Meio);
                }
            }
            p.fill(rect(0., r.h, r.w, 1.), 0., Color::WHITE.alpha(0.13));
        })
    }

    fn pintar_lateral(&self, c: &Cena) -> Result<()> {
        let (m, f, cor) = (&c.medidas, &self.fontes, &c.cores);
        if c.lateral.is_empty() {
            return Ok(());
        }
        self.lateral.paint(m.lateral.w, c.lateral_alta(), 1., |p: &mut Painter| {
            for (l, r) in c.lateral_em() {
                let x = r.x + m.u(12.);
                if l.qual.is_none() {
                    letra(p, f.pequena, &l.nome, rect(x, r.y + m.u(6.), r.w - m.u(20.), r.h - m.u(6.)), cor.texto.alpha(0.55), Lado::Esquerda);
                    continue;
                }
                if l.aqui {
                    p.fill(r.inset(m.u(2.), m.u(1.)), m.u(11.), cor.acento.alpha(0.18));
                    p.fill(rect(r.x + m.u(3.), r.cy() - m.u(8.), m.u(3.), m.u(16.)), m.u(1.5), cor.acento);
                }
                let alto = m.u(34.);
                letra(p, f.sinal_maior, l.sinal, rect(x, r.y, m.u(22.), alto), cor.texto.alpha(0.85), Lado::Meio);
                letra(p, f.normal, &l.nome, rect(x + m.u(32.), r.y, r.w - m.u(54.), alto), cor.texto, Lado::Esquerda);
                if let Some(v) = l.cheio {
                    let b = rect(x + m.u(32.), r.y + m.u(31.), r.w - m.u(58.), m.u(4.));
                    p.fill(b, b.h / 2., Color::WHITE.alpha(0.16));
                    // Quase cheio, a barra avisa.
                    p.fill(rect(b.x, b.y, (b.w * v.clamp(0.02, 1.)).round(), b.h), b.h / 2., if v > 0.9 { rgb(0xe0605a) } else { cor.acento });
                }
                if !l.em_baixo.is_empty() {
                    letra(p, f.pequena, &l.em_baixo, rect(x + m.u(32.), r.y + m.u(35.), r.w - m.u(54.), m.u(16.)), cor.texto.alpha(0.6), Lado::Esquerda);
                }
            }
        })
    }

    fn pintar_vazio(&self, c: &Cena) -> Result<()> {
        self.vazio.visual.SetIsVisible(c.vazio.is_some())?;
        let Some((titulo, texto)) = &c.vazio else { return Ok(()) };
        let (m, f) = (&c.medidas, &self.fontes);
        let h = m.u(64.);
        self.vazio.visual.SetOffset(Vector3 { X: m.lista.x, Y: (m.lista.y + m.lista.h * 0.42).round() - h / 2., Z: 0. })?;
        self.vazio.paint(m.lista.w, h, 1., |p: &mut Painter| {
            letra(p, f.normal, titulo, rect(0., 0., m.lista.w, m.u(30.)), c.cores.texto.alpha(0.92), Lado::Meio);
            letra(p, f.pequena, texto, rect(0., m.u(32.), m.lista.w, m.u(24.)), c.cores.texto.alpha(0.62), Lado::Meio);
        })
    }

    fn pintar_rodape(&mut self, c: &Cena) -> Result<()> {
        let m = c.medidas;
        let botoes: Vec<Vec<(Button, Option<Rc<Bitmap>>)>> = c.dicas.iter().map(|d| d.0.iter().map(|b| (*b, self.botoes.pegar(*b, c.controle))).collect()).collect();
        let (f, cor) = (&self.fontes, &c.cores);
        self.rodape.visual.SetOffset(Vector3 { X: 0., Y: m.h - m.u(PE), Z: 0. })?;
        self.rodape.paint(m.w, m.u(PE), 1., |p: &mut Painter| {
            p.fill(rect(m.u(BORDA), 0., m.w - m.u(BORDA) * 2., 1.), 0., Color::WHITE.alpha(0.1));
            if let Some(v) = c.andamento {
                let h = m.u(3.).max(2.);
                p.fill(rect(m.u(BORDA), 0., ((m.w - m.u(BORDA) * 2.) * v.clamp(0.01, 1.)).round(), h), h / 2., cor.acento);
            }
            let (lado, h) = (m.u(24.), m.u(PE));
            // Da direita para a esquerda; o texto do rodapé fica com o resto.
            let mut x = m.w - m.u(BORDA) - m.u(4.);
            if let Some((dito, pode)) = &c.confirmar {
                let em = |o: Onde| c.lugar(o).map_or(rect(0., 0., 0., 0.), |r| rect(r.x, r.y - m.h + m.u(PE), r.w, r.h));
                let (sim, nao) = (em(Onde::Confirmar), em(Onde::Desistir));
                p.fill(sim, m.u(11.), if *pode { cor.acento.alpha(0.85) } else { Color::WHITE.alpha(0.06) });
                letra(p, f.normal, dito, sim.inset(m.u(10.), 0.), if *pode { Color::BLACK.alpha(0.9) } else { cor.texto.alpha(0.4) }, Lado::Meio);
                p.fill(nao, m.u(11.), Color::WHITE.alpha(0.08));
                letra(p, f.normal, "Desistir", nao, cor.texto, Lado::Meio);
                x = nao.x - m.u(14.);
            }
            for ((_, rotulo), glifos) in c.dicas.iter().zip(&botoes).rev() {
                let w = largura(f.pequena, rotulo) as f32 + 2.;
                x -= w;
                letra(p, f.pequena, rotulo, rect(x, 0., w, h), cor.texto.alpha(0.8), Lado::Esquerda);
                x -= m.u(5.);
                for (b, img) in glifos.iter().rev() {
                    x -= lado;
                    let r = rect(x, ((h - lado) / 2.).round(), lado, lado);
                    match img {
                        Some(i) => p.image_fit(i, r, 1.),
                        None => {
                            p.stroke(r.inset(1., 1.), lado / 2., m.u(1.).max(1.), cor.texto.alpha(0.6));
                            // "Menu" não cabe na bolinha: o sinal dele cabe.
                            let nome = Some(b.fallback(c.controle)).filter(|n| n.chars().count() < 3).unwrap_or("≡");
                            letra(p, f.pequena, nome, r, cor.texto, Lado::Meio);
                        }
                    }
                    x -= m.u(2.);
                }
                x -= m.u(12.);
            }
            letra(p, f.pequena, &c.rodape, rect(m.u(BORDA) + m.u(6.), 0., (x - m.u(BORDA) - m.u(12.)).max(0.), h), cor.texto.alpha(0.66), Lado::Esquerda);
        })?;
        // A folha com os botões de todos os controles tem meio mega, e os daqui já foram recortados.
        self.botoes.folha = None;
        Ok(())
    }

    fn rolar_puxador(&self, c: &Cena, antes: Option<&Cena>, m: &Motion) -> Result<()> {
        let r = c.medidas.puxador(c.total, c.rolagem);
        let era = antes.and_then(|a| a.medidas.puxador(a.total, a.rolagem));
        if r == era && antes.is_some() {
            return Ok(());
        }
        self.puxador.visual.SetIsVisible(r.is_some())?;
        let Some(r) = r else { return Ok(()) };
        if era.is_none_or(|e| (e.w, e.h) != (r.w, r.h)) {
            self.puxador.paint(r.w, r.h.ceil(), 1., |p: &mut Painter| p.fill(rect(0., 0., r.w, r.h), r.w / 2., Color::WHITE.alpha(0.34)))?;
        }
        glide(&self.puxador.visual, r.x, r.y, m.follow().filter(|_| era.is_some()))
    }

    fn pintar_pergunta(&self, c: &Cena, estava: bool) -> Result<()> {
        self.pergunta.visual.SetIsVisible(c.pergunta.is_some())?;
        let Some(q) = &c.pergunta else { return Ok(()) };
        let (m, f, cor) = (&c.medidas, &self.fontes, &c.cores);
        let (r, botoes) = c.pergunta_em();
        self.pergunta.paint(m.w, m.h, 1., |p: &mut Painter| {
            p.fill(rect(0., 0., m.w, m.h), m.u(RAIO), Color::BLACK.alpha(0.5));
            p.fill(r, m.u(20.), rgb(0x24201d).alpha(0.98));
            p.stroke(r, m.u(20.), 1., Color::WHITE.alpha(0.2));
            letra(p, f.normal, &q.titulo, rect(r.x + m.u(22.), r.y + m.u(14.), r.w - m.u(44.), m.u(32.)), cor.texto, Lado::Esquerda);
            if let Some(b) = (!q.texto.is_empty()).then(|| ()).and_then(|()| escrever_assim(f.pequena, &q.texto, (r.w - m.u(44.)) as i32, m.u(66.) as i32, cor.texto.alpha(0.75), DT_WORDBREAK | DT_EDITCONTROL)) {
                p.image_at(&b, r.x + m.u(22.), r.y + m.u(50.));
            }
            // Há mais para cima ou para baixo.
            for (ha, sinal, y) in [(q.de > 0, "\u{E70E}", r.y + m.u(38.)), (q.de + q.botoes.len() < q.tantos, "\u{E70D}", r.bottom() - m.u(17.))] {
                if ha {
                    letra(p, f.sinal, sinal, rect(r.x, y, r.w, m.u(16.)), cor.texto.alpha(0.7), Lado::Meio);
                }
            }
            for (i, (nome, b)) in q.botoes.iter().zip(&botoes).enumerate() {
                let nele = c.foco == Some(Onde::Botao(q.de + i));
                p.fill(*b, m.u(12.), if nele { cor.acento.alpha(0.85) } else { Color::WHITE.alpha(0.08) });
                letra(p, f.normal, nome, *b, if nele { Color::BLACK.alpha(0.9) } else { cor.texto }, Lado::Meio);
            }
        })?;
        if !estava {
            fade(&self.pergunta.visual, Some(0.), 1., movimento().content_in(), Duration::ZERO)?;
        }
        Ok(())
    }

    /// O cursor andou: a luz vai com ele, e o que está debaixo acende.
    pub fn cursor(&mut self, ponto: Option<(f32, f32)>, sobre: Option<Onde>) {
        let _ = self.mexer(ponto, sobre);
    }

    fn mexer(&mut self, ponto: Option<(f32, f32)>, sobre: Option<Onde>) -> Result<()> {
        let m = movimento();
        let Some(c) = &self.cena else { return Ok(()) };
        if let Some((x, y)) = ponto {
            self.luz.InsertScalar(h!("x"), x + c.medidas.canto.0)?;
            self.luz.InsertScalar(h!("y"), y + c.medidas.canto.1)?;
        }
        if std::mem::replace(&mut self.aceso, ponto.is_some()) != ponto.is_some() {
            go(&self.luz, h!("k"), None, ponto.is_some() as u8 as f32, m.follow(), Duration::ZERO)?;
        }
        // O que já tem o anel não precisa da gota também; a pergunta acende os botões dela.
        let r = sobre.filter(|o| c.foco != Some(*o) && !matches!(o, Onde::Botao(_) | Onde::Rolagem)).and_then(|o| self.destaque(c, o));
        match r {
            Some(r) => self.gota.ir(r, &m),
            None => self.gota.sumir(&m),
        }
    }

    /// Escreve o que se arrasta: o que é, e o que soltar aqui faz. `None`: nada mais se arrasta.
    pub fn levar(&self, dito: Option<(&str, &str)>) {
        let _ = self.levado.visual.SetIsVisible(dito.is_some());
        let (Some((o_que, faz)), Some(c)) = (dito, &self.cena) else { return };
        let (m, f, cor) = (&c.medidas, &self.fontes, &c.cores);
        let w = (largura(f.normal, o_que).max(largura(f.pequena, faz)) as f32 + m.u(30.)).min(m.u(340.));
        let _ = self.levado.paint(w, m.u(54.), 1., |p: &mut Painter| {
            let r = rect(0., 0., w, m.u(54.));
            p.fill(r, m.u(12.), rgb(0x24201d).alpha(0.96));
            p.stroke(r, m.u(12.), 1., cor.acento.alpha(0.7));
            letra(p, f.normal, o_que, rect(m.u(14.), m.u(5.), w - m.u(28.), m.u(24.)), cor.texto, Lado::Esquerda);
            letra(p, f.pequena, faz, rect(m.u(14.), m.u(28.), w - m.u(28.), m.u(20.)), cor.texto.alpha(0.75), Lado::Esquerda);
        });
    }
    /// Ele vai com o cursor, sem mola: atrasado, pareceria solto.
    pub fn levado_em(&self, p: (f32, f32)) {
        let Some(c) = &self.cena else { return };
        let m = &c.medidas;
        let (x, y) = ((p.0 + m.u(16.)).min(m.w - m.u(200.)), (p.1 + m.u(18.)).min(m.h - m.u(56.)));
        let _ = self.levado.visual.SetOffset(Vector3 { X: x.round(), Y: y.round(), Z: 0. });
    }

    /// O clarão do clique, ou do A.
    pub fn apertar(&mut self, o: Onde, em: Option<(f32, f32)>) {
        let Some(c) = &self.cena else { return };
        let (Some(r), m) = (self.destaque(c, o), movimento()) else { return };
        let at = em.map_or((r.cx(), r.cy()), |p| (p.0 + c.medidas.canto.0, p.1 + c.medidas.canto.1));
        if let Ok(v) = bloom(&self.gfx, r, 12. * c.medidas.k, at, Color::WHITE.alpha(0.3), m.bloom()) {
            if self.vidro.content.Children().and_then(|f| f.InsertAtTop(&v)).is_ok() {
                if let Ok(v) = v.cast() {
                    self.saindo.push((v, Instant::now() + m.bloom()));
                }
            }
        }
    }
}

impl Drop for Painel {
    fn drop(&mut self) {
        let _ = self.lateral_corte.Children().and_then(|c| c.RemoveAll());
        unsafe { self.fontes.soltar() };
        crate::barra_vidro::soltar_rascunho();
        self.gfx.trim();
    }
}
