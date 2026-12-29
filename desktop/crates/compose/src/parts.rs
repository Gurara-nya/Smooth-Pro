//! Small things that move on top of painted content. The compositor runs all of them; once
//! started they cost the program nothing. Sizes are physical pixels.
use crate::effect::Effect;
use crate::gfx::{Gfx, Layer};
use crate::glass::{fade, go, span, tone, ui_color};
use crate::painter::TextStyle;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

/// Move a visual to a place, on a spring or at once.
pub fn glide(v: &impl Interface, x: f32, y: f32, on: Option<Spring>) -> Result<()> {
    go(v, h!("Offset.X"), None, x, on, Duration::ZERO)?;
    go(v, h!("Offset.Y"), None, y, on, Duration::ZERO)
}

/// A rounded outline or highlight that glides from place to place.
pub struct Frame {
    pub visual: ShapeVisual,
    geo: CompositionRoundedRectangleGeometry,
    ink: CompositionColorBrush,
    line: f32,
    at: Cell<Option<Rect>>,
    color: Cell<Color>,
}

impl Frame {
    /// `line`: thickness of the outline; 0 for a filled highlight.
    pub fn new(gfx: &Gfx, area: (f32, f32), line: f32, col: Color) -> Result<Frame> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(area.0, area.1))?;
        visual.SetOpacity(0.0)?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        let ink = c.CreateColorBrushWithColor(ui_color(col))?;
        if line > 0.0 {
            shape.SetStrokeThickness(line)?;
            shape.SetStrokeBrush(&ink)?;
        } else {
            shape.SetFillBrush(&ink)?;
        }
        visual.Shapes()?.Append(&shape)?;
        Ok(Frame { visual, geo, ink, line, at: Cell::new(None), color: Cell::new(col) })
    }
    pub fn color(&self, col: Color, time: Duration) -> Result<()> {
        if self.color.replace(col) == col {
            return Ok(());
        }
        tone(&self.ink, col, time)
    }
    /// The page it belongs to has another size now. This only ever gets larger: when the page shrinks,
    /// the frame may still be on its way from where the page has come to an end.
    pub fn room(&self, w: f32, h: f32) -> Result<()> {
        let s = self.visual.Size()?;
        if w > s.X || h > s.Y {
            self.visual.SetSize(v2(w.max(s.X), h.max(s.Y)))?;
        }
        Ok(())
    }
    pub fn at(&self) -> Option<Rect> {
        self.at.get()
    }
    /// Glides when it is already showing, otherwise appears in place.
    pub fn go(&self, r: Rect, radius: f32, on: Option<Spring>, time: Duration) -> Result<()> {
        let was = self.at.replace(Some(r));
        if was == Some(r) {
            return Ok(());
        }
        let i = self.line / 2.0;
        let a = r.inset(i, i);
        let q = (radius - i).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        let on = on.filter(|_| was.is_some());
        self.shape_to(a, on)?;
        for name in [h!("CornerRadius.X"), h!("CornerRadius.Y")] {
            go(&self.geo, name, None, q, on, Duration::ZERO)?;
        }
        if was.is_none() {
            fade(&self.visual, None, 1.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
    fn shape_to(&self, a: Rect, on: Option<Spring>) -> Result<()> {
        [(h!("Offset.X"), a.x), (h!("Offset.Y"), a.y), (h!("Size.X"), a.w), (h!("Size.Y"), a.h)].into_iter().try_for_each(|(n, v)| go(&self.geo, n, None, v, on, Duration::ZERO))
    }
    /// Draw in by `by` under a finger, and out again with 0.
    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        let i = self.line / 2.0 + by;
        match self.at.get() {
            Some(r) if on.is_some() => self.shape_to(r.inset(i, i), on),
            _ => Ok(()),
        }
    }
    pub fn hide(&self, time: Duration) -> Result<()> {
        if self.at.take().is_some() {
            fade(&self.visual, None, 0.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
}

/// A highlight that never leaps: it glides to a place nearby, and to one far away it goes by fading
/// out here and in there, drawing together over its new place.
pub struct Glow {
    host: ContainerVisual,
    /// The one that shows comes last.
    frames: Vec<Frame>,
    line: f32,
    color: Color,
    room: (f32, f32),
}

impl Glow {
    pub fn new(gfx: &Gfx, room: (f32, f32), line: f32, color: Color) -> Result<Glow> {
        Ok(Glow { host: gfx.compositor.CreateContainerVisual()?, frames: vec![], line, color, room })
    }
    pub fn visual(&self) -> &ContainerVisual {
        &self.host
    }
    pub fn at(&self) -> Option<Rect> {
        self.frames.last()?.at()
    }
    /// `near`: how it glides there. Without it, or when nothing shows yet, it appears in its place.
    pub fn go(&mut self, gfx: &Gfx, r: Rect, radius: f32, near: Option<Spring>, spring: Option<Spring>, time: Duration) -> Result<()> {
        if let Some(f) = self.frames.last().filter(|f| f.at() == Some(r) || (f.at().is_some() && near.is_some())) {
            return f.go(r, radius, near, time);
        }
        self.hide(time)?;
        // Of four one has surely gone out by now.
        let f = if self.frames.len() < 4 {
            let f = Frame::new(gfx, self.room, self.line, self.color)?;
            self.host.Children()?.InsertAtTop(&f.visual)?;
            f
        } else {
            self.frames.remove(0)
        };
        let by = (r.h * 0.08).clamp(1.0, 5.0);
        let from = if self.line > 0.0 { r.inset(-by, -by) } else { r.inset(by, by) };
        f.go(if spring.is_some() { from } else { r }, radius, None, time)?;
        f.go(r, radius, spring, time)?;
        self.frames.push(f);
        Ok(())
    }
    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        self.frames.last().map_or(Ok(()), |f| f.squeeze(by, on))
    }
    pub fn hide(&self, time: Duration) -> Result<()> {
        self.frames.last().map_or(Ok(()), |f| f.hide(time))
    }
    pub fn color(&mut self, col: Color, time: Duration) -> Result<()> {
        if std::mem::replace(&mut self.color, col) == col {
            return Ok(());
        }
        self.frames.iter().try_for_each(|f| f.color(col, time))
    }
    pub fn room(&mut self, w: f32, h: f32) -> Result<()> {
        if std::mem::replace(&mut self.room, (w, h)) == (w, h) {
            return Ok(());
        }
        self.frames.iter().try_for_each(|f| f.room(w, h))
    }
}

/// Bars that dance to the music.
pub struct Wave {
    pub visual: ShapeVisual,
    props: CompositionPropertySet,
    ink: CompositionColorBrush,
}
const BAR: [&HSTRING; 5] = [h!("a"), h!("b"), h!("c"), h!("d"), h!("e")];

impl Wave {
    pub fn new(gfx: &Gfx, r: Rect, col: Color) -> Result<Wave> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        let props = c.CreatePropertySet()?;
        let step = r.w / BAR.len() as f32;
        let w = (step * 0.62).round().max(2.0);
        let ink = c.CreateColorBrushWithColor(ui_color(col))?;
        for (i, n) in BAR.iter().enumerate() {
            props.InsertScalar(n, 0.0)?;
            let geo = c.CreateRoundedRectangleGeometry()?;
            geo.SetCornerRadius(v2(w / 2.0, w / 2.0))?;
            let x = (i as f32 * step + (step - w) / 2.0).round();
            let tall = format!("({w} + ({} - {w}) * p.{n})", r.h);
            for (name, e) in [(h!("Size"), format!("Vector2({w}, {tall})")), (h!("Offset"), format!("Vector2({x}, ({} - {tall}) / 2)", r.h))] {
                let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
                e.SetReferenceParameter(h!("p"), &props)?;
                geo.StartAnimation(name, &e)?;
            }
            let s = c.CreateSpriteShapeWithGeometry(&geo)?;
            s.SetFillBrush(&ink)?;
            visual.Shapes()?.Append(&s)?;
        }
        Ok(Wave { visual, props, ink })
    }
    pub fn color(&self, col: Color, time: Duration) -> Result<()> {
        tone(&self.ink, col, time)
    }
    /// Loudness of each bar, 0–1; it is reached in `time`.
    pub fn set(&self, levels: &[f32; 5], time: Duration) -> Result<()> {
        let c = self.props.Compositor()?;
        for (n, v) in BAR.iter().zip(levels) {
            let a = c.CreateScalarKeyFrameAnimation()?;
            a.InsertKeyFrameWithEasingFunction(1.0, v.clamp(0.0, 1.0), &c.CreateLinearEasingFunction()?)?;
            a.SetDuration(span(time))?;
            self.props.StartAnimation(n, &a)?;
        }
        Ok(())
    }
}

/// A line of text too long for its place, passing by with soft edges.
pub struct Marquee {
    pub visual: SpriteVisual,
    _text: Layer,
    _mask: Layer,
}
impl Marquee {
    pub fn new(gfx: &Rc<Gfx>, r: Rect, scale: f32, text: &str, style: TextStyle) -> Result<Marquee> {
        let c = &gfx.compositor;
        // The edge on the left lies before the text, so its first letter is whole at rest.
        const SOFT: f32 = 8.0;
        let r = rect(r.x - SOFT * scale, r.y, r.w + SOFT * scale, r.h);
        let one = gfx.shared.measure(text, style.size, style.weight, None).0.ceil() + 36.0;
        let (w, h) = (r.w / scale, r.h / scale);
        let line = gfx.layer()?;
        line.paint(one + w, h, scale, |p| {
            p.text(text, rect(SOFT, 0.0, one, h), style);
            p.text(text, rect(SOFT + one, 0.0, one, h), style);
        })?;
        let mask = gfx.layer()?;
        mask.paint(w, h, scale, |p| {
            let white = Color::WHITE;
            p.fill_gradient(p.area(), 0.0, &[(0.0, white.alpha(0.0)), (SOFT / w, white), (0.9, white), (1.0, white.alpha(0.0))], true)
        })?;
        let b = c.CreateMaskBrush()?;
        b.SetSource(&line.brush())?;
        b.SetMask(&mask.brush())?;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetBrush(&b)?;
        // Rest, pass by, rest again.
        let a = c.CreateScalarKeyFrameAnimation()?;
        let linear = c.CreateLinearEasingFunction()?;
        let (rest, go) = (3.0, one / 32.0);
        a.InsertKeyFrame(0.0, 0.0)?;
        a.InsertKeyFrame(rest / (rest + go), 0.0)?;
        a.InsertKeyFrameWithEasingFunction(1.0, -(one * scale).round(), &linear)?;
        a.SetDuration(span(Duration::from_secs_f32(rest + go)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        line.brush().StartAnimation(h!("Offset.X"), &a)?;
        Ok(Marquee { visual, _text: line, _mask: mask })
    }
}

/// A window onto something longer. Whatever is in it fades out at an edge as long as there is more
/// behind that edge, and nothing fades at an end that has been reached.
pub struct View {
    pub visual: LayerVisual,
    /// Everything in it that scrolls.
    pub scroller: ContainerVisual,
    props: CompositionPropertySet,
    effect: CompositionEffectBrush,
    /// The height of what is behind it.
    total: Cell<f32>,
    at: Cell<Rect>,
    soft: Cell<bool>,
    _masks: [Layer; 2],
}

impl View {
    /// `tall`: no window will be higher than this. `soft`: how far the edges reach in.
    pub fn new(gfx: &Rc<Gfx>, r: Rect, total: f32, soft: f32, tall: f32) -> Result<View> {
        let c = &gfx.compositor;
        let (visual, scroller) = (c.CreateLayerVisual()?, c.CreateContainerVisual()?);
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetClip(&c.CreateInsetClip()?)?;
        visual.Children()?.InsertAtTop(&scroller)?;
        let props = c.CreatePropertySet()?;
        props.InsertScalar(h!("total"), total)?;

        let (tall, soft) = (tall.max(r.h).ceil(), soft.ceil());
        let white = Color::WHITE;
        let mask = |ends: [f32; 2], cut: f32| -> Result<Layer> {
            let l = gfx.layer()?;
            // Four columns, of which the two in the middle are stretched over all of the width.
            l.paint(4.0, tall + soft, 1.0, |p| p.fill_gradient(p.area(), 0.0, &[(0.0, white.alpha(ends[0])), (cut, white), (1.0, white.alpha(ends[1]))], false))?;
            l.brush().SetScale(v2(8192.0, 1.0))?;
            l.brush().SetOffset(v2(-8192.0, 0.0))?;
            Ok(l)
        };
        let end = tall + soft;
        let masks = [mask([0.0, 1.0], soft / end)?, mask([1.0, 0.0], tall / end)?];
        let from = |n: &HSTRING| CompositionEffectSourceParameter::Create(n)?.cast();
        let fx = Effect::within(Effect::within(from(h!("all"))?, from(h!("top"))?).cast()?, from(h!("bottom"))?);
        let effect = c.CreateEffectFactory(&fx)?.CreateBrush()?;
        for (m, n, formula) in
            [(&masks[0], h!("top"), format!("Clamp(-s.Offset.Y, 0, {soft}) - {soft}")), (&masks[1], h!("bottom"), format!("v.Size.Y - {tall} - Clamp(p.total - v.Size.Y + s.Offset.Y, 0, {soft})"))]
        {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(formula))?;
            e.SetReferenceParameter(h!("s"), &scroller)?;
            e.SetReferenceParameter(h!("v"), &visual)?;
            e.SetReferenceParameter(h!("p"), &props)?;
            m.brush().StartAnimation(h!("Offset.Y"), &e)?;
            effect.SetSourceParameter(n, &m.brush())?;
        }
        let v = View { visual, scroller, props, effect, total: Cell::new(total), at: Cell::new(r), soft: Cell::new(false), _masks: masks };
        v.edges(total > r.h)?;
        Ok(v)
    }
    fn edges(&self, soft: bool) -> Result<()> {
        if self.soft.replace(soft) == soft {
            return Ok(());
        }
        // What fits needs no edges, and then it costs nothing either.
        self.visual.SetEffect(soft.then_some(&self.effect))
    }
    /// It has another place, another size, or something longer behind it.
    pub fn go(&self, r: Rect, total: f32, spring: Option<Spring>) -> Result<()> {
        if self.at.replace(r) != r || spring.is_none() {
            for (name, to) in [(h!("Offset.X"), r.x), (h!("Offset.Y"), r.y), (h!("Size.X"), r.w), (h!("Size.Y"), r.h)] {
                go(&self.visual, name, None, to, spring, Duration::ZERO)?;
            }
        }
        if self.total.replace(total) != total || spring.is_none() {
            go(&self.props, h!("total"), None, total, spring, Duration::ZERO)?;
        }
        if total > r.h {
            self.edges(true)?;
        }
        Ok(())
    }
}

/// The blinking line in a text field.
pub struct Caret {
    pub visual: SpriteVisual,
    ink: CompositionColorBrush,
    at: Cell<Option<Rect>>,
}
impl Caret {
    pub fn new(gfx: &Gfx, col: Color) -> Result<Caret> {
        let visual = gfx.compositor.CreateSpriteVisual()?;
        let ink = gfx.compositor.CreateColorBrushWithColor(ui_color(col))?;
        visual.SetBrush(&ink)?;
        Ok(Caret { visual, ink, at: Cell::new(None) })
    }
    pub fn color(&self, col: Color, time: Duration) -> Result<()> {
        tone(&self.ink, col, time)
    }
    /// It slides along with what is typed. Every move starts the blink over, so it is always visible
    /// while typing.
    pub fn place(&self, r: Rect, on: Option<Spring>) -> Result<()> {
        let was = self.at.replace(Some(r));
        if was == Some(r) {
            return Ok(());
        }
        self.visual.SetSize(v2(r.w.max(1.0).round(), r.h.round()))?;
        // To another line or field it goes out here and comes up there.
        glide(&self.visual, r.x.round(), r.y.round(), on.filter(|_| was.is_some_and(|w| (w.cy() - r.cy()).abs() < r.h)))?;
        let c = self.visual.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        let soft = c.CreateCubicBezierEasingFunction(v2(0.4, 0.0), v2(0.6, 1.0))?;
        // Both rounds end as they begin.
        let round = if was.is_some() { [(0.0, 1.0), (0.45, 1.0), (0.55, 0.0), (0.9, 0.0), (1.0, 1.0)] } else { [(0.0, 0.0), (0.1, 1.0), (0.55, 1.0), (0.65, 0.0), (1.0, 0.0)] };
        for (t, v) in round {
            a.InsertKeyFrameWithEasingFunction(t, v, &soft)?;
        }
        a.SetDuration(span(Duration::from_millis(1060)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        self.visual.StartAnimation(h!("Opacity"), &a)
    }
}

/// How far the pointer reaches: icons near it grow. One per bar.
pub struct Lens {
    x: Cell<f32>,
    invisible_after: Cell<Option<Instant>>,
    pub props: CompositionPropertySet,
}
impl Lens {
    pub fn new(gfx: &Gfx) -> Result<Lens> {
        let props = gfx.compositor.CreatePropertySet()?;
        props.InsertScalar(h!("x"), 0.0)?;
        props.InsertScalar(h!("k"), 0.0)?;
        Ok(Lens { props, x: Cell::new(0.0), invisible_after: Cell::new(Some(Instant::now())) })
    }
    /// Let a visual centred at `x` (in the lens' coordinates) grow up to `max` times.
    pub fn attach(&self, v: &Visual, reach: f32, max: f32) -> Result<()> {
        let c = v.Compositor()?;
        let near = "Max(0, 1 - Abs(this.Target.Offset.X + this.Target.Size.X / 2 - l.x) / r)";
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1)")))?;
        e.SetReferenceParameter(h!("l"), &self.props)?;
        e.SetScalarParameter(h!("r"), reach)?;
        e.SetScalarParameter(h!("m"), max - 1.0)?;
        v.StartAnimation(h!("Scale"), &e)
    }
    pub fn follow(&self, x: f32, spring: Option<Spring>) -> Result<()> {
        // First entry starts under the pointer. A quick re-entry continues the visible lens.
        let hidden = self.invisible_after.get().is_some_and(|end| Instant::now() >= end);
        if self.x.replace(x) == x && spring.is_some() {
            return Ok(());
        }
        go(&self.props, h!("x"), None, x, spring.filter(|_| !hidden), Duration::ZERO)
    }
    /// 1 while the pointer is over the bar, 0 otherwise.
    pub fn strength(&self, k: f32, time: Duration) -> Result<()> {
        self.invisible_after.set((k == 0.0).then(|| Instant::now() + time));
        let c = self.props.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(1.0, k)?;
        a.SetDuration(span(time.max(Duration::from_millis(1))))?;
        self.props.StartAnimation(h!("k"), &a)
    }
}
