//! The panels that open above the smaller islands.
use super::bar::*;
use crate::state::*;
use crate::ui::*;
use smooth_core::config::{Count, Island, Seat};
use smooth_core::date::{Date, DAY};
use smooth_core::i18n::{capital, plural, span, tr, weekday, weekday_short};
use smooth_core::usage::{seats, Plan, Window};
use smooth_core::{rect, Rect};
use smooth_platform::media::{Button, Cmd, Player};
use smooth_platform::wins::Win;

const PAD: f32 = 18.0;
const TOP: usize = 6;
const TRANSPORT: f32 = 44.0;
/// One window among those of an app.
pub const PREVIEW: (f32, f32) = (230.0, 170.0);

pub fn size(st: &State, ctx: Ctx, w: &What) -> (f32, f32) {
    let max = ctx.h - 90.0;
    match w {
        What::Weather => (400.0, 376.0),
        What::Windows(id) => {
            let n = st.windows_on(id, ctx.monitor).len().max(1);
            let cols = n.min(4) as f32;
            let keys = if preview_player(st, id).is_some() { TRANSPORT } else { 0.0 };
            (cols * 236.0 + 20.0, (n.div_ceil(4) as f32 * 176.0 + 20.0 + keys).min(max))
        }
        What::Widget(i) => match i {
            Island::Activity => super::activity::size(st, ctx),
            Island::Shelf => crate::shelf::size(st, ctx),
            Island::Memory | Island::Cpu => (340.0, PAD * 2.0 + 30.0 + 92.0 + 34.0 + TOP as f32 * 38.0),
            Island::Network => (340.0, PAD * 2.0 + 30.0 + 150.0 + 66.0),
            Island::Disk => (330.0, PAD * 2.0 + 34.0 + st.stats.disks.len().max(1) as f32 * 72.0 + 40.0),
            Island::Ai => (404.0, (PAD * 2.0 + 34.0 + if plans(st).next().is_none() { 210.0 } else { plans_height(st) - 10.0 }).min(max).min(620.0)),
            Island::Github => (400.0, 260.0),
            Island::ScreenTime => (350.0, PAD * 2.0 + 40.0 + 60.0 + 118.0 + 8.0 + 6.0 * 38.0),
            Island::Wallpaper => (440.0, 460.0f32.min(max)),
            Island::Apps => {
                let n = st.tasks_on(ctx.monitor).len().saturating_sub(ctx.apps).max(1);
                (n.min(5) as f32 * 84.0 + 24.0, (n.div_ceil(5) as f32 * 86.0 + 24.0).min(max))
            }
            _ => (300.0, 200.0),
        },
        _ => (300.0, 200.0),
    }
}

fn title(ui: &mut Ui, a: &mut Rect, s: &str, right: &str) {
    let mut h = a.cut_top(24.0);
    a.cut_top(6.0);
    let w = ui.p.measure(right, 12.5, 400) + 4.0;
    ui.cell("right", h.cut_right(w), |ui| ui.right(right, ui.p.area(), 12.5, 400, ui.c.dim));
    ui.line("title", s, h, 15.0, 600, ui.c.text);
}
/// The numbers of the last minutes, the newest on the right.
fn curve(ui: &Ui, r: Rect, list: impl Iterator<Item = f32>, col: smooth_core::color::Color, fill: bool) {
    let mut h: Vec<f32> = list.collect();
    while h.len() < 60 {
        h.insert(0, 0.0);
    }
    ui.p.chart(r, &h, 2.0, col, fill);
}
/// How much of something is taken.
fn meter(ui: &mut Ui, b: Rect, v: f32, col: smooth_core::color::Color, track: smooth_core::color::Color) {
    let q = b.h / 2.0;
    ui.plate(b, q, track);
    ui.plate(rect(b.x, b.y, (b.w * v.min(1.0)).max(b.h), b.h), q, col.alpha(if v > 0.0 { col.a } else { 0.0 }));
}

pub fn draw(ui: &mut Ui, w: &What) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let i = match w {
        What::Weather => return weather(ui, a),
        What::Windows(id) => return app_windows(ui, id),
        What::Carried(h) => {
            if let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) {
                preview(ui, w, ui.p.area(), false, None);
            }
            return;
        }
        What::Widget(i) => *i,
        _ => return,
    };
    match i {
        Island::Activity => super::activity::draw(ui),
        Island::Shelf => crate::shelf::draw(ui),
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            title(ui, &mut a, tr("Memory"), &format!("{} / {}", bytes(s.mem_used), bytes(s.mem_total)));
            big(ui, &mut a, v, tr("in use"));
            top(ui, a, true);
        }
        Island::Cpu => {
            title(ui, &mut a, tr("Processor"), "");
            ui.cell("load", a.cut_top(80.0), |ui| {
                ui.card(ui.p.area());
                let mut r = ui.p.area().inset(14.0, 12.0);
                ui.line("percent", &percent(st.stats.cpu), r.cut_left(86.0), 26.0, 600, c.text);
                ui.cell("curve", r, |ui| curve(ui, ui.p.area(), st.cpu.iter().copied(), load_color(&c, st.stats.cpu), true));
            });
            a.cut_top(12.0);
            top(ui, a, false);
        }
        Island::Network => {
            title(ui, &mut a, tr("Network"), if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name });
            let peak = st.traffic.iter().flat_map(|t| [t.0, t.1]).fold(64.0 * 1024.0, f32::max);
            ui.cell("traffic", a.cut_top(138.0), |ui| {
                let r = ui.p.area();
                ui.card(r);
                ui.cell("curve", r, |ui| {
                    let r = ui.p.area().inset(12.0, 16.0);
                    curve(ui, r, st.traffic.iter().map(|t| t.0 / peak), c.accent, true);
                    curve(ui, r, st.traffic.iter().map(|t| t.1 / peak), c.good, false);
                });
                ui.cell("peak", rect(r.x, r.y + 5.0, r.w - 10.0, 14.0), |ui| ui.right(&speed(peak as f64), ui.p.area(), 11.0, 400, c.dim));
            });
            a.cut_top(12.0);
            for (r, (l, v, col)) in a.columns(2, 10.0).into_iter().zip([(tr("Download"), st.stats.down, c.accent), (tr("Upload"), st.stats.up, c.good)]) {
                ui.cell(("way", l), r, |ui| {
                    let r = ui.p.area();
                    ui.card(r);
                    ui.plate(rect(13.0, 17.0, 8.0, 8.0), 4.0, col);
                    ui.text(l, rect(28.0, 11.0, r.w - 34.0, 18.0), 12.0, 400, c.dim);
                    ui.line("speed", &speed(v), rect(14.0, 31.0, r.w - 20.0, 22.0), 15.0, 600, c.text);
                });
            }
        }
        Island::Disk => {
            title(ui, &mut a, tr("Disks"), "");
            a.cut_top(4.0);
            for d in &st.stats.disks {
                let r = a.cut_top(72.0).inset(0.0, 4.0);
                let name = if d.label.is_empty() { format!("{} {}:", tr("Disk"), d.letter) } else { format!("{} ({}:)", d.label, d.letter) };
                ui.cell(("disk", d.letter), r, |ui| {
                    ui.card(ui.p.area());
                    let mut q = ui.p.area().inset(14.0, 11.0);
                    let mut t = q.cut_top(20.0);
                    let how = format!("{} · {}", tr("{} active").replace("{}", &percent(d.busy)), tr("{} free").replace("{}", &bytes(d.free)));
                    ui.cell("how", t.cut_right(180.0), |ui| ui.right(&how, ui.p.area(), 12.0, 400, c.dim));
                    ui.text(&name, t, 13.0, 600, c.text);
                    let v = 1.0 - d.free as f32 / d.total.max(1) as f32;
                    meter(ui, rect(q.x, q.bottom() - 10.0, q.w, 7.0), v, load_color(&c, v), c.track);
                });
                ui.spot(r, &name, 16.0, Act::Url(format!("{}:\\", d.letter)));
            }
            a.cut_top(6.0);
            ui.button(a.cut_top(34.0), None, tr("Free up space"), Kind::Normal, Act::Url("ms-settings:storagesense".into()));
        }
        Island::Ai => limits(ui, a),
        Island::Github => github(ui, a),
        Island::ScreenTime => screen(ui, a),
        Island::Wallpaper => {
            title(ui, &mut a, tr("Wallpaper"), "");
            a.cut_top(4.0);
            let foot = a.cut_bottom(34.0);
            a.cut_bottom(10.0);
            ui.button(foot, None, tr("Personalisation"), Kind::Normal, Act::Url("ms-settings:personalization-background".into()));
            ui.out.body = Some((a, st.wallpapers.len().div_ceil(3) as f32 * 88.0));
        }
        Island::Apps => {
            let tasks = st.tasks_on(ui.ctx.monitor);
            let rest = &tasks[ui.ctx.apps.min(tasks.len())..];
            for (n, t) in rest.iter().enumerate() {
                let r = rect(12.0 + (n % 5) as f32 * 84.0, 12.0 + (n / 5) as f32 * 86.0, 84.0, 86.0).inset(2.0, 2.0);
                ui.cell(("app", &t.id), r, |ui| {
                    let (r, name) = (ui.p.area(), st.app_name(&t.id));
                    ui.spot(r, &name, 14.0, Act::App(t.id.clone())).alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
                    ui.picture(&IconRef::App(t.id.clone()), rect(r.cx() - 18.0, 12.0, 36.0, 36.0));
                    ui.center(&name, rect(4.0, r.h - 26.0, r.w - 8.0, 18.0), 11.5, 400, c.text);
                    let col = if st.alert(t) { c.warn } else { c.accent };
                    ui.plate(rect(r.cx() - 3.0, 51.0, 6.0, 3.0), 1.5, col.alpha(if t.windows.is_empty() { 0.0 } else { 1.0 }));
                });
            }
        }
        _ => {}
    }
}

fn big(ui: &mut Ui, a: &mut Rect, v: f32, what: &str) {
    let c = ui.c;
    ui.cell("big", a.cut_top(80.0), |ui| {
        ui.card(ui.p.area());
        let mut q = ui.p.area().inset(16.0, 0.0);
        ui.cell("ring", q.cut_left(56.0), |ui| {
            let r = ui.p.area();
            ui.p.ring(r.cx(), r.cy(), 24.0, 6.0, v, load_color(&c, v), c.track)
        });
        q.cut_left(16.0);
        ui.line("percent", &percent(v), rect(q.x, q.cy() - 25.0, q.w, 32.0), 26.0, 600, c.text);
        ui.text(what, rect(q.x, q.cy() + 7.0, q.w, 18.0), 12.5, 400, c.dim);
    });
    a.cut_top(12.0);
}

/// Small loads with a digit after the point, or everything would be 0%.
fn share(v: f32) -> String {
    let p = v * 100.0;
    let s = if p < 9.95 { format!("{p:.1}") } else { format!("{p:.0}") };
    smooth_core::i18n::percent(if smooth_core::i18n::decimal_comma() { s.replace('.', ",") } else { s })
}
fn top(ui: &mut Ui, mut a: Rect, memory: bool) {
    let (st, c) = (ui.st, ui.c);
    ui.line("most", if memory { tr("Takes the most memory") } else { tr("Works the hardest") }, a.cut_top(28.0), 12.5, 600, c.dim);
    a.cut_top(6.0);
    for p in st.top.iter().take(TOP) {
        entry(ui, a.cut_top(38.0), &p.exe, &if memory { bytes(p.memory) } else { share(p.cpu) });
    }
}

/// An app and a number. When it gets ahead of another one they change places.
fn entry(ui: &mut Ui, r: Rect, id: &str, number: &str) {
    let c = ui.c;
    ui.cell(("entry", id), r, |ui| {
        let mut r = ui.p.area();
        ui.picture(&IconRef::App(id.into()), r.cut_left(26.0).center(24.0, 24.0));
        r.cut_left(10.0);
        ui.cell("number", r.cut_right(74.0), |ui| ui.right(number, ui.p.area(), 12.5, 600, c.text));
        ui.text(&ui.st.app_name(id), r, 13.0, 400, c.text);
    });
}

fn weather(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(w) = &st.weather else { return };
    let town = st.cfg.weather.town.as_ref().map_or("", |t| t.name.as_str());
    let sky = |ui: &Ui, s: &str, size: f32| ui.p.text(s, ui.p.area(), Ui::style(size, 400, c.text, smooth_compose::Align::Center));
    let mut h = a.cut_top(64.0);
    ui.cell("sky", h.cut_left(60.0), |ui| sky(ui, sky_glyph(w.sky, w.day), 42.0));
    h.cut_left(8.0);
    ui.line("degrees", &degrees(st, w.temp), h.cut_left(84.0), 38.0, 600, c.text);
    ui.cell("town", rect(h.x, h.y + 10.0, h.w, 22.0), |ui| ui.right(town, ui.p.area(), 15.0, 600, c.text));
    ui.cell("name", rect(h.x, h.y + 32.0, h.w, 18.0), |ui| ui.right(sky_name(w.sky), ui.p.area(), 12.5, 400, c.dim));
    a.cut_top(8.0);
    let row = a.cut_top(24.0).columns(3, 4.0);
    for (r, (l, v)) in
        row.into_iter().zip([(tr("Feels like"), degrees(st, w.feels)), (tr("Wind"), format!("{:.0} {}", w.wind, tr("km/h"))), (tr("Humidity"), smooth_core::i18n::percent(w.humidity.round()))])
    {
        ui.cell(("fact", l), r, |ui| {
            let r = ui.p.area();
            let lw = ui.p.measure(l, 12.0, 400) + 5.0;
            ui.text(l, r, 12.0, 400, c.dim);
            ui.text(&v, rect(lw, 0.0, r.w - lw, r.h), 12.0, 600, c.text);
        });
    }
    a.cut_top(10.0);
    ui.cell("hours", a.cut_top(92.0), |ui| {
        ui.card(ui.p.area());
        for (n, (r, (h, t, s, rain))) in ui.p.area().inset(8.0, 8.0).columns(7, 0.0).into_iter().zip(w.hours.iter().step_by(2)).enumerate() {
            ui.cell(("hour", n), r, |ui| {
                let r = ui.p.area();
                ui.center(&st.clock(*h as i64 * 60), rect(0.0, 0.0, r.w, 16.0), 11.0, 400, c.dim);
                ui.p.text(sky_glyph(*s, (6..21).contains(h)), rect(0.0, 18.0, r.w, 24.0), Ui::style(17.0, 400, c.text, smooth_compose::Align::Center));
                ui.center(&degrees(st, *t), rect(0.0, 43.0, r.w, 18.0), 13.0, 600, c.text);
                ui.center(&if *rain >= 10.0 { smooth_core::i18n::percent(rain.round()) } else { String::new() }, rect(0.0, 61.0, r.w, 14.0), 11.0, 400, c.accent);
            });
        }
    });
    a.cut_top(10.0);
    let (lo, hi) = w.days.iter().take(5).fold((f32::MAX, f32::MIN), |m, d| (m.0.min(d.1), m.1.max(d.2)));
    for (n, (d, l, h, s)) in w.days.iter().take(5).enumerate() {
        ui.cell(("day", d.days()), a.cut_top(27.0), |ui| {
            let mut r = ui.p.area();
            let name = if n == 0 { tr("Today").to_string() } else { capital(weekday(d.weekday())) };
            ui.text(&name, r.cut_left(108.0), 13.0, 400, c.text);
            ui.p.text(sky_glyph(*s, true), r.cut_left(34.0), Ui::style(15.0, 400, c.text, smooth_compose::Align::Center));
            ui.right(&degrees(st, *l), r.cut_left(38.0), 12.5, 400, c.dim);
            ui.right(&degrees(st, *h), r.cut_right(36.0), 12.5, 600, c.text);
            let b = rect(r.x + 10.0, r.cy() - 2.5, r.w - 14.0, 5.0);
            let k = (hi - lo).max(1.0);
            ui.plate(b, 2.5, c.track);
            ui.p.fill_gradient(rect(b.x + b.w * (l - lo) / k, b.y, (b.w * (h - l) / k).max(5.0), 5.0), 2.5, &[(0.0, c.accent), (1.0, c.warn)], true);
        });
    }
}
fn sky_name(s: smooth_core::feeds::Sky) -> &'static str {
    use smooth_core::feeds::Sky::*;
    match s {
        Clear => tr("Clear"),
        Partly => tr("Partly cloudy"),
        Cloudy => tr("Cloudy"),
        Fog => tr("Fog"),
        Rain => tr("Rain"),
        Snow => tr("Snow"),
        Storm => tr("Storm"),
    }
}

/// What a limit is on, in words.
pub fn window_name(w: &Window) -> String {
    match w.length / DAY {
        _ if !w.label.is_empty() => &w.label,
        _ if w.length == 0 => tr("Limit"),
        0 | 1 => tr("Session"),
        2..=10 => tr("Week"),
        _ => tr("Month"),
    }
    .to_string()
}
/// The accounts of the panel.
fn plans(st: &State) -> impl Iterator<Item = &Plan> {
    st.accounts.iter().zip(seats(&st.cfg.ai, &st.accounts)).filter(|x| x.1 != Seat::Hidden).map(|x| x.0)
}
const HEAD: f32 = 30.0;
const LIMIT: f32 = 44.0;
const LINE: f32 = 20.0;
/// The worst that is about to happen to an account.
fn trouble(p: &Plan, now: i64) -> Option<String> {
    let soon = p.windows.iter().filter(|w| w.used < 99.5).filter_map(|w| Some((w.runs_out(now)?, w)));
    soon.min_by_key(|s| s.0).map(|(s, w)| format!("{}: {}", window_name(w), tr("at this pace runs out in {}").replace("{}", &span(s))))
}
fn plan_height(p: &Plan, now: i64) -> f32 {
    let lines = trouble(p, now).is_some() as u8 + (p.spare > 0) as u8;
    26.0 + HEAD + p.windows.len() as f32 * LIMIT + lines as f32 * LINE + 10.0
}
fn plans_height(st: &State) -> f32 {
    plans(st).map(|p| plan_height(p, utc(st))).sum()
}

fn limits(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let gear = rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0);
    if st.cfg.ai.antigravity_quota {
        let b = rect(gear.x - 36.0, gear.y, 30.0, 30.0);
        let zh = smooth_core::i18n::language_code().starts_with("zh");
        let spot = ui.icon_button(b, g::REFRESH, tr("Refresh"), Act::RefreshAgy);
        spot.tip = Some(format!("Antigravity · {}", st.agy.label(zh)));
    }
    let what = if st.cfg.ai.count == Count::Left { tr("what is left") } else { tr("what is used") };
    let w = ui.p.measure(tr("AI limits"), 15.0, 600) + 9.0;
    ui.line("what", what, rect(a.x + w, a.y + 1.0, a.w - w - if st.cfg.ai.antigravity_quota { 66.0 } else { 30.0 }, 24.0), 12.5, 400, ui.c.dim);
    title(ui, &mut a, tr("AI limits"), "");
    ui.icon_button(gear, g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Ai)));
    a.cut_top(4.0);
    if plans(st).next().is_none() {
        let foot = a.cut_bottom(36.0);
        let tip = if st.cfg.ai.antigravity_quota { st.agy.label(smooth_core::i18n::language_code().starts_with("zh")) } else { tr("Choose where they should come from") };
        ui.nothing(a, g::BOLT, tr("No numbers yet"), tip);
        ui.button(foot, None, tr("Choose sources"), Kind::Normal, Act::Open(What::Settings(Page::Ai)));
        return;
    }
    ui.out.body = Some((a, plans_height(st)));
}
fn plan(ui: &mut Ui, p: &Plan) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    ui.card(ui.p.area());
    let mut q = ui.p.area().inset(15.0, 13.0);
    let mut h = q.cut_top(HEAD).inset(0.0, 1.0);
    h.h = 22.0;
    // The program of that service lends its icon, if it is here.
    let app = st.apps.iter().find(|a| a.name.eq_ignore_ascii_case(&p.maker)).or_else(|| st.apps.iter().find(|a| a.name.starts_with(&p.maker)));
    let icon = h.cut_left(22.0);
    match app {
        Some(a) => ui.picture(&IconRef::App(a.id.clone()), icon),
        None => letter(ui.p, &c, &p.maker, icon),
    }
    h.cut_left(9.0);
    let agy = p.id == smooth_core::usage::AGY_ID;
    let zh = smooth_core::i18n::language_code().starts_with("zh");
    let old = if agy {
        match (zh, (now - p.seen).max(0)) {
            (true, ..60) => "刚刚更新".into(),
            (true, s) => format!("{} 分钟前", s / 60),
            (false, s) => format!("{}m ago", s / 60),
        }
    } else if now - p.seen > 1800 {
        tr("Last seen {} ago").replace("{}", &span(now - p.seen))
    } else {
        String::new()
    };
    let w = ui.p.measure(&old, 11.5, 400) + 4.0;
    ui.cell("seen", h.cut_right(w), |ui| ui.right(&old, ui.p.area(), 11.5, 400, c.dim));
    let w = ui.p.measure(&p.name, 14.0, 600).min(h.w) + 7.0;
    ui.text(&p.name, h.cut_left(w), 14.0, 600, c.text);
    if p.name != p.maker && !agy {
        ui.text(&p.maker, h, 12.0, 400, c.dim);
    }
    for (n, w) in p.windows.iter().enumerate() {
        ui.cell(("limit", n), q.cut_top(LIMIT), |ui| {
            let mut l = ui.p.area();
            let mut t = l.cut_top(20.0);
            if agy && w.resets_at > 0 && w.resets_at <= now {
                ui.right(tr("Refresh"), t, 12.0, 400, c.dim);
                return ui.text(&window_name(w), t, 13.0, 400, c.dim);
            }
            let w = w.current(now);
            let v = w.used / 100.0;
            let shown = st.cfg.ai.shown(v);
            ui.cell("share", t.cut_right(42.0), |ui| ui.right(&percent(shown), ui.p.area(), 13.0, 600, if v > 0.8 { load_color(&c, v) } else { c.text }));
            let left = w.resets_at - now;
            let when = match left {
                _ if w.resets_at == 0 => String::new(),
                1.. => tr("resets in {}").replace("{}", &span(left)),
                _ => tr("just reset").into(),
            };
            let long = ui.p.measure(&when, 12.0, 400) + 6.0;
            ui.cell("when", t.cut_right(long), |ui| ui.right(&when, ui.p.area(), 12.0, 400, c.dim));
            ui.text(&window_name(&w), t, 13.0, 400, c.dim);
            let bar = rect(l.x, l.y + 5.0, l.w, 7.0);
            meter(ui, bar, shown, load_color(&c, v), load_track(&c, v));
            // Where an even pace would be by now.
            if let Some(g) = w.gone(now) {
                let x = bar.x + bar.w * st.cfg.ai.shown(g);
                ui.plate(rect(x.clamp(bar.x + 1.0, bar.right() - 3.0), bar.y - 2.0, 2.0, 11.0), 1.0, c.text.alpha(0.55));
            }
        });
    }
    if let Some(t) = trouble(p, now) {
        ui.line("trouble", &t, q.cut_top(LINE), 12.0, 400, c.warn);
    }
    if p.spare > 0 {
        ui.line("spare", &plural(p.spare as u64, "reset left to use", "resets left to use"), q.cut_top(LINE), 12.0, 400, c.dim);
    }
}

fn github(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let user = &st.cfg.feeds.github;
    title(ui, &mut a, "GitHub", user);
    if user.is_empty() || st.github.is_empty() {
        ui.nothing(rect(a.x, a.y, a.w, a.h - 46.0), g::CODE, if user.is_empty() { tr("Whose contributions?") } else { tr("Nothing to show yet") }, tr("Enter a user name in settings"));
        ui.button(a.cut_bottom(36.0), None, tr("Open settings"), Kind::Normal, Act::Open(What::Settings(Page::Feeds)));
        return;
    }
    let today = st.today();
    let sum = |n: i64| st.github.iter().filter(|d| d.0 > today.add(-n) && d.0 <= today).map(|d| d.2 as u64).sum::<u64>();
    let row = a.cut_top(56.0).columns(3, 8.0);
    for (r, (l, v)) in row.into_iter().zip([(tr("Today"), sum(1)), (tr("Week"), sum(7)), (tr("Streak"), streak(st, today))]) {
        ui.cell(("sum", l), r, |ui| {
            let r = ui.p.area();
            ui.card(r);
            ui.line("count", &v.to_string(), rect(13.0, 7.0, r.w - 20.0, 24.0), 18.0, 600, c.text);
            ui.text(l, rect(13.0, 31.0, r.w - 20.0, 16.0), 11.5, 400, c.dim);
        });
    }
    a.cut_top(12.0);
    let weeks = 24;
    let first = today.week_start(st.cfg.general.week_starts_monday).add(-(weeks - 1) * 7);
    let step = (a.w + 3.0) / weeks as f32;
    let area = rect(a.x, a.y, a.w, 7.0 * step);
    ui.cell("days", area, |ui| {
        for d in &st.github {
            let n = d.0.days() - first.days();
            if n >= 0 && d.0 <= today {
                ui.p.fill(rect((n / 7) as f32 * step, (n % 7) as f32 * step, step - 3.0, step - 3.0), 3.4, level_color(&c, d.1));
            }
        }
    });
    ui.spot(area, tr("Open profile"), 6.0, Act::Url(format!("https://github.com/{user}"))).glow = None;
}
fn streak(st: &State, today: Date) -> u64 {
    let n = |d: Date| st.github.iter().find(|x| x.0 == d).map_or(0, |x| x.2);
    // Today does not break the streak until it is over.
    let start = if n(today) > 0 { 0 } else { 1 };
    (start..400i64).take_while(|i| n(today.add(-i)) > 0).count() as u64
}

fn screen(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let today = st.today();
    let day = today.add(st.screen_day);
    let mut h = a.cut_top(34.0);
    a.cut_top(6.0);
    if st.screen_day < 0 {
        ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Next day"), Act::ScreenDay(st.screen_day + 1));
    } else {
        h.cut_right(30.0);
    }
    ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Previous day"), Act::ScreenDay(st.screen_day - 1));
    let name = match st.screen_day {
        0 => tr("Today").to_string(),
        -1 => tr("Yesterday").to_string(),
        _ => smooth_core::i18n::long_date(day),
    };
    ui.line("title", tr("Screen time"), h, 15.0, 600, c.text);
    let mut t = a.cut_top(60.0);
    ui.line("total", &span(st.screen.total(day)), rect(t.x, t.y, t.w, 34.0), 28.0, 600, c.text);
    ui.line("day", &name, rect(t.x, t.y + 35.0, t.w, 18.0), 12.5, 400, c.dim);
    t = a.cut_top(118.0);
    a.cut_top(8.0);
    let first = day.week_start(st.cfg.general.week_starts_monday);
    let week: Vec<_> = (0..7).map(|i| first.add(i)).collect();
    let max = week.iter().map(|d| st.screen.total(*d)).max().unwrap_or(0).max(3600) as f32;
    for (n, (d, r)) in week.into_iter().zip(t.columns(7, 8.0)).enumerate() {
        let v = st.screen.total(d) as f32 / max;
        // The columns of another week grow out of these.
        ui.cell(("column", n), r.inset(-4.0, 0.0), |ui| {
            let r = ui.p.area();
            let bar = rect(8.0, 0.0, r.w - 16.0, r.h - 24.0);
            ui.plate(bar, 8.0, c.card);
            let high = (bar.h * v).max(8.0);
            let col = c.accent.alpha(if v <= 0.0 {
                0.0
            } else if d == day {
                1.0
            } else {
                0.38
            });
            ui.plate(rect(bar.x, bar.bottom() - high, bar.w, high), 8.0, col);
            ui.center(weekday_short(d.weekday()).trim_end_matches('.'), rect(0.0, r.h - 19.0, r.w, 16.0), 11.5, 400, if d == day { c.text } else { c.dim });
        });
        if d <= today {
            ui.spot(r, &format!("{}: {}", weekday(d.weekday()), span(st.screen.total(d))), 9.0, Act::ScreenDay(d.days() - today.days())).role = Role::Radio(d == day);
        }
    }
    let top = st.screen.top(day, 6);
    if top.is_empty() {
        ui.line("none", tr("Nothing recorded that day"), a.cut_top(38.0), 13.0, 400, c.dim);
    }
    for (id, s) in top {
        entry(ui, a.cut_top(38.0), &id, &span(s));
    }
}

/// A preview represents the whole app. Never guess between two sessions or use the current player as a fallback.
fn preview_player<'a>(st: &'a State, id: &str) -> Option<&'a Player> {
    if !st.cfg.home.media || st.players.is_empty() {
        return None;
    }
    let windows = st.wins.iter().filter_map(|w| Some((st.owner.get(&w.hwnd)?.as_str(), w.aumid.as_str(), w.exe.as_str())));
    let mut matches = st.players.iter().filter(|p| smooth_core::tasks::media_owner(&p.app, windows.clone()) == Some(id));
    let p = matches.next()?;
    (matches.next().is_none() && (p.can_prev || p.can_play_pause || p.can_next)).then_some(p)
}

/// All windows of one app, as live pictures.
fn app_windows(ui: &mut Ui, id: &str) {
    let (st, c) = (ui.st, ui.c);
    let list = st.windows_on(id, ui.ctx.monitor);
    let mut area = ui.p.area();
    let player = preview_player(st, id);
    if let Some(p) = player {
        let keys = area.cut_bottom(TRANSPORT).offset(0.0, -10.0);
        let cmd = |b| Cmd::Preview(p.key, b);
        let toggle = if p.playing { Button::Pause } else { Button::Play };
        super::home::transport_keys(ui, keys, p.playing, p.can_prev.then(|| cmd(Button::Previous)), p.can_play_pause.then(|| cmd(toggle)), p.can_next.then(|| cmd(Button::Next)));
    }
    let rows = list.len().div_ceil(4).max(1);
    let step = ((area.h - 20.0) / rows as f32).min(176.0);
    for (n, w) in list.iter().enumerate() {
        let r = rect(13.0 + (n % 4) as f32 * 236.0, 13.0 + (n / 4) as f32 * step, PREVIEW.0, step - 6.0);
        let on = w.hwnd == st.active;
        ui.spot(r, &w.title, 15.0, Act::Window(w.hwnd)).role = Role::Radio(on);
        ui.cell(("window", w.hwnd), r, |ui| {
            let r = ui.p.area();
            ui.plate(r, 15.0, if on { c.wash } else { c.wash.alpha(0.0) });
            preview(ui, w, r, true, player);
        });
    }
}
/// The name of a window and what it looks like now. `closes`: with a button for that.
fn preview(ui: &mut Ui, w: &Win, r: Rect, closes: bool, player: Option<&Player>) {
    let mut h = rect(r.x + 10.0, r.y + 4.0, r.w - 14.0, 28.0);
    let x = h.cut_right(26.0);
    if closes {
        ui.icon_button(x.center(24.0, 24.0), g::CLOSE, &format!("{} {}", tr("Close"), w.title), Act::CloseWindow(w.hwnd));
    }
    ui.line("title", &w.title, h, 12.0, 400, ui.c.text);
    let shot = rect(r.x + 8.0, r.y + 34.0, r.w - 16.0, r.h - 42.0);
    if shot.h <= 0.0 {
        return;
    }
    ui.plate(shot, 9.0, ui.c.card);
    if !w.minimized {
        ui.out.thumbs.push((w.hwnd, shot));
    } else if let Some(id) = ui.st.owner.get(&w.hwnd) {
        if let (Some(p), Some(t), Some(cover)) = (player, &ui.st.track, &ui.st.cover) {
            if shot.h > 24.0 && p.app.eq_ignore_ascii_case(&t.app) {
                let side = (shot.h - 16.0).min(104.0);
                let tint = music_color(ui.st);
                ui.p.fill_gradient(shot, 9.0, &[(0.0, tint.alpha(0.26)), (1.0, tint.alpha(0.08))], true);
                ui.p.image(&cover.1, shot.center(side, side), 10.0, 1.0);
                return;
            }
        }
        ui.picture(&IconRef::App(id.clone()), shot.center(40.0, 40.0));
    }
}

pub fn body(ui: &mut Ui, w: &What) {
    let st = ui.st;
    let mut a = ui.p.area();
    if *w == super::activity::PANEL {
        return super::activity::body(ui);
    }
    if *w == What::Widget(Island::Shelf) {
        return crate::shelf::body(ui);
    }
    if *w == What::Widget(Island::Ai) {
        let all: Vec<_> = plans(st).cloned().collect();
        for p in &all {
            let r = a.cut_top(plan_height(p, utc(st)));
            ui.cell(("plan", &p.id), rect(r.x, r.y, r.w, r.h - 10.0), |ui| plan(ui, p));
        }
        return;
    }
    if *w != What::Widget(Island::Wallpaper) {
        return;
    }
    for row in st.wallpapers.chunks(3) {
        for (p, r) in row.iter().zip(a.cut_top(88.0).columns(3, 8.0)) {
            let r = rect(r.x, r.y, r.w, r.h - 8.0);
            ui.cell(("wall", p), r, |ui| {
                let r = ui.p.area();
                match st.icon(&format!("wall:{p}")) {
                    Some(b) => ui.p.image(&b, r, 12.0, 1.0),
                    None => ui.p.fill(r, 12.0, ui.c.card),
                }
            });
            let name = smooth_platform::util::file_stem(p);
            ui.spot(r, &name, 12.0, Act::Wallpaper(p.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> State {
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.owner.insert(1, "Player".into());
        st.wins.push(Win { hwnd: 1, title: "Other.exe".into(), aumid: "Player.Id".into(), exe: r"C:\Apps\Player.exe".into(), pid: 1, minimized: false, monitor: 1 });
        for (key, app) in [(1, "Other.exe"), (2, "player.EXE")] {
            st.players.push(Player { key, app: app.into(), playing: key == 1, can_play_pause: true, can_prev: false, can_next: false });
        }
        st
    }

    #[test]
    fn shared_executable_does_not_target_another_profile() {
        let mut st = example();
        st.owner.insert(2, "Work".into());
        st.wins.push(Win { hwnd: 2, aumid: "Work.Id".into(), ..st.wins[0].clone() });
        assert!(preview_player(&st, "Player").is_none());
        assert!(preview_player(&st, "Work").is_none());
        st.players[1].app = "Work.Id".into();
        assert!(preview_player(&st, "Player").is_none());
        assert_eq!(preview_player(&st, "Work").unwrap().key, 2);
    }

    #[test]
    fn preview_targets_the_owner_even_when_paused() {
        let mut st = example();
        assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        assert!(preview_player(&st, "Unrelated").is_none());
        for name in ["PLAYER.ID", "player", r"C:\Apps\Player.exe"] {
            st.players[1].app = name.into();
            assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        }
        st.players.pop();
        assert!(preview_player(&st, "Player").is_none());
    }

    #[test]
    fn preview_has_no_controls_for_ambiguous_disabled_or_read_only_sessions() {
        let mut st = example();
        st.players[0].app = "Player.exe".into();
        assert!(preview_player(&st, "Player").is_none());
        st.players.pop();
        st.cfg.home.media = false;
        assert!(preview_player(&st, "Player").is_none());
        st.cfg.home.media = true;
        st.players[0].can_play_pause = false;
        assert!(preview_player(&st, "Player").is_none());
        st.players[0].can_next = true;
        assert!(preview_player(&st, "Player").is_some());
    }

    #[test]
    fn preview_reserves_one_row_per_app_and_respects_screen_height() {
        let mut st = example();
        let mut ctx = Ctx { w: 1366.0, h: 768.0, monitor: 1, apps: 1 };
        let what = What::Windows("Player".into());
        let height = size(&st, ctx, &what).1;
        st.cfg.home.media = false;
        assert_eq!(height, size(&st, ctx, &what).1 + TRANSPORT);
        st.cfg.home.media = true;
        ctx.h = 300.0;
        assert_eq!(size(&st, ctx, &what).1, 210.0);
    }
}
