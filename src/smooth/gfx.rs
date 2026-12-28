// Copiado do Smooth, de fursonek (https://github.com/fursonek/smooth), commit 70c336c: `crates/compose/src/gfx.rs`
// Copyright (c) 2026 Smooth contributors. Licença: MIT OR Apache-2.0
// Modificado em 26/12/2026 para o Matrix: sem as letras do DirectWrite (as da barra são as do Matrix)
//! Devices shared by the whole process, and surfaces to paint on.
use super::pincel::Painter;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::core::*;
use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Win32::Foundation::{HMODULE, POINT};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::WinRT::Composition::*;
use windows::UI::Composition::*;
use windows::Foundation::Numerics::{Matrix3x2, Vector2};

pub struct Gfx {
    pub compositor: Compositor,
    pub factory: ID2D1Factory1,
    device: RefCell<ID2D1Device>,
    d3d: RefCell<ID3D11Device>,
    surfaces: CompositionGraphicsDevice,
    /// Bumped when the graphics device is replaced; every surface must be painted again.
    generation: Cell<u64>,
}

/// Painting happens on the processor: a page is a few milliseconds of work, once, and every
/// movement after that belongs to the system compositor. A device on the graphics card paints no
/// faster and costs some 80 MB of driver memory, a dozen threads, and on laptops an awake card.
fn d3d_device() -> Result<ID3D11Device> {
    unsafe {
        let mut dev = None;
        let mut last = Error::empty();
        for kind in [D3D_DRIVER_TYPE_WARP, D3D_DRIVER_TYPE_HARDWARE] {
            match D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None) {
                Ok(()) => break,
                Err(e) => last = e,
            }
        }
        dev.ok_or(last)
    }
}

impl Gfx {
    /// The calling thread needs a dispatcher queue.
    pub fn new() -> Result<Rc<Gfx>> {
        unsafe {
            let compositor = Compositor::new()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d3d = d3d_device()?;
            let device = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let surfaces = compositor.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&device)?;
            Ok(Rc::new(Gfx { compositor, factory, device: RefCell::new(device), d3d: RefCell::new(d3d), surfaces, generation: Cell::new(1) }))
        }
    }
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }
    /// Call when the display changes or painting fails. Returns true when everything must be repainted.
    pub fn recover(&self) -> bool {
        unsafe {
            if self.d3d.borrow().GetDeviceRemovedReason().is_ok() {
                return false;
            }
            let made = (|| -> Result<()> {
                let d3d = d3d_device()?;
                let device = self.factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
                self.surfaces.cast::<ICompositionGraphicsDeviceInterop>()?.SetRenderingDevice(&device)?;
                *self.d3d.borrow_mut() = d3d;
                *self.device.borrow_mut() = device;
                Ok(())
            })();
            if made.is_ok() {
                self.generation.set(self.generation.get() + 1);
            }
            made.is_ok()
        }
    }
    /// Give back memory kept for speed; called when nothing is open.
    pub fn trim(&self) {
        unsafe {
            self.device.borrow().ClearResources(0);
            if let Ok(d) = self.d3d.borrow().cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }
    /// A mark after everything painted so far. The software rasterizer works on its own threads: with
    /// the processor busy, pages painted faster than it finishes pile up in memory without limit.
    pub fn mark(&self) -> Option<Mark> {
        unsafe {
            let d3d = self.d3d.borrow();
            let context = d3d.GetImmediateContext().ok()?;
            let mut q = None;
            d3d.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q)).ok()?;
            let q = q?;
            context.End(&q);
            context.Flush();
            Some(Mark { context, query: q })
        }
    }
    pub fn layer(self: &Rc<Self>) -> Result<Layer> {
        Ok(Layer {
            visual: self.compositor.CreateSpriteVisual()?,
            brush: self.compositor.CreateSurfaceBrush()?,
            gfx: self.clone(),
            surface: RefCell::new(None),
            size: Cell::new((0, 0)),
            painted: Cell::new(0),
        })
    }
}

pub struct Mark {
    context: ID3D11DeviceContext,
    query: ID3D11Query,
}

impl Mark {
    /// Everything before the mark is finished (or the device is gone, and nothing will be).
    pub fn done(&self) -> bool {
        let mut feito = 0i32;
        // The call answers S_FALSE while it is not: only the value tells.
        let r = unsafe { self.context.GetData(&self.query, Some(&mut feito as *mut _ as *mut _), 4, D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32) };
        r.is_err() || feito != 0
    }
}

/// A piece of painted content: one visual, one surface.
pub struct Layer {
    pub visual: SpriteVisual,
    brush: CompositionSurfaceBrush,
    gfx: Rc<Gfx>,
    surface: RefCell<Option<CompositionDrawingSurface>>,
    size: Cell<(i32, i32)>,
    painted: Cell<u64>,
}

impl Layer {
    /// Paint `w`×`h` DIPs at `scale`. The surface is reused while the size stays the same.
    pub fn paint(&self, w: f32, h: f32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let px = ((w * scale).ceil().max(1.0) as i32, (h * scale).ceil().max(1.0) as i32);
        unsafe {
            let mut slot = self.surface.borrow_mut();
            if slot.is_none() {
                let s = self.gfx.surfaces.CreateDrawingSurface(Size { Width: px.0 as f32, Height: px.1 as f32 }, DirectXPixelFormat::B8G8R8A8UIntNormalized, DirectXAlphaMode::Premultiplied)?;
                self.brush.SetSurface(&s)?;
                self.brush.SetStretch(CompositionStretch::None)?;
                self.brush.SetHorizontalAlignmentRatio(0.0)?;
                self.brush.SetVerticalAlignmentRatio(0.0)?;
                self.visual.SetBrush(&self.brush)?;
                *slot = Some(s);
                self.size.set(px);
            }
            let interop: ICompositionDrawingSurfaceInterop = slot.as_ref().unwrap().cast()?;
            if self.size.get() != px {
                interop.Resize(windows::Win32::Foundation::SIZE { cx: px.0, cy: px.1 })?;
                self.size.set(px);
            }
            self.visual.SetSize(Vector2 { X: px.0 as f32, Y: px.1 as f32 })?;
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = interop.BeginDraw(None, &mut at)?;
            dc.SetDpi(96.0, 96.0);
            let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: at.x as f32, M32: at.y as f32 };
            dc.SetTransform(&base);
            dc.Clear(None);
            draw(&mut Painter::new(&dc, &self.gfx, base, scale, (w, h)));
            interop.EndDraw()?;
            self.painted.set(self.gfx.generation());
            Ok(())
        }
    }
    /// Pixels that scale with the visual, for things that get magnified.
    pub fn stretch(&self) -> Result<()> {
        self.brush.SetStretch(CompositionStretch::Fill)
    }
    /// The device was replaced since this was painted.
    pub fn stale(&self) -> bool {
        self.painted.get() != self.gfx.generation()
    }
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.size.get().0 as usize * self.size.get().1 as usize * 4
    }
    pub fn brush(&self) -> &CompositionSurfaceBrush {
        &self.brush
    }
}
