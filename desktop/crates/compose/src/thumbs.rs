//! Live pictures of other windows, drawn by the window manager on top of everything else in ours.
//! They do not belong to the glass they lie on, and still have to travel with it. So the curves of its
//! springs are worked out here and handed over piece by piece.
use crate::card::Card;
use crate::tuck::{Ink, Route};
use crate::Gfx;
use smooth_motion::{Animated, Spring};
use smooth_shapes::{rect, Rect};
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::*;

type Shared = unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT;

/// Not in the documentation, but what the system's own window switcher is made of. Without it
/// the pictures still work, only their corners are square.
fn shared() -> Option<Shared> {
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(w!("dwmapi.dll")).ok()?, PCSTR(147 as _))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Shared>(f))
    }
}

pub(crate) struct Tree {
    pub dev: IDCompositionDesktopDevice,
    pub host: IDCompositionVisual2,
    _target: IDCompositionTarget,
}

impl Tree {
    fn new(win: HWND) -> Option<Tree> {
        unsafe {
            (|| -> Result<Tree> {
                // The third kind knows effects as well.
                let dev: IDCompositionDesktopDevice = DCompositionCreateDevice3(None).or_else(|_| DCompositionCreateDevice2(None))?;
                let _target = dev.CreateTargetForHwnd(win, true)?;
                let host = dev.CreateVisual()?;
                _target.SetRoot(&host)?;
                Ok(Tree { dev, host, _target })
            })()
            .ok()
        }
    }
    fn valid(&self) -> bool {
        unsafe {
            match self.dev.cast::<IDCompositionDevice>() {
                Ok(d) => d.CheckDeviceState().is_ok_and(|ok| ok.as_bool()),
                Err(_) => true,
            }
        }
    }
}

/// The picture of a window, as large as the window itself, and what to give back when it is over.
pub(crate) fn live(t: &Tree, win: HWND, source: HWND, size: SIZE) -> Option<(IUnknown, isize)> {
    const ENABLE_3D: u32 = 0x400_0000;
    let whole = RECT { left: 0, top: 0, right: size.cx, bottom: size.cy };
    let p = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | ENABLE_3D,
        rcDestination: whole,
        rcSource: whole,
        opacity: 255,
        fVisible: true.into(),
        ..Default::default()
    };
    let (mut v, mut id) = (std::ptr::null_mut(), 0isize);
    unsafe {
        if shared()?(win, source, 2, &p, t.dev.as_raw(), &mut v, &mut id).is_err() || v.is_null() {
            return None;
        }
        Some((IUnknown::from_raw(v), id))
    }
}

/// How pictures get to where they belong.
#[derive(Clone, Copy, Debug, Default)]
pub struct Way {
    /// One that is there already moves like this. Without a spring it is there at once.
    pub spring: Option<Spring>,
    /// A new one waits until the glass has arrived, then comes up.
    pub after: Duration,
    pub into: Duration,
    /// The others go out.
    pub out: Duration,
}

pub struct Thumbs {
    win: HWND,
    tree: Option<Tree>,
    shown: Vec<Pic>,
    /// What is on its way out, and until when.
    leaving: Vec<(Pic, Instant)>,
    /// The last list applied on the current tree, including windows DWM refused to register.
    wanted: Vec<(isize, Rect)>,
    /// A new task on its way into the island. It shares nothing with the others but the tree.
    card: Option<Card>,
}

struct Pic {
    source: isize,
    /// The size of the window itself.
    size: (f32, f32),
    /// Where its left upper corner is, and how wide it is shown.
    x: Animated,
    y: Animated,
    w: Animated,
    seen: Fade,
    id: isize,
    /// Only on a composition device. Without one there are no round corners, and it comes and goes at once.
    page: Option<Page>,
}

struct Page {
    dev: IDCompositionDesktopDevice,
    visual: IDCompositionVisual2,
    clip: IDCompositionRectangleClip,
    scale: IDCompositionScaleTransform,
    group: IDCompositionEffectGroup,
}

/// Coming up or going out, softly.
#[derive(Clone, Copy, Debug)]
struct Fade {
    from: f32,
    to: f32,
    start: Instant,
    time: Duration,
}

impl Fade {
    fn at(&self, now: Instant) -> (f32, f32) {
        let (time, d) = (self.time.as_secs_f32(), self.to - self.from);
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        if t >= time {
            return (self.to, 0.0);
        }
        let u = t / time;
        (self.from + d * u * u * (3.0 - 2.0 * u), d * 6.0 * u * (1.0 - u) / time)
    }
    fn end(&self) -> Instant {
        self.start + self.time
    }
}

/// How long one piece of a curve is. A spring hardly differs from a cubic in that time.
const PIECE: f32 = 1.0 / 120.0;

/// The cubic from one position and velocity to the next, `h` seconds later.
fn piece(p: (f32, f32), q: (f32, f32), h: f32) -> [f32; 4] {
    let d = (q.0 - p.0) / h;
    [p.0, p.1, (3.0 * d - 2.0 * p.1 - q.1) / h, (p.1 + q.1 - 2.0 * d) / (h * h)]
}

/// The moment everything of one change begins.
#[derive(Clone, Copy)]
pub(crate) struct Beat {
    now: Instant,
    /// The same as the compositor counts it.
    ticks: Option<i64>,
    /// What starts to move now moves from here on.
    pub start: Instant,
}

impl Beat {
    pub fn new(dev: Option<&IDCompositionDesktopDevice>) -> Beat {
        let (now, clock) = (Instant::now(), dev.and_then(|d| unsafe { d.GetFrameStatistics() }.ok()).filter(|s| s.timeFrequency > 0));
        // What our own glass is told now it does from the picture after the next one on: this is measured.
        // The pictures of windows are told in time to do the same.
        let lead = clock.map_or(0.0, |s| {
            let (next, rate) = ((s.nextEstimatedFrameTime - s.currentTime) as f64 / s.timeFrequency as f64, s.currentCompositionRate);
            next + 0.8 * rate.Denominator as f64 / rate.Numerator.max(1) as f64
        });
        Beat { now, ticks: clock.map(|s| s.currentTime), start: now + Duration::from_secs_f64(lead.clamp(0.0, 0.06)) }
    }
    /// A curve that goes on until `end`.
    pub fn curve(&self, dev: &IDCompositionDesktopDevice, end: Instant, f: impl Fn(Instant) -> (f32, f32)) -> Result<IDCompositionAnimation> {
        unsafe {
            let a = dev.CreateAnimation()?;
            if let Some(t) = self.ticks {
                a.SetAbsoluteBeginTime(t)?;
            }
            let left = end.saturating_duration_since(self.now).as_secs_f32();
            let (mut n, mut p) = (0, f(self.now));
            while n as f32 * PIECE < left {
                let t = n as f32 * PIECE;
                let q = f(self.now + Duration::from_secs_f32(t + PIECE));
                let [c, l, s, k] = piece(p, q, PIECE);
                a.AddCubic(t as f64, c, l, s, k)?;
                (n, p) = (n + 1, q);
            }
            a.End((n.max(1) as f32 * PIECE) as f64, f(end + Duration::from_secs(9)).0)?;
            Ok(a)
        }
    }
}

#[derive(Debug, PartialEq)]
enum Recovery {
    /// Committed cleanly, or nothing needed DirectComposition.
    Done,
    /// Device failed on first try: drop it, build a fresh one, and try rounded thumbnails again.
    Rebuild,
    /// Still failing after a rebuild: drop it and fall back to plain DWM thumbnails.
    Plain,
}

fn after_commit(ok: bool, rebuilt: bool) -> Recovery {
    if ok {
        Recovery::Done
    } else if !rebuilt {
        Recovery::Rebuild
    } else {
        Recovery::Plain
    }
}

fn settled(tree_valid: bool, wanted: &[(isize, Rect)], list: &[(isize, Rect)]) -> bool {
    tree_valid && wanted == list
}

impl Thumbs {
    pub fn new(win: isize) -> Thumbs {
        Thumbs { win: HWND(win as _), tree: None, shown: vec![], leaving: vec![], wanted: vec![], card: None }
    }
    /// Whether the composition device, if created, is still valid.
    pub fn healthy(&self) -> bool {
        self.tree.as_ref().is_none_or(Tree::valid)
    }
    fn tree(&mut self) -> Option<&Tree> {
        if !self.healthy() {
            self.tree = None;
        }
        if self.tree.is_none() {
            self.tree = Tree::new(self.win);
        }
        self.tree.as_ref()
    }
    /// Whether this exact list has already been applied on a healthy device.
    pub fn shows(&self, list: &[(isize, Rect)]) -> bool {
        settled(self.healthy(), &self.wanted, list)
    }
    /// Drop the composition device so the next preview builds a fresh one after a display or DWM reset.
    pub fn recover(&mut self) {
        self.clear();
        self.tree = None;
    }
    /// Show exactly these windows at these places, in pixels of our window. Each is fitted inside its place.
    pub fn show(&mut self, list: &[(isize, Rect)], radius: f32, way: Way) {
        if !self.healthy() {
            self.recover();
        }
        if self.wanted == list {
            return;
        }
        self.apply(list, radius, way, true);
        let mut rebuilt = false;
        loop {
            let ok = self.tree.as_ref().is_none_or(|t| unsafe { t.dev.Commit() }.is_ok());
            match after_commit(ok, rebuilt) {
                Recovery::Done => break,
                Recovery::Rebuild => {
                    rebuilt = true;
                    self.recover();
                    self.apply(list, radius, way, true);
                }
                Recovery::Plain => {
                    self.recover();
                    self.apply(list, radius, way, false);
                    break;
                }
            }
        }
        self.wanted.clear();
        self.wanted.extend_from_slice(list);
    }
    fn apply(&mut self, list: &[(isize, Rect)], radius: f32, way: Way, rounded: bool) {
        let beat = Beat::new(self.tree.as_ref().map(|t| &t.dev));
        let mut old = std::mem::take(&mut self.shown);
        for (source, at) in list {
            let pic = if let Some(i) = old.iter().position(|p| p.source == *source) {
                Some(old.remove(i))
            } else if let Some(i) = self.leaving.iter().position(|p| p.0.source == *source) {
                // It was wanted again before it had gone.
                let mut p = self.leaving.remove(i).0;
                p.fade(beat, 1.0, Duration::ZERO, way.into);
                Some(p)
            } else {
                None
            };
            let pic = match pic {
                Some(mut p) => {
                    p.go(beat, *at, way.spring);
                    Some(p)
                }
                None => self.add(beat, *source, *at, radius, way, rounded),
            };
            self.shown.extend(pic);
        }
        self.dismiss(beat, old, way.out);
    }
    fn dismiss(&mut self, beat: Beat, old: Vec<Pic>, out: Duration) {
        for mut p in old {
            if out.is_zero() || p.page.is_none() || p.seen.at(beat.now).0 <= 0.0 {
                self.drop_pic(p);
            } else {
                p.fade(beat, 0.0, Duration::ZERO, out);
                let end = p.seen.end() + Duration::from_millis(20);
                self.leaving.push((p, end));
            }
        }
    }
    /// All of them go out.
    pub fn hide(&mut self, out: Duration) {
        self.wanted.clear();
        if self.shown.is_empty() {
            return;
        }
        let beat = Beat::new(self.tree.as_ref().map(|t| &t.dev));
        let old = std::mem::take(&mut self.shown);
        self.dismiss(beat, old, out);
        self.commit();
    }
    /// Send the picture of a window along this way, in colours. Says whether it could.
    pub fn fly(&mut self, gfx: &Gfx, source: isize, way: &Route, ink: &Ink, time: Duration) -> bool {
        self.drop_card();
        let win = self.win;
        let made = self.tree().and_then(|t| Card::new(t, gfx, win, HWND(source as _), way, ink, time).ok());
        let on = made.is_some();
        self.card = made;
        self.commit();
        on && self.tree.is_some()
    }
    /// It is not wanted any more: it fades wherever it is.
    pub fn let_go(&mut self, out: Duration) {
        if let (Some(c), Some(t)) = (&mut self.card, &self.tree) {
            c.fade(&t.dev, out);
            self.commit();
        }
    }
    fn drop_card(&mut self) {
        if let Some(c) = self.card.take() {
            c.remove(self.tree.as_ref());
        }
    }
    fn commit(&mut self) {
        if self.tree.as_ref().is_some_and(|t| !t.valid() || unsafe { t.dev.Commit() }.is_err()) {
            self.tree = None;
        }
    }
    /// Whether any of these windows is on show.
    pub fn any(&self, list: &[(isize, Rect)]) -> bool {
        self.shown.iter().any(|p| list.iter().any(|l| l.0 == p.source))
    }
    /// Let go of what has faded. Returns when to come again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        if self.leaving.iter().any(|p| now >= p.1) {
            let (over, still) = std::mem::take(&mut self.leaving).into_iter().partition(|p| now >= p.1);
            self.leaving = still;
            let over: Vec<(Pic, Instant)> = over;
            over.into_iter().for_each(|p| self.drop_pic(p.0));
            self.commit();
        }
        if self.card.as_ref().is_some_and(|c| now >= c.end) {
            self.drop_card();
            self.commit();
        }
        self.leaving.iter().map(|p| p.1).chain(self.card.as_ref().map(|c| c.end)).min()
    }
    /// All of them are gone at once.
    pub fn clear(&mut self) {
        self.wanted.clear();
        let all: Vec<Pic> = std::mem::take(&mut self.shown).into_iter().chain(std::mem::take(&mut self.leaving).into_iter().map(|p| p.0)).collect();
        let flying = self.card.is_some();
        self.drop_card();
        if all.is_empty() && !flying {
            if !self.healthy() {
                self.tree = None;
            }
            return;
        }
        all.into_iter().for_each(|p| self.drop_pic(p));
        self.commit();
    }
    fn drop_pic(&self, p: Pic) {
        unsafe {
            let _ = DwmUnregisterThumbnail(p.id);
            if let (Some(p), Some(t)) = (p.page, &self.tree) {
                let _ = t.host.RemoveVisual(&p.visual);
            }
        }
    }
    fn add(&mut self, beat: Beat, src: isize, at: Rect, radius: f32, way: Way, rounded: bool) -> Option<Pic> {
        let win = self.win;
        let source = HWND(src as _);
        unsafe {
            let plain = DwmRegisterThumbnail(win, source).ok()?;
            let size = DwmQueryThumbnailSourceSize(plain).unwrap_or_default();
            if size.cx <= 0 || size.cy <= 0 {
                let _ = DwmUnregisterThumbnail(plain);
                return None;
            }
            let real = size;
            let size = (size.cx as f32, size.cy as f32);
            let q = fit(at, size);
            let still = way.into.is_zero();
            let seen = Fade { from: if still { 1.0 } else { 0.0 }, to: 1.0, start: beat.start + way.after, time: way.into };
            let pic = |id, page| Pic { source: src, size, x: Animated::new(q.x), y: Animated::new(q.y), w: Animated::new(q.w), seen, id, page };
            if rounded {
                if let Some(t) = self.tree() {
                    if let Some((v, id)) = live(t, win, source, real) {
                        if let Ok(page) = Page::new(t, &v, radius) {
                            let _ = DwmUnregisterThumbnail(plain);
                            let p = pic(id, Some(page));
                            let _ = p.put(beat);
                            let _ = p.shade(beat);
                            // It is in its place and has its shade before it is seen for the first time.
                            if let Some(page) = &p.page {
                                let _ = t.host.AddVisual(&page.visual, false, None);
                            }
                            return Some(p);
                        }
                        let _ = DwmUnregisterThumbnail(id);
                    }
                }
            }
            let p = pic(plain, None);
            let _ = p.put(beat);
            Some(p)
        }
    }
}

/// Where a picture of this size goes in its place, on whole pixels. It is never larger than the window.
fn fit(at: Rect, (w, h): (f32, f32)) -> Rect {
    let k = (at.w / w).min(at.h / h).min(1.0);
    let q = at.center((w * k).round(), (h * k).round());
    rect(q.x.round(), q.y.round(), q.w, q.h)
}

impl Pic {
    /// It has another place. What is on its way there goes on from where it is, as fast as it is.
    fn go(&mut self, beat: Beat, at: Rect, spring: Option<Spring>) {
        let q = fit(at, self.size);
        let was = [self.x, self.y, self.w];
        if was.map(|a| a.target()) == [q.x, q.y, q.w] {
            return;
        }
        for (a, to) in [(&mut self.x, q.x), (&mut self.y, q.y), (&mut self.w, q.w)] {
            a.go(beat.start, to, spring);
        }
        // Until then it keeps going as before.
        let now = [self.x, self.y, self.w];
        let _ = self.follow(beat, |i, t| if t < beat.start && spring.is_some() { was[i].at(t) } else { now[i].at(t) });
    }
    fn put(&self, beat: Beat) -> Result<()> {
        let all = [self.x, self.y, self.w];
        self.follow(beat, |i, t| all[i].at(t))
    }
    fn follow(&self, beat: Beat, f: impl Fn(usize, Instant) -> (f32, f32)) -> Result<()> {
        let (w, h) = self.size;
        let all = [self.x, self.y, self.w];
        let end = beat.start + all.iter().map(|a| a.left(beat.start, 0.05)).max().unwrap_or_default();
        unsafe {
            let Some(p) = &self.page else {
                let [x, y, w] = all.map(|a| a.target());
                let to = RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + (w * h / self.size.0).round()) as i32 };
                let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION, rcDestination: to, fVisible: true.into(), ..Default::default() };
                return DwmUpdateThumbnailProperties(self.id, &p);
            };
            if end <= beat.start {
                let [x, y, s] = all.map(|a| a.target());
                p.visual.SetOffsetX2(x)?;
                p.visual.SetOffsetY2(y)?;
                p.scale.SetScaleX2(s / w)?;
                p.scale.SetScaleY2(s / w)?;
                p.clip.SetRight2(s)?;
                return p.clip.SetBottom2((s * h / w).round());
            }
            let part = |i: usize, k: f32| {
                beat.curve(&p.dev, end, |t| {
                    let (x, v) = f(i, t);
                    (x * k, v * k)
                })
            };
            p.visual.SetOffsetX(&part(0, 1.0)?)?;
            p.visual.SetOffsetY(&part(1, 1.0)?)?;
            let k = part(2, 1.0 / w)?;
            p.scale.SetScaleX(&k)?;
            p.scale.SetScaleY(&k)?;
            p.clip.SetRight(&part(2, 1.0)?)?;
            p.clip.SetBottom(&part(2, h / w)?)
        }
    }
    fn fade(&mut self, beat: Beat, to: f32, after: Duration, time: Duration) {
        self.seen = Fade { from: self.seen.at(beat.start).0, to, start: beat.start + after, time };
        let _ = self.shade(beat);
    }
    fn shade(&self, beat: Beat) -> Result<()> {
        let Some(p) = &self.page else { return Ok(()) };
        let f = self.seen;
        unsafe {
            if f.end() <= beat.start {
                return p.group.SetOpacity2(f.to);
            }
            p.group.SetOpacity(&beat.curve(&p.dev, f.end(), |t| f.at(t))?)
        }
    }
}

impl Page {
    /// A window with round corners onto the picture `v`, which is as large as what it shows.
    fn new(t: &Tree, v: &IUnknown, radius: f32) -> Result<Page> {
        unsafe {
            let v: IDCompositionVisual2 = v.cast()?;
            let (dev, clip) = (t.dev.clone(), t.dev.CreateRectangleClip()?);
            clip.SetLeft2(0.0)?;
            clip.SetTop2(0.0)?;
            clip.SetTopLeftRadiusX2(radius)?;
            clip.SetTopLeftRadiusY2(radius)?;
            clip.SetTopRightRadiusX2(radius)?;
            clip.SetTopRightRadiusY2(radius)?;
            clip.SetBottomLeftRadiusX2(radius)?;
            clip.SetBottomLeftRadiusY2(radius)?;
            clip.SetBottomRightRadiusX2(radius)?;
            clip.SetBottomRightRadiusY2(radius)?;
            let (visual, inner) = (dev.CreateVisual()?, dev.CreateVisual()?);
            let (scale, group) = (dev.CreateScaleTransform()?, dev.CreateEffectGroup()?);
            inner.SetTransform(&scale)?;
            inner.AddVisual(&v, false, None)?;
            visual.SetClip(&clip)?;
            visual.SetEffect(&group)?;
            visual.AddVisual(&inner, false, None)?;
            Ok(Page { dev, visual, clip, scale, group })
        }
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_failure_rebuilds_once_then_falls_back_to_plain() {
        assert_eq!(after_commit(true, false), Recovery::Done);
        assert_eq!(after_commit(true, true), Recovery::Done);
        assert_eq!(after_commit(false, false), Recovery::Rebuild);
        assert_eq!(after_commit(false, true), Recovery::Plain);
    }

    #[test]
    fn a_curve_in_pieces_is_the_spring() {
        for spring in [Spring::new(20.0, 0.86), Spring::new(30.0, 0.91), Spring::new(31.0, 0.66), Spring::new(42.0, 1.0)] {
            let at = |t: f32| spring.sample(0.0, 900.0, 300.0, t);
            for n in 0..120 {
                let t = n as f32 * PIECE;
                let [c, l, s, k] = piece(at(t), at(t + PIECE), PIECE);
                let value = |u: f32| c + u * (l + u * (s + u * k));
                for i in 0..=8 {
                    let u = PIECE * i as f32 / 8.0;
                    assert!((value(u) - at(t + u).0).abs() < 0.05, "{spring:?} at {t}+{u}: {} is not {}", value(u), at(t + u).0);
                }
                // The next piece takes over at the same speed.
                assert!((l + PIECE * (2.0 * s + 3.0 * PIECE * k) - at(t + PIECE).1).abs() < 2.0);
            }
        }
    }

    #[test]
    fn a_fade_starts_and_ends_softly_and_never_leaves_its_range() {
        let start = Instant::now();
        let f = Fade { from: 0.3, to: 1.0, start, time: Duration::from_millis(100) };
        let at = |ms: u64| f.at(start + Duration::from_millis(ms));
        assert_eq!((at(0), at(100), at(900)), ((0.3, 0.0), (1.0, 0.0), (1.0, 0.0)));
        assert!((at(50).0 - 0.65).abs() < 0.001);
        assert!((0..=100).all(|t| (0.3..=1.0).contains(&at(t).0) && at(t).1 >= 0.0));
    }

    #[test]
    fn a_picture_is_fitted_into_its_place_but_never_enlarged() {
        assert_eq!(fit(rect(10.0, 20.0, 200.0, 100.0), (1600.0, 1200.0)), rect(44.0, 20.0, 133.0, 100.0));
        assert_eq!(fit(rect(0.0, 0.0, 200.0, 100.0), (100.0, 50.0)), rect(50.0, 25.0, 100.0, 50.0));
    }

    #[test]
    fn settled_list_requires_a_healthy_device_and_matching_targets() {
        let a = [(1, rect(0.0, 0.0, 100.0, 60.0))];
        let b = [(2, rect(0.0, 0.0, 100.0, 60.0))];
        assert!(settled(true, &a, &a));
        assert!(!settled(false, &a, &a), "a lost device must rebuild even for the same list");
        assert!(!settled(true, &a, &b));
        assert!(!settled(true, &[], &a));
    }
}
