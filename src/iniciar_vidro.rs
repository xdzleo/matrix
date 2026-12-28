//! O MENU INICIAR EM VIDRO: o painel acima da barra, com o mesmo vidro, a mesma luz e as mesmas
//! molas dela (`barra_vidro`). Aqui só se mede e se desenha; quem sabe o que mostrar e o que fazer
//! é `iniciar`.
//!
//! CADA APP É UMA FOLHA: ao digitar, quem continua na lista escorrega até o lugar novo em vez de
//! piscar, e um ícone que chega repinta só o dele. Fechado o menu, tudo isto é solto.
use crate::barra_vidro::{do_icone, escrever, largura, movimento, Cores, Dica, Fontes, Gota, ALTURA};
use crate::smooth::cores::{rgb, Color};
use crate::smooth::gfx::{Gfx, Layer};
use crate::smooth::molas::Motion;
use crate::smooth::pecas::{bloom, glide, light};
use crate::smooth::pincel::{Bitmap, Painter};
use crate::smooth::vidro::{fade, go, scale, ui_color, Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_EDITCONTROL, DT_LEFT, DT_VCENTER, DT_SINGLELINE, DT_WORDBREAK};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

pub const COLUNAS: usize = 6;
/// O painel, nas unidades do desenho da barra.
const LARGURA: f32 = 620.;
const BORDA: f32 = 19.;
const LINHA: f32 = 92.;
/// Tudo o que não é a grade dos fixados.
const RESTO: f32 = 288.;
/// O que sobra em volta do painel, para a sombra dele.
const MARGEM: f32 = 40.;
const ICONE: f32 = 36.;
const RAIO: f32 = 26.;

/* TODOS OS APPS, o painel grande: as abas em cima, os apps em fileiras por letra, com a letra na
 * margem, e todas as letras num trilho à direita. */
const LARGURA_TUDO: f32 = 1080.;
const LINHA_TUDO: f32 = 100.;
const ICONE_TUDO: f32 = 44.;
const TOPO_TUDO: f32 = 122.;
const PE_TUDO: f32 = 70.;
/// A margem das letras, e o trilho delas.
const CALHA: f32 = 40.;
const TRILHO: f32 = 34.;
const CELULA_TUDO: f32 = 107.;
const FILEIRAS_TUDO: f32 = 6.;

/// Onde está o foco, o cursor ou o clique.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Onde {
    Busca,
    /// O botão ao lado da busca.
    Botao,
    /// As abas de todos os apps.
    Aba(usize),
    /// Um item da grade, contado do primeiro (e não do primeiro à vista).
    Grade(usize),
    Recente(usize),
    /// Suspender, reiniciar, desligar.
    Energia(usize),
    /// Uma letra do trilho, só pelo mouse.
    Letra(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modo {
    Fixados,
    /// A busca, no painel pequeno: toma também o lugar dos recentes.
    Busca,
    /// Todos os apps, no painel grande; a busca feita dali continua nele.
    Tudo,
}

/// Uma fileira da grade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fileira {
    pub de: usize,
    pub quantos: usize,
    /// A letra que começa nesta.
    pub letra: Option<char>,
}

/// O que há na grade e em volta dela.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lista {
    pub fileiras: Vec<Fileira>,
    pub recentes: usize,
    /// Quantas abas há, e qual é a aberta.
    pub abas: usize,
    pub aba: usize,
    /// As letras que há, e a fileira de cada uma.
    pub letras: Vec<(char, usize)>,
    /// A primeira fileira à vista.
    pub rolagem: usize,
}

impl Lista {
    pub fn corrida(itens: usize, colunas: usize) -> Lista {
        let fileiras = (0..itens.div_ceil(colunas)).map(|f| Fileira { de: f * colunas, quantos: colunas.min(itens - f * colunas), letra: None }).collect();
        Lista { fileiras, ..Default::default() }
    }

    /// Cada letra começa uma fileira. `letras`: a de cada item, já em ordem.
    pub fn por_letra(letras: &[char], colunas: usize) -> Lista {
        let mut l = Lista::default();
        let mut de = 0;
        for grupo in letras.chunk_by(|a, b| a == b) {
            l.letras.push((grupo[0], l.fileiras.len()));
            for (n, f) in grupo.chunks(colunas).enumerate() {
                l.fileiras.push(Fileira { de, quantos: f.len(), letra: (n == 0).then_some(grupo[0]) });
                de += f.len();
            }
        }
        l
    }

    pub fn itens(&self) -> usize {
        self.fileiras.last().map_or(0, |f| f.de + f.quantos)
    }

    /// A fileira do item `i`.
    pub fn fileira_de(&self, i: usize) -> usize {
        self.fileiras.partition_point(|f| f.de <= i).saturating_sub(1)
    }

    /// O item da fileira `f` na coluna `c`, ou o último dela.
    pub fn na(&self, f: usize, c: usize) -> Onde {
        let f = self.fileiras[f];
        Onde::Grade(f.de + c.min(f.quantos - 1))
    }

    /// A letra da fileira `f`.
    pub fn letra_da(&self, f: usize) -> Option<usize> {
        self.letras.partition_point(|l| l.1 <= f).checked_sub(1)
    }
}

/// O lugar de cada coisa, em pixels do painel.
#[derive(Clone, Debug, PartialEq)]
pub struct Medidas {
    pub k: f32,
    pub w: f32,
    pub h: f32,
    pub tudo: bool,
    /// O canto do painel na janela do desenho, e o tamanho dela, que é sempre o mesmo: o painel
    /// cresce sem a janela mudar.
    pub canto: (f32, f32),
    pub janela: (f32, f32),
    pub colunas: usize,
    pub busca: Rect,
    pub botao: Rect,
    pub titulo: Rect,
    pub abas: [Rect; 3],
    pub grade: Rect,
    linha: f32,
    calha: f32,
    icone: f32,
    pub trilho: Rect,
    /// Só com os fixados à vista.
    pub titulo_recentes: Rect,
    pub recentes: Rect,
    pub rodape: Rect,
    /// Suspender, reiniciar, desligar e, à esquerda deles e só com o sinal, `BLOQUEAR`.
    pub energia: [Rect; 4],
}

/// O botão que tranca o PC, entre os de energia.
pub const BLOQUEAR: usize = 3;

impl Medidas {
    /// `altura`: a da barra, que dá o tamanho de tudo. `cabe`: a largura da tela e o que há da barra
    /// ao topo dela.
    pub fn novas(altura: i32, cabe: (f32, f32), modo: Modo) -> Medidas {
        let k = altura as f32 / ALTURA;
        let u = |v: f32| (v * k).round();
        let dos_fixados = (((cabe.1 / k - RESTO) / LINHA).floor()).clamp(1., 2.);
        let pequeno = (LARGURA, RESTO + LINHA * dos_fixados);
        // Não se encosta no topo nem nos lados da tela.
        let grande = (LARGURA_TUDO.min(cabe.0 / k - 24.).max(LARGURA), (TOPO_TUDO + LINHA_TUDO * FILEIRAS_TUDO + PE_TUDO).min(cabe.1 / k - 10.).max(pequeno.1));
        let tudo = modo == Modo::Tudo;
        let (w, h) = if tudo { grande } else { pequeno };
        let (w, h) = (u(w), u(h));
        let janela = (u(grande.0) + u(MARGEM) * 2., u(grande.1) + u(MARGEM) * 2.);
        let (dentro, borda) = (w - u(BORDA) * 2., u(BORDA));
        let botao = u(136.);
        let rodape = rect(borda, h - u(62.), dentro, u(52.));
        let (bw, bh, vao) = (u(90.), u(36.), u(6.));
        let topo = rodape.y + ((rodape.h - bh) / 2.).round();
        let [a, b, c] = [2., 1., 0.].map(|i| rect(rodape.right() - bw - (bw + vao) * i, topo, bw, bh));
        let energia = [a, b, c, rect(a.x - vao - bh, topo, bh, bh)];
        let recentes = rect(borda, rodape.y - u(6.) - u(LINHA), dentro, u(LINHA));
        let calha = if tudo { u(CALHA) } else { 0. };
        let grade = match modo {
            Modo::Tudo => rect(borda + calha, u(TOPO_TUDO), dentro - calha - u(TRILHO), h - u(TOPO_TUDO) - u(PE_TUDO)),
            Modo::Busca => rect(borda, u(98.), dentro, u(LINHA) * ((recentes.bottom() - u(98.)) / u(LINHA)).floor().max(1.)),
            Modo::Fixados => rect(borda, u(98.), dentro, u(LINHA) * dos_fixados),
        };
        Medidas {
            k,
            w,
            h,
            tudo,
            canto: (((janela.0 - w) / 2.).round(), janela.1 - u(MARGEM) - h),
            janela,
            colunas: if tudo { ((grade.w / k / CELULA_TUDO).floor() as usize).max(COLUNAS - 2) } else { COLUNAS },
            busca: rect(borda, u(18.), dentro - botao - u(10.), u(44.)),
            botao: rect(w - borda - botao, u(18.), botao, u(44.)),
            titulo: if tudo { rect(borda + u(8.), u(74.), dentro - u(16.), u(32.)) } else { rect(borda + u(8.), u(72.), dentro - u(16.), u(22.)) },
            abas: [0., 1., 2.].map(|i| rect(borda + u(134.) * i, u(74.), u(128.), u(32.))),
            grade,
            linha: if tudo { u(LINHA_TUDO) } else { u(LINHA) },
            calha,
            icone: if tudo { u(ICONE_TUDO) } else { u(ICONE) },
            trilho: rect(w - borda - u(TRILHO) + u(6.), grade.y, u(TRILHO) - u(6.), grade.h),
            titulo_recentes: rect(borda + u(8.), recentes.y - u(24.), dentro - u(16.), u(22.)),
            recentes,
            rodape,
            energia,
        }
    }

    /// O lado do ícone, em pixels.
    pub fn icone(&self) -> i32 {
        self.icone as i32
    }

    /// Quantas fileiras inteiras a grade mostra de uma vez.
    pub fn inteiras(&self) -> usize {
        ((self.grade.h / self.linha).floor() as usize).max(1)
    }

    /// Quantos pixels da lista já subiram. A última página encosta no fim.
    fn subiu(&self, l: &Lista) -> f32 {
        (l.rolagem as f32 * self.linha).min((l.fileiras.len() as f32 * self.linha - self.grade.h).max(0.))
    }

    /// A maior rolagem que ainda muda alguma coisa.
    pub fn fim(&self, l: &Lista) -> usize {
        ((l.fileiras.len() as f32 * self.linha - self.grade.h) / self.linha).ceil().max(0.) as usize
    }

    /// A rolagem que põe a fileira `f` inteira à vista, mexendo o mínimo.
    pub fn rolar_ate(&self, l: &Lista, f: usize) -> usize {
        let (de, ate, subiu) = (f as f32 * self.linha, (f + 1) as f32 * self.linha, self.subiu(l));
        if de < subiu {
            f
        } else if ate > subiu + self.grade.h {
            ((ate - self.grade.h) / self.linha).ceil() as usize
        } else {
            l.rolagem
        }
    }

    /// A primeira e a última fileiras que se veem inteiras.
    pub fn das_inteiras(&self, l: &Lista) -> (usize, usize) {
        let s = self.subiu(l);
        let de = (s / self.linha).ceil() as usize;
        (de, (((s + self.grade.h) / self.linha).floor() as usize).saturating_sub(1).max(de))
    }

    /// As fileiras que se veem, mesmo que só um pedaço.
    fn fileiras_vistas(&self, l: &Lista) -> std::ops::Range<usize> {
        let s = self.subiu(l);
        let ate = (((s + self.grade.h) / self.linha).ceil() as usize).min(l.fileiras.len());
        ((s / self.linha).floor() as usize).min(ate)..ate
    }

    /// As fileiras que se veem, com uma de sobra de cada lado para a rolagem não mostrar um vazio.
    fn fileiras_a_vista(&self, l: &Lista) -> std::ops::Range<usize> {
        let s = self.subiu(l);
        let ate = (((s + self.grade.h) / self.linha).ceil() as usize + 1).min(l.fileiras.len());
        ((s / self.linha).floor() as usize).saturating_sub(1).min(ate)..ate
    }

    /// Os itens dessas fileiras.
    pub fn a_vista(&self, l: &Lista) -> std::ops::Range<usize> {
        let f = &l.fileiras[self.fileiras_a_vista(l)];
        f.first().map_or(0..0, |p| p.de..f.last().map_or(0, |u| u.de + u.quantos))
    }

    fn coluna(&self, em: Rect, c: usize, y: f32) -> Rect {
        let x = |c: usize| (em.x + em.w / self.colunas as f32 * c as f32).round();
        rect(x(c), y, x(c + 1) - x(c), self.linha)
    }

    /// O lugar de `o`; `None` com ele fora da vista.
    pub fn lugar(&self, o: Onde, l: &Lista) -> Option<Rect> {
        match o {
            Onde::Busca => Some(self.busca),
            Onde::Botao => Some(self.botao),
            Onde::Aba(i) => self.abas.get(i).copied().filter(|_| i < l.abas),
            Onde::Grade(i) => {
                let f = l.fileira_de(i);
                let c = i.checked_sub(l.fileiras.get(f)?.de)?;
                let r = self.coluna(self.grade, c, self.grade.y + f as f32 * self.linha - self.subiu(l));
                (i < l.itens() && r.bottom() > self.grade.y + 1. && r.y < self.grade.bottom() - 1.).then_some(r)
            }
            Onde::Recente(i) => (i < COLUNAS).then(|| self.coluna(self.recentes, i, self.recentes.y)),
            Onde::Energia(i) => self.energia.get(i).copied(),
            Onde::Letra(i) => {
                let n = l.letras.len();
                let h = (self.trilho.h / n.max(1) as f32).min(22. * self.k);
                let topo = self.trilho.y + (self.trilho.h - h * n as f32) / 2.;
                (i < n).then(|| rect(self.trilho.x, (topo + h * i as f32).round(), self.trilho.w, h.floor()))
            }
        }
    }

    /// O que há neste ponto do painel.
    pub fn em(&self, x: f32, y: f32, l: &Lista) -> Option<Onde> {
        let dentro = |r: Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
        let da_grade = if dentro(self.grade) { self.a_vista(l) } else { 0..0 };
        [Onde::Busca, Onde::Botao]
            .into_iter()
            .chain((0..l.abas).map(Onde::Aba))
            .chain((0..4).map(Onde::Energia))
            .chain(da_grade.map(Onde::Grade))
            .chain((0..l.recentes).map(Onde::Recente))
            .chain((0..l.letras.len()).map(Onde::Letra))
            .find(|o| self.lugar(*o, l).is_some_and(dentro))
    }

    /// Para onde o direcional leva. A rolagem só muda depois, para o novo foco ficar à vista.
    pub fn vizinho(&self, de: Onde, dx: i32, dy: i32, l: &Lista) -> Onde {
        let (n, cs) = (l.itens(), self.colunas);
        // Entrar numa fileira por cima ou por baixo, na mesma coluna.
        let dos_recentes = |c: usize| (l.recentes > 0).then(|| Onde::Recente(c.min(l.recentes - 1)));
        let ultima = |c: usize| l.fileiras.len().checked_sub(1).map(|f| l.na(f, c));
        // Os botões de energia ficam na metade da direita.
        let da_energia = |c: usize| Onde::Energia((c * 6 / cs).saturating_sub(3).min(2));
        let sobre_a_energia = |i: usize| ((i + 3) * cs).div_ceil(6);
        let abaixo_da_busca = |c: usize| if n > 0 { l.na(0, c) } else { dos_recentes(c).unwrap_or(da_energia(c)) };
        match (de, dx, dy) {
            (Onde::Busca, 1, _) => Onde::Botao,
            (Onde::Botao, -1, _) => Onde::Busca,
            (Onde::Busca | Onde::Botao, _, 1) if l.abas > 0 => Onde::Aba(l.aba),
            (Onde::Busca, _, 1) => abaixo_da_busca(0),
            (Onde::Botao, _, 1) => abaixo_da_busca(cs - 1),
            (Onde::Aba(i), -1, _) => Onde::Aba(i.saturating_sub(1)),
            (Onde::Aba(i), 1, _) => Onde::Aba((i + 1).min(l.abas.saturating_sub(1))),
            (Onde::Aba(_), _, -1) => Onde::Busca,
            (Onde::Aba(i), _, 1) => abaixo_da_busca(i),
            (Onde::Grade(i), -1, _) => Onde::Grade(i.saturating_sub(1)),
            (Onde::Grade(i), 1, _) => Onde::Grade((i + 1).min(n.saturating_sub(1))),
            (Onde::Grade(i), _, y) if y != 0 && n > 0 => {
                let f = l.fileira_de(i);
                let c = i - l.fileiras[f].de;
                if y > 0 {
                    if f + 1 < l.fileiras.len() { l.na(f + 1, c) } else { dos_recentes(c).unwrap_or(da_energia(c)) }
                } else if f > 0 {
                    l.na(f - 1, c)
                } else if l.abas > 0 {
                    Onde::Aba(l.aba)
                } else if c + 2 >= cs {
                    Onde::Botao
                } else {
                    Onde::Busca
                }
            }
            (Onde::Recente(i), -1, _) => Onde::Recente(i.saturating_sub(1)),
            (Onde::Recente(i), 1, _) => Onde::Recente((i + 1).min(l.recentes.saturating_sub(1))),
            (Onde::Recente(i), _, -1) => ultima(i).unwrap_or(Onde::Busca),
            (Onde::Recente(i), _, 1) => da_energia(i),
            (Onde::Energia(0 | BLOQUEAR), -1, _) => Onde::Energia(BLOQUEAR),
            (Onde::Energia(BLOQUEAR), 1, _) => Onde::Energia(0),
            (Onde::Energia(BLOQUEAR), _, -1) => self.vizinho(Onde::Energia(0), 0, -1, l),
            (Onde::Energia(i), -1, _) => Onde::Energia(i.saturating_sub(1)),
            (Onde::Energia(i), 1, _) => Onde::Energia((i + 1).min(2)),
            (Onde::Energia(i), _, -1) => dos_recentes(sobre_a_energia(i)).or(ultima(sobre_a_energia(i))).unwrap_or(if l.abas > 0 { Onde::Aba(l.aba) } else { Onde::Busca }),
            _ => de,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Celula {
    pub chave: String,
    pub nome: String,
    /// O `HBITMAP`; 0 enquanto não chega.
    pub icone: isize,
    /// No quick resume.
    pub guardado: bool,
    /// Já está nos fixados (só em todos os apps).
    pub fixado: bool,
}

/// Tudo o que o menu mostra.
#[derive(Clone, Debug, PartialEq)]
pub struct Cena {
    pub medidas: Medidas,
    pub cores: Cores,
    pub fechado: bool,
    pub busca: String,
    pub botao: &'static str,
    pub titulo: String,
    /// O nome de cada aba e quantos há nela, em todos os apps.
    pub abas: Vec<(&'static str, usize)>,
    pub lista: Lista,
    /// A letra acesa no trilho.
    pub letra: Option<usize>,
    /// Toda a grade.
    pub grade: Vec<Celula>,
    pub recentes: Vec<Celula>,
    /// O que dizer com a grade vazia.
    pub vazio: &'static str,
    pub foco: Option<Onde>,
    /// O botão de energia que espera o segundo aperto, e o que ele avisa.
    pub armado: Option<(usize, String)>,
    pub dicas: Vec<Dica>,
}

struct Viva {
    chave: String,
    /// `None` numa letra da margem.
    o: Option<Onde>,
    celula: Celula,
    /// Na lista, que rola, ou no painel, para os recentes.
    lugar: Rect,
    folha: Layer,
}

/// O que há dentro do vidro. O painel que muda de tamanho troca de casa: a velha apaga, a nova acende.
struct Casa {
    raiz: ContainerVisual,
    topo: Layer,
    titulos: Layer,
    recentes: Layer,
    trilho: Layer,
    /// A letra acesa, por cima da apagada.
    acesa: Layer,
    rodape: Layer,
    /// A janela da lista, que corta o que passa dela, e a lista, que corre por dentro.
    corte: ContainerVisual,
    lista: ContainerVisual,
    subiu: f32,
    vivas: Vec<Viva>,
    /// As folhas de quem saiu, para quem chegar: as da lista e as dos recentes.
    livres: [Vec<Layer>; 2],
}

impl Casa {
    fn nova(gfx: &Rc<Gfx>, m: &Medidas) -> Result<Casa> {
        let c = &gfx.compositor;
        let raiz = c.CreateContainerVisual()?;
        // Daqui para dentro, os pontos são os do painel.
        raiz.SetOffset(Vector3 { X: m.canto.0, Y: m.canto.1, Z: 0. })?;
        let (corte, lista) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        corte.SetClip(&c.CreateInsetClip()?)?;
        corte.Children()?.InsertAtTop(&lista)?;
        raiz.Children()?.InsertAtTop(&corte)?;
        let v = Casa { raiz, topo: gfx.layer()?, titulos: gfx.layer()?, recentes: gfx.layer()?, trilho: gfx.layer()?, acesa: gfx.layer()?, rodape: gfx.layer()?, corte, lista, subiu: 0., vivas: Vec::new(), livres: Default::default() };
        for l in [&v.topo, &v.titulos, &v.recentes, &v.trilho, &v.acesa, &v.rodape] {
            v.raiz.Children()?.InsertAtTop(&l.visual)?;
        }
        Ok(v)
    }
}

/// O que ficou para a mensagem seguinte (ver `Painel::falta`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Falta {
    #[default]
    Nada,
    /// O painel já está se mexendo, e os apps ainda não foram desenhados.
    Apps,
    /// A letra digitada já está na busca, e o que ela achou vem a seguir.
    Achados,
    /// As fileiras de sobra, que ainda não se veem.
    Sobra,
}

/// A casa de todos os apps, montada com o menu parado, antes de alguém pedir.
struct Pronta {
    cena: Cena,
    casa: Casa,
    passo: usize,
}

thread_local! {
    /// Ficam de uma abertura para a outra: a primeira vez de cada letra de uma fonte nova custa dez
    /// vezes as seguintes.
    static FONTES: std::cell::Cell<Fontes> = Default::default();
}

pub struct Painel {
    gfx: Rc<Gfx>,
    _alvo: DesktopWindowTarget,
    vidro: Glass,
    /// O cursor (x, y) e quanto a luz dele está acesa (k).
    luz: CompositionPropertySet,
    gota: Gota,
    anel: Gota,
    casa: Casa,
    saindo: Vec<(Visual, Instant)>,
    sobre: Option<Rect>,
    aceso: bool,
    fontes: Fontes,
    cena: Option<Cena>,
    falta: Falta,
    pronta: Option<Pronta>,
}

fn forma(m: &Medidas) -> Shape {
    Shape { rect: rect(m.canto.0, m.canto.1, m.w, m.h), radius: RAIO * m.k }
}

impl Painel {
    /// `fundo`: uma foto no lugar do que está atrás da janela (as fotos de teste).
    pub fn novo(gfx: Rc<Gfx>, janela: HWND, cena: &Cena, fundo: Option<CompositionBrush>) -> Result<Painel> {
        let (c, m) = (gfx.compositor.clone(), &cena.medidas);
        let (k, area) = (m.k, m.janela);
        let alvo = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(janela, false)? };
        let raiz = c.CreateContainerVisual()?;
        alvo.SetRoot(&raiz)?;
        let fundo = match fundo {
            _ if cena.fechado => Backdrop::Solid,
            Some(b) => Backdrop::Wallpaper(b),
            None => Backdrop::Live,
        };
        let vidro = Glass::new(&gfx, area)?;
        let v = cena.cores.vidro;
        // Um painel cheio de letras pede um vidro um pouco mais escuro que o da barra.
        let paleta = Palette { tint: (v.tint.0.alpha(0.5), v.tint.1.alpha(0.66)), ..v };
        vidro.style(&GlassStyle::new(&gfx, fundo, k, 0.8)?, &paleta)?;
        vidro.set_anchor(0.5, 1.)?;
        raiz.Children()?.InsertAtTop(&vidro.root)?;
        vidro.move_to(forma(m), None)?;

        let dentro = vidro.content.Children()?;
        let lustre = c.CreateSpriteVisual()?;
        lustre.StartAnimation(h!("Offset"), &vidro.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        lustre.StartAnimation(h!("Size"), &vidro.expr(&HSTRING::from(format!("Vector2(g.w, {})", (90. * k).round())))?)?;
        let b = c.CreateLinearGradientBrush()?;
        b.SetStartPoint(Vector2 { X: 0., Y: 0. })?;
        b.SetEndPoint(Vector2 { X: 0., Y: 1. })?;
        for (t, a) in [(0., 0.14), (0.45, 0.04), (1., 0.)] {
            b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(t, ui_color(Color::WHITE.alpha(a)))?)?;
        }
        lustre.SetBrush(&b)?;
        dentro.InsertAtTop(&lustre)?;
        let luz = Self::luz_do_cursor(&gfx, &vidro, area, k)?;

        let branco = Color::WHITE;
        let gota = Gota::nova(&gfx, area, 16. * k, branco.alpha(0.11), branco.alpha(0.3), 1.)?;
        let a = cena.cores.acento;
        let anel = Gota::nova(&gfx, area, 16. * k, a.alpha(0.24), a, (2. * k).round().max(1.))?;
        dentro.InsertAtTop(&gota.visual)?;
        dentro.InsertAtTop(&anel.visual)?;
        let casa = Casa::nova(&gfx, m)?;
        dentro.InsertAtTop(&casa.raiz)?;
        let mut fontes = FONTES.take();
        unsafe { fontes.acertar((k * ALTURA).round() as i32) };
        Ok(Painel { gfx, _alvo: alvo, vidro, luz, gota, anel, casa, saindo: Vec::new(), sobre: None, aceso: false, fontes, cena: None, falta: Falta::Nada, pronta: None })
    }

    /// Um clarão que anda com o cursor, e a borda acesa perto dele: como na barra.
    pub(crate) fn luz_do_cursor(gfx: &Gfx, g: &Glass, area: (f32, f32), k: f32) -> Result<CompositionPropertySet> {
        let c = &gfx.compositor;
        let luz = c.CreatePropertySet()?;
        for n in [h!("x"), h!("y"), h!("k")] {
            luz.InsertScalar(n, 0.)?;
        }
        let conta = |e: String| -> Result<ExpressionAnimation> {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
            e.SetReferenceParameter(h!("l"), &luz)?;
            Ok(e)
        };
        let d = 320. * k;
        let clarao = c.CreateSpriteVisual()?;
        clarao.SetSize(Vector2 { X: d, Y: d })?;
        clarao.SetBrush(&light(c, Color::WHITE.alpha(0.1))?)?;
        clarao.StartAnimation(h!("Offset"), &conta(format!("Vector3(l.x - {m}, l.y - {m}, 0)", m = d / 2.))?)?;
        clarao.StartAnimation(h!("Opacity"), &conta("l.k".into())?)?;
        g.content.Children()?.InsertAtTop(&clarao)?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &g.expr(h!("Vector2(g.px - g.w * g.ax + 0.75, g.py - g.h * g.ay + 0.75)"))?)?;
        geo.StartAnimation(h!("Size"), &g.expr(h!("Vector2(Max(g.w - 1.5, 0), Max(g.h - 1.5, 0))"))?)?;
        geo.SetCornerRadius(Vector2 { X: RAIO * k - 0.75, Y: RAIO * k - 0.75 })?;
        let f = c.CreateSpriteShapeWithGeometry(&geo)?;
        f.SetStrokeThickness(1.5)?;
        let b = light(c, Color::WHITE.alpha(0.9))?;
        b.SetMappingMode(CompositionMappingMode::Absolute)?;
        b.SetEllipseRadius(Vector2 { X: 130. * k, Y: 130. * k })?;
        b.StartAnimation(h!("EllipseCenter"), &conta("Vector2(l.x, l.y)".into())?)?;
        f.SetStrokeBrush(&b)?;
        let borda = c.CreateShapeVisual()?;
        borda.SetSize(Vector2 { X: area.0, Y: area.1 })?;
        borda.Shapes()?.Append(&f)?;
        borda.StartAnimation(h!("Opacity"), &conta("l.k".into())?)?;
        g.above.Children()?.InsertAtTop(&borda)?;
        Ok(luz)
    }

    /// Nasce do botão da barra: `de` é o ponto dele na janela.
    pub fn entrar(&self, de: (f32, f32)) {
        let _ = self.vidro.pop_in(de, movimento().popover());
    }

    /// Vai embora; devolve quanto esperar para soltar tudo.
    pub fn sair(&self) -> Duration {
        let t = movimento().popover();
        let _ = self.vidro.pop_out(t);
        t
    }

    pub fn mostrar(&mut self, cena: Cena) {
        let refez = self.gfx.recover();
        if refez {
            self.cena = None;
            self.pronta = None;
            self.casa.vivas.iter_mut().for_each(|v| v.celula.icone = -1);
        }
        self.recolher();
        if self.cena.as_ref() == Some(&cena) && self.falta == Falta::Nada {
            return;
        }
        if let Err(e) = self.refazer(&cena) {
            eprintln!("iniciar: o painel não se refez ({e})");
        }
        self.cena = Some(cena);
    }

    /// O movimento começa na hora: abrir, mudar de tamanho e digitar, só com o que está em volta da
    /// grade, e rolar, só com o que se vê. Com `true`, `mostrar` tem de ser chamado de novo já.
    pub fn falta(&self) -> bool {
        self.falta != Falta::Nada
    }

    /// Monta um pedaço da casa de todos os apps, para o botão só ter de mostrá-la. `true`: falta mais.
    pub fn adiantar(&mut self, cena: impl FnOnce() -> Cena) -> bool {
        let feito: Result<Pronta> = self.pronta.take().map_or_else(
            || {
                let cena = cena();
                Ok(Pronta { casa: Casa::nova(&self.gfx, &cena.medidas)?, cena, passo: 0 })
            },
            Ok,
        );
        let Ok(mut p) = feito else { return false };
        let mais = self.montar(&mut p);
        self.pronta = mais.is_ok().then_some(p);
        mais.unwrap_or(false)
    }

    fn montar(&mut self, p: &mut Pronta) -> Result<bool> {
        std::mem::swap(&mut self.casa, &mut p.casa);
        let feito = match p.passo {
            0 => self.pintar_topo(&p.cena),
            1 => self.pintar_titulos(&p.cena),
            2 => self.pintar_trilho(&p.cena),
            3 => self.acender_letra(&p.cena),
            4 => self.pintar_rodape(&p.cena),
            _ => Ok(()),
        };
        std::mem::swap(&mut self.casa, &mut p.casa);
        feito?;
        p.passo += 1;
        Ok(p.passo < 5)
    }

    fn recolher(&mut self) {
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
    }

    fn refazer(&mut self, cena: &Cena) -> Result<()> {
        let m = movimento();
        let mut antes = self.cena.take();
        let faltava = std::mem::take(&mut self.falta);
        let parada = antes.as_ref() == Some(cena);
        if antes.is_none() {
            self.falta = Falta::Apps;
        } else if antes.as_ref().is_some_and(|a| a.medidas.tudo != cena.medidas.tudo) {
            antes = self.mudar_de_casa(cena, &m)?;
            self.falta = Falta::Apps;
        } else if antes.as_ref().is_some_and(|a| a.busca != cena.busca) && faltava != Falta::Apps {
            self.falta = Falta::Achados;
        }
        let mudou = |f: &dyn Fn(&Cena) -> bool| antes.as_ref().is_none_or(f);
        if mudou(&|a| (&a.busca, a.botao) != (&cena.busca, cena.botao)) {
            self.pintar_topo(cena)?;
        }
        if mudou(&|a| (&a.titulo, &a.abas, a.lista.aba, &a.medidas, a.vazio, a.recentes.is_empty(), a.grade.is_empty()) != (&cena.titulo, &cena.abas, cena.lista.aba, &cena.medidas, cena.vazio, cena.recentes.is_empty(), cena.grade.is_empty())) {
            self.pintar_titulos(cena)?;
        }
        if mudou(&|a| (&a.medidas, a.recentes.is_empty()) != (&cena.medidas, cena.recentes.is_empty())) {
            self.pintar_recentes(cena)?;
        }
        let outras = mudou(&|a| a.lista.letras != cena.lista.letras);
        if outras {
            self.pintar_trilho(cena)?;
        }
        if outras || mudou(&|a| a.letra != cena.letra) {
            self.acender_letra(cena)?;
        }
        if mudou(&|a| (&a.armado, &a.dicas) != (&cena.armado, &cena.dicas)) {
            self.pintar_rodape(cena)?;
        }
        if self.falta != Falta::Nada {
            return Ok(());
        }
        let (dos_apps, da_sobra) = (faltava == Falta::Apps, faltava == Falta::Sobra);
        let tudo = dos_apps || faltava == Falta::Achados;
        if tudo || da_sobra && parada || mudou(&|a| (&a.grade, &a.recentes, &a.lista, &a.medidas) != (&cena.grade, &cena.recentes, &cena.lista, &cena.medidas)) {
            self.celulas(cena, &m, dos_apps, da_sobra && parada)?;
        } else if da_sobra {
            self.falta = Falta::Sobra;
        }
        if tudo || mudou(&|a| (a.foco, &a.lista, &a.medidas) != (cena.foco, &cena.lista, &cena.medidas)) {
            match cena.foco.and_then(|f| Some(self.destaque(cena, f, cena.medidas.lugar(f, &cena.lista)?))) {
                Some(r) => self.anel.ir(r, &m)?,
                None => self.anel.sumir(&m)?,
            }
        }
        Ok(())
    }

    /// Devolve o que a casa nova já mostra, se ela estava pronta.
    fn mudar_de_casa(&mut self, cena: &Cena, m: &Motion) -> Result<Option<Cena>> {
        let (nova, mostra) = match self.pronta.take().filter(|p| (&p.cena.medidas, &p.cena.cores) == (&cena.medidas, &cena.cores)) {
            Some(mut p) => {
                while self.montar(&mut p)? {}
                (p.casa, Some(p.cena))
            }
            None => (Casa::nova(&self.gfx, &cena.medidas)?, None),
        };
        self.vidro.content.Children()?.InsertAtTop(&nova.raiz)?;
        let velha = std::mem::replace(&mut self.casa, nova);
        let t = m.content_out();
        fade(&velha.raiz, None, 0., t, Duration::ZERO)?;
        self.saindo.push((velha.raiz.cast()?, Instant::now() + t));
        self.gota.sumir(m)?;
        self.anel.sumir(m)?;
        self.sobre = None;
        fade(&self.casa.raiz, Some(0.), 1., m.content_in(), t / 2)?;
        self.vidro.move_to(forma(&cena.medidas), if cena.medidas.tudo { m.panel() } else { m.retreat() })?;
        Ok(mostra)
    }

    /// O destaque em volta de `o`, já nos pontos da janela.
    fn destaque(&self, cena: &Cena, o: Onde, r: Rect) -> Rect {
        let m = &cena.medidas;
        let mut r = r;
        if matches!(o, Onde::Grade(_) | Onde::Recente(_)) {
            let folga = (2. * m.k).round();
            r = r.inset(folga, folga);
        }
        if let Onde::Grade(_) = o {
            // Uma fileira cortada pela borda da lista tem o destaque cortado também.
            let (de, ate) = (r.y.max(m.grade.y), r.bottom().min(m.grade.bottom()));
            r = rect(r.x, de, r.w, (ate - de).max(0.));
        }
        rect(r.x + m.canto.0, r.y + m.canto.1, r.w, r.h)
    }

    fn pintar_topo(&self, cena: &Cena) -> Result<()> {
        let (m, k, f, c) = (&cena.medidas, cena.medidas.k, &self.fontes, &cena.cores);
        let u = |v: f32| (v * k).round();
        let (b, e) = (m.busca, m.botao);
        let texto_x = u(44.);
        let cabe = b.w - texto_x - u(18.);
        // Longo demais, mostra o fim: é onde se está digitando.
        let mut dito: String = cena.busca.clone();
        while largura(f.normal, &dito) as f32 > cabe && dito.chars().count() > 1 {
            dito.remove(0);
        }
        let w = largura(f.normal, &dito) as f32;
        let convite = if crate::indice_arquivos::ligado() { "Buscar apps, jogos e arquivos" } else { "Buscar apps e jogos" };
        let texto = if dito.is_empty() { escrever(f.normal, convite, cabe as i32, b.h as i32, c.texto.alpha(0.5), false) } else { escrever(f.normal, &dito, cabe as i32 + 2, b.h as i32, c.texto, false) };
        let lupa = escrever(f.sinal_maior, "\u{E721}", texto_x as i32, b.h as i32, c.texto.alpha(0.72), true);
        let botao = escrever(f.pequena, cena.botao, e.w as i32, e.h as i32, c.texto.alpha(0.9), true);
        self.casa.topo.paint(m.w, b.bottom() + 1., 1., |p: &mut Painter| {
            for r in [b, e] {
                p.fill(r, u(16.), Color::WHITE.alpha(0.08));
                p.stroke(r, u(16.), 1., Color::WHITE.alpha(0.15));
            }
            if let Some(l) = &lupa {
                p.image_at(l, b.x, b.y);
            }
            if let Some(t) = &texto {
                p.image_at(t, b.x + texto_x, b.y);
            }
            // O traço de onde a letra vai cair.
            p.fill(rect(b.x + texto_x + if dito.is_empty() { -u(5.) } else { w + u(1.) }, b.y + u(12.), u(2.).max(1.), b.h - u(24.)), 1., c.acento);
            if let Some(t) = &botao {
                p.image_at(t, e.x, e.y);
            }
        })
    }

    fn pintar_titulos(&self, cena: &Cena) -> Result<()> {
        let (m, f, c) = (&cena.medidas, &self.fontes, &cena.cores);
        let fraco = c.texto.alpha(0.66);
        let topo = m.titulo.y;
        if !cena.abas.is_empty() {
            return self.pintar_abas(cena);
        }
        let titulo = escrever(f.pequena, &cena.titulo, m.titulo.w as i32, m.titulo.h as i32, fraco, false);
        let vazio = cena.grade.is_empty().then(|| escrever(f.normal, cena.vazio, m.grade.w as i32, m.grade.h as i32, fraco, true)).flatten();
        self.casa.titulos.paint(m.w, if vazio.is_some() { m.grade.bottom() - topo } else { m.titulo.h }, 1., |p: &mut Painter| {
            for (t, r) in [(&titulo, m.titulo), (&vazio, m.grade)] {
                if let Some(t) = t {
                    p.image_at(t, r.x, r.y - topo);
                }
            }
        })?;
        self.casa.titulos.visual.SetOffset(Vector3 { X: 0., Y: topo, Z: 0. })
    }

    fn pintar_recentes(&self, cena: &Cena) -> Result<()> {
        let (r, folha) = (cena.medidas.titulo_recentes, &self.casa.recentes);
        folha.visual.SetIsVisible(!cena.recentes.is_empty())?;
        if cena.recentes.is_empty() {
            return Ok(());
        }
        let t = escrever(self.fontes.pequena, "Recentes", r.w as i32, r.h as i32, cena.cores.texto.alpha(0.66), false);
        folha.paint(r.w, r.h, 1., |p: &mut Painter| {
            if let Some(t) = &t {
                p.image_at(t, 0., 0.);
            }
        })?;
        folha.visual.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0. })
    }

    /// As abas de todos os apps, cada uma com quantos há nela.
    fn pintar_abas(&self, cena: &Cena) -> Result<()> {
        let (m, k, f, c) = (&cena.medidas, cena.medidas.k, &self.fontes, &cena.cores);
        let u = |v: f32| (v * k).round();
        let topo = m.titulo.y;
        let vazio = cena.grade.is_empty().then(|| escrever(f.normal, cena.vazio, m.grade.w as i32, m.grade.h as i32, c.texto.alpha(0.66), true)).flatten();
        self.casa.titulos.paint(m.w, if vazio.is_some() { m.rodape.y } else { m.grade.y } - topo, 1., |p: &mut Painter| {
            for (i, (nome, quantos)) in cena.abas.iter().enumerate() {
                let r = m.abas[i];
                let r = rect(r.x, r.y - topo, r.w, r.h);
                let nela = i == cena.lista.aba;
                if nela {
                    p.fill(r, u(16.), c.acento.alpha(0.24));
                    p.stroke(r, u(16.), 1., c.acento.alpha(0.6));
                } else {
                    p.fill(r, u(16.), Color::WHITE.alpha(0.06));
                }
                let quantos = quantos.to_string();
                let (wn, wq, vao) = (largura(f.pequena, nome) as f32 + 1., largura(f.pequena, &quantos) as f32 + 1., u(7.));
                let x = r.x + ((r.w - wn - vao - wq) / 2.).round();
                if let Some(t) = escrever(f.pequena, nome, wn as i32, r.h as i32, c.texto.alpha(if nela { 1. } else { 0.82 }), false) {
                    p.image_at(&t, x, r.y);
                }
                if let Some(t) = escrever(f.pequena, &quantos, wq as i32, r.h as i32, c.texto.alpha(0.5), false) {
                    p.image_at(&t, x + wn + vao, r.y);
                }
            }
            // A lista corre por baixo deste fio.
            p.fill(rect(m.rodape.x, m.grade.y - topo - 1., m.rodape.w, 1.), 0., Color::WHITE.alpha(0.13));
            if let Some(v) = &vazio {
                p.image_at(v, m.grade.x, m.grade.y - topo);
            }
        })?;
        self.casa.titulos.visual.SetOffset(Vector3 { X: 0., Y: topo, Z: 0. })
    }

    /// Todas as letras que há, à direita. A de agora se acende por cima (`acender_letra`).
    fn pintar_trilho(&self, cena: &Cena) -> Result<()> {
        let (m, f, c) = (&cena.medidas, &self.fontes, &cena.cores);
        self.casa.trilho.visual.SetIsVisible(!cena.lista.letras.is_empty())?;
        if cena.lista.letras.is_empty() {
            return Ok(());
        }
        let t = m.trilho;
        self.casa.trilho.paint(t.w, t.h, 1., |p: &mut Painter| {
            for (i, (l, _)) in cena.lista.letras.iter().enumerate() {
                let Some(r) = m.lugar(Onde::Letra(i), &cena.lista) else { continue };
                if let Some(b) = escrever(f.pequena, &l.to_string(), r.w as i32, r.h as i32, c.texto.alpha(0.6), true) {
                    p.image_at(&b, r.x - t.x, r.y - t.y);
                }
            }
        })?;
        self.casa.trilho.visual.SetOffset(Vector3 { X: t.x, Y: t.y, Z: 0. })
    }

    /// A pílula cheia cobre a letra apagada: mudar de letra desenha uma, e não o trilho todo.
    fn acender_letra(&self, cena: &Cena) -> Result<()> {
        let qual = cena.letra.and_then(|i| Some((cena.lista.letras.get(i)?.0, cena.medidas.lugar(Onde::Letra(i), &cena.lista)?)));
        let folha = &self.casa.acesa;
        folha.visual.SetIsVisible(qual.is_some())?;
        let Some((letra, r)) = qual else { return Ok(()) };
        let l = escrever(self.fontes.pequena, &letra.to_string(), r.w as i32, r.h as i32, rgb(0x1a1208), true);
        folha.paint(r.w, r.h, 1., |p: &mut Painter| {
            p.fill(rect(0., 0., r.w, r.h), r.h / 2., cena.cores.acento);
            if let Some(l) = &l {
                p.image_at(l, 0., 0.);
            }
        })?;
        folha.visual.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0. })
    }

    fn pintar_rodape(&self, cena: &Cena) -> Result<()> {
        let (m, k, f, c) = (&cena.medidas, cena.medidas.k, &self.fontes, &cena.cores);
        let u = |v: f32| (v * k).round();
        let r = m.rodape;
        let topo = r.y - u(4.);
        // Os quatro à direita; à esquerda, o aviso do que espera o segundo aperto ou os botões do controle.
        let cabe = m.energia[BLOQUEAR].x - r.x - u(10.);
        let aviso = cena.armado.as_ref().and_then(|(_, t)| em_linhas(f, t, cabe as i32, r.h as i32, c.texto));
        self.casa.rodape.paint(m.w, m.h - topo, 1., |p: &mut Painter| {
            p.fill(rect(r.x, 0., r.w, 1.), 0., Color::WHITE.alpha(0.13));
            let y = r.y - topo;
            if let Some(a) = &aviso {
                p.image_at(a, r.x + u(8.), y);
            } else {
                let (bola, perto, longe) = (u(20.), u(6.), u(13.));
                let mut x = r.x + u(6.);
                for d in &cena.dicas {
                    let w = largura(f.pequena, d.rotulo) as f32 + 1.;
                    // "LB RB" não cabe numa bola: ela estica.
                    let larga = if d.botao.chars().count() > 1 { largura(f.pequena, d.botao) as f32 + u(14.) } else { bola };
                    if x + larga + perto + w > r.x + cabe {
                        break;
                    }
                    let b = rect(x, y + ((r.h - bola) / 2.).round(), larga, bola);
                    if d.anel {
                        p.stroke(b, bola / 2., (1.5 * k).max(1.), d.cor);
                    } else {
                        p.fill(b, bola / 2., d.cor);
                    }
                    if let Some(t) = escrever(f.pequena, d.botao, larga as i32, bola as i32, if d.anel { d.cor } else { Color::WHITE }, true) {
                        p.image_at(&t, b.x, b.y);
                    }
                    if let Some(t) = escrever(f.pequena, d.rotulo, w as i32, r.h as i32, c.texto.alpha(0.82), false) {
                        p.image_at(&t, x + larga + perto, y);
                    }
                    x += larga + perto + w + longe;
                }
            }
            for (i, (sinal, nome)) in [("\u{E708}", "Suspender"), ("\u{E777}", "Reiniciar"), ("\u{E7E8}", "Desligar"), ("\u{E72E}", "")].into_iter().enumerate() {
                let e = m.energia[i];
                let e = rect(e.x, e.y - topo, e.w, e.h);
                let espera = cena.armado.as_ref().is_some_and(|a| a.0 == i);
                if espera {
                    p.fill(e, u(16.), rgb(0xd13b34).alpha(0.85));
                } else {
                    p.fill(e, u(16.), Color::WHITE.alpha(0.06));
                }
                let nome = if espera { "Confirmar" } else { nome };
                let ws = u(16.);
                if nome.is_empty() {
                    if let Some(t) = escrever(f.sinal, sinal, e.w as i32, e.h as i32, c.texto.alpha(0.9), true) {
                        p.image_at(&t, e.x, e.y);
                    }
                    continue;
                }
                let wn = largura(f.pequena, nome) as f32 + 1.;
                let x = e.x + ((e.w - ws - u(3.) - wn) / 2.).round();
                if let Some(t) = escrever(f.sinal, sinal, ws as i32, e.h as i32, c.texto.alpha(0.9), true) {
                    p.image_at(&t, x, e.y);
                }
                if let Some(t) = escrever(f.pequena, nome, wn as i32, e.h as i32, c.texto.alpha(0.95), false) {
                    p.image_at(&t, x + ws + u(3.), e.y);
                }
            }
        })?;
        self.casa.rodape.visual.SetOffset(Vector3 { X: 0., Y: topo, Z: 0. })
    }

    /// `sobra`: desenha também as fileiras que ainda não se veem; sem isso, se faltar alguma, anota.
    fn celulas(&mut self, cena: &Cena, m: &Motion, primeira: bool, sobra: bool) -> Result<()> {
        let (med, l) = (&cena.medidas, &cena.lista);
        let g = med.grade;
        // A janela da lista leva junto a margem das letras.
        self.casa.corte.SetOffset(Vector3 { X: g.x - med.calha, Y: g.y, Z: 0. })?;
        self.casa.corte.SetSize(Vector2 { X: g.w + med.calha, Y: g.h })?;
        self.rolar(med.subiu(l), med.linha, m, primeira)?;

        let (fileiras, vistas) = (med.fileiras_a_vista(l), med.fileiras_vistas(l));
        let (mut antes_dela, mut nela) = (0, 0);
        let mut quero: Vec<(String, Option<Onde>, Celula, Rect)> = Vec::new();
        for f in fileiras {
            let (fileira, y) = (l.fileiras[f], f as f32 * med.linha);
            // As vistas são seguidas: guarda onde começam e onde acabam.
            if f == vistas.start {
                antes_dela = quero.len();
            }
            if let Some(letra) = fileira.letra {
                let c = Celula { chave: String::new(), nome: letra.to_string(), icone: 0, guardado: false, fixado: false };
                quero.push((format!("l{letra}"), None, c, rect(0., y, med.calha, med.linha)));
            }
            for (c, celula) in cena.grade.iter().skip(fileira.de).take(fileira.quantos).enumerate() {
                quero.push((format!("g{}", celula.chave), Some(Onde::Grade(fileira.de + c)), celula.clone(), med.coluna(rect(med.calha, 0., g.w, 0.), c, y)));
            }
            if vistas.contains(&f) {
                nela = quero.len();
            }
        }
        let da_lista = quero.len();
        for (i, c) in cena.recentes.iter().enumerate() {
            if let Some(r) = med.lugar(Onde::Recente(i), l) {
                quero.push((format!("r{}", c.chave), Some(Onde::Recente(i)), c.clone(), r));
            }
        }
        // Quem sai devolve a folha antes de alguém precisar de uma.
        let ficam: std::collections::HashSet<&str> = quero.iter().map(|q| q.0.as_str()).collect();
        let (velhas, saem): (Vec<Viva>, Vec<Viva>) = std::mem::take(&mut self.casa.vivas).into_iter().partition(|v| ficam.contains(v.chave.as_str()));
        for v in saem {
            v.folha.visual.SetIsVisible(false)?;
            self.casa.livres[matches!(v.o, Some(Onde::Recente(_))) as usize].push(v.folha);
        }
        let mut velhas: std::collections::HashMap<String, Viva> = velhas.into_iter().map(|v| (v.chave.clone(), v)).collect();
        for (n, (chave, o, celula, lugar)) in quero.into_iter().enumerate() {
            let achada = velhas.remove(&chave);
            if achada.is_none() && !sobra && n < da_lista && !(antes_dela..nela).contains(&n) {
                self.falta = Falta::Sobra;
                continue;
            }
            let nasceu = achada.is_none();
            let mut v = match achada {
                Some(v) => v,
                None => {
                    let dos_recentes = matches!(o, Some(Onde::Recente(_)));
                    let folha = match self.casa.livres[dos_recentes as usize].pop() {
                        Some(f) => f,
                        None => {
                            let f = self.gfx.layer()?;
                            if dos_recentes { &self.casa.raiz } else { &self.casa.lista }.Children()?.InsertAtTop(&f.visual)?;
                            f
                        }
                    };
                    folha.visual.SetIsVisible(true)?;
                    Viva { chave, o, celula: celula.clone(), lugar, folha }
                }
            };
            if nasceu || v.celula != celula || v.folha.stale() || (v.lugar.w, v.lugar.h) != (lugar.w, lugar.h) {
                if o.is_some() { self.pintar_celula(&v.folha, &celula, lugar, cena)? } else { self.pintar_letra(&v.folha, &celula.nome, lugar, cena)? }
                v.folha.visual.SetCenterPoint(Vector3 { X: lugar.w / 2., Y: lugar.h / 2., Z: 0. })?;
                v.celula = celula;
            }
            if nasceu || v.lugar != lugar {
                glide(&v.folha.visual, lugar.x, lugar.y, m.follow().filter(|_| !nasceu))?;
            }
            if nasceu {
                // Na abertura elas chegam em onda; depois, só acendem.
                let espera = if primeira { m.wave(n as f32 * 26.) } else { Duration::ZERO };
                fade(&v.folha.visual, Some(0.), 1., m.content_in(), espera)?;
                scale(&v.folha.visual, Some(if primeira { 0.8 } else { 0.92 }), 1., m.follow(), espera)?;
            }
            (v.lugar, v.o) = (lugar, o);
            self.casa.vivas.push(v);
        }
        Ok(())
    }

    /// Leva a lista até `subiu`. De longe (uma letra, uma página) ela só faz o fim do caminho: o
    /// meio dele não está desenhado.
    fn rolar(&mut self, subiu: f32, linha: f32, m: &Motion, primeira: bool) -> Result<()> {
        let anda = subiu - std::mem::replace(&mut self.casa.subiu, subiu);
        if primeira {
            return glide(&self.casa.lista, 0., -subiu, None);
        }
        if anda != 0. {
            let de = (anda.abs() > linha * 1.5).then(|| -subiu + anda.signum() * linha * 0.6);
            match m.follow() {
                Some(s) => go(&self.casa.lista, h!("Offset.Y"), de, -subiu, Some(s), Duration::ZERO)?,
                None => glide(&self.casa.lista, 0., -subiu, None)?,
            }
        }
        Ok(())
    }

    fn pintar_letra(&self, folha: &Layer, letra: &str, lugar: Rect, cena: &Cena) -> Result<()> {
        // Na altura do ícone da fileira.
        let l = escrever(self.fontes.normal, letra, lugar.w as i32, cena.medidas.icone(), cena.cores.acento, true);
        folha.paint(lugar.w, lugar.h, 1., |p: &mut Painter| {
            if let Some(l) = &l {
                p.image_at(l, 0., (11. * cena.medidas.k).round());
            }
        })
    }

    fn pintar_celula(&self, folha: &Layer, c: &Celula, lugar: Rect, cena: &Cena) -> Result<()> {
        let (k, f, cores) = (cena.medidas.k, &self.fontes, &cena.cores);
        let u = |v: f32| (v * k).round();
        let i = cena.medidas.icone;
        let icone = rect(((lugar.w - i) / 2.).round(), u(11.), i, i);
        let img = do_icone(c.icone);
        let letra = if img.is_none() { escrever(f.normal, &c.nome.chars().next().map(|l| l.to_uppercase().to_string()).unwrap_or_default(), i as i32, i as i32, cores.texto, true) } else { None };
        let do_nome = icone.bottom() + u(6.);
        let nome = nome_em_duas(f, &c.nome, (lugar.w - u(10.)) as i32, (lugar.h - do_nome - u(1.)) as i32, cores.texto.alpha(0.94));
        // O quick resume num selo aceso; o fixado, num mais discreto.
        let selo = if c.guardado {
            Some((crate::barra_vidro::VOLTA, cores.acento, rgb(0x1a1208)))
        } else {
            c.fixado.then_some(("\u{E718}", rgb(0x3a3532), cores.texto))
        };
        folha.paint(lugar.w, lugar.h, 1., |p: &mut Painter| {
            match &img {
                // No tamanho certo, ponto por ponto.
                Some(b) if (b.w as f32, b.h as f32) == (i, i) => p.image_at(b, icone.x, icone.y),
                Some(b) => p.image_fit(b, icone, 1.),
                None => {
                    p.fill(icone, i / 4., Color::WHITE.alpha(0.14));
                    if let Some(l) = &letra {
                        p.image_at(l, icone.x, icone.y);
                    }
                }
            }
            if let Some(n) = &nome {
                p.image_at(n, u(5.), do_nome);
            }
            if let Some((sinal, fundo, tinta)) = selo {
                let d = u(17.);
                let s = rect(icone.right() - (d * 0.62).round(), icone.y - (d * 0.3).round(), d, d);
                p.fill(s, d / 2., fundo);
                p.stroke(s, d / 2., 1., Color::WHITE.alpha(0.3));
                if let Some(v) = escrever(f.sinal, sinal, d as i32, d as i32, tinta, true) {
                    p.image_at(&v, s.x, s.y);
                }
            }
        })
    }

    /// O cursor neste ponto do painel, em cima de `sobre`; sem ponto, ele saiu.
    pub fn cursor(&mut self, ponto: Option<(f32, f32)>, sobre: Option<Onde>) {
        let _ = self.mexer(ponto, sobre);
    }

    fn mexer(&mut self, ponto: Option<(f32, f32)>, sobre: Option<Onde>) -> Result<()> {
        let m = movimento();
        let canto = self.cena.as_ref().map_or((0., 0.), |c| c.medidas.canto);
        if let Some((x, y)) = ponto {
            self.luz.InsertScalar(h!("x"), x + canto.0)?;
            self.luz.InsertScalar(h!("y"), y + canto.1)?;
        }
        if std::mem::replace(&mut self.aceso, ponto.is_some()) != ponto.is_some() {
            go(&self.luz, h!("k"), None, ponto.is_some() as u8 as f32, m.follow(), Duration::ZERO)?;
        }
        let Some(cena) = &self.cena else { return Ok(()) };
        let r = sobre.and_then(|o| Some(self.destaque(cena, o, cena.medidas.lugar(o, &cena.lista)?)));
        if self.sobre != r {
            self.sobre = r;
            match r {
                Some(r) => self.gota.ir(r, &m)?,
                None => self.gota.sumir(&m)?,
            }
        }
        Ok(())
    }

    /// O botão desceu em `o`: afunda, e a luz se espalha dali.
    pub fn apertar(&mut self, o: Onde, ponto: Option<(f32, f32)>) {
        let _ = self.afundar(o, ponto);
    }

    fn afundar(&mut self, o: Onde, ponto: Option<(f32, f32)>) -> Result<()> {
        let m = movimento();
        let Some(cena) = self.cena.as_ref().filter(|_| !m.reduced) else { return Ok(()) };
        let Some(lugar) = cena.medidas.lugar(o, &cena.lista) else { return Ok(()) };
        if let Some(v) = self.casa.vivas.iter().find(|v| v.o == Some(o)) {
            scale(&v.folha.visual, None, 0.88, m.feedback(), Duration::ZERO)?;
        }
        let r = self.destaque(cena, o, lugar);
        let ponto = ponto.map(|(x, y)| (x + cena.medidas.canto.0, y + cena.medidas.canto.1));
        let t = m.bloom();
        let luz = bloom(&self.gfx, r, 16. * cena.medidas.k, ponto.unwrap_or((r.cx(), r.cy())), Color::WHITE.alpha(0.34), t)?;
        self.vidro.content.Children()?.InsertAtTop(&luz)?;
        self.saindo.push((luz.cast()?, Instant::now() + t));
        Ok(())
    }

    pub fn soltar(&mut self) {
        let m = movimento();
        for v in &self.casa.vivas {
            let _ = scale(&v.folha.visual, None, 1., m.bounce(), Duration::ZERO);
        }
    }
}

impl Drop for Painel {
    fn drop(&mut self) {
        if FONTES.try_with(|f| f.set(std::mem::take(&mut self.fontes))).is_err() {
            unsafe { self.fontes.soltar() };
        }
        crate::barra_vidro::soltar_rascunho();
        // As folhas já foram: a memória que o pincel guarda para a próxima também vai.
        self.gfx.trim();
    }
}

/// O nome de um app em até duas linhas, no meio, com reticências no que sobrar.
fn nome_em_duas(f: &Fontes, s: &str, w: i32, h: i32, cor: Color) -> Option<Rc<Bitmap>> {
    crate::barra_vidro::escrever_assim(f.pequena, s, w, h, cor, DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL)
}

/// Uma linha no meio da altura ou, se não couber, quantas couberem.
fn em_linhas(f: &Fontes, s: &str, w: i32, h: i32, cor: Color) -> Option<Rc<Bitmap>> {
    let formato = if largura(f.pequena, s) <= w { DT_LEFT | DT_VCENTER | DT_SINGLELINE } else { DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL };
    crate::barra_vidro::escrever_assim(f.pequena, s, w, h, cor, formato)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TELAS: [(i32, (f32, f32)); 5] = [(180, (3840., 1980.)), (60, (1920., 1020.)), (90, (1920., 990.)), (60, (1366., 708.)), (60, (800., 420.))];

    /// Uma lista por letra, com `n` itens em cada uma.
    fn letras(n: &[usize], colunas: usize) -> Lista {
        let v: Vec<char> = n.iter().zip('A'..).flat_map(|(n, l)| vec![l; *n]).collect();
        Lista { abas: 3, ..Lista::por_letra(&v, colunas) }
    }

    #[test]
    fn tudo_cabe_no_painel_e_nada_se_encosta() {
        // 4K a 300%, 1080p a 100% e a 150%, 768p, e uma tela baixa.
        for (altura, cabe) in TELAS {
            for modo in [Modo::Fixados, Modo::Busca, Modo::Tudo] {
                let m = Medidas::novas(altura, cabe, modo);
                assert!(m.h <= cabe.1 && m.w <= cabe.0, "{altura} {cabe:?}: {}x{}", m.w, m.h);
                let mut v = vec![m.busca, m.botao, m.grade, m.rodape];
                match modo {
                    Modo::Fixados => v.extend([m.titulo, m.titulo_recentes, m.recentes]),
                    Modo::Busca => v.push(m.titulo),
                    Modo::Tudo => v.extend(m.abas.into_iter().chain([m.trilho])),
                }
                for (i, a) in v.iter().enumerate() {
                    assert!(a.x >= 0. && a.right() <= m.w && a.y >= 0. && a.bottom() <= m.h, "{altura} {modo:?}: {a:?} em {}x{}", m.w, m.h);
                    for b in &v[i + 1..] {
                        assert!(a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y, "{altura} {modo:?}: {a:?} e {b:?}");
                    }
                }
                assert!(m.energia[..3].windows(2).all(|e| e[0].right() < e[1].x) && m.energia[2].right() <= m.w && m.energia[BLOQUEAR].right() < m.energia[0].x);
                assert_eq!(m.janela, Medidas::novas(altura, cabe, Modo::Fixados).janela, "a janela do desenho não muda");
                assert!(m.canto.0 >= 0. && m.canto.1 >= 0. && m.canto.0 + m.w <= m.janela.0);
                assert_eq!(m.janela.1 - m.canto.1 - m.h, (MARGEM * m.k).round(), "o pé não sai do lugar");
            }
            let h = |m| Medidas::novas(altura, cabe, m).h;
            assert_eq!(h(Modo::Fixados), h(Modo::Busca), "o painel não muda de tamanho ao digitar");
            assert!(h(Modo::Tudo) >= h(Modo::Fixados));
        }
        let m = Medidas::novas(180, (3840., 1980.), Modo::Tudo);
        assert_eq!((m.colunas, m.inteiras()), (9, 4));
    }

    #[test]
    fn cada_letra_comeca_uma_fileira() {
        let l = letras(&[2, 9, 10, 1], 9);
        let f: Vec<_> = l.fileiras.iter().map(|f| (f.de, f.quantos, f.letra)).collect();
        assert_eq!(f, [(0, 2, Some('A')), (2, 9, Some('B')), (11, 9, Some('C')), (20, 1, None), (21, 1, Some('D'))]);
        assert_eq!(l.letras, [('A', 0), ('B', 1), ('C', 2), ('D', 4)]);
        assert_eq!([0, 1, 2, 10, 11, 20, 21].map(|i| l.fileira_de(i)), [0, 0, 1, 1, 2, 3, 4]);
        assert_eq!([0, 3, 4].map(|f| l.letra_da(f)), [Some(0), Some(2), Some(3)]);
        assert_eq!((l.itens(), Lista::default().itens(), Lista::default().letra_da(0)), (22, 0, None));
        assert_eq!(Lista::corrida(8, 6).fileiras.iter().map(|f| f.quantos).collect::<Vec<_>>(), [6, 2]);
    }

    #[test]
    fn a_rolagem_mostra_o_foco_e_para_no_fim() {
        for (altura, cabe) in TELAS {
            for modo in [Modo::Busca, Modo::Tudo] {
                let m = Medidas::novas(altura, cabe, modo);
                let mut l = letras(&[3, 20, 1, 1, 14, 30, 2, 7, 5, 1], m.colunas);
                for f in (0..l.fileiras.len()).chain((0..l.fileiras.len()).rev()) {
                    l.rolagem = m.rolar_ate(&l, f);
                    assert!(l.rolagem <= m.fim(&l));
                    let r = m.lugar(Onde::Grade(l.fileiras[f].de), &l).unwrap();
                    assert!(r.y >= m.grade.y - 0.5 && r.bottom() <= m.grade.bottom() + 0.5, "{altura} {modo:?} {f}: {r:?}");
                    let v = m.a_vista(&l);
                    assert!(v.contains(&l.fileiras[f].de) && v.end <= l.itens());
                }
                l.rolagem = m.fim(&l);
                let r = m.lugar(Onde::Grade(l.itens() - 1), &l).unwrap();
                assert!((r.bottom() - m.grade.bottom()).abs() < 1., "a última encosta no pé");
            }
        }
    }

    #[test]
    fn o_clique_acha_o_que_se_ve() {
        let m = Medidas::novas(180, (3840., 1980.), Modo::Fixados);
        let l = Lista { recentes: 6, ..Lista::corrida(12, 6) };
        for o in [Onde::Busca, Onde::Botao, Onde::Grade(0), Onde::Grade(11), Onde::Recente(5), Onde::Energia(0), Onde::Energia(2), Onde::Energia(BLOQUEAR)] {
            let r = m.lugar(o, &l).unwrap();
            assert_eq!(m.em(r.cx(), r.cy(), &l), Some(o));
        }
        // Rolada uma linha, o mesmo lugar é de outro item.
        let r = m.lugar(Onde::Grade(0), &l).unwrap();
        let rolada = Lista { rolagem: 1, ..Lista::corrida(30, 6) };
        assert_eq!(m.em(r.cx(), r.cy(), &rolada), Some(Onde::Grade(6)));
        assert_eq!(m.lugar(Onde::Grade(0), &rolada), None);
        assert_eq!(m.em(r.cx(), r.cy(), &Lista::default()), None);
        // Todos os apps: as abas, as letras, e a fileira cortada pelo pé só vale na parte que se vê.
        let m = Medidas::novas(180, (3840., 1980.), Modo::Tudo);
        let l = letras(&[2, 20, 9, 9, 9, 9, 9], m.colunas);
        for o in [Onde::Aba(0), Onde::Aba(2), Onde::Letra(0), Onde::Letra(6), Onde::Grade(1), Onde::Grade(2)] {
            let r = m.lugar(o, &l).unwrap();
            assert_eq!(m.em(r.cx(), r.cy(), &l), Some(o));
        }
        let cortada = Onde::Grade(l.fileiras[m.inteiras()].de);
        let r = m.lugar(cortada, &l).unwrap();
        assert!(r.bottom() > m.grade.bottom());
        assert_eq!(m.em(r.cx(), r.y + 5., &l), Some(cortada));
        assert_eq!(m.em(r.cx(), m.grade.bottom() + 5., &l), None);
    }

    #[test]
    fn o_direcional_chega_em_tudo() {
        let m = Medidas::novas(60, (1920., 1020.), Modo::Fixados);
        let anda = |de, dx, dy, itens, recentes| m.vizinho(de, dx, dy, &Lista { recentes, ..Lista::corrida(itens, 6) });
        assert_eq!(anda(Onde::Busca, 0, 1, 12, 6), Onde::Grade(0));
        assert_eq!(anda(Onde::Busca, 1, 0, 12, 6), Onde::Botao);
        assert_eq!(anda(Onde::Grade(5), 0, -1, 12, 6), Onde::Botao);
        assert_eq!(anda(Onde::Grade(1), 0, -1, 12, 6), Onde::Busca);
        // Uma linha incompleta embaixo não prende o foco.
        assert_eq!(anda(Onde::Grade(5), 0, 1, 8, 6), Onde::Grade(7));
        assert_eq!(anda(Onde::Grade(7), 0, 1, 8, 6), Onde::Recente(1));
        assert_eq!(anda(Onde::Recente(5), 0, 1, 8, 6), Onde::Energia(2));
        assert_eq!(anda(Onde::Energia(0), 0, -1, 8, 2), Onde::Recente(1));
        assert_eq!([(Onde::Energia(0), -1, 0), (Onde::Energia(BLOQUEAR), 1, 0), (Onde::Energia(BLOQUEAR), 0, -1)].map(|(o, x, y)| anda(o, x, y, 8, 2)), [Onde::Energia(BLOQUEAR), Onde::Energia(0), Onde::Recente(1)]);
        // Sem nada na busca, sobra o que há.
        assert_eq!(anda(Onde::Busca, 0, 1, 0, 0), Onde::Energia(0));
        assert_eq!(anda(Onde::Energia(1), 0, -1, 0, 0), Onde::Busca);
        let tudo = Medidas::novas(180, (3840., 1980.), Modo::Tudo);
        let l = Lista { aba: 1, ..letras(&[2, 20, 1], tudo.colunas) };
        assert_eq!(tudo.vizinho(Onde::Busca, 0, 1, &l), Onde::Aba(1));
        assert_eq!(tudo.vizinho(Onde::Grade(1), 0, -1, &l), Onde::Aba(1));
        assert_eq!(tudo.vizinho(Onde::Grade(10), 0, -1, &l), Onde::Grade(1), "a fileira de cima é mais curta");
        assert_eq!(tudo.vizinho(Onde::Grade(22), 0, 1, &l), Onde::Energia(0));

        let das_corridas = [0, 1, 6, 7, 12, 40].into_iter().flat_map(|i| [0, 1, 6].map(|recentes| (&m, Lista { recentes, ..Lista::corrida(i, 6) })));
        let das_letras = [vec![], vec![1], vec![2, 20, 1], vec![9, 9, 30]].into_iter().map(|v| (&tudo, letras(&v, tudo.colunas)));
        for (m, l) in das_corridas.chain(das_letras) {
            let todos: Vec<Onde> = [Onde::Busca, Onde::Botao].into_iter().chain((0..l.abas).map(Onde::Aba)).chain((0..4).map(Onde::Energia)).chain((0..l.itens()).map(Onde::Grade)).chain((0..l.recentes).map(Onde::Recente)).collect();
            // Da busca se chega a todos só com o direcional, sem cair fora, e de todos se volta a ela.
            for de in &todos {
                let mut vistos = vec![*de];
                let mut i = 0;
                while i < vistos.len() {
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let p = m.vizinho(vistos[i], dx, dy, &l);
                        assert!(todos.contains(&p), "{l:?}: {:?} foi para {p:?}", vistos[i]);
                        if !vistos.contains(&p) {
                            vistos.push(p);
                        }
                    }
                    i += 1;
                }
                assert_eq!(vistos.len(), todos.len(), "{l:?}: de {de:?} não se chega a tudo");
            }
        }
    }
}
