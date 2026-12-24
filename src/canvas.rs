//! The canvas: what the mouse and the keys do on it, and how it is drawn.
//!
//! Mouse, as in Create: wheel zooms, middle drag or Space + drag pans, Ctrl + wheel pans sideways, Shift + wheel pans up and down,
//! Ctrl + middle drag zooms. Dragging an item moves it and dragging on empty space selects, as on Create's node canvas.
//! Right drag moves the window, right click opens the menu. Dragging an item out of the window hands it to the program there.

use crate::app::App;
use crate::board::{Content, Item, ItemId, Media, MediaKind, rotate};
use crate::keymap::{Action, Chord};
use crate::platform;
use crate::theme::{self, Tokens, icon};
use crate::transform::{Axis, Held, Kind, Transform, set_crop};
use egui::{Align2, Color32, CursorIcon, Key, Mesh, PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2, ViewportCommand, pos2, vec2};
use std::collections::HashSet;
use std::sync::Arc;

const HANDLE: f32 = 9.0;
const REACH: f32 = 8.0;
/// Outside a corner, for turning.
const TURN: f32 = 24.0;
/// Too small on screen for handles.
const TINY: f32 = 36.0;
const DRAG_START: f32 = 4.0;
const NOTE_TEXT: f32 = 22.0;
const NOTE_PAD: f32 = 16.0;
/// Air between the outermost item and the edge of the board.
const BOARD_PAD: f32 = 32.0;
const SCRUB: f32 = 22.0;
const WINDOW_EDGE: f32 = 5.0;

#[derive(Default)]
pub enum Gesture {
    #[default]
    None,
    /// The button is down and nothing has moved yet.
    Press {
        at: Pos2,
        item: Option<ItemId>,
        add: bool,
    },
    Box {
        from: Pos2,
        before: HashSet<ItemId>,
    },
    Pan,
    ZoomDrag {
        at: Pos2,
        y: f32,
        zoom: f32,
    },
    Transform(Transform),
    Crop {
        id: ItemId,
        grab: Option<[bool; 4]>,
    },
    Scrub {
        hash: String,
        was_playing: bool,
    },
    /// Right button: a click is the menu, a drag moves the window.
    Right {
        at: Pos2,
        screen: Option<[i32; 2]>,
        window: Option<Pos2>,
        moved: bool,
    },
}

#[derive(Default)]
pub struct Canvas {
    pub gesture: Gesture,
    pub guides: Vec<(Axis, f32)>,
    pub label: Option<String>,
    pub hover: Option<ItemId>,
    pub before_focus: Option<(ItemId, crate::camera::Camera)>,
    pub frame_when_shown: bool,
    note: Option<(ItemId, String, bool)>,
    space_used: bool,
    space_down: bool,
    /// The board's edge as drawn, on its way to where it belongs.
    edge: Option<Rect>,
    pub drawn: usize,
}

impl Canvas {
    pub fn busy(&self) -> bool {
        !matches!(self.gesture, Gesture::None | Gesture::Pan) || self.note.is_some()
    }
    pub fn edit_note(&mut self, id: ItemId, text: String) {
        self.note = Some((id, text, true));
    }
}

#[derive(Clone, Copy)]
enum Grip {
    /// Pivot on the board.
    Corner(Pos2),
    Turn,
}

impl App {
    pub fn canvas_ui(&mut self, ui: &mut egui::Ui, area: Rect) {
        let r = ui.interact(area, ui.scope_id().with("canvas"), Sense::click_and_drag());
        let time = self.time();
        if self.canvas.frame_when_shown && area.width() > 10.0 {
            self.canvas.frame_when_shown = false;
            if let Some(b) = self.doc.board.bounds() {
                self.view.now = self.fit(area, b);
            }
        }
        if self.doc.board.items().is_empty() && self.canvas.note.is_none() {
            // an empty board has no size to keep: the next thing comes in at its own
            self.view.now.zoom = 1.0;
        }
        if self.view.tick(time) {
            self.ctx.request_repaint();
        }
        let over = r.contains_pointer() && !self.chrome.modal();
        self.keys(area, over);
        self.wheel(area, over);
        self.mouse(area, over);
        self.draw(ui, area, over);
        self.note_editor(area);
    }

    // ---------- keys ----------

    fn keys(&mut self, area: Rect, over: bool) {
        if self.ctx.egui_wants_keyboard_input() || self.chrome.takes_keys() {
            self.canvas.space_down = false;
            return;
        }
        let mut events = self.ctx.input(|i| i.events.clone());
        events.append(&mut self.tabs);
        for e in events {
            let egui::Event::Key { key, pressed, repeat, modifiers, physical_key } = e else { continue };
            if key == Key::Space && !modifiers.any() {
                // a tap plays, holding it with a drag pans
                if pressed && !repeat {
                    self.canvas.space_down = true;
                    self.canvas.space_used = false;
                } else if !pressed {
                    let tap = self.canvas.space_down && !self.canvas.space_used;
                    self.canvas.space_down = false;
                    if tap && self.keymap.action(Chord::new(modifiers, key)) == Some(Action::Play) {
                        self.run(Action::Play, area);
                    }
                }
                continue;
            }
            if !pressed {
                continue;
            }
            if self.gesture_key(key, area) {
                continue;
            }
            if key == Key::Escape {
                if !self.solo.is_empty() && self.doc.board.selection.is_empty() {
                    self.solo.clear();
                }
                self.doc.board.selection.clear();
                continue;
            }
            // the letter first; the place on the keyboard for layouts without it
            let found = self.keymap.action(Chord::new(modifiers, key)).or_else(|| physical_key.and_then(|p| self.keymap.action(Chord::new(modifiers, p))));
            if let Some(a) = found {
                let again = matches!(a, Action::FrameBack | Action::FrameOn | Action::Undo | Action::Redo) || format!("{a:?}").starts_with("Nudge");
                if !repeat || again {
                    self.run(a, area);
                }
            }
        }
        let _ = over;
    }

    /// Keys while something is being moved, scaled, turned or cropped.
    fn gesture_key(&mut self, key: Key, area: Rect) -> bool {
        match &mut self.canvas.gesture {
            Gesture::Transform(t) => {
                let digit = match key {
                    Key::Period | Key::Comma => Some('.'),
                    Key::Minus => Some('-'),
                    k => k.symbol_or_name().chars().next().filter(|c| c.is_ascii_digit() && k.symbol_or_name().len() == 1),
                };
                match key {
                    Key::Enter => self.settle_gesture(true),
                    Key::Escape => self.settle_gesture(false),
                    Key::X | Key::Y if t.kind != Kind::Rotate => {
                        let a = if key == Key::X { Axis::X } else { Axis::Y };
                        t.axis = if t.axis == Some(a) { None } else { Some(a) };
                    }
                    Key::G | Key::S | Key::R if t.modal => {
                        let kind = match key {
                            Key::G => Kind::Move,
                            Key::S => Kind::Scale,
                            _ => Kind::Rotate,
                        };
                        let start: Vec<Arc<Item>> = t.start.values().cloned().collect();
                        self.doc.board.edit(|items| {
                            for i in items.iter_mut() {
                                if let Some(s) = start.iter().find(|s| s.id == i.id) {
                                    *i = s.clone();
                                }
                            }
                        });
                        let from = self.pointer_on_board(area);
                        if let Some(t) = Transform::new(kind, true, start, from, None) {
                            self.canvas.gesture = Gesture::Transform(t);
                        }
                    }
                    Key::Backspace => {
                        t.typed.pop();
                    }
                    _ => {
                        if let Some(c) = digit
                            && t.modal
                            && t.typed.len() < 9
                        {
                            t.typed.push(c);
                        }
                    }
                }
                true
            }
            Gesture::Crop { .. } if key == Key::Enter => {
                self.settle_gesture(true);
                true
            }
            Gesture::Crop { .. } if key == Key::Escape => {
                self.settle_gesture(false);
                true
            }
            Gesture::Box { before, .. } if key == Key::Escape => {
                self.doc.board.selection = std::mem::take(before);
                self.canvas.gesture = Gesture::None;
                true
            }
            _ => false,
        }
    }

    // ---------- wheel ----------

    fn wheel(&mut self, area: Rect, over: bool) {
        if !over {
            return;
        }
        let (events, pointer, time) = self.ctx.input(|i| (i.events.clone(), i.pointer.latest_pos(), i.time));
        let Some(at) = pointer else { return };
        for e in events {
            match e {
                egui::Event::MouseWheel { unit, delta, modifiers, .. } => {
                    if unit == egui::MouseWheelUnit::Point && !modifiers.any() {
                        self.view.pan(delta); // touchpad
                        continue;
                    }
                    let notches = match unit {
                        egui::MouseWheelUnit::Line => delta,
                        egui::MouseWheelUnit::Page => delta * 8.0,
                        egui::MouseWheelUnit::Point => delta / 50.0,
                    };
                    let n = if notches.y.abs() >= notches.x.abs() { notches.y } else { notches.x };
                    if modifiers.command || modifiers.ctrl {
                        self.view.pan(vec2(n * 50.0, 0.0));
                    } else if modifiers.shift {
                        self.view.pan(vec2(0.0, n * 50.0));
                    } else {
                        self.view.zoom_by(area, at, 1.1f32.powf(n), Some(time));
                    }
                    self.ctx.request_repaint();
                }
                egui::Event::Zoom(f) => self.view.zoom_by(area, at, f, None),
                _ => {}
            }
        }
    }

    // ---------- mouse ----------

    fn mouse(&mut self, area: Rect, over: bool) {
        // a pen, or a click during a slow frame, can go down and up between two frames
        let both = self.ctx.input(|i| [PointerButton::Primary, PointerButton::Secondary].into_iter().any(|b| i.pointer.button_pressed(b) && i.pointer.button_released(b)));
        if both && matches!(self.canvas.gesture, Gesture::None) {
            self.mouse_step(area, over, true, false);
            self.mouse_step(area, over, false, true);
        } else {
            self.mouse_step(area, over, true, true);
        }
    }

    fn mouse_step(&mut self, area: Rect, over: bool, downs: bool, ups: bool) {
        let (pos, held, down, delta) = self.ctx.input(|i| {
            let m = i.modifiers;
            (i.pointer.latest_pos(), Held { ctrl: m.ctrl || m.command, shift: m.shift, alt: m.alt }, i.pointer.any_down() || !ups, i.pointer.delta())
        });
        let pressed = |b| downs && self.ctx.input(|i| i.pointer.button_pressed(b));
        let released = |b| ups && self.ctx.input(|i| i.pointer.button_released(b));
        let (left, right, middle) = (pressed(PointerButton::Primary), pressed(PointerButton::Secondary), pressed(PointerButton::Middle));
        let (left_up, right_up, middle_up) = (released(PointerButton::Primary), released(PointerButton::Secondary), released(PointerButton::Middle));
        let double = ups && self.ctx.input(|i| i.pointer.button_double_clicked(PointerButton::Primary));
        let Some(p) = pos else {
            self.canvas.hover = None;
            return;
        };
        let world = self.view.to_board(area, p);
        self.canvas.hover = if over { self.hit(world) } else { None };

        // panning works in the middle of everything
        if over && (middle || left && self.canvas.space_down) && !matches!(self.canvas.gesture, Gesture::Transform(_) | Gesture::Crop { .. }) {
            self.canvas.space_used = true;
            self.canvas.gesture = if middle && held.ctrl { Gesture::ZoomDrag { at: p, y: p.y - p.x, zoom: self.view.now.zoom } } else { Gesture::Pan };
            return;
        }
        if self.ctx.input(|i| i.pointer.middle_down()) && matches!(self.canvas.gesture, Gesture::Transform(_) | Gesture::Crop { .. }) {
            self.view.pan(delta);
        }

        match std::mem::take(&mut self.canvas.gesture) {
            Gesture::Pan => {
                self.ctx.set_cursor_icon(CursorIcon::Grabbing);
                self.view.pan(delta);
                if down && !(left_up || middle_up) {
                    self.canvas.gesture = Gesture::Pan;
                }
            }
            Gesture::ZoomDrag { at, y, zoom } => {
                let z = zoom * (-(p.y - p.x - y) * 0.006).exp();
                self.view.zoom_to(area, at, z, None);
                if !middle_up {
                    self.canvas.gesture = Gesture::ZoomDrag { at, y, zoom };
                }
            }
            Gesture::Transform(mut t) => {
                // the pointer left with something in hand
                if !t.modal && t.kind == Kind::Move && !area.expand(1.0).contains(p) && self.doc.board.selected().any(|i| i.media().is_some()) && cfg!(windows) {
                    self.settle_gesture(false);
                    self.drag_out();
                    return;
                }
                if right && over || right && t.modal {
                    self.settle_gesture(false);
                    return;
                }
                let others: Vec<Rect> = if held.ctrl && t.kind == Kind::Move {
                    let seen = Rect::from_min_max(self.view.to_board(area, area.min), self.view.to_board(area, area.max));
                    self.doc.board.items().iter().filter(|i| !t.start.contains_key(&i.id) && self.shown(i.id)).map(|i| i.bounds()).filter(|b| b.intersects(seen)).collect()
                } else {
                    vec![]
                };
                let mut o = t.at(world, held, &others, REACH / self.view.now.zoom);
                let same = self.doc.board.items().iter().filter_map(|i| Some((i, o.items.get(&i.id)?))).all(|(a, b)| **a == *b);
                if !same {
                    self.doc.board.edit(|items| {
                        for i in items.iter_mut() {
                            if let Some(n) = o.items.remove(&i.id) {
                                *i = Arc::new(n);
                            }
                        }
                    });
                }
                self.canvas.guides = o.guides;
                self.canvas.label = Some(o.label);
                let done = if t.modal { left } else { left_up || !down };
                self.canvas.gesture = Gesture::Transform(t);
                if done {
                    self.settle_gesture(true);
                }
            }
            Gesture::Crop { id, grab } => self.crop_mouse(area, id, grab, p, over, left, left_up),
            Gesture::Scrub { hash, was_playing } => {
                self.scrub_to(area, &hash, p);
                if left_up || !down {
                    self.doc.players.set_playing(&hash, was_playing);
                } else {
                    self.canvas.gesture = Gesture::Scrub { hash, was_playing };
                }
            }
            Gesture::Box { from, before } => {
                let rect = Rect::from_two_pos(from, world);
                let hits: Vec<ItemId> = self.doc.board.items().iter().filter(|i| self.shown(i.id) && touches(i, rect)).flat_map(|i| self.doc.board.with_group(i.id)).collect();
                self.doc.board.selection = before.iter().copied().chain(hits).collect();
                if !left_up && down {
                    self.canvas.gesture = Gesture::Box { from, before };
                }
            }
            Gesture::Press { at, item, add } => {
                if left_up || !down {
                    if item.is_some() || !add {
                        self.doc.board.select(item, add);
                    }
                    if double {
                        self.double_click(area, held);
                    }
                } else if (p - at).length() > DRAG_START {
                    let from = self.view.to_board(area, at);
                    if let Some(id) = item {
                        if !self.doc.board.is_selected(id) {
                            self.doc.board.select(Some(id), add);
                        }
                        self.doc.board.begin();
                        let items = self.doc.board.selected().cloned().collect();
                        if let Some(t) = Transform::new(Kind::Move, false, items, from, None) {
                            self.canvas.gesture = Gesture::Transform(t);
                        }
                    } else {
                        self.canvas.gesture = Gesture::Box { from, before: if add { self.doc.board.selection.clone() } else { HashSet::new() } };
                    }
                } else {
                    self.canvas.gesture = Gesture::Press { at, item, add };
                }
            }
            Gesture::Right { at, screen, window, moved } => {
                let now = platform::pointer();
                let moved = moved || (p - at).length() > DRAG_START;
                if right_up {
                    if !moved && over {
                        if let Some(id) = self.canvas.hover
                            && !self.doc.board.is_selected(id)
                        {
                            self.doc.board.select(Some(id), false);
                        } else if self.canvas.hover.is_none() {
                            self.doc.board.selection.clear();
                        }
                        self.chrome.open_menu(p);
                    }
                } else if down {
                    if moved && let (Some(a), Some(b), Some(w)) = (screen, now, window) {
                        let d = vec2((b[0] - a[0]) as f32, (b[1] - a[1]) as f32) / self.ctx.pixels_per_point();
                        self.ctx.send_viewport_cmd(ViewportCommand::OuterPosition(w + d));
                        self.ctx.request_repaint();
                    }
                    self.canvas.gesture = Gesture::Right { at, screen, window, moved };
                }
            }
            Gesture::None => {
                if !over {
                    return;
                }
                if let Some(direction) = self.window_edge(area, p) {
                    self.ctx.set_cursor_icon(resize_icon(direction));
                    if left {
                        self.ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
                    }
                    return;
                }
                if self.canvas.space_down {
                    self.ctx.set_cursor_icon(CursorIcon::Grab);
                }
                if right {
                    let window = self.ctx.input(|i| i.viewport().outer_rect).map(|r| r.min);
                    self.canvas.gesture = Gesture::Right { at: p, screen: platform::pointer(), window, moved: false };
                    return;
                }
                if left && self.canvas.note.is_some() {
                    self.finish_note();
                }
                let grip = self.grip(area, p);
                match grip {
                    Some(Grip::Corner(_)) => self.ctx.set_cursor_icon(if (p - self.selection_middle(area)).x * (p - self.selection_middle(area)).y > 0.0 {
                        CursorIcon::ResizeNwSe
                    } else {
                        CursorIcon::ResizeNeSw
                    }),
                    Some(Grip::Turn) => self.ctx.set_cursor_icon(CursorIcon::Alias),
                    None => {}
                }
                if !left {
                    return;
                }
                if let Some((hash, _)) = self.scrub_bar(area).filter(|(_, r)| r.contains(p)) {
                    let was_playing = self.doc.players.playing(&hash);
                    self.doc.players.set_playing(&hash, false);
                    self.scrub_to(area, &hash, p);
                    self.canvas.gesture = Gesture::Scrub { hash, was_playing };
                    return;
                }
                if let Some(g) = grip {
                    let (kind, pivot) = match g {
                        Grip::Corner(c) => (Kind::Scale, Some(c)),
                        Grip::Turn => (Kind::Rotate, None),
                    };
                    let items = self.doc.board.selected().cloned().collect();
                    self.doc.board.begin();
                    if let Some(t) = Transform::new(kind, false, items, world, pivot) {
                        self.canvas.gesture = Gesture::Transform(t);
                    }
                    return;
                }
                self.canvas.gesture = Gesture::Press { at: p, item: self.canvas.hover, add: held.ctrl || held.shift };
            }
        }
    }

    /// Double click: this one fills the window; again: back to where you were. A note opens for writing.
    fn double_click(&mut self, area: Rect, held: Held) {
        let time = self.time();
        let Some(id) = self.canvas.hover else {
            if !held.ctrl {
                self.focus(area, true);
            }
            return;
        };
        let Some(item) = self.doc.board.get(id).cloned() else { return };
        if let Content::Note(text) = item.content {
            self.doc.board.begin();
            self.canvas.edit_note(id, text);
            return;
        }
        match self.canvas.before_focus.take() {
            Some((was, camera)) if was == id => self.view.go(camera, time),
            before => {
                self.canvas.before_focus = Some((id, before.map_or(self.view.target(), |b| b.1)));
                self.view.go(self.fit(area, item.bounds()), time);
            }
        }
    }

    /// The frontmost item at a point.
    fn hit(&self, p: Pos2) -> Option<ItemId> {
        self.doc.board.items().iter().rev().find(|i| self.shown(i.id) && i.contains(p)).map(|i| i.id)
    }

    fn window_edge(&self, area: Rect, p: Pos2) -> Option<egui::ResizeDirection> {
        use egui::ResizeDirection::*;
        if self.ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return None;
        }
        let near = |a: f32, b: f32| (a - b).abs() <= WINDOW_EDGE;
        let corner = 2.5;
        let (l, r) = (near(p.x, area.min.x), near(p.x, area.max.x));
        let (t, b) = (near(p.y, area.min.y), near(p.y, area.max.y));
        let (cl, cr) = ((p.x - area.min.x) < WINDOW_EDGE * corner, (area.max.x - p.x) < WINDOW_EDGE * corner);
        let (ct, cb) = ((p.y - area.min.y) < WINDOW_EDGE * corner, (area.max.y - p.y) < WINDOW_EDGE * corner);
        if (l || t) && cl && ct {
            Some(NorthWest)
        } else if (r || t) && cr && ct {
            Some(NorthEast)
        } else if (l || b) && cl && cb {
            Some(SouthWest)
        } else if (r || b) && cr && cb {
            Some(SouthEast)
        } else if l {
            Some(West)
        } else if r {
            Some(East)
        } else if t {
            Some(North)
        } else if b {
            Some(South)
        } else {
            None
        }
    }

    // ---------- handles ----------

    /// Corners of the selection on the board: turned with a single item, straight around several.
    fn selection_corners(&self) -> Option<[Pos2; 4]> {
        let mut s = self.doc.board.selected();
        match (s.next(), s.next()) {
            (Some(one), None) => Some(one.corners()),
            (Some(_), _) => self.doc.board.selection_bounds().map(|b| [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom()]),
            _ => None,
        }
    }
    fn selection_middle(&self, area: Rect) -> Pos2 {
        self.doc.board.selection_bounds().map_or(area.center(), |b| self.view.to_screen(area, b.center()))
    }
    fn grip(&self, area: Rect, p: Pos2) -> Option<Grip> {
        let corners = self.selection_corners()?;
        let s = corners.map(|c| self.view.to_screen(area, c));
        if (s[0] - s[1]).length().min((s[1] - s[2]).length()) < TINY {
            return None;
        }
        for i in 0..4 {
            if (p - s[i]).length() <= HANDLE {
                return Some(Grip::Corner(corners[(i + 2) % 4]));
            }
        }
        let middle = s[0] + (s[2] - s[0]) / 2.0;
        let outside = |i: usize| {
            // beyond the corner along both edges
            let (a, b) = ((s[i] - s[(i + 1) % 4]).normalized(), (s[i] - s[(i + 3) % 4]).normalized());
            let d = p - s[i];
            d.dot(a) > -4.0 && d.dot(b) > -4.0 && d.length() <= TURN && (p - middle).length() > (s[i] - middle).length()
        };
        (0..4).any(outside).then_some(Grip::Turn)
    }

    // ---------- crop ----------

    #[allow(clippy::too_many_arguments)]
    fn crop_mouse(&mut self, area: Rect, id: ItemId, grab: Option<[bool; 4]>, p: Pos2, over: bool, left: bool, left_up: bool) {
        let Some(item) = self.doc.board.get(id).cloned() else {
            self.settle_gesture(true);
            return;
        };
        let mut full = item.clone();
        set_crop(&mut full, crate::board::FULL_CROP);
        // the pointer in the picture, 0..1
        let v = rotate(self.view.to_board(area, p) - full.centre(), -item.rot);
        let u = [v.x / (item.w * item.sx) + 0.5, v.y / (item.h * item.sy) + 0.5];
        let reach = [REACH / self.view.now.zoom / (item.w * item.sx.abs()), REACH / self.view.now.zoom / (item.h * item.sy.abs())];
        let c = item.crop;
        let near = |v: f32, edge: f32, reach: f32| (v - edge).abs() <= reach;
        let inside = |i: usize| u[i] > c[i] - reach[i] && u[i] < c[i + 2] + reach[i];
        let mut edges =
            [near(u[0], c[0], reach[0]) && inside(1), near(u[1], c[1], reach[1]) && inside(0), near(u[0], c[2], reach[0]) && inside(1), near(u[1], c[3], reach[1]) && inside(0)];
        if inside(0) && inside(1) && !edges.contains(&true) {
            edges = [true; 4]; // inside: slide the frame over the picture
        }
        let hot = grab.unwrap_or(edges);
        if hot == [true; 4] {
            self.ctx.set_cursor_icon(CursorIcon::Move);
        } else if hot.contains(&true) {
            let (x, y) = (hot[0] || hot[2], hot[1] || hot[3]);
            self.ctx.set_cursor_icon(match (x, y) {
                (true, true) => CursorIcon::Crosshair,
                (true, false) => CursorIcon::ResizeHorizontal,
                _ => CursorIcon::ResizeVertical,
            });
        }
        let mut grab = grab;
        if left && over {
            if !edges.contains(&true) {
                self.settle_gesture(true); // a click beside it is done
                return;
            }
            grab = Some(edges);
        }
        if let Some(g) = grab {
            let mut n = c;
            if g == [true; 4] {
                let d = self.ctx.input(|i| i.pointer.delta()) / self.view.now.zoom;
                let d = rotate(d, -item.rot);
                let (dx, dy) = ((d.x / (item.w * item.sx)).clamp(-c[0], 1.0 - c[2]), (d.y / (item.h * item.sy)).clamp(-c[1], 1.0 - c[3]));
                n = [c[0] + dx, c[1] + dy, c[2] + dx, c[3] + dy];
            } else {
                let least = 0.01;
                if g[0] {
                    n[0] = u[0].clamp(0.0, c[2] - least);
                }
                if g[1] {
                    n[1] = u[1].clamp(0.0, c[3] - least);
                }
                if g[2] {
                    n[2] = u[0].clamp(c[0] + least, 1.0);
                }
                if g[3] {
                    n[3] = u[1].clamp(c[1] + least, 1.0);
                }
            }
            if n != c {
                self.doc.board.edit_items(&[id].into(), |i| set_crop(i, n));
            }
        }
        if left_up {
            grab = None;
        }
        self.canvas.gesture = Gesture::Crop { id, grab };
    }

    // ---------- video ----------

    /// The time bar of the one selected video, at its bottom edge.
    fn scrub_bar(&self, area: Rect) -> Option<(String, Rect)> {
        let mut s = self.doc.board.selected();
        let (Some(item), None) = (s.next(), s.next()) else { return None };
        let m = self.doc.media(item).filter(|m| m.kind == MediaKind::Video && m.duration > 0.0)?;
        let r = self.view.rect_to_screen(area, item.bounds()).intersect(area);
        if item.rot != 0.0 || r.width() < 120.0 || r.height() < 80.0 {
            return None;
        }
        Some((m.hash.clone(), Rect::from_min_max(pos2(r.min.x + 12.0, r.max.y - SCRUB - 8.0), pos2(r.max.x - 12.0, r.max.y - 8.0))))
    }
    fn scrub_to(&mut self, area: Rect, hash: &str, p: Pos2) {
        if let (Some((_, r)), Some(m)) = (self.scrub_bar(area), self.doc.store.media(hash)) {
            let t = ((p.x - r.min.x) / r.width()).clamp(0.0, 1.0);
            self.doc.players.seek(hash, f64::from(t) * (m.duration - 0.05).max(0.0));
        }
    }

    // ---------- drawing ----------

    fn draw(&mut self, ui: &egui::Ui, area: Rect, over: bool) {
        let t = self.tokens();
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, t.bg);
        self.draw_board(&painter, area, t);

        let seen = Rect::from_min_max(self.view.to_board(area, area.min), self.view.to_board(area, area.max));
        let middle = seen.center();
        let k = self.view.now.zoom * self.ctx.pixels_per_point();
        let items = self.doc.board.snapshot();
        let mut drawn = 0;
        let cropping = if let Gesture::Crop { id, .. } = self.canvas.gesture { Some(id) } else { None };
        for item in items.iter() {
            if !self.shown(item.id) || !item.bounds().intersects(seen) {
                continue;
            }
            drawn += 1;
            match &item.content {
                Content::Note(text) => {
                    if self.canvas.note.as_ref().is_none_or(|n| n.0 != item.id) {
                        self.draw_note(&painter, area, item, text, t);
                    }
                }
                Content::Media(hash) => {
                    let Some(m) = self.doc.store.media(hash) else { continue };
                    if cropping == Some(item.id) {
                        let mut full = (**item).clone();
                        set_crop(&mut full, crate::board::FULL_CROP);
                        self.draw_media(&painter, area, &full, &m, k, middle, t);
                        let quad = full.corners().map(|c| self.view.to_screen(area, c));
                        painter.add(Shape::convex_polygon(quad.to_vec(), t.dim, Stroke::NONE));
                    }
                    self.draw_media(&painter, area, item, &m, k, middle, t);
                }
            }
        }
        self.canvas.drawn = drawn;
        self.draw_overlay(&painter, area, over, cropping, t);
    }

    /// The board is exactly as large as what lies on it, and shrinks when something is removed.
    fn draw_board(&mut self, painter: &egui::Painter, area: Rect, t: &Tokens) {
        let Some(b) = self.doc.board.bounds().map(|b| b.expand(BOARD_PAD)) else {
            self.canvas.edge = None;
            return;
        };
        let now = self.canvas.edge.unwrap_or(b);
        let e = 1.0 - (-self.ctx.input(|i| i.stable_dt).min(0.05) / 0.045).exp();
        let mix = |a: Pos2, b: Pos2| a + (b - a) * e;
        let mut next = Rect::from_min_max(mix(now.min, b.min), mix(now.max, b.max));
        let off = (next.min - b.min).length() + (next.max - b.max).length();
        if off * self.view.now.zoom < 0.5 {
            next = b;
        } else {
            self.ctx.request_repaint();
        }
        self.canvas.edge = Some(next);
        painter.rect(self.view.rect_to_screen(area, next), theme::RADIUS_POPOVER, t.board, Stroke::new(1.0, t.border), StrokeKind::Inside);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_media(&mut self, painter: &egui::Painter, area: Rect, item: &Item, m: &Arc<Media>, k: f32, middle: Pos2, t: &Tokens) {
        let quad = item.corners().map(|c| self.view.to_screen(area, c));
        // how many pixels the whole picture would take
        let pixels = (item.w * item.sx.abs()).max(item.h * item.sy.abs()) * k;
        let rank = item.half().length() - (item.centre() - middle).length();
        let still = if m.kind == MediaKind::File { None } else { self.doc.pictures.get(m, pixels, rank) };
        let moving = if matches!(m.kind, MediaKind::Video | MediaKind::Animation) { self.doc.players.get(m, pixels) } else { None };
        let Some(id) = moving.or(still) else {
            painter.add(Shape::convex_polygon(quad.to_vec(), t.raised, Stroke::NONE));
            let r = self.view.rect_to_screen(area, item.bounds());
            if r.width() > 60.0 && (m.kind == MediaKind::File || self.doc.pictures.failed.contains_key(&m.hash)) {
                let p = painter.with_clip_rect(r.intersect(area));
                p.text(r.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, icon::FILE, theme::icon_font(28.0), t.muted);
                p.text(r.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, &m.name, theme::sans(theme::TEXT_SM), t.muted);
            }
            return;
        };
        let c = item.crop;
        let (u0, u1) = if item.sx < 0.0 { (c[2], c[0]) } else { (c[0], c[2]) };
        let (v0, v1) = if item.sy < 0.0 { (c[3], c[1]) } else { (c[1], c[3]) };
        let mut mesh = Mesh::with_texture(id);
        for (p, uv) in quad.into_iter().zip([pos2(u0, v0), pos2(u1, v0), pos2(u1, v1), pos2(u0, v1)]) {
            mesh.vertices.push(egui::epaint::Vertex { pos: p, uv, color: Color32::WHITE });
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);
        painter.add(Shape::mesh(mesh));
    }

    fn draw_note(&self, painter: &egui::Painter, area: Rect, item: &Item, text: &str, t: &Tokens) {
        let quad = item.corners().map(|c| self.view.to_screen(area, c));
        painter.add(Shape::convex_polygon(quad.to_vec(), t.note, Stroke::new(1.0, t.border)));
        let scale = self.view.now.zoom * item.sx.abs();
        // letters are drawn in steps of size, so zooming does not fill the letter memory
        let size = NOTE_TEXT * scale;
        if size < 3.0 {
            return;
        }
        let step = if size < 24.0 { size.ceil() } else { (size / 8.0).ceil() * 8.0 }.min(160.0);
        let k = step / NOTE_TEXT;
        let galley = painter.layout(text.to_string(), theme::sans(step), t.text, (item.w - 2.0 * NOTE_PAD) * k);
        let at = quad[0] + rotate(Vec2::splat(NOTE_PAD) * scale, item.rot);
        let mut shape = Shape::Text(egui::epaint::TextShape::new(Pos2::ZERO, galley, t.text).with_angle(item.rot.to_radians()));
        shape.transform(egui::emath::TSTransform::new(at.to_vec2(), size / step));
        painter.add(shape);
    }

    fn draw_overlay(&mut self, painter: &egui::Painter, area: Rect, over: bool, cropping: Option<ItemId>, t: &Tokens) {
        let screen = |c: [Pos2; 4]| c.map(|c| self.view.to_screen(area, c));
        let outline = |c: [Pos2; 4], width: f32, colour: Color32| {
            painter.add(Shape::closed_line(c.to_vec(), Stroke::new(width + 2.0, t.halo)));
            painter.add(Shape::closed_line(c.to_vec(), Stroke::new(width, colour)));
        };
        if let Some(i) = cropping.and_then(|id| self.doc.board.get(id)) {
            let c = screen(i.corners());
            outline(c, 1.5, t.accent);
            for n in 0..4 {
                for p in [c[n], c[n] + (c[(n + 1) % 4] - c[n]) / 2.0] {
                    painter.rect(Rect::from_center_size(p, Vec2::splat(8.0)), 1.0, t.accent, Stroke::new(1.0, t.on_accent), StrokeKind::Outside);
                }
            }
            return;
        }
        let still = matches!(self.canvas.gesture, Gesture::None | Gesture::Press { .. });
        if still
            && over
            && let Some(i) = self.canvas.hover.filter(|h| !self.doc.board.is_selected(*h)).and_then(|h| self.doc.board.get(h))
        {
            outline(screen(i.corners()), 1.0, t.accent.gamma_multiply(0.7));
        }
        let many = self.doc.board.selection.len() > 1;
        for i in self.doc.board.selected().filter(|i| self.shown(i.id)) {
            outline(screen(i.corners()), if many { 1.0 } else { 1.5 }, t.accent);
        }
        if still || matches!(self.canvas.gesture, Gesture::Scrub { .. }) {
            if let Some(c) = self.selection_corners().map(screen)
                && (c[0] - c[1]).length().min((c[1] - c[2]).length()) >= TINY
            {
                if many {
                    painter.add(Shape::closed_line(c.to_vec(), Stroke::new(1.0, t.accent)));
                }
                for p in c {
                    painter.rect(Rect::from_center_size(p, Vec2::splat(8.0)), 1.0, t.accent, Stroke::new(1.0, t.on_accent), StrokeKind::Outside);
                }
            }
            if let Some((hash, r)) = self.scrub_bar(area)
                && let Some(m) = self.doc.store.media(&hash)
            {
                self.draw_scrub(painter, &hash, r, m.duration, t);
            }
        }
        match &self.canvas.gesture {
            Gesture::Box { from, .. } => {
                if let Some(p) = self.ctx.pointer_latest_pos() {
                    let r = Rect::from_two_pos(self.view.to_screen(area, *from), p);
                    painter.rect(r, 0.0, t.accent.gamma_multiply(0.14), Stroke::new(1.0, t.accent), StrokeKind::Inside);
                }
            }
            Gesture::Transform(tr) => {
                for (axis, at) in &self.canvas.guides {
                    let p = self.view.to_screen(area, pos2(*at, *at));
                    let line = if *axis == Axis::X { [pos2(p.x, area.min.y), pos2(p.x, area.max.y)] } else { [pos2(area.min.x, p.y), pos2(area.max.x, p.y)] };
                    painter.line_segment(line, Stroke::new(1.0, t.accent));
                }
                if let Some(a) = tr.axis {
                    let p = self.view.to_screen(area, tr.pivot);
                    let line = if a == Axis::X { [pos2(area.min.x, p.y), pos2(area.max.x, p.y)] } else { [pos2(p.x, area.min.y), pos2(p.x, area.max.y)] };
                    painter.line_segment(line, Stroke::new(1.0, t.accent.gamma_multiply(0.5)));
                }
                if let (Some(label), Some(p)) = (&self.canvas.label, self.ctx.pointer_latest_pos()) {
                    let g = painter.layout_no_wrap(label.clone(), theme::mono(theme::TEXT_SM), t.text);
                    let r = Rect::from_min_size(p + vec2(18.0, 18.0), g.size() + vec2(16.0, 10.0));
                    let r = r.translate(vec2((area.max.x - r.max.x).min(0.0), (area.max.y - r.max.y).min(0.0)));
                    painter.rect(r, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    painter.galley(r.min + vec2(8.0, 5.0), g, t.text);
                }
            }
            _ => {}
        }
    }

    fn draw_scrub(&self, painter: &egui::Painter, hash: &str, r: Rect, duration: f64, t: &Tokens) {
        painter.rect_filled(r.expand2(vec2(6.0, 2.0)), theme::RADIUS_POPOVER, Color32::from_black_alpha(150));
        let at = (self.doc.players.position(hash) / duration).clamp(0.0, 1.0) as f32;
        let y = r.center().y;
        let line = |a: f32, b: f32, c: Color32| painter.line_segment([pos2(a, y), pos2(b, y)], Stroke::new(3.0, c));
        line(r.min.x, r.max.x, Color32::from_white_alpha(70));
        let x = r.min.x + r.width() * at;
        // on a dark plate in both themes
        let accent = theme::DARK.accent;
        line(r.min.x, x, accent);
        painter.circle_filled(pos2(x, y), 5.0, accent);
        let _ = t;
    }

    // ---------- notes ----------

    fn note_editor(&mut self, area: Rect) {
        let Some((id, mut text, first)) = self.canvas.note.take() else { return };
        let Some(item) = self.doc.board.get(id).cloned() else { return };
        let t = self.tokens();
        let scale = (self.view.now.zoom * item.sx.abs()).max(0.4);
        let at = self.view.to_screen(area, item.corners()[0]);
        let mut done = false;
        let shown = egui::Area::new(egui::Id::unique("note")).order(egui::Order::Middle).fixed_pos(at).constrain(false).show(&self.ctx, |ui| {
            egui::Frame::new().fill(t.note).stroke(Stroke::new(1.5, t.accent)).inner_margin(NOTE_PAD * scale).show(ui, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .font(theme::sans(NOTE_TEXT * scale))
                        .frame(egui::Frame::NONE)
                        .desired_rows(1)
                        .desired_width((item.w - 2.0 * NOTE_PAD) * scale)
                        .hint_text("Write a note"),
                );
                if first {
                    r.request_focus();
                }
                done = r.lost_focus() && !first;
            })
        });
        let h = shown.response.rect.height() / scale;
        if (h - item.h).abs() > 1.0 && h.is_finite() {
            self.doc.board.edit_items(&[id].into(), |i| {
                let top = i.centre() - rotate(vec2(0.0, i.half().y), i.rot);
                i.h = h;
                i.set_centre(top + rotate(vec2(0.0, i.half().y), i.rot));
            });
        }
        self.canvas.note = Some((id, text, false));
        if done || self.ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.finish_note();
        }
    }
    fn finish_note(&mut self) {
        let Some((id, text, _)) = self.canvas.note.take() else { return };
        if text.trim().is_empty() {
            self.doc.board.edit(|items| items.retain(|i| i.id != id));
            self.doc.board.selection.remove(&id);
        } else {
            let name: String = text.lines().next().unwrap_or("Note").chars().take(40).collect();
            self.doc.board.edit_items(&[id].into(), |i| {
                i.content = Content::Note(text.clone());
                i.name = name.clone();
            });
        }
        self.doc.board.commit();
        self.ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
    }
}

fn resize_icon(d: egui::ResizeDirection) -> CursorIcon {
    use egui::ResizeDirection::*;
    match d {
        North | South => CursorIcon::ResizeVertical,
        East | West => CursorIcon::ResizeHorizontal,
        NorthEast | SouthWest => CursorIcon::ResizeNeSw,
        NorthWest | SouthEast => CursorIcon::ResizeNwSe,
    }
}

/// Does the item, turned or not, touch the box?
fn touches(i: &Item, r: Rect) -> bool {
    if !i.bounds().intersects(r) {
        return false;
    }
    if i.rot == 0.0 {
        return true;
    }
    // the box seen from the item: no overlap on either of its own axes means they are apart
    let h = i.half();
    let c = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| rotate(p - i.centre(), -i.rot));
    let span = |f: fn(&Vec2) -> f32| c.iter().map(f).fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v), a.1.max(v)));
    let (x, y) = (span(|v| v.x), span(|v| v.y));
    x.0 <= h.x && x.1 >= -h.x && y.0 <= h.y && y.1 >= -h.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_selects_what_it_touches_not_the_empty_corner_of_a_turned_item() {
        let mut i = crate::board::test_item(1, 0.0, 0.0);
        i.rot = 45.0;
        let corner = i.bounds().min;
        assert!(!touches(&i, Rect::from_min_size(corner, vec2(4.0, 4.0))));
        assert!(touches(&i, Rect::from_center_size(Pos2::ZERO, vec2(1.0, 1.0))));
        assert!(touches(&i, Rect::from_center_size(Pos2::ZERO, vec2(900.0, 900.0))));
    }
}
