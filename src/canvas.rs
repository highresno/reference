//! The canvas: what the mouse and the keys do on it.
//!
//! Mouse, as in Create: wheel zooms, middle drag pans, Ctrl + wheel pans sideways, Shift + wheel pans up and down,
//! Ctrl + middle drag zooms. Dragging an item moves it and dragging on empty space selects, as on Create's node canvas.
//! Right drag moves the window, right click opens the menu. Dragging an item out of the window hands it to the program there.

use crate::app::App;
use crate::board::{FolderId, Item, ItemId, Unit, rotate};
use crate::camera::Pull;
use crate::cursor::Cursors;
use crate::dropper::Dropper;
use crate::handles::{Grip, Handles};
use crate::keymap::{Action, of_number_pad};
use crate::palette::{HELD_AT, Rgb};
use crate::platform;
use crate::tasks::Spot;
use crate::transform::{Axis, Held, Kind, Transform, set_crop};
use egui::{CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Vec2, ViewportCommand, pos2, vec2};
use std::collections::HashSet;
use std::sync::Arc;

const REACH: f32 = 8.0;
pub const DRAG_START: f32 = 4.0;
const SCRUB: f32 = 22.0;
const WINDOW_EDGE: f32 = 5.0;

#[derive(Default)]
pub enum Gesture {
    #[default]
    None,
    /// The button is down and nothing has moved yet.
    Press {
        at: Pos2,
        item: Option<Unit>,
        /// What it has hold of on the frame around the selection.
        grip: Option<Grip>,
        /// What it went down on in a task list.
        task: Option<(ItemId, Spot)>,
        /// And in a calendar.
        event: Option<(ItemId, crate::calendar::Spot)>,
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
    /// The dropper is on.
    Pick(Box<Dropper>),
    /// A new palette hangs on the pointer, here on the board, until the next click.
    Carry {
        colours: Vec<Rgb>,
        at: Pos2,
    },
    /// Something new from the menu hangs on the pointer until the next click.
    Place(Box<crate::placing::Placing>),
    /// One colour is dragged out of its palette.
    Colour {
        from: ItemId,
        index: usize,
    },
    /// A task is dragged by its dots: `tasks::Hand` knows which.
    Task,
    /// An event is dragged to another day: `calendar::Hand` knows which.
    Event,
    /// Right button: a click is the menu, a drag moves the window.
    Right(WindowDrag),
}

/// The right button is down. A drag moves the window.
pub struct WindowDrag {
    at: Pos2,
    screen: Option<[i32; 2]>,
    /// Where the window was, in pixels of the screen. None when it stays where it is.
    window: Option<Pos2>,
    pub moved: bool,
}
/// How far the hand may slip while it clicks with the right button.
const SLIP: f32 = 8.0;

impl WindowDrag {
    pub fn follow(&mut self, ctx: &egui::Context, p: Pos2) {
        self.moved |= self.window.is_some() && (p - self.at).length() > SLIP;
        if self.moved
            && let (Some(a), Some(b), Some(w)) = (self.screen, platform::pointer(), self.window)
        {
            // the scale is asked for each time: it is another one on another screen
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(moved_to(w, a, b, ctx.pixels_per_point())));
            ctx.request_repaint();
        }
    }
}
/// Where the window goes, in points, when the pointer went from `a` to `b` on the screen.
fn moved_to(window: Pos2, a: [i32; 2], b: [i32; 2], pixels_per_point: f32) -> Pos2 {
    ((window + vec2((b[0] - a[0]) as f32, (b[1] - a[1]) as f32)).to_vec2() / pixels_per_point).to_pos2()
}

/// What the view keeps showing when the window changes size.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fitted {
    Everything,
    Part(Rect),
    /// The window has the shape of this: no air around it.
    Filling(Rect),
}

#[derive(Default)]
pub struct Canvas {
    pub gesture: Gesture,
    pub guides: Vec<(Axis, f32)>,
    pub label: Option<String>,
    pub hover: Option<Unit>,
    /// Something came to the canvas we are on and may lie out of view.
    pub show_all: bool,
    /// The canvases around the folder we are in, where their names are on the screen.
    pub path: Vec<(FolderId, Rect)>,
    /// Letting go now puts what is moved in this folder, or out on the board with 0.
    pub drop_to: Option<FolderId>,
    pub before_focus: Option<(ItemId, crate::camera::Camera)>,
    pub fitted: Option<Fitted>,
    /// The window it was fitted in, and what the media panel took of that.
    pub fitted_in: Option<(Rect, f32)>,
    pub note: Option<crate::notes::Writing>,
    /// The paper that was picked last.
    pub paper: Option<crate::notes::Paper>,
    /// Where on the board something from the menu for adding is put down.
    pub add_at: Option<Pos2>,
    /// Where the pointer was last seen.
    pointer: Option<Pos2>,
    /// Where the pen would draw now, and whether Ctrl is held.
    pub pen_at: Option<(Pos2, bool)>,
    /// The board's edge as drawn, on its way to where it belongs.
    pub edge: Option<Rect>,
    pub drawn: usize,
    cursors: Cursors,
    /// The colour that was just copied, and until when that is shown.
    pub copied: Option<(ItemId, usize, f64)>,
    pub pointed_colour: Option<(ItemId, usize)>,
    /// The colour the menu was opened on.
    pub menu_colour: Option<(ItemId, usize)>,
    pub tasks: crate::tasks::Hand,
    pub calendars: crate::calendar::Hand,
    pub fences: crate::fence::Fences,
}

impl Canvas {
    /// Items follow the pointer right now, so the board is not in a state worth keeping.
    pub fn moving(&self) -> bool {
        matches!(self.gesture, Gesture::Transform(_) | Gesture::Crop { grab: Some(_), .. })
    }
    pub fn pointer(&self) -> Option<Pos2> {
        self.pointer
    }
    pub fn set_pointer(&mut self, p: Pos2) {
        self.pointer = Some(p);
    }
}

impl App {
    pub fn canvas_ui(&mut self, ui: &mut egui::Ui, area: Rect) {
        let r = ui.interact(area, ui.scope_id().with("canvas"), Sense::click_and_drag());
        let time = self.time();
        if std::mem::take(&mut self.view.by_hand) {
            self.canvas.fitted = None;
        }
        if std::mem::take(&mut self.canvas.show_all) {
            self.fit_to(area, Fitted::Everything);
        }
        let window = (area, self.panel_takes(area));
        if area.width() > 10.0
            && self.canvas.fitted_in != Some(window)
            && let Some(what) = self.canvas.fitted
        {
            if let Some(to) = self.camera_for(area, what) {
                // the panel slides the picture over; an edge that is dragged takes it along
                match self.canvas.fitted_in {
                    Some((before, _)) if before == area && !self.panel.dragging() => self.view.go(to, time),
                    _ => self.view.set(to),
                }
            }
            self.canvas.fitted_in = Some(window);
        }
        if self.view.tick(time) {
            self.ctx.request_repaint();
        }
        // a fast hand is already somewhere else when the frame is drawn: a press belongs to what it went down on
        let over = match self.pressed_at() {
            Some(p) => area.contains(p) && self.ctx.layer_id_at(p).is_none_or(|l| l == r.layer_id),
            None => r.contains_pointer(),
        } || self.menu_on_text(area);
        let over = over && !self.chrome.modal();
        self.take_edge();
        self.write_keys(area);
        self.event_keys(area);
        self.keys(area);
        self.wheel(area, over);
        if self.pen.up() && matches!(self.canvas.gesture, Gesture::None) {
            self.pen_mouse(area, r.layer_id);
        } else {
            self.canvas.pen_at = None;
            self.mouse(area, over);
        }
        self.watch_inside(area);
        self.watch_colours(area, over && !self.pen.up());
        self.watch_calendars(area, over && !self.pen.up());
        self.watch_tasks(area, over && !self.pen.up());
        self.watch_notes(area, over && !self.pen.up());
        self.watch_fences(over && !self.pen.up());
        self.draw(ui, area, over);
        self.note_editor(area);
        self.task_editor(area);
        self.event_editor(area);
        self.fence_editor(area);
    }
    /// The right button is for the menu also on the text that is written on a card.
    fn menu_on_text(&self, area: Rect) -> bool {
        let right = self.ctx.input(|i| i.pointer.secondary_down() || i.pointer.secondary_released());
        right && self.ctx.pointer_latest_pos().is_some_and(|p| area.contains(p) && self.over_text(p))
    }

    /// The pointer is on the text field of a list, a note or a calendar.
    fn over_text(&self, p: Pos2) -> bool {
        self.over_task_text(p) || self.over_note_text(p) || self.over_event_text(p)
    }
    /// The list, the note or the calendar that is written in.
    pub fn written_in(&self) -> Option<ItemId> {
        let c = &self.canvas;
        c.tasks.writing.as_ref().map(|w| w.list).or(c.note.as_ref().map(|n| n.id)).or(c.calendars.writing.as_ref().map(|w| w.calendar))
    }

    // ---------- keys ----------

    fn keys(&mut self, area: Rect) {
        if self.chrome.takes_keys() {
            return;
        }
        // while a note is written only saving gets through: Esc and letters belong to the note
        let writing = self.written_in().is_some() || self.canvas.fences.writes() || self.ctx.egui_wants_keyboard_input();
        let mut events = self.ctx.input(|i| i.events.clone());
        events.append(&mut self.tabs);
        let mut events = std::collections::VecDeque::from(events);
        while let Some(e) = events.pop_front() {
            let egui::Event::Key { key, pressed: true, repeat, modifiers, .. } = e else { continue };
            if writing && self.written_in().is_some() && self.gesture_key(key, modifiers, area) {
                continue;
            }
            if writing {
                let command = modifiers.command || modifiers.ctrl;
                let save = |a: &Action| matches!(a, Action::Save | Action::SaveAs | Action::New | Action::Open);
                if command
                    && !repeat
                    && let Some(a) = self.keymap.pressed(modifiers, key, false).filter(save)
                {
                    self.run(a, area);
                }
                continue;
            }
            if self.pen_key(key, modifiers) || self.gesture_key(key, modifiers, area) {
                continue;
            }
            if key == Key::Escape {
                if self.clean {
                    self.clean = false;
                } else if self.doc.board.selection.is_empty() {
                    if self.solo.is_some() {
                        self.end_solo();
                    } else if let Some(at) = Some(self.doc.board.at()).filter(|at| *at != 0) {
                        self.go_out(area, self.doc.board.folder(at).map_or(0, |f| f.parent));
                    }
                }
                self.doc.board.selection.clear();
                continue;
            }
            let pad = of_number_pad(key) && platform::number_pad();
            if let Some(a) = self.keymap.pressed(modifiers, key, pad) {
                let again = matches!(a, Action::FrameBack | Action::FrameOn | Action::Undo | Action::Redo) || format!("{a:?}").starts_with("Nudge");
                if !repeat || again {
                    self.run(a, area);
                }
                if self.canvas.note.is_some() {
                    self.write_note_later(events);
                    return;
                }
                if self.written_in().is_some() {
                    // a fast hand wrote on before the frame was drawn
                    self.write_later(events);
                    return;
                }
            }
        }
    }

    /// Keys while something is being moved, scaled, turned or cropped.
    fn gesture_key(&mut self, key: Key, held: egui::Modifiers, area: Rect) -> bool {
        // a command, not part of the move: `run` finishes the move first
        if held.command || held.ctrl || held.alt {
            return false;
        }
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
                    Key::M | Key::S | Key::R if t.modal => {
                        let kind = match key {
                            Key::M => Kind::Move,
                            Key::S => Kind::Scale,
                            _ => Kind::Rotate,
                        };
                        let start: Vec<Arc<Item>> = t.start.values().cloned().collect();
                        self.doc.board.put(&start.iter().map(|i| (i.id, (**i).clone())).collect());
                        if let Some(t) = self.following(kind, start, area) {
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
            Gesture::Pick(_) | Gesture::Carry { .. } | Gesture::Place(_) | Gesture::Colour { .. } | Gesture::Task | Gesture::Event
                if matches!(key, Key::Escape | Key::X | Key::Delete) =>
            {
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
        if !over || self.pen.busy() {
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

    /// Where a button went down since the frame before.
    pub fn pressed_at(&self) -> Option<Pos2> {
        self.ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::PointerButton { pos, pressed: true, .. } => Some(*pos),
                _ => None,
            })
        })
    }

    pub fn start_window_drag(&self, p: Pos2) -> WindowDrag {
        // Windows takes a maximized window back to its small size when it is told to move
        let whole = self.ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false));
        let scale = self.ctx.pixels_per_point();
        let window = self.ctx.input(|i| i.viewport().outer_rect).filter(|_| !whole).map(|r| (r.min.to_vec2() * scale).to_pos2());
        WindowDrag { at: p, screen: platform::pointer(), window, moved: false }
    }

    fn mouse(&mut self, area: Rect, over: bool) {
        // a pen, or a click during a slow frame, can go down and up between two frames
        let both = self.ctx.input(|i| [PointerButton::Primary, PointerButton::Secondary].into_iter().any(|b| i.pointer.button_pressed(b) && i.pointer.button_released(b)));
        if both && matches!(self.canvas.gesture, Gesture::None | Gesture::Pick(_)) {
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
        // a gesture goes on, and ends, where the pointer was last seen when it is gone from the window
        self.canvas.pointer = pos.or(self.canvas.pointer);
        let mut known = if matches!(self.canvas.gesture, Gesture::None) { pos } else { self.canvas.pointer };
        // a fast hand moves on before the frame is drawn: what it grabs is where the button went down
        if (left || right || middle) && matches!(self.canvas.gesture, Gesture::None | Gesture::Crop { .. } | Gesture::Pick(_) | Gesture::Carry { .. } | Gesture::Place(_)) {
            known = self.pressed_at().or(known);
            self.ctx.request_repaint();
        }
        let Some(p) = known else {
            self.canvas.hover = None;
            return;
        };
        let world = self.view.to_board(area, p);
        self.canvas.hover = if over { self.under(area, p) } else { None };

        // panning works in the middle of everything
        let in_hand = matches!(
            self.canvas.gesture,
            Gesture::Transform(_) | Gesture::Crop { .. } | Gesture::Pick(_) | Gesture::Carry { .. } | Gesture::Place(_) | Gesture::Colour { .. } | Gesture::Task | Gesture::Event
        );
        if over && middle && !in_hand {
            self.canvas.gesture = if held.ctrl { Gesture::ZoomDrag { at: p, y: p.y - p.x, zoom: self.view.now.zoom } } else { Gesture::Pan };
            return;
        }
        if self.ctx.input(|i| i.pointer.middle_down()) && in_hand {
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
                let closer = z >= self.view.now.zoom;
                self.view.zoom_to(area, at, z, None);
                self.view.pulled = Some(Pull { at, closer });
                if !middle_up {
                    self.canvas.gesture = Gesture::ZoomDrag { at, y, zoom };
                }
            }
            Gesture::Transform(mut t) => {
                // the pointer left with something in hand
                if !t.modal && t.kind == Kind::Move && !area.expand(1.0).contains(p) && self.doc.board.selected().any(|i| i.media().is_some() || i.is_drawing()) && cfg!(windows) {
                    let from = t.taken_at();
                    self.canvas.gesture = Gesture::Transform(t);
                    self.settle_gesture(false);
                    self.drag_out(Some(from));
                    return;
                }
                if t.waiting && pos.is_some() && area.contains(p) {
                    t.place(world);
                }
                if right && over || right && t.modal {
                    self.settle_gesture(false);
                    return;
                }
                let others: Vec<Rect> = if held.ctrl && t.kind == Kind::Move {
                    let seen = Rect::from_min_max(self.view.to_board(area, area.min), self.view.to_board(area, area.max));
                    let board = &self.doc.board;
                    board
                        .on(board.at())
                        .iter()
                        .filter(|u| !t.start.contains_key(&u.id()) && self.unit_shown(**u) && !board.get(u.id()).is_some_and(Item::is_fence))
                        .filter_map(|u| board.place_of(*u))
                        .filter(|b| b.intersects(seen))
                        .collect()
                } else {
                    vec![]
                };
                if t.kind == Kind::Move {
                    self.doc.board.hold(t.start.keys().copied());
                } else {
                    self.doc.board.let_go();
                }
                let o = t.at(world, held, &others, REACH / self.view.now.zoom);
                if t.kind == Kind::Move && !t.waiting {
                    self.begin_aim();
                }
                self.doc.board.put(&o.items);
                if let Some((frame, grip)) = t.hold {
                    self.point_with(t.turned_frame().unwrap_or(frame), grip, world, true);
                }
                if t.kind == Kind::Slide {
                    self.ctx.set_cursor_icon(CursorIcon::Move);
                }
                // with the button held it is the pointer that points; with M it is where things end up
                let at = if t.modal { self.doc.board.selection_bounds().map(|b| b.center()) } else { Some(world) };
                let aims = t.kind == Kind::Move && t.number().is_none() && !t.waiting;
                self.canvas.drop_to = at.filter(|_| aims).and_then(|at| self.path_at(p).or_else(|| self.doc.board.folder_at(at)));
                if t.kind == Kind::Move && !t.waiting {
                    // over a folder it is on its way out of the frame
                    let aside = self.canvas.drop_to.is_some_and(|f| f != self.doc.board.at());
                    let at = if t.modal || t.number().is_some() { self.doc.board.selection_bounds().map(|b| b.center()) } else { Some(world) };
                    self.aim_fence(at, aside);
                } else {
                    self.fences_as_before();
                }
                self.canvas.guides = o.guides;
                self.canvas.label = Some(o.label);
                self.canvas.calendars.forget_day();
                if aims && self.canvas.drop_to.is_none() && self.aim_day(area, p, &t) {
                    // they show on the day and stay where they are
                    self.fences_as_before();
                    self.doc.board.put(&t.start.iter().map(|(id, i)| (*id, (**i).clone())).collect());
                    self.canvas.guides.clear();
                    self.canvas.label = None;
                }
                let done = if t.modal { left } else { left_up || !down };
                let dragged = !t.modal && t.kind == Kind::Move;
                self.canvas.gesture = Gesture::Transform(t);
                if done {
                    self.settle_carried(area);
                    self.settle_gesture(true);
                } else {
                    let aimed = self.canvas.drop_to.is_some() || self.canvas.calendars.aims_at_day();
                    self.watch_edge(area, p, dragged && !aimed);
                }
            }
            Gesture::Crop { id, grab } => self.crop_mouse(area, id, grab, p, over, left, left_up),
            Gesture::Pick(d) => {
                if right && over {
                    self.end_dropper(&d);
                    return;
                }
                let up = left_up || !left && ups && !self.ctx.input(|i| i.pointer.primary_down());
                self.dropper_mouse(area, d, p, over, held.shift, left, up);
            }
            Gesture::Carry { colours, .. } => {
                if right && over {
                    self.canvas.drop_to = None;
                    return;
                }
                if left && over {
                    self.place_palette(colours, HELD_AT, world);
                } else {
                    self.ctx.set_cursor_icon(CursorIcon::Grabbing);
                    self.aim_palette(p, world);
                    self.canvas.gesture = Gesture::Carry { colours, at: world };
                }
            }
            Gesture::Place(placing) => {
                if right && over {
                    return;
                }
                if left && over {
                    self.put_down(&placing, area, world);
                } else {
                    self.ctx.set_cursor_icon(CursorIcon::Grabbing);
                    self.canvas.gesture = Gesture::Place(placing);
                }
            }
            Gesture::Colour { from, index } => {
                self.ctx.set_cursor_icon(CursorIcon::Grabbing);
                if right {
                    self.canvas.drop_to = None;
                    return;
                }
                if left_up || !down {
                    if over || self.canvas.drop_to.is_some() {
                        self.move_colour(from, index, world);
                    }
                } else {
                    self.aim_palette(p, world);
                    self.canvas.gesture = Gesture::Colour { from, index };
                }
            }
            Gesture::Task => {
                if right {
                    self.canvas.tasks.let_go();
                    return;
                }
                self.aim_task(area, p);
                if left_up || !down {
                    self.drop_task();
                } else {
                    self.canvas.gesture = Gesture::Task;
                }
            }
            Gesture::Event => {
                if right {
                    self.settle_gesture(false);
                    return;
                }
                self.aim_event(area, p);
                if left_up || !down {
                    self.drop_event();
                } else {
                    self.canvas.gesture = Gesture::Event;
                }
            }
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
                let board = &self.doc.board;
                let hit = |u: &Unit| match u {
                    // a frame is caught whole, or only what is in it is
                    Unit::Item(i) if let Some(f) = board.get(*i).filter(|i| i.is_fence()) => rect.contains_rect(f.bounds()),
                    Unit::Item(i) => board.get(*i).is_some_and(|i| touches(i, rect)),
                    u => board.place_of(*u).is_some_and(|r| r.intersects(rect)),
                };
                let hits: Vec<Unit> = board.on(board.at()).iter().copied().filter(|u| self.unit_shown(*u) && hit(u)).collect();
                let hits = board.ids_of(&hits);
                self.doc.board.selection = self.doc.board.with_group(before.iter().copied().chain(hits).collect());
                if !left_up && down {
                    self.canvas.gesture = Gesture::Box { from, before };
                }
            }
            Gesture::Press { at, item, grip, task, event, add } => {
                if left_up || !down {
                    if !add
                        && let Some(task) = task
                        && self.click_task(area, task, at)
                    {
                        return;
                    }
                    if !add
                        && let Some(event) = event
                        && self.click_event(area, event, at)
                    {
                        return;
                    }
                    if !add && !matches!(grip, Some(Grip::Scale(_))) && self.click_note(area, item, at) {
                        return;
                    }
                    if let Some(fence) = self.writes_fence_at(at).filter(|_| !add) {
                        self.write_fence(fence);
                        return;
                    }
                    if let Some(c) = self.colour_under(area, at).filter(|_| !add) {
                        self.copy_colour(c);
                        return;
                    }
                    // a click on a point of the frame leaves the selection as it is
                    let on_frame = matches!(grip, Some(Grip::Scale(_))) && item.is_none_or(|u| self.is_picked(u));
                    if !on_frame && (item.is_some() || !add) {
                        self.pick(item, add);
                    }
                    if double {
                        self.double_click(area, held);
                    }
                } else if (p - at).length() > DRAG_START {
                    let from = self.view.to_board(area, at);
                    if grip.is_none() && !add && (task.is_some_and(|t| self.lift_task(t)) || event.is_some_and(|e| self.lift_event(area, e, at))) {
                        return;
                    }
                    // what is written until now stays, also when the move is given up
                    if let Some(id) = self.written_in() {
                        self.next_step(id);
                    }
                    if let (Some(g), Some(frame)) = (grip, self.selection_frame()) {
                        let kind = if matches!(g, Grip::Turn(_)) { Kind::Rotate } else { Kind::Scale };
                        let items = self.doc.board.in_hand();
                        self.doc.board.begin();
                        if let Some(t) = Transform::new(kind, false, items, self.doc.board.selection_bounds(), from, Some((frame, g))) {
                            self.canvas.gesture = Gesture::Transform(t);
                        }
                    } else if let Some((from, index)) = self.takes_colour(area, at).filter(|_| !add) {
                        self.canvas.gesture = Gesture::Colour { from, index };
                    } else if let Some(unit) = item {
                        // Ctrl held for snapping does not pick up what was selected before
                        if !self.is_picked(unit) {
                            self.pick(Some(unit), false);
                        }
                        let kind = if add && self.slides(unit) { Kind::Slide } else { Kind::Move };
                        self.doc.board.begin();
                        let items = self.doc.board.in_hand();
                        if let Some(t) = Transform::new(kind, false, items, self.doc.board.selection_bounds(), from, None) {
                            self.canvas.gesture = Gesture::Transform(t);
                        }
                    } else {
                        self.canvas.gesture = Gesture::Box { from, before: if add { self.doc.board.selection.clone() } else { HashSet::new() } };
                    }
                } else {
                    self.canvas.gesture = Gesture::Press { at, item, grip, task, event, add };
                }
            }
            Gesture::Right(mut d) => {
                if right_up {
                    if !d.moved && over {
                        if let Some(unit) = self.canvas.hover
                            && !self.is_picked(unit)
                        {
                            self.pick(Some(unit), false);
                        } else if self.canvas.hover.is_none() {
                            self.doc.board.selection.clear();
                        }
                        if !self.canvas.hover.is_some_and(|u| self.writes_in(u.id())) {
                            self.finish_tasks();
                            self.finish_note();
                        }
                        self.finish_event();
                        self.canvas.menu_colour = self.colour_under(area, p);
                        self.menu_on_task(area, p);
                        self.menu_on_event(area, p);
                        self.chrome.open_menu(p);
                    }
                } else if down {
                    d.follow(&self.ctx, p);
                    self.canvas.gesture = Gesture::Right(d);
                }
            }
            Gesture::None => {
                if !over {
                    if left && !self.chrome.modal() && !self.over_text(p) && !self.over_papers(p) {
                        self.finish_writing();
                    }
                    return;
                }
                if let Some(direction) = self.window_edge(area, p) {
                    self.ctx.set_cursor_icon(resize_icon(direction));
                    if left {
                        self.ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
                    }
                    return;
                }
                if right {
                    self.canvas.gesture = Gesture::Right(self.start_window_drag(p));
                    return;
                }
                if left {
                    self.finish_fence();
                }
                // the writing ends with this, and then things may lie elsewhere
                use crate::calendar::Spot as Place;
                let wrote = self.canvas.calendars.writing.as_ref().map(|w| w.calendar).filter(|_| left);
                let again = wrote.is_some_and(|id| self.blank_day(id).is_some_and(|d| self.event_spot(area, p) == Some((id, Place::Day(d)))));
                if left && !again {
                    self.finish_event();
                }
                // beside what was written, that is all a click does
                let done = |id: ItemId, s: Place| wrote == Some(id) && matches!(s, Place::Day(_));
                let event = self.event_spot(area, p).map(|(id, s)| (id, if done(id, s) { Place::Done } else { s }));
                let (task, grip) = (self.task_spot(area, p), self.grip(area, p));
                if left && !self.canvas.hover.is_some_and(|u| self.writes_in(u.id())) && grip.is_none_or(|_| self.chosen_list().is_none() && self.chosen_note().is_none()) {
                    self.finish_tasks();
                    self.finish_note();
                }
                if let (Some(g), Some(frame)) = (grip, self.selection_frame()) {
                    self.point_with(frame, g, world, false);
                } else if held.ctrl && self.canvas.hover.is_some_and(|u| self.slides(u)) {
                    self.ctx.set_cursor_icon(CursorIcon::Move);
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
                self.canvas.gesture = Gesture::Press { at: p, item: self.canvas.hover, grip, task, event, add: held.ctrl };
            }
        }
    }

    /// Double click: this one fills the window; again: back to where you were.
    fn double_click(&mut self, area: Rect, held: Held) {
        let time = self.time();
        let id = match self.canvas.hover {
            Some(Unit::Item(id)) => id,
            Some(Unit::Folder(f)) => {
                self.go_in(area, f);
                return;
            }
            None => {
                if !held.ctrl {
                    self.focus(area, true);
                }
                return;
            }
        };
        let Some(item) = self.doc.board.get(id).cloned() else { return };
        match self.canvas.before_focus.take() {
            Some((was, camera)) if was == id => self.view.go(camera, time),
            before => {
                self.canvas.before_focus = Some((id, before.map_or(self.view.target(), |b| b.1)));
                self.view.go(self.fit(area, item.bounds()), time);
            }
        }
    }

    pub fn window_edge(&self, area: Rect, p: Pos2) -> Option<egui::ResizeDirection> {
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

    /// Around the selection on the board: turned with a single item, straight around several.
    pub fn selection_frame(&self) -> Option<Handles> {
        let corners = match self.doc.board.selected_units()[..] {
            [one] => self.outline_of(one).filter(|_| self.unit_shown(one)),
            _ if self.doc.board.selected().all(|i| i.is_pin()) => None,
            _ => self.doc.board.selection_bounds().map(|b| [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom()]),
        };
        corners.map(Handles::new)
    }
    /// A folder or a frame alone is never turned.
    pub fn selection_turns(&self) -> bool {
        !matches!(self.doc.board.selected_units()[..], [Unit::Folder(_)]) && self.doc.board.selected_fence().is_none()
    }
    pub fn on_screen(&self, area: Rect, frame: Handles) -> Handles {
        Handles { middle: self.view.to_screen(area, frame.middle), half: frame.half * self.view.now.zoom, ..frame }
    }
    pub fn grip(&self, area: Rect, p: Pos2) -> Option<Grip> {
        // what can be pressed on a card goes before the frame around it
        if self.task_spot(area, p).is_some_and(|s| s.1.control()) || self.event_spot(area, p).is_some_and(|s| s.1.control()) || self.fence_name_at(p).is_some() {
            return None;
        }
        self.on_screen(area, self.selection_frame()?).grip(p, self.selection_turns())
    }

    /// Ctrl and a drag moves this picture behind its crop: it is cropped, and all that is selected.
    fn slides(&self, unit: Unit) -> bool {
        let Unit::Item(id) = unit else { return false };
        self.doc.board.selected_units()[..] == [unit] && self.doc.board.get(id).is_some_and(|i| i.cropped() && i.media().is_some())
    }
    /// The pointer over a grip or while it is held, for this frame.
    fn point_with(&mut self, frame: Handles, grip: Grip, pointer: Pos2, held: bool) {
        let (arrow, to) = frame.arrow(grip, pointer, held);
        let image = self.canvas.cursors.get(arrow, to, self.ctx.pixels_per_point());
        self.ctx.set_cursor_image(image);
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

    /// The time bar of the one selected video or animation, at its bottom edge.
    pub fn scrub_bar(&self, area: Rect) -> Option<(String, Rect)> {
        let [Unit::Item(id)] = self.doc.board.selected_units()[..] else { return None };
        let item = self.doc.board.get(id)?;
        let m = self.doc.media(item).filter(|m| m.duration > 0.0)?;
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
}

pub fn resize_icon(d: egui::ResizeDirection) -> CursorIcon {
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

    #[test]
    fn the_window_follows_the_pointer_also_onto_a_screen_with_another_scale() {
        let window = pos2(300.0, 150.0);
        assert_eq!(moved_to(window, [500, 500], [500, 500], 1.5), pos2(200.0, 100.0));
        assert_eq!(moved_to(window, [500, 500], [800, 440], 1.5) * 1.5, pos2(600.0, 90.0));
        assert_eq!(moved_to(window, [500, 500], [800, 440], 1.0), pos2(600.0, 90.0));
    }
}
