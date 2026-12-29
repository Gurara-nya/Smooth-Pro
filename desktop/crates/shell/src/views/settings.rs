//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use smooth_core::config::*;
use smooth_core::date::minutes;
use smooth_core::i18n::{plural, tr};
use smooth_core::release::Version;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 18.0;
/// The light under the pointer stays inside of the card.
const ROW_INSET: f32 = 5.0;
const GROUP_RADIUS: f32 = 16.0;
/// The scroll mark runs beside the cards.
const GUTTER: f32 = 12.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Top => (g::PIN, if smooth_core::i18n::language_code().starts_with("zh") { "顶部灵动岛" } else { "Top island" }),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, if smooth_core::i18n::language_code().starts_with("zh") { "AI 活动与额度" } else { "AI activity & limits" }),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    ui.cell("mark", top.cut_left(22.0).center(20.0, 20.0), |ui| mark(ui, ui.p.area()));
    top.cut_left(10.0);
    ui.line("name", smooth_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    let row_h = (nav.h / Page::ALL.len() as f32).min(40.0);
    for x in Page::ALL {
        let r = nav.cut_top(row_h).inset(0.0, 1.5);
        let on = x == p;
        let (gl, name) = page(x);
        if on {
            ui.out.light = Some(Light { r, radius: 12.0, strong: false });
        }
        ui.spot(r, name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        ui.cell(("page", name), r, |ui| {
            let r = ui.p.area();
            let mut q = r.inset(11.0, 0.0);
            ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
            q.cut_left(11.0);
            // As bold as the others: letters that change their width would leap.
            ui.text(name, q, 13.0, 400, if on { c.text } else { c.dim });
            if x == Page::About && ui.st.update.newer().is_some() {
                ui.p.circle(r.right() - 14.0, r.cy(), 3.5, c.accent);
            }
        });
    }
    let mut a = rect(a.x + 18.0, a.y + 16.0, a.w - 44.0, a.h - 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.line("title", page(p).1, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    let h = List::plan(ui, p, a.w).1;
    ui.out.body = Some((rect(a.x, a.y, a.w + GUTTER, a.h), h + 24.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    let mut a = ui.p.area();
    a.cut_right(GUTTER);
    // The cards lie below the rows, and are as tall as the rows in them make them.
    for (key, r) in List::plan(ui, p, a.w).0 {
        ui.cell(("group", key), r, |ui| ui.plate(ui.p.area(), GROUP_RADIUS, ui.c.card));
    }
    rows(&mut List::new(ui, a, false), p);
}

/// Rows in groups. A group is a card with a heading, and hairlines between its rows.
struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
    groups: Vec<Card>,
    heading: String,
    /// Whether the next row begins a card.
    fresh: bool,
}

type Pick<'x> = (&'x str, bool, Change);
/// The heading a card is under, which one there it is, and where it lies.
type Card = ((String, usize), Rect);

impl<'u, 'a, 'p> List<'u, 'a, 'p> {
    fn new(ui: &'u mut Ui<'a, 'p>, a: Rect, dry: bool) -> Self {
        List { ui, a, dry, groups: vec![], heading: String::new(), fresh: true }
    }
    /// Lay the page out without painting: where its cards are, and how tall it is.
    fn plan(ui: &'u mut Ui<'a, 'p>, p: Page, w: f32) -> (Vec<Card>, f32) {
        let mut l = List::new(ui, rect(0.0, 0.0, w, 1e5), true);
        rows(&mut l, p);
        (l.groups, l.a.y)
    }
    fn section(&mut self, s: &str) {
        if self.a.y > 0.0 {
            self.a.cut_top(14.0);
        }
        let r = self.a.cut_top(30.0);
        (self.heading, self.fresh) = (s.into(), true);
        if !self.dry {
            self.ui.line(("section", s), s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// One row of its own. `control` draws what is on its right side; it gets the whole row, as a switch
    /// can be clicked anywhere on it. When rows come and go the others make room.
    fn row(&mut self, title: &str, sub: &str, room: f32, control: impl Fn(&mut Ui, Rect)) {
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 62.0 });
        let first = std::mem::take(&mut self.fresh);
        if first {
            let nth = self.groups.iter().filter(|g| g.0 .0 == self.heading).count();
            self.groups.push(((self.heading.clone(), nth), r));
        } else if let Some((_, g)) = self.groups.last_mut() {
            g.h = r.bottom() - g.y;
        }
        if self.dry {
            return;
        }
        self.ui.cell(("row", title), r, |ui| {
            let (c, r) = (ui.c, ui.p.area());
            let q = r.inset(ROW_PAD, 0.0);
            if !first {
                ui.p.fill(rect(q.x, 0.0, q.w, 1.0), 0.0, c.line);
            }
            let w = q.w - room - 14.0;
            if sub.is_empty() {
                ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
            } else {
                ui.text(title, rect(q.x, q.y + 11.0, w, 20.0), 13.5, 400, c.text);
                ui.line("sub", sub, rect(q.x, q.y + 32.0, w, 18.0), 12.0, 400, c.dim);
            }
            control(ui, r);
        });
    }
    /// The place of a control on the right side of a row.
    fn right(r: Rect, w: f32, h: f32) -> Rect {
        rect(r.right() - ROW_PAD - w, r.cy() - h / 2.0, w, h)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        self.row(title, sub, 44.0, |ui, r| ui.toggle(r.inset(ROW_INSET, ROW_INSET), ROW_PAD - ROW_INSET, GROUP_RADIUS - ROW_INSET, on, title, act.clone()));
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        self.row(title, sub, w, |ui, r| {
            let from = ui.out.spots.len();
            ui.segments(Self::right(r, w, 34.0), items);
            // Whoever cannot see the row hears which one it is.
            ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
        });
    }
    /// A choice among many, which opens as a menu under the pointer.
    fn select(&mut self, title: &str, sub: &str, label: &str, widest: f32, menu: Menu) {
        let w = (widest + 52.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        self.row(title, sub, w, |ui, r| {
            let r = Self::right(r, w, 32.0);
            ui.button(r, None, label, Kind::Normal, Act::Open(What::Menu(menu.clone()))).detail = title.into();
            ui.cell("open", rect(r.right() - 30.0, r.y, 20.0, r.h), |ui| ui.p.icon(g::DOWN, ui.p.area(), 11.0, ui.c.dim));
        });
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        self.row(title, sub, w, |ui, r| {
            ui.button(Self::right(r, w, 32.0), None, label, Kind::Normal, act.clone()).detail = [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        });
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        self.row(title, sub, w, |ui, r| {
            ui.field(Self::right(r, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        });
    }
    /// A row that only says something.
    fn fact(&mut self, title: &str, sub: &str) {
        self.row(title, sub, 0.0, |_, _| {});
    }
    fn note(&mut self, s: &str) {
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        // Below a card there is some air first; under a heading there is enough of it.
        let above = if self.fresh { 0.0 } else { 10.0 };
        let r = self.a.cut_top(above + h + 12.0);
        self.fresh = true;
        if !self.dry {
            self.ui.cell(("note", s), rect(r.x + 4.0, r.y + above, w, h + 2.0), |ui| {
                ui.para(s, ui.p.area(), 12.5, ui.c.dim);
            });
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Shelf => crate::shelf::title(),
        Island::Activity => super::activity::title(),
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
    }
}

pub fn bar_labels() -> (&'static str, [&'static str; 4]) {
    match smooth_core::i18n::language_code() {
        "zh-cn" => ("任务栏动效", ["缓动", "快捷", "效率", "舒缓"]),
        "zh-tw" => ("工作列動效", ["緩動", "快捷", "效率", "舒緩"]),
        _ => ("Bar motion", ["Ease", "Quick", "Fast", "Gentle"]),
    }
}

fn permission(l: &mut List, wifi: bool) {
    use crate::access::Status;
    let st = l.ui.st;
    let status = if wifi { st.wifi_access } else { st.note_access };
    let zh = smooth_core::i18n::language_code().starts_with("zh");
    let label = match (wifi, zh) {
        (true, true) => "Wi-Fi 扫描与位置权限",
        (true, false) => "Wi-Fi and location",
        (false, true) => "读取系统通知",
        (false, false) => "Notification access",
    };
    let detail = match (status, zh) {
        (Status::Allowed, true) => "已允许",
        (Status::Denied, true) => "未获授权，可在 Windows 设置中更改",
        (Status::Asking, true) => "等待 Windows 授权…",
        (_, true) => "仅在你主动请求时向 Windows 申请",
        (Status::Allowed, _) => "Allowed",
        (Status::Denied, _) => "Denied. Review in Windows settings.",
        (Status::Asking, _) => "Waiting for Windows…",
        _ => "Request from Windows when needed",
    };
    if status == Status::Asking {
        l.fact(label, detail);
    } else if matches!(status, Status::Allowed | Status::Denied) {
        l.button(label, detail, tr("Open settings"), Act::Url(if wifi { "ms-settings:privacy-location" } else { "ms-settings:privacy-notifications" }.into()));
    } else {
        l.button(label, detail, if zh { "请求权限" } else { "Request access" }, if wifi { Act::RequestWifi } else { Act::RequestNotes });
    }
}

fn work_notices(l: &mut List, cfg: &Config) {
    let zh = smooth_core::i18n::language_code().starts_with("zh");
    l.toggle(
        if zh { "AI 工作中心通知" } else { "AI work center alerts" },
        if zh {
            "三款 AI 应用单独提醒，普通通知保持独立。关闭后不接收 AI 通知"
        } else {
            "Separate alerts for Codex, Claude and Antigravity. Off silences their notifications."
        },
        cfg.ai.work_notices,
        |c| c.ai.work_notices ^= true,
    );
}
fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            let all = smooth_core::i18n::locales();
            let label = smooth_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            let widest = all.iter().map(|l| l.name()).chain([tr("Auto")]).map(|n| l.ui.p.measure(n, 13.0, 600)).fold(0.0, f32::max);
            l.select(tr("Language"), "", label, widest, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Windows");
            l.switch(tr("Start with Windows"), "", st.autostart, Act::Autostart(!st.autostart));
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            l.toggle(tr("Step aside for games"), tr("Hides the bar in full-screen games. Win and Alt+Tab follow your shortcut settings"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                tr("Live blurs what is behind; wallpaper costs less"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            l.row(tr("Tint"), tr("How strongly the glass is coloured"), 210.0, |ui, r| {
                ui.level(List::right(r, 200.0, 24.0), (cfg.look.tint - 0.3) / 0.65, tr("Tint"), Slide::Tint);
            });
            accent(l);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; "Pro" => MotionStyle::Pro, tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Top => {
            let zh = smooth_core::i18n::language_code().starts_with("zh");
            let text = |cn: &'static str, en: &'static str| if zh { cn } else { en };
            let on = cfg.bar.dual();
            l.section(text("AI 工作中心", "AI work center"));
            l.toggle(
                text("置顶显示灵动岛", "Keep the island on top"),
                text("空闲时隐藏工作中心，运行时只显示灯点，悬停展开", "Hides when idle. Hover over the lights for details."),
                on,
                |c| {
                    c.bar.top_island = !c.bar.dual();
                    if c.bar.top_island {
                        c.bar.edge = Edge::Bottom;
                    }
                },
            );
            l.toggle(
                text("对话呼吸灯", "Session lights"),
                text("Codex 薄荷绿，Claude 珊瑚橙，Antigravity 紫色。金环表示待处理", "Mint for Codex, coral for Claude, violet for Antigravity. Gold rings need attention."),
                cfg.ai.activity_lights,
                |c| c.ai.activity_lights ^= true,
            );
            l.toggle(
                text("新任务飞入", "Task launch animation"),
                text("任务开始时，窗口缩成卡片飞进灵动岛，光用应用自己的颜色", "The active AI window flies into the island as a small card, in the colour of its app"),
                cfg.ai.task_flight,
                |c| c.ai.task_flight ^= true,
            );
            l.toggle(
                text("任务完成提示", "Finished tasks"),
                text("任务结束时，灯点变成合拢的圆环并画出对勾，显示项目和用时", "The light of a task becomes a ring that closes into a check mark, with the project and the time it took"),
                cfg.ai.task_done,
                |c| c.ai.task_done ^= true,
            );
            if on && cfg.ai.task_done {
                l.toggle(
                    text("全屏边缘流光", "Screen edge glow"),
                    text("任务成功时，应用色从顶部沿当前屏幕边缘扫过一次", "A single sweep along the current screen edges on success"),
                    cfg.ai.completion_light,
                    |c| c.ai.completion_light ^= true,
                );
                l.button(
                    text("完成提示预览", "Finished task preview"),
                    if cfg.ai.completion_light {
                        text("预览对勾和边缘流光，遵循勿扰设置", "Preview the check and edge glow. Respects Do not disturb.")
                    } else {
                        text("三个应用的颜色依次出现，遵循勿扰设置", "Shows the colour of each app in turn. Respects Do not disturb.")
                    },
                    text("预览", "Preview"),
                    Act::TestWorkDone,
                );
            }
            l.button(text("管理 AI 数据来源", "AI sources"), text("设置对话监测和模型额度", "Activity and model limits"), text("管理", "Manage"), Act::Open(What::Settings(Page::Ai)));
            if on {
                l.section(text("固定组件", "Pin widgets"));
                for &i in Island::PINNABLE {
                    let mut places = vec![];
                    if !i.fixed() {
                        places.push((text("隐藏", "Hide").into(), !cfg.bar.order.contains(&i), Act::Set(Rc::new(move |c| c.bar.place(i, None)))));
                    }
                    for (name, edge) in [(text("底部", "Bottom"), Edge::Bottom), (text("顶部", "Top"), Edge::Top)] {
                        places.push((name.into(), cfg.bar.order.contains(&i) && cfg.bar.side_of(i) == edge, Act::Set(Rc::new(move |c| c.bar.place(i, Some(edge))))));
                    }
                    l.choose(island_name(i), "", &places);
                }
                l.note(text(
                    "右键组件可直接固定或移回。AI 工作中心始终居中，其他组件可以横向拖动排序。",
                    "Right-click to move a widget between rows. Drag horizontally to rearrange the other widgets around the work center.",
                ));
            } else {
                l.note(text(
                    "开启后，AI 工作中心和固定组件位于屏幕顶部，任务栏留在底部。关闭会保留你的固定选择。",
                    "Turn on to keep the AI work center above the bottom taskbar. Pin choices are remembered while off.",
                ));
            }
        }
        Page::Bar => {
            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            let (title, labels) = bar_labels();
            let (enter, leave) = crate::overlay::bar_times(cfg.bar.pace);
            let times = match smooth_core::i18n::language_code() {
                "zh-cn" => format!("出现约 {enter} ms · 收起约 {leave} ms"),
                "zh-tw" => format!("出現約 {enter} ms · 收起約 {leave} ms"),
                _ => format!("In ~{enter} ms · Out ~{leave} ms"),
            };
            l.pick(title, &times, picks!(cfg.bar.pace, bar.pace; labels[0] => BarPace::Ease, labels[1] => BarPace::Quick, labels[2] => BarPace::Efficient, labels[3] => BarPace::Gentle));
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.section(tr("Islands"));
            let (label, detail) = match smooth_core::i18n::language_code() {
                "zh-cn" => ("空闲时显示文件中转站", "直接把文件拖到任务栏即可加入。悬停展开，拖出即可复制。"),
                "zh-tw" => ("空白時顯示檔案中轉站", "將檔案拖到工作列即可加入。停留展開，拖出即可複製。"),
                _ => ("Show empty file shelf", "Drop files on the bar. Hover to expand, drag out to copy."),
            };
            l.toggle(label, detail, cfg.bar.show_empty_shelf, |c| c.bar.show_empty_shelf ^= true);
            l.note(tr("Drag islands along the bar to arrange them."));
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && *i != Island::Tray) {
                let on = cfg.bar.order.contains(&i);
                l.switch(island_name(i), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != i) } else { c.bar.order.push(i) })));
            }
            if cfg.bar.order.contains(&Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            l.row(tr("App icon size"), "", 250.0, |ui, r| {
                let size = cfg.bar.icon_size;
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                let words = List::right(r, 58.0, 20.0);
                ui.level(rect(words.x - 146.0, r.cy() - 12.0, 140.0, 24.0), (size - Bar::ICON_SIZE_MIN) / range, tr("App icon size"), Slide::IconSize);
                ui.cell("size", words, |ui| ui.right(&format!("{} px", size as u32), ui.p.area(), 12.5, 400, ui.c.text));
            });
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            let zh = smooth_core::i18n::language_code().starts_with("zh");
            l.toggle(tr("Find files"), if zh { "从本机索引中查找文件和文件夹" } else { "Search locally indexed files and folders" }, cfg.search.files, |c| c.search.files ^= true);
            if cfg.search.files {
                l.toggle(
                    if zh { "优先使用 Everything" } else { "Prefer Everything" },
                    if zh { "未连接时自动回退至 Windows 搜索" } else { "Falls back to Windows Search when unavailable" },
                    cfg.search.everything,
                    |c| c.search.everything ^= true,
                );
                if cfg.search.everything {
                    l.note(if zh {
                        "输入文件名即可搜索。输入 es 和空格可单独使用 Everything 语法，例如 es ext:pdf 报告。"
                    } else {
                        "Type a name or use Everything filters after es and a space. Try es ext:pdf report."
                    });
                }
            }
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            permission(l, false);
            let zh = smooth_core::i18n::language_code().starts_with("zh");
            if st.delivery_off {
                l.button(
                    if zh { "Windows 通知投递已关闭" } else { "Windows notifications are off" },
                    if zh { "打开通知总开关并保留请勿打扰，消息才能送达" } else { "Enable delivery and leave Do not disturb on" },
                    tr("Open settings"),
                    Act::Url("ms-settings:notifications".into()),
                );
            }
            l.button(if zh { "胶囊通知预览" } else { "Pill preview" }, if zh { "仅预览动效，不发送系统通知" } else { "Local animation only" }, if zh { "预览" } else { "Preview" }, Act::TestNotice);
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            work_notices(l, cfg);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            l.button(
                if zh { "Windows 通知横幅" } else { "Windows banners" },
                if zh { "保留系统通知投递，开启 Windows 请勿打扰以减少重复弹窗" } else { "Keep notifications on. Use Do not disturb to suppress banners." },
                tr("Open settings"),
                Act::Url("ms-settings:notifications".into()),
            );
        }
        Page::Keys => {
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + N", tr("Notifications")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Win + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                l.row(t, "", 190.0, |ui, r| {
                    let r = List::right(r, ui.p.measure(k, 12.5, 600) + 20.0, 26.0);
                    ui.plate(r, 8.0, ui.c.track);
                    ui.center(k, r, 12.5, 600, ui.c.dim);
                });
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            let zh = smooth_core::i18n::language_code().starts_with("zh");
            l.section(super::activity::title());
            work_notices(l, cfg);
            if cfg.ai.work_notices {
                l.button(
                    if zh { "AI 通知预览" } else { "AI alert preview" },
                    if zh { "只在本机模拟一条消息，遵循勿扰设置" } else { "Local sample only. Respects Do not disturb." },
                    if zh { "预览" } else { "Preview" },
                    Act::TestWorkNotice,
                );
            }
            l.button(if zh { "顶部灵动岛" } else { "Top island" }, if zh { "设置置顶显示和固定组件" } else { "Placement and pinned widgets" }, tr("Settings"), Act::Open(What::Settings(Page::Top)));
            let status = |n: usize| match (zh, st.hook_seen & n != 0, st.metadata_seen & n != 0) {
                (true, true, true) => "已收到会话事件 · 本地状态可用",
                (true, true, false) => "已收到会话事件",
                (true, false, true) => "本地状态可用 · 尚未收到会话事件",
                (true, false, false) => "等待客户端事件",
                (false, true, _) => "Session events received",
                (false, false, true) => "Local metadata available · waiting for events",
                _ => "Waiting for client events",
            };
            l.button(
                if zh { "重新检查任务" } else { "Refresh activity" },
                if zh { "重读本地状态，保留已收到的会话事件" } else { "Rescan local sources and keep current events" },
                tr("Refresh"),
                Act::RefreshActivity,
            );
            l.toggle("Codex", status(1), cfg.ai.activity_codex, |c| c.ai.activity_codex ^= true);
            l.toggle("Claude Code", status(2), cfg.ai.activity_claude, |c| c.ai.activity_claude ^= true);
            l.toggle("Antigravity", status(4), cfg.ai.activity_antigravity, |c| c.ai.activity_antigravity ^= true);
            l.toggle(
                if zh { "对话呼吸灯" } else { "Session lights" },
                if zh { "Codex 薄荷绿，Claude 珊瑚橙，Antigravity 紫色。金环表示待处理" } else { "Mint Codex, coral Claude, violet Antigravity. Gold rings need attention." },
                cfg.ai.activity_lights,
                |c| c.ai.activity_lights ^= true,
            );
            l.note(if zh {
                "点击对话切换到应用，点击右侧箭头展开子任务。关闭来源可停止读取本地状态。用 08-Disconnect-AI.cmd 移除 Hooks。"
            } else {
                "Click a chat to switch apps, or its arrow to see subtasks. Disable a source to stop reading its status. Use 08-Disconnect-AI.cmd to remove hooks."
            });
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits"));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.fact("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"));
                }
            }
            let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
                (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
                (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
                (false, _, true) => (Claude::Off, tr("Nothing is read")),
                _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
            };
            let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
            ways.retain(|w| w.1 != Claude::App || st.found.claude);
            l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
            l.toggle(
                "Antigravity CLI",
                if zh { "通过 Google 官方命令查询当前 CLI 账号的模型额度" } else { "Use the official CLI to check model limits" },
                cfg.ai.antigravity_quota,
                |c| c.ai.antigravity_quota ^= true,
            );
            if cfg.ai.antigravity_quota {
                l.button(if zh { "模型剩余额度" } else { "Model quotas" }, st.agy.label(zh), tr("Refresh"), Act::RefreshAgy);
            }
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names),
            );
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != Island::Ai) } else { c.bar.order.push(Island::Ai) })));
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(if smooth_core::i18n::language_code().starts_with("zh") {
                "未固定的验证码在退出后清除。主页、普通胶囊、AI 工作中心或验证码功能需要通知时才会读取。AI 消息只保存在内存里。"
            } else {
                "Unpinned codes are forgotten at exit. Notifications are read only for Home, the pill, AI alerts or login codes. AI alerts stay in memory."
            });
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            let (name, hint) = match smooth_core::i18n::language_code() {
                "zh-cn" => ("内嵌 Wi-Fi 列表", "开启需位置权限。关闭时由 Windows 显示可用网络。"),
                "zh-tw" => ("內嵌 Wi-Fi 清單", "開啟需要位置權限。關閉時由 Windows 顯示可用網路。"),
                _ => ("In-app Wi-Fi list", "Requires location access. Leave off to choose networks in Windows."),
            };
            l.toggle(name, hint, cfg.general.inline_wifi, |c| c.general.inline_wifi ^= true);
            permission(l, true);
            permission(l, false);
            l.section(tr("What goes online"));
            l.note(match smooth_core::i18n::language_code() {
                "zh-cn" => "本版不检查更新。天气、日历、GitHub 贡献和 Antigravity 额度在启用后联网，网页搜索会打开浏览器。",
                "zh-tw" => "本版不檢查更新。天氣、行事曆、GitHub 貢獻和 Antigravity 額度在啟用後連線，網頁搜尋會開啟瀏覽器。",
                _ => "No update checks. Weather, calendars, GitHub contributions and Antigravity quotas go online if enabled. Web searches open in your browser.",
            });
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.section(smooth_core::APP);
            if crate::update::ENABLED {
                let u = &st.update;
                let title = format!("{} {}", tr("Version"), Version::own());
                let last = || u.looked.map_or(String::new(), |t| tr("looked at {}").replace("{}", &st.clock(minutes(t))));
                match (&u.stage, u.newer()) {
                    (Stage::Fetching(_) | Stage::Ready, _) => l.fact(&title, tr("Fetching the new version")),
                    (_, Some(r)) => l.button(&title, &tr("Smooth {} is here").replace("{}", &r.version.to_string()), tr("See what is new"), Act::Open(What::Update)),
                    (Stage::Looking, _) => l.fact(&title, tr("Looking for a new version…")),
                    (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
                    (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
                    (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
                }
                l.toggle(tr("Look for new versions"), tr("Asks GitHub a few times a day; nothing is installed by itself"), cfg.general.updates, |c| c.general.updates ^= true);
            } else {
                let title = format!("{} {}", tr("Version"), env!("CARGO_PKG_VERSION"));
                l.fact(&title, "Smooth contributors · GPL-3.0-only");
                l.note(match smooth_core::i18n::language_code() {
                    "zh-cn" => "基于 Smooth 0.6.0 的独立分支，修改于 2026-12-29。请手动更新，源码和许可证随分发包提供。",
                    "zh-tw" => "基於 Smooth 0.6.0 的獨立分支，修改於 2026-12-29。請手動更新，原始碼和授權條款隨附於發行包。",
                    _ => "Independent fork of Smooth 0.6.0, modified 2026-12-29. Manual updates only. Source and licence included in the distribution.",
                });
                l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
            }
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
        }
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent(l: &mut List) {
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    const STEP: f32 = 31.0;
    let w = choices.len() as f32 * STEP - 3.0;
    l.row(tr("Accent"), tr("Automatic follows the wallpaper"), w, |ui, r| {
        let (st, c) = (ui.st, ui.c);
        let mut ring = None;
        for (i, hex) in choices.iter().enumerate() {
            let r = rect(r.right() - ROW_PAD - w + i as f32 * STEP, r.cy() - 14.0, 28.0, 28.0);
            let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
            ui.plate(r.center(20.0, 20.0), 10.0, own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent));
            let letter = match *hex {
                "" => "A",
                "windows" => "W",
                _ => "",
            };
            ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
            let on = *hex == st.cfg.look.accent;
            if on {
                ring = Some(r);
            }
            let name = match *hex {
                "" => tr("Automatic"),
                "windows" => tr("As in Windows"),
                _ => hex,
            };
            let v = hex.to_string();
            ui.spot(r, name, 14.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(on);
        }
        // One ring for all of them: it moves over to the one that is chosen.
        if let Some(r) = ring {
            ui.outline(r.center(27.0, 27.0), 13.5, 1.8, c.text);
        }
    });
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}
