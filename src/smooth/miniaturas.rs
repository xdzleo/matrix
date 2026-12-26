// Copiado do Smooth, de fursonek (https://github.com/fursonek/smooth), commit 70c336c: `crates/compose/src/thumbs.rs`
// Copyright (c) 2026 Smooth contributors. Licença: MIT OR Apache-2.0
// Modificado em 26/12/2026 para o Matrix: a versão do crate `windows`, o dispositivo criado antes, noutra thread,
// e as imagens que mudam de tamanho e de opacidade a cada quadro sem serem refeitas (a troca de aplicativo).
//! Live pictures of other windows, drawn by the window manager on top of everything else in ours.
use super::{rect, Rect};
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Foundation::Numerics::Matrix3x2;

type Shared = unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT;

/// Not in the documentation, but what the system's own window switcher is made of. Without it
/// the pictures still work, only their corners are square.
fn shared() -> Option<Shared> {
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(w!("dwmapi.dll")).ok()?, PCSTR(147 as _))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Shared>(f))
    }
}

struct Tree {
    dev: IDCompositionDesktopDevice,
    host: IDCompositionVisual2,
    _target: IDCompositionTarget,
}

/// Um dispositivo já criado, à espera da primeira prévia: criar o primeiro carrega as bibliotecas do
/// compositor, e quem pagava era a thread da janela. Ele serve a qualquer thread.
struct Ready(IDCompositionDesktopDevice);
unsafe impl Send for Ready {}
static READY: std::sync::Mutex<Option<Ready>> = std::sync::Mutex::new(None);

pub fn warm() {
    if READY.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        return;
    }
    if let Ok(dev) = unsafe { DCompositionCreateDevice2::<_, IDCompositionDesktopDevice>(None::<&IUnknown>) } {
        *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ready(dev));
    }
}

/// O mesmo, noutra thread, sem esperar.
pub fn warm_soon() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static GOING: AtomicBool = AtomicBool::new(false);
    if cfg!(test) || READY.try_lock().is_ok_and(|r| r.is_some()) || GOING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("matrix-compositor".into()).spawn(|| {
        warm();
        GOING.store(false, Ordering::Release);
    });
}

impl Tree {
    fn new(win: HWND) -> Option<Tree> {
        unsafe {
            (|| -> Result<Tree> {
                let ready = READY.lock().unwrap_or_else(|e| e.into_inner()).take().map(|r| r.0);
                let ready = ready.filter(|d| d.cast::<IDCompositionDevice>().and_then(|d| d.CheckDeviceState()).is_ok_and(|ok| ok.as_bool()));
                let dev = match ready {
                    Some(dev) => dev,
                    None => DCompositionCreateDevice2(None::<&IUnknown>)?,
                };
                let _target = dev.CreateTargetForHwnd(win, true)?;
                let host = dev.CreateVisual()?;
                _target.SetRoot(&host)?;
                Ok(Tree { dev, host, _target })
            })()
            .ok()
        }
    }
    fn valid(&self) -> bool {
        unsafe {
            match self.dev.cast::<IDCompositionDevice>() {
                Ok(d) => d.CheckDeviceState().is_ok_and(|ok| ok.as_bool()),
                Err(_) => true,
            }
        }
    }
}

/// Uma imagem: de que janela, em que lugar da nossa (em pixels), com que opacidade e que cantos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub source: isize,
    pub at: Rect,
    pub opacity: f32,
    pub radius: f32,
}

pub struct Thumbs {
    win: HWND,
    tree: Option<Tree>,
    shown: Vec<Pic>,
    /// The last list applied on the current tree, including windows DWM refused to register.
    wanted: Vec<Place>,
}

struct Pic {
    /// The place it was given.
    to: Place,
    /// The window's own size, in pixels.
    size: (f32, f32),
    id: isize,
    /// Only with rounded corners.
    page: Option<Page>,
}

struct Page {
    visual: IDCompositionVisual2,
    clip: IDCompositionRectangleClip,
    /// Só na que já ficou translúcida: ela custa ao compositor uma passada a mais.
    fade: Option<IDCompositionEffectGroup>,
    /// O raio e a opacidade que ela tem agora, na régua da janela de origem.
    now: (f32, f32),
}

#[derive(Debug, PartialEq)]
enum Recovery {
    /// Committed cleanly, or nothing needed DirectComposition.
    Done,
    /// Device failed on first try: drop it, build a fresh one, and try rounded thumbnails again.
    Rebuild,
    /// Still failing after a rebuild: drop it and fall back to plain DWM thumbnails.
    Plain,
}

fn after_commit(ok: bool, rebuilt: bool) -> Recovery {
    if ok {
        Recovery::Done
    } else if !rebuilt {
        Recovery::Rebuild
    } else {
        Recovery::Plain
    }
}

fn settled(tree_valid: bool, wanted: &[Place], list: &[Place]) -> bool {
    tree_valid && wanted == list
}

/// The part of its place that a picture of this size fills, and how much it is scaled by.
/// `still`: whole pixels, and never larger than the window itself.
fn fill(at: Rect, (w, h): (f32, f32), still: bool) -> (Rect, f32) {
    let k = (at.w / w).min(at.h / h);
    if !still {
        return (at.center(w * k, h * k), k);
    }
    let k = k.min(1.0);
    let q = at.center((w * k).round(), (h * k).round());
    (rect(q.x.round(), q.y.round(), q.w, q.h), k)
}

impl Thumbs {
    pub fn new(win: isize) -> Thumbs {
        Thumbs { win: HWND(win as _), tree: None, shown: vec![], wanted: vec![] }
    }
    /// Whether the composition device, if created, is still valid.
    pub fn healthy(&self) -> bool {
        self.tree.as_ref().is_none_or(Tree::valid)
    }
    fn tree(&mut self) -> Option<&Tree> {
        if !self.healthy() {
            self.tree = None;
        }
        if self.tree.is_none() {
            self.tree = Tree::new(self.win);
        }
        self.tree.as_ref()
    }
    /// Drop the composition device so the next preview builds a fresh one after a display or DWM reset.
    pub fn recover(&mut self) {
        self.clear();
        self.tree = None;
    }
    /// Show exactly these windows at these places, in pixels of our window. Each is fitted inside its place.
    pub fn show(&mut self, list: &[(isize, Rect)], radius: f32) {
        let list: Vec<Place> = list.iter().map(|&(source, at)| Place { source, at, opacity: 1.0, radius }).collect();
        self.update(&list, true);
    }
    /// O mesmo, para o que se mexe a cada quadro: sem arredondar o lugar para pixels inteiros (o
    /// cartão embaixo também não arredonda), e a janela pequena enche o lugar dela.
    pub fn animate(&mut self, list: &[Place]) {
        self.update(list, false);
    }
    #[cfg(test)]
    pub fn ids(&self) -> Vec<isize> {
        self.shown.iter().map(|p| p.id).collect()
    }
    /// O tamanho que o Windows dá agora e o que cada imagem usa.
    #[cfg(test)]
    pub fn source_sizes(&self) -> Vec<(Option<(i32, i32)>, (f32, f32), bool)> {
        self.shown.iter().map(|p| (unsafe { DwmQueryThumbnailSourceSize(p.id) }.ok().map(|s| (s.cx, s.cy)), p.size, p.page.is_some())).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }
    /// Tira tudo e solta a nossa janela: sem nada por cima, o quadro volta a ir direto para a tela.
    /// O dispositivo fica para a próxima vez.
    pub fn release(&mut self) {
        self.clear();
        if let Some(t) = self.tree.take() {
            let Tree { dev, host, _target } = t;
            drop((host, _target));
            if unsafe { dev.Commit() }.is_ok() {
                *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ready(dev));
            }
        }
    }
    fn update(&mut self, list: &[Place], still: bool) {
        if !self.healthy() {
            self.recover();
        }
        // A window that changed its own size needs a new picture.
        let grown = |p: &Pic| unsafe { DwmQueryThumbnailSourceSize(p.id) }.is_ok_and(|s| s.cx > 0 && s.cy > 0 && (s.cx as f32, s.cy as f32) != p.size);
        let stale: Vec<isize> = self.shown.iter().filter(|p| grown(p)).map(|p| p.to.source).collect();
        // Em movimento, a que o Windows recusou (acabou de nascer) é tentada de novo.
        let refused = !still && self.shown.len() < list.len();
        if stale.is_empty() && !refused && settled(true, &self.wanted, list) {
            return;
        }
        self.apply(list, &stale, still, true);
        let mut rebuilt = false;
        loop {
            let ok = self.tree.as_ref().is_none_or(|t| unsafe { t.dev.Commit() }.is_ok());
            match after_commit(ok, rebuilt) {
                Recovery::Done => break,
                Recovery::Rebuild => {
                    rebuilt = true;
                    self.recover();
                    self.apply(list, &[], still, true);
                }
                Recovery::Plain => {
                    self.recover();
                    self.apply(list, &[], still, false);
                    break;
                }
            }
        }
        self.wanted.clear();
        self.wanted.extend_from_slice(list);
    }
    fn apply(&mut self, list: &[Place], stale: &[isize], still: bool, rounded: bool) {
        let mut old = std::mem::take(&mut self.shown);
        for to in list {
            // Starting over makes it blink, so one that is already there is only moved.
            let pic = match old.iter().position(|p| p.to.source == to.source && !stale.contains(&to.source)) {
                Some(i) => {
                    let mut p = old.remove(i);
                    if p.to != *to {
                        p.to = *to;
                        p.put(self.tree.as_ref(), still);
                    }
                    Some(p)
                }
                None => self.add(*to, still, rounded),
            };
            self.shown.extend(pic);
        }
        for p in old {
            self.drop_pic(p);
        }
    }
    pub fn clear(&mut self) {
        self.wanted.clear();
        if self.shown.is_empty() {
            if !self.healthy() {
                self.tree = None;
            }
            return;
        }
        for p in std::mem::take(&mut self.shown) {
            self.drop_pic(p);
        }
        if let Some(t) = &self.tree {
            if !t.valid() || unsafe { t.dev.Commit() }.is_err() {
                self.tree = None;
            }
        }
    }
    fn drop_pic(&self, p: Pic) {
        unsafe {
            let _ = DwmUnregisterThumbnail(p.id);
            if let (Some(v), Some(t)) = (p.page, &self.tree) {
                let _ = t.host.RemoveVisual(&v.visual);
            }
        }
    }
    fn add(&mut self, to: Place, still: bool, rounded: bool) -> Option<Pic> {
        let win = self.win;
        let source = HWND(to.source as _);
        unsafe {
            let plain = DwmRegisterThumbnail(win, source).ok()?;
            let size = DwmQueryThumbnailSourceSize(plain).unwrap_or_default();
            if size.cx <= 0 || size.cy <= 0 {
                let _ = DwmUnregisterThumbnail(plain);
                return None;
            }
            let whole = RECT { left: 0, top: 0, right: size.cx, bottom: size.cy };
            let mut p = Pic { to, size: (size.cx as f32, size.cy as f32), id: plain, page: None };
            if rounded {
                if let (Some(f), Some(t)) = (shared(), self.tree()) {
                    const ENABLE_3D: u32 = 0x400_0000;
                    let q = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | ENABLE_3D,
                        rcDestination: whole,
                        rcSource: whole,
                        opacity: 255,
                        fVisible: true.into(),
                        ..Default::default()
                    };
                    let (mut v, mut id) = (std::ptr::null_mut(), 0isize);
                    if f(win, source, 2, &q, t.dev.as_raw(), &mut v, &mut id).is_ok() && !v.is_null() {
                        let v = IUnknown::from_raw(v);
                        if let Ok(page) = page(t, &v, p.size) {
                            let _ = DwmUnregisterThumbnail(plain);
                            (p.id, p.page) = (id, Some(page));
                            // Já no lugar dela quando entra na árvore.
                            p.put(Some(t), still);
                            if let Some(page) = &p.page {
                                let _ = t.host.AddVisual(&page.visual, false, None::<&IDCompositionVisual>);
                            }
                            return Some(p);
                        }
                        let _ = DwmUnregisterThumbnail(id);
                    }
                }
            }
            p.put(None, still);
            Some(p)
        }
    }
}

impl Pic {
    fn put(&mut self, tree: Option<&Tree>, still: bool) {
        let (q, k) = fill(self.to.at, self.size, still);
        let opacity = self.to.opacity.clamp(0.0, 1.0);
        unsafe {
            let _ = match &mut self.page {
                Some(v) => {
                    let _ = v.look(tree, self.to.radius / k.max(0.001), opacity);
                    v.visual.SetTransform2(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: q.x, M32: q.y })
                }
                None => {
                    let to = RECT { left: q.x.round() as i32, top: q.y.round() as i32, right: q.right().round() as i32, bottom: q.bottom().round() as i32 };
                    let p = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY,
                        rcDestination: to,
                        opacity: (opacity * 255.0).round() as u8,
                        fVisible: (opacity > 0.0).into(),
                        ..Default::default()
                    };
                    DwmUpdateThumbnailProperties(self.id, &p)
                }
            };
        }
    }
}

impl Page {
    unsafe fn look(&mut self, tree: Option<&Tree>, radius: f32, opacity: f32) -> Result<()> {
        if radius != self.now.0 {
            let (c, q) = (&self.clip, radius);
            c.SetTopLeftRadiusX2(q)?;
            c.SetTopLeftRadiusY2(q)?;
            c.SetTopRightRadiusX2(q)?;
            c.SetTopRightRadiusY2(q)?;
            c.SetBottomLeftRadiusX2(q)?;
            c.SetBottomLeftRadiusY2(q)?;
            c.SetBottomRightRadiusX2(q)?;
            c.SetBottomRightRadiusY2(q)?;
            self.now.0 = radius;
        }
        if opacity != self.now.1 {
            if self.fade.is_none() {
                let Some(t) = tree else { return Ok(()) };
                let g = t.dev.CreateEffectGroup()?;
                self.visual.SetEffect(&g)?;
                self.fade = Some(g);
            }
            if let Some(g) = &self.fade {
                g.SetOpacity2(opacity)?;
            }
            self.now.1 = opacity;
        }
        Ok(())
    }
}

/// The picture on a page of its own, cut to the window's size. Its place, corners and opacity come after.
fn page(t: &Tree, v: &IUnknown, size: (f32, f32)) -> Result<Page> {
    unsafe {
        let v: IDCompositionVisual2 = v.cast()?;
        let clip = t.dev.CreateRectangleClip()?;
        clip.SetLeft2(0.0)?;
        clip.SetTop2(0.0)?;
        clip.SetRight2(size.0)?;
        clip.SetBottom2(size.1)?;
        let visual = t.dev.CreateVisual()?;
        visual.SetClip(&clip)?;
        visual.AddVisual(&v, false, None::<&IDCompositionVisual>)?;
        Ok(Page { visual, clip, fade: None, now: (0.0, 1.0) })
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_failure_rebuilds_once_then_falls_back_to_plain() {
        assert_eq!(after_commit(true, false), Recovery::Done);
        assert_eq!(after_commit(true, true), Recovery::Done);
        assert_eq!(after_commit(false, false), Recovery::Rebuild);
        assert_eq!(after_commit(false, true), Recovery::Plain);
    }

    #[test]
    fn settled_list_requires_a_healthy_device_and_matching_targets() {
        let p = Place { source: 1, at: rect(0.0, 0.0, 100.0, 60.0), opacity: 1.0, radius: 4.0 };
        let (a, b) = ([p], [Place { source: 2, ..p }]);
        assert!(settled(true, &a, &a));
        assert!(!settled(false, &a, &a), "a lost device must rebuild even for the same list");
        assert!(!settled(true, &a, &b));
        assert!(!settled(true, &a, &[Place { opacity: 0.5, ..p }]), "a que só muda de opacidade também conta");
        assert!(!settled(true, &[], &a));
    }

    /// A imagem inteira, sem esticar, no meio do lugar dela.
    #[test]
    fn a_imagem_cabe_no_lugar_sem_esticar() {
        let (q, k) = fill(rect(100.0, 100.0, 400.0, 400.0), (1920.0, 1080.0), false);
        assert_eq!((q.x, q.y, q.w, q.h), (100.0, 187.5, 400.0, 225.0));
        assert!((k - 400.0 / 1920.0).abs() < 1e-6);
        // Parada, a janela pequena não cresce; em movimento, enche o cartão.
        assert_eq!(fill(rect(0.0, 0.0, 400.0, 400.0), (100.0, 50.0), true), (rect(150.0, 175.0, 100.0, 50.0), 1.0));
        assert_eq!(fill(rect(0.0, 0.0, 400.0, 400.0), (100.0, 50.0), false).1, 4.0);
    }
}
