//! The card of a new task: a live picture of the window it began in, with light in the colour of its
//! program around it.
//!
//! It lives in the window manager's own tree. Only there a window can be shown without its picture ever
//! coming here: this program says where, the window manager draws it, as in the previews of the bar.
use crate::thumbs::{live, Beat, Tree};
use crate::tuck::{lerp, part, soft, Ink, Pose, Route, GONE};
use crate::Gfx;
use smooth_shapes::color::Color;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_SOFT;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;

/// Pixels across the wheel of colours. It is drawn once and turned; there is nothing sharp in it.
const WHEEL: usize = 192;

pub(crate) struct Card {
    root: IDCompositionVisual2,
    group: IDCompositionEffectGroup,
    /// What the window manager has registered.
    ids: Vec<isize>,
    start: Instant,
    time: Duration,
    /// When nothing of it is left.
    pub end: Instant,
}

/// Where the pictures of the window lie, in parts of a pixel.
const FINE: [(f32, f32); 4] = [(-0.25, -0.25), (0.25, 0.25), (0.25, -0.25), (-0.25, 0.25)];

fn forget(ids: &[isize]) {
    for id in ids {
        let _ = unsafe { DwmUnregisterThumbnail(*id) };
    }
}

/// How much of it is to be seen.
fn seen(t: f32) -> f32 {
    soft(part(t, (0.0, 0.13))) * (1.0 - soft(part(t, (0.985, GONE - 0.02))))
}

fn bytes(c: Color) -> [u8; 4] {
    let n = |v: f32| (v.clamp(0.0, 1.0) * c.a * 255.0).round() as u8;
    [n(c.b), n(c.g), n(c.r), (c.a * 255.0).round() as u8]
}

/// All the shades in a circle, each running softly into the next. A pearl is bright in the middle.
fn wheel(ink: &Ink, pearl: bool) -> Vec<u8> {
    let (n, mid) = (ink.wheel.len(), (WHEEL as f32 - 1.0) * 0.5);
    let mut out = Vec::with_capacity(WHEEL * WHEEL * 4);
    for y in 0..WHEEL {
        for x in 0..WHEEL {
            let turn = ((y as f32 - mid).atan2(x as f32 - mid) / std::f32::consts::TAU).rem_euclid(1.0) * n as f32;
            let i = turn as usize % n;
            let c = ink.wheel[i].mix(ink.wheel[(i + 1) % n], soft(turn.fract()));
            let far = (y as f32 - mid).hypot(x as f32 - mid) / mid;
            out.extend(bytes(if pearl { c.mix(Color::WHITE, 0.92 * (-(far / 0.40).powi(2)).exp()) } else { c }));
        }
    }
    out
}

/// The shade of a card of this size, `sigma` wide and at half the resolution: it is soft anyway.
fn shade(w: f32, h: f32, sigma: f32) -> ((u32, u32), Vec<u8>) {
    let reach = sigma * 3.0;
    let size = (((w + reach * 2.0) * 0.5).ceil() as u32, ((h + reach * 2.0) * 0.5).ceil() as u32);
    // Close enough to the blurred edge of a long wall.
    let wall = |d: f32| 1.0 / (1.0 + (-1.7 * d / sigma).exp());
    let across = |i: u32, long: f32| {
        let at = (i as f32 + 0.5) * 2.0 - reach;
        wall(at) * wall(long - at)
    };
    let row: Vec<f32> = (0..size.0).map(|i| across(i, w)).collect();
    let mut out = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for y in 0..size.1 {
        let v = across(y, h);
        for u in &row {
            out.extend([0, 0, 0, (u * v * 255.0).round() as u8]);
        }
    }
    (size, out)
}

/// A band of light: white in the middle, with the colour of the card on either side. Without that it
/// could not be seen on a white window.
fn gleam(ink: &Ink) -> ((u32, u32), Vec<u8>) {
    let (w, h) = (96u32, 4u32);
    // All white it would be a grey haze on a dark one, and there are dark windows on a light desktop too.
    let (full, white) = if ink.dark { (0.30, 0.45) } else { (0.30, 0.66) };
    let bell = |x: f32, wide: f32| (-(x / wide).powi(2)).exp();
    let row: Vec<u8> = (0..w)
        .flat_map(|i| {
            let x = (i as f32 + 0.5) / w as f32 * 2.0 - 1.0;
            bytes(ink.tail[0].mix(Color::WHITE, white * bell(x, 0.24)).alpha(bell(x, 0.46) * (1.0 - x * x) * full))
        })
        .collect();
    ((w, h), row.repeat(h as usize))
}

impl Card {
    /// Everything is worked out at once and plays by itself from the next picture on.
    pub fn new(t: &Tree, gfx: &Gfx, win: HWND, source: HWND, way: &Route, ink: &Ink, time: Duration) -> Result<Card> {
        let dev = &t.dev;
        let size = unsafe {
            let id = DwmRegisterThumbnail(win, source)?;
            let size = DwmQueryThumbnailSourceSize(id);
            let _ = DwmUnregisterThumbnail(id);
            size?
        };
        if size.cx <= 0 || size.cy <= 0 {
            return Err(Error::empty());
        }
        // Made this much smaller, letters would fall apart: only a few of their pixels are looked at. Several
        // pictures of it, each a part of a pixel off, laid over one another even that out.
        let (pictures, ids): (Vec<IUnknown>, Vec<isize>) = (0..FINE.len()).map_while(|_| live(t, win, source, size)).unzip();
        Self::build(dev, gfx, &pictures, (size.cx as f32, size.cy as f32), way, ink, time)
            .and_then(|(root, group, start)| {
                unsafe { t.host.AddVisual(&root, false, None)? };
                Ok(Card { root, group, ids: ids.clone(), start, time, end: start + time.mul_f32(GONE) + Duration::from_millis(20) })
            })
            .inspect_err(|_| forget(&ids))
    }
    fn build(
        dev: &IDCompositionDesktopDevice,
        gfx: &Gfx,
        pictures: &[IUnknown],
        (pw, ph): (f32, f32),
        way: &Route,
        ink: &Ink,
        time: Duration,
    ) -> Result<(IDCompositionVisual2, IDCompositionEffectGroup, Instant)> {
        if pictures.is_empty() {
            return Err(Error::empty());
        }
        let (fx, k, (cw, ch)): (IDCompositionDevice3, f32, _) = (dev.cast()?, way.k, way.size());
        let small = dev.cast::<IDCompositionDevice2>()?;
        let sheet = |size: (u32, u32), bits: &[u8]| gfx.sheet(&small, size, bits);
        let sigma = 13.0 * k;
        let (((sw, sh), dark), ((bw, bh), band)) = (shade(cw, ch, sigma), gleam(ink));
        let (dark, band, hairline) = (sheet((sw, sh), &dark)?, sheet((bw, bh), &band)?, sheet((8, 8), &bytes(Color::WHITE.alpha(0.7)).repeat(64))?);
        let round = (WHEEL as u32, WHEEL as u32);
        let (light, pearl) = (sheet(round, &wheel(ink, false))?, sheet(round, &wheel(ink, true))?);
        // The clock starts when all of that is ready.
        let beat = Beat::new(Some(dev));
        let (long, end) = (time.as_secs_f32(), beat.start + time.mul_f32(GONE));
        // A number that depends on where the card is, for as long as there is one.
        let follow = |f: &dyn Fn(f32, Pose) -> f32| -> Result<IDCompositionAnimation> {
            beat.curve(dev, end, |now| {
                let t = (now.saturating_duration_since(beat.start).as_secs_f32() / long).min(GONE);
                let (d, at) = (0.002, |t: f32| f(t, way.carried(t, long)));
                (at(t), (at(t + d) - at(t - d)) / (2.0 * d * long))
            })
        };
        unsafe {
            let part_of = |parent: &IDCompositionVisual2| -> Result<IDCompositionVisual2> {
                let v = dev.CreateVisual()?;
                v.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
                v.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                parent.AddVisual(&v, false, None)?;
                Ok(v)
            };
            // Nothing outside of the card, made larger by so much.
            let cut = |v: &IDCompositionVisual2, out: &dyn Fn(f32) -> f32| -> Result<()> {
                let c = dev.CreateRectangleClip()?;
                c.SetLeft(&follow(&|t, p| -p.w * 0.5 - out(t))?)?;
                c.SetRight(&follow(&|t, p| p.w * 0.5 + out(t))?)?;
                c.SetTop(&follow(&|t, p| -p.h * 0.5 - out(t))?)?;
                c.SetBottom(&follow(&|t, p| p.h * 0.5 + out(t))?)?;
                let r = follow(&|t, p| (p.r + out(t)).max(0.0))?;
                c.SetTopLeftRadiusX(&r)?;
                c.SetTopLeftRadiusY(&r)?;
                c.SetTopRightRadiusX(&r)?;
                c.SetTopRightRadiusY(&r)?;
                c.SetBottomLeftRadiusX(&r)?;
                c.SetBottomLeftRadiusY(&r)?;
                c.SetBottomRightRadiusX(&r)?;
                c.SetBottomRightRadiusY(&r)?;
                v.SetClip(&c)
            };
            let root = dev.CreateVisual()?;
            root.SetOffsetX(&follow(&|_, p| p.x)?)?;
            root.SetOffsetY(&follow(&|_, p| p.y)?)?;
            let group = dev.CreateEffectGroup()?;
            group.SetOpacity(&follow(&|t, _| seen(t))?)?;
            root.SetEffect(&group)?;

            // The shade it casts, from the size of the card as it pops up.
            let v = part_of(&root)?;
            v.SetContent(&dark)?;
            let s = dev.CreateScaleTransform()?;
            s.SetCenterX2(0.0)?;
            s.SetCenterY2(0.0)?;
            s.SetScaleX(&follow(&|_, p| 2.0 * p.w / cw)?)?;
            s.SetScaleY(&follow(&|_, p| 2.0 * p.h / ch)?)?;
            v.SetTransform(&s)?;
            v.SetOffsetX(&follow(&|_, p| -(sw as f32) * p.w / cw)?)?;
            v.SetOffsetY(&follow(&|_, p| -(sh as f32) * p.h / ch + 9.0 * k * p.h / ch)?)?;
            let faint = dev.CreateEffectGroup()?;
            faint.SetOpacity2(if ink.dark { 0.55 } else { 0.30 })?;
            v.SetEffect(&faint)?;

            // The light, turning around the middle of the card. It reaches just as far as the corners do.
            let turning = |on: &IDCompositionVisual2, what: &IDCompositionSurface, out: &dyn Fn(f32) -> f32, ahead: f32| -> Result<IDCompositionVisual2> {
                let v = part_of(on)?;
                v.SetContent(what)?;
                let (mid, turn, wide) = (dev.CreateTranslateTransform()?, dev.CreateRotateTransform()?, dev.CreateScaleTransform()?);
                let n = WHEEL as f32;
                mid.SetOffsetX2(-n * 0.5)?;
                mid.SetOffsetY2(-n * 0.5)?;
                turn.SetAngle(&follow(&|t, _| ahead + 300.0 * t)?)?;
                let reach = std::f32::consts::SQRT_2 * 1.03 / n;
                wide.SetScaleX(&follow(&|t, p| (p.w + 2.0 * out(t)) * reach)?)?;
                wide.SetScaleY(&follow(&|t, p| (p.h + 2.0 * out(t)) * reach)?)?;
                v.SetTransform(&dev.CreateTransformGroup(&[Some(mid.cast()?), Some(turn.cast()?), Some(wide.cast()?)])?)?;
                Ok(v)
            };
            // Small when it pops up and when it lands.
            let bloom = |t: f32| soft(part(t, (0.0, 0.26))) * (1.0 - 0.72 * soft(part(t, (0.45, 0.98))));
            let haze = part_of(&root)?;
            let blur = fx.CreateGaussianBlurEffect()?;
            blur.SetBorderMode(D2D1_BORDER_MODE_SOFT)?;
            blur.SetStandardDeviation(&follow(&|t, _| k * lerp(3.0, 16.0, bloom(t)))?)?;
            haze.SetEffect(&blur)?;
            let ring = part_of(&haze)?;
            let spread = |t: f32| k * lerp(1.0, 9.0, bloom(t));
            cut(&ring, &spread)?;
            turning(&ring, &light, &spread, 24.0)?;

            // The same again, sharp: its rim.
            let rim = |t: f32| k * lerp(2.6, 1.5, soft(part(t, (0.5, 1.0))));
            let ring = part_of(&root)?;
            cut(&ring, &rim)?;
            turning(&ring, &light, &rim, 0.0)?;

            // A hairline of white inside of it, as the edge of a sheet of glass.
            let hair = part_of(&root)?;
            cut(&hair, &|_| 0.0)?;
            let v = part_of(&hair)?;
            v.SetContent(&hairline)?;
            let s = dev.CreateScaleTransform()?;
            s.SetScaleX2(cw / 8.0 + 1.0)?;
            s.SetScaleY2(ch / 8.0 + 1.0)?;
            v.SetTransform(&s)?;
            v.SetOffsetX2(-cw * 0.5 - 4.0)?;
            v.SetOffsetY2(-ch * 0.5 - 4.0)?;

            // The window itself. It always fills the card.
            let page = part_of(&root)?;
            cut(&page, &|_| -0.9 * k)?;
            let (mid, cover) = (dev.CreateTranslateTransform()?, dev.CreateScaleTransform()?);
            mid.SetOffsetX2(-pw * 0.5)?;
            mid.SetOffsetY2(-ph * 0.5)?;
            let much = follow(&|_, p| (p.w / pw).max(p.h / ph))?;
            cover.SetScaleX(&much)?;
            cover.SetScaleY(&much)?;
            let both = dev.CreateTransformGroup(&[Some(mid.cast()?), Some(cover.cast()?)])?;
            for (i, (picture, (x, y))) in pictures.iter().zip(FINE).enumerate() {
                let v = part_of(&page)?;
                v.SetTransform(&both)?;
                v.SetOffsetX2(x)?;
                v.SetOffsetY2(y)?;
                // As much of each as makes them all count the same.
                let share = dev.CreateEffectGroup()?;
                share.SetOpacity2(1.0 / (i + 1) as f32)?;
                v.SetEffect(&share)?;
                v.AddVisual(&picture.cast::<IDCompositionVisual2>()?, false, None)?;
            }

            // Light glides across it once, as it turns towards the island.
            let v = part_of(&page)?;
            v.SetContent(&band)?;
            let (mid, wide, lean) = (dev.CreateTranslateTransform()?, dev.CreateScaleTransform()?, dev.CreateRotateTransform()?);
            mid.SetOffsetX2(-(bw as f32) * 0.5)?;
            mid.SetOffsetY2(-(bh as f32) * 0.5)?;
            wide.SetScaleX2(cw * 0.75 / bw as f32)?;
            wide.SetScaleY2(ch * 2.4 / bh as f32)?;
            lean.SetAngle2(19.0)?;
            v.SetTransform(&dev.CreateTransformGroup(&[Some(mid.cast()?), Some(wide.cast()?), Some(lean.cast()?)])?)?;
            v.SetOffsetX(&follow(&|t, _| cw * lerp(-1.05, 1.05, soft(part(t, (0.05, 0.56)))))?)?;

            // Too small to make out what it shows, it becomes a drop of light. That is what the island gets.
            let v = turning(&page, &pearl, &|_| 0.0, 60.0)?;
            let melt = dev.CreateEffectGroup()?;
            melt.SetOpacity(&follow(&|t, _| 0.94 * soft(part(t, (0.56, 0.90))))?)?;
            v.SetEffect(&melt)?;
            Ok((root, group, beat.start))
        }
    }
    /// It goes on along its way, but nothing of it is left after `out`.
    pub fn fade(&mut self, dev: &IDCompositionDesktopDevice, out: Duration) {
        let beat = Beat::new(Some(dev));
        let long = out.as_secs_f32().max(0.001);
        let from = seen(beat.start.saturating_duration_since(self.start).as_secs_f32() / self.time.as_secs_f32());
        let end = beat.start + out;
        let dim = beat.curve(dev, end, |now| {
            let u = (now.saturating_duration_since(beat.start).as_secs_f32() / long).min(1.0);
            (from * (1.0 - soft(u)), -from * 6.0 * u * (1.0 - u) / long)
        });
        let _ = dim.and_then(|a| unsafe { self.group.SetOpacity(&a) });
        self.end = self.end.min(end + Duration::from_millis(20));
    }
    pub fn remove(self, t: Option<&Tree>) {
        unsafe {
            if let Some(t) = t {
                let _ = t.host.RemoveVisual(&self.root);
            }
            forget(&self.ids);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_comes_and_goes_softly() {
        assert_eq!((seen(0.0), seen(0.5), seen(GONE)), (0.0, 1.0, 0.0));
        for i in 0..1200 {
            let t = i as f32 / 1000.0;
            assert!((seen(t + 0.001) - seen(t)).abs() < 0.015);
        }
        // It is still all there when the island takes it in.
        assert_eq!(seen(crate::tuck::TOUCH), 1.0);
    }

    #[test]
    fn its_light_has_no_other_colours_in_it() {
        let c = smooth_shapes::color::rgb(0x14cbab);
        let ink = Ink { wheel: [c; 8], tail: [c; 4], dark: false };
        assert!(wheel(&ink, false).chunks(4).all(|p| p == bytes(c)));
        // Nothing but that and white.
        for p in wheel(&ink, true).chunks(4).chain(gleam(&ink).1.chunks(4)) {
            assert!(p[2] <= p[0] && p[0] <= p[1] && p[1] <= p[3], "{p:?}");
        }
    }
}
