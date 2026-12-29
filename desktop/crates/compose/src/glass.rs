//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use crate::effect::Effect;
use crate::gfx::Gfx;
pub use crate::ways::{go, put};
use crate::ways::{hold, nudge, slide};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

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
        let (reach, corner) = ((34.0 * scale).round(), (19.0 * scale).round());
        let inset = reach + corner;
        let n = (inset * 2.0) as u32 + 2;
        let px = shadow_pixels(n, reach, corner, strength);
        let layer = gfx.layer()?;
        layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
        layer.stretch()?;
        let nine = gfx.compositor.CreateNineGridBrush()?;
        nine.SetInsets(inset)?;
        nine.SetSource(&layer.brush())?;
        Ok(GlassStyle { backdrop, shadow: nine, shadow_reach: reach })
    }
}

/// Vertical offset, falloff radius in DIP, and peak opacity. Baking the
/// relative offsets here keeps the contact shadow close to the glass.
/// The maximum offset plus radius fits the existing 34 DIP texture border.
pub const SHADOW_LOBES: [(f32, f32, f32); 3] = [(2.5, 30.0, 0.22), (7.0, 21.0, 0.17), (1.4, 7.0, 0.085)];

/// The first two derivatives vanish at both ends. In particular there is
/// no hard alpha plateau extending several pixels below the silhouette.
pub fn coverage(d: f32, range: f32) -> f32 {
    let t = (0.5 - 0.5 * d / range).clamp(0.0, 1.0);
    t * t * t * (10.0 + t * (6.0 * t - 15.0))
}

fn shadow_pixels(n: u32, reach: f32, corner: f32, strength: f32) -> Vec<u8> {
    let half = n as f32 / 2.0;
    let edge = half - reach;
    let scale = reach / 34.0;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        let py = y as f32 + 0.5 - half;
        for x in 0..n {
            let qx = (x as f32 + 0.5 - half).abs() - edge + corner;
            let mut transmittance = 1.0;
            for (offset, radius, opacity) in SHADOW_LOBES {
                let qy = (py - offset * scale).abs() - edge + corner;
                let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
                transmittance *= 1.0 - strength * opacity * coverage(d, radius * scale);
            }
            let a = 1.0 - transmittance;
            // Premultiplied cool charcoal, not a solid black contour.
            out.extend_from_slice(&[(a * 23.0).round() as u8, (a * 14.0).round() as u8, (a * 9.0).round() as u8, (a * 255.0).round() as u8]);
        }
    }
    out
}

#[test]
fn shadow_is_soft_bounded_and_has_no_texture_seam() {
    for k in [1.0f32, 1.25, 1.5, 2.0] {
        let reach = (34.0 * k).round();
        let corner = (19.0 * k).round();
        let n = (2. * (reach + corner)) as usize + 2;
        let p = shadow_pixels(n as u32, reach, corner, 0.64);
        let alpha = |x: usize, y: usize| p[(y * n + x) * 4 + 3];
        for i in 0..n {
            assert_eq!(alpha(i, 0) + alpha(i, n - 1) + alpha(0, i) + alpha(n - 1, i), 0);
            assert_eq!(alpha(n / 2, i), alpha(n / 2 - 1, i));
        }
        let y = n - reach as usize;
        assert!(alpha(n / 2, y) > alpha(n / 2, n - 1 - y));
        assert!(alpha(n / 2, y) < 68);
        for i in y..n - 1 {
            let (a, b) = (alpha(n / 2, i), alpha(n / 2, i + 1));
            assert!(a >= b && a - b <= 7);
        }
        assert!(p.as_chunks::<4>().0.iter().all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]));
    }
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
    enhanced: Cell<bool>,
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
    /// What the backdrop, the tint and the rim are painted with, to be led over to other colours.
    solid: RefCell<Option<CompositionColorBrush>>,
    shades: RefCell<[Option<CompositionLinearGradientBrush>; 2]>,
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
            enhanced: Cell::new(false),
            content,
            above,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            lifted: Cell::new(0.0),
            fade_until: Cell::new(None),
            frost: RefCell::new(None),
            solid: RefCell::new(None),
            shades: Default::default(),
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
    fn expr(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(e)?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        Ok(x)
    }

    /// A gradient of these colours. If there is one with as many already, its colours turn into them.
    fn shade(&self, which: usize, stops: &[(f32, Color)], time: Duration) -> Result<CompositionLinearGradientBrush> {
        let c = &self.gfx.compositor;
        let mut slot = self.shades.borrow_mut();
        if let Some(b) = slot[which].as_ref().filter(|b| b.ColorStops().and_then(|s| s.Size()).is_ok_and(|n| n as usize == stops.len())) {
            for (s, (at, col)) in b.ColorStops()?.into_iter().zip(stops) {
                s.SetOffset(*at)?;
                tone(&s, *col, time)?;
            }
            return Ok(b.clone());
        }
        let b = c.CreateLinearGradientBrush()?;
        for (at, col) in stops {
            b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(*at, ui_color(*col))?)?;
        }
        Ok(slot[which].insert(b).clone())
    }
    fn plain(&self, col: Color, time: Duration) -> Result<CompositionColorBrush> {
        let mut slot = self.solid.borrow_mut();
        if let Some(b) = slot.as_ref() {
            tone(b, col, time)?;
            return Ok(b.clone());
        }
        Ok(slot.insert(self.gfx.compositor.CreateColorBrushWithColor(ui_color(col))?).clone())
    }

    /// Glass that is there already takes `time` to change its colours.
    pub fn style(&self, s: &GlassStyle, p: &Palette, pro: bool, lens: Option<&CompositionPropertySet>, time: Duration) -> Result<()> {
        let c = &self.gfx.compositor;
        match &s.backdrop {
            Backdrop::Live => {
                if let Ok(behind) = c.CreateHostBackdropBrush() {
                    // Raw blur washes colours out; put some life back.
                    let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
                    let fx = Effect::saturation(src.cast::<IGraphicsEffectSource>()?, if p.dark { 1.55 } else { 1.35 });
                    let brush = if pro {
                        c.CreateEffectFactory(&Effect::lens(fx.cast()?)).and_then(|f| f.CreateBrush()).or_else(|_| c.CreateEffectFactory(&fx)?.CreateBrush())?
                    } else {
                        c.CreateEffectFactory(&fx)?.CreateBrush()?
                    };
                    brush.SetSourceParameter(h!("behind"), &behind)?;
                    self.backdrop.SetBrush(&brush)?;
                } else {
                    self.backdrop.SetBrush(&self.plain(p.solid, time)?)?;
                }
            }
            Backdrop::Wallpaper(b) => self.backdrop.SetBrush(b)?,
            Backdrop::Solid => self.backdrop.SetBrush(&self.plain(p.solid, time)?)?,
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
        self.backdrop.StopAnimation(h!("CenterPoint"))?;
        self.backdrop.SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 })?;
        // The wallpaper is drawn as if the sprite were the whole screen.
        let expr = |e: &HSTRING| self.expr(e);
        if let Backdrop::Wallpaper(_) = s.backdrop {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetOffset(Vector3::default())?;
            self.backdrop.SetSize(self.rim.Size()?)?;
            if pro {
                self.backdrop.StartAnimation(h!("CenterPoint"), &expr(h!("Vector3(g.px + g.w * (0.5 - g.ax), g.py + g.h * (0.5 - g.ay), 0)"))?)?;
                self.backdrop.SetScale(Vector3 { X: 1.018, Y: 1.032, Z: 1.0 })?;
            }
        } else {
            self.backdrop.StartAnimation(h!("Offset"), &expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w, g.h)"))?)?;
        }
        let enhanced = pro && !matches!(s.backdrop, Backdrop::Solid);
        let (top, bottom) = p.tint;
        let tint = if enhanced {
            // A specular shoulder and a cool reflected lower lip share the existing tint pass.
            let light = if p.dark { 0.115 } else { 0.24 };
            self.shade(0, &[(0.0, top.mix(Color::WHITE, light)), (0.085, top), (0.66, top.mix(bottom, 0.68)), (0.94, bottom.mix(Color::BLACK, 0.045)), (1.0, bottom.mix(p.accent, 0.09))], time)?
        } else {
            self.shade(0, &[(0.0, top), (1.0, bottom)], time)?
        };
        tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        self.tint.SetBrush(&tint)?;

        self.enhanced.set(enhanced);
        let rim = if enhanced {
            // Grazing light on the upper edge and a smaller reflection of the desktop accent below.
            let edge = p.rim.mix(p.accent, 0.32);
            let stops = [(0.0, p.rim.alpha((p.rim.a * 2.3).min(1.0))), (0.28, p.rim.alpha(p.rim.a * 0.95)), (0.72, p.rim.alpha(p.rim.a * 0.24)), (1.0, edge.alpha(p.rim.a * 0.78))];
            self.shade(1, &stops, time)?
        } else {
            self.shade(1, &[(0.0, p.rim), (1.0, p.rim.alpha(p.rim.a * 0.3))], time)?
        };
        rim.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        rim.StopAnimation(h!("EndPoint"))?;
        rim.SetEndPoint(if enhanced { Vector2 { X: 0.32, Y: 1.0 } } else { Vector2 { X: 0.0, Y: 1.0 } })?;
        if enhanced {
            // Re-use the icon lens signal. The glint shifts across the rim on the compositor
            // without a second pointer handler, blur pass, timer, or per-frame paint.
            if let Some(lens) = lens {
                let shine = self.expr(h!("Vector2(0.32 + 0.65 * l.k * (0.5 - Min(1, Max(0, l.x / Max(g.w, 1)))), 1)"))?;
                shine.SetReferenceParameter(h!("l"), lens)?;
                rim.StartAnimation(h!("EndPoint"), &shine)?;
            }
        }
        let opacity = if enhanced && self.lifted.get() == 0.0 { 0.7 } else { 1.0 };
        fade(&self.rim, None, opacity, Duration::ZERO, Duration::ZERO)?;
        self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&rim)?;

        self.shadow.SetBrush(&s.shadow)?;
        let r = s.shadow_reach;
        self.shadow.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {r}, g.py - g.h * g.ay - {r}, 0)")))?)?;
        self.shadow.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {}, g.h + {})", r * 2.0, r * 2.0)))?)
    }

    pub fn resize_overlay(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.rim.SetSize(s)?;
        self.content.Parent()?.cast::<Visual>()?.SetSize(s)
    }

    /// Tie content of size `w`×`h` to the resting point: while the glass grows from its bottom
    /// edge the content stays on that edge and is only uncovered. `off` says how far it is from there.
    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32, off: &Shift, center_y: bool) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        // A short strip stays on the optical centreline as its host glass
        // grows into a panel or rolls back. This follows the presented size,
        // rather than a layout target that may change half way through.
        let align = if center_y { format!("g.py + (g.h - {h}) * 0.5") } else { format!("g.py - {h} * g.ay") };
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax + s.x, {align} + s.y, 0)")))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        x.SetReferenceParameter(h!("s"), &off.0)?;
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
            a.go(now, target[i], spring);
            go(&self.props, NAMES[i], None, target[i], spring, Duration::ZERO)?;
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
        // It gives way towards its own middle, even when it has never popped in.
        let (x, y) = self.target().rect.center_point();
        self.root.SetCenterPoint(Vector3 { X: x, Y: y, Z: 0.0 })?;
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
        // It comes back around the same point, wherever it may be heading by then.
        if down {
            let r = self.target().rect;
            self.root.SetCenterPoint(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 })?;
        }
        scale(&self.root, None, if down { 0.955 } else { 1.0 }, on, Duration::ZERO)
    }
    /// Rise towards the pointer by `dy` pixels; 0 to lie down again.
    pub fn lift(&self, dy: f32, on: Option<Spring>) -> Result<()> {
        if self.lifted.replace(dy) == dy {
            return Ok(());
        }
        if self.enhanced.get() {
            let time = on.map_or(Duration::ZERO, |s| s.period() * 4);
            fade(&self.rim, None, if dy == 0.0 { 0.7 } else { 1.0 }, time, Duration::ZERO)?;
        }
        go(&self.root, h!("Offset.Y"), None, dy, on, Duration::ZERO)
    }
    /// The point that stays while the glass grows, for expressions about it.
    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(h!("Vector3(g.px, g.py, 0)"))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("CenterPoint"), &x)
    }
    /// A line along its edge, this far inside of it, wherever it goes.
    pub(crate) fn along(&self, line: &CompositionRoundedRectangleGeometry, inside: f32) -> Result<()> {
        let i = inside;
        line.StartAnimation(h!("Offset"), &self.expr(&HSTRING::from(format!("Vector2(g.px - g.w * g.ax + {i}, g.py - g.h * g.ay + {i})")))?)?;
        line.StartAnimation(h!("Size"), &self.expr(&HSTRING::from(format!("Vector2(Max(g.w - {}, 0), Max(g.h - {}, 0))", i * 2.0, i * 2.0)))?)?;
        line.StartAnimation(h!("CornerRadius"), &self.expr(&HSTRING::from(format!("Vector2(Max(Min(g.r, g.h / 2) - {i}, 0), Max(Min(g.r, g.h / 2) - {i}, 0))")))?)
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
    /// Preserve the compositor's current scale, pivot and opacity when dismissal is interrupted.
    pub fn resume_pop(&self, time: Duration) -> Result<()> {
        self.fade_until.set(None);
        self.visible.set(true);
        fade(&self.root, None, 1.0, time, Duration::ZERO)?;
        zoom(&self.root, None, 1.0, time)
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
    /// Go without giving way as well: it folds up on its own, and only the little that is left of it
    /// after `wait` fades.
    pub fn fade_out(&self, wait: Duration, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.visible.set(false);
        self.fade_until.set(Some(Instant::now() + wait + time));
        fade(&self.root, None, 0.0, time, wait)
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

/// A way that content still has to go. When its size changes, it is tied to another place, and this
/// keeps it from jumping there: it starts out as large as the difference and shrinks to nothing.
pub struct Shift(CompositionPropertySet);
impl Shift {
    pub fn new(gfx: &Gfx) -> Result<Shift> {
        let props = gfx.compositor.CreatePropertySet()?;
        props.InsertScalar(h!("x"), 0.0)?;
        props.InsertScalar(h!("y"), 0.0)?;
        Ok(Shift(props))
    }
    /// The place it is tied to has just moved by `(-x, -y)`.
    pub fn catch(&self, x: f32, y: f32, spring: Option<Spring>) -> Result<()> {
        for (by, name) in [(x, h!("x")), (y, h!("y"))] {
            if by != 0.0 && spring.is_some() {
                nudge(&self.0, name, by)?;
            }
            go(&self.0, name, None, 0.0, spring, Duration::ZERO)?;
        }
        Ok(())
    }
}

/// Lead a colour over to another one.
pub fn tone(o: &impl Interface, to: Color, time: Duration) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let c = o.Compositor()?;
    let a = c.CreateColorKeyFrameAnimation()?;
    // Straight to the other colour. Left to itself it goes around the colour wheel, and blue turns grey by way of pink.
    a.SetInterpolationColorSpace(CompositionColorSpace::Rgb)?;
    a.InsertKeyFrameWithEasingFunction(1.0, ui_color(to), &soft(&c)?)?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    o.StartAnimation(h!("Color"), &a)
}

pub fn fade(v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    if time.is_zero() {
        v.SetOpacity(to)?;
        return hold(&v, h!("Opacity"), to);
    }
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &soft(&c)?)?;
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
    SIDES.iter().try_for_each(|n| slide(v, n, from, to, time))
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// For what fades or changes its colour. With a quick start half of that would be over within one
/// frame, and it would look like a cut.
pub fn soft(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.36, Y: 0.0 }, Vector2 { X: 0.4, Y: 1.0 })
}
/// Quick start, long soft landing.
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 1.0 }, Vector2 { X: 0.3, Y: 1.0 })
}
