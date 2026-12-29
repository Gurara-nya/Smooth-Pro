//! Springs that can be interrupted at any moment without a jump, and the motion
//! tokens the shell is built from. No OS code.

use std::time::{Duration, Instant};

/// A mass-1 spring. `omega` is the undamped angular frequency in rad/s, `zeta` the damping ratio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub omega: f32,
    pub zeta: f32,
    /// The top row eases its drive in, instead of applying a step in force.
    pub eased: bool,
}

impl Spring {
    pub const fn new(omega: f32, zeta: f32) -> Self {
        Self { omega, zeta, eased: false }
    }

    /// What Windows calls the period of a spring animation. Despite the name it is not the time of
    /// one oscillation but the inverse of the angular frequency (measured, not documented).
    pub fn period(&self) -> Duration {
        Duration::from_secs_f32(1.0 / self.omega)
    }

    /// Position and velocity `t` seconds after starting at `x0` with velocity `v0`.
    pub fn sample(&self, x0: f32, v0: f32, target: f32, t: f32) -> (f32, f32) {
        let (w, z, d) = (self.omega, self.zeta, x0 - target);
        if t <= 0.0 {
            return (x0, v0);
        }
        if self.eased {
            // Exact response to a target approaching exponentially. For a
            // displacement from rest velocity AND acceleration start at zero.
            // Being linear, the response can be added to a moving surface.
            let rate = 2.4 * w;
            let a = d / (2.4 * 2.4 - 4.8 * z + 1.0);
            let extra = a * (-rate * t).exp();
            let (x, v) = Spring::new(w, z).sample(x0 - a, v0 + rate * a, target, t);
            return (x + extra, v - rate * extra);
        }
        if (z - 1.0).abs() < 1e-3 {
            let c = v0 + w * d;
            let e = (-w * t).exp();
            return (target + (d + c * t) * e, (c - w * (d + c * t)) * e);
        }
        if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * t).exp();
            let b = (v0 + z * w * d) / wd;
            let (s, c) = (wd * t).sin_cos();
            let x = e * (d * c + b * s);
            let v = -z * w * x + e * wd * (b * c - d * s);
            return (target + x, v);
        }
        let q = w * (z * z - 1.0).sqrt();
        let (r1, r2) = (-z * w + q, -z * w - q);
        let c2 = (v0 - r1 * d) / (r2 - r1);
        let c1 = d - c2;
        let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
        (target + c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    }

    /// Time until the envelope is within `eps` of the travelled distance.
    pub fn settle(&self, eps: f32) -> f32 {
        let decay = if self.zeta <= 1.0 { self.zeta * self.omega } else { self.omega * (self.zeta - (self.zeta * self.zeta - 1.0).sqrt()) };
        // The critically damped tail also has a linear factor in time.
        let margin = if !self.eased {
            0.
        } else if self.zeta >= 0.999 {
            3.6
        } else {
            2.5
        };
        (-eps.ln() + margin) / decay
    }

    pub fn overshoot(&self) -> f32 {
        if self.zeta >= 1.0 {
            0.0
        } else {
            (-self.zeta * std::f32::consts::PI / (1.0 - self.zeta * self.zeta).sqrt()).exp()
        }
    }
}

/// A value on a spring. Mirrors what the compositor runs, so a new target can start
/// from the exact position and velocity on screen.
#[derive(Clone, Copy, Debug)]
pub struct Animated {
    pub spring: Spring,
    from: f32,
    velocity: f32,
    target: f32,
    start: Instant,
    instant: bool,
}

impl Animated {
    pub fn new(value: f32) -> Self {
        Self { spring: Spring::new(15.0, 1.0), from: value, velocity: 0.0, target: value, start: Instant::now(), instant: true }
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn at(&self, now: Instant) -> (f32, f32) {
        if self.instant {
            return (self.target, 0.0);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        if t > self.spring.settle(0.0005) {
            return (self.target, 0.0);
        }
        self.spring.sample(self.from, self.velocity, self.target, t)
    }
    pub fn value(&self, now: Instant) -> f32 {
        self.at(now).0
    }
    /// How long until it is within `eps` of its target and stays there.
    pub fn left(&self, now: Instant, eps: f32) -> Duration {
        if self.settled(now) {
            return Duration::ZERO;
        }
        let gone = now.saturating_duration_since(self.start).as_secs_f32();
        const STEP: f32 = 0.004;
        let steps = ((self.spring.settle(0.0005) - gone) / STEP).max(0.0) as u32;
        let far = |i: &u32| (self.spring.sample(self.from, self.velocity, self.target, gone + *i as f32 * STEP).0 - self.target).abs() > eps;
        (0..=steps).rev().find(far).map_or(Duration::ZERO, |i| Duration::from_secs_f32((i + 1) as f32 * STEP))
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.instant || now.saturating_duration_since(self.start).as_secs_f32() > self.spring.settle(0.0005)
    }
    pub fn set(&mut self, value: f32) {
        *self = Self { target: value, from: value, velocity: 0.0, instant: true, ..*self };
    }
    /// Add momentum without changing position. Limit rapid bursts.
    pub fn impulse(&mut self, now: Instant, spring: Spring, amount: f32) -> f32 {
        let (x, v) = self.at(now);
        let proposed = v + amount * spring.omega;
        // Taper outward momentum as the sprite nears the top of its travel.
        // A reversal remains responsive even at the crest.
        let cap = 2.1 * spring.omega * (1.0 - x * proposed.signum() / 1.18).clamp(0.0, 1.0);
        let velocity = proposed.clamp(-cap, cap);
        *self = Self { spring, from: x, velocity, target: 0.0, start: now, instant: false };
        velocity
    }
    /// Head for `target`, keeping position and velocity. Returns the starting velocity.
    pub fn go(&mut self, now: Instant, target: f32, spring: Option<Spring>) -> f32 {
        let Some(spring) = spring else {
            self.set(target);
            return 0.0;
        };
        let (x, v) = self.at(now);
        *self = Self { spring, from: x, velocity: v, target, start: now, instant: (x - target).abs() < 1e-4 && v.abs() < 1e-3 };
        v
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    Pro,
    #[default]
    Springy,
    Calm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Speed {
    Relaxed,
    #[default]
    Normal,
    Snappy,
}

/// Every duration and spring in the shell comes from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Motion {
    pub style: Style,
    pub speed: Speed,
    /// Windows' "Animation effects" is off: everything arrives at once.
    pub reduced: bool,
}

impl Motion {
    pub fn pro(&self) -> bool {
        self.style == Style::Pro
    }
    /// Tight pointer tracking. Keep it much faster than layout, even at relaxed speed.
    pub fn lens(&self) -> Option<Spring> {
        self.pro().then(|| self.spring(90.0, 1.0)).flatten()
    }
    fn k(&self) -> f32 {
        match self.speed {
            Speed::Relaxed => 0.72,
            Speed::Normal => 1.0,
            Speed::Snappy => 1.4,
        }
    }
    fn spring(&self, omega: f32, zeta: f32) -> Option<Spring> {
        if self.reduced {
            return None;
        }
        let zeta = if self.style == Style::Calm { 1.0 } else { zeta };
        Some(Spring::new(omega * self.k(), zeta))
    }
    fn time(&self, ms: f32) -> Duration {
        if self.reduced {
            Duration::ZERO
        } else {
            Duration::from_secs_f32(ms / 1000.0 / self.k())
        }
    }
    /// Neighbour offsets and the centre island's size use exactly the same
    /// response. A long collapse settles softly before reaching dot size.
    pub fn top_row(&self, previous: f32, next: f32) -> Option<Spring> {
        let distance = (next - previous).abs();
        let travel = ((distance - 48.) / 490.).clamp(0., 1.);
        let (speed, damping) = if next < previous {
            (24.8 - 5.1 * travel, 0.835 + 0.046 * travel)
        } else if self.pro() {
            (22.8 - 5.6 * travel, 0.714 + 0.036 * travel)
        } else {
            (21.8 - 5.4 * travel, 0.69 + 0.04 * travel)
        };
        self.spring(speed, damping).map(|s| Spring { eased: true, ..s })
    }
    /// The pill growing into a panel, an island opening.
    pub fn panel(&self) -> Option<Spring> {
        if self.pro() {
            self.spring(20.0, 0.86)
        } else {
            self.spring(15.0, 0.78)
        }
    }
    /// Shrinking back never overshoots: a bounce on the way out reads as a glitch.
    pub fn retreat(&self) -> Option<Spring> {
        self.spring(if self.pro() { 25.0 } else { 19.0 }, 1.0)
    }
    /// Selection rings, dragged things finding their place, icon magnification.
    pub fn follow(&self) -> Option<Spring> {
        if self.pro() {
            self.spring(30.0, 0.91)
        } else {
            self.spring(22.0, 0.82)
        }
    }
    /// Something small slides over within its place: the knob of a switch, the filling of a slider.
    pub fn slip(&self) -> Option<Spring> {
        self.spring(33.0, 0.78)
    }
    /// The card of a new task flies into the island. It goes further than a screenshot, and there is
    /// more to see on the way. Nothing of it when things should be calm.
    pub fn task_flight(&self) -> Duration {
        if self.style == Style::Calm {
            Duration::ZERO
        } else {
            self.time(780.)
        }
    }
    /// The island gives way to it, and springs back.
    pub fn task_signal(&self) -> Option<(Spring, f32)> {
        self.spring(21.5, 0.56).map(|s| (s, -0.66))
    }
    /// A task is done, and the island swells a little with it.
    pub fn done_signal(&self) -> Option<(Spring, f32)> {
        self.spring(18.0, 0.56).map(|s| (s, 0.6))
    }
    pub fn work_signal(&self, finish: bool) -> Option<(Spring, f32)> {
        let k = if self.style == Style::Calm { 0.52 } else { 1.0 };
        self.spring(if finish { 23.0 } else { 20.0 }, if self.pro() { 0.58 } else { 0.50 }).map(|s| (s, k * if finish { -1.42 } else { 1.86 }))
    }
    pub fn content_in(&self) -> Duration {
        self.time(if self.pro() { 165.0 } else { 150.0 })
    }
    /// Something stays where it is and turns into another picture of itself.
    pub fn turn(&self) -> Duration {
        self.time(140.0)
    }
    /// Other colours all over.
    pub fn repaint(&self) -> Duration {
        self.time(260.0)
    }
    pub fn content_out(&self) -> Duration {
        self.time(if self.pro() { 100.0 } else { 80.0 })
    }
    pub fn popover(&self) -> Duration {
        self.time(if self.pro() { 175.0 } else { 140.0 })
    }
    /// Coming over the edge of the screen. `near` is 1 at the pointer and falls to 0 far from it:
    /// what is close swings the most, so the bar looks fullest where the pointer is.
    pub fn emerge(&self, near: f32) -> Option<Spring> {
        if self.pro() {
            self.spring(25.0 + 5.0 * near, 0.88 - 0.16 * near)
        } else {
            self.spring(23.0 + 4.0 * near, 0.78 - 0.24 * near)
        }
    }
    /// Going back over it.
    pub fn sink(&self) -> Option<Spring> {
        self.spring(24.0, 1.0)
    }
    /// When the wave that starts at the pointer gets `far` away from it.
    pub fn wave(&self, far: f32) -> Duration {
        if self.pro() {
            // A continuous ripple without a hard delay plateau on ultrawide screens.
            self.time(108.0 * (1.0 - (-far.max(0.0) / 700.0).exp()))
        } else {
            self.time((far / 8.0).clamp(0.0, 120.0))
        }
    }
    /// Something small that was let go, or has just appeared.
    pub fn bounce(&self) -> Option<Spring> {
        if self.pro() {
            self.spring(31.0, 0.66)
        } else {
            self.spring(25.0, 0.42)
        }
    }
    /// What hangs on the pointer swings back.
    pub fn swing(&self) -> Option<Spring> {
        self.spring(13.0, 0.5)
    }
    /// One hop of an icon, from the ground to the ground.
    pub fn hop(&self) -> Duration {
        if self.style == Style::Calm {
            Duration::ZERO
        } else {
            self.time(if self.pro() { 430.0 } else { 520.0 })
        }
    }
    /// Light spreading from a click.
    pub fn bloom(&self) -> Duration {
        self.time(420.0)
    }
    /// A picture on its way across the screen; not at all for those who like it calm.
    pub fn flight(&self) -> Duration {
        if self.style == Style::Calm {
            Duration::ZERO
        } else {
            self.time(560.0)
        }
    }
    /// Hover and press feedback drawn by the app itself.
    pub fn feedback(&self) -> Option<Spring> {
        self.spring(if self.pro() { 40.0 } else { 32.0 }, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrives_and_overshoots_as_configured() {
        let s = Spring::new(15.0, 0.7);
        let peak = (0..2000).map(|i| s.sample(0.0, 0.0, 1.0, i as f32 / 1000.0).0).fold(0.0, f32::max);
        assert!((peak - 1.0 - s.overshoot()).abs() < 1e-3);
        assert!((s.sample(0.0, 0.0, 1.0, 3.0).0 - 1.0).abs() < 1e-4);
    }

    #[test]
    fn it_is_there_when_it_says_so() {
        let t0 = Instant::now();
        for z in [0.5, 0.78, 1.0, 1.6] {
            let mut a = Animated::new(0.0);
            assert_eq!(a.left(t0, 1.0), Duration::ZERO);
            a.go(t0, 300.0, Some(Spring::new(21.0, z)));
            let there = a.left(t0, 1.0);
            assert!((a.value(t0 + there - Duration::from_millis(4)) - 300.0).abs() > 1.0, "{z}: not sooner");
            for ms in (0..1000).step_by(5) {
                assert!((a.value(t0 + there + Duration::from_millis(ms)) - 300.0).abs() <= 1.0, "{z}: and it stays");
            }
            let later = a.left(t0 + there / 2, 1.0);
            assert!(later.abs_diff(there / 2) <= Duration::from_millis(5), "{z}: {later:?} of {there:?}");
        }
    }
    #[test]
    fn velocity_is_the_derivative() {
        for z in [0.5, 0.8, 1.0, 1.6] {
            let s = Spring::new(12.0, z);
            let h = 1e-3;
            for t in [0.05f32, 0.2, 0.5] {
                let d = (s.sample(3.0, -4.0, 8.0, t + h).0 - s.sample(3.0, -4.0, 8.0, t - h).0) / (2.0 * h);
                assert!((d - s.sample(3.0, -4.0, 8.0, t).1).abs() < 0.05, "zeta {z} t {t}");
            }
        }
    }

    #[test]
    fn interrupting_does_not_jump() {
        let t0 = Instant::now();
        let mut a = Animated::new(0.0);
        a.go(t0, 100.0, Some(Spring::new(15.0, 0.75)));
        let mid = t0 + Duration::from_millis(90);
        let (x, v) = a.at(mid);
        a.go(mid, 20.0, Some(Spring::new(19.0, 1.0)));
        let (x2, v2) = a.at(mid);
        assert!((x - x2).abs() < 1e-3 && (v - v2).abs() < 1e-2 && v > 0.0);
    }

    #[test]
    fn reduced_motion_is_instant() {
        let m = Motion { reduced: true, ..Default::default() };
        assert!(m.panel().is_none() && m.content_in().is_zero());
        let mut a = Animated::new(0.0);
        a.go(Instant::now(), 5.0, m.panel());
        assert_eq!(a.value(Instant::now()), 5.0);
    }

    #[test]
    fn the_wave_starts_at_the_pointer() {
        let m = Motion::default();
        assert!(m.wave(0.0).is_zero() && m.wave(-5.0).is_zero());
        assert!(m.wave(100.0) < m.wave(300.0) && m.wave(1e6) <= Duration::from_millis(121));
        assert!(m.emerge(1.0).unwrap().overshoot() > m.emerge(0.0).unwrap().overshoot());
    }

    #[test]
    fn pro_response_and_reversals() {
        for speed in [Speed::Relaxed, Speed::Normal, Speed::Snappy] {
            let m = Motion { style: Style::Pro, speed, reduced: false };
            assert!(m.panel().unwrap().overshoot() < 0.01);
            assert!(m.emerge(1.0).unwrap().overshoot() < 0.045);
            assert!(m.wave(100.0) < m.wave(500.0) && m.wave(500.0) < m.wave(2500.0));
            let mut a = Animated::new(40.0);
            let mut now = Instant::now();
            for (ms, target, s) in [(0, 620.0, m.panel()), (68, 40.0, m.retreat()), (38, 620.0, m.panel()), (115, 40.0, m.retreat())] {
                now += Duration::from_millis(ms);
                let state = a.at(now);
                a.go(now, target, s);
                assert_eq!(state, a.at(now));
            }
            assert_eq!(a.at(now + Duration::from_secs(1)), (40.0, 0.0));
            let off = Motion { reduced: true, ..m };
            assert_eq!(off.lens(), None);
            assert_eq!(off.panel(), None);
            assert!(off.content_in().is_zero() && off.wave(600.0).is_zero() && off.hop().is_zero());
        }
    }
    #[test]
    fn task_pulses_keep_position_under_rapid_reversal() {
        let mut a = Animated::new(0.0);
        let mut t = Instant::now();
        for i in 0..120 {
            let m = Motion { style: Style::Pro, ..Default::default() };
            let (s, k) = m.work_signal(i % 5 == 1).unwrap();
            let x = a.value(t);
            let v = a.impulse(t, s, k);
            assert_eq!(a.at(t), (x, v));
            t += Duration::from_millis(36);
            assert!(a.value(t).abs() < 2.0);
        }
        assert_eq!(a.value(t + Duration::from_secs(2)), 0.0);
        assert!(Motion { reduced: true, ..Default::default() }.work_signal(false).is_none());
    }
    #[test]
    fn top_row_has_a_soft_start_and_controlled_return() {
        for speed in [Speed::Relaxed, Speed::Normal, Speed::Snappy] {
            for style in [Style::Pro, Style::Springy, Style::Calm] {
                let m = Motion { speed, style, reduced: false };
                assert!(Motion { reduced: true, ..m }.top_row(200., 750.).is_none());
                let short = m.top_row(32., 50.).unwrap();
                let open = m.top_row(100., 920.).unwrap();
                assert!(short.omega > open.omega);
                for s in [short, open, m.top_row(920., 100.).unwrap()] {
                    assert_eq!(s.sample(2., 0., 10., 0.), (2., 0.));
                    // Velocity starts quadratically in time, without a force step.
                    let dt = 0.001 / s.omega;
                    let speed = s.sample(0., 0., 1., dt).1;
                    assert!(speed.abs() < s.omega * 0.00001);
                    let mut high = 0.0f32;
                    for i in 0..=500 {
                        let (x, v) = s.sample(0., 0., 1., i as f32 * 0.03 / s.omega);
                        assert!((-0.00001..=1.055).contains(&x) && v.is_finite());
                        high = high.max(x);
                    }
                    if style == Style::Calm {
                        assert!(high <= 1.00001);
                    } else if s == open {
                        assert!(high > 1.012);
                    }
                    assert!((s.sample(0., 0., 1., s.settle(0.0002)).0 - 1.).abs() < 0.0002);
                }
            }
        }
    }
    #[test]
    fn top_return_carries_velocity_and_constant_spacing() {
        let motion = Motion { style: Style::Pro, ..Default::default() };
        let mut w = Animated::new(122.);
        let mut pin = Animated::new(69.);
        let mut tick = Instant::now();
        for target in [450., 122., 274., 376., 32., 122., 450., 122.] {
            let old = w.at(tick);
            let s = motion.top_row(w.target(), target);
            w.go(tick, target, s);
            pin.go(tick, target / 2. + 8., s);
            assert_eq!(w.at(tick), old);
            for _ in 0..11 {
                tick += Duration::from_millis(8);
                assert!((pin.value(tick) - w.value(tick) * 0.5 - 8.).abs() < 0.001);
            }
        }
        assert_eq!(w.value(tick + Duration::from_secs(2)), 122.);
    }
    #[test]
    fn calm_never_overshoots() {
        let m = Motion { style: Style::Calm, ..Default::default() };
        assert_eq!(m.panel().unwrap().overshoot(), 0.0);
        assert_eq!(m.emerge(1.0).unwrap().overshoot(), 0.0);
        assert!(m.hop().is_zero());
    }
}
