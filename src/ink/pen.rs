//! Drawing by hand: what mouse, pen and keys do while the pen or the eraser is up. What is drawn belongs to the picture it
//! starts on and ends at its edge; on the empty board it is a thing of its own.

use super::raster::Plane;
use super::{Ink, InkId, Stroke};
use crate::app::App;
use crate::board::{FolderId, Item, ItemId, Place, Unit};
use crate::canvas::{Gesture, WindowDrag, resize_icon};
use crate::dropper::Dropper;
use crate::keymap::Action;
use crate::palette::Rgb;
use crate::theme::{self, Tokens};
use egui::{Align2, Color32, CursorIcon, Event, Key, LayerId, Modifiers, PointerButton, Pos2, Rect, Shape, TextureHandle, ViewportCommand, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

pub const SIZES: std::ops::RangeInclusive<f32> = 1.0..=400.0;
const RECENT: usize = 8;
/// A line that starts this near a drawing on the board, on screen, goes on with it.
const JOINS: f32 = 40.0;
/// How near a line of a drawing one must point to take hold of it, on screen.
const LINE_REACH: f32 = 6.0;
/// A straight line starts when the pointer has moved this far.
const STRAIGHT: f32 = 3.0;
const MOST: u32 = 4096;
/// The lightest touch still leaves a line.
const LIGHTEST: f32 = 0.05;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pen,
    Eraser,
}

/// All but the size in percent. The size is that on screen, at any zoom.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Brush {
    pub size: f32,
    pub hard: f32,
    pub opacity: f32,
    pub flow: f32,
    pub smooth: f32,
}
/// How the pen and the eraser were left.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub colour: Rgb,
    /// The newest first.
    pub recent: Vec<Rgb>,
    pub pen: Brush,
    pub eraser: Brush,
}
impl Default for Settings {
    fn default() -> Self {
        let brush = |size, smooth| Brush { size, hard: 100.0, opacity: 100.0, flow: 100.0, smooth };
        Self {
            colour: [0xFF, 0x5A, 0x3C],
            recent: vec![[0xFF; 3], [0xFF, 0xD5, 0x4A], [0x4F, 0xD1, 0xFF], [0x3D, 0xD6, 0xA6], [0xB9, 0xA5, 0xF6], [0xF4, 0x72, 0xB6], [0x11, 0x11, 0x13], [0x8A, 0x8A, 0x94]],
            pen: brush(6.0, 30.0),
            eraser: brush(36.0, 0.0),
        }
    }
}
impl Settings {
    pub fn brush(&mut self, tool: Tool) -> &mut Brush {
        if tool == Tool::Eraser { &mut self.eraser } else { &mut self.pen }
    }
    /// Take another colour. The one that was in use goes to the recent ones.
    pub fn take(&mut self, new: Rgb, from: Rgb) {
        self.colour = new;
        if new != from {
            self.recent.retain(|c| *c != new && *c != from);
            self.recent.insert(0, from);
            self.recent.truncate(RECENT);
        }
    }
}

#[derive(Default)]
enum Doing {
    #[default]
    Nothing,
    Line(Line),
    /// Size or hardness by dragging sideways.
    Adjust {
        hard: bool,
        at: Pos2,
        before: f32,
    },
    /// The loupe is out. `let_go`: the colour is taken as soon as the picture has been read.
    Eye {
        dropper: Box<Dropper>,
        let_go: bool,
    },
    Right(WindowDrag),
}
struct Line {
    /// None = a new drawing on the board.
    on: Option<ItemId>,
    place: Place,
    /// Drawn as one straight line from here, on screen.
    from: Option<Pos2>,
    /// Where the smoothed line is, and how hard it is pressed there.
    at: Pos2,
    force: f32,
    end: Pos2,
}

/// The open panel with colour and brush.
pub struct Panel {
    pub at: Pos2,
    /// Which corner of it lies there.
    pub corner: Align2,
    /// The colour from before it was opened.
    from: Rgb,
    pub hsv: super::colour::Hsv,
    pub hex: String,
    pub bad: bool,
    /// Opened in this frame, maybe by a press that is over already.
    pub new: bool,
}

struct Wiped {
    moment: u64,
    ink: InkId,
}

#[derive(Default)]
pub struct Pen {
    pub tool: Option<Tool>,
    /// The thing whose history is on the bar.
    pub act: Option<ItemId>,
    last_act: Option<ItemId>,
    /// From the pen is taken up until it is put away is one round.
    rounds: HashMap<InkId, usize>,
    /// Where the last line ended, and on which canvas. Shift goes on from there.
    last: Option<(Pos2, FolderId)>,
    /// How hard a real pen is pressed. None = a mouse.
    force: Option<f32>,
    doing: Doing,
    pub panel: Option<Panel>,
    /// The menu for deleting the history stands on this point.
    pub wipe_menu: Option<Pos2>,
    wiped: Option<Wiped>,
    /// Where the bar lay in the last frame.
    pub bar: Option<Rect>,
    pub track: super::bar::Track,
    pub demo: Option<(String, TextureHandle)>,
}
impl Pen {
    pub fn up(&self) -> bool {
        self.tool.is_some()
    }
    pub fn drawing(&self) -> bool {
        matches!(self.doing, Doing::Line(_))
    }
    /// The view stands still meanwhile.
    pub fn busy(&self) -> bool {
        !matches!(self.doing, Doing::Nothing)
    }
}

/// These work with the pen up. Everything else puts it away first.
fn stays(a: Action) -> bool {
    use Action::*;
    matches!(
        a,
        Draw | Erase
            | Undo
            | Redo
            | Save
            | SaveAs
            | Search
            | Focus
            | FrameAll
            | Zoom1
            | Zoom2
            | Zoom4
            | Zoom8
            | Panel
            | Maximize
            | OnTop
            | Opacity
            | CleanView
            | ClickThrough
            | Theme
            | Keys
            | Updates
            | Performance
            | Play
    )
}
/// These may put it away with a key. The others would change what was selected, which can't be seen now.
fn leaves(a: Action) -> bool {
    matches!(a, Action::New | Action::Open | Action::Import | Action::Paste | Action::AddMenu | Action::AddTaskList | Action::PickColors) || crate::notes::kind_of(a).is_some()
}

impl App {
    // ---------- up and away ----------

    pub fn hold(&mut self, tool: Tool) {
        if self.pen.tool == Some(tool) {
            self.put_pen_away();
            return;
        }
        self.pen_cancel();
        self.close_pen_panel(true);
        if !self.pen.up() {
            self.pen.rounds.clear();
            self.pen.last = None;
            let here = |id: &ItemId| self.doc.board.canvas_of(*id) == self.doc.board.at() && self.doc.board.get(*id).is_some_and(|i| i.is_drawing() || i.media().is_some());
            let act = self.doc.board.selected().map(|i| i.id).find(here).or(self.pen.last_act.filter(here));
            self.draws_on(act);
        }
        self.pen.tool = Some(tool);
        self.canvas.hover = None;
    }
    /// What was drawn on is selected afterwards.
    fn draws_on(&mut self, act: Option<ItemId>) {
        self.pen.act = act;
        self.doc.board.selection = act.into_iter().collect();
    }
    pub fn put_pen_away(&mut self) {
        if !self.pen.up() {
            return;
        }
        self.pen_let_go();
        self.close_pen_panel(true);
        self.pen.tool = None;
        self.pen.wipe_menu = None;
        self.pen.bar = None;
        self.pen.last_act = self.pen.act;
        // a drawing with nothing on it could never be found again
        let board = &self.doc.board;
        let gone: Vec<ItemId> = board.items().iter().filter(|i| i.is_drawing() && board.ink(i).is_none_or(Ink::blank)).map(|i| i.id).collect();
        if !gone.is_empty() {
            self.doc.board.edit(|items| items.retain(|i| !gone.contains(&i.id)));
        }
        let act = self.pen.act.take().filter(|a| self.doc.board.get(*a).is_some());
        self.doc.board.selection = act.into_iter().collect();
        self.prefs.save();
    }
    /// Another program took over, or something else must be done now: a line that is being drawn is done.
    pub fn pen_let_go(&mut self) {
        if self.pen.drawing() {
            self.end_line();
        }
        self.pen_cancel();
    }
    fn pen_cancel(&mut self) {
        match std::mem::take(&mut self.pen.doing) {
            Doing::Line(_) => self.doc.drawings.drop_live(),
            Doing::Adjust { hard, before, .. } => self.set_brush(hard, before),
            Doing::Eye { dropper, .. } => self.end_dropper(&dropper),
            Doing::Right(_) | Doing::Nothing => {}
        }
    }
    fn set_brush(&mut self, hard: bool, v: f32) {
        if let Some(tool) = self.pen.tool {
            let b = self.prefs.pen.brush(tool);
            *(if hard { &mut b.hard } else { &mut b.size }) = v;
        }
    }
    pub fn open_pen_panel(&mut self, at: Pos2, corner: Align2) {
        let colour = self.prefs.pen.colour;
        let hsv = super::colour::Hsv::of(colour, super::colour::Hsv { h: 0.0, s: 0.0, v: 1.0 });
        self.pen.panel = Some(Panel { at, corner, from: colour, hsv, hex: String::new(), bad: false, new: true });
    }
    pub fn close_pen_panel(&mut self, keep: bool) {
        if let Some(p) = self.pen.panel.take() {
            let new = std::mem::replace(&mut self.prefs.pen.colour, p.from);
            if keep {
                self.prefs.pen.take(new, p.from);
            }
            self.prefs.save();
        }
    }
    pub fn paint_with(&mut self, c: Rgb) {
        let from = self.prefs.pen.colour;
        self.prefs.pen.take(c, from);
        self.prefs.save();
    }

    // ---------- keys ----------

    /// True = it was for the pen.
    pub fn pen_key(&mut self, key: Key, held: Modifiers) -> bool {
        if !self.pen.up() {
            return false;
        }
        if key == Key::Escape {
            if self.pen.panel.is_some() {
                self.close_pen_panel(false);
            } else if self.pen.wipe_menu.take().is_some() {
            } else if self.pen.busy() {
                self.pen_cancel();
            } else {
                self.put_pen_away();
            }
            return true;
        }
        if key == Key::Enter && self.pen.panel.is_some() {
            self.close_pen_panel(true);
            return true;
        }
        if self.pen.busy() {
            return true;
        }
        self.keymap.pressed(held, key, true).is_none_or(|a| !stays(a) && !leaves(a))
    }
    /// Before an action is run. True = the pen did it.
    pub fn pen_runs(&mut self, a: Action) -> bool {
        if !self.pen.up() {
            return false;
        }
        match a {
            Action::Undo | Action::Redo => {
                self.pen_step(a == Action::Redo);
                return true;
            }
            a if !stays(a) => self.put_pen_away(),
            _ => {}
        }
        false
    }

    // ---------- the history ----------

    pub fn change_drawing(&mut self, id: ItemId, change: impl FnOnce(&mut Ink)) {
        if let Some(i) = self.doc.board.get(id) {
            self.doc.drawings.forget_lines(i.ink);
            self.doc.board.change_ink(id, change);
        }
    }
    /// Nothing was done since the history was deleted, so going back has it back.
    pub fn just_wiped(&self) -> bool {
        self.pen.wiped.as_ref().is_some_and(|w| {
            let same = |i: &Item| i.ink == w.ink && self.doc.board.ink(i).is_none_or(|k| !k.has_history());
            w.moment == self.doc.board.moment() && self.pen.act.and_then(|a| self.doc.board.get(a)).is_none_or(same)
        })
    }
    pub fn pen_step(&mut self, on: bool) {
        if !on && self.just_wiped() {
            let act = self.pen.wiped.take().and_then(|w| self.doc.board.items().iter().find(|i| i.ink == w.ink).map(|i| i.id));
            self.doc.board.undo();
            let act = act.or(self.pen.act).or_else(|| self.doc.board.selection.iter().next().copied());
            self.draws_on(act);
            return;
        }
        let Some((id, item)) = self.pen.act.and_then(|a| Some((a, self.doc.board.get(a)?))) else {
            self.say("Nothing drawn here yet");
            return;
        };
        let picture = !item.is_drawing();
        let (first, history, kept) = self.doc.board.ink(item).map_or((true, false, false), |k| (k.head().is_none(), k.has_history(), k.has_base()));
        if !history && !kept {
            self.say("Nothing drawn here yet");
        } else if !on && first {
            self.say(match (kept, picture) {
                (true, _) => "The history before this is deleted",
                (_, true) => "This is the picture without the drawing",
                _ => "This is before the first line",
            });
        } else {
            let mut moved = false;
            self.change_drawing(id, |k| moved = k.go(on));
            if !moved {
                self.say("This is the last step");
            }
        }
    }
    /// The drawing stays or goes, its history goes. The undo of the board has both back.
    pub fn wipe(&mut self, id: ItemId, keep: bool) {
        let Some(item) = self.doc.board.get(id).cloned() else { return };
        self.doc.drawings.forget_lines(item.ink);
        if !keep && item.is_drawing() {
            self.doc.board.edit(|items| items.retain(|i| i.id != id));
            self.doc.board.selection.clear();
            self.pen.act = self.pen.act.filter(|a| *a != id);
        } else {
            let base = self.doc.board.ink(&item).filter(|_| keep).map_or(vec![], |k| k.shown().to_vec());
            self.doc.board.replace_ink(id, Ink::with_base(base));
        }
        let ink = self.doc.board.get(id).map_or(item.ink, |i| i.ink);
        self.pen.wiped = Some(Wiped { moment: self.doc.board.moment(), ink });
        self.say_with_undo(if keep { "History deleted, the drawing is kept" } else { "Drawing and history deleted" });
    }
    /// Everything goes, but it is a step like any other.
    pub fn clear_drawing(&mut self, id: ItemId) {
        self.change_drawing(id, |ink| {
            let round = ink.start_round(now());
            ink.add(None, round);
        });
        self.pen.last_act = Some(id);
        self.say("Drawing cleared. B, then Ctrl+Z, brings it back.");
    }
    /// Nothing is left to undo on the board, but there is in the drawing.
    pub fn undo_hint(&self) -> bool {
        self.pen.last_act.and_then(|a| self.doc.board.ink_of(a)).is_some_and(Ink::has_history)
    }

    // ---------- what is drawn on ----------

    /// Is a drawing on the board touched here, by one of its lines?
    pub fn on_line(&self, item: &Item, at: Pos2, near: f32) -> bool {
        let place = Place::of(item);
        !item.ink_hidden && self.doc.board.ink(item).is_some_and(|k| super::raster::hit(k.shown(), place.to_own(at), near / self.view.now.zoom / place.unit().max(1e-9)))
    }
    /// The same for whoever points at it to pick it.
    pub fn touches_drawing(&self, item: &Item, at: Pos2) -> bool {
        (item.contains(at) && self.doc.board.is_selected(item.id)) || self.on_line(item, at, LINE_REACH)
    }
    /// What a line that starts here lies on. None = a new drawing.
    fn drawn_on(&mut self, at: Pos2, always_board: bool) -> Option<ItemId> {
        let size = self.pen.tool.map(|t| self.prefs.pen.brush(t).size)?;
        let board = &self.doc.board;
        let here: Vec<&Item> =
            board.on(board.at()).iter().rev().filter(|u| self.unit_shown(**u)).filter_map(|u| if let Unit::Item(i) = u { board.get(*i) } else { None }).collect();
        if self.pen.tool == Some(Tool::Eraser)
            && let Some(i) = here.iter().find(|i| i.is_drawing() && self.on_line(i, at, size / 2.0))
        {
            return Some(i.id);
        }
        if !always_board && let Some(i) = here.iter().find(|i| i.media().is_some() && i.contains(at)) {
            return Some(i.id);
        }
        let away = |i: &Item| {
            let v = crate::board::rotate(at - i.centre(), -i.rot).abs() - i.half();
            v.max(egui::Vec2::ZERO).length() * self.view.now.zoom
        };
        here.iter().filter(|i| i.is_drawing()).map(|i| (away(i), i.id)).filter(|n| n.0 < JOINS).min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
    }

    // ---------- the hand ----------

    pub fn pen_mouse(&mut self, area: Rect, layer: LayerId) {
        let (events, held) = self.ctx.input(|i| (i.events.clone(), i.modifiers));
        let at = self.doc.board.at();
        // gone, or on a canvas we have left
        if self.pen.act.is_some_and(|a| self.doc.board.get(a).is_none() || self.doc.board.canvas_of(a) != at) {
            self.draws_on(None);
        }
        self.pen.last = self.pen.last.filter(|l| l.1 == at);
        for e in events {
            match e {
                // a real pen says how hard it is pressed before it says where it is
                Event::Touch { force, phase, .. } if !matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel) => self.pen.force = force,
                Event::PointerGone => self.pen.force = None,
                Event::PointerMoved(p) => {
                    self.canvas.set_pointer(p);
                    self.pen_move(area, p);
                }
                Event::PointerButton { pos, button, pressed: true, modifiers } => {
                    self.canvas.set_pointer(pos);
                    if !self.chrome.modal() && self.free_at(area, layer, pos) {
                        self.pen_down(area, pos, button, modifiers);
                    }
                }
                Event::PointerButton { pos, button, pressed: false, .. } => self.pen_up(area, pos, button),
                _ => {}
            }
            if !matches!(self.canvas.gesture, Gesture::None) || !self.pen.up() {
                return; // the hand pans the view now
            }
        }
        // the button went up where we could not see it
        let waits = matches!(self.pen.doing, Doing::Eye { let_go: true, .. });
        if self.pen.busy() && !waits && !self.ctx.input(|i| i.pointer.any_down()) {
            self.pen_let_go();
        }
        self.doc.drawings.flush();
        self.pen_eye(area);
        let over = self.ctx.input(|i| i.pointer.latest_pos()).filter(|p| self.free_at(area, layer, *p) && !self.chrome.modal());
        if let Some(p) = over {
            let edge = if self.pen.busy() { None } else { self.window_edge(area, p) };
            self.ctx.set_cursor_icon(match (&self.pen.doing, edge) {
                (Doing::Eye { .. }, _) => CursorIcon::None,
                (_, Some(d)) => resize_icon(d),
                _ => CursorIcon::Crosshair,
            });
        }
        self.canvas.pen_at = over.map(|p| (p, held.ctrl || held.command));
        if self.pen.busy() {
            self.ctx.request_repaint();
        }
    }
    fn free_at(&self, area: Rect, layer: LayerId, p: Pos2) -> bool {
        area.contains(p) && self.ctx.layer_id_at(p).is_none_or(|l| l == layer)
    }

    fn pen_down(&mut self, area: Rect, p: Pos2, button: PointerButton, held: Modifiers) {
        // keeps the colour, and is a press like any other
        self.close_pen_panel(true);
        self.pen.wipe_menu = None;
        if self.pen.busy() {
            return;
        }
        let ctrl = held.ctrl || held.command;
        match button {
            PointerButton::Middle => {
                self.canvas.gesture = if ctrl { Gesture::ZoomDrag { at: p, y: p.y - p.x, zoom: self.view.now.zoom } } else { Gesture::Pan };
            }
            PointerButton::Secondary if held.alt != ctrl => {
                let Some(tool) = self.pen.tool else { return };
                let b = *self.prefs.pen.brush(tool);
                self.pen.doing = Doing::Adjust { hard: ctrl, at: p, before: if ctrl { b.hard } else { b.size } };
            }
            PointerButton::Secondary => self.pen.doing = Doing::Right(self.start_window_drag(p)),
            PointerButton::Primary => {
                if let Some(d) = self.window_edge(area, p) {
                    self.ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
                } else if held.alt && self.pen.tool == Some(Tool::Pen) {
                    let mut dropper = self.new_dropper();
                    self.loupe_over(area, &mut dropper, p);
                    self.pen.doing = Doing::Eye { dropper, let_go: false };
                } else {
                    self.start_line(area, p, held.shift, ctrl);
                }
            }
            _ => {}
        }
    }

    fn start_line(&mut self, area: Rect, p: Pos2, straight: bool, always_board: bool) {
        let Some(tool) = self.pen.tool else { return };
        let world = self.view.to_board(area, p);
        let on = self.drawn_on(world, always_board);
        let erase = tool == Tool::Eraser;
        let strokes = on.and_then(|i| self.doc.board.ink_of(i)).map(|k| k.shown().clone()).filter(|s| !s.is_empty());
        if erase && strokes.is_none() {
            if on.is_some() {
                self.draws_on(on);
            }
            self.say("Nothing to erase here");
            return;
        }
        if let Some(i) = on {
            self.doc.board.show_ink(i);
        }
        let item = on.and_then(|i| self.doc.board.get(i));
        let place = item.map_or(Place::BOARD, Place::of);
        let b = *self.prefs.pen.brush(tool);
        let unit = self.view.now.zoom * place.unit().max(1e-9);
        let stroke = Stroke::new(erase, b.size / unit, b.hard / 100.0, b.opacity / 100.0, b.flow / 100.0, self.prefs.pen.colour);
        let seen = place.around(Rect::from_min_max(self.view.to_board(area, area.min), self.view.to_board(area, area.max)));
        let seen = match item {
            Some(i) if erase || !i.is_drawing() => seen.intersect(i.seen_box()),
            _ => seen,
        };
        let plane = Plane::over(seen, self.view.now.zoom * self.ctx.pixels_per_point() * place.most(), MOST);
        self.doc.drawings.start(item.map(|i| (i.id, i.ink)), plane, stroke, strokes.as_ref().filter(|_| erase));

        let force = self.pressed();
        let own = |p: Pos2, f: f32| {
            let q = place.to_own(self.view.to_board(area, p));
            [q.x, q.y, f]
        };
        let (first, last) = (own(p, force), self.pen.last.filter(|_| straight).map(|l| place.to_own(l.0)));
        if let Some(l) = &mut self.doc.drawings.live {
            match last {
                Some(from) => l.straight([from.x, from.y, force], first),
                None => l.to(first),
            }
        }
        self.pen.doing = Doing::Line(Line { on, place, from: straight.then_some(p), at: p, force, end: p });
    }
    /// 1 with a mouse.
    fn pressed(&self) -> f32 {
        self.pen.force.map_or(1.0, |f| f.clamp(LIGHTEST, 1.0))
    }

    fn pen_move(&mut self, area: Rect, p: Pos2) {
        let force = self.pressed();
        let smooth = self.pen.tool.map_or(0.0, |t| self.prefs.pen.brush(t).smooth);
        match &mut self.pen.doing {
            Doing::Line(line) => {
                let Some(live) = &mut self.doc.drawings.live else { return };
                let (view, place) = (&self.view, line.place);
                let own = |p: Pos2, f: f32| {
                    let q = place.to_own(view.to_board(area, p));
                    [q.x, q.y, f]
                };
                line.end = p;
                if let Some(from) = line.from {
                    if (p - from).length() > STRAIGHT {
                        live.straight(own(from, force), own(p, force));
                    }
                    return;
                }
                if (p - line.at).length() < 0.05 {
                    return;
                }
                let ease = 1.0 - smooth / 100.0 * 0.93;
                line.at += (p - line.at) * ease;
                line.force += (force - line.force) * ease.max(0.35);
                live.to(own(line.at, line.force));
            }
            Doing::Adjust { hard, at, before } => {
                let (hard, by, before) = (*hard, p.x - at.x, *before);
                self.set_brush(
                    hard,
                    if hard { (before + by / 3.85).round().clamp(0.0, 100.0) } else { ((before + by) * 2.0).round() / 2.0 }
                        .clamp(if hard { 0.0 } else { *SIZES.start() }, *SIZES.end()),
                );
            }
            Doing::Right(d) => d.follow(&self.ctx, p),
            Doing::Eye { .. } | Doing::Nothing => {}
        }
    }

    fn pen_up(&mut self, area: Rect, p: Pos2, button: PointerButton) {
        let mine = match &self.pen.doing {
            Doing::Line(_) | Doing::Eye { .. } => PointerButton::Primary,
            Doing::Adjust { .. } | Doing::Right(_) => PointerButton::Secondary,
            Doing::Nothing => return,
        };
        if button != mine {
            return;
        }
        match std::mem::take(&mut self.pen.doing) {
            Doing::Line(l) => {
                self.pen.doing = Doing::Line(l);
                // the smoothed line lags behind: it ends where the hand let go
                if let (Doing::Line(l), Some(live)) = (&self.pen.doing, &mut self.doc.drawings.live)
                    && l.from.is_none()
                    && live.stroke.points.len() > 1
                    && (l.end - l.at).length() > 0.05
                {
                    let q = l.place.to_own(self.view.to_board(area, l.end));
                    live.to([q.x, q.y, l.force]);
                }
                let end = if let Doing::Line(l) = &self.pen.doing { l.end } else { p };
                self.pen.last = Some((self.view.to_board(area, end), self.doc.board.at()));
                self.end_line();
            }
            Doing::Adjust { .. } => self.prefs.save(),
            Doing::Eye { dropper, .. } => self.pen.doing = Doing::Eye { dropper, let_go: true },
            Doing::Right(d) => {
                if !d.moved {
                    self.open_pen_panel(p + vec2(8.0, -12.0), Align2::LEFT_TOP);
                }
            }
            Doing::Nothing => {}
        }
    }
    /// The line becomes a step in the history of what it lies on.
    fn end_line(&mut self) {
        let Doing::Line(line) = std::mem::take(&mut self.pen.doing) else { return };
        let Some(live) = &mut self.doc.drawings.live else { return };
        live.end();
        let stroke = Arc::new(live.stroke.clone());
        let id = line.on.filter(|i| self.doc.board.get(*i).is_some()).unwrap_or_else(|| {
            let id = self.doc.board.new_id();
            let new = Item::drawing(id, stroke.shape().bounds);
            let new = Item { group: self.doc.board.at(), fence: self.fence_here(new.centre()).unwrap_or(0), ..new };
            self.doc.board.add(vec![new], vec![]);
            id
        });
        let known = self.doc.board.get(id).and_then(|i| self.pen.rounds.get(&i.ink)).copied();
        let mut round = 0;
        self.doc.board.change_ink(id, |ink| {
            round = known.unwrap_or_else(|| ink.start_round(now()));
            ink.add(Some(stroke), round);
        });
        let ink = self.doc.board.get(id).map_or(0, |i| i.ink);
        self.pen.rounds.insert(ink, round);
        self.doc.drawings.keep_live(id, ink);
        self.draws_on(Some(id));
    }

    fn pen_eye(&mut self, area: Rect) {
        if !matches!(self.pen.doing, Doing::Eye { .. }) {
            return;
        }
        let Doing::Eye { mut dropper, let_go } = std::mem::take(&mut self.pen.doing) else { return };
        if !let_go && let Some(p) = self.canvas.pointer() {
            self.loupe_over(area, &mut dropper, p);
        }
        match dropper.found() {
            Some(c) if let_go => {
                self.end_dropper(&dropper);
                if let Some(c) = c {
                    self.paint_with(c);
                }
            }
            _ => self.pen.doing = Doing::Eye { dropper, let_go },
        }
    }

    // ---------- drawing ----------

    /// The ring, what would be drawn on, and the loupe.
    pub fn draw_pen(&mut self, painter: &egui::Painter, area: Rect, t: &Tokens) {
        let Some(tool) = self.pen.tool else { return };
        let b = *self.prefs.pen.brush(tool);
        let points = self.canvas.pen_at;
        let at = if let Doing::Adjust { at, .. } = &self.pen.doing { Some(*at) } else { points.map(|p| p.0) };
        let Some(p) = at else { return };
        if let Doing::Eye { dropper, .. } = &self.pen.doing {
            self.draw_loupe(painter, area, dropper, p, t);
            return;
        }
        if !self.pen.busy()
            && let Some((_, ctrl)) = points
            && let Some(c) = self.drawn_on(self.view.to_board(area, p), ctrl).and_then(|i| self.outline_of(Unit::Item(i)))
        {
            let c = c.map(|c| self.view.to_screen(area, c)).to_vec();
            painter.add(Shape::closed_line(c.clone(), egui::Stroke::new(3.25, t.halo)));
            painter.add(Shape::closed_line(c, egui::Stroke::new(1.25, t.accent)));
        }
        let r = b.size.max(3.0) / 2.0;
        let ring = |r: f32| {
            painter.circle_stroke(p, r + 0.75, egui::Stroke::new(1.0, Color32::from_black_alpha(150)));
            painter.circle_stroke(p, r - 0.25, egui::Stroke::new(1.0, Color32::WHITE));
        };
        ring(r);
        if let Doing::Adjust { hard, .. } = &self.pen.doing {
            let text = if *hard {
                let inner = r * b.hard / 100.0;
                if inner > 1.0 {
                    let dots: Vec<Pos2> = (0..=48).map(|n| p + egui::Vec2::angled(n as f32 / 48.0 * std::f32::consts::TAU) * inner).collect();
                    painter.extend(Shape::dashed_line(&dots, egui::Stroke::new(1.0, Color32::WHITE), 4.0, 4.0));
                }
                format!("{:.0} %", b.hard)
            } else {
                format!("{:.0} px", b.size)
            };
            let g = painter.layout_no_wrap(text, theme::medium(theme::TEXT_SM), t.text);
            let below = p.y + r + 8.0;
            let y = if below + g.size().y + 8.0 > area.max.y { p.y - r - 16.0 - g.size().y } else { below };
            let label = Rect::from_min_size(pos2(p.x - g.size().x / 2.0 - 8.0, y), g.size() + vec2(16.0, 6.0));
            painter.rect_filled(label, theme::RADIUS, t.menu);
            painter.galley(label.min + vec2(8.0, 3.0), g, t.text);
        }
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colour_that_was_in_use_comes_first_among_the_recent() {
        let mut s = Settings::default();
        let (old, white) = (s.colour, [0xFF; 3]);
        s.take(white, old);
        assert_eq!((s.colour, s.recent[0], s.recent.len()), (white, old, RECENT));
        assert!(!s.recent.contains(&white));
        s.take(white, white);
        assert_eq!(s.recent[0], old);
        for n in 0..20 {
            let from = s.colour;
            s.take([n, 0, 0], from);
        }
        assert_eq!((s.recent.len(), s.recent[0]), (RECENT, [18, 0, 0]));
    }
}
