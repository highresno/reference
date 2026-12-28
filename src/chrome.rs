//! Everything around the canvas: the bar, the menu, search and the dialogs.
//! It keeps out of the way: the bar is only there while the pointer is at the top of the window.

use crate::app::App;
use crate::board::{Content, ItemId, Unit};
use crate::doc::Next;
use crate::files::Files;
use crate::keymap::{Action, COMMANDS, Chord, Keymap, command};
use crate::theme::{self, S1, S2, S3, S4, Tokens, icon};
use egui::{
    Align2, Area, Color32, Frame, Id, Key, Order, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, ViewportCommand, pos2, vec2,
};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// Text shown to the user that is not the name of a command.
pub mod label {
    pub const DROP: &str = "Drop or paste anything";
    pub const RECENT: &str = "Recent boards";
    pub const CANCEL: &str = "Cancel";
    pub const RENAME: &str = "Rename";
    pub const SEARCH_HINT: &str = "Search commands and media";
    pub const OPACITY: &str = "Window opacity";
    pub const PRESS_KEY: &str = "Press a key";
    pub const NOTHING: &str = "Nothing found";
    pub const CLEAR_KEY: &str = "Clear";
    pub const RESET_KEY: &str = "Reset";
    pub const SWAP_KEYS: &str = "Swap";
    pub const BACKGROUND_ONLY: &str = "Background only";
    pub const NO_BACKGROUND_ONLY: &str = "Background only needs DirectX 12";
    pub const OPACITY_SHORT: &str = "Opacity";
    pub const END_SOLO: &str = "End solo";
    pub const LIGHT_MODE: &str = "Light mode";
    pub const DARK_MODE: &str = "Dark mode";
    pub const MORE: &str = "More";
    pub const BACK: &str = "Back";
    pub const COPYING: &str = "Copying";
    pub const PREPARING: &str = "Getting the files ready";
    pub const NEVER_SAVED: &str = "Not saved yet";
    pub const TICK: &str = "Mark as done";
    pub const UNTICK: &str = "Mark as not done";
    pub const HIDE_DONE: &str = "Hide completed";
    pub const SHOW_DONE: &str = "Show completed";
    pub const CLEAR_DONE: &str = "Clear completed";
    pub const DELETE_LIST: &str = "Delete list";
    pub const DELETE_NOTE: &str = "Delete note";
    pub const WRITE: &str = "Write";
    pub const DELETE_CALENDAR: &str = "Delete calendar";
    pub const ADD_EVENT: &str = "Add event";
    pub const ADD_TEXT: &str = "Add text";
    pub const COPY_TEXT: &str = "Copy as text";
    pub const FRAME_THIS: &str = "Frame this";
    pub const REMOVE_FRAME: &str = "Remove frame";
    pub const SELECT_CONTENTS: &str = "Select contents";
    pub const DELETE_CONTENTS: &str = "Delete with contents";
    pub const RESET_KEYS: &str = "Reset all";
    pub const UNDO: &str = "Undo";
    pub const DRAW_ON: &str = "Draw on it";
    pub const HIDE_DRAWING: &str = "Hide drawing";
    pub const SHOW_DRAWING: &str = "Show drawing";
}

enum Popup {
    Menu { at: Pos2, more: bool, new: bool },
    Add { at: Pos2, pick: usize, new: bool },
    Search { text: String, pick: usize, new: bool },
    Name { text: String, new: bool },
    Keys { waiting: Option<&'static str>, taken: Option<Taken> },
    Opacity { at: Pos2, new: bool },
    Updates { at: Pos2, new: bool },
}

/// What can be added to the board, in the order of the menu for it. A new kind of thing is a line here.
const ADD: &[&[(Action, char, &str)]] = &[
    &[(Action::Note, icon::CARD, "Card"), (Action::AddSticky, icon::STICKY, "Sticky"), (Action::AddText, icon::TEXT, "Text"), (Action::AddPin, icon::SPOT, "Pin")],
    &[
        (Action::AddTaskList, icon::TASKS, "Task list"),
        (Action::AddCalendar, icon::CALENDAR, "Calendar"),
        (Action::PickColors, icon::PALETTE, "Palette"),
        (Action::AddFence, icon::FRAME, "Frame"),
    ],
];

/// A key that was pressed for one command but belongs to another.
struct Taken {
    id: &'static str,
    key: Chord,
    by: Action,
}

#[derive(Default)]
pub struct Chrome {
    popup: Option<Popup>,
    pub files: Files,
}

impl Chrome {
    pub fn modal(&self) -> bool {
        self.popup.is_some() || self.files.open()
    }
    pub fn takes_keys(&self) -> bool {
        self.modal()
    }
    pub fn close(&mut self) {
        self.popup = None;
    }
    pub fn open_menu(&mut self, at: Pos2) {
        self.popup = Some(Popup::Menu { at, more: false, new: true });
    }
    pub fn ask_add(&mut self, at: Pos2) {
        self.popup = Some(Popup::Add { at, pick: 0, new: true });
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
}

// ---------- shared widgets ----------

/// The one icon button.
pub fn icon_button(ui: &mut Ui, t: &Tokens, glyph: char, name: &str, key: &str, on: bool) -> Response {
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
    row_with(ui, t, None, text, (detail, t.muted), enabled, marked)
}

/// A row that can have an icon in front, and whose detail has a colour of its own, for what the user should notice.
fn row_with(ui: &mut Ui, t: &Tokens, glyph: Option<char>, text: &str, (detail, tint): (&str, Color32), enabled: bool, marked: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), theme::CONTROL), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    if enabled && (r.hovered() || marked) {
        ui.painter().rect_filled(rect, theme::RADIUS, t.hover);
    }
    let colour = if enabled { t.text } else { t.muted.gamma_multiply(0.6) };
    let right = ui.painter().layout_no_wrap(detail.into(), theme::code(theme::TEXT_SM - 1.0), tint);
    let mut inner = rect.shrink2(vec2(S2, 0.0));
    if let Some(glyph) = glyph {
        ui.painter().text(inner.left_center() + vec2(theme::ICON / 2.0, 0.0), Align2::CENTER_CENTER, glyph, theme::icon_font(theme::ICON), colour);
        inner.min.x += theme::ICON + S2;
    }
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

/// One of a few words beside each other, of which one is on.
pub fn choice(ui: &mut Ui, t: &Tokens, text: &str, on: bool) -> bool {
    let words = RichText::new(text).font(theme::sans(theme::TEXT_SM)).color(if on { t.accent } else { t.muted });
    let fill = if on { t.accent.gamma_multiply(0.18) } else { Color32::TRANSPARENT };
    ui.add(egui::Button::new(words).fill(fill).stroke(Stroke::NONE).min_size(vec2(0.0, 24.0))).clicked()
}

/// A picture inside a tile, whole. `tone` is how light it is when it is see-through.
pub fn tile_picture(p: &egui::Painter, t: &Tokens, tile: Rect, id: egui::TextureId, size: Vec2, tone: Option<f32>, margin: f32) {
    let s = size * ((tile.width() - margin) / size.x).min((tile.height() - margin) / size.y);
    if tone.is_some_and(|tone| if t.dark { tone < 0.22 } else { tone > 0.85 }) {
        p.rect_filled(tile, theme::RADIUS, t.plate);
    }
    let mut mesh = egui::Mesh::with_texture(id);
    mesh.add_rect_with_uv(Rect::from_center_size(tile.center(), s), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    p.add(egui::Shape::mesh(mesh));
}

/// A switch. True = it was clicked.
pub fn toggle(ui: &mut Ui, t: &Tokens, on: bool, name: &str) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(34.0, 18.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    let (fill, edge, knob) = if on { (t.accent, t.accent, t.on_accent) } else { (t.raised, t.border_control, t.border_control) };
    ui.painter().rect(r, r.height() / 2.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    ui.painter().circle_filled(pos2(if on { r.max.x - 9.0 } else { r.min.x + 9.0 }, r.center().y), 5.5, knob);
    response.clicked()
}

pub fn popover(t: &Tokens) -> Frame {
    Frame::new().fill(t.menu).stroke(Stroke::new(1.0, t.border)).corner_radius(theme::RADIUS_POPOVER).inner_margin(S1)
}

pub fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    ui.add(TextEdit::singleline(text).hint_text(hint).desired_width(width).margin(vec2(S2, 6.0)).font(theme::sans(theme::TEXT_MD)))
}

/// Every word must be somewhere in it.
pub fn matches(hay: &str, words: &str) -> bool {
    let hay = hay.to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

impl App {
    pub fn chrome_ui(&mut self, ui: &mut Ui, area: Rect) {
        let t = self.tokens();
        if self.doc.board.items().is_empty() && self.imports.is_empty() {
            self.start_screen(ui, area, t);
        }
        self.panel_ui(area, t);
        // a window that is all but gone is found again by its bar, also in clean view
        if !(!self.clean || self.chrome.hangs_in_bar() || self.faint()) || !self.bar(area, t) {
            // the bar fades what lies under it before it is painted itself
            let layer = egui::LayerId::new(Order::Middle, Id::unique("fade board"));
            self.ctx.move_to_top(layer);
            self.ctx.set_sublayer(crate::panel::edge_layer(), layer);
            self.fade(&self.ctx.layer_painter(layer), area, self.fades().board);
        }
        self.path_ui(area, t);
        self.pen_ui(area, t);
        self.papers_ui(area, t);
        self.popups(area, t);
        self.files_ui(area, t);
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

    /// False = it is hidden.
    fn bar(&mut self, area: Rect, t: &'static Tokens) -> bool {
        // the pictures have the whole window: it is only there while the pointer is where it lies
        let zone = Rect::from_min_size(area.min, vec2(area.width(), theme::BAR));
        let inside = self.ctx.input(|i| i.pointer.latest_pos().is_some_and(|p| zone.contains(p)));
        let calm = matches!(self.canvas.gesture, crate::canvas::Gesture::None);
        let hello = if self.faint() { self.see.hello - self.time() } else { 0.0 };
        if hello > 0.0 {
            self.ctx.request_repaint_after(std::time::Duration::from_secs_f64(hello));
        }
        let shown = self.ctx.animate_bool_with_time(Id::unique("bar"), inside && calm || self.chrome.hangs_in_bar() || hello > 0.0, theme::FADE_TIME);
        if shown <= 0.0 {
            return false;
        }
        let rect = Rect::from_min_size(area.min, vec2(area.width(), theme::BAR));
        let mut run = None;
        // above the media panel, also after a click in that
        let layer = egui::LayerId::new(Order::Middle, Id::unique("bar"));
        self.ctx.move_to_top(layer);
        self.ctx.set_sublayer(crate::panel::edge_layer(), layer);
        let fades = self.fades();
        Area::new(Id::unique("bar")).order(Order::Middle).fixed_pos(area.min).constrain(false).show(&self.ctx.clone(), |ui| {
            self.fade(ui.painter(), area, fades.board);
            ui.set_opacity(shown);
            let drag = ui.interact(rect, Id::unique("bar drag"), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 0.0, t.surface.gamma_multiply(0.94 * fades.surface));
            ui.painter().hline(rect.x_range(), rect.max.y, Stroke::new(1.0, t.border));
            if drag.drag_started_by(egui::PointerButton::Primary) {
                self.ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if drag.double_clicked() {
                run = Some(Action::Maximize);
            }
            let inner = rect.shrink2(vec2(S1, S1));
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
            let mut room = right.available_rect_before_wrap();
            if area.width() >= 200.0 {
                let solo = self.keymap.label(Action::Solo);
                let mut tools = vec![
                    (Action::OnTop, icon::PIN, command(Action::OnTop).name.to_string(), String::new(), self.prefs.on_top),
                    (Action::Opacity, icon::OPACITY, self.opacity_name(), String::new(), self.prefs.opacity < 0.999),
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
            if at.width() > 40.0 && !self.doc.board.items().is_empty() && self.doc.board.at() == 0 {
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
        true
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

    // ---------- popups ----------

    fn popups(&mut self, area: Rect, t: &'static Tokens) {
        let Some(mut popup) = self.chrome.popup.take() else { return };
        // what is picked in the menu opens where the menu was
        let menu = if let Popup::Menu { at, .. } = &popup { Some(*at) } else { None };
        let mut add = None;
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
            Popup::Add { at, pick, new } => {
                let r = Area::new(Id::unique("add")).order(Order::Foreground).fixed_pos(*at).constrain_to(area).show(&ctx, |ui| {
                    popover(t).show(ui, |ui| {
                        ui.set_width(184.0);
                        run = self.add_menu(ui, t, pick, *new);
                    })
                });
                if run == Some(Action::AddMenu) {
                    run = None; // the same key again
                    keep = false;
                } else if run.is_some() {
                    add = run.take();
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
                        let s = ui.add(egui::Slider::new(&mut percent, (self.see.least() * 100.0)..=100.0).step_by(1.0).suffix("%").fixed_decimals(0).trailing_fill(true));
                        if s.changed() {
                            self.prefs.opacity = percent / 100.0;
                            self.desktop.set_opacity(self.window_opacity());
                        }
                        if s.drag_stopped() {
                            self.prefs.save();
                        }
                        if self.see.works() {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(label::BACKGROUND_ONLY).font(theme::sans(theme::TEXT_MD)).color(t.text));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if toggle(ui, t, self.prefs.background_only, label::BACKGROUND_ONLY) {
                                        self.prefs.background_only = !self.prefs.background_only;
                                        self.prefs.save();
                                    }
                                });
                            });
                        } else {
                            ui.label(RichText::new(label::NO_BACKGROUND_ONLY).font(theme::sans(theme::TEXT_SM)).color(t.muted));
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
                        self.go_to(area, id);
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
        if let Some(a) = add {
            self.add_by_hand(a, area);
        }
        if let Some(a) = run {
            self.run(a, area);
            if let (Some(menu), Some(Popup::Updates { at, .. } | Popup::Add { at, .. })) = (menu, &mut self.chrome.popup) {
                *at = menu;
            }
        }
    }

    /// What can be added. The arrows and Enter pick too.
    fn add_menu(&self, ui: &mut Ui, t: &Tokens, pick: &mut usize, new: bool) -> Option<Action> {
        let can = |a: Action| a != Action::PickColors || self.can_pick();
        let all: Vec<Action> = ADD.iter().copied().flatten().map(|x| x.0).filter(|a| can(*a)).collect();
        let (mut picked, mut step) = (None, 0);
        if !new {
            ui.input(|i| {
                for e in &i.events {
                    let egui::Event::Key { key, pressed: true, modifiers, repeat, .. } = e else { continue };
                    match key {
                        Key::ArrowDown => step += 1,
                        Key::ArrowUp => step += all.len() - 1,
                        Key::Enter => picked = all.get(*pick).copied(),
                        _ if !repeat && self.keymap.pressed(*modifiers, *key, false) == Some(Action::AddMenu) => picked = Some(Action::AddMenu),
                        _ => {}
                    }
                }
            });
        }
        *pick = (*pick + step) % all.len().max(1);
        let moved = ui.input(|i| i.pointer.delta() != Vec2::ZERO);
        for (n, part) in ADD.iter().enumerate() {
            if n > 0 {
                line(ui, t);
            }
            for (a, glyph, name) in *part {
                let place = all.iter().position(|x| x == a);
                let r = row_with(ui, t, Some(*glyph), name, (&self.keymap.label(*a), t.muted), place.is_some(), place == Some(*pick));
                if let Some(place) = place.filter(|_| r.hovered() && moved) {
                    *pick = place;
                }
                if r.clicked() {
                    picked = Some(*a);
                }
            }
        }
        picked
    }

    fn menu(&self, ui: &mut Ui, t: &Tokens, more: &mut bool) -> Option<Action> {
        use Action::*;
        let board: &[&[Action]] = &[
            &[AddMenu, Paste, Import, Draw, PickColors],
            &[FrameAll, Arrange, SelectAll, SelectVectors],
            &[Panel, OnTop, Opacity, CleanView, ClickThrough, Theme],
            &[New, Open, Save, SaveAs],
            &[Search, Keys, Updates],
        ];
        let item: &[&[Action]] = &[
            &[Draw, HideInk, ClearInk, WipeKeep, WipeAll],
            &[Copy, CopyImage, CopyPlain, CopyInk, CopyFile, CopyOutlines],
            &[Focus, Solo, Crop, TaskAbout, EventAbout],
            &[Group, Enclose, TakeOut, Fold, MoveOut, Ungroup, Arrange],
            &[Rename, Reveal, Relink, OpenLink],
            &[RemoveColor, Delete],
        ];
        let list: &[&[Action]] =
            &[&[TickTask, GoToPicture, UnlinkPicture, RemoveTask], &[AddTask, HideDone, ClearDone], &[Copy, Focus, Rename], &[Enclose, TakeOut, MoveOut, Ungroup], &[Delete]];
        let note: &[&[Action]] = &[&[WriteNote], &[Copy, Focus, OpenLink], &[Enclose, TakeOut, MoveOut, Ungroup], &[Delete]];
        let calendar: &[&[Action]] =
            &[&[WriteEvent, GoToPicture, UnlinkPicture, RemoveEvent], &[AddTask, Today], &[Copy, Focus, Rename], &[Enclose, TakeOut, MoveOut, Ungroup], &[Delete]];
        let folder: &[&[Action]] = &[&[OpenFolder, Enclose, TakeOut, MoveOut, Ungroup, Rename], &[Copy, CopyImage, CopyFile], &[Focus, Solo, Arrange], &[Delete]];
        let fence: &[&[Action]] = &[&[Rename, SelectInside], &[Copy, CopyImage, CopyFile], &[Focus, Solo, Arrange], &[Fold, MoveOut, Ungroup], &[DeleteInside, Delete]];
        let rest: &[&[Action]] = &[&[Cut, Duplicate], &[Front, Back, SameHeight], &[MirrorX, MirrorY], &[ResetScale, ResetRotation, ResetCrop], &[FitWindow, Opacity]];
        let mut picked = None;
        let selected: Vec<_> = self.doc.board.selected().collect();
        let fenced = self.doc.board.selected_fence();
        if *more && row(ui, t, label::BACK, "", true, false).clicked() {
            *more = false;
        }
        let on_calendar = self.chosen_calendar().is_some();
        let parts = if selected.is_empty() {
            board
        } else if *more {
            rest
        } else if self.doc.board.selected_folder().is_some() {
            folder
        } else if fenced.is_some() {
            fence
        } else if self.chosen_list().is_some() {
            list
        } else if self.chosen_note().is_some() {
            note
        } else if on_calendar {
            calendar
        } else {
            item
        };
        let inked = self.drawn_selected();
        let tasks = self.chosen_list().and_then(|l| self.doc.board.get(l)?.list());
        // what can't matter here is left out
        let fits = |a: &Action| match a {
            Ungroup => self.doc.board.grouped() || self.doc.board.selected_units().iter().any(|u| matches!(u, Unit::Folder(_))),
            MoveOut => self.doc.board.at() != 0,
            Group => self.doc.board.can_tie(),
            Enclose => self.doc.board.can_enclose(),
            TakeOut => self.doc.board.can_take_out(),
            SelectInside | DeleteInside => selected.len() > 1,
            Copy | Focus | Solo if fenced.is_some() => selected.len() > 1,
            Fold | Arrange | SameHeight if !selected.is_empty() => selected.len() > 1,
            CopyOutlines => selected.len() == 1 && self.doc.media(selected[0]).is_some_and(|m| m.ext.starts_with("svg")),
            Relink => selected.len() == 1 && self.doc.media(selected[0]).is_some_and(|m| self.doc.store.missing(&m)),
            Arrange | SelectAll | FrameAll | SelectVectors | SaveAs => !self.doc.board.items().is_empty(),
            ResetCrop => selected.iter().any(|i| i.cropped()),
            ResetRotation => selected.iter().any(|i| i.rot != 0.0),
            OpenLink => selected.iter().any(|i| self.link_of(i).is_some()),
            CopyImage | CopyFile => selected.iter().any(|i| i.media().is_some() || i.is_drawing()),
            Crop | Reveal => selected.iter().any(|i| i.media().is_some()),
            TaskAbout | EventAbout => selected.len() == 1 && selected[0].media().is_some(),
            TickTask | RemoveTask => self.menu_task().is_some(),
            WriteEvent | RemoveEvent => self.menu_event().is_some(),
            GoToPicture | UnlinkPicture if on_calendar => self.menu_event_has_picture(),
            GoToPicture | UnlinkPicture => self.menu_task_has_picture(),
            HideDone | ClearDone => tasks.is_some_and(|l| l.tasks.iter().any(|t| t.done)),
            Updates => self.updates.is_some(),
            RemoveColor => self.canvas.menu_colour.is_some(),
            PickColors => self.can_pick(),
            Draw => selected.is_empty() || selected.len() == 1 && (selected[0].media().is_some() || selected[0].is_drawing()),
            HideInk | CopyPlain | CopyInk => selected.iter().any(|i| i.media().is_some() && inked.contains(&i.id)),
            ClearInk => !inked.is_empty(),
            WipeKeep => selected.len() == 1 && self.wipes(selected[0].id).0,
            // a drawing on the board without its lines is nothing: that is Delete
            WipeAll => selected.len() == 1 && !selected[0].is_drawing() && self.wipes(selected[0].id).1,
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
                    Theme if t.dark => label::LIGHT_MODE,
                    Theme => label::DARK_MODE,
                    Draw if !selected.is_empty() => label::DRAW_ON,
                    HideInk if selected.iter().any(|i| inked.contains(&i.id) && !i.ink_hidden) => label::HIDE_DRAWING,
                    HideInk => label::SHOW_DRAWING,
                    TickTask if self.menu_task().is_some_and(|t| t.1.done) => label::UNTICK,
                    TickTask => label::TICK,
                    HideDone if tasks.is_some_and(|l| l.hide) => label::SHOW_DONE,
                    HideDone => label::HIDE_DONE,
                    ClearDone => label::CLEAR_DONE,
                    WriteEvent if self.menu_event().is_some_and(|e| e.1.blank()) => label::ADD_TEXT,
                    WriteEvent => label::WRITE,
                    AddTask if on_calendar => label::ADD_EVENT,
                    Copy if on_calendar => label::COPY_TEXT,
                    Delete if on_calendar => label::DELETE_CALENDAR,
                    Delete if tasks.is_some() => label::DELETE_LIST,
                    Delete if self.chosen_note().is_some() => label::DELETE_NOTE,
                    WriteNote => label::WRITE,
                    Delete if fenced.is_some() => label::REMOVE_FRAME,
                    DeleteInside => label::DELETE_CONTENTS,
                    SelectInside => label::SELECT_CONTENTS,
                    Enclose if self.doc.board.selected_units().len() == 1 => label::FRAME_THIS,
                    a => command(*a).name,
                };
                let news = self.updates.as_ref().filter(|_| *a == Updates).and_then(|u| u.status());
                // Enter goes on with whatever is selected
                let key = if *a == WriteNote { AddTask } else { *a };
                let detail = news.map_or_else(|| (self.keymap.label(key), t.muted), |n| (n, t.accent));
                if row_with(ui, t, None, name, (&detail.0, detail.1), true, false).clicked() {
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
                let ext = self.doc.media(i).map(|m| m.ext.clone()).unwrap_or_else(|| {
                    match &i.content {
                        Content::Palette(_) => "palette",
                        Content::Drawing(_) => "drawing",
                        Content::Tasks(_) => "tasks",
                        Content::Calendar(_) => "calendar",
                        Content::Fence(_) => "frame",
                        _ => i.note().map_or("", crate::notes::Kind::name),
                    }
                    .into()
                });
                // also what is written further down in a note
                if matches(&format!("{} {ext} {}", i.title(), i.words().map(|w| format!("note {w}")).unwrap_or_default()), text) {
                    out.push(Hit { what: Found::Item(i.id), name: i.title().into(), detail: ext, enabled: true, score: 2 });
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
        let moment = self.doc.board.moment();
        self.toasts.retain(|x| x.until > now && x.undo.is_none_or(|m| m == moment));
        let p = self.ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("toasts")));
        let mut y = self.pen.bar.map_or(area.max.y - S4, |b| b.min.y - S2);
        let mut lines: Vec<(String, bool, bool)> = self.toasts.iter().map(|x| (x.text.clone(), x.bad, x.undo.is_some())).collect();
        let mut undo = None;
        if self.copying.is_some() {
            lines.push((label::COPYING.into(), false, false));
        }
        if self.outgoing.is_some() {
            lines.push((label::PREPARING.into(), false, false));
        }
        for i in &self.imports {
            let (done, total) = (i.done.load(Ordering::Relaxed), i.total.load(Ordering::Relaxed));
            lines.push((if total > 1 { format!("Adding {done} of {total}") } else { "Adding".into() }, false, false));
        }
        for (text, bad, button) in lines.iter().rev() {
            let g = p.layout(text.clone(), theme::sans(theme::TEXT_MD), t.text, (area.width() - 64.0).clamp(80.0, 460.0));
            let beside = if *button { 56.0 } else { 0.0 };
            let size = g.size() + vec2(2.0 * S3 + beside, 2.0 * S2);
            let r = Rect::from_min_size(pos2(area.center().x - size.x / 2.0, y - size.y), size);
            p.rect(r, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, if *bad { t.danger } else { t.border }), StrokeKind::Inside);
            p.galley(r.min + vec2(S3, S2), g, t.text);
            if *button {
                undo = Some((text.clone(), Rect::from_min_max(pos2(r.max.x - beside - S1, r.min.y + 3.0), r.max - vec2(S1, 3.0))));
            }
            y = r.min.y - S1;
        }
        if let Some((text, place)) = undo {
            self.undo_button(&p, &text, place, t);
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
        let g = p.layout_no_wrap(text, theme::code(theme::TEXT_SM), t.text);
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
    ("Into a folder, and out again", "Double-click, F or zoom, Esc"),
    ("One folder out, and see all of it", "F F"),
    ("Put something in a folder", "Drag it onto the folder"),
    ("Take something out of a folder", "Hold it at the edge of the window"),
    ("Snap while moving", "Ctrl"),
    ("Scale from the opposite side or corner", "Drag a corner or side"),
    ("Scale from the middle", "Alt + corner or side"),
    ("Crop", "Ctrl + corner or side"),
    ("Move a picture behind its crop", "Ctrl + drag a selected one"),
    ("Stretch", "Shift + side"),
    ("Rotate, with Ctrl in steps", "Drag outside a corner"),
    ("Put down what was picked in the Add menu", "Click"),
    ("Write in a note", "Click it when it is selected"),
    ("Longer or shorter lines in a text", "Drag a side"),
    ("Another shape of a card, sticky or list", "Shift + side"),
    ("Copy a color of a palette", "Click it"),
    ("Pick several colors", "Swipe, or Shift + click"),
    ("Draw a straight line, on from the last", "Shift + click or drag"),
    ("Draw on the board, not the picture", "Ctrl + drag"),
    ("Pick the pen's color", "Alt + click"),
    ("Size of the pen", "Alt + right drag"),
    ("Hardness of the pen", "Ctrl + right drag"),
    ("Color and pen settings", "Right-click with the pen"),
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
