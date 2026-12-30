//! A BARRA DE VIDRO: ilhas soltas acima da borda (o cartão do perfil; os jogos; o Iniciar e os apps; a memória, o
//! processador e o relógio), com o que está atrás borrado ao vivo, e tudo reagindo ao cursor: o ícone cresce, uma gota escorre de
//! um para o outro, a borda acende onde ele passa, o clique espalha luz e o app aberto pula.
//!
//! QUEM MEXE É O WINDOWS. O vidro, as molas e a lente são do Smooth (`smooth::vidro`,
//! `smooth::pecas`) e rodam no compositor do sistema: daqui só sai o destino de cada coisa. O
//! laço do Matrix ocupado não faz a barra engasgar, e parada ela não custa nada. O que se
//! pinta (ícone, texto) é pintado uma vez, no processador, e só quando muda.
//!
//! DUAS JANELAS: a que se vê é do compositor, vai um pouco acima da faixa (a sombra e o ícone
//! grande cabem) e deixa todo clique passar; a que ouve o mouse e o controle é a de
//! `barra_console`, do tamanho da faixa e sem nada pintado. Sem o compositor, `barra_console`
//! pinta a barra lisa de antes.
use crate::smooth::cores::{rgb, Color};
use crate::smooth::gfx::{Gfx, Layer};
use crate::smooth::molas::{Motion, Spring};
use crate::smooth::pecas::{bloom, dip, glide, hop, light, Frame, Lens};
use crate::smooth::pincel::{Bitmap, Painter};
use crate::smooth::vidro::{fade, go, scale, ui_color, Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

/// A altura da faixa nas unidades do desenho; tudo abaixo é medido nelas.
pub const ALTURA: f32 = 60.;
/// Quanto a janela que se vê sobe além da faixa.
const SOBRA: f32 = 40.;
const LADO: f32 = 48.;
const PONTA: f32 = 7.;
const ICONE: f32 = 30.;
/// O vão entre a ilha dos jogos e a dos apps.
const ENTRE: f32 = 10.;
/// Quanto cresce o ícone bem debaixo do cursor, e até onde a lente alcança.
const CRESCE: f32 = 1.38;
const ALCANCE: f32 = 92.;
/// A altura do pulo de quem abre e de quem só vem para a frente.
const ABRIU: f32 = 15.;
const VEIO: f32 = 6.;
/// Até onde os lugares se apertam para o cartão e os medidores caberem.
const APERTADO: f32 = 34.;
/// A folga entre a borda da tela e as ilhas das pontas, a entre duas ilhas de texto e a delas para os ícones.
const MARGEM: f32 = 9.;
const FOLGA: f32 = 8.;
const LONGE: f32 = 10.;
/// A foto do perfil, e o que há antes dela.
const FOTO: f32 = 30.;
const BEIRA: f32 = 6.;
/// O cartão, onde se diz em que ícone o cursor ou o foco está.
pub const CARTAO: usize = usize::MAX;
/// E a hora, que abre o calendário ou a central de avisos.
pub const RELOGIO: usize = usize::MAX - 1;
/// O lugar de cada ícone de perto do relógio, o desenho dele e a beirada da ilha.
const MIUDO: f32 = 30.;
const DESENHO: f32 = 18.;
const BEIRADA: f32 = 6.;

/// O primeiro deles, onde a barra diz em que ícone o cursor ou o foco está.
pub const PRIMEIRO: usize = usize::MAX / 2;

/// Os pontos do ícone, com a cor já multiplicada pelo alfa.
#[derive(PartialEq)]
pub struct Imagem {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

/// Um lugar na ilha. Sem `id`, o que passa para os seguintes.
#[derive(Clone, Default)]
pub struct Miudo {
    pub id: u32,
    pub imagem: Option<std::sync::Arc<Imagem>>,
}

impl PartialEq for Miudo {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
            && match (&self.imagem, &o.imagem) {
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}
impl std::fmt::Debug for Miudo {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Miudo({})", self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cores {
    pub texto: Color,
    pub fraco: Color,
    /// O da frente, o foco do controle e quem chama.
    pub acento: Color,
    pub vidro: Palette,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Quem ele é, de uma lista para a outra.
    pub chave: String,
    /// O `HBITMAP` do ícone; 0 enquanto não chega.
    pub icone: isize,
    pub inicial: String,
    pub janelas: usize,
    pub na_frente: bool,
    pub chama: bool,
    /// O número da tela, quando a janela está em outra.
    pub tela: u8,
    /// O botão Iniciar do Windows: a marca é pintada aqui.
    pub iniciar: bool,
    /// O das telas: o sinal também é pintado aqui.
    pub telas: bool,
    /// O dos arquivos, igual.
    pub arquivos: bool,
    /// O do gerenciador de tarefas, igual.
    pub tarefas: bool,
    /// O do painel rápido, igual.
    pub rapido: bool,
    /// Um jogo: fica na ilha ao lado. Todos vêm antes dos apps.
    pub jogo: bool,
    /// No quick resume.
    pub guardado: bool,
}

/// O uso do PC agora: a memória e o processador, de 0 a 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Uso {
    pub memoria: f32,
    /// Quanto dela está em uso, já escrito, e quanto há.
    pub usada: String,
    pub total: String,
    /// Do mais antigo para o de agora.
    pub processador: Vec<f32>,
}

/// O perfil do Xbox: a foto, a gamertag e o gamerscore.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cartao {
    pub nome: String,
    /// O gamerscore, já escrito; vazio enquanto não se sabe.
    pub pontos: String,
    /// O `HBITMAP` da foto, já redonda (`lado_da_foto`); 0 sem ela.
    pub foto: isize,
}

/// O que as pontas da barra guardam, e os ícones respeitam. O desenho e o clique usam a mesma.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reservas {
    pub esquerda: i32,
    pub direita: i32,
    /// A largura do cartão; 0 sem ele.
    pub cartao: i32,
    /// Com o nome e os pontos, e não só a foto.
    pub inteiro: bool,
    /// A largura da ilha dos ícones de perto do relógio; 0 sem ela.
    pub bandeja: i32,
}

impl Reservas {
    /// O ponto `x` da faixa é do cartão? O canto da tela também vale.
    pub fn no_cartao(&self, x: i32, altura: i32) -> bool {
        self.cartao > 0 && x >= 0 && x < (MARGEM * altura as f32 / ALTURA).round() as i32 + self.cartao
    }
}

/// Um botão do controle e o que ele faz.
#[derive(Clone, Debug, PartialEq)]
pub struct Dica {
    pub botao: &'static str,
    pub rotulo: &'static str,
    pub cor: Color,
    /// Só o anel, com a letra da cor dele (o tema Xbox).
    pub anel: bool,
}

/// Tudo o que a barra mostra. Só o que mudou desde a última é refeito.
#[derive(Clone, Debug, PartialEq)]
pub struct Cena {
    pub largura: i32,
    pub altura: i32,
    pub cores: Cores,
    /// Sem transparência no Windows, o vidro é fechado.
    pub fechado: bool,
    pub itens: Vec<Item>,
    pub foco: Option<usize>,
    pub cartao: Option<Cartao>,
    pub reservas: Reservas,
    pub hora: String,
    /// Há aviso que a pessoa ainda não viu: a hora fica da cor do tema.
    pub novas: bool,
    /// Os ícones de perto do relógio (`bandeja_barra`).
    pub bandeja: Vec<Miudo>,
    pub uso: Option<Uso>,
    /// Da direita para a esquerda; as que não cabem saem.
    pub dicas: Vec<Dica>,
}

impl Cena {
    fn jogos(&self) -> usize {
        self.itens.iter().take_while(|i| i.jogo).count()
    }
    fn posicoes(&self) -> Vec<(i32, i32)> {
        posicoes(self.jogos(), self.itens.len(), self.largura, self.altura, self.reservas)
    }
}

/// Onde fica cada ícone na faixa: (x, lado do lugar dele). Os apps no meio da tela e, antes
/// deles, os `jogos` primeiros, na ilha ao lado. Com muitos os lugares se apertam, em vez de
/// sair da tela ou de entrar no que as pontas guardam; só saem do meio quando não há outro jeito.
pub fn posicoes(jogos: usize, n: usize, largura: i32, altura: i32, r: Reservas) -> Vec<(i32, i32)> {
    if n == 0 {
        return Vec::new();
    }
    let k = altura as f32 / ALTURA;
    let jogos = if jogos < n { jogos as i32 } else { 0 };
    let entre = if jogos > 0 { ((PONTA * 2. + ENTRE) * k) as i32 } else { 0 };
    let lado = ((LADO * k) as i32).min((((largura - r.esquerda - r.direita) as f32 - 4. * PONTA * k - entre as f32) / n as f32) as i32).max(1);
    let x0 = (largura - lado * (n as i32 - jogos)) / 2;
    let ponta = (2. * PONTA * k) as i32;
    let x0 = x0.min(largura - r.direita - ponta - lado * (n as i32 - jogos));
    // Os jogos não passam da borda: sem lugar, tudo anda para a direita.
    let x0 = x0.max(r.esquerda + ponta + lado * jogos + entre);
    (0..n as i32).map(|i| (x0 + lado * (i - jogos) - if i < jogos { entre } else { 0 }, lado)).collect()
}

/// O que cabe nas pontas, do mais completo ao mais curto: o cartão inteiro e os medidores, só o cartão
/// inteiro, só a foto, só o relógio. As larguras são as das ilhas, sem as folgas.
fn repartir(jogos: usize, n: usize, largura: i32, altura: i32, cartao: Option<(f32, f32)>, relogio: f32, medidor: f32) -> Reservas {
    let k = altura as f32 / ALTURA;
    // A ilha dos ícones já guarda uma ponta de cada lado.
    let fora = (MARGEM + LONGE - PONTA) * k;
    let direita = |medidores: bool| (relogio + fora + if medidores { (medidor + FOLGA * k) * 2. } else { 0. }).ceil() as i32 + 2;
    let esquerda = |w: f32| if w > 0. { (w + fora).ceil() as i32 + 2 } else { 0 };
    let (inteiro, foto) = cartao.unwrap_or_default();
    [(inteiro, true), (inteiro, false), (foto, false), (0., false)]
        .into_iter()
        .map(|(w, medidores)| Reservas { esquerda: esquerda(w), direita: direita(medidores), cartao: w as i32, inteiro: w > foto, bandeja: 0 })
        .find(|r| posicoes(jogos, n, largura, altura, *r).first().is_none_or(|p| p.1 >= (APERTADO * k) as i32))
        .unwrap_or_default()
}

/// O lado em que a foto do perfil é pedida.
pub fn lado_da_foto(altura: i32) -> i32 {
    (altura as f32 / ALTURA * FOTO).round() as i32
}

/// O lado em que o ícone é pedido: o maior que ele chega a ter.
pub fn lado_do_icone(altura: i32) -> i32 {
    (altura as f32 / ALTURA * ICONE * CRESCE).ceil() as i32
}

/// A mola do foco do controle: chega logo e para, sem balanço.
fn passo_do_foco(m: &Motion) -> Option<Spring> {
    m.follow().map(|s| Spring::new(s.omega * 2., 1.))
}

/// O destaque que escorre: a beirada da frente corre na mola rápida e a de trás na lenta, então
/// ele estica no caminho e se junta ao chegar, como uma gota.
pub struct Gota {
    pub visual: ShapeVisual,
    p: CompositionPropertySet,
    em: Option<Rect>,
    /// O foco do controle e do teclado: anda inteiro (ver `foco`).
    inteira: bool,
}

impl Gota {
    pub fn nova(gfx: &Gfx, area: (f32, f32), raio: f32, fundo: Color, linha: Color, grossa: f32) -> Result<Gota> {
        let c = &gfx.compositor;
        let p = c.CreatePropertySet()?;
        for n in [h!("e"), h!("d"), h!("y"), h!("a")] {
            p.InsertScalar(n, 0.)?;
        }
        let conta = |e: String| -> Result<ExpressionAnimation> {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
            e.SetReferenceParameter(h!("p"), &p)?;
            Ok(e)
        };
        let g = c.CreateRoundedRectangleGeometry()?;
        let m = grossa / 2.;
        g.StartAnimation(h!("Offset"), &conta(format!("Vector2(p.e + {m}, p.y + {m})"))?)?;
        g.StartAnimation(h!("Size"), &conta(format!("Vector2(Max(p.d - p.e - {grossa}, 0), Max(p.a - {grossa}, 0))"))?)?;
        g.SetCornerRadius(Vector2 { X: raio, Y: raio })?;
        let f = c.CreateSpriteShapeWithGeometry(&g)?;
        f.SetFillBrush(&c.CreateColorBrushWithColor(ui_color(fundo))?)?;
        f.SetStrokeThickness(grossa)?;
        // A linha é mais clara em cima, como a borda do vidro.
        let b = c.CreateLinearGradientBrush()?;
        b.SetStartPoint(Vector2 { X: 0., Y: 0. })?;
        b.SetEndPoint(Vector2 { X: 0., Y: 1. })?;
        for (t, q) in [(0., 1.), (1., 0.35)] {
            b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(t, ui_color(linha.alpha(linha.a * q)))?)?;
        }
        f.SetStrokeBrush(&b)?;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(Vector2 { X: area.0, Y: area.1 })?;
        visual.SetOpacity(0.)?;
        visual.Shapes()?.Append(&f)?;
        Ok(Gota { visual, p, em: None, inteira: false })
    }

    /// O destaque do foco, na cor do tema: um toque é UM movimento. As quatro beiradas correm juntas na
    /// mesma mola, que não passa do ponto. Como gota, a de trás chegava bem depois da da frente e ainda
    /// balançava, e um toque só parecia dois.
    pub fn foco(gfx: &Gfx, area: (f32, f32), raio: f32, acento: Color, forca: f32, k: f32) -> Result<Gota> {
        Ok(Gota { inteira: true, ..Gota::nova(gfx, area, raio, acento.alpha(forca), acento, (2. * k).round().max(1.))? })
    }

    pub fn ir(&mut self, r: Rect, m: &Motion) -> Result<()> {
        let antes = self.em.replace(r);
        if antes == Some(r) {
            return Ok(());
        }
        let mola = if self.inteira { passo_do_foco(m) } else { m.follow() }.filter(|_| antes.is_some());
        let direita = antes.is_some_and(|a| r.x > a.x);
        let (frente, tras) = if self.inteira { (mola, mola) } else { (mola.map(|s| Spring::new(s.omega * 1.35, 0.9)), mola.map(|s| Spring::new(s.omega * 0.8, 0.8))) };
        let (e, d) = if direita { (tras, frente) } else { (frente, tras) };
        crate::smooth::vidro::juntos(&self.p, [(h!("e"), r.x, e), (h!("d"), r.right(), d), (h!("y"), r.y, mola), (h!("a"), r.h, mola)])?;
        if antes.is_none() {
            fade(&self.visual, None, 1., m.content_in(), Duration::ZERO)?;
        }
        Ok(())
    }

    pub fn sumir(&mut self, m: &Motion) -> Result<()> {
        if self.em.take().is_some() {
            fade(&self.visual, None, 0., m.popover(), Duration::ZERO)?;
        }
        Ok(())
    }

    fn espremer(&self, quanto: f32, mola: Option<Spring>) -> Result<()> {
        let Some(r) = self.em else { return Ok(()) };
        let r = r.inset(quanto, quanto);
        for (n, v) in [(h!("e"), r.x), (h!("d"), r.right()), (h!("y"), r.y), (h!("a"), r.h)] {
            go(&self.p, n, None, v, mola, Duration::ZERO)?;
        }
        Ok(())
    }
}

/// Um app na barra. O de fora escorrega até o lugar dele e cresce com a lente; o desenho dentro
/// afunda e pula. São dois para um movimento não brigar com o outro.
struct Vivo {
    item: Item,
    lugar: Rect,
    fora: ContainerVisual,
    foto: Layer,
    ponto: Frame,
    selo: Option<Layer>,
}

/// Uma ilha de vidro com um texto pintado dentro.
struct Letreiro {
    vidro: Glass,
    folha: Layer,
}

pub struct Vidro {
    gfx: Rc<Gfx>,
    pub janela: HWND,
    _alvo: DesktopWindowTarget,
    tudo: ContainerVisual,
    lente: Lens,
    /// A lente está indo até o foco do controle, numa mola.
    lente_anda: bool,
    cena: Option<Cena>,
    apps: Option<Glass>,
    jogos: Option<Glass>,
    placa: Option<Gota>,
    gota: Option<Gota>,
    anel: Option<Gota>,
    vivos: Vec<Vivo>,
    cartao: Option<Letreiro>,
    relogio: Option<Letreiro>,
    /// Onde a hora está na faixa, sem as dicas ao lado dela.
    hora: Option<Rect>,
    /// A memória e o processador.
    medidores: Option<[Letreiro; 2]>,
    bandeja: Option<Letreiro>,
    /// Onde está cada ícone dela, na janela.
    miudos: Vec<Rect>,
    /// Os que estão indo embora: de onde tirar, e quando.
    saindo: Vec<(ContainerVisual, Visual, Instant)>,
    sobre: Option<usize>,
    fontes: Fontes,
    fundo: Option<CompositionBrush>,
}

#[derive(Default)]
pub struct Fontes {
    altura: i32,
    pub normal: HFONT,
    pub pequena: HFONT,
    /// O G dos pontos.
    miuda: HFONT,
    /// Os sinais do Windows (a memória, o processador), no anel e soltos.
    pub sinal: HFONT,
    pub sinal_maior: HFONT,
}

impl Fontes {
    pub unsafe fn acertar(&mut self, altura: i32) {
        if self.altura != altura {
            self.soltar();
            let k = altura as f32 / ALTURA;
            (self.altura, self.normal, self.pequena) = (altura, fonte((k * 15.5) as i32), fonte((k * 12.5) as i32));
            (self.sinal, self.sinal_maior) = (fonte_de_sinais((k * 11.) as i32), fonte_de_sinais((k * 16.) as i32));
            self.miuda = fonte((k * 9.5) as i32);
        }
    }
    pub unsafe fn soltar(&mut self) {
        for f in [&mut self.normal, &mut self.pequena, &mut self.miuda, &mut self.sinal, &mut self.sinal_maior] {
            if !f.is_invalid() {
                let _ = DeleteObject(std::mem::take(f));
            }
        }
    }
}

/// A letra da casa, suavizada em cinza: a de subpixel precisa saber o que está atrás.
unsafe fn fonte(altura: i32) -> HFONT {
    crate::text::registrar_fontes();
    CreateFontW(-altura.max(8), 0, 0, 0, 500, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32, 0, w!("Tungsten Sans Medium"))
}

const MEMORIA: &str = "\u{EEA0}";
const PROCESSADOR: &str = "\u{E950}";
/// A seta em volta: o quick resume, como nos menus.
pub const VOLTA: &str = "\u{E72C}";

/// A fonte de sinais do Windows 11 ou, sem ela, a do 10: os dois sinais são os mesmos nas duas.
pub unsafe fn fonte_de_sinais(altura: i32) -> HFONT {
    let criar = |nome: PCWSTR| CreateFontW(-altura.max(6), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32, 0, nome);
    let f = criar(w!("Segoe Fluent Icons"));
    let dc = CreateCompatibleDC(None);
    let antes = SelectObject(dc, f);
    let mut nome = [0u16; 32];
    let n = GetTextFaceW(dc, Some(&mut nome)).max(1) as usize;
    SelectObject(dc, antes);
    let _ = DeleteDC(dc);
    if String::from_utf16_lossy(&nome[..n - 1]) == "Segoe Fluent Icons" {
        return f;
    }
    let _ = DeleteObject(f);
    criar(w!("Segoe MDL2 Assets"))
}

/// A cor de um medidor: a do tema, puxando para o vermelho quando está quase no fim.
fn cor_do_uso(v: f32, acento: Color) -> Color {
    let cheio = rgb(0xff4d45);
    if v > 0.92 {
        cheio
    } else if v > 0.8 {
        acento.mix(cheio, 0.5)
    } else {
        acento
    }
}

fn cento(v: f32) -> String {
    format!("{}%", (v.clamp(0., 1.) * 100.).round() as i32)
}

/// O medidor curto: o anel e o número.
fn medidor_curto(f: &Fontes, k: f32) -> f32 {
    let u = |v: f32| (v * k).round();
    u(10.) + u(24.) + u(8.) + largura(f.normal, "100%") as f32 + 1. + u(10.)
}

/// O que cabe à direita, do mais completo ao mais curto: (a memória inteira, o gráfico do
/// processador). `cabe`: o espaço das duas ilhas, com a folga entre elas já fora.
fn cabem(cabe: f32, memoria: (f32, f32), processador: (f32, f32)) -> Option<(bool, bool)> {
    [(true, true), (false, true), (false, false)].into_iter().find(|(m, p)| (if *m { memoria.0 } else { memoria.1 }) + (if *p { processador.0 } else { processador.1 }) <= cabe)
}

/// A marca do Windows: quatro ladrilhos, do azul claro ao escuro.
fn marca_do_windows(p: &Painter, a: Rect) {
    let lado = a.w * 0.84;
    let a = a.center(lado, lado);
    let (vao, raio) = (lado * 0.075, lado * 0.07);
    let l = (lado - vao) / 2.;
    for (x, y, cor) in [(0., 0., 0x74d7ff), (1., 0., 0x47bdfb), (0., 1., 0x35aef5), (1., 1., 0x1791e8)] {
        p.fill(rect(a.x + x * (l + vao), a.y + y * (l + vao), l, l), raio, rgb(cor));
    }
}

/// O sinal de tela do Windows (`TVMonitor`), já no maior tamanho que ele chega a ter.
fn sinal(qual: &str, lado: i32, cor: Color) -> Option<Rc<Bitmap>> {
    unsafe {
        let f = fonte_de_sinais(lado * 3 / 4);
        let b = escrever(f, qual, lado, lado, cor, true);
        let _ = DeleteObject(f);
        b
    }
}

fn cabecalho(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    }
}

thread_local! {
    /// Para medir e ler imagens, sem criar um a cada vez.
    static LAPIS: HDC = unsafe { CreateCompatibleDC(None) };
    static RASCUNHO: std::cell::RefCell<Option<Rascunho>> = const { std::cell::RefCell::new(None) };
}

/// A folha em que o Windows escreve antes de a letra virar imagem. Criar e soltar uma por texto
/// custava quase tanto quanto escrever. Fica sempre em branco entre um uso e outro.
struct Rascunho {
    dc: HDC,
    antes: HGDIOBJ,
    b: HBITMAP,
    bits: *mut u32,
    w: i32,
    h: i32,
}

impl Rascunho {
    /// Maior que isto (em pontos), a folha é solta logo depois.
    const GUARDA: i64 = 1 << 18;

    unsafe fn novo(w: i32, h: i32) -> Option<Rascunho> {
        let mut bits = std::ptr::null_mut();
        let b = CreateDIBSection(None, &cabecalho(w, h), DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let dc = CreateCompatibleDC(None);
        Some(Rascunho { dc, antes: SelectObject(dc, b), b, bits: bits as *mut u32, w, h })
    }

    unsafe fn escrever(&self, f: HFONT, s: &str, w: i32, h: i32, cor: Color, formato: DRAW_TEXT_FORMAT) -> Rc<Bitmap> {
        let letra = SelectObject(self.dc, f);
        SetBkMode(self.dc, TRANSPARENT);
        SetTextColor(self.dc, COLORREF(0xffffff));
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        DrawTextW(self.dc, &mut s.encode_utf16().collect::<Vec<_>>(), &mut r, formato | DT_NOPREFIX | DT_END_ELLIPSIS);
        let _ = GdiFlush();
        SelectObject(self.dc, letra);
        Bitmap::new(w as u32, h as u32, tingir(std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize), self.w as usize, (w as usize, h as usize), cor))
    }
}

impl Drop for Rascunho {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.antes);
            let _ = DeleteObject(self.b);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Devolve a memória da folha de rascunho.
pub fn soltar_rascunho() {
    let _ = RASCUNHO.try_with(|r| r.take());
}

/// As letras brancas em fundo preto viram a cor pedida, já multiplicada pelo alfa, e a folha volta a
/// ficar em branco. São só 256 respostas: a conta é feita uma vez para cada.
fn tingir(folha: &mut [u32], passo: usize, (w, h): (usize, usize), cor: Color) -> Vec<u8> {
    let canal = |c: f32, a: f32| (c * a * 255.).round() as u8;
    let conta: [[u8; 4]; 256] = std::array::from_fn(|n| {
        let a = n as f32 / 255. * cor.a;
        [canal(cor.b, a), canal(cor.g, a), canal(cor.r, a), canal(1., a)]
    });
    let mut px = vec![0u8; w * h * 4];
    for (para, de) in px.chunks_exact_mut(w * 4).zip(folha.chunks_exact_mut(passo)) {
        for (d, p) in para.chunks_exact_mut(4).zip(de) {
            if *p != 0 {
                d.copy_from_slice(&conta[(*p >> 8 & 0xff) as usize]);
                *p = 0;
            }
        }
    }
    px
}

pub fn largura(f: HFONT, s: &str) -> i32 {
    unsafe {
        let dc = LAPIS.with(|d| *d);
        let antes = SelectObject(dc, f);
        let mut t = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &s.encode_utf16().collect::<Vec<_>>(), &mut t);
        SelectObject(dc, antes);
        t.cx
    }
}

/// O texto numa linha, no meio da altura, com reticências se não couber em `w`.
pub fn escrever(f: HFONT, s: &str, w: i32, h: i32, cor: Color, meio: bool) -> Option<Rc<Bitmap>> {
    escrever_assim(f, s, w, h, cor, DT_VCENTER | DT_SINGLELINE | if meio { DT_CENTER } else { DT_LEFT })
}

/// O texto neste formato do Windows, com reticências no que não couber.
pub fn escrever_assim(f: HFONT, s: &str, w: i32, h: i32, cor: Color, formato: DRAW_TEXT_FORMAT) -> Option<Rc<Bitmap>> {
    if s.is_empty() || w <= 0 || h <= 0 {
        return None;
    }
    RASCUNHO.with(|g| unsafe {
        let mut g = g.borrow_mut();
        let (maior_w, maior_h) = g.as_ref().map_or((w, h), |r| (r.w.max(w), r.h.max(h)));
        if maior_w as i64 * maior_h as i64 > Rascunho::GUARDA {
            return Some(Rascunho::novo(w, h)?.escrever(f, s, w, h, cor, formato));
        }
        if g.as_ref().is_none_or(|r| (r.w, r.h) != (maior_w, maior_h)) {
            *g = Some(Rascunho::novo(maior_w, maior_h)?);
        }
        Some(g.as_ref()?.escrever(f, s, w, h, cor, formato))
    })
}

/// Os pontos de um ícone já lido (ver `barra_icones`).
pub fn do_icone(h: isize) -> Option<Rc<Bitmap>> {
    unsafe {
        let origem = HBITMAP(h as *mut _);
        let mut info = BITMAP::default();
        if h == 0 || GetObjectW(origem, std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut px = vec![0u8; (w * h * 4) as usize];
        let n = GetDIBits(LAPIS.with(|d| *d), origem, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut cabecalho(w, h), DIB_RGB_COLORS);
        multiplicar(&mut px);
        (n == h).then(|| Bitmap::new(w as u32, h as u32, px))
    }
}

/// O Shell dá uns ícones com a cor já multiplicada pelo alfa e outros não; crua, a beirada fica
/// serrilhada e branca. Uma cor acima do alfa só existe na crua.
fn multiplicar(px: &mut [u8]) {
    if px.chunks_exact(4).any(|p| p[0].max(p[1]).max(p[2]) > p[3]) {
        for p in px.chunks_exact_mut(4) {
            let a = p[3] as u32;
            p[..3].iter_mut().for_each(|c| *c = ((*c as u32 * a + 127) / 255) as u8);
        }
    }
}

/// O compositor desta thread. Só existe depois da primeira barra; sem ele, `None` para sempre.
pub fn compositor() -> Option<Rc<Gfx>> {
    thread_local! {
        static GFX: std::cell::OnceCell<Option<Rc<Gfx>>> = const { std::cell::OnceCell::new() };
    }
    GFX.with(|g| {
        g.get_or_init(|| unsafe {
            use windows::Win32::System::WinRT::*;
            // As animações precisam dela enquanto a thread viver, então nunca é solta.
            let fila = DispatcherQueueOptions { dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
            if let Ok(f) = CreateDispatcherQueueController(fila) {
                std::mem::forget(f);
            }
            let gfx = Gfx::new().inspect_err(|e| eprintln!("barra: sem o vidro ({e})")).ok();
            // Nem o compositor: solto com a thread já se desmontando, ele derrubaria a saída.
            std::mem::forget(gfx.clone());
            gfx
        })
        .clone()
    })
}

pub fn movimento() -> Motion {
    Motion { reduced: crate::motion::system_prefers_reduced(), ..Motion::default() }
}

/// Os "efeitos de transparência" do Windows estão desligados?
pub fn sem_transparencia() -> bool {
    use windows::Win32::System::Registry::*;
    let (mut v, mut n) = (1u32, 4u32);
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("EnableTransparency"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n));
    }
    v == 0
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

impl Vidro {
    /// `dona`: a janela que ouve o mouse. A do vidro é dela, e anda sempre junto na pilha.
    pub fn novo(dona: HWND) -> Option<Vidro> {
        let gfx = compositor()?;
        unsafe { Self::montar(gfx, dona) }.inspect_err(|e| eprintln!("barra: o vidro não montou ({e})")).ok()
    }

    unsafe fn montar(gfx: Rc<Gfx>, dona: HWND) -> Result<Vidro> {
        let instancia = GetModuleHandleW(None)?;
        let nome = w!("matrix-vidro-da-barra");
        // A segunda vez falha, e não faz falta.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: nome, ..Default::default() });
        let estilo = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let janela = CreateWindowExW(estilo, nome, w!("Vidro da barra do Matrix"), WS_POPUP, 0, 0, 1, 1, dona, None, instancia, None)?;
        let feito = (|| -> Result<Vidro> {
            SetLayeredWindowAttributes(janela, COLORREF(0), 255, LWA_ALPHA)?;
            let sim = BOOL(1);
            for a in [DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_EXCLUDED_FROM_PEEK] {
                let _ = DwmSetWindowAttribute(janela, a, &sim as *const _ as *const _, 4);
            }
            let c = &gfx.compositor;
            let alvo = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(janela, false)?;
            let (raiz, tudo) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
            raiz.Children()?.InsertAtTop(&tudo)?;
            alvo.SetRoot(&raiz)?;
            Ok(Vidro {
                lente: Lens::new(&gfx)?,
                gfx: gfx.clone(),
                janela,
                _alvo: alvo,
                tudo,
                lente_anda: false,
                cena: None,
                apps: None,
                jogos: None,
                placa: None,
                gota: None,
                anel: None,
                vivos: Vec::new(),
                cartao: None,
                relogio: None,
                hora: None,
                medidores: None,
                bandeja: None,
                miudos: Vec::new(),
                saindo: Vec::new(),
                sobre: None,
                fontes: Fontes::default(),
                fundo: None,
            })
        })();
        if feito.is_err() {
            let _ = DestroyWindow(janela);
        }
        feito
    }

    /// Um fundo pronto no lugar do que está atrás da janela: a foto de teste.
    #[cfg(any(test, feature = "bancada"))]
    #[allow(dead_code)]
    pub fn com_fundo(&mut self, b: CompositionBrush) {
        self.fundo = Some(b);
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn raiz(&self) -> Visual {
        self._alvo.Root().unwrap()
    }

    /// Põe a janela sobre a faixa. `aparecer`: ela estava escondida, e sobe da borda.
    pub fn lugar(&self, faixa: RECT, aparecer: bool) {
        let k = (faixa.bottom - faixa.top) as f32 / ALTURA;
        let sobra = (SOBRA * k).round() as i32;
        if aparecer {
            let m = movimento();
            let mola = m.emerge(0.35);
            let _ = go(&self.tudo, h!("Offset.Y"), mola.map(|_| ALTURA * k), 0., mola, Duration::ZERO);
            let _ = fade(&self.tudo, mola.map(|_| 0.), 1., m.content_in(), Duration::ZERO);
        }
        unsafe {
            let _ = SetWindowPos(self.janela, None, faixa.left, faixa.top - sobra, faixa.right - faixa.left, faixa.bottom - faixa.top + sobra, SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    pub fn esconder(&mut self) {
        self.cursor(None, None);
        unsafe {
            let _ = ShowWindow(self.janela, SW_HIDE);
        }
    }

    /// O que as pontas guardam com estes ícones. A hora conta pela mais larga: a barra não anda com o minuto.
    pub fn reservas(&mut self, jogos: usize, n: usize, tela: i32, altura: i32, cartao: Option<&Cartao>, miudos: usize) -> Reservas {
        unsafe { self.fontes.acertar(altura) };
        let (f, k) = (&self.fontes, altura as f32 / ALTURA);
        let digito = (0..10).map(|d| largura(f.normal, &d.to_string())).max().unwrap_or(0);
        let hora = (digito * 4 + largura(f.normal, ":")) as f32 + 1. + (18. * k).round() * 2.;
        let ilha = if miudos == 0 { 0. } else { ((MIUDO * miudos as f32 + BEIRADA * 2.) * k).round() };
        let medir = |mais: f32| repartir(jogos, n, tela, altura, cartao.map(|c| medir_cartao(f, k, c)), hora + mais, medidor_curto(f, k));
        if ilha > 0. {
            let r = medir(ilha + (FOLGA * k).round());
            if r != Reservas::default() {
                return Reservas { bandeja: ilha as i32, ..r };
            }
        }
        medir(0.)
    }

    /// Leva a barra para esta cena, mexendo só no que mudou.
    pub fn mostrar(&mut self, cena: Cena) {
        self.recolher();
        if self.gfx.recover() {
            self.cena = None;
        }
        if self.cena.as_ref() == Some(&cena) {
            return;
        }
        if let Err(e) = self.refazer(&cena) {
            eprintln!("barra: o vidro não se refez ({e})");
        }
        self.cena = Some(cena);
    }

    /// Tira do vidro o que já acabou de sumir.
    fn recolher(&mut self) {
        let agora = Instant::now();
        self.saindo.retain(|(casa, v, quando)| {
            let fica = agora < *quando;
            if !fica {
                let _ = casa.Children().and_then(|c| c.Remove(v));
            }
            fica
        });
    }

    fn refazer(&mut self, cena: &Cena) -> Result<()> {
        let k = cena.altura as f32 / ALTURA;
        let area = (cena.largura as f32, cena.altura as f32 + (SOBRA * k).round());
        let m = movimento();
        let base = |c: &Cena| (c.largura, c.altura, c.cores, c.fechado);
        let do_zero = self.apps.is_none() || self.cena.as_ref().is_none_or(|a| base(a) != base(cena));
        if do_zero {
            self.do_zero(cena, area, k)?;
        }
        let antes = self.cena.take().filter(|_| !do_zero);
        let mudou = |f: &dyn Fn(&Cena) -> bool| antes.as_ref().is_none_or(f);
        let lugares = |c: &Cena| (c.jogos(), c.itens.len(), c.reservas);
        let andaram = mudou(&|a| lugares(a) != lugares(cena));
        if andaram || mudou(&|a| a.cartao != cena.cartao) {
            self.dizer_cartao(cena, k, &m, do_zero)?;
        }
        if andaram || mudou(&|a| a.itens != cena.itens) {
            self.itens(cena, k, &m, do_zero)?;
        }
        if andaram || mudou(&|a| a.hora != cena.hora || a.dicas != cena.dicas || a.novas != cena.novas) {
            self.dizer_hora(cena, k, &m, do_zero)?;
        }
        // A ilha dela encosta na do relógio, que cresce com os botões do controle.
        if andaram || mudou(&|a| a.bandeja != cena.bandeja || a.hora != cena.hora || a.dicas != cena.dicas) {
            self.dizer_bandeja(cena, k, &m, do_zero)?;
        }
        if andaram || mudou(&|a| a.hora != cena.hora || a.dicas != cena.dicas || a.uso != cena.uso) {
            self.dizer_uso(cena, k, &m, do_zero)?;
        }
        if andaram || mudou(&|a| a.itens != cena.itens || a.foco != cena.foco) {
            self.focar(cena.foco, &m)?;
        }
        Ok(())
    }

    /// A tela, a escala ou o tema mudou: tudo de novo, no lugar.
    fn do_zero(&mut self, cena: &Cena, area: (f32, f32), k: f32) -> Result<()> {
        let c = self.gfx.compositor.clone();
        self.tudo.Children()?.RemoveAll()?;
        self.saindo.clear();
        self.vivos.clear();
        unsafe { self.fontes.acertar(cena.altura) };
        self.tudo.SetSize(Vector2 { X: area.0, Y: area.1 })?;
        let fundo = match &self.fundo {
            _ if cena.fechado => Backdrop::Solid,
            Some(b) => Backdrop::Wallpaper(b.clone()),
            None => Backdrop::Live,
        };
        let estilo = GlassStyle::new(&self.gfx, fundo, k, 0.62)?;
        let ilha = |ancora: f32| -> Result<Glass> {
            let g = Glass::new(&self.gfx, area)?;
            g.style(&estilo, &cena.cores.vidro)?;
            g.set_anchor(ancora, 0.5)?;
            self.tudo.Children()?.InsertAtTop(&g.root)?;
            // O brilho de cima do vidro, que some antes do meio.
            let lustre = c.CreateSpriteVisual()?;
            lustre.StartAnimation(h!("Offset"), &g.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            lustre.StartAnimation(h!("Size"), &g.expr(h!("Vector2(g.w, g.h * 0.55)"))?)?;
            let b = c.CreateLinearGradientBrush()?;
            b.SetStartPoint(Vector2 { X: 0., Y: 0. })?;
            b.SetEndPoint(Vector2 { X: 0., Y: 1. })?;
            for (t, a) in [(0., 0.19), (0.45, 0.06), (1., 0.)] {
                b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(t, ui_color(Color::WHITE.alpha(a)))?)?;
            }
            lustre.SetBrush(&b)?;
            g.content.Children()?.InsertAtTop(&lustre)?;
            self.luz_do_cursor(&g, area, k)?;
            Ok(g)
        };
        let (cartao, relogio, bandeja, memoria, processador, jogos, apps) = (ilha(0.)?, ilha(1.)?, ilha(1.)?, ilha(1.)?, ilha(1.)?, ilha(0.5)?, ilha(0.5)?);
        self.jogos = Some(jogos);
        let letreiro = |vidro: Glass| -> Result<Letreiro> {
            let folha = self.gfx.layer()?;
            vidro.content.Children()?.InsertAtTop(&folha.visual)?;
            Ok(Letreiro { vidro, folha })
        };
        (self.cartao, self.relogio) = (Some(letreiro(cartao)?), Some(letreiro(relogio)?));
        self.medidores = Some([letreiro(memoria)?, letreiro(processador)?]);
        self.bandeja = Some(letreiro(bandeja)?);
        self.miudos.clear();
        let branco = Color::WHITE;
        let raio = 14. * k;
        let placa = Gota::nova(&self.gfx, area, raio, branco.alpha(0.13), branco.alpha(0.16), 1.)?;
        let gota = Gota::nova(&self.gfx, area, raio, branco.alpha(0.12), branco.alpha(0.34), 1.)?;
        let a = cena.cores.acento;
        let anel = Gota::foco(&self.gfx, area, raio, a, 0.26, k)?;
        // Acima do vidro e debaixo dos ícones: elas passam de uma ilha para a outra.
        for g in [&anel, &gota, &placa] {
            apps.above.Children()?.InsertAtBottom(&g.visual)?;
        }
        self.apps = Some(apps);
        (self.placa, self.gota, self.anel) = (Some(placa), Some(gota), Some(anel));
        Ok(())
    }

    /// A luz que anda com o cursor: um clarão dentro do vidro e a borda acesa perto dele.
    fn luz_do_cursor(&self, g: &Glass, area: (f32, f32), k: f32) -> Result<()> {
        let c = &self.gfx.compositor;
        let conta = |e: String| -> Result<ExpressionAnimation> {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
            e.SetReferenceParameter(h!("l"), &self.lente.props)?;
            Ok(e)
        };
        let (d, meio) = (190. * k, area.1 - ALTURA * k / 2.);
        let clarao = c.CreateSpriteVisual()?;
        clarao.SetSize(Vector2 { X: d, Y: d })?;
        clarao.SetBrush(&light(c, Color::WHITE.alpha(0.17))?)?;
        clarao.StartAnimation(h!("Offset"), &conta(format!("Vector3(l.x - {}, {}, 0)", d / 2., meio - d / 2. - 10. * k))?)?;
        clarao.StartAnimation(h!("Opacity"), &conta("l.k".into())?)?;
        g.content.Children()?.InsertAtTop(&clarao)?;

        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &g.expr(h!("Vector2(g.px - g.w * g.ax + 0.75, g.py - g.h * g.ay + 0.75)"))?)?;
        geo.StartAnimation(h!("Size"), &g.expr(h!("Vector2(Max(g.w - 1.5, 0), Max(g.h - 1.5, 0))"))?)?;
        geo.StartAnimation(h!("CornerRadius"), &g.expr(h!("Vector2(Min(g.r, g.h / 2) - 0.75, Min(g.r, g.h / 2) - 0.75)"))?)?;
        let f = c.CreateSpriteShapeWithGeometry(&geo)?;
        f.SetStrokeThickness(1.5)?;
        let b = light(c, Color::WHITE.alpha(0.95))?;
        b.SetMappingMode(CompositionMappingMode::Absolute)?;
        b.SetEllipseRadius(Vector2 { X: 105. * k, Y: 62. * k })?;
        b.StartAnimation(h!("EllipseCenter"), &conta(format!("Vector2(l.x, {meio})"))?)?;
        f.SetStrokeBrush(&b)?;
        let borda = c.CreateShapeVisual()?;
        borda.SetSize(Vector2 { X: area.0, Y: area.1 })?;
        borda.Shapes()?.Append(&f)?;
        borda.StartAnimation(h!("Opacity"), &conta("l.k".into())?)?;
        g.above.Children()?.InsertAtBottom(&borda)
    }

    fn itens(&mut self, cena: &Cena, k: f32, m: &Motion, primeira: bool) -> Result<()> {
        let mut velhos = std::mem::take(&mut self.vivos);
        let pos = cena.posicoes();
        let (Some(apps), Some(ilha_dos_jogos)) = (&self.apps, &self.jogos) else { return Ok(()) };
        let (dos_jogos, dos_apps) = pos.split_at(cena.jogos().min(pos.len()));
        let (Some(a), Some(z)) = (dos_apps.first(), dos_apps.last()) else {
            ilha_dos_jogos.hide()?;
            apps.hide()?;
            return velhos.into_iter().try_for_each(|v| self.despedir(v, m));
        };
        let (sobra, ponta) = ((SOBRA * k).round(), (PONTA * k).round());
        let em_volta = |a: &(i32, i32), z: &(i32, i32)| rect(a.0 as f32 - ponta, sobra + (5. * k).round(), (z.0 + z.1 - a.0) as f32 + ponta * 2., (50. * k).round());
        let ilha = em_volta(a, z);
        match (dos_jogos.first(), dos_jogos.last()) {
            (Some(a), Some(z)) => {
                let r = em_volta(a, z);
                let mola = m.panel().filter(|_| !primeira && ilha_dos_jogos.visible());
                ilha_dos_jogos.show()?;
                ilha_dos_jogos.move_to(Shape { rect: r, radius: r.h / 2. }, mola)?;
            }
            _ => ilha_dos_jogos.hide()?,
        }
        if !apps.visible() {
            apps.show()?;
        }
        apps.move_to(Shape { rect: ilha, radius: ilha.h / 2. }, m.panel().filter(|_| !primeira))?;

        let casa = apps.above.Children()?;
        let mut novos = Vec::with_capacity(cena.itens.len());
        for (item, (x, lado)) in cena.itens.iter().zip(&pos) {
            let lugar = rect(*x as f32, ilha.y, *lado as f32, ilha.h);
            let i = (ICONE * k).min(*lado as f32 * 0.8).round();
            let foto = rect((lugar.cx() - i / 2.).round(), (lugar.cy() - i / 2. - 2. * k).round(), i, i);
            let achado = velhos.iter().position(|v| v.item.chave == item.chave);
            let nasceu = achado.is_none();
            let mut v = match achado {
                Some(p) => velhos.swap_remove(p),
                None => {
                    let fora = self.gfx.compositor.CreateContainerVisual()?;
                    let folha = self.gfx.layer()?;
                    fora.Children()?.InsertAtTop(&folha.visual)?;
                    casa.InsertAtTop(&fora)?;
                    let ponto = Frame::new(&self.gfx, (cena.largura as f32, sobra + cena.altura as f32), 0., cena.cores.fraco)?;
                    casa.InsertAtTop(&ponto.visual)?;
                    Vivo { item: item.clone(), lugar, fora, foto: folha, ponto, selo: None }
                }
            };
            if nasceu || v.item.icone != item.icone || v.foto.stale() || v.fora.Size()?.X != i {
                let img = do_icone(item.icone);
                let letra = if item.telas || item.arquivos || item.tarefas || item.rapido {
                    // Uma tela, uma pasta, um pulso ou os ajustes.
                    sinal(if item.telas { "\u{E7F4}" } else if item.arquivos { "\u{E8B7}" } else if item.rapido { "\u{E9E9}" } else { "\u{E9D9}" }, (i * CRESCE).ceil() as i32, cena.cores.texto)
                } else if img.is_none() && !item.iniciar { escrever(self.fontes.normal, &item.inicial, i as i32, i as i32, cena.cores.texto, true) } else { None };
                // Mais pontos do que se vê parado: ele cresce debaixo do cursor.
                v.foto.paint(i, i, if img.is_some() || item.iniciar || item.telas || item.arquivos || item.tarefas || item.rapido { CRESCE } else { 1. }, |p: &mut Painter| match &img {
                    Some(b) => p.image_fit(b, p.area(), 1.),
                    None if item.iniciar => marca_do_windows(p, p.area()),
                    None if item.telas || item.arquivos || item.tarefas || item.rapido => letra.iter().for_each(|l| p.image_fit(l, p.area(), 1.)),
                    None => {
                        p.fill(p.area(), i / 4., Color::WHITE.alpha(0.16));
                        if let Some(l) = &letra {
                            p.image_at(l, 0., 0.);
                        }
                    }
                })?;
                v.foto.stretch()?;
                v.foto.visual.SetSize(Vector2 { X: i, Y: i })?;
                v.fora.SetSize(Vector2 { X: i, Y: i })?;
                // Ele cresce e pula a partir do chão.
                for o in [v.fora.cast::<Visual>()?, v.foto.visual.cast()?] {
                    o.SetCenterPoint(Vector3 { X: i / 2., Y: i, Z: 0. })?;
                }
            }
            glide(&v.fora, foto.x, foto.y, m.follow().filter(|_| !nasceu))?;
            let pulo: Visual = v.foto.visual.cast()?;
            if nasceu {
                if !m.reduced {
                    self.lente.attach(&v.fora.cast()?, ALCANCE * k, CRESCE)?;
                }
                if !primeira {
                    fade(&v.fora, Some(0.), 1., m.content_in(), Duration::ZERO)?;
                    scale(&pulo, Some(0.35), 1., m.bounce(), Duration::ZERO)?;
                }
            } else if !m.reduced {
                let abriu = item.janelas > 0 && v.item.janelas == 0;
                if abriu || item.chama && !v.item.chama {
                    hop(&pulo, ABRIU * k, m.hop())?;
                } else if item.janelas == 0 && v.item.janelas > 0 {
                    dip(&pulo, 7. * k, m.bounce())?;
                }
            }

            /* ---- o traço de aberto ---- */
            let vale = |i: &Item| i.na_frente || i.chama;
            if item.janelas == 0 {
                v.ponto.hide(m.popover())?;
            } else {
                let w = if vale(item) { 17. } else if item.janelas > 1 { 10. } else { 5. };
                let (w, h) = ((w * k).round(), (3.6 * k).round().max(2.));
                if nasceu || vale(item) != vale(&v.item) {
                    v.ponto.color(&self.gfx, if vale(item) { cena.cores.acento } else { cena.cores.fraco })?;
                }
                let r = rect((lugar.cx() - w / 2.).round(), ilha.bottom() - (8. * k).round(), w, h);
                v.ponto.go(r, h / 2., m.follow().filter(|_| !primeira), m.content_in())?;
            }

            /* ---- em que tela ela está, ou se o jogo está no quick resume ---- */
            let selo = |i: &Item| (i.tela, i.guardado);
            if selo(item) != selo(&v.item) || (nasceu && selo(item) != (0, false)) {
                if let Some(s) = v.selo.take() {
                    v.fora.Children()?.Remove(&s.visual)?;
                }
                if item.tela > 0 || item.guardado {
                    let d = (17. * k).round();
                    let s = self.gfx.layer()?;
                    // O do quick resume é a seta que volta, na cor do tema.
                    let (n, fundo) = if item.guardado {
                        (escrever(self.fontes.sinal, VOLTA, d as i32, d as i32, rgb(0x1a1208), true), cena.cores.acento)
                    } else {
                        (escrever(self.fontes.pequena, &item.tela.to_string(), d as i32, d as i32, cena.cores.texto, true), cena.cores.vidro.solid)
                    };
                    s.paint(d, d, 1., |p| {
                        p.fill(p.area(), d / 2., fundo);
                        p.stroke(p.area(), d / 2., 1., Color::WHITE.alpha(0.3));
                        if let Some(n) = &n {
                            p.image_at(n, 0., 0.);
                        }
                    })?;
                    s.visual.SetOffset(Vector3 { X: i - d * 0.62, Y: -d * 0.3, Z: 0. })?;
                    v.fora.Children()?.InsertAtTop(&s.visual)?;
                    v.selo = Some(s);
                }
            }
            v.lugar = lugar;
            v.item = item.clone();
            novos.push(v);
        }
        velhos.into_iter().try_for_each(|v| self.despedir(v, m))?;
        self.vivos = novos;
        self.sobre = self.sobre.filter(|s| self.destaque(*s).is_some());

        if let Some(p) = &mut self.placa {
            match self.vivos.iter().find(|v| v.item.na_frente) {
                Some(v) => p.ir(quadro(v.lugar, k), m)?,
                None => p.sumir(m)?,
            }
        }
        let sobre = self.sobre.and_then(|s| self.destaque(s));
        if let Some(g) = &mut self.gota {
            match sobre {
                Some(r) => g.ir(r, m)?,
                None => g.sumir(m)?,
            }
        }
        Ok(())
    }

    /// O destaque de quem está aí: um ícone ou o cartão.
    fn destaque(&self, i: usize) -> Option<Rect> {
        let k = self.k();
        if (PRIMEIRO..RELOGIO).contains(&i) {
            return self.miudos.get(i - PRIMEIRO).map(|r| r.inset((1.5 * k).round(), (4. * k).round()));
        }
        if i == RELOGIO {
            return self.relogio_em().map(|r| r.inset((3. * k).round(), (3. * k).round()));
        }
        if i != CARTAO {
            return self.vivos.get(i).map(|v| quadro(v.lugar, k));
        }
        let v = &self.cartao.as_ref()?.vidro;
        v.visible().then(|| v.target().rect.inset((3. * k).round(), (3. * k).round()))
    }

    /// O app saiu da barra: encolhe, apaga e só depois é tirado.
    fn despedir(&mut self, v: Vivo, m: &Motion) -> Result<()> {
        let Some(apps) = &self.apps else { return Ok(()) };
        let t = m.popover();
        scale(&v.foto.visual, None, 0.4, m.retreat(), Duration::ZERO)?;
        fade(&v.fora, None, 0., t, Duration::ZERO)?;
        v.ponto.hide(t)?;
        for o in [v.fora.cast()?, v.ponto.visual.cast()?] {
            self.saindo.push((apps.above.clone(), o, Instant::now() + t));
        }
        Ok(())
    }

    /// As medidas de uma ilha de texto: (onde acaba a dos apps, y, altura).
    fn vaga(cena: &Cena, k: f32) -> (f32, f32, f32) {
        let u = |v: f32| (v * k).round();
        let pos = cena.posicoes();
        let meio = cena.largura as f32 / 2.;
        let alto = u(42.);
        (
            pos.last().map_or(meio, |p| (p.0 + p.1) as f32) + u(PONTA),
            u(SOBRA) + ((cena.altura as f32 - alto) / 2.).round(),
            alto,
        )
    }

    /// O cartão do perfil, na ponta esquerda.
    fn dizer_cartao(&mut self, cena: &Cena, k: f32, m: &Motion, primeira: bool) -> Result<()> {
        let u = |v: f32| (v * k).round();
        let (_, y, alto) = Self::vaga(cena, k);
        let Some(l) = &self.cartao else { return Ok(()) };
        let (Some(c), w) = (cena.cartao.as_ref().filter(|_| cena.reservas.cartao > 0), cena.reservas.cartao as f32) else { return l.vidro.hide() };
        let f = &self.fontes;
        let foto = rect(u(BEIRA), ((alto - u(FOTO)) / 2.).round(), u(FOTO), u(FOTO));
        let img = do_icone(c.foto);
        let texto = cena.cores.texto;
        l.folha.paint(w, alto, 1., |p| {
            let por = |fonte: HFONT, s: &str, a: Rect, cor: Color, meio: bool| {
                if let Some(t) = escrever(fonte, s, a.w as i32, a.h as i32, cor, meio) {
                    p.image_at(&t, a.x, a.y);
                }
            };
            match &img {
                Some(b) => p.image_fit(b, foto, 1.),
                None => {
                    p.fill(foto, foto.w / 2., Color::WHITE.alpha(0.16));
                    por(f.normal, &c.nome.chars().take(1).collect::<String>().to_uppercase(), foto, texto, true);
                }
            }
            p.stroke(foto, foto.w / 2., k.max(1.), Color::WHITE.alpha(0.3));
            if !cena.reservas.inteiro {
                return;
            }
            let x = foto.right() + u(9.);
            let cabe = w - x - u(14.);
            if c.pontos.is_empty() {
                return por(f.normal, &c.nome, rect(x, 0., cabe, alto), texto, false);
            }
            por(f.normal, &c.nome, rect(x, u(3.), cabe, u(20.)), texto, false);
            let g = rect(x, u(23.5), u(13.), u(13.));
            p.fill(g, g.w / 2., cena.cores.acento);
            por(f.miuda, "G", g, rgb(0x1a1208), true);
            por(f.pequena, &c.pontos, rect(g.right() + u(5.), u(22.), cabe - g.w - u(5.), u(16.)), texto.alpha(0.82), false);
        })?;
        let x = u(MARGEM);
        l.folha.visual.SetOffset(Vector3 { X: x, Y: y, Z: 0. })?;
        let mola = m.panel().filter(|_| !primeira && l.vidro.visible());
        l.vidro.show()?;
        l.vidro.move_to(Shape { rect: rect(x, y, w, alto), radius: alto / 2. }, mola)
    }

    /// Os botões (com o controle na barra) e o relógio, à direita.
    fn dizer_hora(&mut self, cena: &Cena, k: f32, m: &Motion, primeira: bool) -> Result<()> {
        let u = |v: f32| (v * k).round();
        let (fim, y, alto) = Self::vaga(cena, k);
        let (margem, dentro, bola, perto, longe) = (u(MARGEM), u(18.), u(23.), u(7.), u(16.));
        let Some(l) = &self.relogio else { return Ok(()) };
        let tela = cena.largura as f32;
        let hora = largura(self.fontes.normal, &cena.hora) as f32 + 1.;
        let bandeja = if cena.reservas.bandeja > 0 { cena.reservas.bandeja as f32 + u(FOLGA) } else { 0. };
        let cabe = tela - margem - u(LONGE) - fim - dentro * 2. - bandeja;
        self.hora = (hora <= cabe).then(|| rect(tela - margem - hora - dentro * 2., y, hora + dentro * 2., alto));
        if hora > cabe {
            return l.vidro.hide();
        }
        let mut dicas: Vec<(&Dica, f32)> = Vec::new();
        let mut w = hora;
        for d in &cena.dicas {
            let r = largura(self.fontes.pequena, d.rotulo) as f32 + 1.;
            let mais = bola + perto + r + longe;
            if w + mais > cabe {
                break;
            }
            w += mais;
            dicas.push((d, r));
        }
        let texto = escrever(self.fontes.normal, &cena.hora, hora as i32, alto as i32, if cena.novas { cena.cores.acento } else { cena.cores.texto }, false);
        l.folha.paint(w, alto, 1., |p| {
            let mut x = w - hora;
            if let Some(t) = &texto {
                p.image_at(t, x, 0.);
            }
            for (d, r) in &dicas {
                x -= longe + r;
                if let Some(t) = escrever(self.fontes.pequena, d.rotulo, *r as i32, alto as i32, cena.cores.texto.alpha(0.82), false) {
                    p.image_at(&t, x, 0.);
                }
                x -= perto + bola;
                let b = rect(x, ((alto - bola) / 2.).round(), bola, bola);
                if d.anel {
                    p.stroke(b, bola / 2., (1.5 * k).max(1.), d.cor);
                } else {
                    p.fill(b, bola / 2., d.cor);
                }
                if let Some(t) = escrever(self.fontes.pequena, d.botao, bola as i32, bola as i32, if d.anel { d.cor } else { Color::WHITE }, true) {
                    p.image_at(&t, b.x, b.y);
                }
            }
        })?;
        l.folha.visual.SetOffset(Vector3 { X: tela - margem - dentro - w, Y: y, Z: 0. })?;
        let mola = m.panel().filter(|_| !primeira && l.vidro.visible());
        l.vidro.show()?;
        l.vidro.move_to(Shape { rect: rect(tela - margem - w - dentro * 2., y, w + dentro * 2., alto), radius: alto / 2. }, mola)
    }

    /// Os ícones de perto do relógio, à esquerda dele.
    fn dizer_bandeja(&mut self, cena: &Cena, k: f32, m: &Motion, primeira: bool) -> Result<()> {
        let u = |v: f32| (v * k).round();
        let (_, y, alto) = Self::vaga(cena, k);
        self.miudos.clear();
        let (Some(l), Some(hora)) = (&self.bandeja, &self.relogio) else { return Ok(()) };
        let w = cena.reservas.bandeja as f32;
        if w <= 0. || cena.bandeja.is_empty() {
            return l.vidro.hide();
        }
        let fim = if hora.vidro.visible() { hora.vidro.target().rect.x - u(FOLGA) } else { cena.largura as f32 - u(MARGEM) };
        let (x, cada) = (fim - w, (w - u(BEIRADA) * 2.) / cena.bandeja.len() as f32);
        let lado = u(DESENHO);
        let mais = escrever(self.fontes.sinal_maior, "\u{E712}", cada as i32, alto as i32, cena.cores.texto, true);
        l.folha.paint(w, alto, 1., |p| {
            for (i, v) in cena.bandeja.iter().enumerate() {
                let a = rect(u(BEIRADA) + cada * i as f32, 0., cada, alto);
                match &v.imagem {
                    Some(g) => p.points_fit((g.w, g.h, &g.bgra), rect((a.cx() - lado / 2.).round(), ((alto - lado) / 2.).round(), lado, lado), 1.),
                    None => mais.iter().for_each(|b| p.image_at(b, a.x.round(), 0.)),
                }
            }
        })?;
        self.miudos = (0..cena.bandeja.len()).map(|i| rect(x + u(BEIRADA) + cada * i as f32, y, cada, alto)).collect();
        l.folha.visual.SetOffset(Vector3 { X: x, Y: y, Z: 0. })?;
        let mola = m.panel().filter(|_| !primeira && l.vidro.visible());
        l.vidro.show()?;
        l.vidro.move_to(Shape { rect: rect(x, y, w, alto), radius: alto / 2. }, mola)
    }

    /// O ícone de perto do relógio neste `x` da faixa.
    pub fn miudo_em(&self, x: i32) -> Option<usize> {
        self.miudos.iter().position(|r| x as f32 >= r.x && (x as f32) < r.right())
    }

    /// Onde ele está, a partir do canto da faixa.
    pub fn lugar_do_miudo(&self, i: usize) -> Option<RECT> {
        let sobra = (SOBRA * self.k()).round();
        self.miudos.get(i).map(|r| RECT { left: r.x as i32, top: (r.y - sobra) as i32, right: r.right() as i32, bottom: (r.bottom() - sobra) as i32 })
    }

    /// A memória e o processador, à esquerda do relógio. Com os botões do controle à vista o
    /// lugar é deles, e com muitos apps os medidores encurtam antes de sair.
    fn dizer_uso(&mut self, cena: &Cena, k: f32, m: &Motion, primeira: bool) -> Result<()> {
        let u = |v: f32| (v * k).round();
        let (fim, y, alto) = Self::vaga(cena, k);
        let Some([memoria, processador]) = &self.medidores else { return Ok(()) };
        let f = &self.fontes;
        let (ponta, anel, perto, folga, grafico, sinal) = (u(10.), u(24.), u(8.), u(FOLGA), u(52.), u(16.));
        let numero = largura(f.normal, "100%") as f32 + 1.;
        let tela = cena.largura as f32;
        // Onde a ilha do relógio começa.
        let direita = tela - u(MARGEM) - u(18.) * 2. - (largura(f.normal, &cena.hora) as f32 + 1.) - folga - if cena.reservas.bandeja > 0 { cena.reservas.bandeja as f32 + folga } else { 0. };
        let uso = cena.uso.as_ref().filter(|_| cena.dicas.is_empty());
        let curto = medidor_curto(f, k);
        let em_uso = uso.map_or(0., |u| largura(f.pequena, &u.total).max(largura(f.pequena, &u.usada)) as f32 + 1.);
        let (inteira, com_grafico) = (curto + perto + em_uso + u(4.), u(14.) * 2. + sinal + perto * 2. + numero + grafico);
        let escolha = cabem(direita - folga - fim - u(LONGE), (inteira, curto), (com_grafico, curto));
        let (Some(uso), Some((toda, grafica))) = (uso, escolha) else {
            memoria.vidro.hide()?;
            return processador.vidro.hide();
        };
        let (texto, fraco) = (cena.cores.texto, cena.cores.texto.alpha(0.62));
        let medidor = |p: &Painter, v: f32, qual: &str| {
            p.ring((ponta + anel / 2., alto / 2.), 11. * k, 2.4 * k, v, cor_do_uso(v, cena.cores.acento), Color::WHITE.alpha(0.16));
            if let Some(s) = escrever(f.sinal, qual, anel as i32, alto as i32, fraco, true) {
                p.image_at(&s, ponta, 0.);
            }
        };
        let por = |p: &Painter, fonte: HFONT, s: &str, x: f32, w: f32, cor: Color| {
            if let Some(t) = escrever(fonte, s, w as i32, alto as i32, cor, false) {
                p.image_at(&t, x, 0.);
            }
        };
        let agora = uso.processador.last().copied().unwrap_or(0.);
        let (w_mem, w_cpu) = (if toda { inteira } else { curto }, if grafica { com_grafico } else { curto });
        memoria.folha.paint(w_mem, alto, 1., |p| {
            medidor(p, uso.memoria, MEMORIA);
            let x = ponta + anel + perto;
            por(p, f.normal, &cento(uso.memoria), x, numero, texto);
            if toda {
                por(p, f.pequena, &uso.usada, x + numero + perto, em_uso, fraco);
            }
        })?;
        processador.folha.paint(w_cpu, alto, 1., |p| {
            if !grafica {
                medidor(p, agora, PROCESSADOR);
                return por(p, f.normal, &cento(agora), ponta + anel + perto, numero, texto);
            }
            let x = u(14.);
            por(p, f.sinal_maior, PROCESSADOR, x, sinal, fraco);
            por(p, f.normal, &cento(agora), x + sinal + perto, numero, texto);
            p.chart(rect(x + sinal + perto * 2. + numero, u(11.), grafico, alto - u(22.)), &uso.processador, 1.6 * k, cor_do_uso(agora, cena.cores.acento));
        })?;
        for (l, w, x) in [(processador, w_cpu, direita - w_cpu), (memoria, w_mem, direita - w_cpu - folga - w_mem)] {
            l.folha.visual.SetOffset(Vector3 { X: x, Y: y, Z: 0. })?;
            let mola = m.panel().filter(|_| !primeira && l.vidro.visible());
            l.vidro.show()?;
            l.vidro.move_to(Shape { rect: rect(x, y, w, alto), radius: alto / 2. }, mola)?;
        }
        Ok(())
    }

    /// O foco do controle: o anel vai até o app, e a lente junto, como se o cursor estivesse ali.
    fn focar(&mut self, foco: Option<usize>, m: &Motion) -> Result<()> {
        let lugar = foco.and_then(|f| self.destaque(f));
        let Some(anel) = &mut self.anel else { return Ok(()) };
        match lugar {
            Some(r) => {
                let chegou = anel.em.is_none();
                anel.ir(r, m)?;
                if self.sobre.is_none() {
                    // Chegando agora, a lente já nasce no lugar; depois ela corre junto do anel.
                    go(&self.lente.props, h!("x"), None, r.cx(), passo_do_foco(m).filter(|_| !chegou), Duration::ZERO)?;
                    self.lente_anda = true;
                    self.lente.strength(1., m.popover())?;
                }
            }
            None => {
                if anel.em.is_some() && self.sobre.is_none() {
                    self.lente.strength(0., m.popover())?;
                }
                anel.sumir(m)?;
            }
        }
        Ok(())
    }

    /// Onde a hora está, na faixa.
    pub fn relogio_em(&self) -> Option<Rect> {
        self.hora
    }

    /// Este `x` da faixa é do relógio? O canto da tela também vale.
    pub fn no_relogio(&self, x: i32) -> bool {
        self.hora.is_some_and(|r| x as f32 >= r.x)
    }

    fn k(&self) -> f32 {
        self.fontes.altura as f32 / ALTURA
    }

    /// O cursor em `x` da faixa, em cima do app `sobre` (ou do `CARTAO`); `None`: ele saiu.
    pub fn cursor(&mut self, x: Option<f32>, sobre: Option<usize>) {
        let _ = self.mexer(x, sobre.filter(|s| self.destaque(*s).is_some()));
    }

    fn mexer(&mut self, x: Option<f32>, sobre: Option<usize>) -> Result<()> {
        if let Some(x) = x.filter(|_| sobre.is_some() || self.sobre.is_some()) {
            if std::mem::take(&mut self.lente_anda) {
                self.lente.props.StopAnimation(h!("x"))?;
            }
            self.lente.follow(x)?;
        }
        let antes = std::mem::replace(&mut self.sobre, sobre);
        if antes == sobre {
            return Ok(());
        }
        let (m, lugar) = (movimento(), sobre.and_then(|s| self.destaque(s)));
        let Some(gota) = &mut self.gota else { return Ok(()) };
        match lugar {
            Some(r) => gota.ir(r, &m)?,
            None => gota.sumir(&m)?,
        }
        if sobre.is_none() {
            self.lente.strength(0., m.popover())?;
            if let Some(f) = self.cena.as_ref().and_then(|c| c.foco) {
                return self.focar(Some(f), &m);
            }
        } else if antes.is_none() {
            self.lente.strength(1., m.popover())?;
        }
        Ok(())
    }

    /// O botão desceu no app `i`, neste ponto da faixa: ele afunda e o vidro acende dali.
    pub fn apertar(&mut self, i: usize, x: f32, y: f32) {
        let _ = self.afundar(i, x, y);
    }

    fn afundar(&mut self, i: usize, x: f32, y: f32) -> Result<()> {
        let (m, k) = (movimento(), self.k());
        let (Some(apps), Some(jogos), Some(cartao), Some(lugar), false) = (&self.apps, &self.jogos, &self.cartao, self.destaque(i), m.reduced) else { return Ok(()) };
        let ilha = match self.vivos.get(i) {
            None if i == CARTAO => &cartao.vidro,
            None => match (&self.relogio, &self.bandeja) {
                (Some(r), _) if i == RELOGIO => &r.vidro,
                (_, Some(b)) => &b.vidro,
                _ => return Ok(()),
            },
            Some(v) => {
                scale(&v.foto.visual, None, 0.8, m.feedback(), Duration::ZERO)?;
                if v.item.jogo { jogos } else { apps }
            }
        };
        if let Some(g) = &self.gota {
            g.espremer(2. * k, m.feedback())?;
        }
        let t = m.bloom();
        let luz = bloom(&self.gfx, lugar, 14. * k, (x, y + (SOBRA * k).round()), Color::WHITE.alpha(0.4), t)?;
        ilha.content.Children()?.InsertAtTop(&luz)?;
        self.saindo.push((ilha.content.clone(), luz.cast()?, Instant::now() + t));
        Ok(())
    }

    /// O botão subiu. `foi`: o clique valeu, e o app dá um pulo.
    pub fn soltar(&mut self, i: usize, foi: bool) {
        let _ = self.voltar(i, foi);
    }

    fn voltar(&self, i: usize, foi: bool) -> Result<()> {
        let (m, k) = (movimento(), self.k());
        if m.reduced {
            return Ok(());
        }
        if let Some(g) = &self.gota {
            g.espremer(0., m.bounce())?;
        }
        let Some(v) = self.vivos.get(i) else { return Ok(()) };
        let foto: Visual = v.foto.visual.cast()?;
        match foi {
            true if v.item.janelas == 0 => hop(&foto, ABRIU * k, m.hop()),
            true => hop(&foto, VEIO * k, m.hop().mul_f32(0.65)),
            false => scale(&foto, None, 1., m.bounce(), Duration::ZERO),
        }
    }
}

/// As duas larguras do cartão: inteiro e só com a foto.
fn medir_cartao(f: &Fontes, k: f32, c: &Cartao) -> (f32, f32) {
    let u = |v: f32| (v * k).round();
    let pontos = if c.pontos.is_empty() { 0. } else { u(13.) + u(5.) + largura(f.pequena, &c.pontos) as f32 + 1. };
    let nome = (largura(f.normal, &c.nome) as f32 + 1.).min(u(150.));
    (u(BEIRA) + u(FOTO) + u(9.) + nome.max(pontos) + u(14.), u(BEIRA) * 2. + u(FOTO))
}

/// O destaque em volta de um app.
fn quadro(lugar: Rect, k: f32) -> Rect {
    lugar.inset((1.5 * k).round(), (4. * k).round())
}

impl Drop for Vidro {
    fn drop(&mut self) {
        unsafe {
            self.fontes.soltar();
            let _ = DestroyWindow(self.janela);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um toque é um movimento só: o destaque do foco vai inteiro, não passa do ponto e não volta, para
    /// qualquer lado e trocando de rumo no meio. A gota do cursor continua esticando.
    #[test]
    fn o_destaque_do_foco_anda_inteiro() {
        use crate::smooth::vidro::valor_agora;
        let (gfx, m) = (compositor().expect("o compositor"), Motion::default());
        // Quanto ele estica e quanto passa do alvo, no pior instante, indo de `de` para `para`.
        // Lido duas vezes: com o PC ocupado, a leitura cortada no meio mede instantes diferentes e não conta.
        let ler = |g: &Gota| loop {
            let t = Instant::now();
            let v = [h!("e"), h!("d"), h!("y"), h!("a")].map(|n| valor_agora(&g.p, n).unwrap());
            if t.elapsed() < Duration::from_micros(500) { break v; }
        };
        let correr = |mut g: Gota, de: Rect, para: Rect, ms: u64| {
            let onde = ler;
            g.ir(de, &m).unwrap();
            g.ir(para, &m).unwrap();
            let (mut estica, mut passa) = (0f32, 0f32);
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(ms) {
                let [e, d, y, _] = onde(&g);
                estica = estica.max((d - e - para.w).abs());
                for (v, de, para) in [(e, de.x, para.x), (d, de.right(), para.right()), (y, de.y, para.y)] { passa = passa.max((v - para) * (para - de).signum()); }
                std::thread::sleep(Duration::from_millis(3));
            }
            let fim = onde(&g);
            assert!([para.x, para.right(), para.y, para.h].iter().zip(fim).all(|(a, b)| (a - b).abs() < 1.), "chegou: {fim:?}");
            (estica, passa)
        };
        let foco = || Gota::foco(&gfx, (900., 400.), 12., Color::WHITE, 0.2, 1.).unwrap();
        let gota = || Gota::nova(&gfx, (900., 400.), 12., Color::WHITE, Color::WHITE, 1.).unwrap();
        let (a, b, c) = (rect(10., 10., 60., 60.), rect(210., 10., 60., 60.), rect(210., 200., 60., 60.));
        for (de, para) in [(a, b), (b, a), (b, c), (a, c)] {
            let (estica, passa) = correr(foco(), de, para, 300);
            // Os quatro números partem um depois do outro, com microssegundos entre eles.
            assert!(estica < 6. && passa < 0.5, "foco: estica {estica}, passa {passa}");
        }
        let (estica, passa) = correr(gota(), a, b, 1000);
        println!("a gota estica {estica:.0} e passa {passa:.1} de 200");
        assert!(estica > 20., "a gota: {estica}");
        // Seguido e trocando de lado antes de chegar: continua do mesmo tamanho.
        let mut g = foco();
        g.ir(a, &m).unwrap();
        for i in 0..12 {
            g.ir(if i % 3 == 2 { a } else { rect(10. + 70. * (i % 5) as f32, 10., 60., 60.) }, &m).unwrap();
            for _ in 0..8 {
                let [e, d, ..] = ler(&g);
                assert!((d - e - 60.).abs() < 6., "{i}: {e} {d}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// O DESTAQUE PULAVA PARA TRÁS A CADA TOQUE (filmado na barra em 30/12/2026): partia de um ícone atrás e
    /// refazia o caminho. Só aparece com a thread atendendo o Windows entre um toque e outro, como no programa.
    #[test]
    fn cada_toque_parte_de_onde_o_destaque_esta() {
        use crate::smooth::vidro::valor_agora;
        unsafe fn atender(ms: u64) {
            let ate = Instant::now() + Duration::from_millis(ms);
            let mut m = MSG::default();
            while Instant::now() < ate {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let (gfx, m) = (compositor().expect("o compositor"), Motion::default());
        for pausa in [60, 130, 400, 700] {
            let mut g = Gota::foco(&gfx, (2000., 100.), 12., Color::WHITE, 0.2, 1.).unwrap();
            let casa = |i: usize| rect(1000. - 110. * i as f32, 10., 100., 60.);
            g.ir(casa(0), &m).unwrap();
            unsafe { atender(pausa) };
            for i in 1..7 {
                let antes = valor_agora(&g.p, h!("e")).unwrap();
                g.ir(casa(i), &m).unwrap();
                let partiu = valor_agora(&g.p, h!("e")).unwrap();
                assert!((antes - partiu).abs() < 12., "a cada {pausa} ms, toque {i}: estava em {antes} e partiu de {partiu}");
                assert!(partiu <= casa(i - 1).x + 60., "a cada {pausa} ms, toque {i}: partiu de {partiu}, longe de {}", casa(i - 1).x);
                unsafe { atender(pausa) };
            }
        }
    }

    /// Quem mostra o foco usa `Gota::foco`: a gota na cor do tema dava o toque duplo.
    #[test]
    fn nenhum_foco_escorre() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for f in std::fs::read_dir(src).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
            let texto = std::fs::read_to_string(f.path()).unwrap_or_default();
            for l in texto.lines().filter(|l| l.contains("let anel = Gota::")) { assert!(l.contains("Gota::foco("), "{:?}: {l}", f.path()); }
        }
    }

    #[test]
    fn as_letras_saem_iguais_ponto_por_ponto() {
        // Cada texto é comparado com a conta feita ponto a ponto, numa folha só dele.
        let do_jeito_antigo = |f: HFONT, s: &str, w: i32, h: i32, cor: Color, formato: DRAW_TEXT_FORMAT| unsafe {
            let folha = Rascunho::novo(w, h).unwrap();
            let letra = SelectObject(folha.dc, f);
            SetBkMode(folha.dc, TRANSPARENT);
            SetTextColor(folha.dc, COLORREF(0xffffff));
            let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
            DrawTextW(folha.dc, &mut s.encode_utf16().collect::<Vec<_>>(), &mut r, formato | DT_NOPREFIX | DT_END_ELLIPSIS);
            let _ = GdiFlush();
            SelectObject(folha.dc, letra);
            let canal = |c: f32, a: f32| (c * a * 255.).round() as u8;
            std::slice::from_raw_parts(folha.bits, (w * h) as usize).iter().flat_map(|p| {
                let a = (p >> 8 & 0xff) as f32 / 255. * cor.a;
                [canal(cor.b, a), canal(cor.g, a), canal(cor.r, a), canal(1., a)]
            }).collect::<Vec<u8>>()
        };
        let mut f = Fontes::default();
        unsafe { f.acertar(180) };
        let duas = DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL;
        // Do grande para o pequeno e de volta: a folha é a mesma, e nada de um texto sobra no outro.
        for (s, w, h, formato) in [("Visual Studio Installer com um nome comprido", 300, 120, duas), ("Q", 40, 40, DT_CENTER | DT_VCENTER | DT_SINGLELINE), ("Navegação privativa", 700, 60, DT_LEFT | DT_VCENTER | DT_SINGLELINE), ("Edge", 1600, 400, DT_CENTER | DT_VCENTER | DT_SINGLELINE), ("pequeno de novo", 90, 200, duas)] {
            for cor in [rgb(0xf6f3ee).alpha(0.94), rgb(0x1a1208), Color::WHITE.alpha(0.13)] {
                assert!(escrever_assim(f.pequena, s, w, h, cor, formato).unwrap().bgra == do_jeito_antigo(f.pequena, s, w, h, cor, formato), "{s}");
            }
        }
        unsafe { f.soltar() };
        soltar_rascunho();
    }

    /// Um toque no controle é um movimento só: chega rápido e nunca passa do ponto.
    #[test]
    fn o_foco_do_controle_anda_uma_vez_e_para() {
        let s = passo_do_foco(&Motion::default()).unwrap();
        let em = |ms: i32| s.sample(0., 0., 1., ms as f32 / 1000.).0;
        for ms in 1..1000 {
            assert!(em(ms) >= em(ms - 1) - 1e-4 && em(ms) <= 1.0001, "aos {ms} ms ele voltou ou passou do ponto: {}", em(ms));
        }
        assert!(em(130) > 0.97, "{}", em(130));
        assert_eq!(passo_do_foco(&Motion { reduced: true, ..Motion::default() }), None);
    }

    #[test]
    fn os_apps_cabem_e_ficam_no_meio() {
        let posicoes = |jogos, n, w, h| super::posicoes(jogos, n, w, h, Reservas::default());
        assert_eq!(posicoes(0, 3, 1000, 60), [(428, 48), (476, 48), (524, 48)]);
        assert!(posicoes(0, 0, 1000, 60).is_empty());
        // Os jogos na ilha ao lado: os apps não saem do meio.
        assert_eq!(posicoes(2, 5, 1000, 60), [(308, 48), (356, 48), (428, 48), (476, 48), (524, 48)]);
        // Sem lugar à esquerda, tudo anda, e nada sai da tela.
        for (jogos, n) in [(6, 7), (6, 20), (6, 66), (3, 3)] {
            for w in [600, 1280, 1920] {
                let p = posicoes(jogos, n, w, 60);
                assert!(p.len() == n && p[0].0 >= 14 && p[n - 1].0 + p[n - 1].1 <= w - 7, "{jogos} de {n} em {w}: {p:?}");
                assert!(p.windows(2).all(|v| v[1].0 >= v[0].0 + v[0].1));
            }
        }
        // Sessenta apps numa tela de 1080p: apertados, mas todos nela.
        let p = posicoes(0, 60, 1920, 60);
        assert!(p[0].0 > 0 && p[59].0 + p[59].1 < 1920 && p[0].1 == 31, "{:?}", p[0]);
        assert_eq!(posicoes(0, 2, 3840, 120), [(1824, 96), (1920, 96)]);
    }

    #[test]
    fn as_pontas_guardam_o_que_cabe() {
        let (cartao, relogio, medidor) = (Some((158., 42.)), 79., 88.);
        let r = |n: usize, w: i32| repartir(3, n, w, 60, cartao, relogio, medidor);
        let com_medidores = |r: Reservas| r.direita > 200;
        // Do lugar de sobra ao aperto: saem os medidores, depois o nome, depois o cartão.
        assert_eq!([8, 21, 23, 30, 33, 90].map(|n| (r(n, 1280).cartao, r(n, 1280).inteiro, com_medidores(r(n, 1280)), r(n, 1280).direita > 0)), [
            (158, true, true, true), (158, true, true, true), (158, true, false, true), (42, false, false, true), (0, false, false, true), (0, false, false, false),
        ]);
        // Nenhum ícone entra no que foi guardado, e todos ficam na tela.
        for w in [800, 1280, 1920, 3440] {
            for n in 4..60 {
                let (g, k) = (r(n, w), 1);
                let p = posicoes(3, n, w, 60 * k, g);
                assert!(p[0].0 - 14 >= g.esquerda && p[n - 1].0 + p[n - 1].1 + 14 <= w - g.direita, "{n} em {w}: {g:?} {p:?}");
                assert!(p[0].1 >= 34 || g == Reservas::default());
            }
        }
        // Com lugar de sobra, os apps continuam no meio da tela.
        let p = posicoes(3, 8, 1920, 60, r(8, 1920));
        assert_eq!((p[3].0 + p[7].0 + p[7].1) / 2, 960);
        // Sem conta do Xbox não há cartão.
        assert_eq!(repartir(0, 5, 1280, 60, None, relogio, medidor).cartao, 0);
        let g = r(8, 1280);
        assert!(g.no_cartao(0, 60) && g.no_cartao(166, 60) && !g.no_cartao(167, 60) && !Reservas::default().no_cartao(0, 60));
    }

    #[test]
    fn os_medidores_encurtam_antes_de_sair() {
        let (mem, cpu) = ((150., 90.), (148., 90.));
        assert_eq!([300., 298., 297., 238., 237., 180., 179.].map(|c| cabem(c, mem, cpu)), [
            Some((true, true)), Some((true, true)), Some((false, true)), Some((false, true)), Some((false, false)), Some((false, false)), None,
        ]);
        assert_eq!([0., 0.126, 1.2].map(cento), ["0%", "13%", "100%"]);
        let acento = rgb(0xffa02e);
        assert_eq!(cor_do_uso(0.8, acento), acento);
        assert!(cor_do_uso(0.85, acento) != acento && cor_do_uso(0.95, acento) == rgb(0xff4d45));
    }

    #[test]
    fn o_icone_cru_e_multiplicado_e_o_pronto_fica() {
        let mut cru = [200, 100, 0, 128, 9, 9, 9, 255];
        multiplicar(&mut cru);
        assert_eq!(cru, [100, 50, 0, 128, 9, 9, 9, 255]);
        let antes = [100, 50, 0, 128, 0, 0, 0, 0];
        let mut pronto = antes;
        multiplicar(&mut pronto);
        assert_eq!(pronto, antes);
    }

    #[test]
    fn a_letra_vira_transparencia() {
        unsafe {
            let f = fonte(20);
            let cor = Color { r: 1., g: 0.5, b: 0., a: 1. };
            let b = escrever(f, "Matrix", 120, 40, cor, false).unwrap();
            let (mut cheio, mut vazio) = (0, 0);
            for p in b.bgra.chunks_exact(4) {
                assert!(p[2] <= p[3] && p[1] <= p[3] && p[0] == 0, "alfa já multiplicado: {p:?}");
                cheio += (p[3] > 200) as u32;
                vazio += (p[3] == 0) as u32;
            }
            assert!(cheio > 40 && vazio > 2000, "{cheio} {vazio}");
            assert!(escrever(f, "", 10, 10, cor, false).is_none());
            assert!(largura(f, "Matrix 3") > largura(f, "Matrix"));
            let _ = DeleteObject(f);
        }
    }
}
