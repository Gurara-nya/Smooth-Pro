//! Numbers that are on their way, and can be sent elsewhere at any moment.
//!
//! The compositor runs springs on its own, but a spring that takes the place of another one starts
//! at rest: half way through a movement everything would stand still for a moment. Telling it the
//! speed does not help, because the place and the time are only known here to within a frame. So a
//! new way never replaces the one before. It is put on top of it: every number is the sum of a base
//! and of a few ways, each of which leads from nothing to its own end. A spring is linear, so this is
//! exactly what one spring would do whose far end is moved, and there is no seam to be seen.
//!
//! Base and ways are kept with the object they move, among its own numbers. What is known about them
//! here is forgotten as soon as they have come to rest.
use crate::glass::{ease, single, span};
use smooth_motion::Spring;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Display;
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::System::{DispatcherQueue, DispatcherQueueTimer};
use windows::UI::Composition::*;

/// How many ways there is room for at first, and then. The last is enough for something that follows
/// the pointer: by then the oldest way is as good as over.
const ROOM: [usize; 3] = [3, 8, 22];
/// How long a way counts as under way after its end, for a compositor that is late.
const GRACE: Duration = Duration::from_millis(34);
/// How soon to look again whether a waiting number may go.
const SOON: Duration = Duration::from_millis(5);
/// How often to look for what has come to rest, as long as there is anything.
const TIDY: Duration = Duration::from_millis(900);

/// How long after the last way another one may set out. A few may follow each other as they like;
/// then there is one for every frame, which is all that can be seen.
fn pace(under_way: usize) -> Duration {
    Duration::from_millis(match under_way {
        0..=2 => 0,
        3..=5 => 8,
        _ => 14,
    })
}

#[derive(Clone, Copy)]
struct Way {
    by: f32,
    since: Instant,
    end: Instant,
    spring: Option<Spring>,
}
impl Way {
    /// Which part of it is still ahead.
    fn rest(&self, now: Instant) -> f32 {
        match self.spring {
            Some(s) => (1.0 - s.sample(0.0, 0.0, 1.0, now.saturating_duration_since(self.since).as_secs_f32()).0).abs(),
            None => 1.0,
        }
    }
}

struct Num {
    o: CompositionObject,
    name: HSTRING,
    /// The object's own numbers.
    own: CompositionPropertySet,
    base: f32,
    /// Where it will be when all of its ways are over.
    to: f32,
    /// Empty as long as nothing has ever moved it.
    ways: Vec<Option<Way>>,
    /// It has to go somewhere else, but a little later.
    wait: Option<(f32, Spring)>,
}

impl Num {
    fn new(o: &CompositionObject, name: &HSTRING) -> Result<Num> {
        let mut n = Num { o: o.clone(), name: name.clone(), own: o.Properties()?, base: 0.0, to: 0.0, ways: vec![], wait: None };
        let mut room = 0.0;
        n.base = match n.own.TryGetScalar(&n.key("room"), &mut room)? {
            CompositionGetValueStatus::Succeeded => {
                n.ways = vec![None; room as usize];
                let mut at = 0.0;
                n.own.TryGetScalar(&n.key("base"), &mut at)?;
                at
            }
            _ => read(o, name),
        };
        n.to = n.base;
        Ok(n)
    }
    fn key(&self, what: impl Display) -> HSTRING {
        HSTRING::from(format!("{}_{what}", self.name.to_string_lossy().replace('.', "")))
    }
    /// Whether the other side of it, X or Y, has ever been moved.
    fn twin(&self) -> Result<bool> {
        let name = self.name.to_string_lossy();
        let Some((what, side)) = name.split_once('.') else { return Ok(false) };
        let other = format!("{what}{}_room", if side == "Y" { "X" } else { "Y" });
        Ok(self.own.TryGetScalar(&HSTRING::from(other), &mut 0.0)? == CompositionGetValueStatus::Succeeded)
    }
    /// Have room for more ways.
    fn widen(&mut self) -> Result<()> {
        let was = self.ways.len();
        let Some(room) = ROOM.into_iter().find(|r| *r > was) else { return Ok(()) };
        self.own.InsertScalar(&self.key("room"), room as f32)?;
        self.own.InsertScalar(&self.key("base"), self.base)?;
        let mut sum = format!("n.{}", self.key("base"));
        for i in 0..room {
            if i >= was {
                self.own.InsertScalar(&self.key(i), 0.0)?;
            }
            sum += &format!(" + n.{}", self.key(i));
        }
        self.ways.resize(room, None);
        let sum = self.o.Compositor()?.CreateExpressionAnimationWithExpression(&HSTRING::from(sum))?;
        sum.SetReferenceParameter(h!("n"), &self.own)?;
        self.o.StartAnimation(&self.name, &sum)
    }
    /// Be somewhere at once.
    fn put(&mut self, v: f32) -> Result<()> {
        (self.base, self.to, self.wait) = (v, v, None);
        if self.ways.is_empty() {
            // Both sides can only be written together, and that would stop the other one.
            return if self.twin()? { self.widen() } else { write(&self.o, &self.name, v) };
        }
        for i in 0..self.ways.len() {
            if self.ways[i].take().is_some() {
                hold(&self.own, &self.key(i), 0.0)?;
            }
        }
        self.own.InsertScalar(&self.key("base"), v)
    }
    /// A place for one more way: one that is over, or as good as.
    fn free(&self, now: Instant) -> Option<usize> {
        let over = |w: &Option<Way>| w.is_none_or(|w| now >= w.end);
        self.ways.iter().position(over).or_else(|| {
            let rest = |i: &usize| self.ways[*i].map_or(0.0, |w| w.rest(now));
            (0..self.ways.len()).min_by(|a, b| rest(a).total_cmp(&rest(b))).filter(|i| rest(i) < 0.02)
        })
    }
    /// The best place for a way that cannot wait.
    fn must(&mut self, now: Instant) -> Result<usize> {
        if self.free(now).is_none() {
            self.widen()?;
        }
        Ok(self.free(now).unwrap_or_else(|| (0..self.ways.len()).min_by_key(|i| self.ways[*i].map(|w| w.end)).unwrap()))
    }
    /// Put one more way on top of the others.
    fn way(&mut self, i: usize, way: Way, a: &impl Interface) -> Result<()> {
        if let Some(w) = self.ways[i].take().filter(|w| w.by != 0.0) {
            self.base += w.by;
            self.own.InsertScalar(&self.key("base"), self.base)?;
        }
        self.own.StartAnimation(&self.key(i), &a.cast::<CompositionAnimation>()?)?;
        self.ways[i] = Some(way);
        self.to += way.by;
        Ok(())
    }
    /// Head for another place, or wait if it is too early for that.
    fn send(&mut self, to: f32, s: Spring, after: Duration) -> Result<()> {
        self.wait = None;
        let by = to - self.to;
        if by == 0.0 {
            return Ok(());
        }
        let now = Instant::now();
        let under_way = || self.ways.iter().flatten().filter(|w| now < w.end);
        let early = under_way().map(|w| w.since).max().is_some_and(|last| now < last + pace(under_way().count()));
        if !early && self.free(now).is_none() {
            self.widen()?;
        }
        let Some(i) = self.free(now).filter(|_| !early) else {
            self.wait = Some((to, s));
            return Ok(());
        };
        let since = now + after;
        let duration = Duration::from_secs_f32(s.settle(0.0002));
        let way = Way { by, since, end: since + duration + GRACE, spring: Some(s) };
        let compositor = self.o.Compositor()?;
        if s.eased {
            // Sample once per target, never from a UI clock. More knots at
            // the accelerating end; the long, quiet tail needs very few.
            let a = compositor.CreateScalarKeyFrameAnimation()?;
            let linear = compositor.CreateLinearEasingFunction()?;
            for j in 0..=64 {
                let t = j as f32 / 64.;
                let k = t * t;
                let x = if j == 64 { 1. } else { s.sample(0., 0., 1., k * duration.as_secs_f32()).0 };
                a.InsertKeyFrameWithEasingFunction(k, by * x, &linear)?;
            }
            a.SetDuration(span(duration))?;
            if !after.is_zero() {
                a.SetDelayTime(span(after))?;
                a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
            }
            self.way(i, way, &a)?;
        } else {
            let a = compositor.CreateSpringScalarAnimation()?;
            a.SetDampingRatio(s.zeta)?;
            a.SetPeriod(span(s.period()))?;
            a.SetInitialValue(&single(0.0)?)?;
            a.SetFinalValue(&single(by)?)?;
            if !after.is_zero() {
                a.SetDelayTime(span(after))?;
                a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
            }
            self.way(i, way, &a)?;
        }
        self.to = to;
        Ok(())
    }
    /// Nothing is under way any more: be there for good.
    fn rests(&mut self, now: Instant) -> bool {
        if self.wait.is_some() || self.ways.iter().flatten().any(|w| now < w.end) {
            return false;
        }
        // What cannot be reached any more needs no care either.
        let _ = self.put(self.to);
        true
    }
}

#[derive(Default)]
struct All {
    /// Those that are under way. What they belong to is kept alive until they rest.
    nums: HashMap<(usize, HSTRING), Num>,
    late: Option<DispatcherQueueTimer>,
    tidy: Option<DispatcherQueueTimer>,
}
// Never dropped: by the time a thread cleans up after itself the compositor may be gone already.
thread_local!(static ALL: ManuallyDrop<RefCell<All>> = ManuallyDrop::new(RefCell::default()));

fn all<R>(f: impl FnOnce(&mut All) -> R) -> R {
    ALL.with(|a| f(&mut a.borrow_mut()))
}

impl All {
    fn with<R>(o: &impl Interface, name: &HSTRING, f: impl FnOnce(&mut Num) -> Result<R>) -> Result<R> {
        let o: CompositionObject = o.cast()?;
        all(|all| {
            let key = (o.as_raw() as usize, name.clone());
            let mut n = match all.nums.remove(&key) {
                Some(n) => n,
                None => Num::new(&o, name)?,
            };
            let out = f(&mut n);
            if n.wait.is_some() {
                All::ring(&mut all.late, SOON, All::flush)?;
            }
            if n.wait.is_some() || n.ways.iter().any(|w| w.is_some()) {
                All::ring(&mut all.tidy, TIDY, All::clean)?;
                all.nums.insert(key, n);
            }
            out
        })
    }
    /// Call something a little later, unless it is going to be called anyway.
    fn ring(timer: &mut Option<DispatcherQueueTimer>, after: Duration, what: fn()) -> Result<()> {
        let t = match timer {
            Some(t) => t,
            None => {
                let t = DispatcherQueue::GetForCurrentThread()?.CreateTimer()?;
                t.SetInterval(span(after))?;
                t.SetIsRepeating(false)?;
                t.Tick(&TypedEventHandler::new(move |_, _| {
                    what();
                    Ok(())
                }))?;
                timer.insert(t)
            }
        };
        match t.IsRunning()? {
            true => Ok(()),
            false => t.Start(),
        }
    }
    /// See who has waited long enough.
    fn flush() {
        all(|all| {
            let mut more = false;
            for n in all.nums.values_mut() {
                if let Some((to, s)) = n.wait {
                    let _ = n.send(to, s, Duration::ZERO);
                    more |= n.wait.is_some();
                }
            }
            if more {
                let _ = All::ring(&mut all.late, SOON, All::flush);
            }
        })
    }
    /// Forget those that have come to rest.
    fn clean() {
        all(|all| {
            let now = Instant::now();
            all.nums.retain(|_, n| !n.rests(now));
            if !all.nums.is_empty() {
                let _ = All::ring(&mut all.tidy, TIDY, All::clean);
            }
        })
    }
}

fn split(name: &HSTRING) -> (String, bool) {
    let name = name.to_string_lossy();
    match name.split_once('.') {
        Some((what, side)) => (what.into(), side == "Y"),
        None => (name, false),
    }
}
/// Where a number is that nothing has moved yet.
fn read(o: &CompositionObject, name: &HSTRING) -> f32 {
    let (what, y) = split(name);
    let of = |a: f32, b: f32| if y { b } else { a };
    if let Ok(v) = o.cast::<Visual>() {
        let got = match &*what {
            "Offset" => v.Offset().map(|v| of(v.X, v.Y)),
            "Scale" => v.Scale().map(|v| of(v.X, v.Y)),
            "Size" => v.Size().map(|v| of(v.X, v.Y)),
            "RotationAngleInDegrees" => v.RotationAngleInDegrees(),
            _ => Ok(0.0),
        };
        return got.unwrap_or_default();
    }
    if let Ok(g) = o.cast::<CompositionRoundedRectangleGeometry>() {
        let got = match &*what {
            "Offset" => g.Offset(),
            "Size" => g.Size(),
            "CornerRadius" => g.CornerRadius(),
            _ => return 0.0,
        };
        return got.map_or(0.0, |v| of(v.X, v.Y));
    }
    let mut v = 0.0;
    let _ = o.cast::<CompositionPropertySet>().and_then(|s| s.TryGetScalar(name, &mut v));
    v
}
/// Set a number that nothing has moved yet.
fn write(o: &CompositionObject, name: &HSTRING, to: f32) -> Result<()> {
    let (what, y) = split(name);
    let put = |a: &mut f32, b: &mut f32| *(if y { b } else { a }) = to;
    if let Ok(v) = o.cast::<Visual>() {
        return match &*what {
            "Offset" => v.Offset().and_then(|mut a| {
                put(&mut a.X, &mut a.Y);
                v.SetOffset(a)
            }),
            "Scale" => v.Scale().and_then(|mut a| {
                put(&mut a.X, &mut a.Y);
                v.SetScale(a)
            }),
            "Size" => v.Size().and_then(|mut a| {
                put(&mut a.X, &mut a.Y);
                v.SetSize(a)
            }),
            "RotationAngleInDegrees" => v.SetRotationAngleInDegrees(to),
            _ => hold(o, name, to),
        };
    }
    if let Ok(g) = o.cast::<CompositionRoundedRectangleGeometry>() {
        return match &*what {
            "Offset" => g.Offset().and_then(|mut a| {
                put(&mut a.X, &mut a.Y);
                g.SetOffset(a)
            }),
            "Size" => g.Size().and_then(|mut a| {
                put(&mut a.X, &mut a.Y);
                g.SetSize(a)
            }),
            _ => g.CornerRadius().and_then(|mut a| {
                put(&mut a.X, &mut a.Y);
                g.SetCornerRadius(a)
            }),
        };
    }
    match o.cast::<CompositionPropertySet>() {
        Ok(s) => s.InsertScalar(name, to),
        Err(_) => hold(o, name, to),
    }
}

/// Set a number that may be moving, at once. An animation surely takes the place of the one before.
/// A value set after stopping that one can get lost, because the compositor skips what it believes to
/// be there already and does not know where the animation has got to.
pub(crate) fn hold(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let a = o.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, v)?;
    a.InsertKeyFrame(1.0, v)?;
    a.SetDuration(span(Duration::from_millis(1)))?;
    o.StartAnimation(name, &a)
}

/// Set one number of something at once, whatever it is doing.
pub fn put(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    All::with(o, name, |n| n.put(v))
}

/// Send one number of something to a value on a spring, from where it is and as fast as it moves, or
/// from `from`; without a spring at once. It sets out `after` a while. What is sent off together on
/// the same spring stays together all the way.
pub fn go(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    All::with(o, name, |n| {
        let Some(s) = on.filter(|_| from != Some(to)) else {
            return n.put(to);
        };
        if let Some(f) = from {
            n.put(f)?;
        }
        n.send(to, s, after)
    })
}

/// The same in a given time, with a quick start and a long soft landing.
pub fn slide(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    All::with(o, name, |n| {
        if time.is_zero() {
            return n.put(to);
        }
        if let Some(f) = from {
            n.put(f)?;
        }
        n.wait = None;
        let by = to - n.to;
        if by == 0.0 {
            return Ok(());
        }
        let c = n.o.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(0.0, 0.0)?;
        a.InsertKeyFrameWithEasingFunction(1.0, by, &ease(&c)?)?;
        a.SetDuration(span(time))?;
        let now = Instant::now();
        let i = n.must(now)?;
        n.way(i, Way { by, since: now, end: now + time + GRACE, spring: None }, &a)?;
        n.to = to;
        Ok(())
    })
}

/// Let a number make a trip that ends where it began, on top of whatever else it does.
pub fn trip(o: &impl Interface, name: &HSTRING, keys: &[(f32, f32, &CubicBezierEasingFunction)], time: Duration) -> Result<()> {
    All::with(o, name, |n| {
        let a = n.o.Compositor()?.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(0.0, 0.0)?;
        for (t, x, e) in keys {
            a.InsertKeyFrameWithEasingFunction(*t, *x, *e)?;
        }
        a.SetDuration(span(time))?;
        let now = Instant::now();
        let i = n.must(now)?;
        n.way(i, Way { by: 0.0, since: now, end: now + time + GRACE, spring: None }, &a)
    })
}

/// Give a number a push of `speed` per second. The spring brings it back.
pub fn push(o: &impl Interface, name: &HSTRING, speed: f32, s: Spring) -> Result<()> {
    All::with(o, name, |n| {
        let a = n.o.Compositor()?.CreateSpringScalarAnimation()?;
        a.SetDampingRatio(s.zeta)?;
        a.SetPeriod(span(s.period()))?;
        a.SetInitialValue(&single(0.0)?)?;
        a.SetInitialVelocity(speed)?;
        a.SetFinalValue(&single(0.0)?)?;
        let now = Instant::now();
        let i = n.must(now)?;
        n.way(i, Way { by: 0.0, since: now, end: now + Duration::from_secs_f32(s.settle(0.0002)) + GRACE, spring: None }, &a)
    })
}

/// The number counts from another place now: it is `by` more, and everything it does goes on.
pub fn nudge(o: &impl Interface, name: &HSTRING, by: f32) -> Result<()> {
    All::with(o, name, |n| {
        n.base += by;
        n.to += by;
        if let Some(w) = &mut n.wait {
            w.0 += by;
        }
        match n.ways.is_empty() {
            true if n.twin()? => n.widen(),
            true => write(&n.o, &n.name, n.base),
            false => n.own.InsertScalar(&n.key("base"), n.base),
        }
    })
}
