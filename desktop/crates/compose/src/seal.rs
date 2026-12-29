//! The seal on what is over. A ring closes, fills up from its rim, and a mark is drawn on it. It plays once,
//! when it is new, and then stays as it is. The compositor does all of it on its own.
use crate::glass::{tone, ui_color};
use crate::tuck::{ease, lerp, part, path, soft, Play, END};
use crate::Gfx;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// What it looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seal {
    /// Another number is another seal, and plays again.
    pub serial: u64,
    /// The lamp it opens out of. A thin ring of that colour stays until it is closed.
    pub lamp: Color,
    /// What it is made of, at the top and at the bottom.
    pub wax: [Color; 2],
    pub mark: Color,
    /// It went well and gets a check mark. Otherwise it wants to be looked at.
    pub good: bool,
}

// When what happens, in flights: the light that goes on from here (`tuck::flood`) counts the same way.
const OPEN: (f32, f32) = (0.01, 0.32);
const CLOSE: (f32, f32) = (0.24, 0.87);
const FILL: (f32, f32) = (0.80, 1.04);
const DRAW: (f32, f32) = (1.01, 1.32);
/// It swells a little when it is full.
const SWELL: f32 = 0.92;

// All sizes are shares of the whole.
const RING: f32 = 0.09;
pub(crate) const LINE: f32 = 0.088;
/// How much there is to see of the ring before it is drawn.
const TRACK: f32 = 0.22;

impl Seal {
    /// The strokes of the mark, one after the other.
    pub(crate) fn strokes(&self) -> &'static [&'static [(f32, f32)]] {
        if self.good {
            &[&[(0.295, 0.515), (0.435, 0.655), (0.71, 0.365)]]
        } else {
            &[&[(0.5, 0.27), (0.5, 0.56)], &[(0.5, 0.73), (0.5, 0.731)]]
        }
    }
}

/// A seal on screen.
pub(crate) struct Stamp {
    pub root: ShapeVisual,
    pub now: Seal,
    wax: [CompositionColorGradientStop; 2],
    track: CompositionColorBrush,
    mark: CompositionColorBrush,
}

impl Stamp {
    /// `size` is in pixels, and `time` is how long a flight takes. Without any it is complete at once.
    /// It opens out of a dot of the size `dot`, or out of nothing.
    pub fn new(gfx: &Rc<Gfx>, size: f32, seal: &Seal, dot: f32, time: Duration) -> Result<Stamp> {
        let c = &gfx.compositor;
        let play = if time.is_zero() { None } else { Some(Play::new(gfx, time)?) };
        let mid = Vector2 { X: size / 2.0, Y: size / 2.0 };
        let root = c.CreateShapeVisual()?;
        root.SetSize(Vector2 { X: size, Y: size })?;
        root.SetCenterPoint(Vector3 { X: mid.X, Y: mid.Y, Z: 0.0 })?;
        let round = |radius: f32| -> Result<CompositionEllipseGeometry> {
            let g = c.CreateEllipseGeometry()?;
            g.SetCenter(mid)?;
            g.SetRadius(Vector2 { X: radius, Y: radius })?;
            Ok(g)
        };
        // Its edge is half a pixel inside, or it would be cut off there.
        let (edge, thin) = (mid.X - 0.5, RING * size);

        let track = c.CreateColorBrushWithColor(ui_color(seal.lamp.alpha(TRACK)))?;
        let rail = round(edge - thin / 2.0)?;
        let s = c.CreateSpriteShapeWithGeometry(&rail)?;
        s.SetStrokeThickness(thin)?;
        s.SetStrokeBrush(&track)?;
        root.Shapes()?.Append(&s)?;
        if let Some(p) = &play {
            let open = |t: f32| ease([(0.4, 0.0), (0.2, 1.0)], part(t, OPEN));
            // As thick as it is wide it is a dot.
            let wall = |t: f32| lerp(dot / 2.0, thin, open(t));
            p.number(&s, h!("StrokeThickness"), OPEN, 24, wall)?;
            for side in [h!("Radius.X"), h!("Radius.Y")] {
                p.number(&rail, side, OPEN, 24, |t| lerp(dot / 2.0, edge, open(t)) - wall(t) / 2.0)?;
            }
            p.color(&track, OPEN, 16, |t| seal.lamp.alpha(lerp(1.0, TRACK, open(t))))?;
        }

        let brush = c.CreateLinearGradientBrush()?;
        brush.SetMappingMode(CompositionMappingMode::Absolute)?;
        brush.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        brush.SetEndPoint(Vector2 { X: 0.0, Y: size })?;
        let wax = [c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(seal.wax[0]))?, c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(seal.wax[1]))?];
        for stop in &wax {
            brush.ColorStops()?.Append(stop)?;
        }
        // It gets thicker towards the middle until nothing is open. Its rim stays where it is.
        let full = edge * 1.02;
        let thick = |t: f32| lerp(thin, full, soft(part(t, FILL)));
        let ring = round(edge - full / 2.0)?;
        let s = c.CreateSpriteShapeWithGeometry(&ring)?;
        s.SetStrokeThickness(full)?;
        s.SetStrokeBrush(&brush)?;
        s.SetStrokeStartCap(CompositionStrokeCap::Round)?;
        s.SetStrokeEndCap(CompositionStrokeCap::Round)?;
        root.Shapes()?.Append(&s)?;
        if let Some(p) = &play {
            p.number(&ring, h!("TrimEnd"), CLOSE, 48, |t| ease([(0.5, 0.0), (0.26, 1.0)], part(t, CLOSE)))?;
            // Before it sets off its round ends would show as a dot.
            let from = (CLOSE.0, CLOSE.0 + 0.06);
            p.number(&s, h!("StrokeThickness"), (CLOSE.0, FILL.1), 48, |t| thick(t) * part(t, from))?;
            for side in [h!("Radius.X"), h!("Radius.Y")] {
                p.number(&ring, side, FILL, 24, |t| edge - thick(t) / 2.0)?;
            }
        }

        let mark = c.CreateColorBrushWithColor(ui_color(seal.mark))?;
        let strokes = seal.strokes();
        let each = (DRAW.1 - DRAW.0) / strokes.len() as f32;
        for (i, stroke) in strokes.iter().enumerate() {
            let points: Vec<Vector2> = stroke.iter().map(|(x, y)| Vector2 { X: x * size, Y: y * size }).collect();
            let geo = c.CreatePathGeometryWithPath(&path(gfx, &points)?)?;
            let s = c.CreateSpriteShapeWithGeometry(&geo)?;
            s.SetStrokeStartCap(CompositionStrokeCap::Round)?;
            s.SetStrokeEndCap(CompositionStrokeCap::Round)?;
            s.SetStrokeLineJoin(CompositionStrokeLineJoin::Round)?;
            s.SetStrokeThickness(LINE * size)?;
            s.SetStrokeBrush(&mark)?;
            root.Shapes()?.Append(&s)?;
            if let Some(p) = &play {
                let when = (DRAW.0 + each * i as f32, DRAW.0 + each * (i + 1) as f32);
                p.number(&geo, h!("TrimEnd"), when, 24, |t| ease([(0.4, 0.0), (0.2, 1.0)], part(t, when)))?;
                p.number(&s, h!("StrokeThickness"), (when.0 - 0.03, when.0 + 0.04), 8, |t| LINE * size * soft(part(t, (when.0 - 0.03, when.0 + 0.04))))?;
            }
        }
        if let Some(p) = &play {
            let long = time.as_secs_f32();
            let spring = Spring::new(12.5 / long, 0.42);
            for side in [h!("Scale.X"), h!("Scale.Y")] {
                p.number(&root, side, (SWELL, END), 64, |t| 1.0 + spring.sample(0.0, 0.17 * spring.omega, 0.0, (t - SWELL).max(0.0) * long).0)?;
            }
        }
        Ok(Stamp { root, now: *seal, wax, track, mark })
    }
    /// The same seal in other colours.
    pub fn tint(&mut self, to: &Seal, time: Duration) -> Result<()> {
        if self.now == *to {
            return Ok(());
        }
        for (stop, color) in self.wax.iter().zip(to.wax) {
            tone(stop, color, time)?;
        }
        tone(&self.track, to.lamp.alpha(TRACK), time)?;
        tone(&self.mark, to.mark, time)?;
        self.now = *to;
        Ok(())
    }
}
