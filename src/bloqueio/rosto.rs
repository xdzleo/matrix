//! O DESENHO DA TELA DE BLOQUEIO: o papel de parede, o relógio, as ilhas de vidro (a rede, a música,
//! a energia) e o painel da senha. Aqui só se mede e se desenha; quem decide é `tela`.
//!
//! QUEM MEXE É O WINDOWS, como na barra (`barra_vidro`): daqui só sai o destino de cada coisa, e o
//! compositor do sistema leva até lá nas molas do Smooth. Parada, a tela não custa nada.
use super::ajustes::Tema;
use super::dados::{Bateria, Musica, Rede};
use super::imagem::{borrar, de_bytes, luz, sombra};
use crate::barra_vidro::{escrever, fonte_de_sinais, largura};
use crate::smooth::cores::{rgb, Color};
use crate::smooth::gfx::{Gfx, Layer};
use crate::smooth::molas::Motion;
use crate::smooth::pecas::{bloom, Frame};
use crate::smooth::pincel::{Bitmap, Painter};
use crate::smooth::vidro::{fade, go, scale, span, ui_color, zoom, Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

// ---- as medidas ----------------------------------------------------------------------------------

/// A tela em pontos, e quantos pontos vale uma unidade do desenho.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Medidas {
    pub w: f32,
    pub h: f32,
    pub k: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Modo {
    #[default]
    Pin,
    Senha,
    /// A senha com um teclado embaixo, para quem só tem o controle, o mouse ou o dedo.
    Teclas(Folha),
}

/// O que está nas teclas do teclado da tela.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Folha {
    pub maiuscula: bool,
    pub sinais: bool,
}

const LETRAS: &str = "1234567890qwertyuiopasdfghjklçzxcvbnm,.-";
const SINAIS: &str = "!@#$%&*()_+=/\\|?:;<>[]{}\"'`~^úáàâãéêíóôõ";

impl Folha {
    pub fn letra(self, i: usize) -> Option<char> {
        let c = if self.sinais { SINAIS } else { LETRAS }.chars().nth(i)?;
        if self.maiuscula { c.to_uppercase().next() } else { Some(c) }
    }
}

/// O que se pode apontar, focar ou apertar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Onde {
    /// 1 a 9 são 0 a 8; depois `APAGAR`, o zero e `PRONTO`.
    Tecla(usize),
    /// Uma letra do teclado da tela, contada da esquerda para a direita e de cima para baixo.
    Letra(usize),
    Maiuscula,
    Sinais,
    Espaco,
    Apagar,
    /// O campo da senha: abre o teclado da tela.
    Campo,
    /// O botão da senha escrita.
    Entrar,
    /// Trocar o PIN pela senha, e de volta.
    Trocar,
    Musica(usize),
    Energia(usize),
}

pub const APAGAR: usize = 9;
pub const ZERO: usize = 10;
pub const PRONTO: usize = 11;

/// O número de uma tecla, se ela tem um.
pub fn numero(t: usize) -> Option<char> {
    match t {
        0..=8 => char::from_digit(t as u32 + 1, 10),
        ZERO => Some('0'),
        _ => None,
    }
}

const RAIO: f32 = 30.;
const PAINEL: f32 = 400.;
const TECLA: (f32, f32, f32) = (96., 64., 12.);
const DIGITOS: f32 = 210.;
/// O teclado da tela: dez colunas, e embaixo a fileira com as larguras do resto.
const LETRA: (f32, f32, f32) = (67., 50., 8.);
const EMBAIXO: [(Onde, f32); 5] = [(Onde::Maiuscula, 102.), (Onde::Sinais, 102.), (Onde::Espaco, 256.), (Onde::Apagar, 102.), (Onde::Entrar, 148.)];

impl Medidas {
    pub fn nova(w: i32, h: i32) -> Self {
        let (w, h) = (w as f32, h as f32);
        // Numa tela em pé quem manda é a largura.
        Self { w, h, k: (h / 1080.).min(w / 1000.).max(0.4) }
    }

    fn un(&self, v: f32) -> f32 {
        (v * self.k).round()
    }

    pub fn painel(&self, modo: Modo) -> Rect {
        let (w, h, meio) = match modo {
            Modo::Pin => (PAINEL, 622., 0.575),
            Modo::Senha => (PAINEL, 386., 0.575),
            // Um pouco mais alto: largo assim, ele encostaria na música.
            Modo::Teclas(_) => (800., 614., 0.545),
        };
        let (w, h) = (self.un(w), self.un(h));
        rect(((self.w - w) / 2.).round(), (self.h * meio - h / 2.).round().max(0.), w, h)
    }

    /// Um pedaço do painel, com `y` contado do topo dele e no meio da largura.
    fn no_painel(&self, modo: Modo, y: f32, w: f32, h: f32) -> Rect {
        let p = self.painel(modo);
        rect((p.cx() - self.un(w) / 2.).round(), p.y + self.un(y), self.un(w), self.un(h))
    }

    fn tecla(&self, i: usize) -> Rect {
        let (w, h, vao) = TECLA;
        let r = self.no_painel(Modo::Pin, 250., w * 3. + vao * 2., h);
        rect(r.x + (i % 3) as f32 * self.un(w + vao), r.y + (i / 3) as f32 * self.un(h + vao), self.un(w), self.un(h))
    }

    fn letra(&self, modo: Modo, i: usize) -> Rect {
        let (w, h, vao) = LETRA;
        let r = self.no_painel(modo, 262., w * 10. + vao * 9., h);
        rect(r.x + (i % 10) as f32 * self.un(w + vao), r.y + (i / 10) as f32 * self.un(h + vao), self.un(w), self.un(h))
    }

    /// As teclas do teclado da tela, as letras primeiro.
    fn teclado(&self, modo: Modo) -> Vec<(Onde, Rect)> {
        let mut v: Vec<_> = (0..40).map(|i| (Onde::Letra(i), self.letra(modo, i))).collect();
        let (de, y) = (v[0].1.x, self.letra(modo, 39).bottom() + self.un(LETRA.2));
        // A última acaba onde acabam as letras, seja qual for o arredondamento.
        let fim = v[9].1.right();
        let mut x = 0.;
        for (o, w) in EMBAIXO {
            let a = de + self.un(x);
            let b = if o == Onde::Entrar { fim } else { de + self.un(x + w) };
            v.push((o, rect(a, y, b - a, self.un(LETRA.1))));
            x += w + LETRA.2;
        }
        v
    }

    fn musica(&self) -> Rect {
        rect(self.un(48.), self.h - self.un(44. + 132.), self.un(430.).min(self.w - self.un(96.)), self.un(132.))
    }

    fn botao_da_musica(&self, i: usize) -> Rect {
        let r = self.musica();
        rect(r.x + self.un(130. + i as f32 * 50.), r.y + self.un(78.), self.un(42.), self.un(42.))
    }

    fn energia(&self, n: usize) -> Rect {
        let w = self.un(16. + n as f32 * 54. - 4.);
        rect(self.w - self.un(48.) - w, self.h - self.un(44. + 66.), w, self.un(66.))
    }

    fn botao_da_energia(&self, n: usize, i: usize) -> Rect {
        let r = self.energia(n);
        rect(r.x + self.un(8. + i as f32 * 54.), r.y + self.un(8.), self.un(50.), self.un(50.))
    }

    /// O que responde ao mouse e ao controle agora.
    pub fn alvos(&self, c: &Cena) -> Vec<(Onde, Rect)> {
        let mut v = Vec::new();
        if c.pedindo {
            match c.modo {
                Modo::Pin => v.extend((0..12).map(|i| (Onde::Tecla(i), self.tecla(i)))),
                Modo::Senha => v.extend([(Onde::Campo, self.no_painel(c.modo, 166., 312., 50.)), (Onde::Entrar, self.no_painel(c.modo, 262., 312., 50.))]),
                Modo::Teclas(_) => v.extend(self.teclado(c.modo)),
            }
            if !c.trocar.is_empty() {
                v.push((Onde::Trocar, self.trocar(c.modo)));
            }
        }
        if c.musica.is_some() {
            v.extend((0..3).map(|i| (Onde::Musica(i), self.botao_da_musica(i))));
        }
        v.extend((0..c.energia.len()).map(|i| (Onde::Energia(i), self.botao_da_energia(c.energia.len(), i))));
        v
    }

    fn trocar(&self, modo: Modo) -> Rect {
        self.no_painel(modo, match modo { Modo::Pin => 564., Modo::Senha => 326., Modo::Teclas(_) => 560. }, 260., 42.)
    }
}

/// Para onde o direcional leva: o mais perto naquela direção, com o desvio pesando o dobro.
pub fn vizinho(alvos: &[(Onde, Rect)], de: Option<Onde>, (dx, dy): (i32, i32)) -> Option<Onde> {
    let Some(r) = de.and_then(|d| alvos.iter().find(|a| a.0 == d)).map(|a| a.1) else {
        // Sem foco: o 5 do teclado, que é o meio, ou o primeiro que houver.
        return alvos.iter().find(|a| matches!(a.0, Onde::Tecla(4) | Onde::Letra(24))).or(alvos.first()).map(|a| a.0);
    };
    let conta = |q: &Rect| {
        let (x, y) = (q.cx() - r.cx(), q.cy() - r.cy());
        let (frente, lado) = if dx != 0 { (x * dx as f32, y.abs()) } else { (y * dy as f32, x.abs()) };
        (frente > 1.).then_some(frente + lado * 2.)
    };
    alvos.iter().filter_map(|(o, q)| Some((*o, conta(q)?))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0).or(de)
}

// ---- a cena --------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cena {
    pub hora: String,
    pub data: String,
    /// O pé da tela: como entrar, ou o que está prestes a acontecer.
    pub dica: String,
    pub pedindo: bool,
    pub modo: Modo,
    pub quem: String,
    pub digitados: usize,
    pub aviso: String,
    /// O aviso é de erro.
    pub erro: bool,
    pub conferindo: bool,
    pub trocar: &'static str,
    pub foco: Option<Onde>,
    pub rede: Option<Rede>,
    pub bateria: Option<Bateria>,
    pub musica: Option<Musica>,
    /// Os sinais dos botões de energia que este PC tem.
    pub energia: Vec<&'static str>,
}

#[derive(Clone, Copy)]
struct Cores {
    claro: bool,
    /// O papel é claro: o que está solto sobre ele é escuro, seja qual for o tema dos vidros.
    papel_claro: bool,
    solto: Color,
    texto: Color,
    fraco: Color,
    acento: Color,
    erro: Color,
    vidro: Palette,
    veu: Color,
}

impl Cores {
    fn do_tema(claro: bool, papel_claro: bool) -> Self {
        let b = Color::WHITE;
        let (solto, veu) = if papel_claro { (rgb(0x1b1a18), b) } else { (rgb(0xf6f3ee), Color::BLACK) };
        if claro {
            let tinta = rgb(0x1b1a18);
            Self {
                claro,
                papel_claro,
                solto,
                veu,
                texto: tinta,
                fraco: tinta.alpha(0.62),
                acento: rgb(0xc96a05),
                erro: rgb(0xc42b1c),
                vidro: Palette { dark: false, tint: (b.alpha(0.8), b.alpha(0.68)), solid: rgb(0xf4f1ec), rim: b.alpha(0.95) },
            }
        } else {
            Self {
                claro,
                papel_claro,
                solto,
                veu,
                texto: rgb(0xf6f3ee),
                fraco: b.alpha(0.64),
                acento: rgb(0xffa02e),
                erro: rgb(0xff8a7a),
                vidro: Palette { dark: true, tint: (rgb(0x1f1c1a).alpha(0.36), rgb(0x110f0e).alpha(0.52)), solid: rgb(0x1f1c1a), rim: b.alpha(0.55) },
            }
        }
    }
}

/// As letras já criadas, do tamanho da tela.
struct Letras {
    relogio: HFONT,
    data: HFONT,
    nome: HFONT,
    texto: HFONT,
    pequena: HFONT,
    numero: HFONT,
    sinal: HFONT,
    sinal_maior: HFONT,
}

impl Letras {
    fn novas(k: f32) -> Self {
        crate::text::registrar_fontes();
        let f = |n: PCWSTR, t: f32| unsafe {
            CreateFontW(-((t * k).round() as i32).max(8), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32, 0, n)
        };
        let (media, forte) = (w!("Tungsten Sans Medium"), w!("Tungsten Sans SemiBold"));
        let s = |t: f32| unsafe { fonte_de_sinais((t * k).round() as i32) };
        Self { relogio: f(forte, DIGITOS), data: f(media, 30.), nome: f(forte, 23.), texto: f(media, 17.), pequena: f(media, 15.), numero: f(media, 27.), sinal: s(17.), sinal_maior: s(21.) }
    }
}

impl Drop for Letras {
    fn drop(&mut self) {
        for f in [self.relogio, self.data, self.nome, self.texto, self.pequena, self.numero, self.sinal, self.sinal_maior] {
            let _ = unsafe { DeleteObject(f) };
        }
    }
}

fn por(p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color, meio: bool) {
    if let Some(b) = escrever(f, s, r.w as i32, r.h as i32, cor, meio) {
        p.image_at(&b, r.x, r.y);
    }
}

struct Digito {
    letra: char,
    folha: Layer,
}

/// Um vidro com uma folha pintada por cima.
struct Ilha {
    vidro: Glass,
    folha: Layer,
}

struct Ponto {
    oco: Layer,
    cheio: Layer,
    aceso: bool,
}

pub struct Rosto {
    gfx: Rc<Gfx>,
    _alvo: DesktopWindowTarget,
    pub m: Medidas,
    mov: Motion,
    cores: Cores,
    letras: Letras,
    borra: bool,
    principal: bool,
    cena: Cena,
    raiz: ContainerVisual,
    papel: SpriteVisual,
    borrado: SpriteVisual,
    veu: SpriteVisual,
    relogio: ContainerVisual,
    digitos: Vec<Digito>,
    data: Layer,
    dica: Layer,
    estado: Ilha,
    musica: Ilha,
    capa: Option<Rc<Bitmap>>,
    energia: Ilha,
    painel: Glass,
    quem: Layer,
    corpo: Layer,
    aviso: Layer,
    trocar: Layer,
    giro: Layer,
    pontos: Vec<Ponto>,
    sobre: Frame,
    foco: Frame,
    saindo: Vec<(ContainerVisual, Visual, Instant)>,
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0. }
}

impl Rosto {
    /// `papel`: a imagem do tamanho da janela. `principal`: a tela que tem o painel e as ilhas; as
    /// outras só mostram o papel e o relógio.
    pub fn novo(gfx: Rc<Gfx>, janela: HWND, m: Medidas, papel_cru: &Bitmap, tema: Tema, desfoque: u8, principal: bool, mov: Motion) -> Result<Rosto> {
        let c = gfx.compositor.clone();
        let alvo = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(janela, false)? };
        let raiz = c.CreateContainerVisual()?;
        alvo.SetRoot(&raiz)?;
        let borrada = borrar(papel_cru, 46. * m.k);
        let papel_claro = luz(&borrada) > 0.58;
        let claro = match tema {
            Tema::Claro => true,
            Tema::Escuro => false,
            Tema::Auto => papel_claro,
        };
        let cores = Cores::do_tema(claro, papel_claro);

        let folha = |b: &Bitmap| -> Result<Layer> {
            let l = gfx.layer()?;
            l.paint(b.w as f32, b.h as f32, 1., |p| p.image_at(b, 0., 0.))?;
            l.stretch()?;
            Ok(l)
        };
        let inteira = |b: &CompositionBrush| -> Result<SpriteVisual> {
            let v = c.CreateSpriteVisual()?;
            v.SetSize(v2(m.w, m.h))?;
            v.SetCenterPoint(v3(m.w / 2., m.h / 2.))?;
            v.SetBrush(b)?;
            Ok(v)
        };
        let borrada: CompositionBrush = folha(&borrada)?.brush().cast()?;
        let papel = inteira(&folha(papel_cru)?.brush().cast()?)?;
        let borrado = inteira(&match desfoque {
            0 => borrada.clone(),
            d => folha(&borrar(papel_cru, d.min(100) as f32 * 0.8 * m.k))?.brush().cast()?,
        })?;
        borrado.SetOpacity(0.)?;
        // Um véu só em cima e embaixo, onde ficam as letras.
        let b = c.CreateLinearGradientBrush()?;
        b.SetStartPoint(v2(0., 0.))?;
        b.SetEndPoint(v2(0., 1.))?;
        for (t, a) in [(0., 0.34), (0.42, 0.16), (0.7, 0.1), (1., 0.42)] {
            b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(t, ui_color(cores.veu.alpha(a)))?)?;
        }
        let veu = inteira(&b.cast()?)?;

        let relogio = c.CreateContainerVisual()?;
        relogio.SetSize(v2(m.w, m.h))?;
        // O borrado já está pronto: o vidro não custa nada, mesmo com a transparência do Windows desligada.
        let estilo = GlassStyle::new(&gfx, Backdrop::Wallpaper(borrada), m.k, if cores.claro { 0.45 } else { 0.8 })?;
        let vidro = |r: Rect, raio: f32, ancora: (f32, f32), t: Palette| -> Result<Glass> {
            let g = Glass::new(&gfx, (m.w, m.h))?;
            g.style(&estilo, &t)?;
            g.set_anchor(ancora.0, ancora.1)?;
            g.move_to(Shape { rect: r, radius: raio * m.k }, None)?;
            g.hide()?;
            Ok(g)
        };
        let ilha = |r: Rect, ancora: (f32, f32)| -> Result<Ilha> {
            let i = Ilha { vidro: vidro(r, 24., ancora, cores.vidro)?, folha: gfx.layer()? };
            i.vidro.content.Children()?.InsertAtTop(&i.folha.visual)?;
            Ok(i)
        };
        let t = cores.vidro.tint;
        let denso = Palette { tint: (t.0.alpha(t.0.a + 0.1), t.1.alpha(t.1.a + 0.1)), ..cores.vidro };
        let r = Rosto {
            estado: ilha(rect(m.w - m.un(148.), m.un(40.), m.un(100.), m.un(46.)), (1., 0.))?,
            musica: ilha(m.musica(), (0., 1.))?,
            energia: ilha(m.energia(3), (1., 1.))?,
            painel: vidro(m.painel(Modo::Pin), RAIO, (0.5, 0.5), denso)?,
            data: gfx.layer()?,
            dica: gfx.layer()?,
            quem: gfx.layer()?,
            corpo: gfx.layer()?,
            aviso: gfx.layer()?,
            trocar: gfx.layer()?,
            giro: gfx.layer()?,
            sobre: Frame::new(&gfx, (m.w, m.h), 0., cores.texto.alpha(if cores.claro { 0.08 } else { 0.13 }))?,
            foco: Frame::new(&gfx, (m.w, m.h), (2.5 * m.k).round().max(2.), cores.acento)?,
            letras: Letras::novas(m.k),
            borra: desfoque > 0,
            digitos: Vec::new(),
            capa: None,
            pontos: Vec::new(),
            saindo: Vec::new(),
            cena: Cena::default(),
            _alvo: alvo,
            gfx: gfx.clone(),
            m,
            mov,
            cores,
            principal,
            raiz,
            papel,
            borrado,
            veu,
            relogio,
        };
        r.montar()?;
        Ok(r)
    }

    /// Quem fica na frente de quem.
    fn montar(&self) -> Result<()> {
        let f = self.raiz.Children()?;
        for v in [self.papel.cast::<Visual>()?, self.borrado.cast()?, self.veu.cast()?, self.relogio.cast()?, self.dica.visual.cast()?] {
            f.InsertAtTop(&v)?;
        }
        for g in [&self.estado.vidro, &self.musica.vidro, &self.energia.vidro, &self.painel] {
            f.InsertAtTop(&g.root)?;
        }
        let d = self.painel.content.Children()?;
        for l in [&self.corpo, &self.quem, &self.giro, &self.aviso, &self.trocar] {
            d.InsertAtTop(&l.visual)?;
        }
        f.InsertAtTop(&self.sobre.visual)?;
        f.InsertAtTop(&self.foco.visual)?;
        self.relogio.Children()?.InsertAtTop(&self.data.visual)?;
        // O relógio encolhe em volta do próprio meio.
        self.relogio.SetCenterPoint(v3(self.m.w / 2., self.meio_do_relogio()))?;
        self.pintar_giro()
    }

    fn topo_do_relogio(&self) -> f32 {
        (self.m.h * if self.principal { 0.15 } else { 0.32 }).round()
    }
    fn meio_do_relogio(&self) -> f32 {
        self.topo_do_relogio() + self.m.un(38. + DIGITOS * 0.6)
    }

    // ---- as peças --------------------------------------------------------------------------------

    /// Um texto solto sobre o papel, com a sombra dele. A folga entra em volta.
    fn texto_solto(&self, l: &Layer, f: HFONT, s: &str, h: f32, cor: Color) -> Result<(f32, f32)> {
        let w = (largura(f, s) as f32 + self.m.un(2.)).min(self.m.w);
        let folga = self.m.un(14.).max(3.);
        let texto = escrever(f, s, w as i32, h as i32, cor, true);
        l.paint(w + folga * 2., h + folga * 2., 1., |p| {
            if let Some(t) = &texto {
                p.image_at(&sombra(t, folga as usize, if self.cores.papel_claro { 0.5 } else { 0.62 }, self.cores.papel_claro), 0., 0.);
                p.image_at(t, folga, folga);
            }
        })?;
        Ok((w, folga))
    }

    fn pintar_relogio(&mut self, hora: &str) -> Result<()> {
        let (f, h) = (self.letras.relogio, self.m.un(DIGITOS * 1.2));
        let larguras: Vec<f32> = hora.chars().map(|c| largura(f, c.encode_utf8(&mut [0; 4])) as f32).collect();
        let (mut x, y) = (((self.m.w - larguras.iter().sum::<f32>()) / 2.).round(), self.topo_do_relogio() + self.m.un(38.));
        let filhos = self.relogio.Children()?;
        let mut antes: Vec<Option<Digito>> = std::mem::take(&mut self.digitos).into_iter().map(Some).collect();
        let nasceu = antes.is_empty();
        let sobe = self.m.un(44.);
        for (i, letra) in hora.chars().enumerate() {
            let velho = antes.get_mut(i).and_then(Option::take);
            let igual = velho.as_ref().is_some_and(|d| d.letra == letra);
            let folga = self.m.un(14.).max(3.);
            let d = if igual {
                velho.unwrap()
            } else {
                if let Some(v) = velho {
                    self.tirar_digito(v, sobe)?;
                }
                let folha = self.gfx.layer()?;
                self.texto_solto(&folha, f, letra.encode_utf8(&mut [0; 4]), h, self.cores.solto)?;
                filhos.InsertAtTop(&folha.visual)?;
                folha.visual.SetOffset(v3(x - folga, y - folga))?;
                if !nasceu {
                    // O minuto novo vem de baixo enquanto o velho sai por cima.
                    fade(&folha.visual, Some(0.), 1., self.mov.flight(), Duration::ZERO)?;
                    go(&folha.visual, h!("Offset.Y"), Some(y - folga + sobe), y - folga, self.mov.panel(), Duration::ZERO)?;
                }
                Digito { letra, folha }
            };
            go(&d.folha.visual, h!("Offset.X"), None, x - folga, self.mov.follow().filter(|_| igual), Duration::ZERO)?;
            self.digitos.push(d);
            x += larguras[i];
        }
        antes.into_iter().flatten().try_for_each(|d| self.tirar_digito(d, sobe))
    }

    fn tirar_digito(&mut self, d: Digito, sobe: f32) -> Result<()> {
        let v: Visual = d.folha.visual.cast()?;
        let y = v.Offset()?.Y;
        go(&v, h!("Offset.Y"), None, y - sobe, self.mov.panel(), Duration::ZERO)?;
        fade(&v, None, 0., self.mov.popover(), Duration::ZERO)?;
        self.saindo.push((self.relogio.clone(), v, Instant::now() + Duration::from_millis(600)));
        Ok(())
    }

    fn pintar_data(&self, data: &str) -> Result<()> {
        let (w, folga) = self.texto_solto(&self.data, self.letras.data, data, self.m.un(40.), self.cores.solto)?;
        self.data.visual.SetOffset(v3(((self.m.w - w) / 2.).round() - folga, self.topo_do_relogio() - folga))
    }

    fn pintar_dica(&self, s: &str) -> Result<()> {
        let (w, folga) = self.texto_solto(&self.dica, self.letras.texto, s, self.m.un(26.), self.cores.solto)?;
        self.dica.visual.SetOffset(v3(((self.m.w - w) / 2.).round() - folga, self.m.h - self.m.un(76.) - folga))?;
        fade(&self.dica.visual, Some(0.), 1., self.mov.content_in(), Duration::ZERO)
    }

    fn mostrar_ilha(&self, i: &Ilha, quer: bool, canto: (f32, f32)) -> Result<()> {
        match (quer, i.vidro.visible()) {
            (true, false) => i.vidro.pop_in(canto, self.mov.content_in()),
            (false, true) => i.vidro.pop_out(self.mov.popover()),
            _ => Ok(()),
        }
    }

    fn pintar_estado(&self, c: &Cena) -> Result<()> {
        let m = &self.m;
        let mut partes: Vec<(&str, String)> = Vec::new();
        if let Some(r) = &c.rede {
            let sinal = match (r.no_ar, r.sem_fio) {
                (false, _) => "\u{F384}",
                (true, true) => ["\u{E871}", "\u{E872}", "\u{E873}", "\u{E874}", "\u{E701}"][r.barras.min(4) as usize],
                (true, false) => "\u{E839}",
            };
            partes.push((sinal, if r.no_ar { r.nome.clone() } else { "Sem internet".into() }));
        }
        if let Some(b) = &c.bateria {
            partes.push((if b.na_tomada { "\u{E83E}" } else if b.cento < 20 { "\u{E851}" } else { "\u{E83F}" }, format!("{}%", b.cento)));
        }
        let quer = self.principal && !partes.is_empty();
        if quer {
            let (h, borda, sinal, vao) = (m.un(46.), m.un(18.), m.un(28.), m.un(20.));
            let larguras: Vec<f32> = partes.iter().map(|p| (largura(self.letras.texto, &p.1) as f32 + 2.).min(m.un(260.))).collect();
            let w = borda * 2. + larguras.iter().map(|l| l + sinal).sum::<f32>() + vao * (partes.len() - 1) as f32;
            let r = rect(m.w - m.un(48.) - w, m.un(40.), w, h);
            self.estado.vidro.move_to(Shape { rect: r, radius: h / 2. }, self.mov.panel().filter(|_| self.estado.vidro.visible()))?;
            self.estado.folha.visual.SetOffset(v3(r.x, r.y))?;
            self.estado.folha.paint(w, h, 1., |p| {
                let mut x = borda;
                for ((s, t), l) in partes.iter().zip(&larguras) {
                    por(p, self.letras.sinal, s, rect(x, 0., sinal, h), self.cores.texto, false);
                    por(p, self.letras.texto, t, rect(x + sinal, 0., *l, h), self.cores.texto, false);
                    x += sinal + l + vao;
                }
            })?;
        }
        self.mostrar_ilha(&self.estado, quer, (m.w - m.un(48.), m.un(40.)))
    }

    fn pintar_musica(&mut self, antes: Option<&Musica>, agora: Option<&Musica>) -> Result<()> {
        let (r, m) = (self.m.musica(), self.m);
        if let Some(n) = agora.filter(|_| self.principal) {
            let lado = m.un(100.);
            if antes.is_none_or(|a| a.capa != n.capa) {
                self.capa = n.capa.as_ref().and_then(|b| de_bytes(b, lado as u32));
            }
            let (l, c, capa) = (&self.letras, &self.cores, self.capa.clone());
            self.musica.folha.visual.SetOffset(v3(r.x, r.y))?;
            self.musica.folha.paint(r.w, r.h, 1., |p| {
                let q = rect(m.un(16.), m.un(16.), lado, lado);
                p.fill(q, m.un(14.), c.texto.alpha(0.1));
                match &capa {
                    Some(b) => p.image_at(&redondo(b, m.un(14.)), q.x, q.y),
                    None => por(p, l.sinal_maior, "\u{E8D6}", q, c.fraco, true),
                }
                let x = q.right() + m.un(16.);
                let w = r.w - x - m.un(18.);
                por(p, l.nome, &n.titulo, rect(x, m.un(16.), w, m.un(30.)), c.texto, false);
                por(p, l.pequena, &n.artista, rect(x, m.un(46.), w, m.un(24.)), c.fraco, false);
                for (i, s) in ["\u{E892}", if n.tocando { "\u{E769}" } else { "\u{E768}" }, "\u{E893}"].into_iter().enumerate() {
                    let b = m.botao_da_musica(i);
                    por(p, l.sinal, s, rect(b.x - r.x, b.y - r.y, b.w, b.h), c.texto, true);
                }
            })?;
        }
        self.mostrar_ilha(&self.musica, self.principal && agora.is_some(), (r.x, r.bottom()))
    }

    fn pintar_energia(&self, sinais: &[&str]) -> Result<()> {
        let (n, m) = (sinais.len(), self.m);
        let r = m.energia(n);
        if n > 0 {
            self.energia.vidro.move_to(Shape { rect: r, radius: r.h / 2. }, None)?;
            self.energia.folha.visual.SetOffset(v3(r.x, r.y))?;
            self.energia.folha.paint(r.w, r.h, 1., |p| {
                for (i, s) in sinais.iter().enumerate() {
                    let b = m.botao_da_energia(n, i);
                    por(p, self.letras.sinal_maior, s, rect(b.x - r.x, b.y - r.y, b.w, b.h), self.cores.texto, true);
                }
            })?;
        }
        self.mostrar_ilha(&self.energia, self.principal && n > 0, (r.right(), r.bottom()))
    }

    /// O arco que gira em volta da pessoa enquanto a senha é conferida.
    fn pintar_giro(&self) -> Result<()> {
        let lado = self.m.un(96.);
        self.giro.paint(lado, lado, 1., |p| p.ring((lado / 2., lado / 2.), lado / 2. - self.m.un(3.), self.m.un(3.), 0.28, self.cores.acento, Color::WHITE.alpha(0.)))?;
        self.giro.visual.SetCenterPoint(v3(lado / 2., lado / 2.))?;
        self.giro.visual.SetOpacity(0.)
    }

    fn girar(&self, sim: bool) -> Result<()> {
        if sim {
            let a = self.gfx.compositor.CreateScalarKeyFrameAnimation()?;
            a.InsertKeyFrame(0., 0.)?;
            a.InsertKeyFrameWithEasingFunction(1., 360., &self.gfx.compositor.CreateLinearEasingFunction()?)?;
            a.SetDuration(span(Duration::from_millis(900)))?;
            a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            self.giro.visual.StartAnimation(h!("RotationAngleInDegrees"), &a)?;
            return fade(&self.giro.visual, None, 1., self.mov.content_in(), Duration::ZERO);
        }
        self.giro.visual.StopAnimation(h!("RotationAngleInDegrees"))?;
        fade(&self.giro.visual, None, 0., self.mov.content_out(), Duration::ZERO)
    }

    /// Tudo do painel que só muda com o modo: a pessoa, as teclas ou o campo.
    fn pintar_painel(&self, c: &Cena) -> Result<()> {
        let (m, l, cor) = (self.m, &self.letras, self.cores);
        let r = m.painel(c.modo);
        let topo = m.no_painel(c.modo, 26., 360., 130.);
        self.quem.visual.SetOffset(v3(topo.x, topo.y))?;
        self.quem.paint(topo.w, topo.h, 1., |p| {
            let a = m.un(80.);
            let q = rect((topo.w - a) / 2., 0., a, a);
            p.fill(q, a / 2., cor.acento);
            let inicial: String = c.quem.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            por(p, l.data, &inicial, q, rgb(0x201508), true);
            por(p, l.nome, &c.quem, rect(0., m.un(92.), topo.w, m.un(34.)), cor.texto, true);
        })?;
        let g = m.no_painel(c.modo, 18., 96., 96.);
        self.giro.visual.SetOffset(v3(g.x, g.y))?;
        self.corpo.visual.SetOffset(v3(r.x, r.y))?;
        self.corpo.paint(r.w, r.h, 1., |p| {
            let dentro = |q: Rect| q.offset(-r.x, -r.y);
            let fundo = cor.texto.alpha(if cor.claro { 0.07 } else { 0.1 });
            if c.modo == Modo::Pin {
                for i in 0..12 {
                    let q = dentro(m.tecla(i));
                    if i == PRONTO {
                        p.fill(q, m.un(20.), cor.acento);
                        por(p, l.sinal_maior, "\u{E72A}", q, rgb(0x201508), true);
                    } else {
                        p.fill(q, m.un(20.), fundo);
                        match numero(i) {
                            Some(n) => por(p, l.numero, n.encode_utf8(&mut [0; 4]), q, cor.texto, true),
                            None => por(p, l.sinal_maior, "\u{E750}", q, cor.texto, true),
                        }
                    }
                }
            } else {
                let q = dentro(m.no_painel(c.modo, 166., 312., 50.));
                p.fill(q, m.un(16.), fundo);
                p.stroke(q, m.un(16.), m.un(1.5).max(1.), cor.texto.alpha(0.22));
                let raio = m.un(if c.modo == Modo::Senha { 16. } else { 12. });
                let folha = if let Modo::Teclas(f) = c.modo { f } else { Folha::default() };
                for (o, q) in m.alvos(&Cena { pedindo: true, modo: c.modo, ..Default::default() }) {
                    let q = dentro(q);
                    let acesa = o == Onde::Entrar || (o == Onde::Maiuscula && folha.maiuscula);
                    let tinta = if acesa { rgb(0x201508) } else { cor.texto };
                    if o != Onde::Campo {
                        p.fill(q, raio, if acesa { cor.acento } else { fundo });
                    }
                    match o {
                        Onde::Letra(i) => folha.letra(i).map_or((), |n| por(p, l.nome, n.encode_utf8(&mut [0; 4]), q, tinta, true)),
                        Onde::Maiuscula => por(p, l.sinal_maior, "\u{E752}", q, tinta, true),
                        Onde::Apagar => por(p, l.sinal_maior, "\u{E750}", q, tinta, true),
                        Onde::Sinais => por(p, l.texto, if folha.sinais { "abc" } else { "!#ã" }, q, tinta, true),
                        Onde::Espaco => por(p, l.pequena, "espaço", q, cor.fraco, true),
                        Onde::Entrar => por(p, l.texto, "Entrar", q, tinta, true),
                        _ => {}
                    }
                }
            }
        })?;
        let t = m.trocar(c.modo);
        self.trocar.visual.SetOffset(v3(t.x, t.y))?;
        self.trocar.paint(t.w, t.h, 1., |p| por(p, l.pequena, c.trocar, rect(0., 0., t.w, t.h), cor.fraco, true))
    }

    fn pintar_aviso(&self, c: &Cena) -> Result<()> {
        let r = self.m.no_painel(c.modo, if c.modo == Modo::Pin { 212. } else { 222. }, 372., 30.);
        self.aviso.visual.SetOffset(v3(r.x, r.y))?;
        self.aviso.paint(r.w, r.h, 1., |p| por(p, self.letras.pequena, &c.aviso, rect(0., 0., r.w, r.h), if c.erro { self.cores.erro } else { self.cores.fraco }, true))?;
        fade(&self.aviso.visual, Some(0.), 1., self.mov.content_in(), Duration::ZERO)
    }

    /// As bolinhas da senha: ocas à espera, e a que acaba de entrar pula.
    fn pontos(&mut self, c: &Cena) -> Result<()> {
        const NO_CAMPO: usize = 16;
        let (m, raio) = (self.m, self.m.un(7.));
        let (total, cheios) = match c.modo {
            Modo::Pin => (c.digitados.max(4), c.digitados),
            _ => (c.digitados.min(NO_CAMPO), c.digitados.min(NO_CAMPO)),
        };
        let filhos = self.painel.content.Children()?;
        while self.pontos.len() < total {
            let (oco, cheio, lado) = (self.gfx.layer()?, self.gfx.layer()?, raio * 2. + 2.);
            oco.paint(lado, lado, 1., |p| p.stroke(rect(1., 1., raio * 2., raio * 2.), raio, m.un(1.6).max(1.), self.cores.texto.alpha(0.45)))?;
            cheio.paint(lado, lado, 1., |p| p.fill(rect(1., 1., raio * 2., raio * 2.), raio, self.cores.texto))?;
            for l in [&oco, &cheio] {
                l.visual.SetCenterPoint(v3(lado / 2., lado / 2.))?;
                filhos.InsertAtTop(&l.visual)?;
            }
            scale(&cheio.visual, None, 0., None, Duration::ZERO)?;
            oco.visual.SetOpacity(0.)?;
            self.pontos.push(Ponto { oco, cheio, aceso: false });
        }
        let r = m.no_painel(c.modo, if c.modo == Modo::Pin { 168. } else { 166. }, 312., if c.modo == Modo::Pin { 40. } else { 50. });
        let passo = m.un(26.).min(m.un(300.) / total.max(1) as f32);
        let x0 = r.cx() - passo * (total.max(1) - 1) as f32 / 2.;
        for (i, p) in self.pontos.iter_mut().enumerate() {
            let (x, y) = (x0 + passo * i.min(total.max(1) - 1) as f32 - raio - 1., r.cy() - raio - 1.);
            for l in [&p.oco, &p.cheio] {
                go(&l.visual, h!("Offset.X"), None, x, self.mov.follow().filter(|_| p.aceso), Duration::ZERO)?;
                go(&l.visual, h!("Offset.Y"), None, y, None, Duration::ZERO)?;
            }
            fade(&p.oco.visual, None, if c.modo == Modo::Pin && i < total { 1. } else { 0. }, Duration::ZERO, Duration::ZERO)?;
            let aceso = i < cheios;
            if p.aceso != aceso {
                p.aceso = aceso;
                scale(&p.cheio.visual, None, aceso as u8 as f32, if aceso { self.mov.bounce() } else { self.mov.retreat() }, Duration::ZERO)?;
            }
        }
        Ok(())
    }

    // ---- as mudanças -----------------------------------------------------------------------------

    /// A cena de agora; só o que mudou é pintado.
    pub fn mostrar(&mut self, c: Cena) -> Result<()> {
        let a = std::mem::take(&mut self.cena);
        let novo = self.digitos.is_empty();
        if novo || a.hora != c.hora {
            self.pintar_relogio(&c.hora)?;
        }
        if novo || a.data != c.data {
            self.pintar_data(&c.data)?;
        }
        if self.principal {
            if a.dica != c.dica {
                self.pintar_dica(&c.dica)?;
            }
            if novo || a.rede != c.rede || a.bateria != c.bateria {
                self.pintar_estado(&c)?;
            }
            if a.musica != c.musica {
                self.pintar_musica(a.musica.as_ref(), c.musica.as_ref())?;
            }
            if a.energia != c.energia {
                self.pintar_energia(&c.energia)?;
            }
            let modo = novo || a.modo != c.modo || a.quem != c.quem || a.trocar != c.trocar;
            if modo {
                self.painel.move_to(Shape { rect: self.m.painel(c.modo), radius: RAIO * self.m.k }, self.mov.panel().filter(|_| self.painel.visible()))?;
                self.pintar_painel(&c)?;
                // O que o cursor acendia era do painel de antes.
                self.sobre.hide(self.mov.popover())?;
            }
            if modo || a.digitados != c.digitados {
                self.pontos(&c)?;
            }
            if modo || a.aviso != c.aviso || a.erro != c.erro {
                self.pintar_aviso(&c)?;
            }
            if a.conferindo != c.conferindo {
                self.girar(c.conferindo)?;
            }
        }
        if a.pedindo != c.pedindo {
            self.abrir(c.pedindo)?;
        }
        let mudou = a.foco != c.foco;
        let antes = a.foco;
        self.cena = c;
        if mudou {
            match self.cena.foco.and_then(|f| Some((f, self.lugar(f)?))) {
                Some((f, r)) => {
                    let junto = antes.is_some_and(|a| grupo(a) == grupo(f));
                    self.foco.go(r.inset(-self.m.un(3.), -self.m.un(3.)), self.raio_de(f) + self.m.un(3.), self.mov.follow().filter(|_| junto), self.mov.content_in())?;
                }
                None => self.foco.hide(self.mov.popover())?,
            }
        }
        Ok(())
    }

    fn lugar(&self, o: Onde) -> Option<Rect> {
        self.m.alvos(&self.cena).into_iter().find(|a| a.0 == o).map(|a| a.1)
    }

    fn raio_de(&self, o: Onde) -> f32 {
        self.m.un(match o {
            Onde::Tecla(_) => 20.,
            Onde::Entrar if self.cena.modo == Modo::Senha => 16.,
            Onde::Campo => 16.,
            Onde::Letra(_) | Onde::Maiuscula | Onde::Sinais | Onde::Espaco | Onde::Apagar | Onde::Entrar => 12.,
            _ => 25.,
        })
    }

    pub fn em(&self, x: f32, y: f32) -> Option<Onde> {
        self.m.alvos(&self.cena).into_iter().find(|(_, r)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom()).map(|a| a.0)
    }

    /// O painel chega, o papel borra e o relógio sobe e encolhe; ou o contrário.
    fn abrir(&self, sim: bool) -> Result<()> {
        let tempo = self.mov.flight();
        fade(&self.borrado, None, if sim && self.borra { 1. } else { 0. }, tempo, Duration::ZERO)?;
        for v in [&self.papel, &self.borrado] {
            go(v, h!("Scale.X"), None, if sim { 1.09 } else { 1.03 }, self.mov.retreat(), Duration::ZERO)?;
            go(v, h!("Scale.Y"), None, if sim { 1.09 } else { 1.03 }, self.mov.retreat(), Duration::ZERO)?;
        }
        if !self.principal {
            return Ok(());
        }
        let r = self.m.painel(self.cena.modo);
        let (tam, y) = if sim { (0.46, self.m.painel(Modo::Pin).y * 0.52 - self.meio_do_relogio()) } else { (1., 0.) };
        scale(&self.relogio, None, tam, self.mov.panel(), Duration::ZERO)?;
        go(&self.relogio, h!("Offset.Y"), None, y, self.mov.panel(), Duration::ZERO)?;
        fade(&self.dica.visual, None, if sim { 0. } else { 1. }, self.mov.content_in(), Duration::ZERO)?;
        if sim {
            self.painel.pop_in((r.cx(), r.cy()), self.mov.content_in())?;
            go(&self.painel.root, h!("Offset.Y"), Some(self.m.un(70.)), 0., self.mov.panel(), Duration::ZERO)
        } else {
            go(&self.painel.root, h!("Offset.Y"), None, self.m.un(40.), self.mov.retreat(), Duration::ZERO)?;
            self.painel.pop_out(self.mov.popover())
        }
    }

    /// O "não" de sempre: o painel balança.
    pub fn recusar(&self) -> Result<()> {
        if self.mov.reduced {
            return Ok(());
        }
        let a = self.gfx.compositor.CreateScalarKeyFrameAnimation()?;
        for (i, x) in [0., -18., 15., -11., 7., -3., 0.].into_iter().enumerate() {
            a.InsertKeyFrame(i as f32 / 6., x * self.m.k)?;
        }
        a.SetDuration(span(Duration::from_millis(420)))?;
        self.painel.root.StartAnimation(h!("Offset.X"), &a)
    }

    /// O cursor: acende o que está embaixo dele, e o papel anda um pouco para o outro lado.
    pub fn cursor(&self, em: Option<(f32, f32)>) -> Result<Option<Onde>> {
        let o = em.and_then(|(x, y)| self.em(x, y));
        match o.and_then(|o| Some((o, self.lugar(o)?))) {
            Some((f, r)) => self.sobre.go(r, self.raio_de(f), self.mov.follow().filter(|_| self.sobre.at().is_some()), self.mov.popover())?,
            None => self.sobre.hide(self.mov.popover())?,
        }
        if let Some((x, y)) = em.filter(|_| !self.mov.reduced) {
            for (n, v) in [(h!("Offset.X"), (0.5 - x / self.m.w) * self.m.un(18.)), (h!("Offset.Y"), (0.5 - y / self.m.h) * self.m.un(12.))] {
                go(&self.papel, n, None, v, self.mov.panel(), Duration::ZERO)?;
                go(&self.borrado, n, None, v, self.mov.panel(), Duration::ZERO)?;
            }
        }
        Ok(o)
    }

    /// A luz que se espalha de um aperto.
    pub fn apertar(&mut self, o: Onde, em: Option<(f32, f32)>) -> Result<()> {
        let (Some(r), tempo) = (self.lugar(o), self.mov.bloom()) else { return Ok(()) };
        if tempo.is_zero() {
            return Ok(());
        }
        let v = bloom(&self.gfx, r, self.raio_de(o), em.unwrap_or((r.cx(), r.cy())), Color::WHITE.alpha(0.5), tempo)?;
        self.raiz.Children()?.InsertAtTop(&v)?;
        self.saindo.push((self.raiz.clone(), v.cast()?, Instant::now() + tempo));
        Ok(())
    }

    /// Do preto para o papel, que assenta, com o relógio subindo.
    pub fn chegar(&self) -> Result<()> {
        let t = self.mov.flight();
        fade(&self.raiz, Some(0.), 1., t.mul_f32(0.7), Duration::ZERO)?;
        for v in [&self.papel, &self.borrado] {
            zoom(v, Some(if self.mov.reduced { 1.03 } else { 1.14 }), 1.03, t * 2)?;
        }
        if !self.mov.reduced {
            go(&self.relogio, h!("Offset.Y"), Some(self.m.un(60.)), 0., self.mov.swing(), Duration::ZERO)?;
        }
        Ok(())
    }

    /// Entrou: tudo sai e fica o papel limpo. Devolve quanto demora.
    pub fn sair(&self) -> Result<Duration> {
        let t = self.mov.flight().mul_f32(0.6);
        self.painel.pop_out(t.mul_f32(0.5))?;
        for i in [&self.estado, &self.musica, &self.energia] {
            i.vidro.pop_out(t.mul_f32(0.6))?;
        }
        for v in [self.sobre.visual.cast::<Visual>()?, self.foco.visual.cast()?, self.dica.visual.cast()?, self.veu.cast()?, self.borrado.cast()?, self.relogio.cast()?] {
            fade(&v, None, 0., t, Duration::ZERO)?;
        }
        go(&self.relogio, h!("Offset.Y"), None, -self.m.h * 0.3, self.mov.retreat(), Duration::ZERO)?;
        zoom(&self.papel, None, 1., t)?;
        Ok(t)
    }

    /// Tira o que já terminou de sair. Devolve quando chamar de novo.
    pub fn faxina(&mut self, agora: Instant) -> Option<Instant> {
        self.saindo.retain(|(de, v, ate)| {
            let fica = *ate > agora;
            if !fica {
                let _ = de.Children().and_then(|f| f.Remove(v));
            }
            fica
        });
        let vidros = [&self.estado.vidro, &self.musica.vidro, &self.energia.vidro, &self.painel].into_iter().filter_map(|g| g.tick(agora).ok().flatten());
        self.saindo.iter().map(|s| s.2).chain(vidros).min()
    }
}

fn grupo(o: Onde) -> u8 {
    match o {
        Onde::Musica(_) => 1,
        Onde::Energia(_) => 2,
        _ => 0,
    }
}

/// A imagem com os cantos cortados.
fn redondo(b: &Bitmap, raio: f32) -> Bitmap {
    let (w, h) = (b.w as f32, b.h as f32);
    let mut px = b.bgra.clone();
    for (i, p) in px.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % b.w) as f32 + 0.5, (i as u32 / b.w) as f32 + 0.5);
        let (dx, dy) = ((raio - x).max(x - (w - raio)).max(0.), (raio - y).max(y - (h - raio)).max(0.));
        let a = (raio - dx.hypot(dy) + 0.5).clamp(0., 1.);
        if a < 1. {
            p.iter_mut().for_each(|c| *c = (*c as f32 * a).round() as u8);
        }
    }
    Bitmap { w: b.w, h: b.h, bgra: px }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cena(modo: Modo) -> Cena {
        Cena { pedindo: true, modo, trocar: "Usar a senha do Windows", musica: Some(Musica::default()), energia: vec!["a", "b", "c"], ..Default::default() }
    }

    #[test]
    fn nada_se_encosta_nem_sai_da_tela() {
        for (w, h) in [(3840, 2160), (1920, 1080), (1366, 768), (1280, 800), (3440, 1440), (1080, 1920)] {
            let m = Medidas::nova(w, h);
            for modo in [Modo::Pin, Modo::Senha, Modo::Teclas(Folha::default())] {
                let v = m.alvos(&cena(modo));
                for (i, (o, r)) in v.iter().enumerate() {
                    assert!(r.x >= 0. && r.y >= 0. && r.right() <= m.w && r.bottom() <= m.h, "{w}x{h} {o:?} {r:?}");
                    for (q, s) in &v[i + 1..] {
                        assert!(r.right() <= s.x || s.right() <= r.x || r.bottom() <= s.y || s.bottom() <= r.y, "{w}x{h} {o:?} em cima de {q:?}");
                    }
                }
                let p = m.painel(modo);
                let q = m.musica();
                assert!(p.x >= q.right() || p.bottom() <= q.y || (w as f32 / h as f32) < 1.5, "{w}x{h} {modo:?} em cima da música");
                for (o, r) in v.iter().filter(|a| grupo(a.0) == 0) {
                    assert!(r.x >= p.x && r.right() <= p.right() && r.bottom() <= p.bottom(), "{o:?} fora do painel");
                }
            }
        }
    }

    #[test]
    fn o_direcional_chega_em_tudo_e_volta() {
        let m = Medidas::nova(1920, 1080);
        for modo in [Modo::Pin, Modo::Senha, Modo::Teclas(Folha::default())] {
            let v = m.alvos(&cena(modo));
            let mut visto = vec![vizinho(&v, None, (0, 1)).unwrap()];
            let mut i = 0;
            while i < visto.len() {
                for d in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let n = vizinho(&v, Some(visto[i]), d).unwrap();
                    if !visto.contains(&n) {
                        visto.push(n);
                    }
                }
                i += 1;
            }
            assert_eq!(visto.len(), v.len(), "{modo:?}: {visto:?}");
        }
        let v = m.alvos(&cena(Modo::Pin));
        assert_eq!(vizinho(&v, None, (1, 0)), Some(Onde::Tecla(4)));
        assert_eq!(vizinho(&v, Some(Onde::Tecla(4)), (1, 0)), Some(Onde::Tecla(5)));
        assert_eq!(vizinho(&v, Some(Onde::Tecla(7)), (0, 1)), Some(Onde::Tecla(ZERO)));
    }

    #[test]
    fn o_teclado_da_tela_escreve_qualquer_senha_comum() {
        let folha = |maiuscula, sinais| (0..41).filter_map(|i| Folha { maiuscula, sinais }.letra(i)).collect::<String>();
        let todas = [folha(false, false), folha(true, false), folha(false, true), folha(true, true)];
        assert!(todas.iter().all(|f| f.chars().count() == 40), "{todas:?}");
        let tudo = todas.concat();
        // O teclado comum inteiro, e os acentos do português.
        for c in (0x21u8..0x7f).map(char::from).chain("áàâãéêíóôõúçÁÀÂÃÉÊÍÓÔÕÚÇ".chars()) {
            assert!(tudo.contains(c), "falta {c}");
        }
        for f in [&todas[0], &todas[2]] {
            assert!(f.chars().enumerate().all(|(i, c)| f.chars().skip(i + 1).all(|d| d != c)), "repetida em {f}");
        }
    }

    #[test]
    fn as_teclas_dizem_o_numero_certo() {
        let s: String = (0..12).filter_map(numero).collect();
        assert_eq!(s, "1234567890");
        assert_eq!((numero(APAGAR), numero(PRONTO)), (None, None));
    }
}
