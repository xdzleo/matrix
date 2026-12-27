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
pub const MARGEM: f32 = 40.;
const ICONE: f32 = 36.;
pub const RAIO: f32 = 26.;

/// Onde está o foco, o cursor ou o clique.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Onde {
    Busca,
    /// O botão ao lado da busca.
    Botao,
    /// Um item da grade, contado do primeiro (e não do primeiro à vista).
    Grade(usize),
    Recente(usize),
    /// Suspender, reiniciar, desligar.
    Energia(usize),
}

/// O lugar de cada coisa, em pixels do painel.
#[derive(Clone, Debug, PartialEq)]
pub struct Medidas {
    pub k: f32,
    pub w: f32,
    pub h: f32,
    /// Quantas linhas da grade cabem.
    pub linhas: usize,
    pub busca: Rect,
    pub botao: Rect,
    pub titulo: Rect,
    pub grade: Rect,
    /// Só com os fixados à vista.
    pub titulo_recentes: Rect,
    pub recentes: Rect,
    pub rodape: Rect,
    pub energia: [Rect; 3],
}

impl Medidas {
    /// `altura`: a da barra, que dá o tamanho de tudo. `cabe`: o que há da barra ao topo da tela.
    /// `lista`: a busca ou todos os apps, que tomam também o lugar dos recentes.
    pub fn novas(altura: i32, cabe: f32, lista: bool) -> Medidas {
        let k = altura as f32 / ALTURA;
        let u = |v: f32| (v * k).round();
        let dos_fixados = (((cabe / k - RESTO) / LINHA).floor()).clamp(1., 2.);
        let (w, h) = (u(LARGURA), u(RESTO + LINHA * dos_fixados));
        let (dentro, borda) = (w - u(BORDA) * 2., u(BORDA));
        let botao = u(136.);
        let topo = u(98.);
        let rodape = rect(borda, h - u(62.), dentro, u(52.));
        let recentes = rect(borda, rodape.y - u(6.) - u(LINHA), dentro, u(LINHA));
        let titulo_recentes = rect(borda + u(8.), recentes.y - u(24.), dentro - u(16.), u(22.));
        let linhas = if lista { ((recentes.bottom() - topo) / u(LINHA)).floor().max(1.) } else { dos_fixados };
        let (bw, bh, vao) = (u(90.), u(36.), u(6.));
        let energia = [0., 1., 2.].map(|i| rect(rodape.right() - bw - (bw + vao) * (2. - i), rodape.y + ((rodape.h - bh) / 2.).round(), bw, bh));
        Medidas {
            k,
            w,
            h,
            linhas: linhas as usize,
            busca: rect(borda, u(18.), dentro - botao - u(10.), u(44.)),
            botao: rect(w - borda - botao, u(18.), botao, u(44.)),
            titulo: rect(borda + u(8.), u(72.), dentro - u(16.), u(22.)),
            grade: rect(borda, topo, dentro, u(LINHA) * linhas),
            titulo_recentes,
            recentes,
            rodape,
            energia,
        }
    }

    /// Quantos itens a grade mostra de uma vez.
    pub fn cabem(&self) -> usize {
        self.linhas * COLUNAS
    }

    fn celula(&self, em: Rect, coluna: usize, linha: usize) -> Rect {
        let w = em.w / COLUNAS as f32;
        let x = |c: usize| (em.x + w * c as f32).round();
        rect(x(coluna), em.y + (LINHA * self.k).round() * linha as f32, x(coluna + 1) - x(coluna), (LINHA * self.k).round())
    }

    /// O lugar de `o`; `None` com ele fora da vista. `rolagem`: a primeira linha à vista.
    pub fn lugar(&self, o: Onde, rolagem: usize) -> Option<Rect> {
        match o {
            Onde::Busca => Some(self.busca),
            Onde::Botao => Some(self.botao),
            Onde::Grade(i) => {
                let linha = (i / COLUNAS).checked_sub(rolagem).filter(|l| *l < self.linhas)?;
                Some(self.celula(self.grade, i % COLUNAS, linha))
            }
            Onde::Recente(i) => (i < COLUNAS).then(|| self.celula(self.recentes, i, 0)),
            Onde::Energia(i) => self.energia.get(i).copied(),
        }
    }

    /// O que há neste ponto do painel. `itens` e `recentes`: quantos há.
    pub fn em(&self, x: f32, y: f32, rolagem: usize, itens: usize, recentes: usize) -> Option<Onde> {
        let da_grade = (rolagem * COLUNAS..itens.min((rolagem + self.linhas) * COLUNAS)).map(Onde::Grade);
        [Onde::Busca, Onde::Botao]
            .into_iter()
            .chain((0..3).map(Onde::Energia))
            .chain(da_grade)
            .chain((0..recentes).map(Onde::Recente))
            .find(|o| self.lugar(*o, rolagem).is_some_and(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom()))
    }

    /// Para onde o direcional leva. `rolagem` só muda depois, para o novo foco ficar à vista.
    pub fn vizinho(&self, de: Onde, dx: i32, dy: i32, itens: usize, recentes: usize) -> Onde {
        let coluna = |i: usize| i % COLUNAS;
        // Entrar numa fileira por cima ou por baixo, na mesma coluna.
        let dos_recentes = |c: usize| (recentes > 0).then(|| Onde::Recente(c.min(recentes - 1)));
        let ultima_linha = |c: usize| (itens > 0).then(|| Onde::Grade(((itens - 1) / COLUNAS * COLUNAS + c).min(itens - 1)));
        let da_energia = |c: usize| Onde::Energia(c.saturating_sub(COLUNAS / 2).min(2));
        match (de, dx, dy) {
            (Onde::Busca, 1, _) => Onde::Botao,
            (Onde::Botao, -1, _) => Onde::Busca,
            (Onde::Busca | Onde::Botao, _, 1) => {
                let c = if de == Onde::Botao { COLUNAS - 1 } else { 0 };
                if itens > 0 { Onde::Grade(c.min(itens - 1)) } else { dos_recentes(c).unwrap_or(da_energia(c)) }
            }
            (Onde::Grade(i), -1, _) => Onde::Grade(i.saturating_sub(1)),
            (Onde::Grade(i), 1, _) => Onde::Grade((i + 1).min(itens.saturating_sub(1))),
            (Onde::Grade(i), _, -1) if i < COLUNAS => if coluna(i) + 2 > COLUNAS - 1 { Onde::Botao } else { Onde::Busca },
            (Onde::Grade(i), _, -1) => Onde::Grade(i - COLUNAS),
            (Onde::Grade(i), _, 1) => {
                if i / COLUNAS < itens.saturating_sub(1) / COLUNAS { Onde::Grade((i + COLUNAS).min(itens - 1)) } else { dos_recentes(coluna(i)).unwrap_or(da_energia(coluna(i))) }
            }
            (Onde::Recente(i), -1, _) => Onde::Recente(i.saturating_sub(1)),
            (Onde::Recente(i), 1, _) => Onde::Recente((i + 1).min(recentes.saturating_sub(1))),
            (Onde::Recente(i), _, -1) => ultima_linha(i).unwrap_or(Onde::Busca),
            (Onde::Recente(i), _, 1) => da_energia(i),
            (Onde::Energia(i), -1, _) => Onde::Energia(i.saturating_sub(1)),
            (Onde::Energia(i), 1, _) => Onde::Energia((i + 1).min(2)),
            (Onde::Energia(i), _, -1) => dos_recentes(i + COLUNAS / 2).or(ultima_linha(i + COLUNAS / 2)).unwrap_or(Onde::Busca),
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
    /// Toda a grade, e a primeira linha à vista.
    pub grade: Vec<Celula>,
    pub rolagem: usize,
    pub recentes: Vec<Celula>,
    /// O que dizer com a grade vazia.
    pub vazio: &'static str,
    pub foco: Option<Onde>,
    /// O botão de energia que espera o segundo aperto, e o que ele avisa.
    pub armado: Option<(usize, String)>,
    pub dicas: Vec<Dica>,
}

struct Viva {
    onde: String,
    celula: Celula,
    lugar: Rect,
    folha: Layer,
}

pub struct Painel {
    gfx: Rc<Gfx>,
    _alvo: DesktopWindowTarget,
    vidro: Glass,
    /// O cursor (x, y) e quanto a luz dele está acesa (k).
    luz: CompositionPropertySet,
    gota: Gota,
    anel: Gota,
    casa: ContainerVisual,
    topo: Layer,
    titulos: Layer,
    rodape: Layer,
    vivas: Vec<Viva>,
    /// As folhas de quem saiu, para quem chegar.
    livres: Vec<Layer>,
    saindo: Vec<(Visual, Instant)>,
    sobre: Option<Rect>,
    aceso: bool,
    fontes: Fontes,
    cena: Option<Cena>,
}

/// O painel na janela: há a margem da sombra em volta.
fn margem(k: f32) -> f32 {
    (MARGEM * k).round()
}

impl Painel {
    /// `fundo`: uma foto no lugar do que está atrás da janela (as fotos de teste).
    pub fn novo(gfx: Rc<Gfx>, janela: HWND, cena: &Cena, fundo: Option<CompositionBrush>) -> Result<Painel> {
        let (c, m) = (gfx.compositor.clone(), &cena.medidas);
        let (k, fora) = (m.k, margem(m.k));
        let area = (m.w + fora * 2., m.h + fora * 2.);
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
        let p = rect(fora, fora, m.w, m.h);
        vidro.move_to(Shape { rect: p, radius: RAIO * k }, None)?;

        let dentro = vidro.content.Children()?;
        let lustre = c.CreateSpriteVisual()?;
        lustre.SetOffset(Vector3 { X: fora, Y: fora, Z: 0. })?;
        lustre.SetSize(Vector2 { X: m.w, Y: (90. * k).round() })?;
        let b = c.CreateLinearGradientBrush()?;
        b.SetStartPoint(Vector2 { X: 0., Y: 0. })?;
        b.SetEndPoint(Vector2 { X: 0., Y: 1. })?;
        for (t, a) in [(0., 0.14), (0.45, 0.04), (1., 0.)] {
            b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(t, ui_color(Color::WHITE.alpha(a)))?)?;
        }
        lustre.SetBrush(&b)?;
        dentro.InsertAtTop(&lustre)?;
        let luz = Self::luz_do_cursor(&gfx, &vidro, area, p, k)?;

        let branco = Color::WHITE;
        let gota = Gota::nova(&gfx, area, 16. * k, branco.alpha(0.11), branco.alpha(0.3), 1.)?;
        let a = cena.cores.acento;
        let anel = Gota::nova(&gfx, area, 16. * k, a.alpha(0.24), a, (2. * k).round().max(1.))?;
        dentro.InsertAtTop(&gota.visual)?;
        dentro.InsertAtTop(&anel.visual)?;
        // Daqui para dentro, os pontos são os do painel.
        let casa = c.CreateContainerVisual()?;
        casa.SetOffset(Vector3 { X: fora, Y: fora, Z: 0. })?;
        dentro.InsertAtTop(&casa)?;
        let (topo, titulos, rodape) = (gfx.layer()?, gfx.layer()?, gfx.layer()?);
        for l in [&topo, &titulos, &rodape] {
            casa.Children()?.InsertAtTop(&l.visual)?;
        }
        let mut fontes = Fontes::default();
        unsafe { fontes.acertar((k * ALTURA).round() as i32) };
        Ok(Painel { gfx, _alvo: alvo, vidro, luz, gota, anel, casa, topo, titulos, rodape, vivas: Vec::new(), livres: Vec::new(), saindo: Vec::new(), sobre: None, aceso: false, fontes, cena: None })
    }

    /// Um clarão que anda com o cursor, e a borda acesa perto dele: como na barra.
    fn luz_do_cursor(gfx: &Gfx, g: &Glass, area: (f32, f32), p: Rect, k: f32) -> Result<CompositionPropertySet> {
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
        let i = p.inset(0.75, 0.75);
        geo.SetOffset(Vector2 { X: i.x, Y: i.y })?;
        geo.SetSize(Vector2 { X: i.w, Y: i.h })?;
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
            self.vivas.iter_mut().for_each(|v| v.celula.icone = -1);
        }
        self.recolher();
        if self.cena.as_ref() == Some(&cena) {
            return;
        }
        if let Err(e) = self.refazer(&cena) {
            eprintln!("iniciar: o painel não se refez ({e})");
        }
        self.cena = Some(cena);
    }

    fn recolher(&mut self) {
        let agora = Instant::now();
        let casa = &self.casa;
        self.saindo.retain(|(v, quando)| {
            if agora < *quando {
                return true;
            }
            if let Ok(p) = v.Parent() {
                let _ = p.Children().and_then(|c| c.Remove(v));
            } else {
                let _ = casa.Children().and_then(|c| c.Remove(v));
            }
            false
        });
    }

    fn refazer(&mut self, cena: &Cena) -> Result<()> {
        let m = movimento();
        let antes = self.cena.take();
        let mudou = |f: &dyn Fn(&Cena) -> bool| antes.as_ref().is_none_or(f);
        if mudou(&|a| (&a.busca, a.botao) != (&cena.busca, cena.botao)) {
            self.pintar_topo(cena)?;
        }
        if mudou(&|a| (&a.titulo, &a.medidas, a.vazio, a.recentes.is_empty(), a.grade.is_empty()) != (&cena.titulo, &cena.medidas, cena.vazio, cena.recentes.is_empty(), cena.grade.is_empty())) {
            self.pintar_titulos(cena)?;
        }
        if mudou(&|a| (&a.armado, &a.dicas) != (&cena.armado, &cena.dicas)) {
            self.pintar_rodape(cena)?;
        }
        if mudou(&|a| (&a.grade, &a.recentes, a.rolagem, &a.medidas) != (&cena.grade, &cena.recentes, cena.rolagem, &cena.medidas)) {
            self.celulas(cena, &m, antes.is_none())?;
        }
        if mudou(&|a| (a.foco, a.rolagem, &a.medidas) != (cena.foco, cena.rolagem, &cena.medidas)) {
            match cena.foco.and_then(|f| Some(self.destaque(cena, f, cena.medidas.lugar(f, cena.rolagem)?))) {
                Some(r) => self.anel.ir(r, &m)?,
                None => self.anel.sumir(&m)?,
            }
        }
        Ok(())
    }

    /// O destaque em volta de `o`, já nos pontos da janela.
    fn destaque(&self, cena: &Cena, o: Onde, r: Rect) -> Rect {
        let (k, fora) = (cena.medidas.k, margem(cena.medidas.k));
        let folga = if matches!(o, Onde::Grade(_) | Onde::Recente(_)) { (2. * k).round() } else { 0. };
        let r = r.inset(folga, folga);
        rect(r.x + fora, r.y + fora, r.w, r.h)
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
        let texto = if dito.is_empty() { escrever(f.normal, "Buscar apps e jogos", cabe as i32, b.h as i32, c.texto.alpha(0.5), false) } else { escrever(f.normal, &dito, cabe as i32 + 2, b.h as i32, c.texto, false) };
        let lupa = escrever(f.sinal_maior, "\u{E721}", texto_x as i32, b.h as i32, c.texto.alpha(0.72), true);
        let botao = escrever(f.pequena, cena.botao, e.w as i32, e.h as i32, c.texto.alpha(0.9), true);
        self.topo.paint(m.w, b.bottom() + 1., 1., |p: &mut Painter| {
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
        let titulo = escrever(f.pequena, &cena.titulo, m.titulo.w as i32, m.titulo.h as i32, fraco, false);
        let recentes = (!cena.recentes.is_empty()).then(|| escrever(f.pequena, "Recentes", m.titulo_recentes.w as i32, m.titulo_recentes.h as i32, fraco, false)).flatten();
        let vazio = cena.grade.is_empty().then(|| escrever(f.normal, cena.vazio, m.grade.w as i32, m.grade.h as i32, fraco, true)).flatten();
        self.titulos.paint(m.w, m.rodape.y - topo, 1., |p: &mut Painter| {
            for (t, r) in [(&titulo, m.titulo), (&recentes, m.titulo_recentes), (&vazio, m.grade)] {
                if let Some(t) = t {
                    p.image_at(t, r.x, r.y - topo);
                }
            }
        })?;
        self.titulos.visual.SetOffset(Vector3 { X: 0., Y: topo, Z: 0. })
    }

    fn pintar_rodape(&self, cena: &Cena) -> Result<()> {
        let (m, k, f, c) = (&cena.medidas, cena.medidas.k, &self.fontes, &cena.cores);
        let u = |v: f32| (v * k).round();
        let r = m.rodape;
        let topo = r.y - u(4.);
        // Os três à direita; à esquerda, o aviso do que espera o segundo aperto ou os botões do controle.
        let cabe = m.energia[0].x - r.x - u(10.);
        let aviso = cena.armado.as_ref().and_then(|(_, t)| em_linhas(f, t, cabe as i32, r.h as i32, c.texto));
        self.rodape.paint(m.w, m.h - topo, 1., |p: &mut Painter| {
            p.fill(rect(r.x, 0., r.w, 1.), 0., Color::WHITE.alpha(0.13));
            let y = r.y - topo;
            if let Some(a) = &aviso {
                p.image_at(a, r.x + u(8.), y);
            } else {
                let (bola, perto, longe) = (u(20.), u(6.), u(13.));
                let mut x = r.x + u(6.);
                for d in &cena.dicas {
                    let w = largura(f.pequena, d.rotulo) as f32 + 1.;
                    if x + bola + perto + w > r.x + cabe {
                        break;
                    }
                    let b = rect(x, y + ((r.h - bola) / 2.).round(), bola, bola);
                    if d.anel {
                        p.stroke(b, bola / 2., (1.5 * k).max(1.), d.cor);
                    } else {
                        p.fill(b, bola / 2., d.cor);
                    }
                    if let Some(t) = escrever(f.pequena, d.botao, bola as i32, bola as i32, if d.anel { d.cor } else { Color::WHITE }, true) {
                        p.image_at(&t, b.x, b.y);
                    }
                    if let Some(t) = escrever(f.pequena, d.rotulo, w as i32, r.h as i32, c.texto.alpha(0.82), false) {
                        p.image_at(&t, x + bola + perto, y);
                    }
                    x += bola + perto + w + longe;
                }
            }
            for (i, (sinal, nome)) in [("\u{E708}", "Suspender"), ("\u{E777}", "Reiniciar"), ("\u{E7E8}", "Desligar")].into_iter().enumerate() {
                let e = m.energia[i];
                let e = rect(e.x, e.y - topo, e.w, e.h);
                let espera = cena.armado.as_ref().is_some_and(|a| a.0 == i);
                if espera {
                    p.fill(e, u(16.), rgb(0xd13b34).alpha(0.85));
                } else {
                    p.fill(e, u(16.), Color::WHITE.alpha(0.06));
                }
                let nome = if espera { "Confirmar" } else { nome };
                let (ws, wn) = (u(16.), largura(f.pequena, nome) as f32 + 1.);
                let x = e.x + ((e.w - ws - u(3.) - wn) / 2.).round();
                if let Some(t) = escrever(f.sinal, sinal, ws as i32, e.h as i32, c.texto.alpha(0.9), true) {
                    p.image_at(&t, x, e.y);
                }
                if let Some(t) = escrever(f.pequena, nome, wn as i32, e.h as i32, c.texto.alpha(0.95), false) {
                    p.image_at(&t, x + ws + u(3.), e.y);
                }
            }
        })?;
        self.rodape.visual.SetOffset(Vector3 { X: 0., Y: topo, Z: 0. })
    }

    fn celulas(&mut self, cena: &Cena, m: &Motion, primeira: bool) -> Result<()> {
        let med = &cena.medidas;
        let de = cena.rolagem * COLUNAS;
        let da_grade = cena.grade.iter().enumerate().skip(de).take(med.cabem()).map(|(i, c)| ("g", c, Onde::Grade(i)));
        let dos_recentes = cena.recentes.iter().enumerate().map(|(i, c)| ("r", c, Onde::Recente(i)));
        let quero: Vec<(String, &Celula, Rect)> = da_grade.chain(dos_recentes).filter_map(|(s, c, o)| Some((format!("{s}{}", c.chave), c, med.lugar(o, cena.rolagem)?))).collect();
        let mut velhas = std::mem::take(&mut self.vivas);
        // Quem sai devolve a folha antes de alguém precisar de uma.
        let (ficam, saem): (Vec<Viva>, Vec<Viva>) = velhas.drain(..).partition(|v| quero.iter().any(|q| q.0 == v.onde));
        let mut velhas = ficam;
        for v in saem {
            v.folha.visual.SetIsVisible(false)?;
            self.livres.push(v.folha);
        }
        for (n, (onde, celula, lugar)) in quero.into_iter().enumerate() {
            let achada = velhas.iter().position(|v| v.onde == onde).map(|p| velhas.swap_remove(p));
            let nasceu = achada.is_none();
            let mut v = match achada {
                Some(v) => v,
                None => {
                    let folha = match self.livres.pop() {
                        Some(f) => f,
                        None => {
                            let f = self.gfx.layer()?;
                            self.casa.Children()?.InsertAtTop(&f.visual)?;
                            f
                        }
                    };
                    folha.visual.SetIsVisible(true)?;
                    Viva { onde, celula: celula.clone(), lugar, folha }
                }
            };
            if nasceu || v.celula != *celula || v.folha.stale() || (v.lugar.w, v.lugar.h) != (lugar.w, lugar.h) {
                self.pintar_celula(&v.folha, celula, lugar, cena)?;
                v.folha.visual.SetCenterPoint(Vector3 { X: lugar.w / 2., Y: lugar.h / 2., Z: 0. })?;
                v.celula = celula.clone();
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
            v.lugar = lugar;
            self.vivas.push(v);
        }
        Ok(())
    }

    fn pintar_celula(&self, folha: &Layer, c: &Celula, lugar: Rect, cena: &Cena) -> Result<()> {
        let (k, f, cores) = (cena.medidas.k, &self.fontes, &cena.cores);
        let u = |v: f32| (v * k).round();
        let i = u(ICONE);
        let icone = rect(((lugar.w - i) / 2.).round(), u(11.), i, i);
        let img = do_icone(c.icone);
        let letra = if img.is_none() { escrever(f.normal, &c.nome.chars().next().map(|l| l.to_uppercase().to_string()).unwrap_or_default(), i as i32, i as i32, cores.texto, true) } else { None };
        let nome = nome_em_duas(f, &c.nome, (lugar.w - u(10.)) as i32, (lugar.h - u(54.)) as i32, cores.texto.alpha(0.94));
        folha.paint(lugar.w, lugar.h, 1., |p: &mut Painter| {
            match &img {
                Some(b) => p.image_fit(b, icone, 1.),
                None => {
                    p.fill(icone, i / 4., Color::WHITE.alpha(0.14));
                    if let Some(l) = &letra {
                        p.image_at(l, icone.x, icone.y);
                    }
                }
            }
            if let Some(n) = &nome {
                p.image_at(n, u(5.), u(53.));
            }
            if c.guardado {
                let d = u(17.);
                let s = rect(icone.right() - (d * 0.62).round(), icone.y - (d * 0.3).round(), d, d);
                p.fill(s, d / 2., cores.acento);
                p.stroke(s, d / 2., 1., Color::WHITE.alpha(0.3));
                if let Some(v) = escrever(f.sinal, crate::barra_vidro::VOLTA, d as i32, d as i32, rgb(0x1a1208), true) {
                    p.image_at(&v, s.x, s.y);
                }
            }
        })
    }

    /// O cursor neste ponto da janela, em cima de `sobre`; sem ponto, ele saiu.
    pub fn cursor(&mut self, ponto: Option<(f32, f32)>, sobre: Option<Onde>) {
        let _ = self.mexer(ponto, sobre);
    }

    fn mexer(&mut self, ponto: Option<(f32, f32)>, sobre: Option<Onde>) -> Result<()> {
        let m = movimento();
        if let Some((x, y)) = ponto {
            self.luz.InsertScalar(h!("x"), x)?;
            self.luz.InsertScalar(h!("y"), y)?;
        }
        if std::mem::replace(&mut self.aceso, ponto.is_some()) != ponto.is_some() {
            go(&self.luz, h!("k"), None, ponto.is_some() as u8 as f32, m.follow(), Duration::ZERO)?;
        }
        let Some(cena) = &self.cena else { return Ok(()) };
        let r = sobre.and_then(|o| Some(self.destaque(cena, o, cena.medidas.lugar(o, cena.rolagem)?)));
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
        let Some(lugar) = cena.medidas.lugar(o, cena.rolagem) else { return Ok(()) };
        if let Some(v) = self.vivas.iter().find(|v| v.lugar == lugar) {
            scale(&v.folha.visual, None, 0.88, m.feedback(), Duration::ZERO)?;
        }
        let r = self.destaque(cena, o, lugar);
        let t = m.bloom();
        let luz = bloom(&self.gfx, r, 16. * cena.medidas.k, ponto.unwrap_or((r.cx(), r.cy())), Color::WHITE.alpha(0.34), t)?;
        self.vidro.content.Children()?.InsertAtTop(&luz)?;
        self.saindo.push((luz.cast()?, Instant::now() + t));
        Ok(())
    }

    pub fn soltar(&mut self) {
        let m = movimento();
        for v in &self.vivas {
            let _ = scale(&v.folha.visual, None, 1., m.bounce(), Duration::ZERO);
        }
    }
}

impl Drop for Painel {
    fn drop(&mut self) {
        unsafe { self.fontes.soltar() };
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

    #[test]
    fn tudo_cabe_no_painel_e_nada_se_encosta() {
        // (altura da barra, da barra ao topo): 4K a 300%, 1080p a 100% e a 150%, 768p, e uma tela baixa.
        for (altura, cabe) in [(180, 1980.), (60, 1020.), (90, 990.), (60, 708.), (60, 420.)] {
            for lista in [false, true] {
                let m = Medidas::novas(altura, cabe, lista);
                assert!(m.h <= cabe, "{altura} {cabe}: {}", m.h);
                let mut v = vec![m.busca, m.botao, m.titulo, m.grade, m.rodape];
                if !lista {
                    v.extend([m.titulo_recentes, m.recentes]);
                }
                for (i, a) in v.iter().enumerate() {
                    assert!(a.x >= 0. && a.right() <= m.w && a.y >= 0. && a.bottom() <= m.h, "{altura} {lista}: {a:?} em {}x{}", m.w, m.h);
                    for b in &v[i + 1..] {
                        assert!(a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y, "{altura} {lista}: {a:?} e {b:?}");
                    }
                }
                assert!(m.energia.windows(2).all(|e| e[0].right() < e[1].x) && m.energia[2].right() <= m.w);
                assert_eq!(m.h, Medidas::novas(altura, cabe, !lista).h, "o painel não muda de tamanho ao digitar");
            }
        }
        assert_eq!([(180, 1980.), (60, 420.)].map(|(a, c)| (Medidas::novas(a, c, false).linhas, Medidas::novas(a, c, true).linhas)), [(2, 3), (1, 2)]);
    }

    #[test]
    fn o_ponto_acha_o_que_esta_debaixo_dele() {
        let m = Medidas::novas(60, 1000., false);
        for o in [Onde::Busca, Onde::Botao, Onde::Grade(0), Onde::Grade(7), Onde::Recente(5), Onde::Energia(2)] {
            let r = m.lugar(o, 0).unwrap();
            assert_eq!(m.em(r.cx(), r.cy(), 0, 12, 6), Some(o));
        }
        // Rolada uma linha, o mesmo ponto é o de baixo; e onde não há item não há nada.
        let r = m.lugar(Onde::Grade(0), 0).unwrap();
        assert_eq!(m.em(r.cx(), r.cy(), 1, 30, 0), Some(Onde::Grade(6)));
        assert_eq!(m.lugar(Onde::Grade(0), 1), None);
        assert_eq!(m.em(r.cx(), r.cy(), 0, 0, 0), None);
    }

    #[test]
    fn o_direcional_passa_por_tudo_e_nunca_cai_fora() {
        let m = Medidas::novas(60, 1000., false);
        let anda = |de, dx, dy, i, r| m.vizinho(de, dx, dy, i, r);
        assert_eq!(anda(Onde::Busca, 0, 1, 12, 6), Onde::Grade(0));
        assert_eq!(anda(Onde::Busca, 1, 0, 12, 6), Onde::Botao);
        assert_eq!(anda(Onde::Grade(5), 0, -1, 12, 6), Onde::Botao);
        assert_eq!(anda(Onde::Grade(1), 0, -1, 12, 6), Onde::Busca);
        // A última linha incompleta recebe quem desce de uma coluna que ela não tem.
        assert_eq!(anda(Onde::Grade(5), 0, 1, 8, 6), Onde::Grade(7));
        assert_eq!(anda(Onde::Grade(7), 0, 1, 8, 6), Onde::Recente(1));
        assert_eq!(anda(Onde::Recente(5), 0, 1, 8, 6), Onde::Energia(2));
        assert_eq!(anda(Onde::Energia(0), 0, -1, 8, 2), Onde::Recente(1));
        // Sem nada na busca, sobra o que há.
        assert_eq!(anda(Onde::Busca, 0, 1, 0, 0), Onde::Energia(0));
        assert_eq!(anda(Onde::Energia(1), 0, -1, 0, 0), Onde::Busca);
        for itens in [0, 1, 6, 7, 12, 40] {
            for recentes in [0, 1, 6] {
                let mut todos: Vec<Onde> = [Onde::Busca, Onde::Botao].into_iter().chain((0..3).map(Onde::Energia)).chain((0..itens).map(Onde::Grade)).chain((0..recentes).map(Onde::Recente)).collect();
                for de in todos.clone() {
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let para = anda(de, dx, dy, itens, recentes);
                        assert!(todos.contains(&para), "{itens} {recentes}: {de:?} foi para {para:?}");
                    }
                }
                // De qualquer lugar se chega a todos os outros só com o direcional.
                let mut vistos = vec![Onde::Busca];
                let mut i = 0;
                while i < vistos.len() {
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let p = anda(vistos[i], dx, dy, itens, recentes);
                        if !vistos.contains(&p) {
                            vistos.push(p);
                        }
                    }
                    i += 1;
                }
                todos.retain(|t| !vistos.contains(t));
                assert!(todos.is_empty(), "{itens} {recentes}: sem caminho até {todos:?}");
            }
        }
    }
}
