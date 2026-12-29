//! The file shelf is one of the taskbar's islands. The dock and its expanded
//! list share one piece of glass, and all monitors share the same path list.
use crate::app::{file, App, Tick};
use crate::state::{Act, Menu, State, What};
use crate::ui::{g, Ctx, PickUp, Role, Ui};
use crate::views::topic;
use smooth_compose::Painter;
use smooth_core::config::{Edge, Island};
use smooth_core::i18n::{self, tr};
use smooth_core::stash::{is_picture, StashKind};
use smooth_core::{rect, store, Rect};
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const CHIP: f32 = 68.0;
const DROP_WIDTH: f32 = 120.0;

pub fn width(st: &State, monitor: isize) -> f32 {
    if st.shelf.over == Some(monitor) {
        DROP_WIDTH
    } else {
        CHIP
    }
}

/// Target for the last frame when the shelf yields its slot, and the first on entry.
pub fn folded(r: Rect, k: f32, edge: Edge) -> smooth_compose::Shape {
    let y = if edge == Edge::Bottom { r.bottom() - crate::views::bar::H } else { r.y };
    let rect = rect(r.cx() - 6.0, y + 14.0, 12.0, 12.0);
    smooth_compose::Shape { rect: crate::surface::px(rect, k), radius: 6.0 * k }
}
const WIDTH: f32 = 396.0;
/// From the edge of the glass to the list, and to everything else.
const SIDE: f32 = 10.0;
const PAD: f32 = 14.0;
pub(crate) const TOP: f32 = 60.0;
const ROW: f32 = 60.0;
const ROWS: usize = 5;
const FOOT: f32 = 72.0;
/// The place to drop something when there is nothing on it yet.
const ZONE: f32 = 148.0;
/// How far the middle of the handle is from the edge of the panel that stands on the bar. What is
/// pressed right at the edge of the screen counts as pressed there.
pub const HANDLE: f32 = FOOT / 2.0;
pub const PANEL: What = What::Widget(Island::Shelf);
/// How often something can be taken back.
const UNDO: usize = 30;

pub(crate) fn lang(zh: &'static str, en: &'static str) -> &'static str {
    if i18n::language_code().starts_with("zh") {
        zh
    } else {
        en
    }
}
pub fn add_label() -> &'static str {
    lang("加入中转站", "Add to shelf")
}
pub fn remove_label() -> &'static str {
    lang("移出中转站", "Remove from shelf")
}
pub fn title() -> &'static str {
    lang("文件中转站", "File shelf")
}
fn items(n: usize) -> String {
    if i18n::language_code().starts_with("zh") {
        format!("{n} 项")
    } else {
        format!("{n} {}", if n == 1 { "item" } else { "items" })
    }
}

#[derive(Default)]
pub struct List {
    pub paths: Vec<String>,
    /// In small letters.
    selected: HashSet<String>,
    pub over: Option<isize>,
    pub error: bool,
    pub revision: u64,
    /// What was taken off, together with the place it had; the latest is the last.
    undo: Vec<Vec<(usize, String)>>,
}

impl List {
    pub fn load() -> Self {
        let mut list = Self::default();
        list.add(store::load(&file("shelf.json")));
        list
    }
    pub fn add(&mut self, files: Vec<String>) -> bool {
        let mut seen: HashSet<_> = self.paths.iter().map(|p| p.to_lowercase()).collect();
        let old = self.paths.len();
        self.paths.extend(files.into_iter().filter(|p| Path::new(p).is_absolute() && seen.insert(p.to_lowercase())));
        if self.paths.len() == old {
            return false;
        }
        self.changed();
        true
    }
    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn position(&self, path: &str) -> Option<usize> {
        self.paths.iter().position(|p| p.eq_ignore_ascii_case(path) || p.to_lowercase() == path.to_lowercase())
    }
    fn chosen(&self, i: usize) -> bool {
        self.paths.get(i).is_some_and(|p| self.selected.contains(&p.to_lowercase()))
    }
    pub fn toggle(&mut self, i: usize) {
        if let Some(p) = self.paths.get(i).map(|p| p.to_lowercase()) {
            if !self.selected.remove(&p) {
                self.selected.insert(p);
            }
        }
    }
    /// All of it, or none when it already was all of it.
    pub fn select_all(&mut self) {
        let all: HashSet<_> = self.paths.iter().map(|p| p.to_lowercase()).collect();
        self.selected = if self.selected == all { HashSet::new() } else { all };
    }
    /// What an action is about: what is selected, or else everything.
    fn meant(&self) -> Vec<usize> {
        (0..self.paths.len()).filter(|i| self.selected.is_empty() || self.chosen(*i)).collect()
    }
    /// The same when a row is dragged: one that is not selected goes alone.
    pub fn batch(&self, row: Option<usize>) -> Vec<String> {
        if let Some(i) = row.filter(|i| !self.chosen(*i)) {
            return self.paths.get(i).cloned().into_iter().collect();
        }
        self.meant().into_iter().map(|i| self.paths[i].clone()).collect()
    }
    fn remove(&mut self, which: &[usize]) -> bool {
        let gone: Vec<(usize, String)> = which.iter().filter_map(|i| Some((*i, self.paths.get(*i)?.clone()))).collect();
        if gone.is_empty() {
            return false;
        }
        let mut i = 0;
        self.paths.retain(|_| {
            i += 1;
            !which.contains(&(i - 1))
        });
        for (_, p) in &gone {
            self.selected.remove(&p.to_lowercase());
        }
        if self.undo.len() == UNDO {
            self.undo.remove(0);
        }
        self.undo.push(gone);
        self.changed();
        true
    }
    /// Put back what was taken off last, where it was.
    fn undo(&mut self) -> bool {
        let Some(gone) = self.undo.pop() else { return false };
        for (i, p) in gone {
            if self.position(&p).is_none() {
                self.paths.insert(i.min(self.paths.len()), p);
            }
        }
        self.changed();
        true
    }
    fn count(&self) -> usize {
        self.meant().len()
    }
}

/// A constant footprint keeps the drop region still as the number changes.
pub fn chip(ui: &mut Ui, r: Rect) {
    let (c, list) = (ui.c, &ui.st.shelf);
    let over = list.over == Some(ui.ctx.monitor);
    let empty = list.paths.is_empty();
    let count = list.count();
    let accent = if list.error { c.warn } else { c.accent };
    ui.cell("light", r, |ui| ui.plate(ui.p.area().inset(3.0, 3.0), r.h / 2.0 - 3.0, accent.alpha(if over { 1.0 } else { 0.0 })));
    let ink = if over {
        c.on_accent
    } else if empty {
        c.dim
    } else {
        accent
    };
    ui.cell("folder", rect(r.x + if over { 13.0 } else { 10.0 }, r.y, 24.0, r.h), |ui| ui.p.icon(if over { g::DOWNLOAD } else { g::FOLDER }, ui.p.area(), 17.0, ink));
    if over {
        ui.cell("say", rect(r.x + 38.0, r.y, r.w - 50.0, r.h), |ui| ui.center(lang("松开加入", "Drop here"), ui.p.area(), 13.0, 600, c.on_accent));
    } else {
        ui.cell("count", rect(r.x + 34.0, r.y, r.w - 40.0, r.h), |ui| match empty {
            true => ui.p.icon(g::ADD, ui.p.area(), 11.0, c.faint),
            false => ui.center(&if count > 99 { "99+".into() } else { count.to_string() }, ui.p.area(), 14.0, 600, c.text),
        });
    }
    let s = ui.spot(r, title(), r.h / 2.0, Act::Toggle(PANEL));
    if over {
        s.glow = None;
        return;
    }
    s.alt = Act::Open(What::Menu(Menu::Bar));
    s.detail = if empty { lang("将文件拖到任务栏即可加入", "Drop files on the bar").into() } else { format!("{} · {}", lang("拖出文件", "Drag files out"), items(count)) };
    if !empty {
        s.take = Some(PickUp::Shelf(None));
    }
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let rows = st.shelf.paths.len().min(ROWS);
    let h = if rows == 0 { TOP + ZONE + PAD } else { TOP + rows as f32 * ROW + FOOT };
    (WIDTH.min(ctx.w - 16.0), h.min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let list = &st.shelf;
    let all = ui.p.area();
    let over = list.over == Some(ui.ctx.monitor);
    let empty = list.paths.is_empty();
    let some = !list.selected.is_empty();
    // Keep the handle against the configured edge of the screen, under the original chip.
    let mut area = all;
    let (head, foot) = {
        let h = if empty { PAD } else { FOOT };
        if st.cfg.bar.edge == Edge::Bottom {
            (area.cut_top(TOP), area.cut_bottom(h))
        } else {
            (area.cut_bottom(TOP), area.cut_top(h))
        }
    };

    let mut h = head.inset(PAD, 0.0);
    let mut place = |w: f32| {
        let r = h.cut_right(w).center(w, 32.0);
        h.cut_right(4.0);
        r
    };
    ui.cell("close", place(32.0), |ui| {
        ui.icon_button(ui.p.area(), g::CLOSE, tr("Close"), Act::Close);
    });
    if !empty {
        let label = if some { lang("移出已选的项目", "Remove the selected items") } else { lang("清空列表", "Clear list") };
        ui.cell("clear", place(32.0), |ui| ui.icon_button(ui.p.area(), g::DELETE, label, Act::ShelfClear).tip = Some(label.into()));
    }
    if !list.undo.is_empty() {
        let label = lang("撤销移出", "Put back what was removed");
        ui.cell("undo", place(32.0), |ui| ui.icon_button(ui.p.area(), g::UNDO, label, Act::ShelfUndo).tip = Some(label.into()));
    }
    ui.cell("files", place(76.0), |ui| {
        let a = ui.p.area();
        ui.plate(a, 16.0, c.track);
        ui.p.icon(g::FOLDER, rect(11.0, 0.0, 18.0, a.h), 13.5, c.dim);
        ui.text("Files", rect(34.0, 0.0, a.w - 38.0, a.h), 12.5, 600, c.text);
        let tip = lang("打开 Smooth Files", "Open Smooth Files");
        ui.spot(a, tip, 16.0, Act::SmoothFiles(None)).tip = Some(tip.into());
    });
    let (say, ink) = if list.error {
        (lang("列表没能保存", "Could not be saved"), c.warn)
    } else if over {
        (lang("松开即可加入", "Drop to add"), c.accent)
    } else {
        (title(), c.text)
    };
    h.cut_left(4.0);
    let w = (ui.p.measure(say, 15.0, 600).ceil() + 2.0).min(h.w);
    ui.cell("title", h.cut_left(w), |ui| ui.text(say, ui.p.area(), 15.0, 600, ink));
    if !empty && h.w > 24.0 {
        let count = list.paths.len().to_string();
        h.cut_left(8.0);
        ui.cell("count", h.cut_left(34.0_f32.min(h.w)), |ui| ui.text(&count, ui.p.area(), 13.0, 400, c.dim));
    }

    // What takes a file says so all around, not only where the pointer is.
    let line = c.accent.alpha(if over { 0.9 } else { 0.0 });
    ui.cell("frame", all.inset(5.0, 5.0), |ui| ui.outline(ui.p.area(), 19.0, 2.0, line));
    let list_area = area.inset(SIDE, 0.0);
    ui.out.body = Some((list_area, ROW * list.paths.len() as f32));
    if empty {
        ui.cell("zone", area.inset(PAD, 0.0), |ui| {
            let a = ui.p.area();
            ui.p.dashed(a, 16.0, 1.5, if over { c.accent } else { c.faint });
            ui.p.icon(g::DOWNLOAD, rect(0.0, a.cy() - 46.0, a.w, 28.0), 22.0, if over { c.accent } else { c.dim });
            ui.center(lang("拖入文件、文件夹或截图", "Drop files, folders or screenshots"), rect(8.0, a.cy() - 8.0, a.w - 16.0, 22.0), 14.0, 600, c.text);
            ui.center(lang("可以分批加入，拖出后仍会保留", "Add in batches. They stay after dragging."), rect(8.0, a.cy() + 17.0, a.w - 16.0, 20.0), 12.0, 400, c.dim);
        });
        return;
    }

    let mut f = foot.inset(PAD, PAD);
    let copy = f.cut_right(f.h);
    f.cut_right(8.0);
    let n = items(list.count());
    let label = if some { format!("{} {n}", lang("拖出已选", "Drag the selected")) } else { format!("{} {n}", lang("拖出全部", "Drag all")) };
    ui.cell("handle", f, |ui| {
        let a = ui.p.area();
        ui.plate(a, 14.0, c.accent);
        let w = ui.p.measure(&label, 13.5, 600) + 26.0;
        let mut row = a.center(w.min(a.w - 16.0), a.h);
        ui.p.icon(g::GRIP, row.cut_left(16.0), 14.0, c.on_accent);
        row.cut_left(8.0);
        ui.text(&label, row, 13.5, 600, c.on_accent);
        let s = ui.spot(a, &label, 14.0, Act::ShelfCopy);
        s.take = Some(PickUp::Shelf(None));
        s.detail = lang("拖到目标位置，或单击复制", "Drag to a destination or click to copy").into();
    });
    ui.cell("copy", copy, |ui| {
        let a = ui.p.area();
        ui.plate(a, 14.0, c.track);
        ui.p.icon(g::COPY, a, 15.0, c.text);
        let label = lang("复制，到别处粘贴", "Copy to paste somewhere else");
        ui.spot(a, label, 14.0, Act::ShelfCopy).tip = Some(label.into());
    });
}

/// A path that is too long loses folders in its middle: where it is and what it is in say the most.
fn shorten(p: &Painter, path: &str, size: f32, w: f32) -> String {
    if p.measure(path, size, 400) <= w {
        return path.into();
    }
    let parts: Vec<&str> = path.split('\\').filter(|s| !s.is_empty()).collect();
    let root = if path.starts_with("\\\\") { format!("\\\\{}", parts.first().unwrap_or(&"")) } else { parts.first().unwrap_or(&"").to_string() };
    (2..parts.len()).map(|n| format!("{root}\\…\\{}", parts[n..].join("\\"))).find(|s| p.measure(s, size, 400) <= w).unwrap_or_else(|| format!("…\\{}", parts.last().unwrap_or(&"")))
}

pub fn body(ui: &mut Ui) {
    let st = ui.st;
    let mut a = ui.p.area();
    // Show the latest additions first. Batch export keeps the original insertion order.
    for (i, path) in st.shelf.paths.iter().enumerate().rev() {
        let r = a.cut_top(ROW).inset(0.0, 2.0);
        let file = Path::new(path);
        let name = file.file_name().unwrap_or(file.as_os_str()).to_string_lossy();
        ui.cell(path.to_lowercase(), r, |ui| row(ui, i, path, &name));
    }
}

fn row(ui: &mut Ui, i: usize, path: &str, name: &str) {
    let (c, a) = (ui.c, ui.p.area());
    let on = ui.st.shelf.chosen(i);
    let spot = ui.spot(a, name, 14.0, Act::ShelfSelect(i));
    spot.role = Role::Toggle(on);
    spot.take = Some(PickUp::Shelf(Some(i)));
    spot.alt = Act::Open(What::Menu(Menu::File(path.into())));
    spot.detail = path.into();
    ui.plate(a, 14.0, if on { c.wash } else { c.wash.alpha(0.0) });
    let tile = rect(10.0, a.cy() - 20.0, 40.0, 40.0);
    if let Some(b) = (is_picture(path) && ui.p.sees(a)).then(|| ui.st.icon(&format!("preview:{path}"))).flatten() {
        ui.p.image(&b, tile, 10.0, 1.0);
    } else if let Some(b) = ui.p.sees(a).then(|| ui.st.icon(path)).flatten() {
        ui.p.fill(tile, 10.0, c.card);
        ui.p.image_fit(&b, tile.center(28.0, 28.0), 1.0);
    } else {
        crate::ui::letter(ui.p, &c, name, tile);
    }
    if on {
        ui.cell("check", rect(tile.right() - 13.0, tile.bottom() - 13.0, 18.0, 18.0), |ui| {
            let a = ui.p.area();
            ui.p.fill(a, 9.0, c.accent);
            ui.p.icon(g::CHECK, a, 10.0, c.on_accent);
        });
    }
    let text = rect(tile.right() + 12.0, 0.0, a.w - tile.right() - 12.0 - 80.0, a.h);
    ui.text(name, rect(text.x, a.cy() - 20.0, text.w, 21.0), 13.5, 600, c.text);
    if let Some(parent) = Path::new(path).parent() {
        let parent = parent.to_string_lossy();
        let short = if ui.p.sees(a) { shorten(ui.p, &parent, 12.0, text.w) } else { String::new() };
        ui.text(&short, rect(text.x, a.cy() + 1.0, text.w, 18.0), 12.0, 400, c.dim);
    }
    ui.tools("tools", rect(a.w - 74.0, a.cy() - 16.0, 66.0, 32.0), a, |ui| {
        let mut t = ui.p.area();
        for (glyph, label, act) in [(g::CLOSE, remove_label(), Act::ShelfRemove(i)), (g::FOLDER, crate::files::label(), Act::SmoothFiles(Some(path.into())))] {
            let b = ui.icon_button(t.cut_right(32.0), glyph, label, act);
            b.tip = Some(label.into());
            b.detail = name.into();
            t.cut_right(2.0);
        }
    });
}

impl App {
    pub fn over_shelf(&self) -> bool {
        let Some(screen) = self.shown.panel.as_ref().and_then(|p| self.screen(p.monitor)) else { return false };
        let (sx, sy) = self.pointer();
        let (x, y) = screen.desktop_point(sx, sy);
        matches!(screen.hit(&self.st, x, y), Some((crate::overlay::Slot::Bar(Island::Shelf), _)))
    }

    pub fn show_shelf(&mut self, paths: Vec<String>, monitor: isize) {
        let added = !paths.is_empty();
        if added {
            for item in &mut self.st.stash.items {
                if let StashKind::Image(p) = &item.kind {
                    if paths.contains(p) {
                        item.pinned = true;
                        self.unsaved.stash = true;
                    }
                }
            }
            if self.st.shelf.add(paths) {
                self.shelf_changed();
            }
        }
        if self.panel().is_some() && self.panel() != Some(&PANEL) {
            self.close(false);
        }
        self.close_menu();
        self.cancel(Tick::Tip);
        self.cancel(Tick::Unhover);
        if added {
            let r = self.screen(monitor).and_then(|s| s.island(Island::Shelf)).unwrap_or_default();
            self.open_soft(PANEL, monitor, r);
            self.after(Tick::Unhover, 1800);
        } else {
            self.open(PANEL, Some(monitor), None);
        }
        self.dirty |= topic::SHELF;
    }
    fn shelf_changed(&mut self) {
        self.unsaved.shelf = true;
        self.dirty |= topic::SHELF;
        self.after(Tick::Save, 250);
    }
    /// Take one off, or all that are meant. They can be put back, so the panel waits a while.
    pub fn shelf_remove(&mut self, i: Option<usize>) {
        let which = i.map_or_else(|| self.st.shelf.meant(), |i| vec![i]);
        if self.st.shelf.remove(&which) {
            self.stay(if self.st.shelf.paths.is_empty() { 5000 } else { 2500 });
            self.shelf_changed();
        }
    }
    pub fn shelf_undo(&mut self) {
        if self.st.shelf.undo() {
            self.stay(2500);
            self.shelf_changed();
        }
    }
    /// The glass is about to become smaller, and the pointer beside it did not go anywhere: a panel
    /// that opened by itself stays for so many milliseconds.
    fn stay(&mut self, ms: u64) {
        if self.soft {
            self.held = Some(Instant::now() + Duration::from_millis(ms));
            self.later(Tick::Unhover, ms);
        }
    }
    /// Keys that mean the list as long as nothing else has the keyboard.
    pub fn shelf_key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> bool {
        if self.panel() != Some(&PANEL) || self.shown.menu.is_some() {
            return false;
        }
        let row = self.focus.and_then(|(w, slot, p)| self.screens.iter().find(|s| s.input == w)?.spot(slot, p)?.0.take);
        let act = match (k, row) {
            (VK_A, _) if ctrl => Act::ShelfAll,
            (VK_C, _) if ctrl => Act::ShelfCopy,
            (VK_Z, _) if ctrl => Act::ShelfUndo,
            (VK_DELETE, Some(PickUp::Shelf(Some(i)))) if !self.st.shelf.chosen(i) => Act::ShelfRemove(i),
            // Never everything only because nothing was selected.
            (VK_DELETE, _) if !self.st.shelf.selected.is_empty() => Act::ShelfClear,
            _ => return false,
        };
        self.act(act, self.keyboard());
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn list(paths: &[&str]) -> List {
        let mut l = List::default();
        l.add(paths.iter().map(|p| p.to_string()).collect());
        l
    }

    #[test]
    fn batches_are_reusable_and_removing_only_affects_the_list() {
        let mut list = list(&[r"C:\a.txt", r"C:\Folder"]);
        list.add(vec![r"C:\A.txt".into(), r"D:\b.png".into()]);
        assert_eq!(list.batch(None).len(), 3);
        list.toggle(0);
        list.toggle(2);
        assert_eq!(list.batch(Some(0)), [r"C:\a.txt", r"D:\b.png"]);
        assert_eq!(list.batch(Some(1)), [r"C:\Folder"]);
        // What stays selected is the same file, whatever its number.
        list.remove(&[0]);
        assert_eq!(list.paths, [r"C:\Folder", r"D:\b.png"]);
        assert_eq!(list.batch(None), [r"D:\b.png"]);
        list.add(vec![r"E:\c.txt".into()]);
        assert_eq!(list.batch(None), [r"D:\b.png"]);
    }
    #[test]
    fn what_was_taken_off_comes_back_where_it_was() {
        let mut l = list(&[r"C:\1", r"C:\2", r"C:\3", r"C:\4"]);
        l.toggle(1);
        l.toggle(3);
        let meant = l.meant();
        assert!(l.remove(&meant));
        assert_eq!(l.paths, [r"C:\1", r"C:\3"]);
        // One of them was added again meanwhile.
        l.add(vec![r"C:\4".into()]);
        let all = l.meant();
        assert!(l.remove(&all));
        assert!(l.paths.is_empty());
        assert!(l.undo());
        assert_eq!(l.paths, [r"C:\1", r"C:\3", r"C:\4"]);
        assert!(l.undo());
        assert_eq!(l.paths, [r"C:\1", r"C:\2", r"C:\3", r"C:\4"]);
        assert!(!l.undo() && !l.remove(&[9]));
    }
    #[test]
    fn everything_can_be_selected_and_let_go() {
        let mut l = list(&[r"C:\1", r"C:\2"]);
        l.toggle(0);
        l.select_all();
        assert!(l.chosen(0) && l.chosen(1));
        l.select_all();
        assert!(!l.chosen(0) && l.meant() == [0, 1]);
    }
}

#[cfg(test)]
mod integration {
    use super::*;
    use crate::{drop as incoming, take};
    use smooth_compose::{Backdrop, Gfx, GlassStyle};
    use smooth_motion::Motion;
    use std::time::Instant;
    use windows::core::*;
    use windows::Win32::System::{Ole::OleInitialize, WinRT::*};

    #[test]
    fn shell_data_round_trips_files_from_different_folders() {
        unsafe {
            OleInitialize(None).unwrap();
        }
        let base = std::env::temp_dir().join(format!("smooth-shelf-{}", std::process::id()));
        let sub = base.join("sub folder");
        let a = base.join("a.txt");
        let b = sub.join("文件.png");
        std::fs::create_dir_all(&sub).unwrap();
        for f in [&a, &b] {
            std::fs::write(f, "sample").unwrap();
        }
        let paths: Vec<_> = [&a, &b, &sub].iter().map(|p| p.display().to_string()).collect();
        let mut l = List::default();
        l.add(paths[..1].to_vec());
        l.add(paths[1..].to_vec());
        let data = unsafe { take::files(&l.batch(None)) }.unwrap();
        let got = incoming::files(&data);
        assert_eq!(got.len(), 3);
        assert!(paths.iter().all(|p| got.contains(p)));
        assert_eq!(l.paths, paths);
        for f in [&a, &b] {
            std::fs::remove_file(f).unwrap();
        }
        std::fs::remove_dir(sub).unwrap();
        std::fs::remove_dir(base).unwrap();
    }
    #[test]
    #[ignore = "Requires an interactive Windows compositor and an isolated app folder"]
    fn native_shelf_and_compositor() -> Result<()> {
        let home = std::env::var_os("SMOOTH_PRO_HOME").expect("isolated app folder required");
        assert!(!Path::new(&home).exists(), "use a fresh, non-existent test profile");
        unsafe {
            RoInitialize(RO_INIT_SINGLETHREADED)?;
            OleInitialize(None)?;
        }
        let _queue =
            unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
        crate::app::exercise_shelf()?;
        let gfx = Gfx::new()?;
        let source = windows::UI::Composition::CompositionEffectSourceParameter::Create(h!("source"))?;
        let effect = smooth_compose::effect::Effect::lens(source.cast()?);
        gfx.compositor.CreateEffectFactory(&effect)?.CreateBrush()?;
        let st = crate::render::demo(true, None, None);
        let motion = Motion { style: smooth_motion::Style::Pro, ..Default::default() };
        // Stress the actual compositor path, including repeated reversals before a page retires.
        let lens = smooth_compose::parts::Lens::new(&gfx)?;
        let ctx = Ctx { apps: 4, monitor: 1, w: 1920.0, h: 1080.0 };
        let cx = crate::surface::Cx { gfx: &gfx, st: &st, motion, ctx, scale: 1.25, lens: &lens };
        let glass = GlassStyle::new(&gfx, Backdrop::Live, 1.25, 0.64)?;
        use crate::state::{Page, Quick, What};
        use smooth_core::config::Island;
        let pill = What::Island(Island::Pill);
        let geometry = |w: &What| {
            let (width, height) = crate::views::size(&st, &gfx.shared, ctx, w);
            rect(960.0 - width / 2.0, 1060.0 - height, width, height)
        };
        let mut panel = crate::surface::Surface::new(&cx, &glass, (2400.0, 1350.0), &pill, geometry(&pill), (0.5, 1.0))?;
        for what in
            [What::Home, pill.clone(), What::Home, What::Quick(Quick::Main), What::Quick(Quick::Wifi), What::Quick(Quick::Main), What::Settings(Page::Privacy), What::Settings(Page::Alerts), pill]
        {
            let before = panel.glass.shape(Instant::now());
            panel.update(&cx, &what, geometry(&what), crate::views::topic::ALL, motion.panel())?;
            let after = panel.glass.shape(Instant::now());
            assert!(before.rect.x.is_finite() && after.rect.w > 0.0 && after.rect.h > 0.0);
        }
        assert!(panel.tick(Instant::now() + std::time::Duration::from_secs(3)).is_none());
        let paths = vec![r"D:\A.txt".to_string(), r"D:\B.png".to_string()];
        store::save(&file("shelf.json"), &paths).unwrap();
        let mut st = crate::render::demo(true, None, None);
        st.shelf = List::load();
        assert_eq!(st.shelf.paths, paths);
        let cx = crate::surface::Cx { st: &st, ..cx };
        let compact = What::Island(Island::Shelf);
        let g = |what: &What| {
            let (w, h) = crate::views::size(&st, &gfx.shared, ctx, what);
            rect(960.0 - w * 0.5, 1060.0 - h, w, h)
        };
        let mut shelf = crate::surface::Surface::new(&cx, &glass, (2400.0, 1350.0), &compact, g(&compact), (0.5, 1.0))?;
        for what in [PANEL, compact.clone(), PANEL, compact] {
            shelf.update(&cx, &what, g(&what), crate::views::topic::ALL, motion.panel())?;
            assert_eq!(shelf.glass.target().rect.bottom(), 1325.0);
            if what == PANEL {
                let row = shelf.page.hit(32.0, TOP + 20.0).unwrap();
                assert_eq!(shelf.page.spot(row).unwrap().take, Some(PickUp::Shelf(Some(1))));
            }
        }
        Ok(())
    }
}
