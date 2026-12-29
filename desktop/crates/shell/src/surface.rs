//! A piece of glass together with what is in it. Painting happens only here; everything that
//! moves is handed to the compositor.
use crate::state::{Field, State, What};
use crate::ui::{draw_sprite, Ctx, Drawn, Light, Out, Run, Spot, Sprite, Ui};
use crate::views;
use smooth_compose::glass::{fade, go, scale, tone, ui_color, zoom, Shift};
use smooth_compose::parts::{glide, Caret, Frame, Glow, Lens, Marquee, View, Wave};
use smooth_compose::play;
use smooth_compose::{Cells, Easel, Flow, Gfx, Glass, GlassStyle, Layer, Mark, Painter, Shape};
use smooth_core::color::Color;
use smooth_core::config::Edge;
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Spring};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// What painting needs to know.
pub struct Cx<'a> {
    pub gfx: &'a Rc<Gfx>,
    pub st: &'a State,
    pub motion: Motion,
    pub ctx: Ctx,
    pub scale: f32,
    pub lens: &'a Lens,
}

/// How a page gets from one picture to the next.
#[derive(Clone, Copy)]
struct How {
    /// What has another place moves there like this; without a spring it is there at once.
    spring: Option<Spring>,
    /// How long something takes to look different.
    turn: Duration,
}
impl How {
    /// Nobody has seen it yet.
    const AT_ONCE: How = How { spring: None, turn: Duration::ZERO };
}

impl Cx<'_> {
    fn how(&self) -> How {
        How { spring: self.motion.follow(), turn: self.motion.turn() }
    }
    fn flow(&self, how: How, still: bool) -> Flow<'_> {
        let m = self.motion;
        Flow {
            gfx: self.gfx,
            scale: self.scale,
            now: Instant::now(),
            spring: how.spring,
            quick: how.spring.and(m.slip()),
            bounce: m.bounce(),
            turn: how.turn,
            come: m.content_in(),
            go: m.content_out(),
            flight: m.task_flight(),
            still,
            sizes: Default::default(),
            middle: false,
        }
    }
    /// How long a highlight takes to come up or go out.
    fn glow(&self) -> Duration {
        self.motion.content_in().mul_f32(0.6)
    }
}

const TILE: f32 = 480.0;
/// Where strip `i` begins and how high it is. It ends on a whole pixel, or two strips would share one,
/// and what is translucent would show a line there.
fn strip(i: i32, total: f32, k: f32) -> (f32, f32) {
    let tile = tile(k);
    let y = i as f32 * tile;
    // A hair less than whole pixels, as layers round up.
    (y, (tile - 0.01 / k).min(total - y).max(1.0))
}
fn tile(k: f32) -> f32 {
    (TILE * k).round() / k
}
/// How much an icon grows right under the pointer.
const GROWTH: f32 = 1.4;

pub fn px(r: Rect, k: f32) -> Rect {
    smooth_compose::cells::px(r, k)
}

/// One of the clickable places of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Chrome(usize),
    Body(usize),
}

/// What is on its way out: from where to take it, and when.
#[derive(Default)]
struct Gone(Vec<(ContainerVisual, Visual, Instant)>);
impl Gone {
    /// Take it away after a while.
    fn add(&mut self, host: &ContainerVisual, v: &impl Interface, time: Duration) -> Result<()> {
        self.0.push((host.clone(), v.cast()?, Instant::now() + time));
        Ok(())
    }
    /// Let it fade first.
    fn fade(&mut self, host: &ContainerVisual, v: &impl Interface, time: Duration) -> Result<()> {
        fade(v, None, 0.0, time, Duration::ZERO)?;
        self.add(host, v, time)
    }
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        // Touching the compositor without need would wake this thread again, forever.
        self.0.retain(|(host, v, t)| {
            if now >= *t {
                let _ = host.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        self.0.iter().map(|g| g.2).min()
    }
}

/// What is painted below the parts that live on their own.
struct Ground {
    layer: Layer,
    mark: Mark,
    size: (f32, f32),
}
impl Ground {
    fn new(cx: &Cx) -> Result<Ground> {
        Ok(Ground { layer: cx.gfx.layer()?, mark: Mark::EMPTY, size: (0.0, 0.0) })
    }
    /// `mark` sums up what it has to show now. It is only painted if that is something else.
    fn paint(&mut self, size: (f32, f32), k: f32, mark: Mark, time: Duration, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let was = std::mem::replace(&mut self.mark, mark);
        let sized = std::mem::replace(&mut self.size, size) != size;
        if was == mark && (mark == Mark::EMPTY || !sized && !self.layer.stale()) {
            return Ok(());
        }
        // Where there was nothing it fades in, otherwise one turns into the other.
        let bare = was == Mark::EMPTY;
        self.layer.turn(size.0, size.1, k, if bare { Duration::ZERO } else { time }, draw)?;
        if bare && !time.is_zero() {
            fade(&self.layer.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
}

/// What is chosen lies on a soft light, below everything else. It glides between places, and keeps up with what lies on it
/// when that moves.
fn light(slot: &mut Option<Frame>, cx: &Cx, host: &ContainerVisual, room: (f32, f32), at: Option<Light>, how: How) -> Result<()> {
    let k = cx.scale;
    let Some(l) = at else { return slot.as_ref().map_or(Ok(()), |f| f.hide(how.turn)) };
    let color = l.color(&cx.st.pal);
    if slot.is_none() {
        let f = Frame::new(cx.gfx, room, 0.0, color)?;
        host.Children()?.InsertAtBottom(&f.visual)?;
        *slot = Some(f);
    }
    let f = slot.as_ref().unwrap();
    f.color(color, how.turn)?;
    f.go(px(l.r, k), l.radius * k, how.spring.or(cx.motion.follow()), how.turn)
}
fn caret(slot: &mut Option<Caret>, gone: &mut Gone, cx: &Cx, host: &ContainerVisual, at: Option<Rect>, how: How) -> Result<()> {
    match (at, &slot) {
        (Some(r), Some(c)) => c.place(px(r, cx.scale), cx.motion.feedback()),
        (Some(r), None) => {
            let c = Caret::new(cx.gfx, cx.st.pal.accent)?;
            host.Children()?.InsertAtTop(&c.visual)?;
            c.place(px(r, cx.scale), None)?;
            *slot = Some(c);
            Ok(())
        }
        (None, Some(c)) => {
            gone.fade(host, &c.visual, how.turn)?;
            *slot = None;
            Ok(())
        }
        (None, None) => Ok(()),
    }
}

/// How a highlight gets from one place to another: within a list it slides, across the page it does not.
fn near(at: Option<Rect>, r: Rect, spring: Option<Spring>) -> Option<Spring> {
    spring.filter(|_| at.is_some_and(|a| (a.w - r.w).abs() < 1.0 && (a.cx() - r.cx()).abs().min((a.cy() - r.cy()).abs()) < 1.0 && (a.cx() - r.cx()).hypot(a.cy() - r.cy()) < r.w.max(r.h) * 1.6))
}

/// The scrolled part. Only what is near the view exists.
struct Body {
    view: View,
    /// The ground, in strips.
    strips: BTreeMap<i32, Ground>,
    cells: Cells,
    hover: Glow,
    light: Option<Frame>,
    focus: Glow,
    caret: Option<Caret>,
    thumb: SpriteVisual,
    ink: CompositionColorBrush,
    area: Rect,
    total: f32,
    scroll: f32,
    /// Where it was before, and until when some of that may still be seen.
    trail: Option<(f32, Instant)>,
    /// From where to where it has been looked up what there is.
    known: (f32, f32),
    gone: Gone,
    out: Out,
}

/// How long it takes at most until the scrolling has come to rest.
const GLIDE: Duration = Duration::from_millis(380);

impl Body {
    fn new(cx: &Cx, host: &ContainerVisual, area: Rect, total: f32) -> Result<Body> {
        let c = &cx.gfx.compositor;
        let k = cx.scale;
        let a = px(area, k);
        let view = View::new(cx.gfx, a, total * k, 26.0 * k, cx.ctx.h * k)?;
        let cells = Cells::new(cx.gfx)?;
        let room = (a.w, total * k);
        let (hover, focus) = (Glow::new(cx.gfx, room, 0.0, cx.st.pal.glow)?, Glow::new(cx.gfx, room, (2.0 * k).round(), cx.st.pal.text)?);
        let kids = view.scroller.Children()?;
        for v in [&cells.root, hover.visual(), focus.visual()] {
            kids.InsertAtTop(v)?;
        }
        let ink = c.CreateColorBrushWithColor(ui_color(cx.st.pal.faint))?;
        let thumb = c.CreateSpriteVisual()?;
        thumb.SetBrush(&ink)?;
        thumb.SetOpacity(0.0)?;
        host.Children()?.InsertAtTop(&view.visual)?;
        host.Children()?.InsertAtTop(&thumb)?;
        Ok(Body {
            view,
            strips: BTreeMap::new(),
            cells,
            hover,
            light: None,
            focus,
            caret: None,
            thumb,
            ink,
            area,
            total,
            scroll: 0.0,
            trail: None,
            known: (0.0, 0.0),
            gone: Gone::default(),
            out: Out::default(),
        })
    }
    /// Bring everything near the view in line with the state. Without `again` nothing but the view
    /// has changed.
    fn paint(&mut self, cx: &Cx, w: &What, how: How, again: bool) -> Result<()> {
        let k = cx.scale;
        let inside = |y: f32| y.clamp(0.0, self.total);
        let (mut top, mut end) = (self.scroll, self.scroll + self.area.h);
        if !again && inside(top - 40.0) >= self.known.0 && inside(end + 40.0) <= self.known.1 {
            return Ok(());
        }
        // What it passes on its way to another place has to be there as well.
        if let Some((was, _)) = self.trail.filter(|t| Instant::now() < t.1) {
            const FAR: f32 = 5000.0;
            (top, end) = (top.min(was.max(top - FAR)), end.max((was + self.area.h).min(end + FAR)));
        }
        self.known = (inside(top - 280.0), inside(end + 280.0));
        let room = (self.area.w, self.total);
        let window = rect(0.0, self.known.0, self.area.w, self.known.1 - self.known.0);
        let mut out = Out::default();
        let ground = cx.gfx.look(room, k, window, |p| {
            let mut ui = Ui::run(p, cx.st, cx.ctx, Run::Look);
            views::body(&mut ui, w);
            out = ui.out;
        })?;
        if ground != Mark::EMPTY || !self.strips.is_empty() {
            self.ground(cx, w, if again { how.turn } else { Duration::ZERO })?;
        }
        let mut easel = Easel::default();
        self.cells.sync(&cx.flow(how, !again), &out.cells, &mut easel)?;
        if !easel.is_empty() {
            cx.gfx.look(room, k, window, |p| views::body(&mut Ui::run(p, cx.st, cx.ctx, Run::Cells(&mut easel)), w))?;
        }
        easel.done()?;
        self.out = out;
        let host = &self.view.scroller;
        light(&mut self.light, cx, host, (self.area.w * k, self.total * k), self.out.light, how)?;
        caret(&mut self.caret, &mut self.gone, cx, host, self.out.caret, how)
    }
    fn ground(&mut self, cx: &Cx, w: &What, time: Duration) -> Result<()> {
        let k = cx.scale;
        let tile = tile(k);
        let last = ((self.total / tile).ceil() as i32 - 1).max(0);
        let at = |y: f32| ((y / tile).floor() as i32).clamp(0, last);
        let (from, to) = (at(self.known.0), at(self.known.1 - 0.5));
        let host = &self.view.scroller;
        let gone = &mut self.gone;
        self.strips.retain(|i, g| {
            let keep = (from..=to).contains(i);
            if !keep {
                let _ = gone.add(host, &g.layer.visual, GLIDE);
            }
            keep
        });
        let room = rect(0.0, 0.0, self.area.w, self.total);
        for i in from..=to {
            let (y, h) = strip(i, self.total, k);
            let mark = cx.gfx.look((room.w, room.h), k, rect(0.0, y, room.w, h), |p| views::body(&mut Ui::run(p, cx.st, cx.ctx, Run::Ground), w))?;
            if mark == Mark::EMPTY && !self.strips.contains_key(&i) {
                continue;
            }
            let g = match self.strips.entry(i) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let g = e.insert(Ground::new(cx)?);
                    g.layer.visual.SetOffset(Vector3 { X: 0.0, Y: (y * k).round(), Z: 0.0 })?;
                    host.Children()?.InsertAtBottom(&g.layer.visual)?;
                    g
                }
            };
            g.paint((room.w, h), k, mark, time, |p| p.inner(room.offset(0.0, -y), |p| views::body(&mut Ui::run(p, cx.st, cx.ctx, Run::Ground), w)))?;
        }
        Ok(())
    }
    /// It lies elsewhere now, or is longer or shorter.
    fn resize(&mut self, cx: &Cx, area: Rect, total: f32, spring: Option<Spring>) -> Result<()> {
        if (self.area, self.total) == (area, total) {
            return Ok(());
        }
        let k = cx.scale;
        let a = px(area, k);
        (self.area, self.total) = (area, total);
        self.view.go(a, total * k, spring)?;
        self.hover.room(a.w, total * k)?;
        self.focus.room(a.w, total * k)?;
        if let Some(f) = &self.light {
            f.room(a.w, total * k)?;
        }
        let to = self.scroll.clamp(0.0, self.limit());
        if to != self.scroll {
            self.leave_from(self.scroll, to);
            glide(&self.view.scroller, 0.0, -(to * k).round(), spring)?;
        }
        self.mark(k, spring)
    }
    /// Other colours. What is painted follows by itself.
    fn tint(&mut self, cx: &Cx, time: Duration) -> Result<()> {
        let pal = &cx.st.pal;
        self.hover.color(pal.glow, time)?;
        self.focus.color(pal.text, time)?;
        if let (Some(f), Some(l)) = (&self.light, self.out.light) {
            f.color(l.color(pal), time)?;
        }
        self.caret.as_ref().map_or(Ok(()), |c| c.color(pal.accent, time))?;
        tone(&self.ink, pal.faint, time)
    }
    /// Scroll no further than it takes to see all of `r`.
    fn show(&mut self, cx: &Cx, w: &What, r: Rect) -> Result<()> {
        let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
        // Clear of the edges, where everything fades. At the top the heading above it comes along.
        const EDGE: f32 = 24.0;
        if r.y < 60.0 {
            self.go(cx, w, 0.0, spring)
        } else if r.y - EDGE < self.scroll {
            self.go(cx, w, r.y - EDGE, spring)
        } else if r.bottom() + EDGE > self.scroll + self.area.h {
            self.go(cx, w, r.bottom() + EDGE - self.area.h, spring)
        } else {
            Ok(())
        }
    }
    fn limit(&self) -> f32 {
        (self.total - self.area.h).max(0.0)
    }
    /// Put the mark on the right edge where the scrolling has got to.
    fn mark(&self, k: f32, spring: Option<Spring>) -> Result<()> {
        let h = (self.area.h * self.area.h / self.total.max(1.0)).max(24.0).min(self.area.h);
        let y = self.area.y + (self.area.h - h) * self.scroll / self.limit().max(1.0);
        go(&self.thumb, h!("Size.X"), None, (3.0 * k).round(), None, Duration::ZERO)?;
        go(&self.thumb, h!("Size.Y"), None, h * k, spring, Duration::ZERO)?;
        glide(&self.thumb, ((self.area.right() - 4.0) * k).round(), y * k, spring)
    }
    /// The target of the scrolling is another one; remember where it comes from.
    fn leave_from(&mut self, at: f32, to: f32) {
        let now = Instant::now();
        // It may not even have got to where it was heading.
        let was = self.trail.filter(|t| now < t.1).map(|t| t.0).filter(|w| (w - to).abs() > (at - to).abs()).unwrap_or(at);
        self.trail = Some((was, now + GLIDE));
        self.scroll = to;
    }
    fn go(&mut self, cx: &Cx, w: &What, to: f32, spring: Option<Spring>) -> Result<()> {
        let to = to.clamp(0.0, self.limit());
        if to == self.scroll {
            return Ok(());
        }
        self.leave_from(self.scroll, to);
        self.paint(cx, w, cx.how(), false)?;
        glide(&self.view.scroller, 0.0, -(to * cx.scale).round(), spring)?;
        // Show for a moment where we are.
        self.mark(cx.scale, spring)?;
        let a = cx.gfx.compositor.CreateScalarKeyFrameAnimation()?;
        for (t, v) in [(0.1, 1.0), (0.6, 1.0), (1.0, 0.0)] {
            a.InsertKeyFrame(t, v)?;
        }
        a.SetDuration(smooth_compose::glass::span(Duration::from_millis(900)))?;
        self.thumb.StartAnimation(h!("Opacity"), &a)
    }
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        let strips = self.strips.values().filter_map(|g| g.layer.tick(now).ok().flatten()).min();
        self.gone.tick(now).into_iter().chain(strips).chain(self.cells.tick(now)).min()
    }
}

/// A sprite on screen. A picture has two parts: the outer one glides to its place and grows under
/// the pointer, the picture inside gives way and hops.
struct Live {
    sprite: Sprite,
    pic: Option<(ContainerVisual, Layer)>,
    dot: Option<Frame>,
}

/// What can happen to a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Poke {
    Down,
    Up,
    /// So many units high.
    Hop(f32),
    Dip,
}
/// How far a hop goes when something opens, and when it only comes to the front.
pub const LEAP: f32 = 15.0;
pub const STEP: f32 = 6.0;

/// One content of the glass. Another panel is a new page fading in; another list under the same
/// chrome cross-fades only the list. Everything else happens in place: what a view declares as a cell
/// glides, comes and goes on its own, and the rest turns from one picture into the other.
pub struct Page {
    root: ContainerVisual,
    above: ContainerVisual,
    chrome: Ground,
    cells: Cells,
    /// Keeps the content where it is while the glass takes on another size.
    shift: Shift,
    center_y: bool,
    /// In pixels.
    size: Rect,
    body: Option<Body>,
    hover: Glow,
    light: Option<Frame>,
    focus: Glow,
    caret: Option<Caret>,
    wave: Option<(Rect, Color, Wave)>,
    marquee: Option<(Rect, String, Marquee)>,
    sprites: HashMap<String, Live>,
    gone: Gone,
    turned: bool,
    /// Where the pointer is, and where the keyboard.
    over: Option<Place>,
    keys: Option<Place>,
    /// Follows the pointer, so it is not told where to be.
    pub held: Option<String>,
    pub out: Out,
}

impl Page {
    fn new(cx: &Cx, glass: &Glass) -> Result<Page> {
        let c = &cx.gfx.compositor;
        let (root, above) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let (chrome, cells) = (Ground::new(cx)?, Cells::new(cx.gfx)?);
        let (hover, focus) = (Glow::new(cx.gfx, (0.0, 0.0), 0.0, cx.st.pal.glow)?, Glow::new(cx.gfx, (0.0, 0.0), (2.0 * cx.scale).round(), cx.st.pal.text)?);
        let kids = root.Children()?;
        kids.InsertAtTop(&chrome.layer.visual)?;
        for v in [&cells.root, hover.visual(), focus.visual()] {
            kids.InsertAtTop(v)?;
        }
        glass.content.Children()?.InsertAtTop(&root)?;
        glass.above.Children()?.InsertAtTop(&above)?;
        Ok(Page {
            root,
            above,
            chrome,
            cells,
            shift: Shift::new(cx.gfx)?,
            center_y: false,
            size: Rect::default(),
            body: None,
            hover,
            light: None,
            focus,
            caret: None,
            wave: None,
            marquee: None,
            sprites: HashMap::new(),
            gone: Gone::default(),
            turned: false,
            over: None,
            keys: None,
            held: None,
            out: Out::default(),
        })
    }

    /// The list that was there fades out under the new one, then goes.
    fn retire(&mut self, old: Body, out: Duration) -> Result<()> {
        self.gone.fade(&self.root, &old.thumb, out)?;
        self.gone.fade(&self.root, &old.view.visual, out)
    }

    /// Be as large as the glass is going to be. What is in it stays where it is and goes along with
    /// the glass to its new place.
    fn fit(&mut self, cx: &Cx, glass: &Glass, r: Rect, spring: Option<Spring>, center_y: bool) -> Result<()> {
        let p = px(r, cx.scale);
        let was = std::mem::replace(&mut self.size, p);
        if (p.w, p.h) == (was.w, was.h) && self.center_y == center_y {
            return Ok(());
        }
        self.center_y = center_y;
        glass.pin(&self.root, p.w, p.h, &self.shift, center_y)?;
        glass.pin(&self.above, p.w, p.h, &self.shift, center_y)?;
        if was != Rect::default() {
            let (ax, ay) = glass.anchor();
            self.shift.catch((p.w - was.w) * ax, (p.h - was.h) * if center_y { 0.5 } else { ay }, spring)?;
        }
        self.hover.room(p.w, p.h)?;
        self.focus.room(p.w, p.h)?;
        self.light.as_ref().map_or(Ok(()), |f| f.room(p.w, p.h))
    }

    /// `at`: the glass' target in units of the interface. `swap`: another list under the same
    /// chrome, so the list cross-fades and starts at its top, however alike the two lists are.
    fn paint(&mut self, cx: &Cx, glass: &Glass, w: &What, at: Rect, how: How, swap: bool) -> Result<()> {
        let k = cx.scale;
        let size = (at.w, at.h);
        let was = if self.size == Rect::default() { size } else { (self.size.w / k, self.size.h / k) };
        let middle = matches!(w,What::Island(i) if matches!(i,smooth_core::config::Island::Activity|smooth_core::config::Island::Ai) && cx.st.cfg.bar.above(*i));
        self.fit(cx, glass, at, how.spring, middle)?;
        let all = rect(0.0, 0.0, at.w, at.h);
        let mut out = Out::default();
        let mark = cx.gfx.look(size, k, all, |p| {
            let mut ui = Ui::run(p, cx.st, cx.ctx, Run::Look);
            views::draw(&mut ui, w);
            out = ui.out;
        })?;
        self.chrome.paint(size, k, mark, how.turn, |p| views::draw(&mut Ui::run(p, cx.st, cx.ctx, Run::Ground), w))?;
        let mut easel = Easel::default();
        self.cells.sync(&Flow { sizes: [was, size], middle, ..cx.flow(how, false) }, &out.cells, &mut easel)?;
        if !easel.is_empty() {
            cx.gfx.look(size, k, all, |p| views::draw(&mut Ui::run(p, cx.st, cx.ctx, Run::Cells(&mut easel)), w))?;
        }
        easel.done()?;
        self.out = out;
        self.parts(cx, how)?;
        self.sprites(cx, how, false)?;

        let (old, into) = (self.body.take(), if how.turn.is_zero() { Duration::ZERO } else { cx.motion.content_in() });
        let out = into.min(cx.motion.content_out());
        match self.out.body {
            Some((area, total)) => {
                let mut b = match old {
                    Some(mut b) if !swap => {
                        b.resize(cx, area, total, how.spring)?;
                        b.paint(cx, w, how, true)?;
                        b
                    }
                    old => {
                        let mut b = Body::new(cx, &self.root, area, total)?;
                        b.paint(cx, w, How::AT_ONCE, true)?;
                        // It must be in its place before it is seen for the first time.
                        b.mark(k, None)?;
                        if !into.is_zero() {
                            let v = &b.view.visual;
                            // What was there is on its way out first: two lists at once cannot be read.
                            fade(v, Some(0.0), 1.0, into, out.mul_f32(0.55))?;
                            if cx.motion.pro() {
                                v.SetCenterPoint(Vector3 { X: area.w * k * 0.5, Y: area.h * k * 0.35, Z: 0.0 })?;
                                scale(v, Some(0.977), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                            }
                        }
                        old.map_or(Ok(()), |o| self.retire(o, out))?;
                        b
                    }
                };
                b.out.body = None;
                self.body = Some(b);
            }
            None => old.map_or(Ok(()), |o| self.retire(o, out))?,
        }
        if swap {
            // Places have new numbers: no frame may stay on the place it had.
            self.hover(cx, None)?;
            self.focus(cx, w, None)?;
        }
        Ok(())
    }
    /// Which places there are, in short.
    fn names(&self) -> u64 {
        let mut h = DefaultHasher::new();
        for o in [Some(&self.out), self.body.as_ref().map(|b| &b.out)].into_iter().flatten() {
            o.spots.len().hash(&mut h);
            o.spots.iter().for_each(|s| s.label.hash(&mut h));
        }
        h.finish()
    }
    /// Other colours. What is painted follows by itself.
    fn tint(&mut self, cx: &Cx, time: Duration) -> Result<()> {
        let pal = &cx.st.pal;
        self.hover.color(pal.glow, time)?;
        self.focus.color(pal.text, time)?;
        if let (Some(f), Some(l)) = (&self.light, self.out.light) {
            f.color(l.color(pal), time)?;
        }
        self.caret.as_ref().map_or(Ok(()), |c| c.color(pal.accent, time))?;
        self.sprites(cx, How { turn: time, ..cx.how() }, true)?;
        self.body.as_mut().map_or(Ok(()), |b| b.tint(cx, time))
    }

    fn parts(&mut self, cx: &Cx, how: How) -> Result<()> {
        let k = cx.scale;
        let root = self.root.clone();
        light(&mut self.light, cx, &root, (self.size.w, self.size.h), self.out.light, how)?;
        // Something new in a place comes up while the old one goes out.
        let come = |v: &dyn Fn() -> Result<Visual>| -> Result<()> {
            let v = v()?;
            root.Children()?.InsertAtTop(&v)?;
            if how.turn.is_zero() {
                return Ok(());
            }
            fade(&v, Some(0.0), 1.0, how.turn, Duration::ZERO)
        };
        let same = |a: Rect, b: Rect| (a.w, a.h) == (b.w, b.h);
        let want = self.out.wave.map(|(r, c)| (px(r, k), c));
        match (&mut self.wave, want) {
            (Some((at, col, w)), Some((r, c))) if same(*at, r) => {
                if std::mem::replace(at, r) != r {
                    glide(&w.visual, r.x, r.y, how.spring)?;
                }
                if std::mem::replace(col, c) != c {
                    w.color(c, how.turn)?;
                }
            }
            (was, want) => {
                if let Some(w) = was.take() {
                    self.gone.fade(&root, &w.2.visual, how.turn)?;
                }
                if let Some((r, c)) = want {
                    let w = Wave::new(cx.gfx, r, c)?;
                    come(&|| w.visual.cast())?;
                    self.wave = Some((r, c, w));
                }
            }
        }
        let want = self.out.marquee.clone().map(|(r, t, s)| (px(r, k), t, s));
        match (&mut self.marquee, want) {
            (Some((at, text, m)), Some((r, t, _))) if same(*at, r) && *text == t => {
                if std::mem::replace(at, r) != r {
                    glide(&m.visual, r.x, r.y, how.spring)?;
                }
            }
            (was, want) => {
                if let Some(m) = was.take() {
                    self.gone.fade(&root, &m.2.visual, how.turn)?;
                }
                if let Some((r, t, s)) = want {
                    let m = Marquee::new(cx.gfx, r, k, &t, s)?;
                    come(&|| m.visual.cast())?;
                    self.marquee = Some((r, t, m));
                }
            }
        }
        caret(&mut self.caret, &mut self.gone, cx, &root, self.out.caret, how)
    }

    /// Match the sprites on screen with the ones the view declared: move, change, add, remove.
    fn sprites(&mut self, cx: &Cx, how: How, tinted: bool) -> Result<()> {
        let k = cx.scale;
        let kids = self.above.Children()?;
        let list = std::mem::take(&mut self.out.sprites);
        let first = self.sprites.is_empty();
        let mut old = std::mem::take(&mut self.sprites);
        for s in &list {
            let r = px(s.r, k);
            let was = old.remove(&s.key);
            let fresh = was.is_none();
            let mut live = was.unwrap_or(Live { sprite: s.clone(), pic: None, dot: None });
            let q = r.h / 2.0;
            match &s.draw {
                Drawn::Dot(col) => {
                    if live.dot.is_none() {
                        let f = Frame::new(cx.gfx, (self.size.w * 4.0, self.size.h * 2.0), 0.0, *col)?;
                        kids.InsertAtBottom(&f.visual)?;
                        live.dot = Some(f);
                    }
                    let d = live.dot.as_ref().unwrap();
                    if live.sprite.draw != s.draw {
                        d.color(*col, how.turn)?;
                    }
                    d.go(r, q, how.spring.and(cx.motion.follow()), cx.motion.content_in())?;
                }
                _ => {
                    if live.pic.is_none() {
                        let (holder, l) = (cx.gfx.compositor.CreateContainerVisual()?, cx.gfx.layer()?);
                        l.stretch()?;
                        holder.Children()?.InsertAtTop(&l.visual)?;
                        kids.InsertAtTop(&holder)?;
                        live.pic = Some((holder, l));
                    }
                    let (holder, l) = live.pic.as_ref().unwrap();
                    let sized = fresh || (live.sprite.r.w, live.sprite.r.h) != (s.r.w, s.r.h);
                    if sized || live.sprite.draw != s.draw || l.stale() || tinted && !matches!(s.draw, Drawn::Icon(..)) {
                        // Twice the pixels where the picture may grow.
                        let more = if s.magnify { 2.0 } else { 1.0 };
                        l.turn(s.r.w, s.r.h, k * more, how.turn, |p| {
                            let a = p.area();
                            draw_sprite(p, &cx.st.pal, &s.draw, a)
                        })?;
                    }
                    if sized {
                        for (name, to) in [(h!("Size.X"), r.w), (h!("Size.Y"), r.h)] {
                            go(&l.visual, name, None, to, how.spring.filter(|_| !fresh), Duration::ZERO)?;
                        }
                        holder.SetSize(Vector2 { X: r.w, Y: r.h })?;
                        // It stands on the edge of the screen; the mark turns around its middle.
                        let ground = if s.draw == Drawn::Mark { r.h / 2.0 } else { self.ground(cx, r.h) };
                        l.visual.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: ground, Z: 0.0 })?;
                    }
                    if sized && s.magnify {
                        holder.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: self.ground(cx, r.h), Z: 0.0 })?;
                    }
                    if fresh && s.magnify && cx.st.cfg.bar.magnify && !cx.motion.reduced {
                        cx.lens.attach(&holder.cast()?, 92.0 * k, GROWTH)?;
                    }
                    if self.held.as_deref() != Some(&s.key) {
                        glide(holder, r.x, r.y, how.spring.and(cx.motion.follow()).filter(|_| !fresh))?;
                    }
                    if fresh && !first {
                        fade(holder, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        scale(&l.visual, Some(0.35), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    }
                }
            }
            live.sprite = s.clone();
            self.sprites.insert(s.key.clone(), live);
        }
        let out = cx.motion.popover();
        for (_, l) in old {
            match (&l.pic, &l.dot) {
                (Some((holder, l)), _) => {
                    zoom(&l.visual, None, 0.4, out)?;
                    self.gone.fade(&self.above, holder, out)?;
                }
                (_, Some(d)) => self.gone.fade(&self.above, &d.visual, out)?,
                _ => {}
            }
        }
        self.out.sprites = list;
        Ok(())
    }
    /// Put a held sprite under the pointer.
    pub fn carry(&self, key: &str, x: f32, k: f32) -> Result<()> {
        if let Some((l, s)) = self.sprites.get(key).and_then(|l| Some((l.pic.as_ref()?, &l.sprite))) {
            glide(&l.0, ((x - s.r.w / 2.0) * k).round(), (s.r.y * k).round(), None)?;
        }
        Ok(())
    }

    /// The side of a picture that is towards the edge of the screen.
    fn ground(&self, cx: &Cx, h: f32) -> f32 {
        if cx.st.cfg.bar.edge == Edge::Bottom {
            h
        } else {
            0.0
        }
    }
    /// Let a picture feel what happened to it.
    pub fn poke(&self, cx: &Cx, key: &str, p: Poke) -> Result<()> {
        let Some((_, l)) = self.sprites.get(key).and_then(|l| l.pic.as_ref()) else { return Ok(()) };
        let up = if cx.st.cfg.bar.edge == Edge::Bottom { cx.scale } else { -cx.scale };
        let v: Visual = l.visual.cast()?;
        match p {
            _ if cx.motion.reduced => Ok(()),
            Poke::Down => scale(&v, None, 0.8, cx.motion.feedback(), Duration::ZERO),
            Poke::Up => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            Poke::Hop(_) if cx.motion.hop().is_zero() => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            // A smaller hop takes less time.
            Poke::Hop(high) => play::hop(&v, high * up, cx.motion.hop().mul_f32((high / LEAP).sqrt().min(1.0))),
            Poke::Dip => play::dip(&v, 7.0 * up, cx.motion.bounce()),
        }
    }
    /// One offset per app, leaving scale to magnification and clicks. Never replay mid-flight.
    pub fn ripple(&self, x: f32, scale: f32, spring: Option<Spring>, duration: Duration) -> Result<()> {
        let Some(bar) = spring.filter(|s| s.zeta < 1.0) else { return Ok(()) };
        let icon = Spring::new(bar.omega * 1.5, bar.zeta - 0.08);
        for l in self.sprites.values().filter(|l| l.sprite.magnify) {
            let Some((_, p)) = &l.pic else { continue };
            let far = (l.sprite.r.cx() - x).abs();
            let after = duration.mul_f32(0.22 * (1.0 - (-far / 320.0).exp()));
            go(&p.visual, h!("Offset.Y"), Some(scale * 16.0), 0.0, Some(icon), after)?;
        }
        Ok(())
    }
    /// The mark lies on its side while Start is open.
    pub fn turn(&mut self, cx: &Cx, on: bool) -> Result<()> {
        if std::mem::replace(&mut self.turned, on) == on {
            return Ok(());
        }
        match self.sprites.values().find(|l| l.sprite.draw == Drawn::Mark).and_then(|l| l.pic.as_ref()) {
            Some((_, l)) => go(&l.visual, h!("RotationAngleInDegrees"), None, if on { 90.0 } else { 0.0 }, cx.motion.panel(), Duration::ZERO),
            None => Ok(()),
        }
    }

    /// A place gives way under the finger and lights up from there; `None` when it is let go.
    pub fn press(&mut self, cx: &Cx, p: Place, at: Option<(f32, f32)>) -> Result<()> {
        let k = cx.scale;
        let frame = match p {
            Place::Chrome(_) => Some(&self.hover),
            Place::Body(_) => self.body.as_ref().map(|b| &b.hover),
        };
        if let Some(f) = frame {
            let (by, on) = if at.is_some() { (2.0 * k, cx.motion.feedback()) } else { (0.0, cx.motion.bounce()) };
            f.squeeze(by, on)?;
        }
        let time = cx.motion.bloom();
        let Some(((x, y), (r, q))) = at.zip(self.spot(p).and_then(|s| Some((s.r, s.glow?)))).filter(|_| !time.is_zero()) else { return Ok(()) };
        let c = cx.st.pal.glow;
        let light = c.alpha((c.a * 3.2).min(0.5));
        // Above what is painted, below what moves.
        let (host, above, x, y): (_, Visual, _, _) = match (p, &self.body) {
            (Place::Body(_), Some(b)) => (b.view.scroller.clone(), b.hover.visual().cast()?, x - b.area.x, y - b.area.y + b.scroll),
            _ => (self.root.clone(), self.hover.visual().cast()?, x, y),
        };
        let v = play::bloom(cx.gfx, px(r, k), q * k, (x * k, y * k), light, time)?;
        host.Children()?.InsertAbove(&v, &above)?;
        self.gone.add(&host, &v, time)
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        if let Some(w) = &self.wave {
            let _ = w.2.set(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.wave.is_some()
    }

    /// What is at a point of the page. Later spots lie on top of earlier ones.
    pub fn hit(&self, x: f32, y: f32) -> Option<Place> {
        if let Some(b) = self.body.as_ref().filter(|b| b.area.contains(x, y)) {
            let (bx, by) = (x - b.area.x, y - b.area.y + b.scroll);
            return b.out.spots.iter().rposition(|s| s.r.contains(bx, by)).map(Place::Body);
        }
        self.out.spots.iter().rposition(|s| s.r.contains(x, y)).map(Place::Chrome)
    }
    pub fn spot(&self, p: Place) -> Option<&Spot> {
        match p {
            Place::Chrome(i) => self.out.spots.get(i),
            Place::Body(i) => self.body.as_ref()?.out.spots.get(i),
        }
    }
    /// Where something of this name is now that was at `p`, or the row that took its place in a list.
    pub fn find(&self, label: &str, p: Place) -> Option<Place> {
        let far = |q: &Place| match (p, *q) {
            (Place::Chrome(a), Place::Chrome(b)) | (Place::Body(a), Place::Body(b)) => a.abs_diff(b),
            _ => 10_000,
        };
        let all = self.order();
        let of = |f: &dyn Fn(&Spot) -> bool| all.iter().filter(|q| self.spot(**q).is_some_and(f)).min_by_key(|q| far(q)).copied();
        of(&|s| s.label == label).or_else(|| of(&|s| s.take.is_some()).filter(|q| matches!((p, q), (Place::Body(_), Place::Body(_)))))
    }
    /// Where a spot is on the page, scrolling included.
    pub fn place(&self, p: Place) -> Option<Rect> {
        let r = self.spot(p)?.r;
        Some(match (p, &self.body) {
            (Place::Body(_), Some(b)) => r.offset(b.area.x, b.area.y - b.scroll),
            _ => r,
        })
    }
    /// Whether something in the scrolled part can be seen.
    pub fn in_view(&self, r: Rect) -> bool {
        self.body.as_ref().is_none_or(|b| r.bottom() > b.area.y + 2.0 && r.y < b.area.bottom() - 2.0)
    }
    /// All places in reading order: what is above the scrolled part, the part itself, the rest.
    pub fn order(&self) -> Vec<Place> {
        let chrome = (0..self.out.spots.len()).map(Place::Chrome);
        let Some(b) = &self.body else { return chrome.collect() };
        let (top, bottom): (Vec<_>, Vec<_>) = chrome.partition(|p| matches!(p, Place::Chrome(i) if self.out.spots[*i].r.y < b.area.y));
        top.into_iter().chain((0..b.out.spots.len()).map(Place::Body)).chain(bottom).collect()
    }
    /// The place of a field's text on the page and the size of its letters.
    pub fn edit(&self, f: Field) -> Option<(Rect, f32)> {
        let find = |o: &Out| o.edits.iter().find(|e| e.0 == f).map(|e| (e.1, e.2));
        find(&self.out).or_else(|| {
            let b = self.body.as_ref()?;
            find(&b.out).map(|(r, s)| (r.offset(b.area.x, b.area.y - b.scroll), s))
        })
    }
    /// The caret on the page, for input methods.
    pub fn caret(&self) -> Option<Rect> {
        self.out.caret.or_else(|| {
            let b = self.body.as_ref()?;
            b.out.caret.map(|r| r.offset(b.area.x, b.area.y - b.scroll))
        })
    }

    pub fn hover(&mut self, cx: &Cx, p: Option<Place>) -> Result<()> {
        self.over = p;
        let k = cx.scale;
        let glow = p.and_then(|p| self.spot(p).and_then(|s| Some((p, px(s.r, k), s.glow? * k))));
        let (time, spring) = (cx.glow(), cx.motion.feedback());
        match glow {
            Some((Place::Chrome(_), r, q)) => self.hover.go(cx.gfx, r, q, near(self.hover.at(), r, spring), spring, time)?,
            _ => self.hover.hide(time)?,
        }
        if let Some(b) = &mut self.body {
            match glow {
                Some((Place::Body(_), r, q)) => b.hover.go(cx.gfx, r, q, near(b.hover.at(), r, spring), spring, time)?,
                _ => b.hover.hide(time)?,
            }
        }
        self.approach(cx)
    }

    /// The frame that shows where the keyboard is.
    pub fn focus(&mut self, cx: &Cx, w: &What, p: Option<Place>) -> Result<()> {
        self.keys = p;
        let k = cx.scale;
        let frame = p.and_then(|p| self.spot(p).map(|s| (p, s.r, px(s.r, k), s.glow.unwrap_or(10.0) * k)));
        let (time, spring) = (cx.glow(), cx.motion.follow());
        match frame {
            Some((Place::Chrome(_), _, r, q)) => self.focus.go(cx.gfx, r, q, near(self.focus.at(), r, spring), spring, time)?,
            _ => self.focus.hide(time)?,
        }
        if let Some(b) = &mut self.body {
            match frame {
                Some((Place::Body(_), at, r, q)) => {
                    b.focus.go(cx.gfx, r, q, near(b.focus.at(), r, spring), spring, time)?;
                    b.show(cx, w, at)?;
                }
                _ => b.focus.hide(time)?,
            }
        }
        self.approach(cx)
    }
    /// What can be done with a row shows where the pointer is, or else the keyboard.
    fn approach(&mut self, cx: &Cx) -> Result<()> {
        let at = self.over.or(self.keys);
        let r = at.and_then(|p| self.spot(p)).map(|s| s.r);
        let flow = cx.flow(cx.how(), false);
        let body = matches!(at, Some(Place::Body(_)));
        self.cells.point(&flow, r.filter(|_| !body))?;
        self.body.as_mut().map_or(Ok(()), |b| b.cells.point(&flow, r.filter(|_| body)))
    }

    /// Bring what is selected in the scrolled part into view.
    pub fn reveal(&mut self, cx: &Cx, w: &What) -> Result<()> {
        match self.body.as_mut().and_then(|b| Some((b.out.light?.r, b))) {
            Some((r, b)) => b.show(cx, w, r),
            None => Ok(()),
        }
    }
    /// Returns whether there was anything to scroll. The pointer may be anywhere on the page.
    pub fn scroll(&mut self, cx: &Cx, w: &What, by: f32) -> Result<bool> {
        let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
        match self.body.as_mut().filter(|b| b.limit() > 0.0) {
            Some(b) => b.go(cx, w, b.scroll + by, spring).map(|_| true),
            None => Ok(false),
        }
    }

    fn leave(&self, time: Duration) -> Result<()> {
        fade(&self.root, None, 0.0, time, Duration::ZERO)?;
        fade(&self.above, None, 0.0, time, Duration::ZERO)
    }
    fn remove(&self, glass: &Glass) {
        let _ = glass.content.Children().and_then(|c| c.Remove(&self.root));
        let _ = glass.above.Children().and_then(|c| c.Remove(&self.above));
    }
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut layers: Vec<&Layer> = self.sprites.values().filter_map(|l| Some(&l.pic.as_ref()?.1)).collect();
        layers.push(&self.chrome.layer);
        let painted = layers.into_iter().filter_map(|l| l.tick(now).ok().flatten()).min();
        self.gone.tick(now).into_iter().chain(painted).chain(self.cells.tick(now)).chain(self.body.as_mut().and_then(|b| b.tick(now))).min()
    }
}

pub struct Surface {
    pub what: What,
    key: views::Key,
    /// The list under the chrome changed since anyone asked: places have new numbers.
    pub swapped: bool,
    pub glass: Glass,
    pub page: Page,
    old: Vec<(Page, Instant, views::Key)>,
    /// Where it is or is heading, in units of the interface.
    pub rect: Rect,
    /// How it is getting there.
    pub spring: Option<Spring>,
}

impl Surface {
    /// `anchor`: the point that stays while the glass grows.
    pub fn new(cx: &Cx, style: &GlassStyle, overlay: (f32, f32), what: &What, r: Rect, anchor: (f32, f32)) -> Result<Surface> {
        let glass = Glass::new(cx.gfx, overlay)?;
        if matches!(what, What::Menu(_)) {
            glass.over()?;
        }
        glass.style(style, &cx.st.pal, cx.motion.pro(), Self::lens(cx, what), Duration::ZERO)?;
        glass.set_anchor(anchor.0, anchor.1)?;
        let mut s = Surface { what: what.clone(), key: views::key(cx.st, what), swapped: false, page: Page::new(cx, &glass)?, glass, old: vec![], rect: r, spring: None };
        s.glass.move_to(s.shape(cx, r), None)?;
        s.page.paint(cx, &s.glass, what, r, How::AT_ONCE, false)?;
        Ok(s)
    }
    fn lens<'a>(cx: &'a Cx, what: &What) -> Option<&'a CompositionPropertySet> {
        (*what == What::Island(smooth_core::config::Island::Apps) && !cx.motion.reduced && cx.st.cfg.bar.magnify).then_some(&cx.lens.props)
    }
    fn shape(&self, cx: &Cx, r: Rect) -> Shape {
        Shape { rect: px(r, cx.scale), radius: views::radius(&self.what, r.h) * cx.scale }
    }
    /// Show `what` at `r`. Paints only when `dirty` touches what is shown.
    pub fn update(&mut self, cx: &Cx, what: &What, r: Rect, dirty: u32, spring: Option<Spring>) -> Result<()> {
        let key = views::key(cx.st, what);
        let mut change = views::change(&self.key, &key);
        let other = self.what != *what;
        if change == views::Change::InPlace && other && !views::flows(&self.what, what) {
            change = views::Change::Page;
        }
        self.what = what.clone();
        self.spring = spring;
        let sized = (px(r, cx.scale).w, px(r, cx.scale).h) != (self.page.size.w, self.page.size.h);
        // What is in the glass moves with the glass, if that moves. Letters come as fast as they are typed.
        let turn = cx.motion.turn().mul_f32(if dirty == views::topic::EDIT { 0.5 } else { 1.0 });
        let how = How { spring: if sized { spring } else { cx.motion.follow() }, turn: if sized && spring.is_none() { Duration::ZERO } else { turn } };
        match change {
            views::Change::InPlace if sized || other || dirty & views::topics(what) != 0 => {
                let names = self.page.names();
                self.page.paint(cx, &self.glass, what, r, how, false)?;
                self.swapped |= names != self.page.names();
            }
            views::Change::InPlace => {}
            views::Change::Content => {
                // The chrome stays where it stands; only the list cross-fades.
                self.key = key;
                self.swapped = true;
                self.page.paint(cx, &self.glass, what, r, how, true)?;
            }
            views::Change::Page => self.leaf(cx, what, r, key, how)?,
        }
        self.rect = r;
        self.glass.move_to(self.shape(cx, r), spring)
    }
    /// Give an arriving glass edge time to pass the text. Reversals
    /// reuse the current page instead of starting a new delayed fade.
    pub fn arrive(&self, motion: Motion, spring: Option<Spring>, seed_width: f32) -> Result<()> {
        let into = motion.content_in();
        if !into.is_zero() {
            let from = (seed_width / self.page.size.w.max(1.)).clamp(0.02, 1.);
            for v in [&self.page.root, &self.page.above] {
                v.SetCenterPoint(Vector3 { X: self.page.size.w / 2., Y: if self.page.center_y { self.page.size.h / 2. } else { 0. }, Z: 0. })?;
                scale(v, Some(from), 1., spring, Duration::ZERO)?;
                fade(v, Some(0.), 1., into, motion.content_out().mul_f32(0.22))?;
            }
        }
        Ok(())
    }
    /// It goes for good. All of it closes on that place like one picture, so that nothing is cut off at
    /// its edges. What can be read fades on the way, and the glass when there is hardly any left.
    pub fn fold(&self, end: smooth_compose::Shape, spring: Option<Spring>, motion: Motion) -> Result<()> {
        let small = end.rect.w / self.glass.target().rect.w.max(1.0);
        let out = motion.content_out();
        self.page.leave(out.mul_f32(1.52))?;
        self.resize(small, spring)?;
        self.glass.move_to(end, spring)?;
        self.glass.fade_out(out.mul_f32(1.33), out.mul_f32(1.18))
    }
    /// It is wanted again before it has gone.
    pub fn unfold(&self, motion: Motion, spring: Option<Spring>) -> Result<()> {
        for v in [&self.page.root, &self.page.above] {
            fade(v, None, 1.0, motion.content_in(), Duration::ZERO)?;
        }
        self.resize(1.0, spring)?;
        self.glass.resume_pop(motion.popover())
    }
    fn resize(&self, to: f32, spring: Option<Spring>) -> Result<()> {
        let (ax, ay) = self.glass.anchor();
        for v in [&self.page.root, &self.page.above] {
            v.SetCenterPoint(Vector3 { X: self.page.size.w * ax, Y: self.page.size.h * if self.page.center_y { 0.5 } else { ay }, Z: 0.0 })?;
            scale(v, None, to, spring, Duration::ZERO)?;
        }
        Ok(())
    }
    /// Turn over to another page.
    fn leaf(&mut self, cx: &Cx, what: &What, r: Rect, key: views::Key, how: How) -> Result<()> {
        let previous = std::mem::replace(&mut self.key, key);
        let light = self.page.light.as_ref().and_then(|f| Some((f.at()?, self.page.out.light?)));
        // A→B→A before the outgoing fade finishes: reverse the existing visual, not a new copy.
        let reuse = self.old.iter().rposition(|(_, until, key)| *key == self.key && *until > Instant::now());
        let mut next = match reuse {
            Some(i) => self.old.remove(i).0,
            None => Page::new(cx, &self.glass)?,
        };
        // The light behind what is chosen crosses over from the old page.
        if let Some((at, l)) = light.filter(|_| reuse.is_none()) {
            next.fit(cx, &self.glass, r, None, false)?;
            let f = Frame::new(cx.gfx, (next.size.w, next.size.h), 0.0, l.color(&cx.st.pal))?;
            f.go(at, l.radius * cx.scale, None, Duration::ZERO)?;
            next.root.Children()?.InsertAtBottom(&f.visual)?;
            next.light = Some(f);
        }
        next.paint(cx, &self.glass, what, r, if reuse.is_some() { how } else { How::AT_ONCE }, false)?;
        let (out, into) = (cx.motion.content_out(), cx.motion.content_in());
        let top = matches!(what,What::Island(i)|What::Widget(i) if matches!(i,smooth_core::config::Island::Activity|smooth_core::config::Island::Ai) && cx.st.cfg.bar.above(*i));
        let opening = r.w > self.rect.w;
        let after = if reuse.is_some() {
            Duration::ZERO
        } else if top {
            out.mul_f32(if opening { 0.38 } else { 0.50 })
        } else {
            out.mul_f32(0.4)
        };
        let out = if top { out.mul_f32(if opening { 1.28 } else { 1.58 }) } else { out };
        if top && !opening && !into.is_zero() {
            self.resize((next.size.w / self.page.size.w.max(1.)).min(1.), how.spring)?;
        }
        if !into.is_zero() {
            let (ax, ay) = self.glass.anchor();
            for v in [&next.root, &next.above] {
                let start = |from| reuse.is_none().then_some(from);
                fade(v, start(0.0), 1.0, into, after)?;
                // It opens up together with the glass.
                v.SetCenterPoint(Vector3 { X: next.size.w * ax, Y: next.size.h * if next.center_y { 0.5 } else { ay }, Z: 0.0 })?;
                if top {
                    // Same projection as the glass, including on reversal.
                    let ratio = (self.page.size.w / next.size.w.max(1.)).clamp(0.02, 1.);
                    scale(v, start(ratio), 1., how.spring, Duration::ZERO)?;
                } else if cx.motion.pro() {
                    let spring = cx.motion.follow().map(|s| Spring::new(s.omega * 0.8, 0.65));
                    scale(v, start(0.962), 1.0, spring, Duration::ZERO)?;
                } else {
                    zoom(v, start(0.95), 1.0, into * 3)?;
                }
            }
        }
        let was = std::mem::replace(&mut self.page, next);
        was.leave(out)?;
        if out.is_zero() {
            was.remove(&self.glass);
        } else {
            self.old.push((was, Instant::now() + out, previous));
        }
        Ok(())
    }
    /// Colours changed: everything turns into its new self where it is.
    pub fn redo(&mut self, cx: &Cx, style: &GlassStyle) -> Result<()> {
        let time = cx.motion.repaint();
        self.glass.style(style, &cx.st.pal, cx.motion.pro(), Self::lens(cx, &self.what), time)?;
        self.page.tint(cx, time)?;
        self.page.paint(cx, &self.glass, &self.what, self.rect, How { turn: time, ..cx.how() }, false)
    }
    /// A point of the overlay as a point of the page, if it is on this glass.
    pub fn local(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.rect.contains(x, y).then_some((x - self.rect.x, y - self.rect.y))
    }
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let glass = &self.glass;
        self.old.retain(|(p, t, _)| {
            if now >= *t {
                p.remove(glass);
            }
            now < *t
        });
        let a = self.glass.tick(now).ok().flatten();
        let b = self.page.tick(now);
        self.old.iter().map(|o| o.1).chain(a).chain(b).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Requires an interactive Windows compositor"]
    fn a_growing_shelf_keeps_its_page_and_its_lower_edge() -> Result<()> {
        use windows::Win32::System::WinRT::*;
        unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED)?;
        }
        let _queue =
            unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
        let gfx = Gfx::new()?;
        let lens = Lens::new(&gfx)?;
        let glass = GlassStyle::new(&gfx, smooth_compose::Backdrop::Live, 1.25, 0.64)?;
        let ctx = Ctx { apps: 4, monitor: 1, w: 1920.0, h: 1080.0 };
        let motion = Motion { style: smooth_motion::Style::Pro, ..Default::default() };
        let what = crate::shelf::PANEL;
        let mut st = crate::render::demo(true, None, None);
        st.shelf.add(vec![r"D:\One.txt".into()]);
        let geometry = |st: &State| {
            let (w, h) = crate::shelf::size(st, ctx);
            rect(960.0 - w / 2.0, 1060.0 - h, w, h)
        };
        let origin = geometry(&st);
        let cx = Cx { gfx: &gfx, st: &st, motion, ctx, scale: 1.25, lens: &lens };
        let mut shelf = Surface::new(&cx, &glass, (2400.0, 1350.0), &what, origin, (0.5, 1.0))?;
        let before = shelf.page.root.clone();
        st.shelf.add(vec![r"D:\Two.txt".into(), r"D:\三.txt".into()]);
        let cx = Cx { gfx: &gfx, st: &st, motion, ctx, scale: 1.25, lens: &lens };
        shelf.update(&cx, &what, geometry(&st), views::topic::SHELF, motion.panel())?;
        assert!(shelf.page.root == before && shelf.old.is_empty(), "nothing may be swapped: its rows make room by themselves");
        assert_eq!(shelf.glass.target().rect.bottom(), 1325.0);
        // What came last is on top.
        let row = shelf.page.hit(40.0, crate::shelf::TOP + 20.0).unwrap();
        assert_eq!(shelf.page.spot(row).unwrap().take, Some(crate::ui::PickUp::Shelf(Some(2))));
        assert!(shelf.tick(Instant::now() + Duration::from_secs(3)).is_none());
        assert!(shelf.old.is_empty());
        Ok(())
    }

    #[test]
    fn strips_meet_without_sharing_a_pixel() {
        for screen in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            for size in [0.88, 1.0, 1.14, 1.3] {
                let k: f32 = screen * size;
                for i in 0..20 {
                    let (y, h) = strip(i, 1e5, k);
                    let next = strip(i + 1, 1e5, k).0;
                    assert_eq!((y * k).round() + (h * k).ceil(), (next * k).round(), "strip {i} at {k}");
                    assert!(((y * k) - (y * k).round()).abs() < 0.01);
                }
            }
        }
    }
}
