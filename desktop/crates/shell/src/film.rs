//! Films a view while its state changes, without any window: `smooth --film shelf out.film`.
//! What a still picture cannot show is checked with these frames: nothing may leap from one of them
//! to the next. The file holds the size, then for every frame its step, its time and its pixels.
use crate::overlay::Tuck;
use crate::state::*;
use crate::surface::{px, Cx, Place, Surface};
use crate::ui::Ctx;
use crate::views::{self, topic};
use crate::{render, shelf};
use smooth_compose::film::Film;
use smooth_compose::parts::Lens;
use smooth_compose::play::{self, Carrier};
use smooth_compose::{Backdrop, Bitmap, Gfx, GlassStyle};
use smooth_core::activity::{Client, Event, Kind};
use smooth_core::color::{rgb, Palette};
use smooth_core::config::Island;
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Style};
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::System::WinRT::*;
use windows::UI::Composition::ContainerVisual;
use windows_numerics::Vector2;

/// Where the window of the illustration is.
const SAMPLE: Rect = Rect { x: 70.0, y: 148.0, w: W - 140.0, h: 450.0 };
/// A window of our own for a task to begin in.
fn sample_window(p: &smooth_compose::Painter) {
    use crate::ui::g;
    use smooth_compose::{Align, TextStyle};
    let text = |s: &str, r: Rect, size: f32, weight: u16, color| p.text(s, r, TextStyle { size, weight, color, align: Align::Left, wrap: false });
    let zh = smooth_core::i18n::language_code().starts_with("zh");
    let lilac = rgb(0xba9aff);
    let muted = rgb(0x9daabe);
    let white = rgb(0xededfc);
    p.fill_gradient(p.area(), 0., &[(0., rgb(0x202335)), (1., rgb(0x141926))], false);
    p.icon(g::CODE, rect(17., 10., 25., 24.), 15., lilac);
    text("Studio", rect(48., 8., 72., 28.), 14., 600, white);
    text(if zh { "示例窗口" } else { "Demo window" }, rect(115., 8., 142., 28.), 12., 400, muted);
    p.icon(g::CLOSE, rect(541., 10., 26., 24.), 11., muted);
    p.fill(rect(0., 44., SAMPLE.w, 1.), 0., white.alpha(0.075));
    p.fill(rect(28., 78., 295., 74.), 13., lilac.alpha(0.06));
    p.icon(g::FOLDER, rect(42., 90., 22., 24.), 14., lilac);
    text(if zh { "界面动效" } else { "Motion" }, rect(72., 89., 162., 24.), 13., 600, white);
    text(if zh { "准备检查任务栏和顶部灵动岛" } else { "Ready to check the top island" }, rect(43., 115., 267., 24.), 12., 400, muted);
    let input = rect(24., 363., 532., 70.);
    p.fill(input, 18., rgb(0x272d41));
    p.stroke(input.inset(0.5, 0.5), 17.5, 1., lilac.alpha(0.34));
    p.icon(g::ADD, rect(38., 383., 28., 30.), 15., muted);
    text(if zh { "检查多屏布局和动画衔接" } else { "Check the layout and motion" }, rect(74., 382., 385., 32.), 14., 400, white);
    p.circle(523., 398., 15., lilac);
    p.icon(g::UP, rect(510., 385., 26., 26.), 13., rgb(0x141926));
}
/// The stage in units of the interface.
const W: f32 = 720.0;
const H: f32 = 760.0;
const SCALE: f32 = 1.0;

struct Stage {
    gfx: Rc<Gfx>,
    lens: Lens,
    glass: GlassStyle,
    st: State,
    motion: Motion,
    root: ContainerVisual,
    what: What,
    s: Option<Surface>,
    pins: Vec<(Island, Surface)>,
    retiring: Option<Surface>,
    /// What the island above hangs on.
    carrier: Option<Carrier>,
    /// The picture of a screenshot on its way into the pill.
    shot: Option<ContainerVisual>,
    /// The light of a task that is done.
    light: Option<Tuck>,
}

type Step = fn(&mut Stage) -> Result<()>;

impl Stage {
    fn ctx() -> Ctx {
        Ctx { apps: 8, monitor: 1, w: W, h: H }
    }
    fn place(&self, what: &What) -> Rect {
        let (w, h) = views::size(&self.st, &self.gfx.shared, Self::ctx(), what);
        rect(((W - w) / 2.0).round(), H - 12.0 - h, w, h)
    }
    fn with<R>(&mut self, f: impl FnOnce(&Cx, &mut Surface) -> R) -> R {
        let cx = Cx { gfx: &self.gfx, st: &self.st, motion: self.motion, ctx: Self::ctx(), scale: SCALE, lens: &self.lens };
        f(&cx, self.s.as_mut().unwrap())
    }
    /// The state has changed.
    fn update(&mut self, dirty: u32) -> Result<()> {
        let what = self.what.clone();
        self.go(what, dirty)
    }
    /// Film the pinned neighbours too, using the live layout, glass,
    /// entry point, spring and hit-independent page transitions.
    fn go_top(&mut self, what: What, dirty: u32) -> Result<()> {
        use crate::layout;
        let mut ctx = Self::ctx();
        let quota = what == What::Widget(Island::Ai);
        let grown = if quota {
            Some((Island::Ai, views::size(&self.st, &self.gfx.shared, ctx, &what)))
        } else {
            (what == views::activity::PANEL).then(|| (Island::Activity, views::activity::size(&self.st, ctx)))
        };
        let activity = if quota { What::Island(Island::Activity) } else { what.clone() };
        let all = layout::islands(&self.st, &self.gfx.shared, &mut ctx, grown);
        let top: Vec<_> = all.into_iter().filter(|(i, _)| self.st.cfg.bar.above(*i)).collect();
        let work = top.iter().find(|x| x.0 == Island::Activity).map(|x| x.1);
        let previous = self.s.as_ref().map_or(0., |s| s.rect.w + s.rect.h) + self.pins.iter().map(|(_, s)| s.rect.w + s.rect.h).sum::<f32>();
        let spring = self.motion.top_row(previous, top.iter().map(|(_, r)| r.w + r.h).sum());
        let cx = Cx { gfx: &self.gfx, st: &self.st, motion: self.motion, ctx, scale: SCALE, lens: &self.lens };
        let seed = layout::seed(ctx.w, self.pins.iter().map(|x| x.1.rect), SCALE);
        let size = (W * SCALE, H * SCALE);
        let kids = self.root.Children()?;
        for &(i, r) in top.iter().filter(|x| x.0 != Island::Activity) {
            if let Some((_, s)) = self.pins.iter_mut().find(|x| x.0 == i) {
                let target = if quota && i == Island::Ai { what.clone() } else { What::Island(i) };
                s.update(&cx, &target, r, dirty, spring)?;
            } else {
                let pin = Surface::new(&cx, &self.glass, size, &What::Island(i), r, (0.5, 0.0))?;
                kids.InsertAtTop(&pin.glass.root)?;
                pin.glass.show()?;
                self.pins.push((i, pin));
            }
        }
        if let Some(r) = work {
            if let Some(s) = &mut self.s {
                s.update(&cx, &activity, r, dirty, spring)?;
            } else if let Some(mut s) = self.retiring.take() {
                s.unfold(self.motion, spring)?;
                s.update(&cx, &activity, r, dirty, spring)?;
                self.s = Some(s);
            } else {
                let s = Surface::new(&cx, &self.glass, size, &activity, r, (0.5, 0.0))?;
                let c = Carrier::new(&self.gfx, &s.glass, -54.0 * SCALE, true, true)?;
                kids.InsertAtTop(&c.visual)?;
                self.carrier = Some(c);
                if self.pins.is_empty() || self.what == what && dirty == topic::ALL {
                    s.glass.show()?;
                } else {
                    let target = s.glass.target();
                    s.arrive(self.motion, spring, seed.rect.w)?;
                    s.glass.move_to(seed, None)?;
                    s.glass.move_to(target, spring)?;
                    s.glass.pop_in(target.rect.center_point(), self.motion.popover())?;
                }
                self.s = Some(s);
            }
        } else if let Some(s) = self.s.take() {
            s.fold(layout::seed(ctx.w, self.pins.iter().map(|x| x.1.rect), SCALE), spring, self.motion)?;
            self.retiring = Some(s);
        }
        self.what = what;
        Ok(())
    }
    fn go(&mut self, what: What, dirty: u32) -> Result<()> {
        if self.st.cfg.bar.dual() && matches!(what, What::Island(Island::Activity) | What::Widget(Island::Activity | Island::Ai)) {
            return self.go_top(what, dirty);
        }
        let r = self.place(&what);
        self.what = what.clone();
        let m = self.motion;
        if self.s.is_none() {
            let cx = Cx { gfx: &self.gfx, st: &self.st, motion: m, ctx: Self::ctx(), scale: SCALE, lens: &self.lens };
            let s = Surface::new(&cx, &self.glass, (W * SCALE, H * SCALE), &what, r, (0.5, if self.st.cfg.bar.dual() { 0.0 } else { 1.0 }))?;
            self.root.Children()?.InsertAtTop(&s.glass.root)?;
            s.glass.show()?;
            self.s = Some(s);
            return Ok(());
        }
        self.with(|cx, s| {
            let spring = if r.w <= s.rect.w && r.h <= s.rect.h { m.retreat() } else { m.panel() };
            s.update(cx, &what, r, dirty, spring)
        })
    }
    /// A screenshot has been taken: its picture flies into the pill, as in the shell.
    fn shoot(&mut self) -> Result<()> {
        let id = self.st.stash.items.iter().find(|i| i.shot()).map_or(0, |i| i.id);
        self.st.shot = Some(Shot { id, until: Instant::now() + Duration::from_secs(60), away: true });
        self.update(topic::PILL)?;
        let picture = self.st.stash.get(id).and_then(|i| i.face()).and_then(|p| self.st.icon(&format!("{}{p}", crate::icons::BIG)));
        let (Some(b), Some(place), Some(s)) = (picture, views::bar::shot_place(&self.st), &self.s) else { return Ok(()) };
        let to = px(place.offset(s.rect.x, s.rect.y), SCALE);
        let w = 230.0 * SCALE;
        let v = play::fly(&self.gfx, &b, SCALE, rect(440.0 * SCALE, 150.0 * SCALE, w, w * to.h / to.w), to, views::bar::SHOT_ROUND * SCALE, true, self.motion.flight())?;
        self.root.Children()?.InsertAtTop(&v)?;
        self.shot = Some(v);
        Ok(())
    }
    fn land(&mut self) -> Result<()> {
        if let Some(v) = self.shot.take() {
            self.root.Children()?.Remove(&v)?;
        }
        if let Some(s) = &mut self.st.shot {
            s.away = false;
        }
        self.update(topic::PILL)?;
        let s = self.s.as_ref().unwrap();
        s.glass.press(true, None)?;
        s.glass.press(false, self.motion.bounce())
    }
    /// A conversation comes to its end, as in the shell.
    fn finish(&mut self, root: u64, kind: Kind) -> Result<()> {
        let now = smooth_core::activity::now();
        let Some(client) = self.st.activity.rows.iter().find(|r| r.id == root).map(|r| r.client) else { return Ok(()) };
        self.st.activity.apply(Event::new(client, root, kind, now), false, now);
        for f in std::mem::take(&mut self.st.activity.finished) {
            self.st.work.finish(&f, views::activity::over(&f), true, Instant::now(), true);
        }
        self.next_card()
    }
    /// The card that is shown has had its time.
    fn next_card(&mut self) -> Result<()> {
        if let Some(key) = self.st.work.current().map(|m| m.key) {
            self.st.work.hide(key);
        }
        self.st.work.advance(Instant::now(), Duration::from_secs(6), false, false);
        self.update(topic::ACTIVITY)?;
        if let (Some((_, client)), Some(s)) = (views::activity::done(&self.st), &self.s) {
            let badge = px(views::activity::badge_place(s.rect), SCALE);
            let ink = views::activity::ink(client, self.st.pal.dark);
            let mut light = Tuck::done(&self.gfx, &s.glass, badge, SCALE, &ink, px(s.rect, SCALE), self.motion)?;
            if self.st.cfg.ai.completion_light {
                light.edges(&self.gfx, &self.root, (W * SCALE, H * SCALE), SCALE, &ink, self.motion)?;
            }
            self.light = Some(light);
        }
        Ok(())
    }
    fn hover(&mut self, label: &str) -> Result<()> {
        let label = label.to_string();
        self.with(|cx, s| {
            let p = s.page.order().into_iter().find(|p| s.page.spot(*p).is_some_and(|x| x.label.contains(&label)));
            s.page.hover(cx, p)
        })
    }
    fn focus(&mut self, n: usize) -> Result<()> {
        self.with(|cx, s| {
            let p: Option<Place> = s.page.order().get(n).copied();
            s.page.focus(cx, &s.what.clone(), p)
        })
    }
    fn scroll(&mut self, by: f32) -> Result<()> {
        self.with(|cx, s| s.page.scroll(cx, &s.what.clone(), by).map(|_| ()))
    }
    fn theme(&mut self, dark: bool, accent: u32) -> Result<()> {
        self.st.pal = Palette::new(dark, rgb(accent), self.st.cfg.look.tint);
        let glass = GlassStyle::new(&self.gfx, Backdrop::Solid, SCALE, 0.64)?;
        self.with(|cx, s| s.redo(cx, &glass))?;
        self.glass = glass;
        self.update(topic::ALL)
    }
    /// Get the pictures that were asked for.
    fn icons(&mut self) -> bool {
        let keys: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
        for key in &keys {
            let icon = crate::icons::load(key, None).map(|p| Bitmap::new(p.w, p.h, p.bgra));
            self.st.icons.borrow_mut().insert(key.clone(), icon);
        }
        !keys.is_empty()
    }
}

fn files(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| format!(r"D:\Project\{n}")).collect()
}

/// What is shown at first, how the state is prepared, and what happens then.
fn scene(name: &str) -> Option<(What, Step, Vec<Step>)> {
    use crate::state::Page as P;
    Some(match name {
        "shelf" => (
            shelf::PANEL,
            |s| {
                s.st.shelf.add(files(&["motion-study.mp4", "research.pdf", "capture.png"]));
                Ok(())
            },
            vec![
                |s| {
                    s.st.shelf.add(files(&["notes.txt"]));
                    s.update(topic::SHELF)
                },
                |s| s.hover("research"),
                |s| {
                    s.st.shelf.toggle(1);
                    s.update(topic::SHELF)
                },
                |s| {
                    s.st.shelf.over = Some(1);
                    s.update(topic::SHELF)
                },
                |s| {
                    s.st.shelf.over = None;
                    s.st.shelf.add(files(&["budget.xlsx", "talk.pptx", "poster.svg"]));
                    s.update(topic::SHELF)
                },
                |s| s.scroll(120.0),
                |s| {
                    s.st.shelf = Default::default();
                    s.update(topic::SHELF)
                },
            ],
        ),
        "chip" => (
            What::Island(Island::Shelf),
            |_| Ok(()),
            vec![
                |s| {
                    s.st.shelf.over = Some(1);
                    s.update(topic::SHELF)
                },
                |s| {
                    s.st.shelf.over = None;
                    s.st.shelf.add(files(&["notes.txt"]));
                    s.update(topic::SHELF)
                },
                |s| {
                    s.st.shelf.add(files(&["budget.xlsx", "talk.pptx"]));
                    s.update(topic::SHELF)
                },
                |s| s.go(shelf::PANEL, topic::SHELF),
                |s| s.go(What::Island(Island::Shelf), topic::SHELF),
            ],
        ),
        "look" => (
            What::Settings(P::Look),
            |_| Ok(()),
            vec![
                |s| {
                    s.st.cfg.look.style = smooth_core::config::MotionStyle::Calm;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.cfg.look.tint = 0.3;
                    s.update(topic::VIEW)
                },
                |s| s.scroll(200.0),
                |s| s.go(What::Settings(P::Bar), topic::VIEW),
                |s| {
                    s.st.cfg.bar.magnify = !s.st.cfg.bar.magnify;
                    s.st.cfg.bar.floating_panels = !s.st.cfg.bar.floating_panels;
                    s.update(topic::VIEW)
                },
                |s| s.scroll(1500.0),
            ],
        ),
        "theme" => (What::Home, |_| Ok(()), vec![|s| s.theme(false, 0xd05a7a), |s| s.theme(true, 0x7aa2f7), |s| s.theme(true, 0xf0a35e)]),
        "home" => (
            What::Home,
            |s| {
                s.st.track = None;
                s.st.timer = None;
                s.st.tab = Tab::Todo;
                Ok(())
            },
            vec![
                |s| {
                    s.st.track = render::demo(true, None, None).track;
                    s.update(topic::MEDIA)
                },
                |s| {
                    let mut t = s.st.todos[0].clone();
                    t.text = "Water the plants".into();
                    s.st.todos.insert(0, t);
                    s.update(topic::LISTS)
                },
                |s| {
                    s.st.todos.remove(1);
                    s.update(topic::LISTS)
                },
                |s| {
                    s.st.track = None;
                    s.update(topic::MEDIA)
                },
                |s| {
                    s.st.tab = Tab::Notes;
                    s.update(topic::VIEW)
                },
                |s| {
                    if !s.st.notes.is_empty() {
                        s.st.notes.remove(0);
                    }
                    s.update(topic::NOTES)
                },
                |s| {
                    s.st.month = true;
                    s.update(topic::VIEW)
                },
            ],
        ),
        "quick" => (
            What::Quick(Quick::Main),
            |_| Ok(()),
            vec![
                |s| {
                    s.st.sound.volume = 0.2;
                    s.update(topic::SOUND)
                },
                |s| {
                    s.st.sound.volume = 0.9;
                    s.update(topic::SOUND)
                },
                |s| {
                    s.st.sound.muted = true;
                    s.update(topic::SOUND)
                },
                |s| {
                    s.st.mixer = true;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.mixer = false;
                    s.update(topic::VIEW)
                },
                |s| s.go(What::Quick(Quick::Wifi), topic::VIEW),
                |s| s.go(What::Quick(Quick::Main), topic::VIEW),
            ],
        ),
        "ai-alert" => (
            What::Island(Island::Activity),
            |s| {
                s.st.cfg.bar.top_island = true;
                render::work(&mut s.st);
                Ok(())
            },
            vec![
                |s| {
                    render::sample_alert(&mut s.st);
                    s.update(topic::ACTIVITY)
                },
                |s| s.go(crate::views::activity::PANEL, topic::ALL),
                |s| {
                    s.st.work.history = true;
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.work.empty();
                    s.st.activity.expanded = None;
                    let ids = s.st.activity.groups().map(|g| g[0].project).collect::<Vec<_>>();
                    for id in ids {
                        s.st.activity.toggle_group(id);
                    }
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    let id = s.st.activity.rows[0].project;
                    s.st.activity.toggle_group(id);
                    s.update(topic::ACTIVITY)
                },
                |s| s.go(What::Island(Island::Activity), topic::ALL),
            ],
        ),
        "compact" | "reverse" => (
            What::Island(Island::Activity),
            |s| {
                s.st.cfg.bar.top_island = true;
                s.st.cfg.bar.top_pins = vec![Island::Cpu, Island::Ai];
                s.st.cfg.ai.detail = smooth_core::config::Detail::Rings;
                Ok(())
            },
            vec![
                |s| {
                    render::top_demo(&mut s.st, "top-start");
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.activity.notice = None;
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    render::top_demo(&mut s.st, "top-wait");
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.activity.notice = None;
                    s.update(topic::ACTIVITY)
                },
                |s| s.go(crate::views::activity::PANEL, topic::ALL),
                |s| s.go(What::Island(Island::Activity), topic::ALL),
                |s| {
                    render::sample_alert(&mut s.st);
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.work.empty();
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.activity = Default::default();
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    render::top_demo(&mut s.st, "top-one");
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.activity = Default::default();
                    s.update(topic::ACTIVITY)
                },
            ],
        ),
        "quota-hover" => (
            What::Island(Island::Activity),
            |s| {
                s.st.cfg.bar.top_island = true;
                s.st.cfg.bar.top_pins = vec![Island::Ai];
                s.st.cfg.ai.detail = smooth_core::config::Detail::Rings;
                render::sample_quota(&mut s.st);
                render::top_demo(&mut s.st, "top-six");
                Ok(())
            },
            vec![
                |s| s.go(What::Widget(Island::Ai), topic::ALL),
                |s| s.go(What::Island(Island::Activity), topic::ALL),
                |s| s.go(What::Widget(Island::Ai), topic::ALL),
                |s| s.go(What::Island(Island::Activity), topic::ALL),
                |s| s.go(What::Widget(Island::Ai), topic::ALL),
                |s| s.go(What::Island(Island::Activity), topic::ALL),
            ],
        ),
        "edge" => (
            What::Island(Island::Activity),
            |s| {
                s.st.cfg.bar.top_island = true;
                s.st.cfg.ai.completion_light = true;
                s.st.cfg.bar.top_pins = vec![Island::Ai];
                s.st.cfg.ai.detail = smooth_core::config::Detail::Rings;
                render::top_demo(&mut s.st, "top-start");
                s.st.activity.notice = None;
                Ok(())
            },
            vec![|s| s.finish(101, Kind::Stop), |s| s.next_card(), |s| s.finish(100, Kind::Stop), |s| s.next_card(), |s| s.finish(105, Kind::Stop), |s| s.next_card()],
        ),
        "done" => (
            What::Island(Island::Activity),
            |s| {
                s.st.cfg.bar.top_island = true;
                s.st.cfg.bar.top_pins = vec![Island::Cpu, Island::Ai];
                s.st.cfg.ai.detail = smooth_core::config::Detail::Rings;
                render::top_demo(&mut s.st, "top-start");
                s.st.activity.notice = None;
                Ok(())
            },
            vec![
                |s| s.finish(101, Kind::Stop),
                |s| {
                    // What the program says itself comes a moment later, on the same card.
                    let n = smooth_platform::notify::Note {
                        id: 1,
                        app: "Claude".into(),
                        aumid: "Claude".into(),
                        title: "多屏布局检查完成".into(),
                        body: "两个显示器的布局均已通过检查".into(),
                        at: 0,
                        face: None,
                        link: None,
                    };
                    s.st.work.tell(Client::Claude, &n, Instant::now());
                    s.update(topic::ACTIVITY)
                },
                |s| s.next_card(),
                |s| s.finish(100, Kind::Stop),
                |s| s.finish(105, Kind::Stop),
                |s| s.finish(103, Kind::Failed),
                |s| {
                    // Nothing goes on any more.
                    s.st.activity = Default::default();
                    s.next_card()
                },
            ],
        ),
        "top-island" => (
            What::Island(Island::Activity),
            |s| {
                s.st.cfg.bar.top_island = true;
                Ok(())
            },
            vec![
                |s| {
                    render::work(&mut s.st);
                    s.update(topic::ACTIVITY)
                },
                |s| s.go(crate::views::activity::PANEL, topic::ALL),
                |s| {
                    s.st.activity.expanded = Some((smooth_core::activity::Client::Codex, 1));
                    s.update(topic::ACTIVITY)
                },
                |s| s.go(What::Island(Island::Activity), topic::ALL),
                |s| {
                    s.st.activity = Default::default();
                    s.update(topic::ACTIVITY)
                },
            ],
        ),
        "lights" => (
            What::Island(Island::Activity),
            |s| {
                render::work(&mut s.st);
                Ok(())
            },
            vec![
                |s| s.go(crate::views::activity::PANEL, topic::ALL),
                |s| {
                    s.st.activity.expanded = Some((smooth_core::activity::Client::Codex, 1));
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.activity.expanded = Some((smooth_core::activity::Client::Antigravity, 3));
                    s.update(topic::ACTIVITY)
                },
                |s| s.go(What::Island(Island::Activity), topic::ALL),
            ],
        ),
        "work" => (
            crate::views::activity::PANEL,
            |s| {
                render::work(&mut s.st);
                Ok(())
            },
            vec![
                |s| {
                    s.st.activity.expanded = Some((smooth_core::activity::Client::Codex, 1));
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.activity.expanded = Some((smooth_core::activity::Client::Antigravity, 3));
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.activity.rows.remove(0);
                    s.update(topic::ACTIVITY)
                },
                |s| {
                    s.st.activity.rows.clear();
                    s.update(topic::ACTIVITY)
                },
            ],
        ),
        "top" => (
            What::Widget(Island::Memory),
            |_| Ok(()),
            vec![
                |s| {
                    s.st.top.swap(0, 1);
                    s.st.stats.mem_used /= 2;
                    s.update(topic::STATS)
                },
                |s| {
                    let p = s.st.top.remove(4);
                    s.st.top.insert(1, p);
                    s.update(topic::STATS)
                },
                |s| {
                    s.st.top[2].exe = r"C:\Windows\regedit.exe".into();
                    s.update(topic::STATS)
                },
                |s| s.go(What::Widget(Island::Network), topic::VIEW),
                |s| s.go(What::Widget(Island::ScreenTime), topic::VIEW),
                |s| {
                    s.st.screen_day = -2;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.screen_day = -9;
                    s.update(topic::VIEW)
                },
            ],
        ),
        "welcome" => (What::Welcome(0), |_| Ok(()), vec![|s| s.go(What::Welcome(1), topic::VIEW), |s| s.go(What::Welcome(2), topic::VIEW), |s| s.go(What::Welcome(1), topic::VIEW)]),
        "switcher" => (
            What::Switcher,
            |s| {
                s.st.switch.truncate(6);
                Ok(())
            },
            vec![
                |s| {
                    s.st.selected = 4;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.switch.remove(1);
                    s.st.selected = 1;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.switch.truncate(2);
                    s.st.field = Some(Field::Filter);
                    s.st.drafts.insert(Field::Filter, smooth_core::edit::TextBox::new("pic"));
                    s.update(topic::VIEW | topic::EDIT)
                },
            ],
        ),
        "status" => (
            What::Island(Island::Status),
            |_| Ok(()),
            vec![
                |s| {
                    s.st.in_use.microphone = vec!["MSEdge".into()];
                    s.update(topic::PRIVACY)
                },
                |s| {
                    s.st.now += 60;
                    s.st.sound.muted = true;
                    s.update(topic::CLOCK | topic::SOUND)
                },
                |s| {
                    s.st.in_use.microphone.clear();
                    s.st.weather = None;
                    s.update(topic::PRIVACY | topic::WEATHER)
                },
            ],
        ),
        "rows" => (
            What::Settings(P::Bar),
            |_| Ok(()),
            vec![
                |s| {
                    s.st.cfg.bar.all_screens = !s.st.cfg.bar.all_screens;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.cfg.bar.hide = smooth_core::config::Hide::Always;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.cfg.bar.all_screens = !s.st.cfg.bar.all_screens;
                    s.st.cfg.bar.hide = smooth_core::config::Hide::Never;
                    s.update(topic::VIEW)
                },
                |s| s.go(What::Settings(P::Look), topic::VIEW),
                |s| {
                    s.st.cfg.look.accent = "#fb7185".into();
                    s.update(topic::VIEW)
                },
            ],
        ),
        "live" => (What::Switcher, |_| Ok(()), vec![]),
        "task" => (
            What::Island(Island::Activity),
            |s| {
                s.st.cfg.bar.top_island = true;
                s.st.cfg.bar.top_pins = vec![Island::Cpu, Island::Ai];
                s.st.cfg.ai.detail = smooth_core::config::Detail::Rings;
                Ok(())
            },
            vec![],
        ),
        "shot" => (
            What::Island(Island::Pill),
            |s| {
                render::pick(&mut s.st, "pill-shot");
                s.st.shot = None;
                // Reading the picture is not part of the flight.
                if let Some(p) = s.st.stash.items.iter().find(|i| i.shot()).and_then(|i| i.face()) {
                    s.st.wanted.borrow_mut().insert(format!("{}{p}", crate::icons::BIG));
                }
                s.icons();
                Ok(())
            },
            vec![|s| s.shoot(), |s| s.land()],
        ),
        "clips" => (
            What::Clips,
            |s| {
                render::pick(&mut s.st, "clips");
                s.st.selected = 0;
                Ok(())
            },
            vec![
                |s| {
                    s.st.selected = 1;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.selected = 4;
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.selected = 0;
                    s.st.clips.remove(2);
                    s.update(topic::LISTS)
                },
                |s| {
                    s.st.sort = smooth_core::stash::Sort::Pictures;
                    s.st.clips = s.st.stash.find("", s.st.sort);
                    s.update(topic::VIEW)
                },
                |s| {
                    s.st.clips.remove(1);
                    s.update(topic::LISTS)
                },
            ],
        ),
        "start" => (
            What::Start,
            |_| Ok(()),
            vec![
                |s| type_in(s, "n"),
                |s| type_in(s, "no"),
                |s| type_in(s, "note"),
                |s| {
                    s.st.selected = 1;
                    s.update(topic::VIEW)
                },
                |s| type_in(s, ""),
                |s| {
                    let mut pins = views::start::pinned(&s.st);
                    pins.push("Notes".into());
                    s.st.cfg.bar.start_pins = Some(pins);
                    s.update(topic::VIEW)
                },
            ],
        ),
        "pointer" => (What::Settings(P::Bar), |_| Ok(()), vec![|s| s.focus(2), |s| s.focus(3), |s| s.focus(4), |s| s.focus(14), |s| s.focus(15), |s| s.focus(1000)]),
        "pill" => (
            What::Island(Island::Pill),
            |s| {
                (s.st.shot, s.st.code, s.st.toast) = (None, None, None);
                Ok(())
            },
            vec![
                |s| {
                    s.st.levels = [0.9, 0.4, 0.7, 0.2, 0.6];
                    if let Some(t) = &mut s.st.track {
                        t.title = "Another Song With a Longer Name".into();
                    }
                    s.update(topic::MEDIA)
                },
                |s| {
                    s.st.volume_until = Some(Instant::now() + Duration::from_secs(9));
                    s.update(topic::SOUND | topic::PILL)
                },
                |s| {
                    s.st.sound.volume = 0.15;
                    s.update(topic::SOUND)
                },
                |s| {
                    s.st.volume_until = None;
                    s.st.track = None;
                    s.update(topic::PILL | topic::MEDIA)
                },
                |s| s.go(What::Home, topic::VIEW),
                |s| s.go(What::Island(Island::Pill), topic::VIEW),
            ],
        ),
        _ => return None,
    })
}

fn type_in(s: &mut Stage, text: &str) -> Result<()> {
    s.st.field = Some(Field::Search);
    s.st.drafts.insert(Field::Search, smooth_core::edit::TextBox::new(text));
    s.st.selected = 0;
    s.st.results = if text.is_empty() { vec![] } else { crate::search::results(&s.st, text) };
    s.update(topic::EDIT | topic::SEARCH)
}

/// `scene out.film [zh-cn] [light]`
pub fn run(args: &[String]) -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        smooth_core::i18n::set_language(args.iter().find(|a| smooth_core::i18n::find(a).is_some()).map_or("en", |a| a.as_str()));
        let name = args.first().map_or("", String::as_str);
        let Some((what, prepare, steps)) = scene(name) else {
            eprintln!("no such scene: {name}");
            std::process::exit(2);
        };
        let gfx = Gfx::new()?;
        gfx.shared.set_locale(smooth_core::i18n::tag());
        let root = gfx.compositor.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: W * SCALE, Y: H * SCALE })?;
        let floor = gfx.layer()?;
        floor.paint(W, H, SCALE, |p| {
            p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x173b49)), (0.6, rgb(0x344879)), (1.0, rgb(0x765783))], true);
        })?;
        root.Children()?.InsertAtTop(&floor.visual)?;
        let mut st = render::demo(!args.iter().any(|a| a == "light"), None, Some(rgb(0x7aa2f7)));
        st.monitor = 1;
        let glass = GlassStyle::new(&gfx, Backdrop::Solid, SCALE, 0.64)?;
        let mut stage = Stage {
            lens: Lens::new(&gfx)?,
            glass,
            st,
            motion: Motion { style: Style::Pro, ..Default::default() },
            root,
            what: what.clone(),
            s: None,
            pins: vec![],
            retiring: None,
            carrier: None,
            shot: None,
            light: None,
            gfx,
        };
        prepare(&mut stage)?;
        stage.go(what, topic::ALL)?;
        for _ in 0..3 {
            if stage.icons() {
                stage.update(topic::ALL)?;
            }
        }
        let mut out = std::io::BufWriter::new(std::fs::File::create(args.get(1).map_or("out.film", String::as_str)).map_err(|e| Error::new(HRESULT(0x8000_4005u32 as i32), e.to_string()))?);
        let (w, h) = ((W * SCALE) as u32, (H * SCALE) as u32);
        let _ = out.write_all(&[w.to_le_bytes(), h.to_le_bytes()].concat());
        match name {
            "live" => return live::run(stage, &mut out),
            "task" => return live::task(stage, &floor, &mut out),
            _ => {}
        }
        let film = Film::new(&stage.root)?;
        let mut tick = |stage: &mut Stage, time: u64, step: u32| -> Result<()> {
            let shots = film.roll(Duration::from_millis(time), |_| {
                let now = Instant::now();
                for (_, pin) in &mut stage.pins {
                    pin.tick(now);
                }
                if let Some(s) = &mut stage.s {
                    s.tick(now);
                }
                if stage.light.as_mut().is_some_and(|t| t.tick(now, stage.carrier.as_ref()).is_none()) {
                    stage.light = None;
                }
                if let Some(s) = &mut stage.retiring {
                    s.tick(now);
                    if !s.glass.leaving() {
                        if let Some(c) = stage.carrier.take() {
                            stage.root.Children()?.Remove(&c.visual)?;
                        }
                        stage.retiring = None;
                    }
                }
                Ok(())
            })?;
            for s in shots {
                let _ = out.write_all(&step.to_le_bytes());
                let _ = out.write_all(&s.at.to_le_bytes());
                let _ = out.write_all(&s.bgra);
            }
            Ok(())
        };
        tick(&mut stage, if matches!(name, "lights" | "top-island" | "ai-alert") { 2000 } else { 700 }, 0)?;
        for (i, step) in steps.into_iter().enumerate() {
            let since = Instant::now();
            step(&mut stage)?;
            eprintln!("step {} took {:.1} ms", i + 1, since.elapsed().as_secs_f32() * 1000.0);
            let time = match name {
                "reverse" if i != 10 => {
                    if i == 8 {
                        65
                    } else {
                        110
                    }
                }
                "shot" if i == 0 => 560,
                "compact" | "reverse" => 875,
                "quota-hover" => [2000, 900, 125, 115, 1350, 900][i],
                "edge" => [2050, 620, 2050, 620, 2050, 850][i],
                "done" => [2300, 900, 700, 1900, 1900, 1900, 700][i],
                "lights" | "top-island" | "ai-alert" => 1500,
                _ => 620,
            };
            tick(&mut stage, time, i as u32 + 1)?;
        }
    }
    Ok(())
}

/// Live pictures of windows only exist in a window of our own. This one stays away from the main
/// screen, takes neither the focus nor clicks, and is filmed from the screen itself.
mod live {
    use super::*;
    use smooth_compose::thumbs::Way;
    use smooth_compose::{tuck, Layer, Thumbs};
    use smooth_platform::wins::Win;
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::UI::Composition::Desktop::DesktopWindowTarget;

    const QUIET: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);
    const GLASS: WINDOW_EX_STYLE = WINDOW_EX_STYLE(QUIET.0 | WS_EX_TOPMOST.0 | WS_EX_NOREDIRECTIONBITMAP.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0);

    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, list: LPARAM) -> BOOL {
        unsafe { (*(list.0 as *mut Vec<RECT>)).push(*r) };
        true.into()
    }
    /// A window to take pictures of: a colour of its own and a grid, so that every shift shows.
    unsafe extern "system" fn paint(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe {
            if m == WM_PAINT {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let mut r = RECT::default();
                let _ = GetClientRect(h, &mut r);
                let n = GetWindowLongPtrW(h, GWLP_USERDATA) as u32;
                let back = CreateSolidBrush(COLORREF([0x3f6fd9, 0x57a639, 0xc97b2f, 0x9a4fc4, 0x2fa7a0, 0xb04a6e][n as usize % 6]));
                FillRect(dc, &r, back);
                let line = CreateSolidBrush(COLORREF(0xf4f4f4));
                for x in (0..r.right).step_by(60) {
                    FillRect(dc, &RECT { left: x, right: x + 4, ..r }, line);
                }
                for y in (0..r.bottom).step_by(60) {
                    FillRect(dc, &RECT { top: y, bottom: y + 4, ..r }, line);
                }
                let _ = DeleteObject(back.into());
                let _ = DeleteObject(line.into());
                let _ = EndPaint(h, &ps);
                return LRESULT(0);
            }
            DefWindowProcW(h, m, w, l)
        }
    }
    struct Screen {
        dc: HDC,
        copy: HDC,
        bits: *mut u8,
        at: (i32, i32),
    }
    impl Screen {
        fn new(at: (i32, i32)) -> Result<Screen> {
            unsafe {
                let dc = GetDC(None);
                let copy = CreateCompatibleDC(Some(dc));
                let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: W as i32, biHeight: -(H as i32), biPlanes: 1, biBitCount: 32, ..Default::default() };
                let mut bits = std::ptr::null_mut();
                let map = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
                SelectObject(copy, map.into());
                Ok(Screen { dc, copy, bits: bits as _, at })
            }
        }
        fn shot(&self) -> Result<Vec<u8>> {
            unsafe {
                BitBlt(self.copy, 0, 0, W as i32, H as i32, Some(self.dc), self.at.0, self.at.1, SRCCOPY)?;
                let _ = GdiFlush();
                Ok(std::slice::from_raw_parts(self.bits, W as usize * H as usize * 4).to_vec())
            }
        }
    }
    /// The only place where a test may show something, this far from the top.
    fn corner(down: i32) -> (i32, i32) {
        let mut list: Vec<RECT> = vec![];
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize)) };
        let Some(m) = list.iter().find(|r| (r.left, r.top) != (0, 0) && r.bottom - r.top > r.right - r.left) else {
            eprintln!("no upright second screen");
            std::process::exit(3);
        };
        (m.left + 24, m.top + down)
    }
    /// A window that shows these visuals and is in nobody's way.
    fn open(gfx: &Gfx, root: &ContainerVisual, style: WINDOW_EX_STYLE, (x, y): (i32, i32), (w, h): (f32, f32)) -> Result<(HWND, DesktopWindowTarget)> {
        unsafe {
            let hi = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(paint), hInstance: hi.into(), lpszClassName: w!("SmoothProSample"), ..Default::default() });
            let win = CreateWindowExW(style | WS_EX_NOREDIRECTIONBITMAP, w!("SmoothProSample"), w!("Smooth Pro"), WS_POPUP, x, y, w as i32, h as i32, None, None, Some(hi.into()), None)?;
            if style.contains(WS_EX_LAYERED) {
                SetLayeredWindowAttributes(win, COLORREF(0), 255, LWA_ALPHA)?;
            }
            let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(win, false)?;
            target.SetRoot(root)?;
            Ok((win, target))
        }
    }
    /// A task begins in a window, and its card goes into the island. Then another one, whose island is
    /// gone before it gets there. Put together from the parts the overlay uses.
    pub fn task(mut stage: Stage, floor: &Layer, out: &mut impl Write) -> Result<()> {
        let at = corner(150);
        let c = stage.gfx.compositor.clone();
        let (wall, sample) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        stage.root.Children()?.Remove(&floor.visual)?;
        wall.Children()?.InsertAtTop(&floor.visual)?;
        let page = stage.gfx.layer()?;
        page.paint(SAMPLE.w, SAMPLE.h, SCALE, |p| sample_window(p))?;
        sample.Children()?.InsertAtTop(&page.visual)?;
        let under = c.CreateContainerVisual()?;
        stage.root.Children()?.InsertAtBottom(&under)?;
        let on = QUIET | WS_EX_TOPMOST;
        let (back, _a) = open(&stage.gfx, &wall, on, at, (W, H))?;
        let (source, _b) = open(&stage.gfx, &sample, on, (at.0 + SAMPLE.x as i32, at.1 + SAMPLE.y as i32), (SAMPLE.w, SAMPLE.h))?;
        let (win, _c) = open(&stage.gfx, &stage.root, GLASS, at, (W, H))?;
        for w in [back, source, win] {
            let _ = unsafe { ShowWindow(w, SW_SHOWNOACTIVATE) };
        }
        let (mut thumbs, screen, m) = (Thumbs::new(win.0 as isize), Screen::new(at)?, stage.motion);
        let mut light: Option<Tuck> = None;
        let mut fading = vec![];
        let begun = Instant::now();
        for (step, time) in [(0u32, 500u64), (1, 1700), (2, 420), (3, 500)] {
            let since = Instant::now();
            if step == 1 {
                render::top_demo(&mut stage.st, "top-start");
                stage.update(topic::ACTIVITY)?;
            }
            if let (1 | 2, Some(client), Some(s), Some(c)) = (step, views::activity::launch_client(&stage.st), &stage.s, &stage.carrier) {
                let (r, sign) = (px(s.rect, SCALE), px(views::activity::sign_place(s.rect), SCALE));
                let way = tuck::Route::new(px(SAMPLE, SCALE), (W * SCALE, H * SCALE), sign, SCALE, Tuck::push(c, r, sign, m)).unwrap();
                let ink = views::activity::ink(client, stage.st.pal.dark);
                light = Some(Tuck::new(&stage.gfx, &s.glass, &under, &way, &ink, r, m)?);
                let ready = since.elapsed();
                let flies = thumbs.fly(&stage.gfx, source.0 as isize, &way, &ink, m.task_flight());
                eprintln!("card: {flies}, light after {:.1} ms, card after {:.1} ms", ready.as_secs_f32() * 1000.0, since.elapsed().as_secs_f32() * 1000.0);
            }
            if step == 3 {
                thumbs.let_go(m.popover());
                fading.extend(light.take().into_iter().flat_map(|t| t.fade(m.popover())));
                stage.st.activity = Default::default();
                stage.update(topic::ACTIVITY)?;
            }
            while since.elapsed() < Duration::from_millis(time) {
                smooth_compose::film::pump();
                let now = Instant::now();
                for s in stage.pins.iter_mut().map(|p| &mut p.1).chain(&mut stage.s).chain(&mut stage.retiring) {
                    s.tick(now);
                }
                if light.as_mut().is_some_and(|t| t.tick(now, stage.carrier.as_ref()).is_none()) {
                    light = None;
                }
                thumbs.tick(now);
                let _ = unsafe { DwmFlush() };
                let bits = screen.shot()?;
                let _ = out.write_all(&step.to_le_bytes());
                let _ = out.write_all(&(begun.elapsed().as_secs_f64() * 1000.0).to_le_bytes());
                let _ = out.write_all(&bits);
            }
        }
        drop(thumbs);
        for w in [win, source, back] {
            let _ = unsafe { DestroyWindow(w) };
        }
        Ok(())
    }
    pub fn run(mut stage: Stage, out: &mut impl Write) -> Result<()> {
        unsafe {
            let at = corner(48);
            let hi = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(paint), hInstance: hi.into(), lpszClassName: w!("SmoothProSample"), ..Default::default() });
            let mut wins = vec![];
            for n in 0..6 {
                let (w, h) = [(640, 400), (500, 480), (660, 330)][n % 3];
                let win = CreateWindowExW(QUIET, w!("SmoothProSample"), w!("Sample"), WS_POPUP, at.0 + 8 * n as i32, at.1 + 8 * n as i32, w, h, None, None, Some(hi.into()), None)?;
                SetWindowLongPtrW(win, GWLP_USERDATA, n as isize);
                let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                let _ = UpdateWindow(win);
                wins.push(win);
            }
            let (win, _target) = open(&stage.gfx, &stage.root, GLASS, at, (W, H))?;
            stage.st.wins = wins
                .iter()
                .enumerate()
                .map(|(n, h)| Win { hwnd: h.0 as isize, title: format!("Window {}", n + 1), aumid: String::new(), exe: String::new(), pid: 1, minimized: false, monitor: 1 })
                .collect();
            let ids: Vec<isize> = wins.iter().map(|h| h.0 as isize).collect();
            stage.st.switch = ids.clone();
            stage.st.selected = 0;
            stage.go(What::Switcher, topic::ALL)?;
            let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
            let mut thumbs = Thumbs::new(win.0 as isize);
            let screen = Screen::new(at)?;
            let m = stage.motion;
            let act = |stage: &mut Stage, thumbs: &mut Thumbs, step: usize| -> Result<()> {
                match step {
                    1 => stage.st.switch.truncate(4),
                    2 => {
                        stage.st.switch.remove(0);
                    }
                    3 => stage.st.switch = ids.clone(),
                    // In the middle of the last one.
                    4 => stage.st.switch.truncate(2),
                    5 => {
                        thumbs.hide(m.content_out().mul_f32(0.8));
                        return Ok(());
                    }
                    _ => {}
                }
                if step > 0 {
                    stage.update(topic::VIEW)?;
                }
                let s = stage.s.as_ref().unwrap();
                let list: Vec<(isize, Rect)> = s.page.out.thumbs.iter().map(|(h, r)| (*h, crate::surface::px(r.offset(s.rect.x, s.rect.y), SCALE))).collect();
                let after = if thumbs.any(&list) { m.popover().mul_f32(0.7) } else { m.popover() };
                thumbs.show(&list, 9.0, Way { spring: s.spring, after, into: m.content_in().mul_f32(0.8), out: m.content_out().mul_f32(0.8) });
                Ok(())
            };
            for (step, time) in [(0usize, 900u64), (1, 700), (2, 700), (3, 130), (4, 700), (5, 400)] {
                let since = Instant::now();
                act(&mut stage, &mut thumbs, step)?;
                eprintln!("step {step} took {:.1} ms", since.elapsed().as_secs_f32() * 1000.0);
                while since.elapsed() < Duration::from_millis(time) {
                    smooth_compose::film::pump();
                    if let Some(s) = &mut stage.s {
                        s.tick(Instant::now());
                    }
                    thumbs.tick(Instant::now());
                    let _ = DwmFlush();
                    let bits = screen.shot()?;
                    let at = Instant::now().duration_since(since).as_secs_f64() * 1000.0 + step as f64 * 1e4;
                    let _ = out.write_all(&(step as u32).to_le_bytes());
                    let _ = out.write_all(&at.to_le_bytes());
                    let _ = out.write_all(&bits);
                }
            }
            drop(thumbs);
            for w in wins.into_iter().chain([win]) {
                let _ = DestroyWindow(w);
            }
        }
        Ok(())
    }
}
