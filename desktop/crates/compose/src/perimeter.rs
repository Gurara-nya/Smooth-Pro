//! A short completion pulse confined to the edges of the current monitor.
//! Six segments share one perimeter coordinate. There is no screen-sized
//! brush, blur surface, input window, capture, or per-frame Rust callback.
use crate::{
    glass::{span, ui_color},
    tuck::Ink,
    Gfx,
};
use std::time::Duration;
use windows::{core::*, UI::Composition::*};
use windows_numerics::{Vector2, Vector3};

fn xy(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
#[derive(Clone, Copy)]
struct Edge {
    origin: Vector2,
    size: Vector2,
    from: f32,
    vertical: bool,
    reverse: bool,
    outer: f32,
}
fn strips((w, h): (f32, f32), depth: f32) -> [Edge; 6] {
    let half = w * 0.5;
    let top = Edge { origin: xy(0., 0.), size: xy(half, depth), from: 0., vertical: false, reverse: true, outer: 0. };
    let side = Edge { origin: xy(0., 0.), size: xy(depth, h), from: half, vertical: true, reverse: false, outer: 0. };
    let bottom = Edge { origin: xy(0., h - depth), size: xy(half, depth), from: half + h, vertical: false, reverse: false, outer: 1. };
    [top, Edge { origin: xy(half, 0.), reverse: false, ..top }, side, Edge { origin: xy(w - depth, 0.), outer: 1., ..side }, bottom, Edge { origin: xy(half, h - depth), reverse: true, ..bottom }]
}
impl Edge {
    fn length(self) -> f32 {
        if self.vertical {
            self.size.Y
        } else {
            self.size.X
        }
    }
    fn point(self, travel: f32) -> Vector2 {
        let d = (travel - self.from) / self.length();
        let u = if self.reverse { 1. - d } else { d };
        if self.vertical {
            xy(self.outer, u)
        } else {
            xy(u, self.outer)
        }
    }
}

pub fn finish(gfx: &Gfx, screen: (f32, f32), k: f32, ink: &Ink, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let root = c.CreateContainerVisual()?;
    let kids = root.Children()?;
    let distance = screen.0 + screen.1;
    let move_ease = c.CreateCubicBezierEasingFunction(xy(0.32, 0.08), xy(0.56, 0.98))?;
    let main = ink.tail[0].mix(ink.tail[1], 0.38);
    for (width, ray, alpha) in [(37., 0.23, 0.46), (2.8, 0.13, 0.94)] {
        for edge in strips(screen, (width * k).round().max(1.)) {
            let b = c.CreateRadialGradientBrush()?;
            let radius = ray * distance / edge.length();
            b.SetEllipseRadius(if edge.vertical { xy(1., radius) } else { xy(radius, 1.) })?;
            let stops = b.ColorStops()?;
            for (offset, intensity) in [(0., 1.), (0.24, 0.7), (0.55, 0.25), (0.8, 0.06), (1., 0.)] {
                let col = main.mix(ink.tail[1], offset).alpha(alpha * intensity);
                stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(offset, ui_color(col))?)?;
            }
            let a = c.CreateVector2KeyFrameAnimation()?;
            let start = edge.point(-distance * 0.04);
            a.InsertKeyFrame(0., start)?;
            a.InsertKeyFrame(0.25, start)?;
            a.InsertKeyFrameWithEasingFunction(0.99, edge.point(distance * 1.075), &move_ease)?;
            a.SetDuration(span(time))?;
            b.StartAnimation(h!("EllipseCenter"), &a)?;
            let v = c.CreateSpriteVisual()?;
            v.SetOffset(Vector3 { X: edge.origin.X, Y: edge.origin.Y, Z: 0. })?;
            v.SetSize(edge.size)?;
            v.SetBrush(&b)?;
            kids.InsertAtTop(&v)?;
        }
    }
    let a = c.CreateScalarKeyFrameAnimation()?;
    for (t, value) in [(0., 0.), (0.25, 0.), (0.39, 1.), (0.75, 0.94), (0.87, 0.60), (1., 0.)] {
        a.InsertKeyFrame(t, value)?;
    }
    a.SetDuration(span(time))?;
    root.StartAnimation(h!("Opacity"), &a)?;
    Ok(root)
}
#[test]
fn wave_meets_at_corners_and_leaves_the_middle_free() {
    for (w, h) in [(720., 760.), (3840., 2160.), (1440., 2560.)] {
        let edges = strips((w, h), 36.);
        for edge in edges {
            assert!(edge.size.X <= 36. || edge.size.Y <= 36.);
            assert!(edge.origin.X + edge.size.X <= w && edge.origin.Y + edge.size.Y <= h);
        }
        for side in 0..2 {
            let point = |i: usize, d: f32| {
                let e = edges[i * 2 + side];
                let p = e.point(d);
                (e.origin.X + p.X * e.size.X, e.origin.Y + p.Y * e.size.Y)
            };
            assert_eq!(point(0, 0.), (w / 2., 0.));
            assert_eq!(point(0, w / 2.), point(1, w / 2.));
            assert_eq!(point(1, w / 2. + h), point(2, w / 2. + h));
            assert_eq!(point(2, w + h), (w / 2., h));
        }
    }
}
