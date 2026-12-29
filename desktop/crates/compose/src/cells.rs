//! Parts of a page that live on from one picture of it to the next. A view only says what there is
//! and where. What was there before glides to its new place, what is new comes in, what is missing
//! goes out, and what looks different now turns into its new self.
use crate::gfx::{Gfx, Layer};
use crate::glass::{fade, go, put, scale, span, tone, ui_color, zoom};
use crate::painter::{Mark, Painter};
use crate::seal::{Seal, Stamp};
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// A plain rounded box below what is painted. It can move, grow and change its colour on its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub r: Rect,
    pub radius: f32,
    /// Thickness of the outline; 0 for a filled one.
    pub line: f32,
    pub color: Color,
}

/// What a view says about a part. All places are in units of the interface.
#[derive(Clone, Debug)]
pub struct Cell {
    /// The same part has the same number every time.
    pub id: u64,
    /// Its place in the page or in the part it belongs to.
    pub r: Rect,
    pub plates: Vec<Plate>,
    /// What is painted on it; `Mark::EMPTY` for nothing.
    pub mark: Mark,
    pub kids: Vec<Cell>,
    /// It only shows while the pointer or the keyboard is in this place of the page.
    pub shy: Option<Rect>,
    /// Decorative plates only. Content, hit areas, and transitions stay steady.
    pub breathe_ms: u16,
    /// As large as the part, on what is painted.
    pub seal: Option<Seal>,
}

impl Cell {
    pub fn new(id: u64, r: Rect) -> Cell {
        Cell { id, r, plates: vec![], mark: Mark::EMPTY, kids: vec![], shy: None, breathe_ms: 0, seal: None }
    }
    /// The page it was declared on is itself a part of another one.
    pub fn shift(&mut self, x: f32, y: f32) {
        if let Some(r) = &mut self.shy {
            *r = r.offset(x, y);
        }
        self.kids.iter_mut().for_each(|k| k.shift(x, y));
    }
}

/// How things move, and what they are made with.
#[derive(Clone, Copy)]
pub struct Flow<'a> {
    pub gfx: &'a Rc<Gfx>,
    pub scale: f32,
    pub now: Instant,
    /// To another place. Without a spring at once.
    pub spring: Option<Spring>,
    /// A small part to another place: the knob of a switch, the filling of a slider.
    pub quick: Option<Spring>,
    /// Coming in.
    pub bounce: Option<Spring>,
    /// How long it takes to turn into something else, to come and to go.
    pub turn: Duration,
    pub come: Duration,
    pub go: Duration,
    /// A flight: what a seal is timed by.
    pub flight: Duration,
    /// It only comes into view, or goes out of it: nothing is really new or gone.
    pub still: bool,
    /// How large the page was and is.
    pub sizes: [(f32, f32); 2],
    /// The page opens and closes around the middle of its upper edge. What comes in it stays where it is.
    /// What goes gets smaller along with the page, like one picture, so that nothing is cut off.
    pub middle: bool,
}

impl Flow<'_> {
    /// What comes or goes while the page takes on another size keeps to the side it is on. This is how
    /// far that side goes for something at `r` of a page of the size `of`.
    fn along(&self, r: Rect, of: (f32, f32)) -> (f32, f32) {
        let [was, is] = self.sizes;
        if self.middle {
            return ((is.0 - was.0) * 0.5, 0.0);
        }
        let share = |at: f32, all: f32| match at / all.max(1.0) {
            t if t < 0.4 => 0.0,
            t if t > 0.6 => 1.0,
            _ => 0.5,
        };
        ((is.0 - was.0) * share(r.cx(), of.0), (is.1 - was.1) * share(r.cy(), of.1))
    }
    /// How small what goes gets, if it goes along with the page.
    fn shrink(&self) -> Option<f32> {
        let [was, is] = self.sizes;
        (self.middle && is.0 < was.0).then_some(is.0 / was.0)
    }
}

/// What has to be painted, and on what.
#[derive(Default)]
pub struct Easel {
    wanted: HashMap<u64, (Rc<Layer>, f32, f32, f32, Duration)>,
    trouble: Option<Error>,
}
impl Easel {
    pub fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }
    pub fn wants(&self, id: u64) -> bool {
        self.wanted.contains_key(&id)
    }
    pub fn paint(&mut self, id: u64, draw: impl FnOnce(&mut Painter)) {
        if let Some((l, w, h, k, time)) = self.wanted.remove(&id) {
            if let Err(e) = l.turn(w, h, k, time, draw) {
                self.trouble.get_or_insert(e);
            }
        }
    }
    /// Everything has been painted, or what went wrong.
    pub fn done(self) -> Result<()> {
        self.trouble.map_or(Ok(()), Err)
    }
}

/// A box on whole pixels.
pub fn px(r: Rect, k: f32) -> Rect {
    let (x, y) = ((r.x * k).round(), (r.y * k).round());
    rect(x, y, (r.right() * k).round() - x, (r.bottom() * k).round() - y)
}

struct Slab {
    geo: CompositionRoundedRectangleGeometry,
    ink: CompositionColorBrush,
    at: [f32; 5],
    now: Plate,
}
const SIDES: [(&HSTRING, usize); 6] = [(h!("Offset.X"), 0), (h!("Offset.Y"), 1), (h!("Size.X"), 2), (h!("Size.Y"), 3), (h!("CornerRadius.X"), 4), (h!("CornerRadius.Y"), 4)];

impl Slab {
    fn numbers(p: &Plate, k: f32) -> [f32; 5] {
        let i = p.line * k / 2.0;
        // Its size does not depend on where it is, or a knob would change its shape on the way.
        let [x, y, w, h] = [p.r.x, p.r.y, p.r.w, p.r.h].map(|v| (v * k).round());
        let a = rect(x, y, w, h).inset(i, i);
        [a.x, a.y, a.w.max(0.0), a.h.max(0.0), (p.radius * k - i).max(0.0).min(a.w / 2.0).min(a.h / 2.0)]
    }
    fn new(f: &Flow, p: &Plate, from: Color) -> Result<(Slab, CompositionSpriteShape)> {
        let c = &f.gfx.compositor;
        let geo = c.CreateRoundedRectangleGeometry()?;
        let [x, y, w, h, q] = Self::numbers(p, f.scale);
        geo.SetOffset(Vector2 { X: x, Y: y })?;
        geo.SetSize(Vector2 { X: w, Y: h })?;
        geo.SetCornerRadius(Vector2 { X: q, Y: q })?;
        let ink = c.CreateColorBrushWithColor(ui_color(from))?;
        let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        if p.line > 0.0 {
            shape.SetStrokeThickness(p.line * f.scale)?;
            shape.SetStrokeBrush(&ink)?;
        } else {
            shape.SetFillBrush(&ink)?;
        }
        Ok((Slab { geo, ink, at: [x, y, w, h, q], now: *p }, shape))
    }
    fn go(&mut self, f: &Flow, p: &Plate) -> Result<()> {
        if self.now == *p {
            return Ok(());
        }
        let to = Self::numbers(p, f.scale);
        let was = std::mem::replace(&mut self.at, to);
        for (name, i) in SIDES {
            if was[i] != to[i] {
                go(&self.geo, name, None, to[i], f.quick, Duration::ZERO)?;
            }
        }
        if self.now.color != p.color {
            tone(&self.ink, p.color, f.turn)?;
        }
        self.now = *p;
        Ok(())
    }
}

/// The plates of one part.
struct Plates {
    visual: ShapeVisual,
    slabs: Vec<Slab>,
    room: (f32, f32),
}
impl Plates {
    fn new(f: &Flow, list: &[Plate]) -> Result<Plates> {
        let visual = f.gfx.compositor.CreateShapeVisual()?;
        let mut p = Plates { visual, slabs: vec![], room: (0.0, 0.0) };
        p.sync(f, list, true)?;
        Ok(p)
    }
    fn sync(&mut self, f: &Flow, list: &[Plate], first: bool) -> Result<()> {
        // What is outside of the visual does not show, and a plate may still be on its way in.
        for p in list {
            let r = px(p.r, f.scale);
            self.room = (self.room.0.max(r.right()), self.room.1.max(r.bottom()));
        }
        self.visual.SetSize(Vector2 { X: self.room.0 + 1.0, Y: self.room.1 + 1.0 })?;
        for (i, p) in list.iter().enumerate() {
            match self.slabs.get_mut(i) {
                Some(s) => s.go(f, p)?,
                None => {
                    let (s, shape) = Slab::new(f, p, if first { p.color } else { p.color.alpha(0.0) })?;
                    self.visual.Shapes()?.Append(&shape)?;
                    if !first {
                        tone(&s.ink, p.color, f.turn)?;
                    }
                    self.slabs.push(s);
                }
            }
        }
        for s in self.slabs.iter_mut().skip(list.len()) {
            let p = Plate { color: s.now.color.alpha(0.0), ..s.now };
            s.go(f, &p)?;
        }
        Ok(())
    }
}

/// How large the dot of a lamp is.
pub const LAMP: f32 = 7.0;

struct Live {
    root: ContainerVisual,
    r: Rect,
    plates: Option<Plates>,
    ink: Option<Rc<Layer>>,
    mark: Mark,
    kids: Option<Cells>,
    shy: Option<Rect>,
    seen: bool,
    breathe_ms: u16,
    seal: Option<Stamp>,
    /// Seals on their way out, and until when.
    spent: Vec<(ShapeVisual, Instant)>,
}

impl Live {
    fn new(f: &Flow, c: &Cell) -> Result<Live> {
        let root = f.gfx.compositor.CreateContainerVisual()?;
        let r = px(c.r, f.scale);
        root.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
        root.SetSize(Vector2 { X: r.w, Y: r.h })?;
        root.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: r.h / 2.0, Z: 0.0 })?;
        Ok(Live { root, r: c.r, plates: None, ink: None, mark: Mark::EMPTY, kids: None, shy: None, seen: true, breathe_ms: 0, seal: None, spent: vec![] })
    }
    fn sync(&mut self, f: &Flow, c: &Cell, near: Option<Rect>, easel: &mut Easel, fresh: bool) -> Result<()> {
        let (k, was) = (f.scale, self.r);
        if self.r != c.r {
            let (was, r) = (px(self.r, k), px(c.r, k));
            for (name, from, to) in [(h!("Offset.X"), was.x, r.x), (h!("Offset.Y"), was.y, r.y)] {
                if from != to {
                    go(&self.root, name, None, to, f.spring, Duration::ZERO)?;
                }
            }
            self.root.SetSize(Vector2 { X: r.w, Y: r.h })?;
            self.root.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: r.h / 2.0, Z: 0.0 })?;
        }
        let kids = self.root.Children()?;
        let size = |r: Rect| (r.w, r.h);
        match &mut self.plates {
            // When the whole part gets larger or smaller, what lies in it goes along with its edges.
            Some(p) if size(self.r) != size(c.r) => p.sync(&Flow { quick: f.spring, ..*f }, &c.plates, false)?,
            Some(p) => p.sync(f, &c.plates, false)?,
            None if c.plates.is_empty() => {}
            None => {
                let p = Plates::new(f, &c.plates)?;
                kids.InsertAtBottom(&p.visual)?;
                self.plates = Some(p);
            }
        }
        // Leave the loop on the compositor. Repainting an elapsed time or
        // adding another light must never restart an existing pulse.
        let period = if f.bounce.is_some() { c.breathe_ms } else { 0 };
        if self.breathe_ms != period {
            if let Some(plates) = &self.plates {
                if period == 0 {
                    plates.visual.StopAnimation(h!("Opacity"))?;
                    plates.visual.SetOpacity(1.0)?;
                } else {
                    let cp = &f.gfx.compositor;
                    let ease = cp.CreateCubicBezierEasingFunction(Vector2 { X: 0.42, Y: 0.0 }, Vector2 { X: 0.58, Y: 1.0 })?;
                    let a = cp.CreateScalarKeyFrameAnimation()?;
                    a.InsertKeyFrame(0.0, 1.0)?;
                    a.InsertKeyFrameWithEasingFunction(0.5, 0.12, &ease)?;
                    a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease)?;
                    a.SetDuration(span(Duration::from_millis(period as u64)))?;
                    a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
                    plates.visual.StartAnimation(h!("Opacity"), &a)?;
                }
                self.breathe_ms = period;
            }
        }
        if self.mark != c.mark || size(self.r) != size(c.r) && c.mark != Mark::EMPTY || self.ink.as_ref().is_some_and(|l| l.stale()) {
            if self.ink.is_none() {
                let l = f.gfx.layer()?;
                match &self.plates {
                    Some(p) => kids.InsertAbove(&l.visual, &p.visual)?,
                    None => kids.InsertAtBottom(&l.visual)?,
                }
                self.ink = Some(Rc::new(l));
            }
            let l = self.ink.as_ref().unwrap();
            if c.mark == Mark::EMPTY {
                l.turn(c.r.w, c.r.h, k, f.turn, |_| {})?;
            } else {
                if !fresh && self.mark == Mark::EMPTY {
                    fade(&l.visual, Some(0.0), 1.0, f.turn, Duration::ZERO)?;
                }
                easel.wanted.insert(c.id, (l.clone(), c.r.w, c.r.h, k, if fresh { Duration::ZERO } else { f.turn }));
            }
            self.mark = c.mark;
        }
        match (&mut self.seal, &c.seal) {
            (Some(s), Some(to)) if s.now.serial == to.serial => s.tint(to, f.turn)?,
            (_, to) => {
                let old = self.seal.take();
                let another = old.is_some();
                if let Some(s) = old {
                    fade(&s.root, None, 0.0, f.turn, Duration::ZERO)?;
                    self.spent.push((s.root, f.now + f.turn));
                }
                if let Some(to) = to {
                    // Only who sees it come sees it being made.
                    let time = if f.still || f.turn.is_zero() { Duration::ZERO } else { f.flight };
                    // The lamp that has been here opens up. It is smaller, and lies in the middle all the way.
                    let lamp = self.kids.as_ref().is_some_and(|k| !k.live.is_empty()) && c.kids.is_empty();
                    // So does another seal, which is as large as this one.
                    let dot = if another {
                        c.r.w
                    } else if lamp {
                        LAMP
                    } else {
                        0.0
                    };
                    let s = Stamp::new(f.gfx, c.r.w * k, to, dot * k, time)?;
                    kids.InsertAtTop(&s.root)?;
                    if lamp {
                        for (name, by) in [(h!("Offset.X"), was.w - c.r.w), (h!("Offset.Y"), was.h - c.r.h)] {
                            go(&s.root, name, Some(by * 0.5 * k), 0.0, f.spring, Duration::ZERO)?;
                        }
                    }
                    if another || time.is_zero() && !fresh {
                        fade(&s.root, Some(0.0), 1.0, f.turn, Duration::ZERO)?;
                    }
                    self.seal = Some(s);
                }
            }
        }
        self.r = c.r;
        if self.kids.is_none() && !c.kids.is_empty() {
            let all = Cells::new(f.gfx)?;
            kids.InsertAtTop(&all.root)?;
            self.kids = Some(all);
        }
        if let Some(all) = &mut self.kids {
            all.near = near;
            all.sync(&Flow { still: f.still || fresh, sizes: [(was.w, was.h), (c.r.w, c.r.h)], middle: false, ..*f }, &c.kids, easel)?;
        }
        self.shy = c.shy;
        Ok(())
    }
    /// Whether it is to be seen with the pointer over `near`.
    fn shows(&self, near: Option<Rect>) -> bool {
        self.shy.is_none_or(|s| near.is_some_and(|n| s.contains(n.cx(), n.cy())))
    }
    fn look(&mut self, f: &Flow, near: Option<Rect>, time: Duration) -> Result<()> {
        let on = self.shows(near);
        if self.seen != on {
            self.seen = on;
            fade(&self.root, None, on as u8 as f32, time, Duration::ZERO)?;
            if self.shy.is_some() && !time.is_zero() {
                scale(&self.root, None, if on { 1.0 } else { 0.86 }, f.quick, Duration::ZERO)?;
            }
        }
        if let Some(k) = &mut self.kids {
            k.point(f, near)?;
        }
        Ok(())
    }
}

/// All parts of a page, or of a part.
pub struct Cells {
    pub root: ContainerVisual,
    live: HashMap<u64, Live>,
    /// On their way out, and until when.
    gone: Vec<(u64, Live, Instant)>,
    near: Option<Rect>,
}

impl Cells {
    pub fn new(gfx: &Gfx) -> Result<Cells> {
        Ok(Cells { root: gfx.compositor.CreateContainerVisual()?, live: HashMap::new(), gone: vec![], near: None })
    }
    /// Match the parts on screen with the ones the view declared. What needs paint goes on the easel.
    pub fn sync(&mut self, f: &Flow, list: &[Cell], easel: &mut Easel) -> Result<()> {
        let first = self.live.is_empty() && self.gone.is_empty();
        let kids = self.root.Children()?;
        let mut old = std::mem::take(&mut self.live);
        // Something else in the very same place: what was there turns into it.
        let mut heirs: Vec<u64> = old.keys().filter(|id| list.iter().all(|c| c.id != **id)).copied().collect();
        for c in list {
            if !old.contains_key(&c.id) {
                if let Some(l) = heirs.iter().position(|id| old[id].r == c.r).and_then(|i| old.remove(&heirs.swap_remove(i))) {
                    old.insert(c.id, l);
                }
            }
        }
        let mut news = 0;
        // What is new waits until the others have made room for it.
        let busy = list.iter().filter_map(|c| Some(old.get(&c.id)?.r != c.r)).any(|m| m) || old.keys().any(|id| list.iter().all(|c| c.id != *id));
        let room = if !busy {
            Duration::ZERO
        } else if f.middle && f.sizes[1].0 < f.sizes[0].0 {
            f.go.mul_f32(0.30)
        } else if f.middle && f.sizes[1].1 > f.sizes[0].1 {
            // A taller notification has no lamp sliding across its text.
            // Let the sender appear before the previous lights fade away.
            f.go.mul_f32(0.31)
        } else if f.middle && f.sizes[1].0 > f.sizes[0].0 {
            f.go.mul_f32(0.83)
        } else {
            f.go.mul_f32(0.6)
        };
        for c in list {
            let mut fresh = false;
            let mut l = match old.remove(&c.id) {
                Some(l) => l,
                None => match self.gone.iter().position(|g| g.0 == c.id) {
                    // It turns around on its way out.
                    Some(i) => {
                        let mut l = self.gone.remove(i).1;
                        l.seen = true;
                        fade(&l.root, None, 1.0, f.come, Duration::ZERO)?;
                        scale(&l.root, None, 1.0, f.bounce, Duration::ZERO)?;
                        // Its way has led it away from where it was, too.
                        let r = px(c.r, f.scale);
                        for (name, at) in [(h!("Offset.X"), r.x), (h!("Offset.Y"), r.y)] {
                            go(&l.root, name, None, at, f.spring, Duration::ZERO)?;
                        }
                        l
                    }
                    None => {
                        fresh = true;
                        let l = Live::new(f, c)?;
                        kids.InsertAtTop(&l.root)?;
                        l
                    }
                },
            };
            l.sync(&Flow { still: f.still || first, ..*f }, c, self.near, easel, fresh)?;
            if fresh {
                l.seen = l.shows(self.near);
                if !l.seen {
                    put(&l.root, h!("Opacity"), 0.0)?;
                    scale(&l.root, None, 0.86, None, Duration::ZERO)?;
                } else if !f.still && !first && !f.come.is_zero() {
                    // One after the other, but nobody has to wait for the last.
                    let after = if f.middle { room + Duration::from_millis(9 * news.min(4)) } else { room + Duration::from_millis(22 * news.min(5)) };
                    news += 1;
                    fade(&l.root, Some(0.0), 1.0, f.come, after)?;
                    let r = px(c.r, f.scale);
                    let (dx, dy) = if f.middle && f.sizes[1].0 > f.sizes[0].0 {
                        // Enter at the corresponding point of the smaller glass.
                        // The page already compensates for the anchor shift.
                        let ratio = (f.sizes[0].0 / f.sizes[1].0).max(0.02);
                        scale(&l.root, Some(ratio), 1., f.spring, Duration::ZERO)?;
                        ((1. - ratio) * c.r.cx(), c.r.cy() * (1. - ratio) + (ratio * f.sizes[1].1 - f.sizes[0].1) * 0.5)
                    } else {
                        scale(&l.root, Some(0.965), 1.0, f.bounce, after)?;
                        f.along(c.r, f.sizes[1])
                    };
                    for (name, at, by) in [(h!("Offset.X"), r.x, dx), (h!("Offset.Y"), r.y, dy)] {
                        if by != 0.0 {
                            go(&l.root, name, Some(at - (by * f.scale).round()), at, f.spring, Duration::ZERO)?;
                        }
                    }
                }
            } else {
                l.look(f, self.near, f.turn)?;
            }
            self.live.insert(c.id, l);
        }
        for (id, l) in old {
            if f.still || f.go.is_zero() {
                kids.Remove(&l.root)?;
                continue;
            }
            // Those that take its place pass above it.
            kids.Remove(&l.root)?;
            kids.InsertAtBottom(&l.root)?;
            fade(&l.root, None, 0.0, f.go, Duration::ZERO)?;
            let r = px(l.r, f.scale);
            let (mut dx, mut dy) = f.along(l.r, f.sizes[0]);
            match f.shrink() {
                Some(s) => {
                    scale(&l.root, None, s, f.spring, Duration::ZERO)?;
                    dx += (s - 1.0) * (l.r.cx() - f.sizes[0].0 / 2.0);
                    dy += (s - 1.0) * l.r.cy() + (f.sizes[1].1 - s * f.sizes[0].1) * 0.5;
                }
                None => zoom(&l.root, None, 0.96, f.go)?,
            }
            for (name, at, by) in [(h!("Offset.X"), r.x, dx), (h!("Offset.Y"), r.y, dy)] {
                if by != 0.0 {
                    go(&l.root, name, None, at + (by * f.scale).round(), f.spring, Duration::ZERO)?;
                }
            }
            self.gone.push((id, l, f.now + f.go + Duration::from_millis(30)));
        }
        Ok(())
    }
    /// The pointer or the keyboard is over this place of the page now.
    pub fn point(&mut self, f: &Flow, near: Option<Rect>) -> Result<()> {
        if self.near == near {
            return Ok(());
        }
        self.near = near;
        self.live.values_mut().try_for_each(|l| l.look(f, near, f.turn))
    }
    /// Finish what was under way. Returns when to look again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let kids = self.root.Children();
        self.gone.retain(|(_, l, t)| {
            if now >= *t {
                let _ = kids.as_ref().map(|k| k.Remove(&l.root));
            }
            now < *t
        });
        let mut next = self.gone.iter().map(|g| g.2).min();
        let mut soon = |t: Option<Instant>| next = next.into_iter().chain(t).min();
        for l in self.live.values_mut() {
            l.spent.retain(|(v, t)| {
                if now >= *t {
                    let _ = l.root.Children().and_then(|k| k.Remove(v));
                }
                now < *t
            });
            soon(l.spent.iter().map(|s| s.1).min());
            if let Some(i) = &l.ink {
                soon(i.tick(now).ok().flatten());
            }
            if let Some(k) = &mut l.kids {
                soon(k.tick(now));
            }
        }
        next
    }
}
