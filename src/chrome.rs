//! Everything around the canvas: the bar, the menu, search, the media panel and the dialogs.
//! It keeps out of the way: the bar is only there while the pointer is at the top of the window.

use crate::app::App;
use crate::board::{ItemId, MediaKind, Unit};
use crate::doc::{Doc, Next};
use crate::keymap::{Action, COMMANDS, Chord, Keymap, command};
use crate::theme::{self, S1, S2, S3, S4, Tokens, icon};
use egui::{
    Align2, Area, Color32, Frame, Id, Key, Mesh, Order, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
    ViewportCommand, pos2, vec2,
};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// Text shown to the user that is not the name of a command.
mod label {
    pub const DROP: &str = "Drop or paste anything";
    pub const RECENT: &str = "Recent boards";
    pub const SAVE_IN: &str = "Save in";
    pub const OTHER_FOLDER: &str = "Other folder";
    pub const SAVE: &str = "Save";
    pub const CANCEL: &str = "Cancel";
    pub const RENAME: &str = "Rename";
    pub const SEARCH_HINT: &str = "Search commands and media";
    pub const PANEL_HINT: &str = "Search media";
    pub const OPACITY: &str = "Window opacity";
    pub const PRESS_KEY: &str = "Press a key";
    pub const NOTHING: &str = "Nothing found";
    pub const CLEAR_KEY: &str = "Clear";
    pub const RESET_KEY: &str = "Reset";
    pub const SWAP_KEYS: &str = "Swap";
    pub const OPEN_FOLDER: &str = "Open folder";
    pub const CLOSE_FOLDER: &str = "Close folder";
    pub const OPACITY_SHORT: &str = "Opacity";
    pub const END_SOLO: &str = "End solo";
    pub const LIGHT_MODE: &str = "Light mode";
    pub const DARK_MODE: &str = "Dark mode";
    pub const MORE: &str = "More";
    pub const BACK: &str = "Back";
    pub const COPYING: &str = "Copying";
    pub const PREPARING: &str = "Getting the files ready";
    pub const PICK_FOLDER: &str = "Pick a folder";
    pub const NEVER_SAVED: &str = "Not saved yet";
    pub const RESET_KEYS: &str = "Reset all";
    pub const KEEP_OLD: &str = "is already there. Save again to replace it";
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Images,
    Video,
    Vector,
}

enum Popup {
    Menu { at: Pos2, more: bool, new: bool },
    Search { text: String, pick: usize, new: bool },
    Save { name: String, folder: Option<PathBuf>, folders: Vec<PathBuf>, warned: bool, new: bool },
    Name { text: String, new: bool },
    Keys { waiting: Option<&'static str>, taken: Option<Taken> },
    Opacity { at: Pos2, new: bool },
    Updates { at: Pos2, new: bool },
}

/// A key that was pressed for one command but belongs to another.
struct Taken {
    id: &'static str,
    key: Chord,
    by: Action,
}

pub struct Chrome {
    popup: Option<Popup>,
    filter: Filter,
    find: String,
    press: Option<(ItemId, Pos2)>,
}

impl Default for Chrome {
    fn default() -> Self {
        Self { popup: None, filter: Filter::All, find: String::new(), press: None }
    }
}

impl Chrome {
    pub fn modal(&self) -> bool {
        self.popup.is_some()
    }
    pub fn takes_keys(&self) -> bool {
        self.popup.is_some()
    }
    pub fn open_menu(&mut self, at: Pos2) {
        self.popup = Some(Popup::Menu { at, more: false, new: true });
    }
    pub fn ask_search(&mut self) {
        self.popup = Some(Popup::Search { text: String::new(), pick: 0, new: true });
    }
    pub fn ask_name(&mut self, text: String) {
        self.popup = Some(Popup::Name { text, new: true });
    }
    pub fn ask_keys(&mut self) {
        self.popup = Some(Popup::Keys { waiting: None, taken: None });
    }
    pub fn ask_updates(&mut self, at: Pos2) {
        self.popup = Some(Popup::Updates { at, new: true });
    }
    pub fn updates_open(&self) -> bool {
        matches!(self.popup, Some(Popup::Updates { .. }))
    }
    /// It hangs under a button in the bar.
    fn hangs_in_bar(&self) -> bool {
        matches!(self.popup, Some(Popup::Opacity { .. }))
    }
    pub fn ask_opacity(&mut self, at: Pos2) {
        self.popup = Some(Popup::Opacity { at, new: true });
    }
    /// `own` folders belong to what is on this board, `others` were used before.
    pub fn ask_save(&mut self, doc: &Doc, (mut own, others): (Vec<PathBuf>, Vec<PathBuf>)) {
        if let Some(d) = doc.path.as_ref().and_then(|p| p.parent()) {
            own.retain(|f| f != d);
            own.insert(0, d.into());
        }
        // never another customer's folder by itself: with nothing of this board's own, the user picks
        let dull = [dirs::document_dir(), dirs::home_dir()];
        let folder = own.first().or(others.first().filter(|o| others.len() == 1 && dull.iter().flatten().any(|d| d == *o))).cloned();
        let folders: Vec<PathBuf> = own.into_iter().chain(others.into_iter().filter(|o| doc.path.as_ref().and_then(|p| p.parent()) != Some(o))).collect();
        let name = match (&doc.path, &folder) {
            (Some(_), _) => doc.name(),
            // the board is named after the project it lies in
            (None, Some(f)) if !dull.iter().flatten().any(|d| d == f) => format!("{} references", f.file_name().unwrap_or_default().to_string_lossy()).trim().to_string(),
            _ => "References".into(),
        };
        self.popup = Some(Popup::Save { name, folder, folders, warned: false, new: true });
    }
}

// ---------- shared widgets ----------

/// The one icon button.
fn icon_button(ui: &mut Ui, t: &Tokens, glyph: char, name: &str, key: &str, on: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(theme::CONTROL), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let fill = if r.is_pointer_button_down_on() || r.hovered() {
        t.hover
    } else if on {
        t.accent.gamma_multiply(0.18)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, theme::RADIUS, fill);
    if r.has_focus() {
        ui.painter().rect_stroke(rect, theme::RADIUS, Stroke::new(2.0, t.accent), StrokeKind::Inside);
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, theme::icon_font(theme::ICON), if on { t.accent } else { t.text });
    let tip = if key.is_empty() { name.to_string() } else { format!("{name}  {key}") };
    r.on_hover_text(RichText::new(tip).font(theme::sans(theme::TEXT_SM)))
}

/// An icon button with its name on it, for the middle of the bar.
fn tool_button(ui: &mut Ui, t: &Tokens, glyph: char, name: &str, on: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(tool_width(ui, name), theme::CONTROL), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let (fill, colour) = if on { (t.accent.gamma_multiply(0.18), t.accent) } else { (t.raised, t.text) };
    let fill = if r.hovered() { t.hover } else { fill };
    let edge = if r.has_focus() { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, if on { t.accent.gamma_multiply(0.5) } else { t.border }) };
    ui.painter().rect(rect, theme::RADIUS, fill, edge, StrokeKind::Inside);
    ui.painter().text(rect.left_center() + vec2(S2 + theme::ICON / 2.0, 0.0), Align2::CENTER_CENTER, glyph, theme::icon_font(theme::ICON), colour);
    ui.painter().text(rect.left_center() + vec2(S2 + theme::ICON + 6.0, 0.0), Align2::LEFT_CENTER, name, theme::sans(theme::TEXT_MD), colour);
    r
}
fn tool_width(ui: &Ui, name: &str) -> f32 {
    let text = ui.painter().layout_no_wrap(name.into(), theme::sans(theme::TEXT_MD), Color32::WHITE);
    (S2 + theme::ICON + 6.0 + text.size().x + S3).ceil()
}
/// What the board's name keeps in the bar before the names of the buttons go.
const NAME_ROOM: f32 = 120.0;

/// The one row in menus and lists: name left, key or detail right.
pub fn row(ui: &mut Ui, t: &Tokens, text: &str, detail: &str, enabled: bool, marked: bool) -> Response {
    row_with(ui, t, text, (detail, t.muted), enabled, marked)
}

/// A row whose detail has a colour of its own, for what the user should notice.
fn row_with(ui: &mut Ui, t: &Tokens, text: &str, (detail, tint): (&str, Color32), enabled: bool, marked: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), theme::CONTROL), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    if enabled && (r.hovered() || marked) {
        ui.painter().rect_filled(rect, theme::RADIUS, t.hover);
    }
    let colour = if enabled { t.text } else { t.muted.gamma_multiply(0.6) };
    let right = ui.painter().layout_no_wrap(detail.into(), theme::mono(theme::TEXT_SM - 1.0), tint);
    let inner = rect.shrink2(vec2(S2, 0.0));
    let left = elide(ui.painter(), text, theme::sans(theme::TEXT_MD), colour, inner.width() - right.size().x - if detail.is_empty() { 0.0 } else { S3 });
    ui.painter().galley(pos2(inner.min.x, inner.center().y - left.size().y / 2.0), left, colour);
    ui.painter().galley(pos2(inner.max.x - right.size().x, inner.center().y - right.size().y / 2.0), right, tint);
    r
}

pub fn elide(painter: &egui::Painter, text: &str, font: egui::FontId, colour: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    painter.layout_job(job)
}

pub fn line(ui: &mut Ui, t: &Tokens) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.border));
}

pub fn button(ui: &mut Ui, t: &Tokens, text: &str, primary: bool) -> Response {
    let (fill, colour) = if primary { (t.accent, t.on_accent) } else { (t.raised, t.text) };
    ui.add(egui::Button::new(RichText::new(text).font(theme::medium(theme::TEXT_MD)).color(colour)).fill(fill).min_size(vec2(72.0, theme::CONTROL)))
}

pub fn popover(t: &Tokens) -> Frame {
    Frame::new().fill(t.menu).stroke(Stroke::new(1.0, t.border)).corner_radius(theme::RADIUS_POPOVER).inner_margin(S1)
}

fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    ui.add(TextEdit::singleline(text).hint_text(hint).desired_width(width).margin(vec2(S2, 6.0)).font(theme::sans(theme::TEXT_MD)))
}

/// Every word must be somewhere in it.
fn matches(hay: &str, words: &str) -> bool {
    let hay = hay.to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

impl App {
    pub fn chrome_ui(&mut self, ui: &mut Ui, area: Rect) {
        let t = self.tokens();
        if self.doc.board.items().is_empty() && self.imports.is_empty() {
            self.start_screen(ui, area, t);
        }
        if self.prefs.panel && !self.clean {
            self.panel(area, t);
        }
        if !self.clean || self.chrome.hangs_in_bar() {
            self.bar(area, t);
        }
        self.popups(area, t);
        self.toasts_ui(area, t);
        self.update_card(area, t);
        if self.drop_over {
            let p = self.ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::unique("drop")));
            p.rect(area.shrink(4.0), theme::RADIUS_POPOVER, t.accent.gamma_multiply(0.12), Stroke::new(2.0, t.accent), StrokeKind::Inside);
        }
        if self.performance {
            self.numbers(area, t);
        }
    }

    // ---------- the bar ----------

    fn bar(&mut self, area: Rect, t: &'static Tokens) {
        // the pictures have the whole window: it is only there while the pointer is where it lies
        let zone = Rect::from_min_size(area.min, vec2(area.width(), theme::BAR));
        let inside = self.ctx.input(|i| i.pointer.latest_pos().is_some_and(|p| zone.contains(p)));
        let calm = matches!(self.canvas.gesture, crate::canvas::Gesture::None);
        let shown = self.ctx.animate_bool_with_time(Id::unique("bar"), inside && calm || self.chrome.hangs_in_bar(), theme::FADE_TIME);
        if shown <= 0.0 {
            return;
        }
        let rect = Rect::from_min_size(area.min, vec2(area.width(), theme::BAR));
        let mut run = None;
        Area::new(Id::unique("bar")).order(Order::Middle).fixed_pos(area.min).constrain(false).show(&self.ctx.clone(), |ui| {
            ui.set_opacity(shown);
            let drag = ui.interact(rect, Id::unique("bar drag"), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 0.0, t.surface.gamma_multiply(0.94));
            ui.painter().hline(rect.x_range(), rect.max.y, Stroke::new(1.0, t.border));
            if drag.drag_started_by(egui::PointerButton::Primary) {
                self.ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if drag.double_clicked() {
                run = Some(Action::Maximize);
            }
            let inner = rect.shrink2(vec2(S1, S1));
            let narrow = area.width() < 380.0;
            let mut right = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
            right.spacing_mut().item_spacing.x = 2.0;
            let maximized = self.ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            if icon_button(&mut right, t, icon::CLOSE, "Close", "", false).clicked() {
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if icon_button(&mut right, t, icon::MAXIMIZE, if maximized { "Restore" } else { "Maximize" }, &self.keymap.label(Action::Maximize), false).clicked() {
                run = Some(Action::Maximize);
            }
            if area.width() >= 200.0 && icon_button(&mut right, t, icon::MINIMIZE, "Minimize", "", false).clicked() {
                self.ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            right.add_space(S2);
            if !narrow {
                if icon_button(&mut right, t, icon::PANEL, "Media panel", &self.keymap.label(Action::Panel), self.prefs.panel).clicked() {
                    run = Some(Action::Panel);
                }
            }
            let mut room = right.available_rect_before_wrap();
            if area.width() >= 200.0 {
                let opacity = if self.prefs.opacity < 0.999 { format!("{} {:.0}%", label::OPACITY_SHORT, self.prefs.opacity * 100.0) } else { label::OPACITY_SHORT.into() };
                let solo = self.keymap.label(Action::Solo);
                let mut tools = vec![
                    (Action::OnTop, icon::PIN, command(Action::OnTop).name.to_string(), String::new(), self.prefs.on_top),
                    (Action::Opacity, icon::OPACITY, opacity, String::new(), self.prefs.opacity < 0.999),
                ];
                if self.solo.is_some() {
                    tools.push((Action::Solo, icon::SOLO, label::END_SOLO.into(), solo, true));
                }
                let gaps = S1 * (tools.len() - 1) as f32;
                let wide = tools.iter().map(|b| tool_width(ui, &b.2)).sum::<f32>() + gaps;
                // in the middle of the window, with names as long as the board's own name has room too
                let half = (rect.center().x - inner.min.x - NAME_ROOM).min(room.max.x - S2 - rect.center().x);
                let named = wide / 2.0 <= half;
                let width = if named { wide } else { theme::CONTROL * tools.len() as f32 + gaps };
                let left = (rect.center().x - width / 2.0).min(room.max.x - S2 - width).max(inner.min.x);
                let mut middle = ui.new_child(
                    UiBuilder::new().max_rect(Rect::from_min_size(pos2(left, inner.min.y), vec2(width, inner.height()))).layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                middle.spacing_mut().item_spacing.x = S1;
                for (action, glyph, name, key, on) in tools {
                    let r = if named { tool_button(&mut middle, t, glyph, &name, on) } else { icon_button(&mut middle, t, glyph, &name, &key, on) };
                    if r.clicked() {
                        match action {
                            Action::Opacity => self.chrome.popup = Some(Popup::Opacity { at: r.rect.left_bottom(), new: true }),
                            Action::Solo => self.end_solo(),
                            a => run = Some(a),
                        }
                    }
                }
                room.max.x = left;
            }
            let name = self.doc.name();
            let state = if self.doc.path.is_none() && !self.doc.board.items().is_empty() {
                label::NEVER_SAVED.to_string()
            } else {
                self.doc.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
            };
            let at = Rect::from_min_max(pos2(rect.min.x + S1, inner.min.y), pos2((room.max.x - S2).max(rect.min.x + S1), inner.max.y));
            if at.width() > 40.0 && !self.doc.board.items().is_empty() {
                let dot = if self.doc.unsaved() { " •" } else { "" };
                let g = elide(ui.painter(), &format!("{name}{dot}"), theme::medium(theme::TEXT_MD), t.text, at.width() - 2.0 * S2);
                let hot = Rect::from_min_size(at.min, vec2(g.size().x + 2.0 * S2, at.height()));
                let r = ui.interact(hot, Id::unique("board name"), Sense::click()).on_hover_text(state);
                if r.hovered() {
                    ui.painter().rect_filled(hot, theme::RADIUS, t.hover);
                }
                ui.painter().galley(pos2(hot.min.x + S2, hot.center().y - g.size().y / 2.0), g, t.text);
                if r.clicked() {
                    run = Some(Action::SaveAs);
                }
            }
        });
        if let Some(a) = run {
            self.run(a, area);
        }
    }

    // ---------- empty ----------

    fn start_screen(&mut self, ui: &mut Ui, area: Rect, t: &'static Tokens) {
        let mut open = None;
        let mut resume = None;
        let width = (area.width() - 2.0 * S4).min(360.0);
        let lists = area.height() > 260.0 && area.width() > 220.0;
        // what was never saved is always there to pick, however many
        let count = if lists || !self.left_behind.is_empty() { self.left_behind.len() + self.prefs.recent.len().min(6) } else { 0 };
        let height = 72.0 + if count > 0 { 44.0 + count as f32 * (theme::CONTROL + S1) } else { 0.0 };
        let top = (area.center().y - height / 2.0).max(area.min.y + theme::BAR + S2);
        let search = format!("{}  {}", command(Action::Search).name, self.keymap.label(Action::Search));
        let rect = Rect::from_min_size(pos2(area.center().x - width / 2.0, top), vec2(width, (area.max.y - top).max(0.0)));
        let p = ui.painter().clone();
        p.text(pos2(area.center().x, top + 12.0), Align2::CENTER_CENTER, label::DROP, theme::medium(theme::TEXT_LG), t.text);
        p.text(pos2(area.center().x, top + 36.0), Align2::CENTER_CENTER, search, theme::sans(theme::TEXT_SM), t.muted);
        if count == 0 {
            return;
        }
        let mut list = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(rect.min.x, top + 72.0), rect.max)));
        list.label(RichText::new(label::RECENT).font(theme::sans(theme::TEXT_SM)).color(t.muted));
        ScrollArea::vertical().auto_shrink(false).show(&mut list, |list| {
            for r in &self.left_behind {
                let name = r.project.as_ref().and_then(|p| p.file_stem()).map_or_else(|| "Unsaved board".to_string(), |s| s.to_string_lossy().into_owned());
                let word = if r.items == 1 { "item" } else { "items" };
                if row(list, t, &name, &format!("{} {word}, {}, not saved", r.items, ago(r.modified)), true, false).clicked() {
                    resume = Some(r.work.clone());
                }
            }
            for path in self.prefs.recent.iter().take(6) {
                let folder = path.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy().into_owned();
                if row(list, t, &path.file_stem().unwrap_or_default().to_string_lossy(), &folder, true, false).on_hover_text(path.display().to_string()).clicked() {
                    open = Some(path.clone());
                }
            }
        });
        if let Some(work) = resume {
            self.go(Next::Resume(work));
        }
        if let Some(path) = open {
            self.go(Next::Open(path));
        }
    }

    // ---------- the media panel ----------

    fn panel(&mut self, area: Rect, t: &'static Tokens) {
        let width = panel_width(area);
        let rect = Rect::from_min_max(pos2(area.max.x - width, area.min.y), area.max);
        let mut out = false;
        Area::new(Id::unique("panel")).order(Order::Middle).fixed_pos(rect.min).constrain(false).show(&self.ctx.clone(), |ui| {
            ui.set_min_size(rect.size());
            ui.set_max_size(rect.size());
            ui.interact(rect, Id::unique("panel back"), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 0.0, t.surface);
            ui.painter().vline(rect.min.x, rect.y_range(), Stroke::new(1.0, t.border));
            let mut ui = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(rect.min + vec2(0.0, theme::BAR), rect.max).shrink(S2)));
            let ui = &mut ui;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (f, name) in [(Filter::All, "All"), (Filter::Images, "Images"), (Filter::Video, "Video"), (Filter::Vector, "Vector")] {
                    let on = self.chrome.filter == f;
                    let text = RichText::new(name).font(theme::sans(theme::TEXT_SM)).color(if on { t.accent } else { t.muted });
                    if ui
                        .add(egui::Button::new(text).fill(if on { t.accent.gamma_multiply(0.18) } else { Color32::TRANSPARENT }).stroke(Stroke::NONE).min_size(vec2(0.0, 24.0)))
                        .clicked()
                    {
                        self.chrome.filter = f;
                    }
                }
            });
            let mut find = std::mem::take(&mut self.chrome.find);
            field(ui, &mut find, label::PANEL_HINT, f32::INFINITY);
            self.chrome.find = find;
            ui.add_space(S1);
            let list: Vec<_> = self
                .doc
                .board
                .items()
                .iter()
                .rev()
                .filter_map(|i| {
                    let m = self.doc.media(i)?;
                    let fits = match self.chrome.filter {
                        Filter::All => true,
                        Filter::Images => m.kind == MediaKind::Image,
                        Filter::Video => matches!(m.kind, MediaKind::Video | MediaKind::Animation),
                        Filter::Vector => m.kind == MediaKind::Vector || m.kind == MediaKind::File,
                    };
                    (fits && matches(&format!("{} {} {}", i.name, m.ext, m.name), &self.chrome.find)).then(|| (i.clone(), m))
                })
                .collect();
            if list.is_empty() {
                ui.label(RichText::new(label::NOTHING).font(theme::sans(theme::TEXT_SM)).color(t.muted));
            }
            let columns = 2;
            let cell = (rect.width() - 2.0 * S2 - S2 - S1) / columns as f32;
            let high = cell * 0.8 + 20.0;
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, high, list.len().div_ceil(columns), |ui, rows| {
                for n in rows {
                    ui.horizontal(|ui| {
                        for (item, m) in list.iter().skip(n * columns).take(columns) {
                            let (r, response) = ui.allocate_exact_size(vec2(cell, high), Sense::click_and_drag());
                            let tile = Rect::from_min_size(r.min, vec2(cell, high - 20.0));
                            let on = self.doc.board.is_selected(item.id);
                            ui.painter().rect_filled(tile, theme::RADIUS, t.raised);
                            let k = self.ctx.pixels_per_point();
                            if let Some(id) = self.doc.pictures.get(m, cell * k, 1e7).filter(|_| m.kind != MediaKind::File) {
                                let s = vec2(m.width, m.height);
                                let s = s * ((tile.width() - 8.0) / s.x).min((tile.height() - 8.0) / s.y);
                                if let Some(tone) = self.doc.pictures.tone(&m.hash)
                                    && if t.dark { tone < 0.22 } else { tone > 0.85 }
                                {
                                    ui.painter().rect_filled(tile, theme::RADIUS, t.plate);
                                }
                                let mut mesh = Mesh::with_texture(id);
                                mesh.add_rect_with_uv(Rect::from_center_size(tile.center(), s), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                                ui.painter().add(Shape::mesh(mesh));
                            } else {
                                ui.painter().text(tile.center(), Align2::CENTER_CENTER, icon::FILE, theme::icon_font(20.0), t.muted);
                            }
                            let stroke = if on {
                                Stroke::new(1.5, t.accent)
                            } else if response.hovered() {
                                Stroke::new(1.0, t.border_control)
                            } else {
                                Stroke::NONE
                            };
                            ui.painter().rect_stroke(tile, theme::RADIUS, stroke, StrokeKind::Inside);
                            let kind = match m.kind {
                                MediaKind::Image => icon::IMAGE,
                                MediaKind::Video | MediaKind::Animation => icon::FILM,
                                _ => icon::VECTOR,
                            };
                            ui.painter().text(pos2(r.min.x + 7.0, r.max.y - 9.0), Align2::CENTER_CENTER, kind, theme::icon_font(11.0), t.muted);
                            let g = elide(ui.painter(), &item.name, theme::sans(theme::TEXT_SM - 1.0), t.muted, cell - 18.0);
                            ui.painter().galley(pos2(r.min.x + 16.0, r.max.y - 9.0 - g.size().y / 2.0), g, t.muted);

                            let held = self.ctx.input(|i| i.modifiers);
                            if response.clicked() {
                                self.doc.board.select(Some(item.id), held.command);
                                if !held.command {
                                    self.doc.board.reveal(item.id);
                                }
                                if !held.command {
                                    self.focus(area, false);
                                }
                            }
                            if response.secondary_clicked()
                                && let Some(p) = response.interact_pointer_pos()
                            {
                                if !on {
                                    self.doc.board.select(Some(item.id), false);
                                }
                                self.chrome.open_menu(p);
                            }
                            if response.drag_started()
                                && let Some(p) = response.interact_pointer_pos()
                            {
                                self.chrome.press = Some((item.id, p));
                            }
                        }
                    });
                }
            });
            // from the panel straight into another program
            if let Some((id, from)) = self.chrome.press {
                let (p, down) = self.ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
                if !down {
                    self.chrome.press = None;
                } else if p.is_some_and(|p| (p - from).length() > 8.0) {
                    if !self.doc.board.is_selected(id) {
                        self.doc.board.selection = [id].into();
                    }
                    self.chrome.press = None;
                    out = true;
                }
            }
        });
        if out {
            self.drag_out(None);
        }
    }

    // ---------- popups ----------

    fn popups(&mut self, area: Rect, t: &'static Tokens) {
        let Some(mut popup) = self.chrome.popup.take() else { return };
        // what is picked in the menu opens where the menu was
        let menu = if let Popup::Menu { at, .. } = &popup { Some(*at) } else { None };
        let ctx = self.ctx.clone();
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut run: Option<Action> = None;
        let mut keep = true;
        let (rect, new) = match &mut popup {
            Popup::Menu { at, more, new } => {
                let r = Area::new(Id::unique("menu")).order(Order::Foreground).fixed_pos(*at).constrain_to(area).show(&ctx, |ui| {
                    popover(t).show(ui, |ui| {
                        ui.set_width(224.0);
                        let high = area.height() - 24.0;
                        ui.set_max_height(high);
                        ScrollArea::vertical().max_height(high).show(ui, |ui| run = self.menu(ui, t, more));
                    })
                });
                if run.is_some() {
                    keep = false;
                }
                (r.response.rect, new)
            }
            Popup::Opacity { at, new } => {
                let r = Area::new(Id::unique("opacity")).order(Order::Foreground).fixed_pos(*at + vec2(0.0, S1)).constrain_to(area).show(&ctx, |ui| {
                    popover(t).inner_margin(S3).show(ui, |ui| {
                        ui.set_width(200.0);
                        ui.label(RichText::new(label::OPACITY).font(theme::sans(theme::TEXT_SM)).color(t.muted));
                        let mut percent = (self.prefs.opacity * 100.0).round();
                        ui.spacing_mut().slider_width = 140.0;
                        let s = ui.add(egui::Slider::new(&mut percent, 15.0..=100.0).step_by(1.0).suffix("%").fixed_decimals(0).trailing_fill(true));
                        if s.changed() {
                            self.prefs.opacity = percent / 100.0;
                            self.desktop.set_opacity(self.prefs.opacity);
                        }
                        if s.drag_stopped() {
                            self.prefs.save();
                        }
                        line(ui, t);
                        if row(ui, t, command(Action::ClickThrough).name, "", true, false).clicked() {
                            run = Some(Action::ClickThrough);
                            keep = false;
                        }
                    })
                });
                (r.response.rect, new)
            }
            Popup::Search { text, pick, new } => {
                let width = (area.width() - 2.0 * S3).min(420.0);
                let at = pos2(area.center().x - width / 2.0, area.min.y + theme::BAR + S2);
                let mut choice = None;
                let r = Area::new(Id::unique("search")).order(Order::Foreground).fixed_pos(at).constrain_to(area).show(&ctx, |ui| {
                    popover(t).show(ui, |ui| {
                        ui.set_width(width - 2.0 * S1);
                        // the room there is, not the room the last, shorter list took
                        let high = (area.height() - theme::BAR - 80.0).clamp(60.0, 380.0);
                        ui.set_max_height(high + 60.0);
                        let f = field(ui, text, label::SEARCH_HINT, f32::INFINITY);
                        f.request_focus();
                        if f.changed() {
                            *pick = 0;
                        }
                        let found = self.search(text);
                        let (up, down, enter) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::Enter)));
                        if down {
                            *pick += 1;
                        }
                        if up {
                            *pick = pick.saturating_sub(1);
                        }
                        *pick = (*pick).min(found.len().saturating_sub(1));
                        if found.is_empty() {
                            row(ui, t, label::NOTHING, "", false, false);
                        }
                        ScrollArea::vertical().max_height(high).show(ui, |ui| {
                            for (n, hit) in found.iter().enumerate() {
                                let r = row(ui, t, &hit.name, &hit.detail, hit.enabled, n == *pick);
                                if n == *pick && (up || down) {
                                    r.scroll_to_me(None);
                                }
                                if r.clicked() || enter && n == *pick && hit.enabled {
                                    choice = Some(hit.what.clone());
                                }
                            }
                        });
                    })
                });
                match choice {
                    Some(Found::Command(a)) => {
                        run = Some(a);
                        keep = false;
                    }
                    Some(Found::Item(id)) => {
                        self.doc.board.reveal(id);
                        self.doc.board.select(Some(id), false);
                        self.focus(area, false);
                        keep = false;
                    }
                    Some(Found::Board(p)) => {
                        self.go(Next::Open(p));
                        keep = false;
                    }
                    None => {}
                }
                (r.response.rect, new)
            }
            Popup::Name { text, new } => {
                let mut done = false;
                let r = dialog(&ctx, area, t, 300.0, false, |ui| {
                    ui.label(RichText::new(label::RENAME).font(theme::medium(theme::TEXT_LG)));
                    let f = field(ui, text, "", f32::INFINITY);
                    if *new {
                        f.request_focus();
                    }
                    done = ui.input(|i| i.key_pressed(Key::Enter));
                    ui.add_space(S2);
                    ui.horizontal(|ui| {
                        done |= button(ui, t, label::RENAME, true).clicked();
                        keep = !button(ui, t, label::CANCEL, false).clicked();
                    });
                });
                if done && !text.trim().is_empty() {
                    let name = text.trim().to_string();
                    match self.doc.board.selected_folder() {
                        Some(f) => self.doc.board.rename_folder(f, &name),
                        None => self.doc.board.edit_selected(|i| i.name.clone_from(&name)),
                    }
                    keep = false;
                }
                (r, new)
            }
            Popup::Save { name, folder, folders, warned, new } => {
                let mut done = false;
                let r = dialog(&ctx, area, t, 400.0, false, |ui| {
                    ui.label(RichText::new(label::SAVE).font(theme::medium(theme::TEXT_LG)));
                    let f = field(ui, name, "", f32::INFINITY);
                    if *new {
                        f.request_focus();
                    }
                    if f.changed() {
                        *warned = false;
                    }
                    ui.add_space(S1);
                    ui.label(RichText::new(label::SAVE_IN).font(theme::sans(theme::TEXT_SM)).color(t.muted));
                    for f in folders.iter() {
                        let on = folder.as_ref() == Some(f);
                        let last = f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().into_owned());
                        let up = f.parent().map(|p| p.display().to_string()).unwrap_or_default();
                        let up = if up.chars().count() > 34 { format!("…{}", up.chars().skip(up.chars().count() - 33).collect::<String>()) } else { up };
                        let r = row(ui, t, &last, &up, true, false).on_hover_text(f.display().to_string());
                        if on {
                            ui.painter().rect_stroke(r.rect, theme::RADIUS, Stroke::new(1.5, t.accent), StrokeKind::Inside);
                        }
                        if r.clicked() {
                            *folder = Some(f.clone());
                            *warned = false;
                        }
                    }
                    if row(ui, t, label::OTHER_FOLDER, "", true, false).clicked() {
                        let mut d = rfd::FileDialog::new();
                        if let Some(f) = folder.as_ref() {
                            d = d.set_directory(f);
                        }
                        if let Some(p) = d.pick_folder() {
                            folders.retain(|f| *f != p);
                            folders.insert(0, p.clone());
                            *folder = Some(p);
                        }
                    }
                    if *warned {
                        ui.label(RichText::new(format!("{name} {}", label::KEEP_OLD)).font(theme::sans(theme::TEXT_SM)).color(t.danger));
                    }
                    ui.add_space(S2);
                    ui.horizontal(|ui| {
                        done = button(ui, t, label::SAVE, true).clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                        keep = !button(ui, t, label::CANCEL, false).clicked();
                    });
                });
                if done && folder.is_none() {
                    *folder = rfd::FileDialog::new().set_title(label::PICK_FOLDER).pick_folder();
                }
                if done
                    && let Some(f) = folder
                    && !name.trim().is_empty()
                {
                    let path = f.join(format!("{}.{}", crate::paths::safe_name(name), crate::store::EXTENSION));
                    if path.exists() && !*warned && self.doc.path.as_ref() != Some(&path) {
                        *warned = true;
                    } else {
                        self.save_to(path);
                        keep = false;
                    }
                }
                (r, new)
            }
            Popup::Updates { at, new } => {
                let Some(u) = &mut self.updates else { return };
                let (r, stay) = u.popover(&ctx, area, *at, t);
                keep = stay;
                (r, new)
            }
            Popup::Keys { waiting, taken } => {
                let r = self.keys_dialog(&ctx, area, t, waiting, taken);
                // Esc while waiting for a key means that key is not wanted
                if escape && waiting.is_some() {
                    *waiting = None;
                    self.chrome.popup = Some(popup);
                    return;
                }
                (r, &mut false)
            }
        };
        let fresh = std::mem::take(new);
        let outside = !fresh && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)));
        if keep && !escape && !outside && self.chrome.popup.is_none() {
            self.chrome.popup = Some(popup);
        }
        if let Some(a) = run {
            self.run(a, area);
            if let (Some(menu), Some(Popup::Updates { at, .. })) = (menu, &mut self.chrome.popup) {
                *at = menu;
            }
        }
    }

    fn menu(&self, ui: &mut Ui, t: &Tokens, more: &mut bool) -> Option<Action> {
        use Action::*;
        let board: &[&[Action]] = &[
            &[Paste, Import, Note],
            &[FrameAll, Arrange, SelectAll, SelectVectors],
            &[Panel, OnTop, Opacity, CleanView, ClickThrough, Theme],
            &[New, Open, Save, SaveAs],
            &[Search, Keys, Updates],
        ];
        let item: &[&[Action]] = &[&[Copy, CopyImage, CopyFile, CopyOutlines], &[Focus, Solo, Crop], &[Group, Ungroup, Arrange], &[Rename, Reveal, Relink, OpenLink], &[Delete]];
        let folder: &[&[Action]] = &[&[OpenFolder, Ungroup, Rename], &[Copy, CopyImage, CopyFile], &[Focus, Solo, Arrange], &[Delete]];
        let rest: &[&[Action]] = &[&[Cut, Duplicate], &[Front, Back, SameHeight], &[MirrorX, MirrorY], &[ResetScale, ResetRotation, ResetCrop], &[FitWindow, Opacity]];
        let mut picked = None;
        let selected: Vec<_> = self.doc.board.selected().collect();
        if *more && row(ui, t, label::BACK, "", true, false).clicked() {
            *more = false;
        }
        let parts = if selected.is_empty() {
            board
        } else if *more {
            rest
        } else if self.doc.board.selected_folder().is_some() {
            folder
        } else {
            item
        };
        // what can't matter here is left out
        let fits = |a: &Action| match a {
            Ungroup => self.doc.board.selected_units().iter().any(|u| matches!(u, Unit::Folder(_))),
            Group | Arrange | SameHeight if !selected.is_empty() => selected.len() > 1,
            CopyOutlines => selected.len() == 1 && self.doc.media(selected[0]).is_some_and(|m| m.ext.starts_with("svg")),
            Relink => selected.len() == 1 && self.doc.media(selected[0]).is_some_and(|m| self.doc.store.missing(&m)),
            Arrange | SelectAll | FrameAll | SelectVectors | SaveAs => !self.doc.board.items().is_empty(),
            ResetCrop => selected.iter().any(|i| i.cropped()),
            ResetRotation => selected.iter().any(|i| i.rot != 0.0),
            OpenLink => selected.iter().any(|i| self.link_of(i).is_some()),
            Crop | CopyImage | CopyFile | Reveal => selected.iter().any(|i| i.media().is_some()),
            Updates => self.updates.is_some(),
            _ => true,
        };
        let parts: Vec<Vec<Action>> = parts.iter().map(|p| p.iter().copied().filter(|a| fits(a)).collect::<Vec<_>>()).filter(|p| !p.is_empty()).collect();
        for (n, part) in parts.iter().enumerate() {
            // before Delete, which stays last
            if !selected.is_empty() && !*more && n + 1 == parts.len() && row(ui, t, label::MORE, "", true, false).clicked() {
                *more = true;
            }
            if n > 0 {
                line(ui, t);
            }
            for a in part {
                let name = match a {
                    OpenFolder if self.doc.board.selected_folder().and_then(|f| self.doc.board.folder(f)).is_some_and(|f| f.closed) => label::OPEN_FOLDER,
                    OpenFolder => label::CLOSE_FOLDER,
                    Theme if t.dark => label::LIGHT_MODE,
                    Theme => label::DARK_MODE,
                    a => command(*a).name,
                };
                let news = self.updates.as_ref().filter(|_| *a == Updates).and_then(|u| u.status());
                let detail = news.map_or_else(|| (self.keymap.label(*a), t.muted), |n| (n, t.accent));
                if row_with(ui, t, name, (&detail.0, detail.1), true, false).clicked() {
                    picked = Some(*a);
                }
            }
        }
        picked
    }

    fn search(&self, text: &str) -> Vec<Hit> {
        let mut out: Vec<Hit> = Vec::new();
        for c in COMMANDS.iter().filter(|c| c.action != Action::Search) {
            if matches(&format!("{} {}", c.name, c.also), text) {
                let score = if c.name.to_lowercase().starts_with(&text.trim().to_lowercase()) { 0 } else { 1 };
                out.push(Hit { what: Found::Command(c.action), name: c.name.into(), detail: self.keymap.label(c.action), enabled: self.why_not(c.action), score });
            }
        }
        if !text.trim().is_empty() {
            for i in self.doc.board.items().iter().rev() {
                let ext = self.doc.media(i).map(|m| m.ext.clone()).unwrap_or_else(|| "note".into());
                if matches(&format!("{} {ext}", i.name), text) {
                    out.push(Hit { what: Found::Item(i.id), name: i.name.clone(), detail: ext, enabled: true, score: 2 });
                }
            }
            for p in &self.prefs.recent {
                let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                if matches(&name, text) {
                    out.push(Hit { what: Found::Board(p.clone()), name, detail: "board".into(), enabled: true, score: 3 });
                }
            }
        }
        // what can't run now sits below everything that can
        out.sort_by_key(|h| (!h.enabled, h.score));
        out.truncate(80);
        out
    }

    fn keys_dialog(&mut self, ctx: &egui::Context, area: Rect, t: &'static Tokens, waiting: &mut Option<&'static str>, taken: &mut Option<Taken>) -> Rect {
        // None = back to the default
        let mut change: Vec<(&'static str, Option<String>)> = vec![];
        let mut reset = false;
        if let Some(id) = *waiting {
            let pressed = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } if *key != Key::Escape => Some(Chord::new(*modifiers, *key)),
                    _ => None,
                })
            });
            if let Some(chord) = pressed {
                match self.keymap.action(chord) {
                    // never two actions on one key, and never silently
                    Some(a) if command(a).id != id => *taken = Some(Taken { id, key: chord, by: a }),
                    _ => {
                        change.push((id, Some(chord.text())));
                        *taken = None;
                    }
                }
                *waiting = None;
            }
        }
        let rect = dialog(ctx, area, t, 420.0, true, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(command(Action::Keys).name).font(theme::medium(theme::TEXT_LG)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.prefs.keys.0.is_empty() && button(ui, t, label::RESET_KEYS, false).clicked() {
                        reset = true;
                    }
                });
            });
            if let Some(x) = &*taken {
                let mut swap = false;
                ui.horizontal(|ui| {
                    let text = format!("{} is already {}", x.key.label(), command(x.by).name);
                    ui.label(RichText::new(text).font(theme::sans(theme::TEXT_SM)).color(t.danger));
                    swap = button(ui, t, label::SWAP_KEYS, false).clicked();
                });
                if swap {
                    let old = COMMANDS.iter().find(|c| c.id == x.id).and_then(|c| self.keymap.key_of(c.action)).map(Chord::text).unwrap_or_default();
                    change = vec![(command(x.by).id, Some(old)), (x.id, Some(x.key.text()))];
                    *taken = None;
                }
            }
            let high = (area.height() - 130.0).clamp(60.0, 460.0);
            ScrollArea::vertical().max_height(high).show(ui, |ui| {
                for c in COMMANDS {
                    let key = if *waiting == Some(c.id) { label::PRESS_KEY.to_string() } else { self.keymap.label(c.action) };
                    let r = row(ui, t, c.name, &key, true, *waiting == Some(c.id));
                    if r.clicked() {
                        *waiting = Some(c.id);
                        *taken = None;
                    }
                    if *waiting == Some(c.id) {
                        ui.horizontal(|ui| {
                            if !self.keymap.label(c.action).is_empty() && button(ui, t, label::CLEAR_KEY, false).clicked() {
                                change.push((c.id, Some(String::new())));
                                *waiting = None;
                            }
                            if self.prefs.keys.0.contains_key(c.id) && button(ui, t, label::RESET_KEY, false).clicked() {
                                change.push((c.id, None));
                                *waiting = None;
                            }
                        });
                    }
                }
                line(ui, t);
                for (what, how) in MOUSE {
                    row(ui, t, what, how, true, false);
                }
            });
        });
        if reset {
            self.prefs.keys.0.clear();
        }
        if reset || !change.is_empty() {
            for (id, key) in change {
                let standard = COMMANDS.iter().find(|c| c.id == id).map(|c| c.key);
                match key {
                    Some(k) if Some(k.as_str()) != standard => _ = self.prefs.keys.0.insert(id.into(), k),
                    // its own key again, unless another command has taken it meanwhile
                    _ => _ = self.prefs.keys.0.remove(id),
                }
            }
            self.keymap = Keymap::new(&self.prefs.keys);
            self.prefs.save();
        }
        rect
    }

    // ---------- messages ----------

    fn toasts_ui(&mut self, area: Rect, t: &'static Tokens) {
        let now = self.time();
        self.toasts.retain(|x| x.until > now);
        let p = self.ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("toasts")));
        let mut y = area.max.y - S4;
        let mut lines: Vec<(String, bool)> = self.toasts.iter().map(|x| (x.text.clone(), x.bad)).collect();
        if self.copying.is_some() {
            lines.push((label::COPYING.into(), false));
        }
        if self.outgoing.is_some() {
            lines.push((label::PREPARING.into(), false));
        }
        for i in &self.imports {
            let (done, total) = (i.done.load(Ordering::Relaxed), i.total.load(Ordering::Relaxed));
            lines.push((if total > 1 { format!("Adding {done} of {total}") } else { "Adding".into() }, false));
        }
        for (text, bad) in lines.iter().rev() {
            let g = p.layout(text.clone(), theme::sans(theme::TEXT_MD), t.text, (area.width() - 64.0).clamp(80.0, 460.0));
            let size = g.size() + vec2(2.0 * S3, 2.0 * S2);
            let r = Rect::from_min_size(pos2(area.center().x - size.x / 2.0, y - size.y), size);
            p.rect(r, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, if *bad { t.danger } else { t.border }), StrokeKind::Inside);
            p.galley(r.min + vec2(S3, S2), g, t.text);
            y = r.min.y - S1;
        }
        if let Some(next) = self.toasts.iter().map(|x| x.until - now).min_by(f64::total_cmp) {
            self.ctx.request_repaint_after(std::time::Duration::from_secs_f64(next.max(0.01)));
        }
    }

    fn numbers(&self, area: Rect, t: &Tokens) {
        let s = self.doc.pictures.stats();
        let mut f: Vec<f32> = self.frames.iter().copied().collect();
        f.sort_by(f32::total_cmp);
        let at = |q: f32| f.get(((f.len().max(1) - 1) as f32 * q) as usize).copied().unwrap_or(0.0);
        let text = format!(
            "{} items, {} drawn\n{} pictures, {} MB, {} waiting\n{} playing\n{:.1} ms, worst {:.1}, {:.0} fps",
            self.doc.board.items().len(),
            self.canvas.drawn,
            s.textures,
            s.bytes >> 20,
            s.waiting,
            self.doc.players.count(),
            at(0.5),
            at(0.99),
            1.0 / self.ctx.input(|i| i.stable_dt).max(1e-4)
        );
        let p = self.ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("numbers")));
        let g = p.layout_no_wrap(text, theme::mono(theme::TEXT_SM), t.text);
        let r = Rect::from_min_size(area.left_bottom() - vec2(-S2, g.size().y + 2.0 * S2 + S2), g.size() + Vec2::splat(2.0 * S2));
        p.rect(r, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, t.border), StrokeKind::Inside);
        p.galley(r.min + Vec2::splat(S2), g, t.text);
    }
}

const MOUSE: &[(&str, &str)] = &[
    ("Zoom", "Wheel"),
    ("Pan", "Middle drag"),
    ("Pan sideways", "Ctrl + wheel"),
    ("Pan up and down", "Shift + wheel"),
    ("Zoom by dragging", "Ctrl + middle drag"),
    ("Add to selection", "Ctrl + click"),
    ("Focus one item, again to go back", "Double-click"),
    ("Open or close a folder", "Double-click it"),
    ("Into or out of a folder", "Drag"),
    ("Snap while moving", "Ctrl"),
    ("Scale around the middle", "Alt + corner"),
    ("Move the window", "Right drag"),
    ("Into another program", "Drag out of the window"),
];

#[derive(Clone)]
enum Found {
    Command(Action),
    Item(ItemId),
    Board(PathBuf),
}
struct Hit {
    what: Found,
    name: String,
    detail: String,
    enabled: bool,
    score: u8,
}

pub fn panel_width(area: Rect) -> f32 {
    theme::PANEL.min(area.width() * 0.75)
}

/// How long since, in the coarsest unit that says something.
fn ago(then: std::time::SystemTime) -> String {
    let minutes = then.elapsed().map_or(0, |d| d.as_secs() / 60);
    match minutes {
        0 => "just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        1440..2880 => "yesterday".into(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

fn dialog(ctx: &egui::Context, area: Rect, t: &Tokens, width: f32, scrolls: bool, add: impl FnOnce(&mut Ui)) -> Rect {
    let width = (area.width() - 2.0 * S3).min(width);
    Area::new(Id::unique(("dialog", width as i32)))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(area.center())
        .constrain_to(area)
        .show(ctx, |ui| {
            popover(t).inner_margin(S3).show(ui, |ui| {
                ui.set_width(width - 2.0 * S3);
                // in a very small window everything can still be reached
                let high = area.height() - 2.0 * S3 - S4;
                ui.set_max_height(high);
                if scrolls {
                    add(ui); // it has a list of its own that does
                } else {
                    ScrollArea::vertical().max_height(high).show(ui, add);
                }
            })
        })
        .response
        .rect
}
