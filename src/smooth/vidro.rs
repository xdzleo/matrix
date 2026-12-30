// Copiado do Smooth, de fursonek (https://github.com/fursonek/smooth), commit 70c336c: `crates/compose/src/glass.rs`
// Copyright (c) 2026 Smooth contributors. Licença: MIT OR Apache-2.0
// Modificado em 26/12/2026 para o Matrix: a borda de vidro grosso e as cores do tema
//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use super::efeito::Effect;
use super::gfx::Gfx;
use super::molas::{Animated, Spring};
use super::cores::Color;
use super::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::UI::Composition::*;
use windows::Foundation::Numerics::{Vector2, Vector3, Vector4};

pub fn ui_color(c: Color) -> windows::UI::Color {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    windows::UI::Color { A: q(c.a), R: q(c.r), G: q(c.g), B: q(c.b) }
}
pub fn single(v: f32) -> Result<IReference<f32>> {
    PropertyValue::CreateSingle(v)?.cast()
}
pub fn span(d: Duration) -> TimeSpan {
    TimeSpan { Duration: (d.as_nanos() / 100) as i64 }
}

/// As cores do vidro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Glass tint, top and bottom.
    pub tint: (Color, Color),
    /// The opaque fallback when Windows' transparency effects are off.
    pub solid: Color,
    pub rim: Color,
}

/// How the glass is made; shared by all pieces on one screen.
#[derive(Clone)]
pub enum Backdrop {
    /// What is behind the window, blurred live by the compositor.
    Live,
    /// The wallpaper, blurred once. Placed at the origin of the overlay.
    Wallpaper(CompositionBrush),
    Solid,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    pub shadow: CompositionNineGridBrush,
    pub shadow_reach: f32,
}

impl GlassStyle {
    pub fn new(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, strength: f32) -> Result<GlassStyle> {
        let (reach, corner) = ((34.0 * scale).round(), (22.0 * scale).round());
        let inset = reach + corner;
        let n = (inset * 2.0) as u32 + 2;
        let px = shadow_pixels(n, reach, corner, strength);
        let layer = gfx.layer()?;
        layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
        layer.stretch()?;
        let nine = gfx.compositor.CreateNineGridBrush()?;
        nine.SetInsets(inset)?;
        nine.SetSource(layer.brush())?;
        Ok(GlassStyle { backdrop, shadow: nine, shadow_reach: reach })
    }
}

fn shadow_pixels(n: u32, reach: f32, corner: f32, strength: f32) -> Vec<u8> {
    let half = n as f32 / 2.0;
    let edge = half - reach;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (px, py) = ((x as f32 + 0.5 - half).abs(), (y as f32 + 0.5 - half).abs());
            let (qx, qy) = (px - edge + corner, py - edge + corner);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            // A wide soft fall-off plus a tight contact shadow.
            let soft = (1.0 - (d / reach + 0.12).clamp(0.0, 1.0)).powi(3) * 0.62;
            let tight = (1.0 - (d / (reach * 0.22)).clamp(0.0, 1.0)).powi(2) * 0.30;
            let a = ((soft + tight) * strength).clamp(0.0, 1.0);
            out.extend_from_slice(&[0, 0, 0, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Where a piece of glass is, in physical pixels of its overlay. `ax`/`ay` say which point of it
/// stays put while it grows: `(0.5, 1.0)` is the middle of the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
}

pub struct Glass {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    props: CompositionPropertySet,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    shadow: SpriteVisual,
    rim: ShapeVisual,
    /// Clipped to the shape; its origin is the overlay's origin.
    pub content: ContainerVisual,
    /// Not clipped; its origin is the overlay's origin too.
    pub above: ContainerVisual,
    anchor: Cell<(f32, f32)>,
    values: RefCell<[Animated; 5]>,
    visible: Cell<bool>,
    pressed: Cell<bool>,
    lifted: Cell<f32>,
    fade_until: Cell<Option<Instant>>,
    /// Blurs what other glass of the same window shows underneath.
    frost: RefCell<Option<SpriteVisual>>,
}

const NAMES: [&HSTRING; 5] = [h!("px"), h!("py"), h!("w"), h!("h"), h!("r")];

impl Glass {
    pub fn new(gfx: &Rc<Gfx>, overlay: (f32, f32)) -> Result<Glass> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for n in NAMES.iter().chain(&[h!("ax"), h!("ay")]) {
            props.InsertScalar(n, 0.0)?;
        }
        let expr = |e: &HSTRING| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("g"), &props)?;
            Ok(x)
        };
        const POS: &str = "Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay)";
        let pos2 = expr(&HSTRING::from(POS))?;
        let pos3 = expr(&HSTRING::from("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?;
        let size = expr(h!("Vector2(g.w, g.h)"))?;
        let radius = expr(h!("Vector2(Min(g.r, g.h / 2), Min(g.r, g.h / 2))"))?;

        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &pos2)?;
        geo.StartAnimation(h!("Size"), &size)?;
        geo.StartAnimation(h!("CornerRadius"), &radius)?;

        let root = c.CreateContainerVisual()?;
        let shadow = c.CreateSpriteVisual()?;
        let body = c.CreateContainerVisual()?;
        body.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        body.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
        let (backdrop, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        for v in [&backdrop, &tint] {
            v.StartAnimation(h!("Offset"), &pos3)?;
            v.StartAnimation(h!("Size"), &size)?;
            body.Children()?.InsertAtTop(v)?;
        }
        let content = c.CreateContainerVisual()?;
        body.Children()?.InsertAtTop(&content)?;
        let above = c.CreateContainerVisual()?;

        let rim = c.CreateShapeVisual()?;
        rim.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        let line = c.CreateRoundedRectangleGeometry()?;
        line.StartAnimation(h!("Offset"), &expr(h!("Vector2(g.px - g.w * g.ax + 0.5, g.py - g.h * g.ay + 0.5)"))?)?;
        line.StartAnimation(h!("Size"), &expr(h!("Vector2(Max(g.w - 1, 0), Max(g.h - 1, 0))"))?)?;
        line.StartAnimation(h!("CornerRadius"), &expr(h!("Vector2(Min(g.r, g.h / 2) - 0.5, Min(g.r, g.h / 2) - 0.5)"))?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&line)?;
        shape.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&shape)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&shadow)?;
        kids.InsertAtTop(&body)?;
        kids.InsertAtTop(&rim)?;
        kids.InsertAtTop(&above)?;
        root.SetIsVisible(false)?;
        Ok(Glass {
            gfx: gfx.clone(),
            root,
            props,
            backdrop,
            tint,
            shadow,
            rim,
            content,
            above,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            lifted: Cell::new(0.0),
            fade_until: Cell::new(None),
            frost: RefCell::new(None),
        })
    }

    /// For glass that lies on other glass. The live backdrop only knows what is behind the window, so
    /// without this the text underneath would shine through. Call it before `style`.
    pub fn over(&self) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        v.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
        self.backdrop.Parent()?.Children()?.InsertAbove(&v, &self.backdrop)?;
        self.frost.replace(Some(v));
        Ok(())
    }
    /// A formula in which `g` is the shape.
    pub fn expr(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(e)?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        Ok(x)
    }

    pub fn style(&self, s: &GlassStyle, p: &Palette) -> Result<()> {
        let c = &self.gfx.compositor;
        match &s.backdrop {
            Backdrop::Live => {
                if let Ok(behind) = c.CreateHostBackdropBrush() {
                    // Raw blur washes colours out; put some life back.
                    let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
                    let fx = Effect::saturation(src.cast::<IGraphicsEffectSource>()?, if p.dark { 1.55 } else { 1.35 });
                    let brush = c.CreateEffectFactory(&fx)?.CreateBrush()?;
                    brush.SetSourceParameter(h!("behind"), &behind)?;
                    self.backdrop.SetBrush(&brush)?;
                } else {
                    self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?;
                }
            }
            Backdrop::Wallpaper(b) => self.backdrop.SetBrush(b)?,
            Backdrop::Solid => self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?,
        }
        if let Some(f) = &*self.frost.borrow() {
            let live = matches!(s.backdrop, Backdrop::Live);
            if live {
                let src = CompositionEffectSourceParameter::Create(h!("below"))?;
                let brush = c.CreateEffectFactory(&Effect::blur(src.cast::<IGraphicsEffectSource>()?, s.shadow_reach * 0.6))?.CreateBrush()?;
                brush.SetSourceParameter(h!("below"), &c.CreateBackdropBrush()?)?;
                f.SetBrush(&brush)?;
            }
            f.SetIsVisible(live)?;
        }
        // The wallpaper is drawn as if the sprite were the whole screen.
        let expr = |e: &HSTRING| self.expr(e);
        if let Backdrop::Wallpaper(_) = s.backdrop {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetOffset(Vector3::default())?;
            self.backdrop.SetSize(self.rim.Size()?)?;
        } else {
            self.backdrop.StartAnimation(h!("Offset"), &expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w, g.h)"))?)?;
        }
        let tint = c.CreateLinearGradientBrush()?;
        tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(p.tint.0))?)?;
        tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(p.tint.1))?)?;
        self.tint.SetBrush(&tint)?;

        let rim = c.CreateLinearGradientBrush()?;
        rim.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        rim.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        // Um vidro grosso: a luz entra por cima, some no meio e volta no pé.
        for (at, k) in [(0.0, 1.0), (0.28, 0.42), (0.62, 0.16), (1.0, 0.55)] {
            rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(p.rim.alpha(p.rim.a * k)))?)?;
        }
        self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&rim)?;

        self.shadow.SetBrush(&s.shadow)?;
        let r = s.shadow_reach;
        self.shadow.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {r}, g.py - g.h * g.ay - {r} + {}, 0)", (r * 0.18).round())))?)?;
        self.shadow.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {}, g.h + {})", r * 2.0, r * 2.0)))?)
    }

    pub fn resize_overlay(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.rim.SetSize(s)?;
        self.content.Parent()?.cast::<Visual>()?.SetSize(s)
    }

    /// Tie content of size `w`×`h` to the resting point: while the glass grows from its bottom
    /// edge the content stays on that edge and is only uncovered.
    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax, g.py - {h} * g.ay, 0)")))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("Offset"), &x)
    }

    fn numbers(&self, s: Shape) -> [f32; 5] {
        let (ax, ay) = self.anchor.get();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    /// Change the resting point without moving anything.
    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor.get() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.anchor.set((ax, ay));
        self.props.InsertScalar(h!("ax"), ax)?;
        self.props.InsertScalar(h!("ay"), ay)?;
        self.move_to(shape, None)
    }

    /// Head for a shape. `None` jumps there.
    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        let target = self.numbers(s);
        let mut vals = self.values.borrow_mut();
        for (i, a) in vals.iter_mut().enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(now)) {
                continue;
            }
            drive(&self.gfx.compositor, &self.props, NAMES[i], a, target[i], spring, now)?;
        }
        Ok(())
    }
    /// Where it is on screen right now.
    pub fn shape(&self, now: Instant) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].value(now));
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    pub fn target(&self) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].target());
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    /// How long until nothing of it is more than a pixel from where it belongs.
    pub fn left(&self, now: Instant) -> Duration {
        self.values.borrow().iter().map(|v| v.left(now, 1.0)).max().unwrap_or_default()
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.values.borrow().iter().all(|v| v.settled(now))
    }
    pub fn visible(&self) -> bool {
        self.visible.get()
    }
    pub fn show(&self) -> Result<()> {
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        fade(&self.root, None, 1.0, Duration::ZERO, Duration::ZERO)?;
        scale(&self.root, None, 1.0, None, Duration::ZERO)
    }
    pub fn hide(&self) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(None);
        self.root.SetIsVisible(false)
    }
    /// Give way a little under the finger.
    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        let r = self.target().rect;
        self.root.SetCenterPoint(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 })?;
        scale(&self.root, None, if down { 0.955 } else { 1.0 }, on, Duration::ZERO)
    }
    /// Rise towards the pointer by `dy` pixels; 0 to lie down again.
    pub fn lift(&self, dy: f32, on: Option<Spring>) -> Result<()> {
        if self.lifted.replace(dy) == dy {
            return Ok(());
        }
        go(&self.root, h!("Offset.Y"), None, dy, on, Duration::ZERO)
    }
    /// The point that stays while the glass grows, for expressions about it.
    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(h!("Vector3(g.px, g.py, 0)"))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("CenterPoint"), &x)
    }
    pub fn anchor(&self) -> (f32, f32) {
        self.anchor.get()
    }
    /// Fade and scale in from the point nearest its owner.
    pub fn pop_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        self.root.SetCenterPoint(Vector3 { X: from.0, Y: from.1, Z: 0.0 })?;
        fade(&self.root, Some(0.0), 1.0, time, Duration::ZERO)?;
        zoom(&self.root, Some(0.93), 1.0, time)
    }
    pub fn pop_out(&self, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.visible.set(false);
        self.fade_until.set(Some(Instant::now() + time));
        fade(&self.root, None, 0.0, time, Duration::ZERO)?;
        zoom(&self.root, None, 0.96, time)
    }
    /// On its way out, but still to be seen.
    pub fn leaving(&self) -> bool {
        self.fade_until.get().is_some()
    }
    /// Finish a `pop_out`. Returns when to call again.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        match self.fade_until.get() {
            Some(t) if now >= t => self.hide().map(|_| None),
            other => Ok(other),
        }
    }
}

/// Run one number on a spring in the compositor, starting from where it is and how fast it moves.
pub fn drive(c: &Compositor, props: &CompositionPropertySet, name: &HSTRING, a: &mut Animated, target: f32, spring: Option<Spring>, now: Instant) -> Result<()> {
    let from = a.value(now);
    let v = a.go(now, target, spring);
    match spring {
        Some(s) if !a.settled(now) => {
            let x = c.CreateSpringScalarAnimation()?;
            x.SetDampingRatio(s.zeta)?;
            x.SetPeriod(span(s.period()))?;
            x.SetInitialValue(&single(from)?)?;
            x.SetInitialVelocity(v)?;
            x.SetFinalValue(&single(target)?)?;
            props.StartAnimation(name, &x)
        }
        _ => {
            props.InsertScalar(name, target)?;
            put(props, name, target)
        }
    }
}

pub fn fade(v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    if time.is_zero() {
        v.SetOpacity(to)?;
        return put(&v, h!("Opacity"), to);
    }
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time))?;
    if !delay.is_zero() {
        a.SetDelayTime(span(delay))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    v.StartAnimation(h!("Opacity"), &a)
}

/// Both sides of a visual's size, each animated on its own: other movements touch only one of them.
const SIDES: [&HSTRING; 2] = [h!("Scale.X"), h!("Scale.Y")];

pub fn zoom(v: &impl Interface, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    SIDES.iter().try_for_each(|n| {
        let de = from.or_else(|| valor_agora(&v, n)).unwrap_or(1.);
        v.StartAnimation(n, &a)?;
        rastrear_chaves(&v, n, time, vec![(0., de, None), (1., to, Some(CHEGA))]);
        Ok(())
    })
}

/// Set one number of something that may be moving, at once. An animation surely takes the place of
/// the one before. A value set after stopping that one can get lost, because the compositor skips
/// what it believes to be there already and does not know where the animation has got to.
pub fn put(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let a = o.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, v)?;
    a.InsertKeyFrame(1.0, v)?;
    a.SetDuration(span(Duration::from_millis(1)))?;
    o.StartAnimation(name, &a)?;
    rastrear(&o, name, Curso::Mola(Animated::new(v)));
    Ok(())
}

/* A MOLA QUE DERRUBAVA O COMPOSITOR DO WINDOWS (28/12/2026). Sem valor inicial, quem o lê é o dwm.exe, no quadro
 * seguinte, e ele não confere se o dono do número ainda existe (`SampleInitialValueAndFinalValueIfNecessary`,
 * em dwmcore.dll): uma janela fechada logo depois de começar uma mola derrubava a tela inteira por um instante.
 * Segurar o dono não basta, porque o programa pode acabar com ele junto. Com os DOIS valores dados, a mesma
 * função sai na primeira linha e não lê nada: `go` manda sempre os dois. Para isso é preciso saber onde a coisa
 * está no meio do caminho, e é o que o RASTRO guarda. Segurar ficou só para o número que não se sabe ler. */
const SEGURAR: Duration = Duration::from_millis(500);
/// Em quanto tempo, com certeza, nada mais está seguro aqui.
pub const SEGUROU_MS: u32 = 2 * SEGURAR.as_millis() as u32 + 50;
thread_local! {
    // Sem soltar no fim da thread: ali o COM dela já pode ter acabado.
    static SEGUROS: RefCell<std::mem::ManuallyDrop<Vec<(Instant, CompositionObject)>>> = const { RefCell::new(std::mem::ManuallyDrop::new(Vec::new())) };
}
pub fn segurar(o: &CompositionObject) {
    use windows::Win32::UI::WindowsAndMessaging::SetTimer;
    SEGUROS.with(|s| {
        let mut s = s.borrow_mut();
        let agora = Instant::now();
        if let Some(u) = s.last_mut().filter(|u| u.1 == *o) {
            u.0 = agora;
            return;
        }
        if s.is_empty() {
            unsafe { SetTimer(None, 0, SEGURAR.as_millis() as u32, Some(soltar_seguros)) };
        }
        s.push((agora, o.clone()));
    });
}
unsafe extern "system" fn soltar_seguros(_: windows::Win32::Foundation::HWND, _: u32, relogio: usize, _: u32) {
    let velhos: Vec<_> = SEGUROS.with(|s| {
        let mut s = s.borrow_mut();
        let n = s.iter().take_while(|x| x.0.elapsed() >= SEGURAR).count();
        let v = s.drain(..n).collect();
        if s.is_empty() {
            s.shrink_to_fit();
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(None, relogio);
        }
        v
    });
    drop(velhos);
}

/* O RASTRO: o que está em movimento, para saber onde está sem perguntar ao compositor. São doze números guardados no
 * PRÓPRIO OBJETO (`Properties`, 0,2 µs cada escrita): nascem e somem com ele, sem lista daqui para limpar. Estes
 * objetos não têm referência fraca (0x80004002), e uma forte os deixaria vivos. */
enum Curso {
    Mola(Animated),
    /// Quadros-chave: desde quando, quanto dura, e os quadros.
    Chaves(Instant, Duration, Vec<Chave>),
}
/// Quando (0 a 1), o valor, e a curva que chega ali (sem ela, reta).
pub type Chave = (f32, f32, Option<[f32; 4]>);
thread_local! {
    /// Os quadros-chave em andamento, pelo número anotado no objeto. Saem quando acabam: dali em diante vale o fim.
    static CHAVES: RefCell<(u32, Vec<(u32, Curso)>)> = const { RefCell::new((0, Vec::new())) };
}
fn inicio() -> Instant {
    static I: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *I.get_or_init(Instant::now)
}

/// `CreateCubicBezierEasingFunction`, no instante `t` (0 a 1).
fn curva([x1, y1, x2, y2]: [f32; 4], t: f32) -> f32 {
    let em = |a: f32, b: f32, s: f32| 3. * (1. - s) * (1. - s) * s * a + 3. * (1. - s) * s * s * b + s * s * s;
    let (mut de, mut ate) = (0f32, 1f32);
    for _ in 0..20 {
        let m = (de + ate) / 2.;
        if em(x1, x2, m) < t { de = m } else { ate = m }
    }
    em(y1, y2, (de + ate) / 2.)
}

impl Curso {
    /// Onde está, e com que velocidade (só as molas a passam adiante).
    fn em(&self, agora: Instant) -> (f32, f32) {
        match self {
            Curso::Mola(a) => a.at(agora),
            Curso::Chaves(desde, dura, v) => {
                let t = agora.saturating_duration_since(*desde).as_secs_f32() / dura.as_secs_f32().max(1e-6);
                let i = v.iter().position(|c| c.0 > t).unwrap_or(v.len());
                match (i.checked_sub(1).map(|a| v[a]), v.get(i)) {
                    (Some(a), Some(b)) => {
                        let k = (t - a.0) / (b.0 - a.0).max(1e-6);
                        (a.1 + (b.1 - a.1) * b.2.map_or(k, |c| curva(c, k)), 0.)
                    }
                    (Some(a), None) => (a.1, 0.),
                    (None, b) => (b.map_or(0., |b| b.1), 0.),
                }
            }
        }
    }
}

/// O número que o programa pôs ali por último, sem o que está em movimento.
fn ler(o: &CompositionObject, nome: &HSTRING) -> Option<f32> {
    if let Ok(p) = o.cast::<CompositionPropertySet>() {
        let mut v = 0.;
        return (p.TryGetScalar(nome, &mut v).ok()? == CompositionGetValueStatus::Succeeded).then_some(v);
    }
    let nome = nome.to_string_lossy();
    let (parte, eixo) = nome.split_once('.').unwrap_or((&nome, ""));
    let v2 = |v: Vector2| match eixo { "X" => Some(v.X), "Y" => Some(v.Y), _ => None };
    let v3 = |v: Vector3| v2(Vector2 { X: v.X, Y: v.Y });
    if let Ok(v) = o.cast::<Visual>() {
        return match parte {
            "Offset" => v3(v.Offset().ok()?),
            "Scale" => v3(v.Scale().ok()?),
            "Size" => v2(v.Size().ok()?),
            "Opacity" => v.Opacity().ok(),
            _ => None,
        };
    }
    if let Ok(g) = o.cast::<CompositionRoundedRectangleGeometry>() {
        return match parte {
            "Offset" => v2(g.Offset().ok()?),
            "Size" => v2(g.Size().ok()?),
            "CornerRadius" => v2(g.CornerRadius().ok()?),
            _ => None,
        };
    }
    let b = o.cast::<CompositionSurfaceBrush>().ok()?;
    match parte {
        "Offset" => v2(b.Offset().ok()?),
        "Scale" => v2(b.Scale().ok()?),
        _ => None,
    }
}
fn nomes(nome: &HSTRING) -> [HSTRING; 3] {
    // Só letras, números e `_`: com um ponto o Windows recusa.
    let n = nome.to_string_lossy().replace('.', "_");
    ["a", "b", "c"].map(|f| HSTRING::from(format!("rastro_{n}_{f}")))
}

/// Onde este número está agora, e com que velocidade. `None`: não se sabe ler.
fn onde(o: &CompositionObject, nome: &HSTRING, agora: Instant) -> Option<(f32, f32)> {
    let lido = ler(o, nome)?;
    let visto = || {
        let (p, [na, nb, nc]) = (o.Properties().ok()?, nomes(nome));
        let (mut a, mut b, mut c) = (Vector4::default(), Vector4::default(), Vector4::default());
        let achou = |r: Result<CompositionGetValueStatus>| r.is_ok_and(|s| s == CompositionGetValueStatus::Succeeded);
        if !achou(p.TryGetVector4(&na, &mut a)) || !achou(p.TryGetVector4(&nb, &mut b)) {
            return None;
        }
        /* SE O QUE SE LÊ MUDOU, alguém pôs outro valor direto, e vale o dele. MENOS QUANDO FOI O PRÓPRIO WINDOWS:
         * trocada uma animação por outra, ele escreve ali onde a coisa estava NA TROCA, e só uns quadros depois.
         * Tomado por um valor posto à mão, o destaque da barra voltava um ícone a cada toque e refazia o caminho. */
        let da_troca = |(x, v): (f32, f32)| (x - lido).abs() <= 1. + v.abs() * ATRASO;
        let do_windows = achou(p.TryGetVector4(&nc, &mut c)) && (da_troca((c.X, c.Y)) || da_troca((c.Z, c.W)));
        if b.Y != lido && !do_windows {
            return None;
        }
        if a.W < 0. {
            return Some(CHAVES.with(|c| c.borrow().1.iter().find(|c| c.0 == -a.W as u32).map(|c| c.1.em(agora))).unwrap_or((a.Z, 0.)));
        }
        let desde = inicio() + Duration::from_micros(((b.Z as u64) << 20) + b.W as u64);
        Some(Animated::partindo(a.X, a.Y, a.Z, Spring::new(a.W, b.X), desde).at(agora))
    };
    Some(visto().unwrap_or((lido, 0.)))
}
/// Quanto o Windows demora, no máximo, para trocar uma animação pela outra: a conta daqui erra por isto vezes a
/// velocidade.
const ATRASO: f32 = 0.04;
fn rastrear(o: &CompositionObject, nome: &HSTRING, curso: Curso) {
    let (Some(lido), Ok(p)) = (ler(o, nome), o.Properties()) else { return };
    // Pelo rastro da animação que está saindo, ainda no lugar dele.
    let na_troca = onde(o, nome, Instant::now()).unwrap_or((lido, 0.));
    let (a, b) = match curso {
        Curso::Mola(m) => {
            let (de, v, para, s, desde) = m.partes();
            // Em dois números, porque um só não guarda os microssegundos de um dia inteiro.
            let t = desde.saturating_duration_since(inicio()).as_micros() as u64;
            (Vector4 { X: de, Y: v, Z: para, W: s.omega }, Vector4 { X: s.zeta, Y: lido, Z: (t >> 20) as f32, W: (t & 0xF_FFFF) as f32 })
        }
        Curso::Chaves(desde, dura, v) => {
            let fim = v.last().map_or(lido, |c| c.1);
            let n = CHAVES.with(|c| {
                let mut c = c.borrow_mut();
                c.1.retain(|c| matches!(&c.1, Curso::Chaves(d, q, _) if d.elapsed() < *q));
                // Cabe exato num número destes.
                c.0 = c.0 % 0xFF_FFFF + 1;
                let n = c.0;
                c.1.push((n, Curso::Chaves(desde, dura, v)));
                n
            });
            (Vector4 { X: 0., Y: 0., Z: fim, W: -(n as f32) }, Vector4 { X: 0., Y: lido, Z: 0., W: 0. })
        }
    };
    let [na, nb, nc] = nomes(nome);
    // Onde estava nesta troca e na anterior: é o que o Windows ainda pode escrever ali.
    let mut velha = Vector4::default();
    if !p.TryGetVector4(&nc, &mut velha).is_ok_and(|s| s == CompositionGetValueStatus::Succeeded) { velha = Vector4 { X: lido, Y: 0., Z: lido, W: 0. }; }
    let (x, v) = na_troca;
    let c = Vector4 { X: x, Y: v, Z: velha.X, W: velha.Y };
    let r = p.InsertVector4(&nc, c).and_then(|()| p.InsertVector4(&na, a)).and_then(|()| p.InsertVector4(&nb, b));
    assert!(!cfg!(test) || r.is_ok(), "{nome}: {r:?}");
}
/// Um movimento por quadros-chave que uma mola pode interromper.
pub fn rastrear_chaves(o: &impl Interface, nome: &HSTRING, dura: Duration, chaves: Vec<Chave>) {
    if let Ok(o) = o.cast::<CompositionObject>() {
        rastrear(&o, nome, Curso::Chaves(Instant::now(), dura, chaves));
    }
}
/// Onde está, para quem começa outro movimento dali.
pub fn valor_agora(o: &impl Interface, nome: &HSTRING) -> Option<f32> {
    onde(&o.cast().ok()?, nome, Instant::now()).map(|v| v.0)
}

/// Send one number of something to a value: on a spring that starts from where it is, as fast as it
/// moves, or from `from`; without a spring at once. It sets out `after` a while.
pub fn go(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    mola(o, name, from, 0., to, on, after)
}
/// O mesmo, com um empurrão: `mais`, se houver, é a velocidade com que parte, no lugar da que já tinha.
pub fn mola(o: &impl Interface, name: &HSTRING, from: Option<f32>, mais: f32, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    mola_de(o, name, from, mais, to, on, after, Instant::now())
}
/// Vários números de uma coisa só, partindo no MESMO instante. Cada um com a sua hora, um programa que
/// tomasse o processador no meio os desencontrava, e a forma esticava no caminho.
pub fn juntos<const N: usize>(o: &impl Interface, para: [(&HSTRING, f32, Option<Spring>); N]) -> Result<()> {
    let agora = Instant::now();
    para.into_iter().try_for_each(|(n, v, s)| mola_de(o, n, None, 0., v, s, Duration::ZERO, agora))
}
#[allow(clippy::too_many_arguments)]
fn mola_de(o: &impl Interface, name: &HSTRING, from: Option<f32>, mais: f32, to: f32, on: Option<Spring>, after: Duration, agora: Instant) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let c = o.Compositor()?;
    let Some(s) = on else { return put(&o, name, to) };
    let de = from.map(|f| (f, 0.)).or_else(|| onde(&o, name, agora)).map(|(x, v)| (x, if mais == 0. { v } else { mais }));
    // A spring without a way to go would not even start, and leave everything as it is.
    if de.is_some_and(|(x, v)| (x - to).abs() < 1e-4 && v.abs() < 1e-3) {
        return put(&o, name, to);
    }
    let a = c.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(&single(to)?)?;
    match de {
        Some((x, v)) => {
            a.SetInitialValue(&single(x)?)?;
            a.SetInitialVelocity(v)?;
        }
        None => {
            assert!(!cfg!(test), "não se sabe ler {name}");
            a.SetInitialVelocity(mais)?;
            segurar(&o);
        }
    }
    if !after.is_zero() {
        a.SetDelayTime(span(after))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    o.StartAnimation(name, &a)?;
    if let Some((x, v)) = de {
        rastrear(&o, name, Curso::Mola(Animated::partindo(x, v, to, s, agora + after)));
    }
    Ok(())
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// Quick start, long soft landing.
const CHEGA: [f32; 4] = [0.16, 1.0, 0.3, 1.0];
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    let [x1, y1, x2, y2] = CHEGA;
    c.CreateCubicBezierEasingFunction(Vector2 { X: x1, Y: y1 }, Vector2 { X: x2, Y: y2 })
}

#[cfg(test)]
mod testes_da_mola {
    use super::*;

    /// Quem se segura sobrevive a quem o largou, e só por um instante.
    #[test]
    fn o_dono_da_mola_fica_ate_o_quadro_seguinte() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let g = crate::barra_vidro::compositor().expect("o compositor");
        let v = g.compositor.CreateContainerVisual().unwrap();
        // Quantos o seguram: o Windows só diz ao somar mais um.
        let donos = |v: &ContainerVisual| unsafe {
            let u: &IUnknown = v.into();
            (u.vtable().AddRef)(u.as_raw());
            (u.vtable().Release)(u.as_raw())
        };
        let antes = donos(&v);
        segurar(&v.cast().unwrap());
        segurar(&v.cast().unwrap());
        assert_eq!(SEGUROS.with(|s| s.borrow().len()), 1, "as duas molas são do mesmo dono");
        assert_eq!(donos(&v), antes + 1, "seguro");
        let ate = Instant::now() + Duration::from_millis(SEGUROU_MS as u64 + 100);
        while Instant::now() < ate {
            let mut m = MSG::default();
            unsafe {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(donos(&v), antes, "e depois se solta");
        assert_eq!(SEGUROS.with(|s| s.borrow().len()), 0);
    }

    fn visual() -> (ContainerVisual, CompositionObject) {
        let v = crate::barra_vidro::compositor().expect("o compositor").compositor.CreateContainerVisual().unwrap();
        (v.clone(), v.cast().unwrap())
    }
    const S: Spring = Spring::new(15., 0.6);

    /// O número de partida sai certo no meio do caminho, com a velocidade, e vale o que se pôs direto.
    #[test]
    fn a_mola_sabe_de_onde_parte() {
        let (v, o) = visual();
        let n = h!("Offset.X");
        v.SetOffset(Vector3 { X: 7., Y: 0., Z: 0. }).unwrap();
        assert_eq!(onde(&o, n, Instant::now()), Some((7., 0.)), "nunca se mexeu");
        let t = Instant::now();
        go(&v, n, None, 107., Some(S), Duration::ZERO).unwrap();
        let demorou = t.elapsed().as_secs_f32();
        let (x, vel) = onde(&o, n, t + Duration::from_millis(60)).unwrap();
        // Partiu em algum ponto da chamada: entre o que seria no começo dela e no fim.
        let (cedo, tarde) = (S.sample(7., 0., 107., 0.06), S.sample(7., 0., 107., 0.06 - demorou));
        assert!(x <= cedo.0 + 0.1 && x >= tarde.0 - 0.1 && (demorou > 0.05 || vel > 0.), "{tarde:?} {x} {vel} {cedo:?}");
        assert_eq!(onde(&o, n, t + Duration::from_secs(5)), Some((107., 0.)), "chegou");
        // De volta antes de chegar: não salta.
        std::thread::sleep(Duration::from_millis(60));
        let antes = onde(&o, n, Instant::now()).unwrap();
        go(&v, n, None, 7., Some(S), Duration::ZERO).unwrap();
        let depois = onde(&o, n, Instant::now()).unwrap();
        assert!(antes.0 > 20. && (antes.0 - depois.0).abs() < 8. && depois.1 > 0., "{antes:?} {depois:?}");
        // Longe do caminho: em cima dele não dá para saber quem pôs, e a diferença não se vê.
        v.SetOffset(Vector3 { X: 400., Y: 0., Z: 0. }).unwrap();
        assert_eq!(onde(&o, n, Instant::now()), Some((400., 0.)), "posto direto");
        put(&v, n, 3.).unwrap();
        assert_eq!(onde(&o, n, Instant::now()), Some((3., 0.)));
    }

    #[test]
    fn os_quadros_chave_tambem() {
        let (v, o) = visual();
        zoom(&v, Some(0.5), 1., Duration::from_millis(100)).unwrap();
        let t = Instant::now();
        let meio = onde(&o, h!("Scale.X"), t + Duration::from_millis(30)).unwrap().0;
        assert!((0.75..0.99).contains(&meio), "a curva começa rápida: {meio}");
        assert_eq!(onde(&o, h!("Scale.Y"), t + Duration::from_secs(1)), Some((1., 0.)));
        assert!((curva([0., 0., 1., 1.], 0.3) - 0.3).abs() < 1e-3 && curva(CHEGA, 1.) > 0.999);
    }

    /// Todos os que se movem no Matrix se sabem ler, e os quadros-chave que acabaram saem.
    #[test]
    fn todo_dono_se_le_e_o_que_acabou_sai() {
        let c = crate::barra_vidro::compositor().expect("o compositor").compositor.clone();
        let p = c.CreatePropertySet().unwrap();
        assert_eq!(ler(&p.cast().unwrap(), h!("k")), None);
        p.InsertScalar(h!("k"), 2.).unwrap();
        assert_eq!(ler(&p.cast().unwrap(), h!("k")), Some(2.));
        let g = c.CreateRoundedRectangleGeometry().unwrap();
        g.SetSize(Vector2 { X: 5., Y: 6. }).unwrap();
        assert_eq!([h!("Size.X"), h!("Size.Y"), h!("Offset.Y")].map(|n| ler(&g.cast().unwrap(), n)), [Some(5.), Some(6.), Some(0.)]);
        let b = c.CreateSurfaceBrush().unwrap();
        assert_eq!([h!("Scale.X"), h!("Offset.Y")].map(|n| ler(&b.cast().unwrap(), n)), [Some(1.), Some(0.)]);
        for i in 0..200 {
            let (v, o) = visual();
            assert_eq!(onde(&o, h!("Scale.X"), Instant::now()), Some((1., 0.)), "um novo no lugar de outro");
            zoom(&v, None, i as f32 + 2., Duration::from_millis(1)).unwrap();
            std::thread::sleep(Duration::from_millis(2));
            assert_eq!(onde(&o, h!("Scale.X"), Instant::now()), Some((i as f32 + 2., 0.)));
        }
        assert!(CHAVES.with(|c| c.borrow().1.len()) <= 2);
        // Num dia de uso, ainda ao milésimo.
        let (v, o) = visual();
        let t = inicio() + Duration::from_secs(100_000);
        rastrear(&o, h!("Offset.X"), Curso::Mola(Animated::partindo(0., 0., 100., S, t)));
        let (x, _) = onde(&o, h!("Offset.X"), t + Duration::from_millis(50)).unwrap();
        assert!((x - S.sample(0., 0., 100., 0.05).0).abs() < 0.05, "{x}");
        drop(v);
    }

    /// Nenhuma mola nasce por fora: a que nascer sem o valor inicial derruba o dwm.exe.
    #[test]
    fn molas_so_por_aqui() {
        fn ver(d: &std::path::Path, achou: &mut Vec<String>) {
            for f in std::fs::read_dir(d).unwrap().flatten().map(|f| f.path()) {
                if f.is_dir() {
                    ver(&f, achou);
                } else if f.extension().is_some_and(|e| e == "rs") {
                    let n = std::fs::read_to_string(&f).unwrap().matches(concat!("CreateSpring", "ScalarAnimation()")).count();
                    achou.extend((n > 0).then(|| format!("{} {n}", f.file_name().unwrap().to_string_lossy())));
                }
            }
        }
        let mut v = Vec::new();
        ver(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut v);
        assert_eq!(v, ["vidro.rs 2"]);
    }
}
