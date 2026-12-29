//! Where the islands of one screen go.
use crate::state::State;
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{Edge, Island};
use smooth_core::layout::{fit_apps, grow, row, Item, Placed};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
pub const TOP_INSET: f32 = GAP;
/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let order = &st.cfg.bar.order;
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    let top = st.cfg.bar.dual();
    let upper = grown.filter(|(i, _)| st.cfg.bar.above(*i));
    let grown = grown.filter(|(i, _)| !st.cfg.bar.above(*i));
    let mut items: Vec<_> = order.iter().filter(|i| !st.cfg.bar.above(**i)).map(|i| Item { kind: *i, w: if *i == Island::Apps { 0.0 } else { bar::size(st, sh, *ctx, *i).0 } }).collect();
    // Keep the user's position in the order even when all favourite apps are closed.
    items.retain(|i| i.kind != Island::Tray || i.w > 0.0);
    if !st.cfg.bar.show_empty_shelf && st.shelf.paths.is_empty() && st.shelf.over != Some(ctx.monitor) && !matches!(grown, Some((Island::Shelf, _))) {
        items.retain(|i| i.kind != Island::Shelf);
    }
    if !top && (!st.activity.rows.is_empty() || st.work.current().is_some() || matches!(grown, Some((Island::Activity, _)))) {
        let pos = items.iter().position(|i| i.kind == Island::Ai).unwrap_or_else(|| items.iter().position(|i| i.kind == Island::Pill).unwrap_or(0));
        items.insert(pos, Item { kind: Island::Activity, w: crate::views::activity::width(st) });
    }
    // The apps take what the others leave.
    let n = st.tasks_on(ctx.monitor).len();
    loop {
        let others: f32 = items.iter().filter(|i| i.kind != Island::Apps).map(|i| i.w + GAP).sum();
        let (least, room) = (10.0 + bar::SLOT, ctx.w - MARGIN * 2.0 - others);
        ctx.apps = fit_apps(n, bar::SLOT, least, room);
        if ctx.apps >= n.min(4) && room >= least {
            break;
        }
        // Too tight: apps matter more than the widgets, and those furthest from the pill go first.
        let far = |i: &Item<Island>| order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid);
        let Some(out) = items.iter().filter(|i| !i.kind.fixed()).max_by_key(|i| far(i)).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = bar::size(st, sh, *ctx, Island::Apps).0;
    }
    // At the end of the row, the button for the desktop goes to the corner, where Windows has its own. The rest stays in the middle.
    let corner = items.pop_if(|i| i.kind == Island::ShowDesktop).map(|i| Placed { kind: i.kind, x: (ctx.w - MARGIN - i.w).floor(), w: i.w });
    let mut placed = row(&items, ctx.w, GAP);
    let corner = corner.filter(|c| {
        let room = placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x);
        if !room {
            items.push(Item { kind: c.kind, w: c.w });
            placed = row(&items, ctx.w, GAP);
        }
        room
    });
    if let Some((i, s)) = grown {
        // A panel stays over its island, and one from the side opens away from the pill.
        let at = order.iter().position(|o| *o == i).unwrap_or(mid);
        let hold = match at.cmp(&mid) {
            _ if matches!(i, Island::Shelf | Island::Activity) => 0.5,
            Ordering::Less => 1.0,
            Ordering::Equal => 0.5,
            Ordering::Greater => 0.0,
        };
        placed = grow(&placed, i, s.0, hold, ctx.w, GAP, MARGIN);
    }
    // Like everything next to a panel, it leaves when there is no room for both.
    placed.extend(corner.filter(|c| placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x)));
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let line = if bottom { ctx.h - MARGIN - bar::PILL_H / 2.0 } else { MARGIN + bar::PILL_H / 2.0 };
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::pill_height(st),
            _ if p.kind == Island::Activity => crate::views::activity::chip_height(st),
            _ => bar::H,
        };
        // Panels grow away from the edge.
        (p.kind, rect(p.x, if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 }, p.w, h))
    };
    let mut out: Vec<_> = placed.into_iter().map(place).collect();
    if top {
        top_row(st, sh, *ctx, upper, &mut out);
    }
    out
}

/// The invisible work center fits into the space between the pins. Use the
/// same origin for an entry and its reverse, including with a single pin.
pub fn seed(w: f32, pins: impl Iterator<Item = Rect>, scale: f32) -> smooth_compose::Shape {
    let pins: Vec<_> = pins.collect();
    let x = match pins.len() {
        0 => w * 0.5,
        1 => pins[0].x - GAP * 0.5,
        n => (pins[n / 2 - 1].right() + pins[n / 2].x) * 0.5,
    };
    let r = rect(x - 2., TOP_INSET + crate::views::activity::TOP_H * 0.5 - 2., 4., 4.);
    smooth_compose::Shape { rect: crate::surface::px(r, scale), radius: 2. * scale }
}

/// Top widgets are measured separately: a growing conversation never resizes
/// the app dock. Reserve the centre for the AI work center and grow downward.
fn top_row(st: &State, sh: &Shared, ctx: Ctx, grown: Option<(Island, (f32, f32))>, out: &mut Vec<(Island, Rect)>) {
    let space = (ctx.w - 2.0 * MARGIN).max(1.0);
    let mut pins: Vec<_> = st.cfg.bar.order.iter().copied().filter(|&i| st.cfg.bar.above(i)).collect();
    if crate::views::activity::has_chip(st) || grown.is_some_and(|g| g.0 == Island::Activity) {
        pins.insert(pins.len() / 2, Island::Activity);
    }
    if pins.is_empty() {
        return;
    }
    let mut items: Vec<_> = pins
        .into_iter()
        .map(|kind| {
            let size = grown.filter(|g| g.0 == kind).map(|g| g.1).unwrap_or_else(|| bar::size(st, sh, ctx, kind));
            (Item { kind, w: size.0.min(space) }, size.1)
        })
        .collect();
    let total = |items: &[(Item<Island>, f32)]| items.iter().map(|p| p.0.w + GAP).sum::<f32>() - GAP;
    while items.len() > 1 && total(&items) > space {
        let mid = items.iter().position(|p| p.0.kind == Island::Activity).unwrap_or_default();
        // The open panel wins on a very small screen; keep work and quotas
        // ahead of secondary widgets. Removed items return as the panel folds.
        let drop = items
            .iter()
            .enumerate()
            .filter(|(_, p)| !grown.is_some_and(|g| g.0 == p.0.kind))
            .max_by_key(|(n, p)| (p.0.kind != Island::Activity, p.0.kind != Island::Ai, n.abs_diff(mid)))
            .map(|(i, _)| i);
        let Some(index) = drop else { break };
        items.remove(index);
    }
    let used = total(&items);
    let left = items.iter().take_while(|p| p.0.kind != Island::Activity).map(|p| p.0.w + GAP).sum::<f32>();
    let centre = items.iter().find(|p| p.0.kind == Island::Activity).map_or(used / 2.0, |p| left + p.0.w / 2.0);
    let mut x = (ctx.w * 0.5 - centre).round().clamp(MARGIN, (ctx.w - MARGIN - used).max(MARGIN));
    for (p, h) in items {
        out.push((p.kind, rect(x, TOP_INSET, p.w, h.min((ctx.h - STRIP - 2.0 * MARGIN).max(1.0)))));
        x += p.w + GAP;
    }
}

/// Keep the whole row clear, even when a notification makes the pill taller.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    let gap = if st.cfg.bar.magnify { 16.0 } else { 10.0 };
    let inset = MARGIN + bar::pill_height(st) + gap;
    let w = size.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
    let opposite = if st.cfg.bar.dual() { TOP_INSET + crate::views::activity::TOP_H + gap } else { MARGIN };
    let h = size.1.min((ctx.h - inset - opposite).max(1.0));
    let x = (from.cx() - w / 2.0).clamp(MARGIN, (ctx.w - w - MARGIN).max(MARGIN));
    let y = if st.cfg.bar.edge == Edge::Bottom { ctx.h - inset - h } else { inset };
    rect(x, y, w, h)
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let bottom = ctx.h - MARGIN - bar::PILL_H;
    let y = if st.cfg.bar.edge == Edge::Bottom && !(st.cfg.bar.dual() && from.cy() < ctx.h * 0.5) { from.y.min(bottom + 3.0) - gap - s.1 } else { from.bottom().max(MARGIN + bar::PILL_H - 3.0) + gap };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    if st.cfg.bar.dual() && y < STRIP {
        return above(st, ctx, rect(x, STRIP, 0.0, 0.0), s, 4.0);
    }
    if if bottom { y > ctx.h - STRIP } else { y < STRIP } {
        return above(st, ctx, rect(x, if bottom { ctx.h - STRIP } else { STRIP }, 0.0, 0.0), s, 4.0);
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { apps: 0, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn compact_row_reserves_only_live_space_and_has_one_radius() {
        use crate::views::activity::{self, Form};
        use smooth_core::activity::{Client, Event, Kind};
        use Island::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1536., 900.);
        let idle = islands(&st, &sh, &mut ctx, None);
        assert_eq!(activity::form(&st), Form::Hidden);
        assert!(!idle.iter().any(|p| p.0 == Activity));
        assert!((idle.iter().find(|p| p.0 == Ai).unwrap().1.cx() - ctx.w * 0.5).abs() <= 0.5);
        st.cfg.bar.place(Cpu, Some(Edge::Top));
        crate::render::top_demo(&mut st, "top-start");
        assert_eq!(activity::form(&st), Form::Event);
        assert_eq!(activity::launch_client(&st), Some(Client::Antigravity));
        st.cfg.ai.task_flight = false;
        assert!(activity::launch_client(&st).is_none());
        st.cfg.ai.task_flight = true;
        st.activity.notice = None;
        assert_eq!(activity::form(&st), Form::Lights);
        assert_eq!(activity::width(&st), 122.);
        let compact = islands(&st, &sh, &mut ctx, None);
        let top: Vec<_> = compact.iter().filter(|(i, _)| st.cfg.bar.above(*i)).collect();
        assert_eq!(top.len(), 3);
        for scale in [1., 1.25, 1.5, 2.] {
            let mut prev = None;
            for (i, r) in &top {
                let p = crate::surface::px(*r, scale);
                assert_eq!(p.y, TOP_INSET * scale);
                assert_eq!(p.h, 32. * scale);
                assert_eq!(crate::views::radius(&crate::state::What::Island(*i), r.h), 16.);
                if let Some(right) = prev {
                    assert_eq!(p.x - right, GAP * scale);
                }
                prev = Some(p.right());
            }
        }
        crate::render::top_demo(&mut st, "top-wait");
        assert_eq!(activity::form(&st), Form::Event);
        assert!(activity::launch_client(&st).is_none());
        st.activity.prune(smooth_core::activity::now() + 3000);
        assert_eq!(activity::form(&st), Form::Lights);
        assert_eq!(st.activity.waiting(), 1);
        crate::render::top_demo(&mut st, "top-one");
        assert_eq!(activity::width(&st), 32.);
        let now = smooth_core::activity::now();
        let mut child = Event::new(Client::Codex, 100, Kind::Begin, now);
        child.child = 130;
        st.activity.apply(child, false, now);
        assert!(activity::launch_client(&st).is_none());
        let mut end = Event::new(Client::Codex, 100, Kind::Stop, now + 1);
        end.background = Some(vec![]);
        st.activity.apply(end, false, now + 1);
        assert_eq!(activity::form(&st), Form::Hidden);
        assert!(!islands(&st, &sh, &mut ctx, None).iter().any(|p| p.0 == Activity));
        assert!(islands(&st, &sh, &mut ctx, Some((Activity, (450., 224.)))).iter().any(|p| p.0 == Activity));
        crate::render::sample_alert(&mut st);
        assert_eq!(activity::form(&st), Form::Message);
        assert_eq!(activity::chip_height(&st), 60.);
        assert!(activity::launch_client(&st).is_none());
    }
    #[test]
    fn independent_rows_and_overflow_priority() {
        use Island::*;
        let sh = shared();
        for width in [540., 800., 1280., 1920., 3440.] {
            let (mut ctx, mut st) = screen(width, 768.);
            crate::render::work(&mut st);
            let dock = |v: &[(Island, Rect)]| v.iter().filter(|p| p.1.y > 600.).copied().collect::<Vec<_>>();
            let v = islands(&st, &sh, &mut ctx, None);
            assert_eq!(v.iter().find(|p| p.0 == Activity).unwrap().1.cx(), width / 2.);
            let open = islands(&st, &sh, &mut ctx, Some((Activity, (450., 520.))));
            assert_eq!(dock(&v), dock(&open));
            assert_eq!(open.iter().find(|p| p.0 == Activity).unwrap().1.y, TOP_INSET);
            for &kind in Island::PINNABLE {
                st.cfg.bar.place(kind, Some(Edge::Top));
            }
            for kind in [Activity, Status, Cpu, Memory, Ai, Network] {
                let v = islands(&st, &sh, &mut ctx, Some((kind, (440., 510.))));
                let mut edge = 0.;
                assert_eq!(v.iter().filter(|p| p.0 == kind).count(), 1);
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= width && r.bottom() <= ctx.h, "{width}: {i:?} {r:?}");
                    if st.cfg.bar.above(*i) {
                        assert!(r.x >= edge);
                        edge = r.right() + GAP;
                        assert_eq!(r.y, TOP_INSET);
                    }
                }
            }
        }
    }

    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn shelf_stays_attached_on_both_edges_and_returns_after_a_drop() {
        let sh = shared();
        for width in [800.0, 1366.0, 1920.0] {
            for edge in [Edge::Top, Edge::Bottom] {
                let (mut ctx, mut st) = screen(width, 720.0);
                st.cfg.bar.edge = edge;
                st.cfg.bar.show_empty_shelf = false;
                let has = |items: &[(Island, Rect)]| items.iter().any(|(i, _)| *i == Island::Shelf);
                let idle = islands(&st, &sh, &mut ctx, None);
                assert!(!has(&idle));
                st.shelf.over = Some(ctx.monitor);
                assert!(has(&islands(&st, &sh, &mut ctx, None)));
                let mut other = Ctx { monitor: ctx.monitor + 1, ..ctx };
                assert!(!has(&islands(&st, &sh, &mut other, None)));
                st.shelf.over = None;
                assert_eq!(idle, islands(&st, &sh, &mut ctx, None));
                st.shelf.add(vec![r"C:\test.txt".into()]);
                let bounds = |row: Vec<(Island, Rect)>| row.into_iter().find(|(i, _)| *i == Island::Shelf).unwrap().1;
                let chip = bounds(islands(&st, &sh, &mut ctx, None));
                let size = crate::shelf::size(&st, ctx);
                let open = bounds(islands(&st, &sh, &mut ctx, Some((Island::Shelf, size))));
                assert!(open.x >= MARGIN && open.right() <= width - MARGIN);
                assert!(open.x <= chip.cx() && open.right() >= chip.cx());
                assert_eq!(if edge == Edge::Top { open.y } else { open.bottom() }, if edge == Edge::Top { chip.y } else { chip.bottom() });
                assert_eq!(chip.w, crate::shelf::CHIP);
            }
        }
    }

    #[test]
    fn popovers_clear_the_bar_on_both_edges() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (id, island) in &row {
                            match st.cfg.bar.side_of(*id) {
                                Edge::Bottom => assert!(r.bottom() + 10.0 <= island.y),
                                Edge::Top => assert!(r.y >= island.bottom() + 10.0),
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        // This test is about the taskbar's order, independent of the upper row.
        let lower = |list: Vec<(Island, Rect)>| list.into_iter().filter(|p| p.1.y > 100.).collect::<Vec<_>>();
        let before = lower(islands(&st, &sh, &mut ctx, None));
        st.cfg.bar.order.push(Island::ShowDesktop);
        let mut after = lower(islands(&st, &sh, &mut ctx, None));
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        assert_eq!(after, before, "the others do not make room for it");
        // It gives way to a panel that needs its place.
        for (w, stays) in [(300.0, true), (1500.0, false)] {
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
            assert_eq!(v.iter().any(|(i, _)| *i == Island::ShowDesktop), stays);
        }
        // Anywhere else, and without room to stand apart, it is one of the row.
        st.cfg.bar.order.rotate_right(1);
        let v = islands(&st, &sh, &mut ctx, None);
        assert_eq!((v[0].0, v[0].1.right() + GAP), (Island::ShowDesktop, v[1].1.x));
        st.cfg.bar.order.rotate_left(1);
        let w = before.last().unwrap().1.right() - before[0].1.x + 2.0 * MARGIN + GAP + bar::H;
        let v = lower(islands(&st, &sh, &mut screen(w, 864.0).0, None));
        assert_eq!(v[v.len() - 2].1.right() + GAP, v[v.len() - 1].1.x);
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        // One that may stand apart from the row has a test of its own.
        st.cfg.bar.order = Island::ALL.iter().copied().filter(|i| *i != Island::ShowDesktop).collect();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let mut lower = v.iter().filter(|(i, _)| !st.cfg.bar.above(*i));
            let (first, last) = (lower.next().unwrap().1, lower.next_back().unwrap().1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
