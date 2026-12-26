//! How the file window looks and what the pointer and the keys do in it.

mod foot;
mod places;

use super::list::{Ask, Entry, Kind, Sort};
use super::{Answer, Drag, Explorer, Mode, Popup, Settings, Writing, add_pins, name, toggle_pins, typed};
use crate::chrome::{button, choice, elide, field, icon_button, line, popover, row, tile_picture, toggle};
use crate::theme::{self, S1, S2, S3, Tokens, icon};
use chrono::{Datelike, Local};
use egui::{
    Align2, Area, Color32, CursorIcon, Id, Key, Layout, Modifiers, Order, PointerButton, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
    UiBuilder, Vec2, pos2, vec2,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

const NAME_ID: &str = "explorer name";

mod label {
    pub const DRIVES: &str = "Drives";
    pub const OFFLINE: &str = "Offline";
    pub const PIN_HERE: &str = "Pin here";
    pub const PIN: &str = "Pin this folder";
    pub const PIN_ONE: &str = "Pin";
    pub const UNPIN: &str = "Unpin";
    pub const BACK: &str = "Back";
    pub const FORWARD: &str = "Forward";
    pub const UP: &str = "Up";
    pub const CLOSE: &str = "Close";
    pub const PLACES: &str = "Places";
    pub const SEARCH: &str = "Search";
    pub const END_SEARCH: &str = "Close search";
    pub const SEARCH_HINT: &str = "Search this folder and below";
    pub const AS_LIST: &str = "Show as list";
    pub const AS_GRID: &str = "Show as thumbnails";
    pub const OPTIONS: &str = "View options";
    pub const NAME: &str = "Name";
    pub const MODIFIED: &str = "Modified";
    pub const TYPE: &str = "Type";
    pub const SIZE: &str = "Size";
    pub const IN_FOLDER: &str = "Folder";
    pub const NEW_FOLDER: &str = "New folder";
    pub const CREATE: &str = "Create";
    pub const SELECT_ALL: &str = "Select all";
    pub const OPEN: &str = "Open";
    pub const SHOW: &str = "Show in its folder";
    pub const CANCEL: &str = "Cancel";
    pub const REPLACE: &str = "Replace";
    pub const EXISTS: &str = "Already exists";
    pub const EXISTS_AGAIN: &str = "Already exists. Press Enter again to replace it";
    pub const LOWER: &str = "Lower version";
    pub const HIGHER: &str = "Next version";
    pub const EMPTY: &str = "This folder is empty";
    pub const NOTHING: &str = "Nothing found";
    pub const READING: &str = "Reading";
    pub const TRY_AGAIN: &str = "Try again";
    pub const VIEW: &str = "View";
    pub const THUMBNAILS: &str = "Thumbnails";
    pub const LIST: &str = "List";
    pub const SORT: &str = "Sort";
    pub const FLAT: &str = "Show all subfolders at once";
}

/// The widths of a thumbnail that the options offer.
pub const TILES: [(&str, f32); 3] = [("Small", 80.0), ("Medium", 104.0), ("Large", 172.0)];
const TILE_RANGE: std::ops::RangeInclusive<f32> = 72.0..=280.0;
const SORTS: [(Sort, &str); 4] = [(Sort::Name, "Name"), (Sort::Date, "Date"), (Sort::Size, "Size"), (Sort::Type, "Type")];
const KINDS: [(Option<Kind>, &str); 4] = [(None, "All"), (Some(Kind::Image), "Images"), (Some(Kind::Video), "Video"), (Some(Kind::Vector), "Vector")];

const WINDOW: Vec2 = vec2(880.0, 600.0);
/// Below this it fills the app's window.
const FILLS: f32 = 700.0;
/// Below this the places slide in over the files.
const NARROW: f32 = 400.0;
const SIDE: std::ops::RangeInclusive<f32> = 140.0..=420.0;
const BAR: f32 = 36.0;
/// The name of the file: larger than any other field, because it is what the window is for.
const NAME: f32 = 32.0;
const CAPTION: f32 = 20.0;
const FOLDER_WIDTH: f32 = 104.0;
const COLUMN: f32 = 92.0;
const SIZE_COLUMN: f32 = 60.0;
/// The pointer moves this far before it drags.
const DRAGS: f32 = 6.0;
/// Seconds without a new letter before a search begins.
const PAUSE: f64 = 0.12;

/// Where each entry lies.
struct Grid {
    list: bool,
    folders: usize,
    count: usize,
    /// Beside each other, and their size: folders, then files.
    across: [usize; 2],
    size: [Vec2; 2],
    gap: [Vec2; 2],
    top: f32,
}
impl Grid {
    fn new(width: f32, list: bool, tile: f32, folders: usize, count: usize) -> Self {
        if list {
            let size = vec2(width, theme::CONTROL);
            return Self { list, folders: count, count, across: [1; 2], size: [size; 2], gap: [Vec2::ZERO; 2], top: 0.0 };
        }
        let fit = |w: f32, gap: f32| {
            let n = (((width + gap) / (w.min(width) + gap)) as usize).max(1);
            (n, ((width - gap * (n - 1) as f32) / n as f32).floor())
        };
        let ((a, aw), (b, bw)) = (fit(FOLDER_WIDTH.max(tile), S2), fit(tile, S2));
        let top = if folders == 0 { 0.0 } else { folders.div_ceil(a) as f32 * (theme::CONTROL + S2) + S1 };
        let file = vec2(bw, (bw * 0.8).round() + CAPTION);
        Self { list, folders, count, across: [a, b], size: [vec2(aw, theme::CONTROL), file], gap: [Vec2::splat(S2), vec2(S2, S1)], top }
    }
    fn rect(&self, n: usize) -> Rect {
        let (part, k, top) = if n < self.folders { (0, n, 0.0) } else { (1, n - self.folders, self.top) };
        let across = self.across[part];
        let step = self.size[part] + self.gap[part];
        Rect::from_min_size(pos2((k % across) as f32 * step.x, top + (k / across) as f32 * step.y), self.size[part])
    }
    fn height(&self) -> f32 {
        if self.count == 0 { 0.0 } else { self.rect(self.count - 1).max.y + S2 }
    }
    /// The ones between two heights.
    fn between(&self, from: f32, to: f32) -> impl Iterator<Item = usize> + use<> {
        let part = |part: usize, first: usize, end: usize, top: f32| {
            let step = self.size[part].y + self.gap[part].y;
            let row = |y: f32| ((y - top) / step).floor().max(0.0) as usize;
            let a = (first + row(from) * self.across[part]).min(end);
            let b = if to < top { a } else { (first + (row(to) + 1) * self.across[part]).min(end) };
            a..b.max(a)
        };
        part(0, 0, self.folders, 0.0).chain(part(1, self.folders, self.count, self.top))
    }
    /// Where an arrow key goes from `at`.
    fn step(&self, at: usize, x: isize, y: isize) -> usize {
        let last = self.count.saturating_sub(1);
        if y == 0 {
            return at.saturating_add_signed(x).min(last);
        }
        let here = self.rect(at);
        let across = self.across[usize::from(at >= self.folders)] as isize;
        let to = at as isize + y * across;
        // between the folders and the files the columns are not the same: the nearest one there
        let other = |r: std::ops::Range<usize>| r.min_by(|a, b| (self.rect(*a).min.x - here.min.x).abs().total_cmp(&(self.rect(*b).min.x - here.min.x).abs()));
        if at < self.folders && to >= self.folders as isize && self.folders < self.count {
            let same = at / self.across[0] == (self.folders - 1) / self.across[0];
            return if same { other(self.folders..(self.folders + self.across[1]).min(self.count)).unwrap_or(at) } else { self.folders - 1 };
        }
        if at >= self.folders && to < self.folders as isize {
            let row = self.folders.saturating_sub(1) / self.across[0] * self.across[0];
            return if self.folders == 0 { at } else { other(row..self.folders).unwrap_or(at) };
        }
        if to < 0 { at } else { (to as usize).min(last) }
    }
}

fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0 => "0 KB".into(),
        1..1_000_000 => format!("{:.0} KB", (b / 1e3).max(1.0)),
        1_000_000..10_000_000 => format!("{:.1} MB", b / 1e6),
        10_000_000..1_000_000_000 => format!("{:.0} MB", b / 1e6),
        1_000_000_000..100_000_000_000 => format!("{:.1} GB", b / 1e9),
        100_000_000_000..1_000_000_000_000 => format!("{:.0} GB", b / 1e9),
        _ => format!("{:.1} TB", b / 1e12),
    }
}
fn date_text(time: Option<SystemTime>, now: chrono::DateTime<Local>) -> String {
    let Some(t) = time.map(chrono::DateTime::<Local>::from) else { return String::new() };
    match (now.date_naive() - t.date_naive()).num_days() {
        0 => format!("Today {}", t.format("%H:%M")),
        1 => "Yesterday".into(),
        _ if t.year() == now.year() => t.format("%-d %b").to_string(),
        _ => t.format("%-d %b %Y").to_string(),
    }
}
fn count_text(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string().trim_end_matches('\\').to_string(), |n| n.to_string_lossy().into_owned())
}
fn glyph(kind: Kind) -> char {
    match kind {
        Kind::Folder => icon::FOLDER,
        Kind::Image | Kind::Own => icon::IMAGE,
        Kind::Video => icon::FILM,
        Kind::Vector => icon::VECTOR,
        Kind::Other => icon::FILE,
    }
}

fn inside(ui: &mut Ui, rect: Rect, layout: Layout) -> Ui {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    ui.spacing_mut().item_spacing.x = 2.0;
    ui
}
fn words(ui: &Ui, at: Pos2, align: Align2, text: &str, size: f32, colour: Color32) {
    ui.painter().text(at, align, text, theme::sans(size), colour);
}
/// One line of text from the left, cut off where the room ends.
fn cut(ui: &Ui, at: Pos2, width: f32, text: &str, font: egui::FontId, colour: Color32) -> f32 {
    let g = elide(ui.painter(), text, font, colour, width);
    let size = g.size();
    ui.painter().galley(pos2(at.x, at.y - size.y / 2.0), g, colour);
    size.x
}
fn enabled(ui: &mut Ui, on: bool, add: impl FnOnce(&mut Ui) -> Response) -> bool {
    ui.add_enabled_ui(on, add).inner.clicked()
}

impl Explorer {
    /// Draw it over `area`. Some = the user is done.
    pub fn show(&mut self, area: Rect, t: &'static Tokens, settings: &mut Settings) -> Option<Answer> {
        let ctx = self.ctx.clone();
        let mut answer = self.receive();
        self.thumbs.begin(&ctx);
        // something may have been saved here by another program meanwhile
        let active = ctx.input(|i| i.focused);
        if active && !self.was_active && self.done {
            self.scan();
        }
        self.was_active = active;
        let now = ctx.input(|i| i.time);
        if let Some(at) = self.find_at {
            if now >= at {
                self.find_at = None;
                self.scan();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }

        let fills = area.width() < FILLS;
        let size = if fills { area.size() } else { vec2(WINDOW.x.min(area.width() - 2.0 * S3), WINDOW.y.min(area.height() - 2.0 * S3)) };
        let window = Rect::from_center_size(area.center(), size.floor());
        let window = Rect::from_min_size(window.min.round(), window.size());
        let grid = self.grid(settings, self.files_width(window, settings));
        if answer.is_none() {
            answer = self.keys(&grid);
        }
        Area::new(Id::unique("explorer")).order(Order::Foreground).fixed_pos(area.min).constrain(false).show(&ctx, |ui| {
            // takes up the room and not only the clicks: the wheel goes to the layer that has the size
            let shade = ui.allocate_rect(area, Sense::click_and_drag());
            ui.painter().rect_filled(area, 0.0, t.dim);
            let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !window.contains(p)));
            if outside && shade.contains_pointer() && self.popup.is_none() {
                answer = answer.take().or(Some(Answer::Cancel));
            }
            let round = if fills { 0.0 } else { theme::RADIUS_POPOVER };
            ui.interact(window, Id::unique("explorer back"), Sense::click());
            ui.painter().rect(window, round, t.menu, Stroke::new(1.0, t.border), StrokeKind::Inside);
            let mut ui = ui.new_child(UiBuilder::new().max_rect(window));
            ui.set_clip_rect(window);
            if let Some(a) = self.parts(&mut ui, window, t, settings) {
                answer = answer.take().or(Some(a));
            }
        });
        if let Some(a) = self.popup_ui(area, t, settings) {
            answer = answer.or(Some(a));
        }
        self.drag_ui(t);
        self.thumbs.end();
        answer
    }

    // ---------- measures ----------

    fn side_width(window: Rect, settings: &Settings) -> f32 {
        if window.width() < NARROW { 0.0 } else { settings.side.clamp(*SIDE.start(), *SIDE.end()).min(window.width() * 0.5).round() }
    }
    fn files_width(&self, window: Rect, settings: &Settings) -> f32 {
        window.width() - Self::side_width(window, settings) - 2.0 * S2 - S1
    }
    fn grid(&self, settings: &Settings, width: f32) -> Grid {
        Grid::new(width.max(40.0), !self.as_grid(settings), settings.tile.clamp(*TILE_RANGE.start(), *TILE_RANGE.end()), self.folders, self.list.len())
    }

    // ---------- keys ----------

    fn keys(&mut self, grid: &Grid) -> Option<Answer> {
        let ctx = self.ctx.clone();
        let press = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if press(Modifiers::NONE, Key::Escape) {
            if self.popup.take().is_some() || self.drag.take().is_some() || self.path.take().is_some() || self.folder.take().is_some() {
                return None;
            }
            if self.find.is_some() {
                self.end_find();
                return None;
            }
            return Some(Answer::Cancel);
        }
        if self.popup.is_some() {
            return None;
        }
        // the longer one first: Ctrl+Shift+N is also a Ctrl+N
        if press(Modifiers::COMMAND | Modifiers::SHIFT, Key::N) {
            self.folder = Some(Writing::new(label::NEW_FOLDER));
        }
        if press(Modifiers::COMMAND, Key::F) {
            self.find = Some(self.find.take().map_or_else(Writing::default, |f| Writing { new: true, ..f }));
            if let Some(f) = &mut self.find {
                f.new = true;
            }
        }
        if press(Modifiers::COMMAND, Key::L) {
            self.write_path();
        }
        let extra = |b| ctx.input(|i| i.pointer.button_pressed(b));
        if press(Modifiers::ALT, Key::ArrowLeft) || extra(PointerButton::Extra1) {
            self.step(true);
        }
        if press(Modifiers::ALT, Key::ArrowRight) || extra(PointerButton::Extra2) {
            self.step(false);
        }
        if press(Modifiers::ALT, Key::ArrowUp) {
            self.up();
        }
        // down from the name is into the list
        let name = Id::unique(NAME_ID);
        if ctx.memory(|m| m.has_focus(name)) && grid.count > 0 && press(Modifiers::NONE, Key::ArrowDown) {
            ctx.memory_mut(|m| m.surrender_focus(name));
            self.pick_at(self.focus.unwrap_or(0), false, false);
            return None;
        }
        if ctx.egui_wants_keyboard_input() {
            return None;
        }
        if press(Modifiers::COMMAND, Key::A) {
            self.pick_all();
        }
        if press(Modifiers::NONE, Key::Backspace) {
            self.up();
            return None;
        }
        let page = 6;
        let last = grid.count.saturating_sub(1);
        for (key, x, y) in [
            (Key::ArrowLeft, -1isize, 0isize),
            (Key::ArrowRight, 1, 0),
            (Key::ArrowUp, 0, -1),
            (Key::ArrowDown, 0, 1),
            (Key::PageUp, 0, -page),
            (Key::PageDown, 0, page),
            (Key::Home, isize::MIN, 0),
            (Key::End, isize::MAX, 0),
        ] {
            let range = press(Modifiers::SHIFT, key);
            if (range || press(Modifiers::NONE, key)) && grid.count > 0 && !(grid.list && x.abs() == 1) {
                let to = match (self.focus, x) {
                    (_, isize::MIN) => 0,
                    (_, isize::MAX) => last,
                    (None, _) => 0,
                    (Some(at), _) => (0..y.unsigned_abs().max(1)).fold(at, |at, _| grid.step(at, x, y.signum())),
                };
                self.pick_at(to, false, range);
            }
        }
        if press(Modifiers::NONE, Key::Enter) {
            let one = self.focus.filter(|_| self.picked.len() == 1).and_then(|n| self.list.get(n)).cloned();
            return match (one, &self.mode) {
                (Some(e), Mode::Save { .. }) if e.folder() => self.open(&e),
                (_, Mode::Save { .. }) => self.save(false),
                (Some(e), _) => self.open(&e),
                (None, _) => self.accept(),
            };
        }
        // letters look for a name
        let text: String = ctx.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.as_str()) } else { None }).collect());
        if !text.trim().is_empty() && self.find.is_none() && self.folder.is_none() && self.path.is_none() {
            self.find = Some(Writing::new(text));
            self.find_at = Some(ctx.input(|i| i.time) + PAUSE);
        }
        None
    }
    fn end_find(&mut self) {
        self.find = None;
        self.find_at = None;
        if !self.ask.find.is_empty() {
            self.scan();
        }
    }
    fn write_path(&mut self) {
        self.path = Some(Writing::new(self.dir.display().to_string()));
    }

    // ---------- the window ----------

    fn parts(&mut self, ui: &mut Ui, window: Rect, t: &'static Tokens, settings: &mut Settings) -> Option<Answer> {
        let mut answer = None;
        let narrow = window.width() < NARROW;
        let title = Rect::from_min_size(window.min, vec2(window.width(), 40.0));
        words(ui, title.left_center() + vec2(S3, 2.0), Align2::LEFT_CENTER, self.title, theme::TEXT_LG, t.text);
        let mut right = inside(ui, title.shrink2(vec2(S2, 0.0)).translate(vec2(0.0, 2.0)), Layout::right_to_left(egui::Align::Center));
        if icon_button(&mut right, t, icon::CLOSE, label::CLOSE, "Esc", false).clicked() {
            answer = Some(Answer::Cancel);
        }
        let bar = Rect::from_min_size(title.left_bottom(), vec2(window.width(), BAR));
        self.bar(ui, bar, narrow, t, settings);
        let foot_height = match self.mode {
            Mode::Save { .. } if window.width() < 440.0 => 88.0,
            Mode::Save { .. } => 60.0,
            Mode::Open { .. } => 52.0,
        };
        let foot = Rect::from_min_max(pos2(window.min.x, window.max.y - foot_height), window.max);
        let middle = Rect::from_min_max(bar.left_bottom(), foot.right_top());
        let side = Self::side_width(window, settings);
        if middle.height() > 20.0 {
            let mut files = middle.with_min_x(middle.min.x + side);
            if matches!(self.mode, Mode::Open { any: true, many: true }) {
                let kinds = files.with_max_y(files.min.y + theme::CONTROL);
                files.min.y = kinds.max.y;
                let mut ui = inside(ui, kinds.shrink2(vec2(S2, 0.0)), Layout::left_to_right(egui::Align::Center));
                for (kind, name) in KINDS {
                    if choice(&mut ui, t, name, self.filter == kind) {
                        self.filter = kind;
                        self.arrange();
                    }
                }
            }
            if let Some(a) = self.files(ui, files, t, settings) {
                answer = Some(a);
            }
            if side > 0.0 {
                self.places(ui, middle.with_max_x(middle.min.x + side), t, settings);
                self.side_edge(ui, middle, side, t, settings);
            }
        }
        let foot_answer = if matches!(self.mode, Mode::Save { .. }) { self.save_foot(ui, foot, t) } else { self.open_foot(ui, foot, t) };
        if narrow && self.side_open {
            let cover = window.with_min_y(bar.max.y);
            let veil = ui.interact(cover, Id::unique("explorer veil"), Sense::click());
            ui.painter().rect_filled(cover, 0.0, t.dim);
            let places = cover.with_max_x(cover.min.x + (cover.width() * 0.86).min(240.0));
            ui.interact(places, Id::unique("explorer places"), Sense::click());
            ui.painter().rect_filled(places, 0.0, t.menu);
            self.places(ui, places, t, settings);
            if veil.clicked() {
                self.side_open = false;
            }
        }
        answer.or(foot_answer)
    }

    fn bar(&mut self, ui: &mut Ui, bar: Rect, narrow: bool, t: &'static Tokens, settings: &mut Settings) {
        let bar = bar.shrink2(vec2(S2, 0.0));
        let mut left = inside(ui, bar, Layout::left_to_right(egui::Align::Center));
        if narrow && icon_button(&mut left, t, icon::PLACES, label::PLACES, "", self.side_open).clicked() {
            self.side_open = !self.side_open;
        }
        if enabled(&mut left, !self.back.is_empty(), |ui| icon_button(ui, t, icon::BACK, label::BACK, "Alt+Left", false)) {
            self.step(true);
        }
        if !narrow && enabled(&mut left, !self.on.is_empty(), |ui| icon_button(ui, t, icon::RIGHT, label::FORWARD, "Alt+Right", false)) {
            self.step(false);
        }
        if !narrow && enabled(&mut left, self.dir.parent().is_some(), |ui| icon_button(ui, t, icon::UP, label::UP, "Backspace", false)) {
            self.up();
        }
        let from = left.min_rect().max.x + S1;
        let mut right = inside(ui, bar.with_min_x(from), Layout::right_to_left(egui::Align::Center));
        let r = icon_button(&mut right, t, icon::OPTIONS, label::OPTIONS, "", self.flat);
        if r.clicked() {
            self.popup = Some((Popup::Options, r.rect.right_bottom() + vec2(0.0, S1), true));
        }
        if !narrow {
            let grid = self.as_grid(settings);
            let (glyph, name) = if grid { (icon::LIST, label::AS_LIST) } else { (icon::GRID, label::AS_GRID) };
            if icon_button(&mut right, t, glyph, name, "", false).clicked() {
                self.set_grid(settings, !grid);
            }
        }
        let pinned = settings.pins.contains(&self.dir);
        if icon_button(&mut right, t, icon::PIN, if pinned { label::UNPIN } else { label::PIN }, "", pinned).clicked() {
            toggle_pins(&mut settings.pins, std::slice::from_ref(&self.dir));
        }
        let finding = self.find.is_some();
        let (glyph, name, key) = if finding { (icon::CLOSE, label::END_SEARCH, "Esc") } else { (icon::SEARCH, label::SEARCH, "Ctrl+F") };
        if icon_button(&mut right, t, glyph, name, key, false).clicked() {
            if finding { self.end_find() } else { self.find = Some(Writing::new("")) }
        }
        let middle = bar.with_min_x(from).with_max_x(right.min_rect().min.x - S1);
        if middle.width() < 24.0 {
            return;
        }
        let mut ui = inside(ui, middle, Layout::left_to_right(egui::Align::Center));
        if let Some(mut f) = self.find.take() {
            let r = field(&mut ui, &mut f.text, label::SEARCH_HINT, middle.width() - 2.0 * S2);
            begin(&r, &mut f, false);
            if r.changed() {
                self.find_at = Some(ui.input(|i| i.time) + PAUSE);
            }
            self.find = Some(f);
            if r.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) || r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                r.surrender_focus();
                self.pick_one(0);
            }
        } else if let Some(mut p) = self.path.take() {
            let r = field(&mut ui, &mut p.text, "", middle.width() - 2.0 * S2);
            begin(&r, &mut p, true);
            if r.changed() {
                p.bad = None;
            }
            if let Some(why) = &p.bad {
                ui.painter().rect_stroke(r.rect, theme::RADIUS, Stroke::new(1.0, t.danger), StrokeKind::Inside);
                r.clone().on_hover_text(why);
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if enter {
                let ask = Ask { dir: typed(&p.text, &self.dir), typed: true, ..Default::default() };
                p.new = true;
                self.path = Some(p);
                self.start(ask);
            } else if !r.lost_focus() {
                self.path = Some(p);
            }
        } else {
            self.crumbs(&mut ui, middle, t);
        }
    }

    /// The path, each part of it a button. The room left of the last ones says that there are more.
    fn crumbs(&mut self, ui: &mut Ui, rect: Rect, t: &Tokens) {
        let empty = ui.interact(rect, Id::unique("explorer path"), Sense::click()).on_hover_cursor(CursorIcon::Text);
        const BETWEEN: f32 = 12.0;
        let parts: Vec<PathBuf> = self.dir.ancestors().map(Path::to_path_buf).filter(|p| !p.as_os_str().is_empty()).collect();
        let last = |n: usize| if n == 0 { (theme::medium(theme::TEXT_MD), t.text) } else { (theme::sans(theme::TEXT_MD), t.muted) };
        let mut shown = vec![];
        let mut room = rect.width();
        for (n, p) in parts.iter().enumerate() {
            let (font, colour) = last(n);
            let g = elide(ui.painter(), &name_of(p), font.clone(), colour, if n == 0 { rect.width() - 2.0 * S1 } else { 1000.0 });
            let width = g.size().x + 2.0 * S1 + if n == 0 { 0.0 } else { BETWEEN };
            // the first one that has no room becomes dots
            let more = n > 0 && width + if n + 1 < parts.len() { 30.0 } else { 0.0 } > room;
            let g = if more { elide(ui.painter(), "…", font, colour, 100.0) } else { g };
            room -= width;
            if !more || room + width > 24.0 {
                shown.push((p.clone(), g, n == 0));
            }
            if more {
                break;
            }
        }
        let mut x = rect.min.x;
        let mut go = None;
        for (p, g, here) in shown.into_iter().rev() {
            let r = Rect::from_min_size(pos2(x, rect.center().y - 12.0), vec2(g.size().x + 2.0 * S1, 24.0));
            let response = ui.interact(r, Id::unique(("crumb", &p)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name_of(&p)));
            if response.hovered() && !here {
                ui.painter().rect_filled(r, theme::RADIUS, t.hover);
            }
            let colour = if here || response.hovered() { t.text } else { t.muted };
            ui.painter().galley_with_override_text_color(pos2(r.min.x + S1, r.center().y - g.size().y / 2.0), g, colour);
            x = r.max.x;
            if !here {
                ui.painter().text(pos2(x + BETWEEN / 2.0, rect.center().y), Align2::CENTER_CENTER, icon::RIGHT, theme::icon_font(10.0), t.muted);
                x += BETWEEN;
            }
            if response.clicked() {
                go = Some((p, here));
            }
        }
        match go {
            Some((_, true)) => self.write_path(),
            Some((p, false)) => {
                let inside = parts.iter().find(|x| x.parent() == Some(&p)).cloned();
                self.go_and_pick(p, inside);
            }
            None if empty.clicked() => self.write_path(),
            None => {}
        }
    }

    // ---------- the left side ----------

    fn side_edge(&mut self, ui: &mut Ui, middle: Rect, side: f32, t: &Tokens, settings: &mut Settings) {
        let x = middle.min.x + side;
        let r = ui.interact(Rect::from_x_y_ranges(x - 3.0..=x + 3.0, middle.y_range()), Id::unique("explorer side"), Sense::drag());
        if r.hovered() || r.dragged() {
            ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
            ui.painter().vline(x, middle.y_range(), Stroke::new(1.0, t.accent));
        }
        if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged()) {
            settings.side = (p.x - middle.min.x).clamp(*SIDE.start(), *SIDE.end());
        }
    }

    // ---------- the files ----------

    fn files(&mut self, ui: &mut Ui, mut rect: Rect, t: &'static Tokens, settings: &mut Settings) -> Option<Answer> {
        let mut answer = None;
        if let Some(mut f) = self.folder.take() {
            let r = rect.with_max_y(rect.min.y + BAR).shrink2(vec2(S2 + S1, 0.0));
            rect.min.y += BAR;
            let mut ui = inside(ui, r, Layout::left_to_right(egui::Align::Center));
            ui.spacing_mut().item_spacing.x = S2;
            ui.label(RichText::new(icon::NEW_FOLDER).font(theme::icon_font(theme::ICON)).color(t.muted));
            let r = field(&mut ui, &mut f.text, label::NEW_FOLDER, (r.width() - 120.0).clamp(60.0, 260.0));
            begin(&r, &mut f, true);
            if r.changed() {
                f.bad = None;
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let make = button(&mut ui, t, label::CREATE, false).clicked() || enter;
            if let Some(why) = &f.bad {
                ui.label(RichText::new(why).font(theme::sans(theme::TEXT_SM)).color(t.danger));
            }
            // a click elsewhere means that it is not wanted
            let left = !make && r.lost_focus() && !ui.input(|i| i.pointer.interact_pos().is_some_and(|p| ui.max_rect().contains(p)));
            f.new |= make;
            if !left {
                self.folder = Some(f);
            }
            if make {
                self.make_folder();
            }
        }
        let grid = self.grid(settings, rect.width() - 2.0 * S2 - S1);
        // narrow lists lose the columns that say least
        let columns = Columns { date: rect.width() > 300.0, kind: rect.width() > 460.0, place: self.flat || !self.ask.find.is_empty() };
        if grid.list && !self.list.is_empty() {
            let head = rect.with_max_y(rect.min.y + 24.0);
            rect.min.y = head.max.y;
            self.head(ui, head.shrink2(vec2(S2, 0.0)), &columns, t);
        }
        let back = ui.interact(rect, Id::unique("explorer files"), Sense::click());
        if back.clicked() {
            self.picked.clear();
            self.focus = None;
        }
        if back.secondary_clicked() {
            self.popup = back.interact_pointer_pos().map(|p| (Popup::Here, p, true));
        }
        if self.list.is_empty() {
            self.nothing(ui, rect, t);
            return None;
        }
        // Ctrl and the wheel change the size of the thumbnails
        let zoom = ui.input(|i| i.zoom_delta()).powf(0.4);
        if !grid.list && zoom != 1.0 && back.contains_pointer() {
            settings.tile = (settings.tile * zoom).clamp(*TILE_RANGE.start(), *TILE_RANGE.end());
        }
        let mut ui = inside(ui, Rect::from_min_max(rect.min + vec2(S2, 0.0), rect.max - vec2(S1, 0.0)), Layout::top_down(egui::Align::Min));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        let now = Local::now();
        let held = ui.input(|i| i.modifiers);
        let mut open = None;
        let show = self.show.take();
        // one place in the list per folder, so that going back finds it where it was
        ScrollArea::vertical().id_salt((&self.dir, &self.ask.find, self.flat)).auto_shrink(false).show_viewport(&mut ui, |ui, view| {
            ui.set_height(grid.height());
            ui.set_width(grid.size[0].x.max(1.0));
            let origin = ui.min_rect().min.to_vec2();
            if let Some(n) = show.filter(|n| *n < grid.count) {
                ui.scroll_to_rect(grid.rect(n).translate(origin).expand(S1), None);
            }
            for n in grid.between(view.min.y, view.max.y) {
                let e = self.list[n].clone();
                let r = grid.rect(n).translate(origin);
                let response = ui.interact(r, Id::unique(("entry", &e.path)), Sense::click_and_drag());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, self.picked.contains(&e.path), &e.name));
                self.entry(ui, r, &e, &response, &grid, &columns, now, t);
                if response.double_clicked() {
                    open = Some(e.clone());
                } else if response.clicked() {
                    self.pick_at(n, held.command, held.shift);
                    self.show = None;
                }
                if response.secondary_clicked() {
                    if !self.picked.contains(&e.path) {
                        self.pick_one(n);
                        self.show = None;
                    }
                    self.popup = response.interact_pointer_pos().map(|p| (Popup::Files, p, true));
                }
                if response.drag_started_by(PointerButton::Primary)
                    && e.folder()
                    && let Some(from) = ui.input(|i| i.pointer.press_origin())
                {
                    let mut dirs: Vec<PathBuf> = self.picked_entries().filter(|x| x.folder()).map(|x| x.path.clone()).collect();
                    if !dirs.contains(&e.path) {
                        dirs = vec![e.path.clone()];
                    }
                    self.drag = Some(Drag { dirs, from, on: false });
                }
            }
        });
        if let Some(e) = open {
            answer = self.open(&e);
        }
        answer
    }

    fn nothing(&mut self, ui: &mut Ui, rect: Rect, t: &'static Tokens) {
        let looking = !self.ask.find.is_empty();
        let (glyph, text, act) = match &self.error {
            Some(e) => (icon::OFFLINE, e.as_str(), Some(label::TRY_AGAIN)),
            None if !self.done => {
                // quick folders never show it
                if ui.input(|i| i.time) - self.since > 0.25 {
                    words(ui, rect.center(), Align2::CENTER_CENTER, label::READING, theme::TEXT_MD, t.muted);
                } else {
                    ui.request_repaint_after(std::time::Duration::from_millis(250));
                }
                return;
            }
            None if looking => (icon::SEARCH, label::NOTHING, None),
            None => (icon::FOLDER, label::EMPTY, (self.filter.is_none() && !self.flat).then_some(label::NEW_FOLDER)),
        };
        if self.folder.is_some() || rect.height() < 60.0 {
            return;
        }
        let y = rect.center().y - 20.0;
        if rect.height() > 160.0 {
            ui.painter().text(pos2(rect.center().x, y - 36.0), Align2::CENTER_CENTER, glyph, theme::icon_font(32.0), t.muted.gamma_multiply(0.6));
        }
        cut_centre(ui, pos2(rect.center().x, y), rect.width() - 2.0 * S3, text, t.muted);
        let Some(act) = act else { return };
        let r = Rect::from_center_size(pos2(rect.center().x, y + 32.0), vec2(120.0, theme::CONTROL));
        let mut ui = inside(ui, r, Layout::top_down(egui::Align::Center));
        if button(&mut ui, t, act, false).clicked() {
            if self.error.is_some() {
                self.scan();
            } else {
                self.folder = Some(Writing::new(label::NEW_FOLDER));
            }
        }
    }

    fn head(&mut self, ui: &mut Ui, rect: Rect, c: &Columns, t: &Tokens) {
        let rect = rect.shrink2(vec2(S2, 0.0));
        let mut sort = None;
        let mut column = |x: f32, text: &str, by: Option<Sort>, right: bool| {
            let on = by == Some(self.sort);
            let align = if right { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            let r = ui.painter().text(pos2(x, rect.center().y), align, text, theme::sans(theme::TEXT_SM), if on { t.text } else { t.muted });
            if on {
                let at = pos2(if right { r.min.x - 8.0 } else { r.max.x + 8.0 }, r.center().y);
                ui.painter().text(at, Align2::CENTER_CENTER, if self.down { icon::DOWN } else { icon::UP }, theme::icon_font(10.0), t.text);
            }
            if by.is_some() && ui.interact(r.expand2(vec2(S1, S1)), Id::unique(("column", text)), Sense::click()).clicked() {
                sort = by;
            }
        };
        let x = c.places(rect);
        column(rect.min.x + 38.0, label::NAME, Some(Sort::Name), false);
        if c.place {
            column(x.date, label::IN_FOLDER, None, false);
        } else if c.date {
            column(x.date, label::MODIFIED, Some(Sort::Date), false);
        }
        if c.kind {
            column(x.kind, label::TYPE, Some(Sort::Type), false);
        }
        column(rect.max.x, label::SIZE, Some(Sort::Size), true);
        if let Some(by) = sort {
            self.sort_by(by);
        }
    }
    /// The same one again turns it round.
    fn sort_by(&mut self, by: Sort) {
        self.down = if self.sort == by { !self.down } else { matches!(by, Sort::Date | Sort::Size) };
        self.sort = by;
        self.arrange();
    }

    #[allow(clippy::too_many_arguments)]
    fn entry(&mut self, ui: &mut Ui, r: Rect, e: &Arc<Entry>, response: &Response, grid: &Grid, c: &Columns, now: chrono::DateTime<Local>, t: &Tokens) {
        let on = self.picked.contains(&e.path);
        let hot = response.hovered() && self.drag.is_none();
        let fade = if self.takes(e) || e.folder() { 1.0 } else { 0.45 };
        let text = if on { t.accent } else { t.text }.gamma_multiply(fade);
        let muted = t.muted.gamma_multiply(fade);
        let p = ui.painter().clone();
        let bare = grid.list || e.folder();
        if bare {
            let fill = match (on, hot, grid.list) {
                (true, ..) => t.accent.gamma_multiply(0.18),
                (_, true, _) => t.hover,
                (_, _, true) => Color32::TRANSPARENT,
                _ => t.raised,
            };
            p.rect_filled(r, theme::RADIUS, fill);
        }
        let k = ui.pixels_per_point();
        if grid.list {
            let inner = r.shrink2(vec2(S2, 0.0));
            let at = Rect::from_center_size(pos2(inner.min.x + 15.0, r.center().y), vec2(30.0, 22.0));
            if !self.picture(&p, at, e, 30.0 * k, 0.0, t) {
                p.text(at.center(), Align2::CENTER_CENTER, glyph(e.kind), theme::icon_font(theme::ICON), if on { t.accent } else { muted });
            }
            let x = c.places(inner);
            let left = inner.min.x + 38.0;
            let end = if c.place || c.date {
                x.date
            } else if c.kind {
                x.kind
            } else {
                inner.max.x - SIZE_COLUMN
            };
            cut(ui, pos2(left, r.center().y), end - left - S3, &e.name, theme::sans(theme::TEXT_MD), text);
            if c.place {
                let up = e.path.parent().filter(|p| *p != self.dir).map(name_of).unwrap_or_default();
                cut(ui, pos2(x.date, r.center().y), COLUMN - S2, &up, theme::sans(theme::TEXT_SM), muted);
            } else if c.date {
                words(ui, pos2(x.date, r.center().y), Align2::LEFT_CENTER, &date_text(e.time, now), theme::TEXT_SM, muted);
            }
            if c.kind {
                cut(ui, pos2(x.kind, r.center().y), COLUMN - S2, &self.kind_text(e), theme::sans(theme::TEXT_SM), muted);
            }
            if !e.folder() {
                p.text(pos2(inner.max.x, r.center().y), Align2::RIGHT_CENTER, size_text(e.size), theme::code(theme::TEXT_SM - 1.0), muted);
            }
        } else if e.folder() {
            p.text(pos2(r.min.x + S2 + 8.0, r.center().y), Align2::CENTER_CENTER, icon::FOLDER, theme::icon_font(theme::ICON), if on { t.accent } else { t.muted });
            cut(ui, pos2(r.min.x + S2 + 16.0 + S2, r.center().y), r.width() - 40.0, &e.name, theme::sans(theme::TEXT_MD), text);
        } else {
            let tile = r.with_max_y(r.max.y - CAPTION);
            p.rect_filled(tile, theme::RADIUS, t.raised);
            if !self.picture(&p, tile, e, tile.width() * k, S2, t) {
                p.text(tile.center(), Align2::CENTER_CENTER, glyph(e.kind), theme::icon_font(24.0), muted);
            }
            let edge = match (on, hot) {
                (true, _) => Stroke::new(1.5, t.accent),
                (_, true) => Stroke::new(1.0, t.border_control),
                _ => Stroke::NONE,
            };
            p.rect_stroke(tile, theme::RADIUS, edge, StrokeKind::Inside);
            let y = r.max.y - 9.0;
            p.text(pos2(r.min.x + 7.0, y), Align2::CENTER_CENTER, glyph(e.kind), theme::icon_font(11.0), muted);
            cut(ui, pos2(r.min.x + 16.0, y), r.width() - 18.0, &e.name, theme::sans(theme::TEXT_SM - 1.0), if on { t.accent } else { muted });
        }
        if hot && !grid.list && !e.folder() {
            response.clone().on_hover_text(format!("{}\n{}  {}", e.name, date_text(e.time, now), size_text(e.size)));
        }
    }
    /// False = there is none, or not yet.
    fn picture(&mut self, p: &egui::Painter, at: Rect, e: &Arc<Entry>, pixels: f32, margin: f32, t: &Tokens) -> bool {
        // a file on the web only is never read for this: that would download it
        if e.away || matches!(e.kind, Kind::Folder | Kind::Other) {
            return false;
        }
        let Some(thumb) = self.thumbs.get(e, pixels) else { return false };
        let Some((texture, size)) = &thumb.picture else { return false };
        tile_picture(p, t, at, texture.id(), *size, thumb.tone, margin);
        true
    }
    fn kind_text(&self, e: &Entry) -> String {
        match e.kind {
            Kind::Folder => label::IN_FOLDER.into(),
            Kind::Own => self.host.own.into(),
            _ => match e.path.extension() {
                Some(x) => x.to_string_lossy().to_uppercase(),
                None => "File".into(),
            },
        }
    }

    // ---------- what opens from it ----------

    fn popup_ui(&mut self, area: Rect, t: &'static Tokens, settings: &mut Settings) -> Option<Answer> {
        let (popup, at, new) = self.popup.take()?;
        let ctx = self.ctx.clone();
        let mut answer = None;
        let mut keep = true;
        let pivot = if matches!(popup, Popup::Options) { Align2::RIGHT_TOP } else { Align2::LEFT_TOP };
        let id = Id::unique("explorer popup");
        ctx.move_to_top(egui::LayerId::new(Order::Foreground, id));
        let r = Area::new(id).order(Order::Foreground).pivot(pivot).fixed_pos(at).constrain_to(area).show(&ctx, |ui| {
            // the window under it has the same colour, so the edge has to be seen
            popover(t).stroke(Stroke::new(1.0, t.border_control)).show(ui, |ui| match &popup {
                Popup::Options => {
                    ui.set_width((area.width() - 3.0 * S2).min(296.0));
                    self.options(ui, t, settings);
                }
                other => {
                    ui.set_width((area.width() - 3.0 * S2).min(224.0));
                    if let Some(a) = self.menu(ui, other, t, settings) {
                        keep = false;
                        answer = a;
                    }
                }
            })
        });
        let outside = !new && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.response.rect.contains(p)));
        if keep && !outside && self.popup.is_none() {
            self.popup = Some((popup, at, false));
        }
        answer
    }

    /// Some = something was picked.
    fn menu(&mut self, ui: &mut Ui, on: &Popup, t: &'static Tokens, settings: &mut Settings) -> Option<Option<Answer>> {
        let mut done = None;
        let mut pin = |ui: &mut Ui, dirs: &[PathBuf], here: bool| {
            let all = dirs.iter().all(|d| settings.pins.contains(d));
            let name = match (all, here) {
                (true, _) => label::UNPIN,
                (_, true) => label::PIN,
                _ => label::PIN_ONE,
            };
            let clicked = row(ui, t, name, "", true, false).clicked();
            if clicked {
                toggle_pins(&mut settings.pins, dirs);
            }
            clicked
        };
        match on {
            Popup::Pin(dir) => {
                if row(ui, t, label::OPEN, "", true, false).clicked() {
                    self.go(dir.clone());
                    done = Some(None);
                }
                if pin(ui, std::slice::from_ref(dir), false) {
                    done = Some(None);
                }
            }
            Popup::Here => {
                if row(ui, t, label::NEW_FOLDER, "Ctrl+Shift+N", self.error.is_none(), false).clicked() {
                    self.folder = Some(Writing::new(label::NEW_FOLDER));
                    done = Some(None);
                }
                if matches!(self.mode, Mode::Open { many: true, .. }) && row(ui, t, label::SELECT_ALL, "Ctrl+A", true, false).clicked() {
                    self.pick_all();
                    done = Some(None);
                }
                line(ui, t);
                if pin(ui, std::slice::from_ref(&self.dir), true) {
                    done = Some(None);
                }
            }
            Popup::Files => {
                let picked: Vec<_> = self.picked_entries().cloned().collect();
                let dirs: Vec<PathBuf> = picked.iter().filter(|e| e.folder()).map(|e| e.path.clone()).collect();
                let one = if let [one] = picked.as_slice() { Some(one.clone()) } else { None };
                if let Some(e) = one.as_ref().filter(|e| e.folder())
                    && row(ui, t, label::OPEN, "Enter", true, false).clicked()
                {
                    done = Some(self.open(e));
                }
                // a folder can be added with everything in it
                let adds = |e: &&Arc<Entry>| if e.folder() { matches!(self.mode, Mode::Open { any: true, many: true }) } else { self.takes(e) };
                let files: Vec<PathBuf> = picked.iter().filter(adds).map(|e| e.path.clone()).collect();
                if matches!(self.mode, Mode::Open { .. }) && !files.is_empty() && row(ui, t, self.ok, "", true, false).clicked() {
                    done = Some(Some(Answer::Files(files)));
                }
                if let Some(e) = one.filter(|e| e.path.parent() != Some(&self.dir))
                    && row(ui, t, label::SHOW, "", true, false).clicked()
                    && let Some(up) = e.path.parent()
                {
                    self.go_and_pick(up.into(), Some(e.path.clone()));
                    done = Some(None);
                }
                if !dirs.is_empty() && pin(ui, &dirs, false) {
                    done = Some(None);
                }
                // on a file in the save window there is nothing else to do
                if row(ui, t, label::NEW_FOLDER, "Ctrl+Shift+N", true, false).clicked() {
                    self.folder = Some(Writing::new(label::NEW_FOLDER));
                    done = Some(None);
                }
            }
            Popup::Options => {}
        }
        done
    }

    fn options(&mut self, ui: &mut Ui, t: &'static Tokens, settings: &mut Settings) {
        let line_of = |ui: &mut Ui, name: &str, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.set_min_height(theme::CONTROL);
                ui.add_space(S1);
                ui.label(RichText::new(name).font(theme::sans(theme::TEXT_SM)).color(t.text));
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.spacing_mut().button_padding.x = S2;
                    add(ui);
                });
            });
        };
        let grid = self.as_grid(settings);
        line_of(ui, label::VIEW, &mut |ui| {
            for (name, as_grid) in [(label::LIST, false), (label::THUMBNAILS, true)] {
                if choice(ui, t, name, grid == as_grid) {
                    self.set_grid(settings, as_grid);
                }
            }
        });
        if grid {
            line_of(ui, label::SIZE, &mut |ui| {
                for (name, width) in TILES.into_iter().rev() {
                    if choice(ui, t, name, settings.tile == width) {
                        settings.tile = width;
                    }
                }
            });
        }
        line_of(ui, label::SORT, &mut |ui| {
            for (by, name) in SORTS.into_iter().rev() {
                if choice(ui, t, name, self.sort == by) {
                    self.sort_by(by);
                }
            }
        });
        line_of(ui, label::FLAT, &mut |ui| {
            ui.add_space(S1);
            if toggle(ui, t, self.flat, label::FLAT) {
                self.flat = !self.flat;
                self.scan();
            }
        });
    }
}

/// What a list says beside the names.
struct Columns {
    date: bool,
    kind: bool,
    /// The folder each one lies in, instead of the date.
    place: bool,
}
struct Places {
    date: f32,
    kind: f32,
}
impl Columns {
    fn places(&self, r: Rect) -> Places {
        let kind = r.max.x - SIZE_COLUMN - if self.kind { COLUMN } else { 0.0 };
        Places { kind, date: kind - COLUMN }
    }
}

/// Take the keys the first time a field is drawn. `all` marks what is in it, to be written over.
fn begin(r: &Response, w: &mut Writing, all: bool) {
    if std::mem::take(&mut w.new) {
        r.request_focus();
        let end = w.text.chars().count();
        let mut state = egui::text_edit::TextEditState::load(&r.ctx, r.id).unwrap_or_default();
        let from = if all { 0 } else { end };
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(from), egui::text::CCursor::new(end))));
        state.store(&r.ctx, r.id);
    }
}
fn select(ui: &Ui, id: Id, to: usize) {
    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(to))));
    state.store(ui.ctx(), id);
}

fn cut_centre(ui: &Ui, at: Pos2, width: f32, text: &str, colour: Color32) {
    let g = elide(ui.painter(), text, theme::sans(theme::TEXT_MD), colour, width);
    ui.painter().galley(at - g.size() / 2.0, g, colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_on_screen_is_drawn() {
        for list in [true, false] {
            let g = Grid::new(640.0, list, 104.0, 30, 40_000);
            for y in [0.0, 100.0, 5000.0, g.height() - 400.0] {
                let seen: Vec<usize> = g.between(y, y + 400.0).collect();
                assert!(seen.len() < 120, "{}", seen.len());
                let all: Vec<usize> = (0..40_000).filter(|n| g.rect(*n).max.y > y && g.rect(*n).min.y < y + 400.0).collect();
                assert!(all.iter().all(|n| seen.contains(n)), "{list} {y}");
            }
        }
    }

    #[test]
    fn arrow_keys_go_through_folders_and_files() {
        // five folders in rows of four, then files in rows of five
        let g = Grid::new(560.0, false, 104.0, 7, 20);
        assert_eq!(g.across, [5, 5]);
        assert_eq!(g.step(0, 0, 1), 5);
        assert_eq!(g.step(6, 0, 1), 8);
        assert_eq!(g.step(8, 0, -1), 6);
        assert_eq!(g.step(3, 0, 1), 6);
        assert_eq!(g.step(19, 0, 1), 19);
        assert_eq!(g.step(0, 0, -1), 0);
        assert_eq!(g.step(0, -1, 0), 0);
        let g = Grid::new(560.0, true, 104.0, 2, 3);
        assert_eq!([g.step(0, 0, 1), g.step(1, 0, 1), g.step(2, 0, 1), g.step(2, 0, -1)], [1, 2, 2, 1]);
    }

    #[test]
    fn sizes_and_dates_are_short() {
        assert_eq!(
            [0, 300, 51_000, 2_340_000, 48_000_000, 1_500_000_000, 412_000_000_000, 3_600_000_000_000].map(size_text),
            ["0 KB", "1 KB", "51 KB", "2.3 MB", "48 MB", "1.5 GB", "412 GB", "3.6 TB"]
        );
        assert_eq!([7, 1234, 1_234_567].map(count_text), ["7", "1,234", "1,234,567"]);
        let now = Local::now();
        assert!(date_text(Some(SystemTime::now()), now).starts_with("Today "));
        assert_eq!(date_text(None, now), "");
        assert_eq!(date_text(Some(SystemTime::now() - std::time::Duration::from_secs(800 * 86400)), now).split(' ').count(), 3);
    }
}
