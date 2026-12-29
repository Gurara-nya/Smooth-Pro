//! Devices shared by the whole process, and surfaces to paint on.
use crate::effect::Effect;
use crate::glass::{soft, span};
use crate::painter::{Mark, Painter, Shared};
use smooth_shapes::Rect;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Win32::Foundation::{HMODULE, POINT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{IDCompositionDevice2, IDCompositionSurface};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::WinRT::Composition::*;
use windows::UI::Composition::*;
use windows_numerics::{Matrix3x2, Vector2};

pub struct Gfx {
    pub compositor: Compositor,
    pub factory: ID2D1Factory1,
    device: RefCell<ID2D1Device>,
    d3d: RefCell<ID3D11Device>,
    surfaces: CompositionGraphicsDevice,
    pub shared: Rc<Shared>,
    /// Bumped when the graphics device is replaced; every surface must be painted again.
    generation: Cell<u64>,
    /// Paints nothing; whoever only wants to know what there would be to paint draws on it.
    silent: RefCell<Option<ID2D1DeviceContext>>,
    mixer: OnceCell<CompositionEffectFactory>,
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
            Ok(Rc::new(Gfx {
                compositor,
                shared: Rc::new(Shared::new(&factory)?),
                factory,
                device: RefCell::new(device),
                d3d: RefCell::new(d3d),
                surfaces,
                generation: Cell::new(1),
                silent: Default::default(),
                mixer: OnceCell::new(),
            }))
        }
    }
    /// Only what is needed to measure text.
    pub fn fonts() -> Result<Shared> {
        unsafe { Shared::new(&D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?) }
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
                *self.silent.borrow_mut() = None;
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
    pub fn layer(self: &Rc<Self>) -> Result<Layer> {
        Ok(Layer {
            visual: self.compositor.CreateSpriteVisual()?,
            brush: RefCell::new(self.compositor.CreateSurfaceBrush()?),
            gfx: self.clone(),
            shown: RefCell::new(None),
            turn: RefCell::new(None),
            fill: Cell::new(false),
        })
    }
    /// A picture for the window manager's own tree. The pixels are premultiplied BGRA.
    pub(crate) fn sheet(&self, dev: &IDCompositionDevice2, (w, h): (u32, u32), bgra: &[u8]) -> Result<IDCompositionSurface> {
        assert_eq!(bgra.len(), (w * h * 4) as usize);
        unsafe {
            let s = dev.CreateSurfaceFactory(&*self.device.borrow())?.CreateSurface(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = s.BeginDraw(None, &mut at)?;
            let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
            let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
            let drawn = dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(bgra.as_ptr() as _), w * 4, &props).map(|b| {
                dc.SetTransform(&Matrix3x2::translation(at.x as f32, at.y as f32));
                dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
                dc.DrawBitmap(&b, None, 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
            });
            s.EndDraw()?;
            drawn.map(|_| s)
        }
    }
    /// Find out what a picture would be like without painting it. Only what lies in `seen` counts.
    pub fn look(&self, size: (f32, f32), scale: f32, seen: Rect, draw: impl FnOnce(&mut Painter)) -> Result<Mark> {
        let dc = self.silent.borrow().clone();
        let dc = match dc {
            Some(dc) => dc,
            None => {
                let dc = unsafe { self.device.borrow().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)? };
                self.silent.borrow_mut().insert(dc).clone()
            }
        };
        let mut p = Painter::mute(&dc, self, scale, size, seen);
        draw(&mut p);
        Ok(p.mark())
    }
    /// A brush that shows `a` at first and can turn into `b`.
    fn mix(&self, a: &CompositionSurfaceBrush, b: &CompositionSurfaceBrush) -> Result<CompositionEffectBrush> {
        if self.mixer.get().is_none() {
            let from = |n: &HSTRING| CompositionEffectSourceParameter::Create(n)?.cast();
            let names: windows_collections::IIterable<HSTRING> = vec![HSTRING::from("mix.Weight")].into();
            let made = self.compositor.CreateEffectFactoryWithProperties(&Effect::mix(from(h!("a"))?, from(h!("b"))?), &names)?;
            let _ = self.mixer.set(made);
        }
        let mix = self.mixer.get().unwrap().CreateBrush()?;
        mix.SetSourceParameter(h!("a"), a)?;
        mix.SetSourceParameter(h!("b"), b)?;
        Ok(mix)
    }
    /// Paint into memory instead of on screen. Pixels are premultiplied BGRA.
    pub fn offscreen(&self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<Vec<u8>> {
        unsafe {
            let dc = self.device.borrow().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
            let mut props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
            let size = D2D_SIZE_U { width: w, height: h };
            let target = dc.CreateBitmap(size, None, 0, &props)?;
            props.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let read = dc.CreateBitmap(size, None, 0, &props)?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.Clear(None);
            let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 };
            draw(&mut Painter::new(&dc, self, base, scale, (w as f32 / scale, h as f32 / scale)));
            dc.EndDraw(None, None)?;
            read.CopyFromBitmap(None, &target, None)?;
            let m = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                out.extend_from_slice(std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), w as usize * 4));
            }
            read.Unmap()?;
            Ok(out)
        }
    }
}

/// How long the compositor may lag behind what was asked of it.
const LAG: Duration = Duration::from_millis(40);

/// One painted picture, and by which device.
struct Picture {
    surface: CompositionDrawingSurface,
    px: (i32, i32),
    generation: u64,
}

/// One picture turning into another.
struct Turn {
    since: Instant,
    time: Duration,
    brush: CompositionSurfaceBrush,
    to: Picture,
    /// Painted in the meantime; it comes after this one.
    next: Option<(Picture, Duration)>,
}

/// A piece of painted content. Painted again it can turn from one picture into the other, and
/// what is the same in both does not even flicker on the way.
pub struct Layer {
    pub visual: SpriteVisual,
    brush: RefCell<CompositionSurfaceBrush>,
    gfx: Rc<Gfx>,
    shown: RefCell<Option<Picture>>,
    turn: RefCell<Option<Turn>>,
    /// The picture takes the size of the visual, not the other way round.
    fill: Cell<bool>,
}

impl Layer {
    /// Paint `w`×`h` DIPs at `scale`, at once. The surface is reused while the size stays the same.
    pub fn paint(&self, w: f32, h: f32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        // Whatever it was about to turn into is out of date.
        self.turn.replace(None);
        let old = self.shown.take();
        let fresh = old.is_none();
        let p = self.picture(old, w, h, scale, draw)?;
        if fresh {
            self.brush.borrow().SetSurface(&p.surface)?;
            self.lie(&self.brush.borrow())?;
        }
        self.visual.SetBrush(&*self.brush.borrow())?;
        if !self.fill.get() {
            self.visual.SetSize(Vector2 { X: p.px.0 as f32, Y: p.px.1 as f32 })?;
        }
        self.shown.replace(Some(p));
        Ok(())
    }
    /// Paint it anew and let the picture that is there turn into this one within `time`.
    pub fn turn(&self, w: f32, h: f32, scale: f32, time: Duration, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        if time.is_zero() || self.stale() {
            return self.paint(w, h, scale, draw);
        }
        let p = self.picture(None, w, h, scale, draw)?;
        if let Some(t) = self.turn.borrow_mut().as_mut() {
            t.next = Some((p, time));
            return Ok(());
        }
        self.start(p, time, Instant::now())
    }
    fn start(&self, to: Picture, time: Duration, now: Instant) -> Result<()> {
        let c = &self.gfx.compositor;
        let brush = c.CreateSurfaceBrushWithSurface(&to.surface)?;
        self.lie(&brush)?;
        let mix = self.gfx.mix(&self.brush.borrow(), &brush)?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(0.0, 0.0)?;
        a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &soft(c)?)?;
        a.SetDuration(span(time))?;
        mix.Properties()?.StartAnimation(h!("mix.Weight"), &a)?;
        self.visual.SetBrush(&mix)?;
        if !self.fill.get() {
            // Both have to fit in while it lasts.
            let was = self.shown.borrow().as_ref().map_or((0, 0), |p| p.px);
            self.visual.SetSize(Vector2 { X: was.0.max(to.px.0) as f32, Y: was.1.max(to.px.1) as f32 })?;
        }
        self.turn.replace(Some(Turn { since: now, time, brush, to, next: None }));
        Ok(())
    }
    /// Finish what has been turning. Returns when to call again.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        let mut turn = self.turn.borrow_mut();
        let Some(t) = turn.as_ref() else { return Ok(None) };
        // When another one is waiting, almost there is near enough.
        let end = t.since + if t.next.is_some() { t.time.mul_f32(0.75) + LAG / 2 } else { t.time + LAG };
        if now < end {
            return Ok(Some(end));
        }
        let t = turn.take().unwrap();
        drop(turn);
        self.brush.replace(t.brush);
        let px = t.to.px;
        self.shown.replace(Some(t.to));
        if let Some((p, time)) = t.next {
            self.start(p, time, now)?;
            return Ok(Some(now + time + LAG));
        }
        self.visual.SetBrush(&*self.brush.borrow())?;
        if !self.fill.get() {
            self.visual.SetSize(Vector2 { X: px.0 as f32, Y: px.1 as f32 })?;
        }
        Ok(None)
    }
    /// Where a surface lies in its visual.
    fn lie(&self, b: &CompositionSurfaceBrush) -> Result<()> {
        b.SetStretch(if self.fill.get() { CompositionStretch::Fill } else { CompositionStretch::None })?;
        b.SetHorizontalAlignmentRatio(0.0)?;
        b.SetVerticalAlignmentRatio(0.0)
    }
    fn picture(&self, old: Option<Picture>, w: f32, h: f32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<Picture> {
        let px = ((w * scale).ceil().max(1.0) as i32, (h * scale).ceil().max(1.0) as i32);
        unsafe {
            let mut p = match old {
                Some(p) => p,
                None => Picture {
                    surface: self.gfx.surfaces.CreateDrawingSurface(Size { Width: px.0 as f32, Height: px.1 as f32 }, DirectXPixelFormat::B8G8R8A8UIntNormalized, DirectXAlphaMode::Premultiplied)?,
                    px,
                    generation: 0,
                },
            };
            let interop: ICompositionDrawingSurfaceInterop = p.surface.cast()?;
            if p.px != px {
                interop.Resize(windows::Win32::Foundation::SIZE { cx: px.0, cy: px.1 })?;
                p.px = px;
            }
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = interop.BeginDraw(None, &mut at)?;
            dc.SetDpi(96.0, 96.0);
            let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: at.x as f32, M32: at.y as f32 };
            dc.SetTransform(&base);
            dc.Clear(None);
            draw(&mut Painter::new(&dc, &self.gfx, base, scale, (w, h)));
            interop.EndDraw()?;
            p.generation = self.gfx.generation();
            Ok(p)
        }
    }
    /// Pixels that scale with the visual, for things that get magnified.
    pub fn stretch(&self) -> Result<()> {
        self.fill.set(true);
        self.brush.borrow().SetStretch(CompositionStretch::Fill)
    }
    /// Nothing is painted yet, or the device was replaced since.
    pub fn stale(&self) -> bool {
        self.shown.borrow().as_ref().is_none_or(|p| p.generation != self.gfx.generation())
    }
    /// The picture it shows now, or is turning away from.
    pub fn brush(&self) -> CompositionSurfaceBrush {
        self.brush.borrow().clone()
    }
}
