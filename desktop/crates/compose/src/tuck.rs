//! A new task is put away the way a screenshot is: a card with the picture of the window it began in
//! pops up, flies into the island and shrinks into its place there. It is the very same flight
//! (`play::fly`), only with light in the colour of its program: that runs around the card and follows
//! it, and goes on along the island once the card has landed.
//!
//! The card belongs to the window manager's own tree (`card.rs`), because only there a window can be
//! shown live. Its way, the light behind it and what the island makes of it are worked out here, once,
//! and handed to the compositor, which plays them on its own. All sizes are physical pixels.
use crate::effect::Effect;
use crate::glass::{span, ui_color, Glass};
use crate::play::{Ease, BUD, DOWN_EASE, POP, POP_EASE, SIDE_EASE};
use crate::Gfx;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::WinRT::Graphics::Direct2D::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

// Everything is counted in flights: 0 is when the card appears, 1 when it lies in its place.
/// The card touches the island.
pub const TOUCH: f32 = 0.90;
/// It has turned into what is shown there.
pub(crate) const GONE: f32 = 1.20;
/// The last of the light has left the island.
pub const END: f32 = 2.05;

/// How wide a card is, and how high it may get, in units of the interface.
const CARD: (f32, f32) = (300.0, 236.0);
/// Its corners.
const ROUND: f32 = 18.0;

pub(crate) fn part(t: f32, (a, b): (f32, f32)) -> f32 {
    ((t - a) / (b - a)).clamp(0.0, 1.0)
}
/// Sets off and arrives without a jerk.
pub(crate) fn soft(u: f32) -> f32 {
    u * u * (3.0 - 2.0 * u)
}
// Soften the first part of a curve without changing its end or
// alignment with the trail, glow and contact spring. Both sides of
// the handoff from the pop to the flight now have zero speed.
fn start(t: f32, distance: f32) -> f32 {
    let v = (t / distance).clamp(0., 1.);
    t * v * (2. - v)
}
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn xy(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
/// What the compositor makes of an easing curve.
pub(crate) fn ease([a, b]: Ease, x: f32) -> f32 {
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    let at = |p: f32, q: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * p + 3.0 * r * s * s * q + s * s * s
    };
    let (mut low, mut high, mut s) = (0.0, 1.0, x);
    for _ in 0..24 {
        let off = at(a.0, b.0, s) - x;
        if off.abs() < 1e-6 {
            break;
        }
        if off > 0.0 {
            high = s;
        } else {
            low = s;
        }
        let r = 1.0 - s;
        let steep = 3.0 * r * r * a.0 + 6.0 * r * s * (b.0 - a.0) + 3.0 * s * s * (1.0 - b.0);
        let next = s - off / steep.max(1e-3);
        s = if next > low && next < high { next } else { (low + high) * 0.5 };
    }
    at(a.1, b.1, s)
}

/// What it looks like.
#[derive(Clone, Copy, Debug)]
pub struct Ink {
    /// Once around the card.
    pub wheel: [Color; 8],
    /// What follows the card, from near to far.
    pub tail: [Color; 4],
    pub dark: bool,
}

/// The way of a card from a window into an island.
#[derive(Clone, Copy, Debug)]
pub struct Route {
    from: Rect,
    into: Rect,
    pub(crate) k: f32,
    push: Option<Push>,
}

/// The island gives way when the card touches it, and carries it along from there.
#[derive(Clone, Copy, Debug)]
pub struct Push {
    pub spring: Spring,
    pub strength: f32,
    /// How far the place in the island moves for all of the strength.
    pub by: (f32, f32),
}

/// Where the card is: its middle, its size and its corners.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pose {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl Route {
    /// `window` as it is on a screen of this size; `sign` is the round place in the island.
    pub fn new(window: Rect, screen: (f32, f32), sign: Rect, k: f32, push: Option<Push>) -> Option<Route> {
        let (l, r) = (window.x.max(0.0), window.right().min(screen.0));
        let (t, b) = (window.y.max(0.0), window.bottom().min(screen.1));
        if r - l < 130.0 * k || b - t < 100.0 * k {
            return None;
        }
        let shape = (window.w / window.h).clamp(0.7, 2.2);
        let w = (CARD.0 * k).min(CARD.1 * k * shape).min(screen.0 / 3.0);
        let h = w / shape;
        // It pops up beside the button that has sent the task off, and all of it is on the screen.
        let on = |at: f32, size: f32, all: f32| (at - size / 2.0).clamp(12.0 * k, (all - size - 12.0 * k).max(12.0 * k));
        let x = on((l + r) / 2.0 + ((r - l) * 0.2).min(270.0 * k), w, screen.0);
        let y = on(b - (b - t) * 0.27, h, screen.1).max(sign.bottom() + 110.0 * k);
        (y + h < screen.1).then_some(Route { from: rect(x, y, w, h), into: sign, k, push })
    }
    pub(crate) fn size(&self) -> (f32, f32) {
        (self.from.w, self.from.h)
    }
    /// Where it is at `t`. `long` is how many seconds a flight takes.
    pub(crate) fn carried(&self, t: f32, long: f32) -> Pose {
        let (mut p, since) = (self.pose(t), (t - TOUCH) * long);
        if let Some(q) = self.push.filter(|_| since > 0.0) {
            let kick = q.spring.sample(0.0, q.strength * q.spring.omega, 0.0, since).0;
            (p.x, p.y) = (p.x + q.by.0 * kick, p.y + q.by.1 * kick);
        }
        p
    }
    pub(crate) fn pose(&self, t: f32) -> Pose {
        let (a, b, u) = (self.from, self.into, part(t, (POP, 1.0)));
        let side = ease(SIDE_EASE, u);
        let down = ease(DOWN_EASE, start(u, 0.16));
        let bud = lerp(BUD, 1.0, ease(POP_EASE, start(t / POP, 0.42)));
        let (w, h) = (lerp(a.w, b.w, side), lerp(a.h, b.h, side));
        let r = lerp(ROUND * self.k, b.w.min(b.h) * 0.5, side);
        Pose { x: lerp(a.cx(), b.cx(), side), y: lerp(a.y, b.y, down) + h * 0.5, w: w * bud, h: h * bud, r: r * bud }
    }
}

/// The compositor asks for a line through this.
#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Source(ID2D1Geometry);
impl IGeometrySource2D_Impl for Source_Impl {}
impl IGeometrySource2DInterop_Impl for Source_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }
    fn TryGetGeometryUsingFactory(&self, _: Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        Err(E_NOTIMPL.into())
    }
}

/// The line the middle of the card draws, and how far along it is when.
struct Line {
    points: Vec<Vector2>,
    when: Vec<f32>,
    /// As shares of the whole length.
    far: Vec<f32>,
}

impl Line {
    fn new(way: &Route) -> Line {
        const STEPS: usize = 56;
        let when: Vec<f32> = (0..=STEPS).map(|i| lerp(POP, 1.0, i as f32 / STEPS as f32)).collect();
        let points: Vec<Vector2> = when.iter().map(|t| way.pose(*t)).map(|p| xy(p.x, p.y)).collect();
        let mut far = vec![0.0];
        for w in points.windows(2) {
            far.push(far[far.len() - 1] + (w[1].X - w[0].X).hypot(w[1].Y - w[0].Y));
        }
        let all = far[STEPS].max(1e-3);
        far.iter_mut().for_each(|f| *f /= all);
        Line { points, when, far }
    }
}

/// A line through these points.
pub(crate) fn path(gfx: &Gfx, points: &[Vector2]) -> Result<CompositionPath> {
    unsafe {
        let g = gfx.factory.CreatePathGeometry()?;
        let sink = g.Open()?;
        sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddLines(&points[1..]);
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        let source: IGeometrySource2D = Source(g.cast()?).into();
        CompositionPath::Create(&source)
    }
}

/// Something that is played once and lasts `END` flights.
pub(crate) struct Play<'a> {
    gfx: &'a Rc<Gfx>,
    time: Duration,
    even: LinearEasingFunction,
}

impl Play<'_> {
    pub fn new(gfx: &Rc<Gfx>, time: Duration) -> Result<Play<'_>> {
        Ok(Play { gfx, time: time.mul_f32(END), even: gfx.compositor.CreateLinearEasingFunction()? })
    }
    fn c(&self) -> &Compositor {
        &self.gfx.compositor
    }
    /// A number that follows a formula from one moment to another, and stays as it is before and after.
    pub fn number(&self, o: &impl Interface, name: &HSTRING, (from, to): (f32, f32), steps: usize, f: impl Fn(f32) -> f32) -> Result<()> {
        let a = self.c().CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(0.0, f(from))?;
        for i in 0..=steps {
            let t = lerp(from, to, i as f32 / steps as f32);
            a.InsertKeyFrameWithEasingFunction((t / END).min(1.0), f(t), &self.even)?;
        }
        a.SetDuration(span(self.time))?;
        o.cast::<CompositionObject>()?.StartAnimation(name, &a)
    }
    /// The same for the colour of a brush.
    pub fn color(&self, o: &CompositionColorBrush, (from, to): (f32, f32), steps: usize, f: impl Fn(f32) -> Color) -> Result<()> {
        let a = self.c().CreateColorKeyFrameAnimation()?;
        a.SetInterpolationColorSpace(CompositionColorSpace::Rgb)?;
        a.InsertKeyFrame(0.0, ui_color(f(from)))?;
        for i in 0..=steps {
            let t = lerp(from, to, i as f32 / steps as f32);
            a.InsertKeyFrameWithEasingFunction((t / END).min(1.0), ui_color(f(t)), &self.even)?;
        }
        a.SetDuration(span(self.time))?;
        o.StartAnimation(h!("Color"), &a)
    }
    /// Everything below it runs together, `sigma` wide.
    fn blurred(&self, sigma: f32, size: Vector2) -> Result<LayerVisual> {
        let v = self.c().CreateLayerVisual()?;
        v.SetSize(size)?;
        let below = CompositionEffectSourceParameter::Create(h!("below"))?;
        let fx = self.c().CreateEffectFactory(&Effect::blur(below.cast::<IGraphicsEffectSource>()?, sigma))?.CreateBrush()?;
        v.SetEffect(&fx)?;
        Ok(v)
    }
    fn shapes(&self, size: Vector2) -> Result<ShapeVisual> {
        let v = self.c().CreateShapeVisual()?;
        v.SetSize(size)?;
        Ok(v)
    }
    fn round(&self, stops: &[(f32, Color)]) -> Result<CompositionRadialGradientBrush> {
        let b = self.c().CreateRadialGradientBrush()?;
        b.SetMappingMode(CompositionMappingMode::Absolute)?;
        for (at, col) in stops {
            b.ColorStops()?.Append(&self.c().CreateColorGradientStopWithOffsetAndColor(*at, ui_color(*col))?)?;
        }
        Ok(b)
    }
    /// Light that comes and goes. Its colours do: a layer that changes its opacity is a shade darker all
    /// over than what it lies on, and that shows on white.
    fn glowing(&self, stops: &[(f32, Color)], (from, to): (f32, f32), f: impl Fn(f32) -> f32) -> Result<CompositionRadialGradientBrush> {
        let b = self.round(stops)?;
        for ((_, col), stop) in stops.iter().zip(&b.ColorStops()?) {
            let a = self.c().CreateColorKeyFrameAnimation()?;
            let shade = |t: f32| ui_color(col.alpha(col.a * f(t)));
            a.InsertKeyFrame(0.0, shade(from))?;
            for i in 0..=32 {
                let t = lerp(from, to, i as f32 / 32.0);
                a.InsertKeyFrameWithEasingFunction((t / END).min(1.0), shade(t), &self.even)?;
            }
            a.SetDuration(span(self.time))?;
            stop.StartAnimation(h!("Color"), &a)?;
        }
        Ok(b)
    }
}

/// The light that follows the card. It belongs under the islands and may be taken away when the island
/// has had it.
pub fn trail(gfx: &Rc<Gfx>, way: &Route, ink: &Ink, time: Duration) -> Result<ContainerVisual> {
    let p = Play::new(gfx, time)?;
    let (c, k, line) = (p.c(), way.k, Line::new(way));
    // Only as large as it has to be: all of it is blurred.
    let edge = 90.0 * k;
    let (mut a, mut b) = (line.points[0], line.points[0]);
    for q in &line.points {
        (a, b) = (xy(a.X.min(q.X), a.Y.min(q.Y)), xy(b.X.max(q.X), b.Y.max(q.Y)));
    }
    let (from, size) = (xy((a.X - edge).floor(), (a.Y - edge).floor()), xy((b.X - a.X + edge * 2.0).ceil(), (b.Y - a.Y + edge * 2.0).ceil()));
    let root = c.CreateContainerVisual()?;
    root.SetBorderMode(CompositionBorderMode::Soft)?;
    root.SetOffset(Vector3 { X: from.X, Y: from.Y, Z: 0.0 })?;
    let points: Vec<Vector2> = line.points.iter().map(|q| xy(q.X - from.X, q.Y - from.Y)).collect();
    let path = path(gfx, &points)?;
    // How far it was a moment ago. That long is the tail. It takes a while to grow.
    let behind = |t: f32, lag: f32| {
        let (q, was) = (way.pose(t), way.pose((t - lag * soft(part(t, (POP + 0.06, POP + 0.40)))).max(POP)));
        (q.x - was.x).hypot(q.y - was.y)
    };
    let [near, next, more, last] = ink.tail;
    // White shines on a dark ground. On a light one it would only be a gap.
    let bright = if ink.dark { 0.5 } else { 0.0 };
    // Wide and soft close to the card, thin further back: together they taper off like a comet.
    for (wide, lag, sigma, stops) in [
        (0.62f32, 0.16f32, 16.0f32, [(0.0, near.alpha(0.60)), (0.35, next.alpha(0.47)), (0.7, more.alpha(0.22)), (1.0, last.alpha(0.0))]),
        (0.34, 0.21, 9.0, [(0.0, near.alpha(0.74)), (0.32, next.alpha(0.62)), (0.66, more.alpha(0.31)), (1.0, last.alpha(0.0))]),
        (
            0.10,
            0.24,
            3.4,
            [(0.0, near.mix(Color::WHITE, bright).alpha(0.86)), (0.3, next.mix(Color::WHITE, bright).alpha(0.7)), (0.62, more.mix(Color::WHITE, bright * 0.6).alpha(0.35)), (1.0, last.alpha(0.0))],
        ),
    ] {
        let geo = c.CreatePathGeometryWithPath(&path)?;
        let trim = c.CreateScalarKeyFrameAnimation()?;
        trim.InsertKeyFrame(0.0, 0.0)?;
        for (t, far) in line.when.iter().zip(&line.far) {
            trim.InsertKeyFrameWithEasingFunction(t / END, *far, &p.even)?;
        }
        trim.SetDuration(span(p.time))?;
        geo.StartAnimation(h!("TrimEnd"), &trim)?;
        let lamp = p.round(&stops)?;
        let at = c.CreateVector2KeyFrameAnimation()?;
        at.InsertKeyFrame(0.0, points[0])?;
        for (t, q) in line.when.iter().zip(&points) {
            at.InsertKeyFrameWithEasingFunction(t / END, *q, &p.even)?;
        }
        at.SetDuration(span(p.time))?;
        lamp.StartAnimation(h!("EllipseCenter"), &at)?;
        for side in [h!("EllipseRadius.X"), h!("EllipseRadius.Y")] {
            p.number(&lamp, side, (POP, 1.0 + lag), 56, |t| behind(t, lag).max(0.01))?;
        }
        let s = c.CreateSpriteShapeWithGeometry(&geo)?;
        s.SetStrokeStartCap(CompositionStrokeCap::Round)?;
        s.SetStrokeEndCap(CompositionStrokeCap::Round)?;
        s.SetStrokeLineJoin(CompositionStrokeLineJoin::Round)?;
        s.SetStrokeBrush(&lamp)?;
        p.number(&s, h!("StrokeThickness"), (POP, 1.0), 40, |t| (way.pose(t).h * wide).max(1.5 * k))?;
        let on = p.shapes(size)?;
        on.Shapes()?.Append(&s)?;
        let v = p.blurred(sigma * k, size)?;
        v.Children()?.InsertAtTop(&on)?;
        root.Children()?.InsertAtTop(&v)?;
    }
    Ok(root)
}

/// What the island makes of it. The light runs on from the place where the card has landed.
pub fn swallow(gfx: &Rc<Gfx>, glass: &Glass, way: &Route, ink: &Ink, island: Rect, time: Duration) -> Result<(ContainerVisual, ContainerVisual)> {
    flood(gfx, glass, way.into.center_point(), way.k, ink, 1.0, island, time)
}

/// From `TOUCH` on, light runs through an island and along its edge, from this place in it to the other
/// end. `wash` is how much of it there is to see behind the content. The first part belongs below that,
/// the second above.
#[allow(clippy::too_many_arguments)]
pub fn flood(gfx: &Rc<Gfx>, glass: &Glass, (x, y): (f32, f32), k: f32, ink: &Ink, wash: f32, island: Rect, time: Duration) -> Result<(ContainerVisual, ContainerVisual)> {
    let p = Play::new(gfx, time)?;
    let (c, at) = (p.c(), xy(x, y));
    let far = (island.right() - at.X).max(at.X - island.x) + 24.0 * k;
    let size = xy(island.right() + 80.0 * k, island.bottom() + 80.0 * k);
    // A wave with a long tail: fast at first, then ever slower, and gone when it has passed the end.
    let run = (TOUCH, TOUCH + 0.95);
    let wave = |b: &CompositionRadialGradientBrush, reach: f32| -> Result<()> {
        b.SetEllipseCenter(at)?;
        for side in [h!("EllipseRadius.X"), h!("EllipseRadius.Y")] {
            p.number(b, side, run, 40, |t| {
                let u = 1.0 - (1.0 - part(t, run)).powf(2.1);
                lerp(6.0 * k, far * reach, u)
            })?;
        }
        Ok(())
    };
    let [near, next, more, last] = ink.tail;
    let gone = |from: f32, to: f32| move |t: f32| soft(part(t, (TOUCH - 0.02, TOUCH + 0.10))) * (1.0 - soft(part(t, (from, to))));

    let below = c.CreateContainerVisual()?;
    let v = c.CreateSpriteVisual()?;
    v.SetSize(size)?;
    let a = if ink.dark { 0.6 } else { 0.38 } * wash;
    // Its front is soft. Cut off short, it would look like the edge of a box.
    let stops = [(0.0, last.alpha(a * 0.25)), (0.22, more.alpha(a * 0.7)), (0.42, next.alpha(a)), (0.6, near.alpha(a * 0.86)), (0.8, near.alpha(a * 0.32)), (1.0, near.alpha(0.0))];
    let b = p.glowing(&stops, (TOUCH - 0.02, END), gone(TOUCH + 0.42, END - 0.02))?;
    wave(&b, 1.45)?;
    v.SetBrush(&b)?;
    below.Children()?.InsertAtTop(&v)?;

    let above = c.CreateContainerVisual()?;
    above.SetBorderMode(CompositionBorderMode::Soft)?;
    let geo = c.CreateRoundedRectangleGeometry()?;
    glass.along(&geo, 0.75 * k)?;
    let (glow, gleam, edge) = (p.blurred(3.5 * k, size)?, p.shapes(size)?, p.shapes(size)?);
    for (on, width, bright) in [(&gleam, 6.0, 0.0), (&edge, 1.6, if ink.dark { 0.35 } else { 0.0 })] {
        let stops = [
            (0.0, last.alpha(0.55)),
            (0.25, last),
            (0.45, more.mix(Color::WHITE, bright)),
            (0.64, next.mix(Color::WHITE, bright)),
            (0.82, near.mix(Color::WHITE, bright).alpha(0.6)),
            (1.0, near.alpha(0.0)),
        ];
        let b = p.glowing(&stops, (TOUCH - 0.02, END), gone(TOUCH + 0.5, END - 0.02))?;
        wave(&b, 1.25)?;
        let s = c.CreateSpriteShapeWithGeometry(&geo)?;
        s.SetStrokeThickness(width * k)?;
        s.SetStrokeBrush(&b)?;
        on.Shapes()?.Append(&s)?;
    }
    glow.Children()?.InsertAtTop(&gleam)?;
    above.Children()?.InsertAtTop(&glow)?;
    above.Children()?.InsertAtTop(&edge)?;
    Ok((below, above))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (2560.0, 1440.0);
    const SIGN: Rect = Rect { x: 1119.0, y: 16.0, w: 28.0, h: 28.0 };

    #[test]
    fn from_every_window_the_card_flies_into_its_place_without_a_leap() {
        let push = Push { spring: Spring::new(24.0, 0.44), strength: -0.72, by: (4.0, 20.0) };
        let windows = [
            rect(300.0, 160.0, 1900.0, 1100.0),
            rect(0.0, 0.0, 2560.0, 1390.0),
            rect(0.0, 0.0, 1280.0, 1390.0),
            rect(1280.0, 0.0, 1280.0, 1390.0),
            rect(1900.0, 900.0, 620.0, 520.0),
            // Most of it is on another screen.
            rect(2300.0, 200.0, 1200.0, 1200.0),
        ];
        for window in windows {
            let way = Route::new(window, SCREEN, SIGN, 1.25, Some(push)).unwrap();
            let long = 0.72;
            let mut last = way.carried(0.0, long);
            for i in 0..=2400 {
                let p = way.carried(i as f32 / 1000.0, long);
                if i as f32 / 1000.0 <= TOUCH {
                    assert!(p.x - p.w / 2.0 >= 0.0 && p.x + p.w / 2.0 <= SCREEN.0 && p.y - p.h / 2.0 >= 0.0 && p.y + p.h / 2.0 <= SCREEN.1, "{window:?} {i} {p:?}");
                }
                let step = [p.x - last.x, p.y - last.y, p.w - last.w, p.h - last.h, p.r - last.r].into_iter().fold(0.0, |a: f32, b| a.max(b.abs()));
                assert!(step < 6.0, "{window:?} leaps by {step} at {i}");
                last = p;
            }
            // The island has come to rest, and the card lies exactly where the sign is.
            assert!((last.x - SIGN.cx()).abs() < 0.1 && (last.y - SIGN.cy()).abs() < 0.1 && (last.w, last.h) == (SIGN.w, SIGN.h));
        }
        assert!(Route::new(rect(100.0, 100.0, 120.0, 90.0), SCREEN, SIGN, 1.25, None).is_none());
    }

    #[test]
    fn lift_and_flight_have_a_soft_handoff() {
        let way = Route::new(rect(60., 100., 1400., 920.), SCREEN, SIGN, 1.25, None).unwrap();
        let (a, b, c) = (way.pose(POP - 0.0005), way.pose(POP), way.pose(POP + 0.0005));
        for p in [a, c] {
            assert!((p.y - b.y).abs() < 0.012);
            assert!((p.w - b.w).abs() < 0.012);
        }
        let a = way.pose(0.);
        assert!((way.pose(0.0005).w - a.w).abs() < 0.03);
    }
    #[test]
    fn easing_is_what_the_compositor_makes_of_it() {
        for x in [0.0, 0.2, 0.5, 0.9, 1.0] {
            assert!((ease([(0.3, 0.3), (0.7, 0.7)], x) - x).abs() < 1e-4);
        }
        // "ease", as every browser has it.
        assert!((ease([(0.25, 0.1), (0.25, 1.0)], 0.5) - 0.8024).abs() < 1e-3);
        // It draws back a little before it goes up, as the screenshot does.
        assert!(ease(DOWN_EASE, 0.05) < 0.0 && ease(SIDE_EASE, 0.05) > 0.0);
    }
}
