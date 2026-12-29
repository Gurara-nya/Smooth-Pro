//! Project and conversation summary. Stable group order, adaptive lamp strip,
//! and a single, scrollable, spring-driven island for every source.
use crate::state::{Act, Page, State, What};
use crate::ui::{g, Ctx, Ui};
use smooth_compose::cells::LAMP;
use smooth_compose::tuck::Ink;
use smooth_compose::Seal;
use smooth_core::activity::{self, Client, Conversation, Finish, Phase, Tracker};
use smooth_core::color::{rgb, Color};
use smooth_core::config::Island;
use smooth_core::i18n::{language_code, tr};
use smooth_core::{rect, Rect};
pub const PANEL: What = What::Widget(Island::Activity);
pub const WIDTH: f32 = 256.0;
const MESSAGE: f32 = 64.0;
const TILE: f32 = 12.0;
const HALF_GAP: f32 = crate::layout::GAP * 0.5;
// The top row shares one height and one rhythm. Only a real alert needs
// two lines. The full panel is always available through an explicit open.
const TOP_LIMIT: usize = 16;
const EDGE: f32 = 8.;
const SIGN: f32 = 22.;
/// On a card with two lines.
const BADGE: f32 = 30.;
pub fn launch_client(st: &State) -> Option<Client> {
    if !st.cfg.bar.dual() || !st.cfg.ai.task_flight || form(st) != Form::Event {
        return None;
    }
    let n = st.activity.notice?;
    (!n.child && n.starts > 0 && n.phase == Phase::Running).then_some(n.client)
}
pub const ALERT_H: f32 = 60.;
pub const TOP_H: f32 = 32.;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Hidden,
    Lights,
    Event,
    Message,
}
pub fn form(st: &State) -> Form {
    if st.work.current().is_some() {
        return Form::Message;
    }
    if event(st) {
        return Form::Event;
    }
    if st.activity.live() > 0 {
        Form::Lights
    } else {
        Form::Hidden
    }
}
/// Something has begun or waits for an answer, and the island tells of it.
fn event(st: &State) -> bool {
    let quiet = st.cfg.alerts.do_not_disturb || st.timer.as_ref().is_some_and(|t| t.focus && t.paused.is_none());
    !quiet && st.activity.notice_row().is_some_and(|(n, r)| r.phase().live() && (n.phase.waiting() && r.phase().waiting() || n.starts > 0 && !n.phase.terminal()))
}
/// Would a card about what is over be in the way?
pub fn urgent(st: &State) -> bool {
    st.cfg.bar.dual() && event(st) && st.activity.notice.is_some_and(|n| n.pressing())
}
/// Which card about a task that has gone well is shown, and whose it is.
pub fn done(st: &State) -> Option<(u64, Client)> {
    let m = st.work.current().filter(|_| st.cfg.bar.dual())?;
    m.done.filter(|d| d.good).map(|_| (m.key, m.client))
}
/// What there is to say about a task that is over: what has happened, and to what.
pub fn over(f: &Finish) -> (String, String) {
    let title = if f.good { lang("任务完成", "Finished") } else { lang("任务失败", "Failed") };
    let what: Vec<&str> = [f.folder.as_str(), f.title.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    let what = if !what.is_empty() {
        what.join(" · ")
    } else if f.good {
        lang("可以查看结果了", "The result is ready").into()
    } else {
        lang("打开应用查看原因", "Open the app to see why").into()
    };
    (title.into(), what)
}
/// Can the card of a new task land? Only what tells of the task has a place for it.
pub fn takes_card(st: &State) -> bool {
    form(st) == Form::Event
}
/// Where the island shows what a task is doing, and where its card goes.
pub fn sign_place(island: Rect) -> Rect {
    rect(island.x + EDGE, island.y, SIGN, island.h).center(SIGN, SIGN)
}
/// Where a card with two lines has its bell, or the seal of what is over.
pub fn badge_place(island: Rect) -> Rect {
    rect(island.x + EDGE, island.y, BADGE + 2., island.h).center(BADGE, BADGE)
}
pub fn has_chip(st: &State) -> bool {
    form(st) != Form::Hidden
}
pub fn chip_height(st: &State) -> f32 {
    if st.cfg.bar.dual() {
        if st.work.current().is_some() {
            ALERT_H
        } else {
            TOP_H
        }
    } else {
        super::bar::H + if st.work.current().is_some() { MESSAGE } else { 0. }
    }
}
fn lights_width(count: usize) -> f32 {
    TOP_H + count.clamp(1, TOP_LIMIT).saturating_sub(1) as f32 * PITCH
}
pub fn width(st: &State) -> f32 {
    if !st.cfg.bar.dual() {
        return if st.work.current().is_some() { 390. } else { WIDTH };
    }
    match form(st) {
        Form::Hidden => 0.,
        Form::Lights if st.cfg.ai.activity_lights => lights_width(st.activity.live()),
        Form::Lights => TOP_H + 8.,
        Form::Event => 274.,
        Form::Message => 376.,
    }
}
pub(crate) fn tint(client: Client, dark: bool) -> Color {
    match (client, dark) {
        (Client::Codex, true) => rgb(0x55ebce),
        (Client::Claude, true) => rgb(0xff906b),
        (Client::Antigravity, true) => rgb(0xba9aff),
        (Client::Codex, false) => rgb(0x007668),
        (Client::Claude, false) => rgb(0xc34421),
        (Client::Antigravity, false) => rgb(0x6940c9),
    }
}
/// The light around the card of a new task. It has one colour only, that of its program: as deep as
/// its lamp on a light ground, as bright as on a dark one, and full in between.
pub(crate) fn ink(client: Client, dark: bool) -> Ink {
    let (deep, bright) = (tint(client, false), tint(client, true));
    let full = match client {
        Client::Codex => rgb(0x14cbab),
        Client::Claude => rgb(0xff6f43),
        Client::Antigravity => rgb(0x8a63ff),
    };
    // Two bright places and two deeper ones go around the card. Too deep, they look like dirt on a light ground.
    let low = full.mix(deep, if dark { 0.35 } else { 0.24 });
    let tail = if dark { [bright, full, full, low] } else { [full, full, full.mix(bright, 0.5), bright] };
    Ink { wheel: [full, bright, full, low, full, bright, full, low], tail, dark }
}
/// The seal of a task that is over. It has the colour of its lamp, a little deeper below than above. Only
/// what has gone wrong has the colour of a warning.
fn seal(ui: &Ui, m: &crate::work_notes::Message, good: bool) -> Seal {
    let dark = ui.c.dark;
    let full = ink(m.client, dark).wheel[0];
    let (deep, bright) = (tint(m.client, false), tint(m.client, true));
    let wax = match (good, dark) {
        (true, false) => [full.mix(deep, 0.2), full.mix(deep, 0.8)],
        (true, true) => [bright, bright.mix(full, 0.75)],
        (false, _) => [ui.c.warn, ui.c.warn],
    };
    let lamp = if good { tint(m.client, dark) } else { ui.c.warn };
    Seal { serial: m.key, lamp, wax, mark: if dark { deep.mix(rgb(0x05070d), 0.72) } else { Color::WHITE }, good }
}
const HEAD: f32 = 36.0;
const ROW: f32 = 68.0;
const CHILD: f32 = 31.0;
const CHROME: f32 = 96.0;
const CLIENTS: f32 = 40.0;
/// Stable, per-client shortcuts also provide a colour key for the compact view.
fn client_strip(ui: &mut Ui, area: Rect) {
    let a = &ui.st.activity;
    for (client, place) in Client::ALL.into_iter().zip(area.columns(3, crate::layout::GAP)) {
        let count = a.rows.iter().filter(|r| r.client == client && r.phase().live()).count();
        let waiting = a.rows.iter().filter(|r| r.client == client && r.phase().waiting()).count();
        let label = if client == Client::Claude { "Claude" } else { client.label() };
        let col = tint(client, ui.c.dark);
        let tip = if zh() {
            format!("切换到 {} · {count} 个活动对话 · {waiting} 待处理", client.label())
        } else {
            format!("Switch to {} · {count} active · {waiting} waiting", client.label())
        };
        ui.spot(place, &tip, TILE, Act::WorkJump(client)).tip = Some(tip.clone());
        ui.cell(("app", client), place, |ui| {
            let a = ui.p.area();
            ui.plate(a, TILE, col.alpha(if count > 0 { 0.115 } else { 0.055 }));
            ui.outline(a.inset(0.5, 0.5), TILE - 0.5, 1.0, col.alpha(if count > 0 { 0.26 } else { 0.10 }));
            let mut text = a.inset(10.0, 0.0);
            let bar = text.cut_left(3.0).center(3.0, 12.0);
            ui.plate(bar, 1.5, col);
            text.cut_left(6.0);
            let n = text.cut_right(18.0);
            ui.text(label, text, 12.0, 600, col);
            ui.cell("total", n, |ui| ui.right(&count.to_string(), ui.p.area(), 12.0, 600, if waiting > 0 { ui.c.warn } else { ui.c.text }));
        });
    }
}
fn zh() -> bool {
    language_code().starts_with("zh")
}
fn lang(a: &'static str, b: &'static str) -> &'static str {
    if zh() {
        a
    } else {
        b
    }
}
pub fn title() -> &'static str {
    lang("AI 工作中心", "AI work center")
}
fn status(p: Phase) -> &'static str {
    match p {
        Phase::Running => lang("运行中", "Running"),
        Phase::Approval => lang("等你授权", "Approval"),
        Phase::Input => lang("等你回答", "Needs input"),
        Phase::Background => lang("后台运行", "Background"),
        Phase::Interrupted => lang("已中断", "Interrupted"),
        Phase::Failed => lang("执行失败", "Failed"),
        Phase::Done => lang("已结束", "Ended"),
        Phase::Unknown => lang("状态未知", "Unknown"),
    }
}
fn color(ui: &Ui, p: Phase) -> Color {
    match p {
        Phase::Running | Phase::Background => ui.c.good,
        Phase::Approval | Phase::Input | Phase::Failed => ui.c.warn,
        _ => ui.c.dim,
    }
}
fn project(r: &Conversation) -> &str {
    if r.folder.is_empty() {
        lang("未标明项目", "Unassigned")
    } else {
        &r.folder
    }
}
fn name(r: &Conversation) -> String {
    if !r.title.is_empty() {
        r.title.clone()
    } else {
        format!("{} · {:06X}", lang("对话", "Session"), r.id & 0xffffff)
    }
}
fn elapsed(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}
/// How long something has taken, to be read and not to be counted along.
fn spent(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    match (zh(), h, m) {
        (true, 0, 0) => format!("{s} 秒"),
        (true, 0, _) => format!("{m} 分 {s} 秒"),
        (true, ..) => format!("{h} 小时 {m} 分"),
        (false, 0, 0) => format!("{s}s"),
        (false, 0, _) => format!("{m}m {s}s"),
        (false, ..) => format!("{h}h {m}m"),
    }
}
fn child_label(r: &Conversation) -> String {
    let total = r.children.len();
    let live = r.active_children();
    let waits = r.pending_children();
    if r.main.phase == Phase::Background && total == 0 {
        return lang("后台任务数未知", "Background count unknown").into();
    }
    if total == 0 {
        return lang("未报告子任务", "No reported subtasks").into();
    }
    if waits > 0 {
        return if zh() { format!("子任务 {live}/{total} · {waits} 待处理") } else { format!("Tasks {live}/{total} · {waits} waiting") };
    }
    if zh() {
        format!("子任务 {live}/{total} 进行中")
    } else {
        format!("Tasks {live}/{total} active")
    }
}

const LIGHTS: usize = 5;
const PITCH: f32 = 18.0;

fn visible(a: &Tracker) -> Vec<&Conversation> {
    lamps(a, LIGHTS)
}
fn lamps(a: &Tracker, cap: usize) -> Vec<&Conversation> {
    let mut rows = a.rows.iter().filter(|r| r.phase().live()).collect::<Vec<_>>();
    if rows.len() > cap {
        // Keep the display order stable unless a waiting conversation would
        // be hidden behind the overflow count.
        rows.sort_by_key(|r| !r.phase().waiting());
        rows.truncate(cap);
        rows.sort_by_key(|r| (r.project, r.number));
    }
    rows
}
fn lamp(ui: &mut Ui, pos: Rect, r: &Conversation) {
    let wait = r.phase().waiting();
    let ink = tint(r.client, ui.c.dark);
    let gold = if ui.c.dark { rgb(0xffcd52) } else { rgb(0xb56a00) };
    ui.cell(("light", r.client, r.id), pos.center(18.0, 18.0), |ui| {
        let a = ui.p.area();
        ui.cell("halo", a, |ui| {
            let area = ui.p.area();
            if !ui.st.cfg.alerts.do_not_disturb {
                ui.out.breathe_ms = if wait { 1540 } else { 2400 } + ((r.number % 5) as u16) * 110;
            }
            ui.plate(area, 9.0, ink.alpha(if wait { 0.2 } else { 0.12 }));
            ui.plate(area.center(12.0, 12.0), 6.0, ink.alpha(if wait { 0.38 } else { 0.26 }));
        });
        ui.cell("emitter", a, |ui| {
            let a = ui.p.area();
            ui.plate(a.center(LAMP, LAMP), LAMP / 2., ink);
            ui.outline(a.center(14.0, 14.0), 7.0, 1.5, gold.alpha(if wait { 1.0 } else { 0.0 }));
        });
    });
}
fn label(r: &Conversation) -> String {
    let client = r.client.label();
    if zh() {
        format!("切换到 {client}")
    } else {
        format!("Switch to {client}")
    }
}
fn dots(ui: &mut Ui, r: Rect, list: &[&Conversation], extra: usize) {
    ui.cell("lights", r, |ui| {
        let mut a = ui.p.area();
        ui.plate(a, 13.0, if ui.c.dark { rgb(0x020a1b).alpha(0.36) } else { rgb(0xffffff).alpha(0.48) });
        ui.outline(a.inset(0.5, 0.5), 12.5, 1.0, ui.c.line);
        a.cut_left(5.0);
        for row in list {
            let b = a.cut_left(PITCH);
            lamp(ui, b, row);
            let tip = format!("{} · {} · {}", row.client.label(), name(row), status(row.phase()));
            let spot = ui.spot(b, &format!("{} · {tip}", label(row)), 8.0, Act::WorkJump(row.client));
            spot.detail = tip.clone();
            spot.tip = Some(tip);
            spot.glow = None;
        }
        if extra != 0 {
            a.cut_right(4.0);
            ui.cell("extra", a, |ui| ui.center(&format!("+{extra}"), ui.p.area(), 11.0, 600, ui.c.dim));
        }
    });
}
fn message(ui: &mut Ui, r: Rect, m: &crate::work_notes::Message, history: bool) {
    let ink = tint(m.client, ui.c.dark);
    let client = m.client.label();
    let mut text = r;
    let x = text.cut_right(33.);
    let action = if history { Act::WorkForget(m.key) } else { Act::WorkHide(m.key) };
    let desc = if history { lang("从工作中心移除", "Remove from work center") } else { lang("收起通知", "Hide alert") };
    ui.spot(x, desc, 12., action).tip = Some(desc.into());
    let s = ui.spot(text, &format!("{client} · {}", m.title), TILE, Act::WorkVisit(m.key, m.client));
    s.detail = m.body.clone();
    ui.cell(("alert", m.key), r, |ui| {
        let mut r = ui.p.area();
        ui.plate(r, TILE, ink.alpha(0.085));
        ui.outline(r.inset(0.5, 0.5), TILE - 0.5, 1., ink.alpha(0.22));
        ui.p.icon(g::CLOSE, r.cut_right(33.), 11., ui.c.dim);
        let icon = r.cut_left(41.).center(27., 27.);
        let ink = if m.done.is_some_and(|d| !d.good) { ui.c.warn } else { ink };
        ui.plate(icon, 9., ink.alpha(0.12));
        ui.p.icon(m.done.map_or(g::BELL, |d| if d.good { g::CHECK } else { g::INFO }), icon, 14., ink);
        if let Some(d) = m.done {
            let took = spent(d.seconds);
            ui.right(&took, r.cut_right(ui.p.measure(&took, 11.5, 600) + 1.), 11.5, 600, ink);
            r.cut_right(8.);
        }
        let mut head = r.cut_top(28.);
        let w = (ui.p.measure(client, 12., 600) + 9.).min(head.w);
        ui.text(client, head.cut_left(w), 12., 600, ink);
        let distinct = !m.body.is_empty() && !m.title.eq_ignore_ascii_case(client);
        if distinct {
            ui.text(&m.title, head, 12.5, 600, ui.c.text);
        }
        let body = if m.body.is_empty() { &m.title } else { &m.body };
        ui.text(body, r.cut_top(19.), 12., 400, ui.c.text);
    });
}

/// Top activity lives on the outer glass itself. Each lamp keeps the same
/// identity as conversations join or leave. Padding is a hover target too.
fn top_chip(ui: &mut Ui, mut r: Rect) {
    let st = ui.st;
    let a = &st.activity;
    let shape = form(st);
    if shape == Form::Hidden {
        return;
    }
    let summary = if zh() { format!("AI 工作中心 · {} 个对话 · {} 待处理", a.live(), a.waiting()) } else { format!("AI work center · {} chats · {} waiting", a.live(), a.waiting()) };
    let area = ui.spot(r, &summary, r.h / 2., Act::Toggle(PANEL));
    area.alt = Act::Open(What::Settings(Page::Top));
    area.glow = None;
    match shape {
        Form::Hidden => {}
        Form::Lights => {
            if !st.cfg.ai.activity_lights {
                ui.cell("total", r, |ui| ui.center(&a.live().to_string(), ui.p.area(), 13., 600, if a.waiting() > 0 { ui.c.warn } else { ui.c.text }));
                return;
            }
            let list = lamps(a, TOP_LIMIT);
            let start = (r.w - list.len() as f32 * PITCH) * 0.5;
            r.cut_left(start);
            for row in list {
                let at = r.cut_left(PITCH);
                lamp(ui, at, row);
                let label = format!("{} · {} · {}", label(row), name(row), status(row.phase()));
                let dot = ui.spot(at, &label, 9., Act::WorkJump(row.client));
                dot.alt = Act::Open(What::Settings(Page::Top));
                dot.glow = None;
            }
        }
        Form::Event => {
            let Some((n, row)) = a.notice_row() else { return };
            let wait = n.phase.waiting();
            let ink = tint(row.client, ui.c.dark);
            let phase = if wait {
                status(n.phase).to_owned()
            } else if n.starts > 1 {
                if zh() {
                    format!("{} 个任务开始", n.starts)
                } else {
                    format!("{} started", n.starts)
                }
            } else if n.child {
                lang("子任务开始", "Subtask started").into()
            } else {
                lang("任务开始", "Started").into()
            };
            let q = r.inset(EDGE, 0.);
            let mut text = q;
            let sign = sign_place(r);
            text.cut_left(SIGN);
            // It is the lamp of this conversation that grows into the sign, and shrinks back into its place.
            ui.cell(("light", row.client, row.id), sign, |ui| {
                let b = ui.p.area();
                ui.plate(b, 11., ink.alpha(0.14));
                ui.p.icon(if wait { g::BELL } else { g::PLAY }, b, 12., ink);
            });
            text.cut_left(7.);
            let c = if wait { ui.c.warn } else { ink };
            let end = (ui.p.measure(&phase, 11.5, 600) + 17.).min(112.);
            ui.cell("event", text.cut_right(end).center(end, 22.), |ui| {
                let b = ui.p.area();
                ui.plate(b, 11., c.alpha(0.11));
                ui.center(&phase, b, 11.5, 600, c);
            });
            text.cut_right(6.);
            ui.line("project", project(row), text, 12.5, 600, ui.c.text);
            let spot = ui.spot(q, &format!("{} · {phase}", label(row)), 11., Act::WorkJump(row.client));
            spot.alt = Act::Open(What::Settings(Page::Top));
            spot.glow = None;
        }
        Form::Message => {
            if let Some(m) = st.work.current() {
                let mut q = r.inset(EDGE, 0.);
                let ink = tint(m.client, ui.c.dark);
                let icon = badge_place(r);
                q.cut_left(BADGE + 2.);
                let x = q.cut_right(26.).center(26., 26.);
                let client = m.client.label();
                if let Some(d) = m.done {
                    // The light that has run through the island leaves a trace of itself.
                    let ink = if d.good { ink } else { ui.c.warn };
                    ui.p.fill_gradient(r, TOP_H / 2., &[(0., ink.alpha(0.17)), (0.5, ink.alpha(0.05)), (1., ink.alpha(0.))], true);
                    // The lamp of the conversation turns into the seal.
                    let seal = seal(ui, m, d.good);
                    ui.cell(("light", m.client, d.root), icon, |ui| ui.seal(seal));
                    let took = spent(d.seconds);
                    let w = ui.p.measure(&took, 11.5, 600) + 17.;
                    q.cut_right(3.);
                    ui.cell("event", q.cut_right(w).center(w, 22.), |ui| {
                        let b = ui.p.area();
                        ui.plate(b, 11., ink.alpha(0.11));
                        ui.center(&took, b, 11.5, 600, ink);
                    });
                    q.cut_right(3.);
                } else {
                    ui.cell("notice-icon", icon, |ui| {
                        let b = ui.p.area();
                        ui.plate(b, BADGE / 2., ink.alpha(0.14));
                        ui.p.icon(g::BELL, b, 14.5, ink);
                    });
                }
                q.cut_left(7.);
                q.cut_right(4.);
                let mut head = q.cut_top(30.);
                head.cut_top(6.);
                ui.line("sender", client, head.cut_left(ui.p.measure(client, 12., 600) + 9.), 12., 600, ink);
                if !m.title.eq_ignore_ascii_case(client) && !m.body.is_empty() {
                    ui.line("subject", &m.title, head, 12.5, 600, ui.c.text);
                }
                let body = if m.body.is_empty() { &m.title } else { &m.body };
                ui.line("body", body, q.cut_top(20.), 12., 400, ui.c.dim);
                let hit = ui.spot(r, &format!("{client} · {}", m.title), 16., Act::WorkVisit(m.key, m.client));
                hit.detail = body.clone();
                hit.glow = None;
                ui.icon_button(x, g::CLOSE, lang("收起通知", "Hide alert"), Act::WorkHide(m.key));
            }
        }
    }
}
pub fn chip(ui: &mut Ui, mut r: Rect) {
    if ui.st.cfg.bar.dual() {
        return top_chip(ui, r);
    }
    if let Some(m) = ui.st.work.current() {
        let mut b = if ui.st.cfg.bar.side_of(Island::Activity) == smooth_core::config::Edge::Bottom { r.cut_top(MESSAGE) } else { r.cut_bottom(MESSAGE) };
        b = b.inset(6., 3.);
        message(ui, b, m, false);
    }
    let a = &ui.st.activity;
    let cue = a.notice_row().filter(|_| !ui.st.cfg.alerts.do_not_disturb);
    let Some(row) = cue.map(|(_, r)| r).or_else(|| a.headline()) else {
        if ui.st.work.current().is_some() {
            let mut q = r.inset(12.0, 0.0);
            let glyph = q.cut_left(22.0);
            ui.cell("standby", glyph, |ui| ui.p.icon(g::BOLT, ui.p.area(), 15.0, ui.c.accent));
            q.cut_left(4.0);
            let active = ui.st.work.current().is_some();
            ui.line("idle-state", if active { lang("新通知", "New alert") } else { lang("空闲", "Idle") }, q.cut_right(if active { 62. } else { 31. }), 11.0, 400, ui.c.dim);
            ui.line("project", title(), q, 12.5, 600, ui.c.text);
            let s = ui.spot(r, title(), r.h / 2.0, Act::Toggle(PANEL));
            s.alt = Act::Open(What::Settings(Page::Top));
        }
        return;
    };
    let phase = cue.map_or_else(|| row.phase(), |(n, _)| n.phase);
    let ink = match phase {
        Phase::Done => ui.c.good,
        Phase::Running | Phase::Background => tint(row.client, ui.c.dark),
        _ => color(ui, phase),
    };
    if cue.is_some() {
        ui.p.fill_gradient(r.inset(1.0, 1.0), r.h / 2.0, &[(0.0, ink.alpha(0.23)), (1.0, ink.alpha(0.035))], true);
        ui.p.stroke(r.inset(1.3, 1.3), r.h / 2.0, 1.0, ink.alpha(0.56));
    }
    let mut q = r.inset(9.0, 0.0);
    let sign = if phase.waiting() {
        g::BELL
    } else if phase == Phase::Done {
        g::CHECK
    } else if matches!(phase, Phase::Failed | Phase::Interrupted) {
        g::CLOSE
    } else if cue.is_some() {
        g::PLAY
    } else {
        g::BOLT
    };
    ui.cell("sign", q.cut_left(28.0).center(27.0, 27.0), |ui| {
        let r = ui.p.area();
        ui.plate(r, 9.0, ink.alpha(0.15));
        ui.p.icon(sign, r, 15.0, ink);
    });
    q.cut_left(9.0);
    let wait = a.waiting();
    let n = a.live();
    let lights = if ui.st.cfg.ai.activity_lights { visible(a) } else { vec![] };
    let extra = n.saturating_sub(lights.len());
    let width = if lights.is_empty() { 34.0 } else { 10.0 + PITCH * lights.len() as f32 + if extra > 0 { 28.0 } else { 0.0 } };
    let box_at = q.cut_right(width);
    q.cut_right(6.0);
    let line = if let Some((notice, _)) = cue {
        let desc = if notice.starts + notice.finishes > 1 && !phase.waiting() {
            if zh() && notice.finishes == 0 {
                format!("{} 个任务开始", notice.starts)
            } else if zh() && notice.starts == 0 {
                format!("{} 个任务结束", notice.finishes)
            } else if zh() {
                format!("{} 开始 · {} 结束", notice.starts, notice.finishes)
            } else {
                format!("+{} / −{}", notice.starts, notice.finishes)
            }
        } else {
            match (phase, notice.child) {
                (Phase::Running, true) => lang("子任务开始", "Subtask started"),
                (Phase::Running, false) => lang("任务开始", "Started"),
                (Phase::Done, true) => lang("子任务完成", "Subtask done"),
                (Phase::Done, false) => lang("任务完成", "Finished"),
                (Phase::Background, _) => lang("后台继续", "Background"),
                _ => status(phase),
            }
            .into()
        };
        if ui.p.measure(row.client.label(), 11.5, 400) + ui.p.measure(&desc, 11.5, 400) + 12.0 < q.w {
            format!("{} · {desc}", row.client.label())
        } else {
            desc
        }
    } else if wait > 0 && n > 1 {
        if zh() {
            format!("{n} 对话 · {wait} 待处理")
        } else {
            format!("{n} chats · {wait} waiting")
        }
    } else if phase.waiting() || !phase.live() {
        format!("{} · {}", row.client.label(), status(phase))
    } else if n > 1 {
        if zh() {
            format!("{n} 对话 · {} 个子任务", a.children())
        } else {
            format!("{n} chats · {} tasks", a.children())
        }
    } else {
        format!("{} · {}", row.client.label(), status(phase))
    };
    let heading = project(row).to_owned();
    ui.line("project", &heading, rect(q.x, 3.0, q.w, 18.0), 13.0, 600, ui.c.text);
    ui.line("line", &line, rect(q.x, 20.0, q.w, 16.0), 11.5, 400, ink);
    let page = Page::Ai;
    let s = ui.spot(r, &format!("{} · {} · {line}", title(), heading), r.h / 2.0, Act::Toggle(PANEL));
    s.alt = Act::Open(What::Settings(page));
    if lights.is_empty() {
        let value = if wait > 0 {
            format!("! {wait}")
        } else if n > 0 {
            n.to_string()
        } else {
            "–".into()
        };
        let col = if wait > 0 { ui.c.warn } else { ink };
        ui.cell("badge", box_at.center(32.0, 22.0), |ui| {
            let b = ui.p.area();
            ui.plate(b, 11.0, col.alpha(0.17));
            ui.center(&value, b, 12.0, 600, col);
        });
    } else {
        dots(ui, box_at.center(width, 26.0), &lights, extra);
    }
}
fn expanded(a: &Tracker, r: &Conversation) -> bool {
    a.expanded == Some((r.client, r.id))
}
const GROUP: f32 = 60.0;
fn height(a: &Tracker) -> f32 {
    if a.rows.is_empty() {
        return 105.;
    }
    a.groups()
        .map(|rows| {
            let head = if rows.len() > 1 { GROUP } else { HEAD };
            if !a.open_group(rows) {
                return head;
            }
            head + rows.iter().map(|r| ROW + if expanded(a, r) { r.children.len() as f32 * CHILD } else { 0.0 }).sum::<f32>()
        })
        .sum::<f32>()
        .max(65.0)
}

fn folder(ui: &mut Ui, rows: &[Conversation], area: &mut Rect) {
    let first = &rows[0];
    if rows.len() == 1 {
        ui.cell(("project", first.project, if first.project == 0 { first.id } else { 0 }), area.cut_top(HEAD).inset(6.0, 0.0), |ui| {
            let mut h = ui.p.area();
            ui.p.icon(g::FOLDER, h.cut_left(19.0), 14.5, ui.c.accent);
            h.cut_left(6.0);
            ui.text(project(first), h, 13.0, 600, ui.c.accent);
        });
        return;
    }
    let opened = ui.st.activity.open_group(rows);
    let live = rows.iter().filter(|r| r.phase().live()).count();
    let tasks: usize = rows.iter().map(Conversation::active_children).sum();
    let waits = rows.iter().filter(|r| r.phase().waiting()).count();
    let info = if zh() { format!("{live} 个对话 · {tasks} 个子任务 · {waits} 待处理") } else { format!("{live} chats · {tasks} tasks · {waits} waiting") };
    let h = area.cut_top(GROUP).inset(0., HALF_GAP);
    let hint = if opened { lang("收起项目", "Collapse project") } else { lang("展开项目", "Expand project") };
    let s = ui.spot(h, &format!("{hint} · {}", project(first)), 12., Act::WorkGroup(first.project));
    s.detail = info.clone();
    ui.cell(("folder", first.project), h, |ui| {
        let mut q = ui.p.area();
        ui.plate(q, 12., ui.c.accent.alpha(if opened { 0.06 } else { 0.105 }));
        q = q.inset(11., 0.);
        ui.p.icon(g::FOLDER, q.cut_left(21.), 16., ui.c.accent);
        q.cut_left(9.);
        ui.cell("chevron", q.cut_right(19.), |ui| ui.p.icon(if opened { g::UP } else { g::DOWN }, ui.p.area(), 11., ui.c.dim));
        q.cut_right(6.);
        for client in Client::ALL.into_iter().rev() {
            let n = rows.iter().filter(|r| r.client == client && r.phase().live()).count();
            if n == 0 {
                continue;
            }
            let pos = q.cut_right(28.).center(24., 22.);
            ui.cell(("by", client), pos, |ui| {
                let ink = tint(client, ui.c.dark);
                let r = ui.p.area();
                ui.plate(r, 8., ink.alpha(0.15));
                ui.center(&n.to_string(), r, 11.5, 600, ink);
            });
        }
        q.cut_right(3.);
        ui.line("name", project(first), q.cut_top(28.), 13.5, 600, ui.c.accent);
        ui.line("summary", &info, q.cut_top(16.), 11.5, 400, if waits > 0 { ui.c.warn } else { ui.c.dim });
    });
}

fn body_height(st: &State) -> f32 {
    if st.work.history {
        (st.work.items.len() as f32 * MESSAGE).max(65.)
    } else {
        height(&st.activity)
    }
}
pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let chrome = CHROME + if st.cfg.bar.dual() { CLIENTS } else { 0.0 };
    let band = if st.work.current().is_some() && !st.work.history { MESSAGE } else { 0. };
    ((ctx.w - 16.0).min(450.0), (chrome + (body_height(st) + band).min(482.0)).min(ctx.h - 32.0))
}
pub fn draw(ui: &mut Ui) {
    let a = &ui.st.activity;
    let mut q = ui.p.area().inset(TILE, TILE);
    let mut top = q.cut_top(40.0);
    ui.icon_button(top.cut_right(32.0).center(28.0, 28.0), g::CLOSE, tr("Close"), Act::Close);
    ui.icon_button(top.cut_right(32.0).center(28.0, 28.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Ai)));
    ui.icon_button(top.cut_right(32.0).center(28., 28.), g::REFRESH, lang("重新检查任务", "Refresh activity"), Act::RefreshActivity);
    let mut heading = top.cut_left(if zh() { 116.0 } else { 148.0 });
    heading.cut_left(5.0);
    ui.line("title", title(), heading, 16.5, 600, ui.c.text);
    let count = a.waiting();
    if let Some(row) = a.headline().filter(|r| r.phase().waiting()) {
        let b = top.cut_left(112.0).center(106.0, 26.0);
        let tip = format!("{} · {}", label(row), name(row));
        ui.spot(b, &tip, 13.0, Act::WorkJump(row.client)).tip = Some(tip.clone());
        ui.cell("count", b, |ui| {
            let b = ui.p.area();
            ui.plate(b, 12.0, ui.c.warn.alpha(0.14));
            let mut t = b.inset(9.0, 0.0);
            ui.p.icon(g::RIGHT, t.cut_right(12.0), 9.0, ui.c.warn);
            ui.center(&if zh() { format!("{count} 待处理") } else { format!("{count} waiting") }, t, 12.0, 600, ui.c.warn);
        });
    }
    if ui.st.cfg.bar.dual() {
        let strip = q.cut_top(CLIENTS);
        client_strip(ui, strip.inset(0., HALF_GAP));
    }
    if let Some(m) = ui.st.work.current().filter(|_| !ui.st.work.history) {
        message(ui, q.cut_top(MESSAGE).inset(0., HALF_GAP), m, false);
    }
    let foot = q.cut_bottom(32.0).inset(5.0, 0.0);
    let run = a.live() - count;
    let mut s =
        if zh() { format!("{} 个项目   ·   {run} 运行中   ·   {count} 待处理", a.projects()) } else { format!("{} projects   ·   {run} running   ·   {count} waiting", a.projects()) };
    if a.unknown() > 0 {
        s.push_str(&format!("   ·   {} {}", a.unknown(), status(Phase::Unknown)));
    }
    let mut foot = foot;
    if !ui.st.work.items.is_empty() {
        let n = ui.st.work.items.len();
        let label = if ui.st.work.history {
            lang("返回项目", "Projects").to_owned()
        } else if zh() {
            format!("AI 通知 · {n}")
        } else {
            format!("AI alerts · {n}")
        };
        let b = foot.cut_right(110.).center(106., 26.);
        ui.spot(b, &label, 13., Act::WorkHistory);
        ui.cell("inbox", b, |ui| {
            let mut r = ui.p.area();
            ui.plate(r, 13., ui.c.accent.alpha(0.13));
            r = r.inset(8., 0.);
            ui.p.icon(if ui.st.work.history { g::FOLDER } else { g::BELL }, r.cut_left(15.), 12., ui.c.accent);
            ui.center(&label, r, 11.5, 600, ui.c.accent);
        });
    } else if !a.rows.is_empty() && a.unknown() == 0 && foot.w >= 388.0 {
        let help = foot.cut_right(if zh() { 125.0 } else { 144.0 });
        ui.cell("hint", help, |ui| ui.right(lang("点击对话切换应用", "Click to switch apps"), ui.p.area(), 11.5, 400, ui.c.faint));
    }
    ui.line("foot", &s, foot, 12.0, 400, ui.c.dim);
    if a.rows.is_empty() && !ui.st.work.history {
        let linked = ui.st.metadata_seen | ui.st.hook_seen;
        let hint =
            if linked == 0 { lang("未连接数据来源，可在设置中检查", "Check sources in Settings") } else { lang("已连接，等待新任务", "Connected and waiting for new work") };
        ui.nothing(q, g::BOLT, lang("暂未检测到活动对话", "No active conversations detected"), hint);
    } else {
        ui.out.body = Some((q, body_height(ui.st)));
    }
}
pub fn body(ui: &mut Ui) {
    let a = &ui.st.activity;
    let mut area = ui.p.area();
    if ui.st.work.history {
        for m in &ui.st.work.items {
            message(ui, area.cut_top(MESSAGE).inset(0., HALF_GAP), m, true);
        }
        return;
    }
    for rows in a.groups() {
        folder(ui, rows, &mut area);
        if !a.open_group(rows) {
            continue;
        }
        for r in rows {
            let card = area.cut_top(ROW).inset(0.0, HALF_GAP);
            let who = r.client.label();
            let mut main = card;
            if !r.children.is_empty() {
                let arrow = main.cut_right(41.0);
                let text = if expanded(a, r) { lang("收起子任务", "Collapse subtasks") } else { lang("展开子任务", "Expand subtasks") };
                let s = ui.spot(arrow, &format!("{text} · {}", name(r)), 12.0, Act::WorkDetails(r.client, r.id));
                s.detail = child_label(r);
                s.tip = Some(text.into());
            }
            let go = label(r);
            let s = ui.spot(main, &format!("{go} · {}", name(r)), TILE, Act::WorkJump(r.client));
            s.detail = format!("{} · {}", status(r.phase()), child_label(r));
            s.tip = Some(go);
            ui.cell(("chat", who, r.id), card, |ui| chat(ui, r));
            if !expanded(a, r) {
                continue;
            }
            for (i, child) in r.children.iter().enumerate() {
                let pos = area.cut_top(CHILD).inset(12.0, 1.0);
                ui.spot(pos, &format!("{} · {} {}", label(r), lang("子任务", "Task"), i + 1), 8.0, Act::WorkJump(r.client)).tip = Some(label(r));
                ui.cell(("task", who, r.id, child.id), pos, |ui| {
                    let mut line = ui.p.area();
                    line.cut_left(14.0);
                    ui.plate(line.cut_left(1.5), 0.7, ui.c.line);
                    line.cut_left(12.0);
                    let col = if child.phase == Phase::Running { tint(r.client, ui.c.dark) } else { color(ui, child.phase) };
                    ui.plate(line.cut_left(6.0).center(6.0, 6.0), 3.0, col);
                    line.cut_left(9.0);
                    ui.right(status(child.phase), line.cut_right(94.0), 11.5, 400, col);
                    let label = if child.alias.is_empty() { lang("子任务", "Task") } else { &child.alias };
                    ui.text(&format!("{}   {:02}", label, i + 1), line, 12.0, 400, ui.c.text);
                });
            }
        }
    }
}
/// One conversation. When its tasks unfold, those below make room.
fn chat(ui: &mut Ui, r: &Conversation) {
    let (a, card, phase) = (&ui.st.activity, ui.p.area(), r.phase());
    let ink = color(ui, phase);
    let highlighted = a.notice.is_some_and(|n| n.root == r.id && n.client == r.client) && !ui.st.cfg.alerts.do_not_disturb;
    ui.plate(card, TILE, if phase.waiting() || highlighted { ink.alpha(0.13) } else { ui.c.card });
    ui.outline(card.inset(0.5, 0.5), TILE - 0.5, 1.0, ink.alpha(if highlighted { 0.42 } else { 0.0 }));
    let mut line = card.inset(11.0, 0.0);
    let client_color = tint(r.client, ui.c.dark);
    let icon = line.cut_left(32.0).center(30.0, 30.0);
    ui.plate(icon, 10.0, client_color.alpha(0.15));
    let sign = match r.client {
        Client::Codex => g::CODE,
        Client::Claude => g::BOLT,
        Client::Antigravity => g::UP,
    };
    ui.p.icon(sign, icon, 15.0, client_color);
    line.cut_left(10.0);
    let has_children = !r.children.is_empty();
    let ctrl = line.cut_right(24.0).center(24.0, 24.0);
    ui.cell("expand", ctrl, |ui| {
        let b = ui.p.area();
        ui.plate(b, 8.0, ui.c.text.alpha(if has_children { 0.085 } else { 0.0 }));
        let glyph = if !has_children {
            g::RIGHT
        } else if expanded(a, r) {
            g::UP
        } else {
            g::DOWN
        };
        ui.p.icon(glyph, b, 10.0, if has_children { ui.c.text } else { ui.c.faint });
    });
    line.cut_right(9.0);
    let mut right = line.cut_right(if zh() { 78.0 } else { 104.0 });
    let state = right.cut_top(31.0);
    if ui.st.cfg.ai.activity_lights && phase.live() {
        let w = ui.p.measure(status(phase), 12.0, 600);
        lamp(ui, rect(state.right() - w - 22.0, state.y, 18.0, state.h), r);
    }
    ui.cell("status", state, |ui| ui.right(status(phase), ui.p.area(), 12.0, 600, ink));
    ui.cell("time", right.cut_top(18.0), |ui| ui.right(&elapsed(r.elapsed(activity::now())), ui.p.area(), 11.5, 400, ui.c.dim));
    line.cut_right(4.0);
    ui.text(&name(r), line.cut_top(31.0), 13.5, 600, ui.c.text);
    let mut sub = line.cut_top(19.0);
    let client = r.client.label();
    let width = ui.p.measure(client, 11.5, 400) + 10.0;
    ui.text(client, sub.cut_left(width), 11.5, 400, client_color);
    ui.line("tasks", &child_label(r), sub, 11.5, 400, ui.c.dim);
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::activity::{Event, Kind};

    #[test]
    fn lights_follow_conversations_not_workers_and_reserve_room_for_waits() {
        let mut a = Tracker::default();
        for i in 1..=8 {
            a.apply(Event::new(Client::Codex, i, Kind::Begin, 1000), false, 1000);
        }
        for child in 1..=12 {
            let mut e = Event::new(Client::Codex, 8, Kind::Progress, 1100);
            e.child = child + 999;
            if child == 7 {
                e.kind = Kind::Approval;
            }
            a.apply(e, false, 1100);
        }
        assert_eq!((a.live(), a.waiting(), a.children()), (8, 1, 12));
        let dots = visible(&a);
        assert_eq!(dots.len(), LIGHTS);
        assert!(dots.iter().any(|r| r.id == 8 && r.phase().waiting()));
        a.apply(Event::new(Client::Codex, 2, Kind::Stop, 1200), false, 1200);
        assert!(!visible(&a).iter().any(|r| r.id == 2));
        assert_eq!(a.live() - visible(&a).len(), 2);
    }

    #[test]
    fn the_light_of_a_new_task_has_the_colour_of_its_lamp_and_no_other() {
        for client in Client::ALL {
            for dark in [false, true] {
                let lamp = tint(client, dark).hsl().0;
                let ink = ink(client, dark);
                for c in ink.wheel.into_iter().chain(ink.tail) {
                    let off = (c.hsl().0 - lamp).abs();
                    assert!(off.min(360.0 - off) < 6.0, "{client:?} {dark} {}", c.hex());
                }
            }
        }
    }
}
