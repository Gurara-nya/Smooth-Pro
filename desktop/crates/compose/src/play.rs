//! What makes the bar feel alive: coming out from under the pointer, icons that give way and hop,
//! light spreading from a click. All of it runs in the compositor. Sizes are physical pixels.
use crate::glass::{fade, go, scale, span, ui_color, Glass};
use crate::ways::{push, trip};
use crate::{Bitmap, Gfx, Painter};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::Color;
use smooth_shapes::Rect;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// A single compositor signal drives position, size and opacity together. No per-frame CPU work.
pub struct Carrier {
    pub visual: ContainerVisual,
    props: CompositionPropertySet,
    progress: RefCell<Animated>,
    travel: f32,
    pulse: RefCell<Animated>,
}

impl Carrier {
    pub fn new(gfx: &Gfx, glass: &Glass, travel: f32, visible: bool, work: bool) -> Result<Carrier> {
        let c = &gfx.compositor;
        let visual = c.CreateContainerVisual()?;
        visual.Children()?.InsertAtTop(&glass.root)?;
        glass.rest(&visual.cast()?)?;
        let props = c.CreatePropertySet()?;
        let initial = if visible { 1.0 } else { 0.0 };
        props.InsertScalar(h!("progress"), initial)?;
        props.InsertScalar(h!("travel"), travel)?;
        let bind = |key: &HSTRING, formula: &HSTRING| -> Result<()> {
            let a = c.CreateExpressionAnimationWithExpression(formula)?;
            a.SetReferenceParameter(h!("bar"), &props)?;
            visual.StartAnimation(key, &a)
        };
        // Stay opaque over most of the visible travel. At 5% only the shadow may still be on screen.
        if work {
            props.InsertScalar(h!("kick"), 0.0)?;
            // One signal for the glass, rim, shadow and content. No layout change.
            bind(h!("Offset.Y"), h!("bar.travel * (1 - bar.progress - 0.19 * bar.kick * bar.progress)"))?;
            bind(h!("Scale"), h!("Vector3(0.98 + 0.02 * bar.progress + 0.029 * bar.kick, 0.96 + 0.04 * bar.progress - 0.18 * bar.progress * (1 - bar.progress) + 0.115 * bar.kick, 1)"))?;
        } else {
            bind(h!("Offset.Y"), h!("bar.travel * (1 - bar.progress)"))?;
            bind(h!("Scale"), h!("Vector3(0.98 + 0.02 * bar.progress, 0.96 + 0.04 * bar.progress - 0.18 * bar.progress * (1 - bar.progress), 1)"))?;
        }
        bind(h!("Opacity"), h!("Min(1, Max(0, (bar.progress - 0.05) * 1.85))"))?;
        Ok(Carrier { visual, props, travel, progress: RefCell::new(Animated::new(initial)), pulse: RefCell::new(Animated::new(0.0)) })
    }
    pub fn signal(&self, s: Spring, strength: f32, now: Instant) -> Result<()> {
        let mut pulse = self.pulse.borrow_mut();
        // As much more as it takes on top of what it already does.
        let was = pulse.at(now).1;
        push(&self.props, h!("kick"), pulse.impulse(now, s, strength) - was, s)
    }
    /// How far a place in it, so far from its anchor, is moved by a signal of full strength.
    pub fn reach(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (x * 0.029, y * 0.115 - self.travel * 0.19)
    }
    // A pin may switch rows while its former row is still sliding away.
    pub fn reanchor(&mut self, travel: f32, show: bool, spring: Option<Spring>, now: Instant) -> Result<()> {
        if self.travel != travel {
            go(&self.props, h!("travel"), None, travel, spring, Duration::ZERO)?;
            self.travel = travel;
        }
        if (self.progress.borrow().target() > 0.5) != show {
            self.slide(show, spring, now)?;
        }
        Ok(())
    }
    pub fn hidden(&self, now: Instant) -> bool {
        self.progress.borrow().value(now) <= 0.05
    }

    /// Turned around half way it goes on from where it is, as fast as it was.
    pub fn slide(&self, show: bool, spring: Option<Spring>, now: Instant) -> Result<()> {
        let target = if show { 1.0 } else { 0.0 };
        self.progress.borrow_mut().go(now, target, spring);
        go(&self.props, h!("progress"), None, target, spring, Duration::ZERO)
    }
}

/// Leave the ground and land again, `up` pixels high, squashed a little on both occasions.
/// The centre point of the visual is where it stands.
pub fn hop(v: &Visual, up: f32, time: Duration) -> Result<()> {
    if time.is_zero() {
        return Ok(());
    }
    let c = v.Compositor()?;
    let rise = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.2, Y: 0.75 }, Vector2 { X: 0.45, Y: 1.0 })?;
    let fall = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.55, Y: 0.0 }, Vector2 { X: 0.8, Y: 0.25 })?;
    trip(v, h!("Offset.Y"), &[(0.08, 0.0, &fall), (0.36, -up, &rise), (0.64, 0.0, &fall), (0.80, -up * 0.16, &rise), (1.0, 0.0, &fall)], time)?;
    trip(v, h!("Scale.X"), &[(0.08, 0.08, &fall), (0.24, -0.05, &rise), (0.60, -0.02, &fall), (0.70, 0.10, &rise), (1.0, 0.0, &rise)], time)?;
    trip(v, h!("Scale.Y"), &[(0.08, -0.12, &fall), (0.24, 0.07, &rise), (0.60, 0.02, &fall), (0.70, -0.12, &rise), (1.0, 0.0, &rise)], time)
}
/// Sink by about `down` pixels and come back up: what it stands for went away.
pub fn dip(v: &Visual, down: f32, on: Option<Spring>) -> Result<()> {
    let Some(s) = on else { return Ok(()) };
    push(v, h!("Offset.Y"), down * s.omega * 1.7, s)?;
    scale(v, None, 1.0, on, Duration::ZERO)
}

/// Round light, fading towards its rim.
fn light(c: &Compositor, col: Color) -> Result<CompositionRadialGradientBrush> {
    let b = c.CreateRadialGradientBrush()?;
    for (at, k) in [(0.0, 1.0), (0.35, 0.62), (0.7, 0.18), (1.0, 0.0)] {
        b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col.alpha(col.a * k)))?)?;
    }
    Ok(b)
}

/// Something in the air above everything else, with its shadow. `w` and `h` as they are on the screen.
fn afloat(gfx: &Rc<Gfx>, w: f32, h: f32, k: f32, draw: impl Fn(&mut Painter)) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let l = gfx.layer()?;
    l.paint(w / k, h / k, k, draw)?;
    let shadow = c.CreateDropShadow()?;
    shadow.SetMask(&l.brush())?;
    shadow.SetBlurRadius(26.0 * k)?;
    shadow.SetOffset(Vector3 { X: 0.0, Y: 8.0 * k, Z: 0.0 })?;
    shadow.SetOpacity(0.45)?;
    l.visual.SetShadow(&shadow)?;
    let v = c.CreateContainerVisual()?;
    v.Children()?.InsertAtTop(&l.visual)?;
    Ok(v)
}

/// What hangs on the pointer while it is dragged. It leans back from the way it goes.
pub struct Held {
    /// Its origin is the pointer.
    pub root: ContainerVisual,
    body: ContainerVisual,
}
impl Held {
    /// `grip` is the place in the picture the pointer has it by.
    pub fn new(gfx: &Rc<Gfx>, b: &Bitmap, (w, h): (f32, f32), grip: (f32, f32), k: f32, spring: Option<Spring>) -> Result<Held> {
        let body = afloat(gfx, w, h, k, |p| p.image(b, p.area(), 0.0, 1.0))?;
        body.SetCenterPoint(Vector3 { X: grip.0, Y: grip.1, Z: 0.0 })?;
        body.SetOffset(Vector3 { X: -grip.0, Y: -grip.1, Z: 0.0 })?;
        // The place below it can still be made out.
        body.SetOpacity(0.92)?;
        if spring.is_some() {
            scale(&body, Some(1.18), 1.0, spring, Duration::ZERO)?;
        }
        let root = gfx.compositor.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&body)?;
        Ok(Held { root, body })
    }
    pub fn at(&self, x: f32, y: f32) -> Result<()> {
        self.root.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })
    }
    pub fn lean(&self, degrees: f32, spring: Option<Spring>) -> Result<()> {
        go(&self.body, h!("RotationAngleInDegrees"), None, degrees, spring, Duration::ZERO)
    }
    /// It goes into what it was dropped on.
    pub fn leave(&self, spring: Option<Spring>, time: Duration) -> Result<()> {
        scale(&self.body, None, 0.35, spring, Duration::ZERO)?;
        fade(&self.body, None, 0.0, time, Duration::ZERO)
    }
}

/// The two control points of an easing curve.
pub(crate) type Ease = [(f32, f32); 2];
/// How something flies into an island: first it pops up where it starts, for this share of the time.
pub(crate) const POP: f32 = 0.24;
pub(crate) const POP_EASE: Ease = [(0.2, 0.9), (0.3, 1.0)];
/// The way starts slowly and ends fast on one axis, the other way round on the other: a curve. Up and
/// down it takes a little run first.
pub(crate) const SIDE_EASE: Ease = [(0.5, 0.0), (0.3, 1.0)];
pub(crate) const DOWN_EASE: Ease = [(0.6, -0.12), (0.45, 1.0)];
/// How small it is when it pops up.
pub(crate) const BUD: f32 = 0.7;

/// A picture that flies from one place to another and shrinks on the way. `from` and `to` have the
/// same shape. A `fresh` one pops up where it starts. It is gone when `time` is over.
#[allow(clippy::too_many_arguments)]
pub fn fly(gfx: &Rc<Gfx>, b: &Bitmap, k: f32, from: Rect, to: Rect, radius: f32, fresh: bool, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    // It lands with the corners of the place it lands on.
    let q = radius * from.w / to.w.max(1.0);
    let v = afloat(gfx, from.w, from.h, k, |p| {
        let a = p.area();
        p.image(b, a, q / k, 1.0);
        p.stroke(a, q / k, 1.0, Color::WHITE.alpha(0.28));
    })?;
    let ease = |[a, b]: Ease| c.CreateCubicBezierEasingFunction(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 });
    let (pop, side, down) = (ease(POP_EASE)?, ease(SIDE_EASE)?, ease(DOWN_EASE)?);
    let small = to.w / from.w.max(1.0);
    let keys = |name: &HSTRING, start: f32, there: f32, end: f32, on: &CubicBezierEasingFunction| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        if fresh {
            a.InsertKeyFrame(0.0, start)?;
            a.InsertKeyFrameWithEasingFunction(POP, there, &pop)?;
        } else {
            a.InsertKeyFrame(0.0, there)?;
        }
        a.InsertKeyFrameWithEasingFunction(1.0, end, on)?;
        a.SetDuration(span(time))?;
        v.StartAnimation(name, &a)
    };
    let (x, y) = (from.cx() - from.w * BUD * 0.5, from.cy() - from.h * BUD * 0.5);
    keys(h!("Offset.X"), x, from.x, to.x, &side)?;
    keys(h!("Offset.Y"), y, from.y, to.y, &down)?;
    keys(h!("Scale.X"), BUD, 1.0, small, &side)?;
    keys(h!("Scale.Y"), BUD, 1.0, small, &side)?;
    if fresh {
        let a = c.CreateScalarKeyFrameAnimation()?;
        [(0.0, 0.0), (0.12, 1.0), (1.0, 1.0)].iter().try_for_each(|(t, o)| a.InsertKeyFrame(*t, *o))?;
        a.SetDuration(span(time))?;
        v.StartAnimation(h!("Opacity"), &a)?;
    }
    Ok(v)
}

/// Light that spreads from the point of a click inside a rounded place. Stays for `time`.
pub fn bloom(gfx: &Gfx, r: Rect, radius: f32, at: (f32, f32), col: Color, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let spot = c.CreateContainerVisual()?;
    spot.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
    spot.SetSize(Vector2 { X: r.w, Y: r.h })?;
    let geo = c.CreateRoundedRectangleGeometry()?;
    geo.SetSize(Vector2 { X: r.w, Y: r.h })?;
    let q = radius.min(r.w / 2.0).min(r.h / 2.0);
    geo.SetCornerRadius(Vector2 { X: q, Y: q })?;
    spot.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
    let (x, y) = (at.0 - r.x, at.1 - r.y);
    // As far as the furthest corner.
    let reach = x.max(r.w - x).hypot(y.max(r.h - y)) * 1.35;
    let v = c.CreateSpriteVisual()?;
    v.SetSize(Vector2 { X: reach * 2.0, Y: reach * 2.0 })?;
    v.SetOffset(Vector3 { X: x - reach, Y: y - reach, Z: 0.0 })?;
    v.SetCenterPoint(Vector3 { X: reach, Y: reach, Z: 0.0 })?;
    v.SetBrush(&light(c, col)?)?;
    spot.Children()?.InsertAtTop(&v)?;
    crate::glass::zoom(&v, Some(0.12), 1.0, time)?;
    shine(&v, &[(0.0, 0.7), (0.15, 1.0), (0.4, 0.75), (1.0, 0.0)], time)?;
    Ok(spot)
}
/// Brightness over time.
fn shine(v: &SpriteVisual, keys: &[(f32, f32)], time: Duration) -> Result<()> {
    let a = v.Compositor()?.CreateScalarKeyFrameAnimation()?;
    keys.iter().try_for_each(|(t, k)| a.InsertKeyFrame(*t, *k))?;
    a.SetDuration(span(time))?;
    v.StartAnimation(h!("Opacity"), &a)
}

/// A glow on the edge of the screen where the pointer touches it.
pub struct Touch {
    pub visual: SpriteVisual,
    size: (f32, f32),
}
impl Touch {
    pub fn new(gfx: &Gfx, size: (f32, f32), col: Color) -> Result<Touch> {
        let c = &gfx.compositor;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(Vector2 { X: size.0, Y: size.1 })?;
        visual.SetCenterPoint(Vector3 { X: size.0 / 2.0, Y: size.1 / 2.0, Z: 0.0 })?;
        visual.SetBrush(&light(c, col)?)?;
        visual.SetOpacity(0.0)?;
        Ok(Touch { visual, size })
    }
    /// Light up around a point and go out again.
    pub fn at(&self, x: f32, y: f32, time: Duration) -> Result<()> {
        if time.is_zero() {
            return Ok(());
        }
        self.visual.SetOffset(Vector3 { X: x - self.size.0 / 2.0, Y: y - self.size.1 / 2.0, Z: 0.0 })?;
        shine(&self.visual, &[(0.0, 0.0), (0.16, 1.0), (1.0, 0.0)], time)?;
        crate::glass::zoom(&self.visual, Some(0.35), 1.0, time)
    }
}
