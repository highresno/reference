//! Folders as they are seen: a pile that spreads out into the canvas inside it as one comes near, and the way in and out.
//! The switch from one canvas to the other happens where both show the same picture.

use crate::app::App;
use crate::board::{Content, Fan, Folder, FolderId, Item, Lens, MediaKind, Unit};
use crate::camera::Camera;
use crate::canvas::{Fitted, Gesture};
use crate::theme::{self, S1, S2, Tokens, icon};
use crate::transform::{Kind, Transform};
use egui::epaint::RectShape;
use egui::{Align2, Area, Color32, CursorIcon, Id, Order, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, pos2, vec2};
use std::collections::HashMap;
use std::sync::Arc;

/// With a tile this large in the window we are in the folder, and out again below the other.
const OPEN: f32 = 0.8;
const SHUT: f32 = 0.78;
/// The pile begins to spread here, and is spread out before we are in it.
const SPREAD: std::ops::RangeInclusive<f32> = 0.42..=0.76;
const GO_IN: f64 = 0.42;
const GO_OUT: f64 = 0.38;
/// How much is seen of the board around the folder we are in.
const AROUND: f32 = 0.22;
const AROUND_TIME: f32 = 0.26;
/// The window's edge takes what is held here out of the folder after a moment.
const EDGE: f32 = 28.0;
const EDGE_TIME: f64 = 0.45;

/// Where we are among the folders, as far as it is about looking.
pub struct Inside {
    /// The folder that was entered or left last.
    pub last: FolderId,
    /// How much is seen of what lies around `last`.
    around: f32,
    /// Into this one as soon as the view is near enough.
    going: Option<(FolderId, Camera)>,
    /// The view when it was last at rest here.
    rested: Option<Camera>,
    /// The view from before we set out for it.
    before: Option<Camera>,
    /// The folders we are in and the way out of them, as of the last frame, with the view from before we went in.
    ways: Vec<(FolderId, Lens, Option<Camera>)>,
    /// Since when something is held at the edge of the window.
    edge: Option<f64>,
    carried: Option<Carried>,
}
impl Default for Inside {
    fn default() -> Self {
        Self { last: 0, around: 1.0, going: None, rested: None, before: None, ways: vec![], edge: None, carried: None }
    }
}
/// Things on their way out of a folder take the size they have on the board.
struct Carried {
    began: f64,
    scale: f32,
    /// With the pointer in the middle.
    things: Vec<Item>,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
/// 0 = a pile, 1 = spread out.
fn spread(share: f32) -> f32 {
    smooth((share - SPREAD.start()) / (SPREAD.end() - SPREAD.start()))
}
/// How much of the window a tile takes, in the direction where it takes most.
fn share(tile: Rect, area: Rect) -> f32 {
    (tile.width() / area.width().max(1.0)).max(tile.height() / area.height().max(1.0))
}
pub fn faded(painter: &Painter, by: f32) -> Painter {
    let mut p = painter.clone();
    p.multiply_opacity(by);
    p
}

/// What is the same for everything that is drawn in a frame.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub area: Rect,
    /// Pixels for one unit.
    pub k: f32,
    pub middle: Pos2,
    pub t: &'a Tokens,
}

impl App {
    // ---------- drawing ----------

    /// The board around the folder we are in.
    pub fn draw_around(&mut self, painter: &Painter, f: Frame<'_>) {
        let at = self.doc.board.at();
        if at == 0 || self.clean || self.solo.is_some() {
            return;
        }
        let around = self.doc.board.folder(at).map_or(0, |f| f.parent);
        let lens = self.doc.board.lens(at).back();
        let painter = faded(painter, self.inside.around);
        if let Some(b) = self.doc.board.contents(around) {
            self.draw_plate(&painter, f, lens.rect(b.expand(crate::draw::BOARD_PAD)));
        }
        for u in self.doc.board.on(around).to_vec() {
            if u != Unit::Folder(at) {
                self.draw_unit(&painter, f, u, lens);
            }
        }
    }
    /// How much is seen of something here: what lay around the folder we just left comes back.
    pub fn dim(&self, unit: Unit) -> f32 {
        if self.doc.board.at() == self.inside.last || unit == Unit::Folder(self.inside.last) || self.doc.board.held(unit) { 1.0 } else { self.inside.around }
    }
    pub fn draw_plate(&self, painter: &Painter, f: Frame<'_>, r: Rect) {
        painter.rect(self.view.rect_to_screen(f.area, r), theme::RADIUS_POPOVER, f.t.board, Stroke::new(1.0, f.t.border), StrokeKind::Inside);
    }

    /// Something from another canvas, seen through `lens`.
    pub fn draw_unit(&mut self, painter: &Painter, f: Frame<'_>, unit: Unit, lens: Lens) {
        match unit {
            Unit::Folder(id) => self.draw_tile(painter, f, id, lens),
            Unit::Item(id) => {
                let Some(item) = self.doc.board.get(id) else { return };
                let item = if lens == Lens::SAME { item.clone() } else { lens.item(item) };
                self.draw_item(painter, f, &item);
            }
        }
    }
    pub fn draw_item(&mut self, painter: &Painter, f: Frame<'_>, item: &Item) {
        if !self.view.rect_to_screen(f.area, item.bounds()).intersects(f.area) {
            return;
        }
        self.canvas.drawn += 1;
        match &item.content {
            Content::Note(_) | Content::Sticky(_) | Content::Text(_) | Content::Pin(_) => self.draw_note(painter, f, item),
            Content::Palette(_) => self.draw_palette(painter, f.area, item, f.t),
            Content::Tasks(list) => self.draw_tasks(painter, f, item, list),
            Content::Calendar(calendar) => self.draw_calendar(painter, f, item, calendar),
            Content::Media(hash) => {
                if let Some(m) = self.doc.store.media(hash) {
                    self.draw_media(painter, f.area, item, &m, f.k, f.middle, f.t);
                }
            }
            Content::Drawing(_) => {}
            Content::Fence(_) => self.draw_fence(painter, f, item),
        }
        self.draw_ink(painter, f, item);
    }

    pub fn draw_tile(&mut self, painter: &Painter, f: Frame<'_>, id: FolderId, lens: Lens) {
        let Some(folder) = self.doc.board.folder(id).cloned() else { return };
        let tile = lens.rect(folder.tile());
        let r = self.view.rect_to_screen(f.area, tile);
        if !r.expand(8.0).intersects(f.area) {
            return;
        }
        let t = spread(share(r, f.area));
        let inner = lens.after(self.doc.board.lens(id));
        if t > 0.0
            && !self.clean
            && let Some(b) = self.doc.board.contents(id)
        {
            self.draw_plate(&faded(painter, t), f, inner.rect(b.expand(crate::draw::BOARD_PAD)));
        }
        let pile = self.doc.board.pile(id).to_vec();
        // units of the board for one of the pile
        let fan = self.doc.board.fan(id);
        let unit = tile.height() / fan.size.y;
        // everything else comes out from behind the pile
        if t > 0.0 {
            for u in self.doc.board.on(id).to_vec() {
                match u {
                    Unit::Item(i) if t < 1.0 && pile.contains(&i) => {}
                    Unit::Item(i) if t < 1.0 => {
                        let Some(item) = self.doc.board.get(i) else { continue };
                        let there = inner.item(item);
                        let from = in_pile(item, tile.center(), unit, &fan, 0);
                        self.draw_item(&faded(painter, t), f, &between(&from, &there, t));
                    }
                    u => self.draw_unit(&faded(painter, t), f, u, inner),
                }
            }
        }
        if t < 1.0 {
            for (n, i) in pile.iter().enumerate().rev() {
                let Some(item) = self.doc.board.get(*i) else { continue };
                let from = in_pile(item, tile.center(), unit, &fan, n);
                // one that lies in a folder in this one stays where it is and gives way
                let own = item.group == id;
                let (now, seen) = if own { (between(&from, &inner.item(item), t), 1.0) } else { (from, 1.0 - t) };
                let under = faded(painter, (1.0 - t) * seen);
                self.draw_shade(&under, f, &now, unit);
                if !self.is_photo(item) {
                    self.draw_ground(&under, f, &now);
                }
                self.draw_item(&faded(painter, seen), f, &now);
            }
        }
    }

    fn is_photo(&self, item: &Item) -> bool {
        self.doc.media(item).is_some_and(|m| matches!(m.kind, MediaKind::Image | MediaKind::Video | MediaKind::Animation))
    }
    /// The soft shadow that keeps the photos of a pile apart.
    fn draw_shade(&self, painter: &Painter, f: Frame<'_>, item: &Item, unit: f32) {
        let px = unit * self.view.now.zoom;
        let middle = self.view.to_screen(f.area, item.centre());
        for (down, blur, dark) in [(0.6, 2.5, 90), (3.0, 14.0, 90)] {
            let r = Rect::from_center_size(middle + vec2(0.0, down * px), item.half() * 2.0 * self.view.now.zoom);
            let mut shade = RectShape::filled(r, 0.0, Color32::from_black_alpha(dark)).with_blur_width(blur * px);
            shade.angle = item.rot.to_radians();
            painter.add(shade);
        }
    }
    /// What can be seen through lies on something.
    fn draw_ground(&self, painter: &Painter, f: Frame<'_>, item: &Item) {
        let quad = item.corners().map(|c| self.view.to_screen(f.area, c));
        painter.add(Shape::convex_polygon(quad.to_vec(), f.t.raised, Stroke::NONE));
    }

    // ---------- what is under the pointer ----------

    pub fn under(&self, area: Rect, p: Pos2) -> Option<Unit> {
        if let Some((pin, _)) = self.pin_at(area, p) {
            return Some(Unit::Item(pin));
        }
        if let Some(list) = self.writes_at(area, p) {
            return Some(Unit::Item(list));
        }
        if let Some(fence) = self.fence_name_at(p) {
            return Some(Unit::Item(fence));
        }
        self.under_point(self.view.to_board(area, p))
    }
    pub fn under_point(&self, world: Pos2) -> Option<Unit> {
        self.topmost(world, |_| true)
    }
    /// What lies below the things that are dragged.
    pub fn under_held(&self, world: Pos2) -> Option<Unit> {
        self.topmost(world, |u| !self.doc.board.held(u))
    }
    fn topmost(&self, world: Pos2, counts: impl Fn(Unit) -> bool) -> Option<Unit> {
        let board = &self.doc.board;
        board.on(board.at()).iter().rev().copied().find(|u| {
            counts(*u)
                && self.unit_shown(*u)
                && if let Unit::Item(i) = u {
                    board.get(*i).is_some_and(|i| match i.content {
                        Content::Pin(_) => false,
                        Content::Drawing(_) => self.touches_drawing(i, world),
                        // its line is thin
                        Content::Fence(_) => !self.clean && i.bounds().expand(crate::fence::REACH / self.view.now.zoom).contains(world),
                        _ => i.contains(world),
                    })
                } else {
                    board.place_of(*u).is_some_and(|r| r.contains(world))
                }
        })
    }
    /// In solo only some things are.
    pub fn unit_shown(&self, unit: Unit) -> bool {
        self.solo.is_none()
            || match unit {
                Unit::Item(i) => self.shown(i),
                Unit::Folder(f) => self.doc.board.members(f).iter().all(|i| self.shown(*i)),
            }
    }
    pub fn is_picked(&self, unit: Unit) -> bool {
        match unit {
            Unit::Item(i) => self.doc.board.is_selected(i),
            Unit::Folder(f) => self.doc.board.members(f).iter().all(|i| self.doc.board.is_selected(*i)),
        }
    }
    pub fn pick(&mut self, unit: Option<Unit>, toggle: bool) {
        match unit {
            Some(Unit::Folder(f)) => self.doc.board.pick_folder(f, toggle),
            Some(Unit::Item(i)) => self.doc.board.select(Some(i), toggle),
            None => self.doc.board.select(None, toggle),
        }
    }
    pub fn ask_folder_name(&mut self, id: FolderId) {
        self.doc.board.pick_folder(id, false);
        self.chrome.ask_name(self.doc.board.folder(id).map(|f| f.name.clone()).unwrap_or_default());
    }
    /// Outlines of what is selected or pointed at, straight around folders.
    pub fn outline_of(&self, unit: Unit) -> Option<[Pos2; 4]> {
        match unit {
            // the dot of a pin says it all
            Unit::Item(i) if self.doc.board.get(i).is_some_and(Item::is_pin) => None,
            // a list or a note is written in upright
            Unit::Item(i) if self.writes_in(i) => self.doc.board.get(i).map(|i| Item { rot: 0.0, ..i.clone() }.corners()),
            Unit::Item(i) => self.doc.board.get(i).map(|i| i.corners()),
            Unit::Folder(_) => self.doc.board.place_of(unit).map(|b| [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom()]),
        }
    }

    // ---------- in and out ----------

    /// Once a frame, when the view has moved: are we in another folder now?
    pub fn watch_inside(&mut self, area: Rect) {
        let time = self.time();
        // the folder we were in is gone, with undo or because nothing is left in it
        let trail = self.doc.board.trail().to_vec();
        let mut fell = false;
        while let Some((id, lens, _)) = self.inside.ways.last().copied() {
            if trail.get(self.inside.ways.len() - 1) == Some(&id) {
                break;
            }
            self.inside.ways.pop();
            self.view.through(lens);
            self.crossed(id);
            fell = true;
        }
        if fell && let Some(to) = self.camera_for(area, Fitted::Everything) {
            self.view.go(to, time);
        }

        let free = matches!(self.canvas.gesture, Gesture::None | Gesture::Pan | Gesture::ZoomDrag { .. } | Gesture::Carry { .. } | Gesture::Place(_))
            && self.canvas.note.is_none()
            && self.written_in().is_none();
        // panned or zoomed on the way: that wins
        if self.inside.going.is_some_and(|(_, to)| to != self.view.target()) {
            self.inside.going = None;
        }
        if let Some((id, _)) = self.inside.going {
            match self.doc.board.folder(id).map(Folder::tile) {
                Some(tile) if share(self.view.rect_to_screen(area, tile), area) >= OPEN || !self.view.moving() => {
                    self.inside.going = None;
                    self.enter(id);
                    self.canvas.fitted = Some(Fitted::Everything);
                    self.canvas.fitted_in = Some((area, self.panel_takes(area)));
                }
                Some(_) => {}
                None => self.inside.going = None,
            }
        } else if free && let Some(pull) = self.view.pulled {
            if pull.closer {
                if let Some(Unit::Folder(id)) = self.under(area, pull.at)
                    && let Some(tile) = self.doc.board.folder(id).map(Folder::tile)
                    && share(self.view.rect_to_screen(area, tile), area) >= OPEN
                {
                    self.inside.before = None;
                    self.enter(id);
                }
            } else if self.may_leave()
                && let Some(tile) = self.doc.board.folder(self.doc.board.at()).map(Folder::tile)
                && share(self.view.rect_to_screen(area, self.doc.board.lens(self.doc.board.at()).back().rect(tile)), area) < SHUT
            {
                self.leave();
            }
        }

        // however we came this near, also with a board that was left in a folder, we do not stop at its door
        while self.inside.going.is_none() && matches!(self.canvas.gesture, Gesture::None) && !self.view.moving() && self.inside.rested.replace(self.view.now) != Some(self.view.now)
        {
            if let Some(Unit::Folder(id)) = self.under(area, area.center())
                && let Some(tile) = self.doc.board.folder(id).map(Folder::tile)
                && share(self.view.rect_to_screen(area, tile), area) >= OPEN
            {
                self.inside.before = None;
                self.enter(id);
            }
        }

        // the lenses change with what is done inside
        let trail = self.doc.board.trail().to_vec();
        for (n, id) in trail.iter().enumerate() {
            let lens = self.doc.board.lens(*id);
            match self.inside.ways.get_mut(n) {
                Some(w) => (w.0, w.1) = (*id, lens),
                None => self.inside.ways.push((*id, lens, None)),
            }
        }
        let goal = if self.doc.board.at() == self.inside.last && self.inside.last != 0 { AROUND } else { 1.0 };
        let step = self.ctx.input(|i| i.stable_dt).min(0.05) / AROUND_TIME * (1.0 - AROUND);
        if self.inside.around != goal {
            self.inside.around += (goal - self.inside.around).clamp(-step, step);
            self.ctx.request_repaint();
        }
        self.carry_on(time);
    }
    /// The closest zoom at which the folders in `b` are still piles: nothing is ever focused half spread out.
    pub fn as_piles(&self, canvas: FolderId, area: Rect, b: Rect) -> f32 {
        let tiles = self.doc.board.on(canvas).iter().filter(|u| matches!(u, Unit::Folder(_))).filter_map(|u| self.doc.board.place_of(*u));
        tiles.filter(|r| b.contains_rect(r.shrink(1.0))).map(|r| SPREAD.start() / share(r, area)).fold(f32::INFINITY, f32::min)
    }
    /// Solo keeps us from going out past where it began.
    fn may_leave(&self) -> bool {
        self.doc.board.at() != 0 && self.solo.as_ref().is_none_or(|s| s.at != self.doc.board.at())
    }
    fn crossed(&mut self, folder: FolderId) {
        self.inside.last = folder;
        self.inside.around = if self.doc.board.at() == folder { 1.0 } else { AROUND };
        self.canvas.edge = None;
        self.canvas.fitted = None;
        self.canvas.before_focus = None;
        self.canvas.hover = None;
        self.view.by_hand = false;
        self.ctx.request_repaint();
    }
    fn enter(&mut self, id: FolderId) {
        let lens = self.doc.board.lens(id);
        let from = self.inside.before.take();
        self.view.through(lens.back());
        self.doc.board.enter(id);
        self.inside.ways.push((id, lens, from));
        self.crossed(id);
    }
    fn leave(&mut self) -> Option<Camera> {
        let id = self.doc.board.at();
        self.view.through(self.doc.board.lens(id));
        self.doc.board.leave();
        let from = self.inside.ways.pop().and_then(|w| w.2);
        self.crossed(id);
        from
    }
    /// Fly into a folder on this canvas.
    pub fn go_in(&mut self, area: Rect, id: FolderId) {
        let Some(contents) = self.doc.board.contents(id) else { return };
        self.inside.before = Some(self.view.target());
        let to = self.fit_on(id, area, contents).through(self.doc.board.lens(id));
        let now = self.time();
        self.view.go_in(to, now, GO_IN);
        self.inside.going = Some((id, to));
    }
    /// Fly out, to the canvas in `to`, or the board itself with 0.
    pub fn go_out(&mut self, area: Rect, to: FolderId) {
        self.settle_gesture(true);
        let mut from = None;
        while self.doc.board.at() != to && self.doc.board.at() != 0 {
            if self.solo.as_ref().is_some_and(|s| s.at == self.doc.board.at()) {
                self.solo = None;
            }
            from = self.leave();
        }
        let everything = self.camera_for(area, Fitted::Everything);
        if from.is_none() {
            self.canvas.fitted = Some(Fitted::Everything);
            self.canvas.fitted_in = Some((area, self.panel_takes(area)));
        }
        if let Some(to) = from.or(everything) {
            let now = self.time();
            self.view.go_in(to, now, GO_OUT);
        }
    }
    /// To the canvas something lies on, wherever we are.
    pub fn go_to(&mut self, area: Rect, id: crate::board::ItemId) {
        let canvas = self.doc.board.canvas_of(id);
        if !self.shown(id) {
            self.end_solo();
        }
        if canvas == self.doc.board.at() {
            return;
        }
        self.settle_gesture(true);
        self.doc.board.enter(canvas);
        self.inside.ways.clear();
        self.crossed(canvas);
        self.inside.around = AROUND;
        if let Some(to) = self.camera_for(area, Fitted::Everything) {
            self.view.set(to);
        }
    }

    // ---------- moving things out ----------

    /// What is held at the edge of the window for a moment comes along out of the folder.
    pub fn watch_edge(&mut self, area: Rect, p: Pos2, moving: bool) {
        let time = self.time();
        let near = moving && self.may_leave() && self.inside.carried.is_none() && !area.shrink(EDGE).contains(p) && area.contains(p);
        if !near {
            self.inside.edge = None;
            return;
        }
        let since = *self.inside.edge.get_or_insert(time);
        self.ctx.request_repaint();
        if time - since < EDGE_TIME {
            return;
        }
        self.inside.edge = None;
        let (from, lens) = (self.doc.board.at(), self.doc.board.lens(self.doc.board.at()));
        let around = self.doc.board.folder(from).map_or(0, |f| f.parent);
        let world = self.view.to_board(area, p);
        let units = self.doc.board.selected_units();
        let ids = self.doc.board.ids_of(&units);
        let things: Vec<Item> = units
            .iter()
            .filter_map(|u| self.doc.board.stand_in(*u))
            .map(|mut i| {
                i.set_centre(i.centre() - world.to_vec2());
                i
            })
            .collect();
        self.doc.board.let_go();
        let back = self.leave();
        self.inside.carried = Some(Carried { began: time, scale: lens.scale, things });
        let places = self.carried_at(lens.scale, lens.point(world));
        self.doc.board.carry(&units, around, &places);
        self.doc.board.selection = ids;
        self.follow_carried(places, lens.point(world));
        if let Some(to) = back.or(self.camera_for(area, Fitted::Everything)) {
            self.view.go_in(to, time, GO_OUT);
        }
    }
    fn carried_at(&self, scale: f32, p: Pos2) -> HashMap<u64, Item> {
        let lens = Lens { scale, offset: p.to_vec2() };
        self.inside.carried.iter().flat_map(|c| &c.things).map(|i| (i.id, lens.item(i))).collect()
    }
    fn follow_carried(&mut self, places: HashMap<u64, Item>, p: Pos2) {
        if let Some(t) = Transform::new(Kind::Move, false, places.into_values().map(Arc::new).collect(), None, p, None) {
            self.canvas.gesture = Gesture::Transform(t);
        }
    }
    fn carry_on(&mut self, time: f64) {
        let Some(c) = &self.inside.carried else { return };
        let Gesture::Transform(t) = &self.canvas.gesture else {
            self.inside.carried = None;
            return;
        };
        let p = t.taken_at();
        let e = ((time - c.began) / GO_OUT).clamp(0.0, 1.0) as f32;
        let scale = c.scale.powf((1.0 - e).powi(3));
        let places = self.carried_at(scale, p);
        self.follow_carried(places, p);
        if e >= 1.0 {
            self.inside.carried = None;
        }
        self.ctx.request_repaint();
    }
    /// Let go before it had its own size: it gets it at once.
    pub fn settle_carried(&mut self, area: Rect) {
        if self.inside.carried.is_some()
            && let Gesture::Transform(t) = &self.canvas.gesture
        {
            let p = self.canvas.pointer().map_or(t.taken_at(), |p| self.view.to_board(area, p));
            let places = self.carried_at(1.0, p);
            self.doc.board.put(&places);
        }
        self.inside.carried = None;
    }
    pub fn draw_edge(&self, painter: &Painter, area: Rect, t: &Tokens) {
        if let Some(since) = self.inside.edge {
            let e = ((self.time() - since) / EDGE_TIME).clamp(0.0, 1.0) as f32;
            painter.rect_stroke(area, 0.0, Stroke::new(1.0 + 4.0 * e, t.accent.gamma_multiply(0.35 + 0.65 * e)), StrokeKind::Inside);
        }
    }
    /// The command: out to the canvas around, beside the folder.
    pub fn move_out(&mut self) {
        let at = self.doc.board.at();
        let around = self.doc.board.folder(at).map_or(0, |f| f.parent);
        let units = self.doc.board.selected_units();
        if at == 0 {
            self.say("This does not lie in a folder");
        } else if self.doc.board.send(&units, around, None).is_some() {
            let n = units.len();
            let to = self.canvas_name(around);
            self.say(if n == 1 { format!("Moved out to {to}") } else { format!("Moved {n} out to {to}") });
        }
    }

    // ---------- the path ----------

    pub fn canvas_name(&self, id: FolderId) -> String {
        self.doc.board.folder(id).map_or_else(|| "Board".into(), |f| f.name.clone())
    }
    /// The way back, at the top while we are in a folder. Things can be dropped on it.
    pub fn path_ui(&mut self, area: Rect, t: &'static Tokens) {
        self.canvas.path.clear();
        let trail = self.doc.board.trail().to_vec();
        if trail.is_empty() || self.clean {
            return;
        }
        let mut out = None;
        let aimed = self.canvas.drop_to;
        let places: Vec<(FolderId, String)> = std::iter::once(0).chain(trail).map(|f| (f, self.canvas_name(f))).collect();
        // deep down the outermost ones are left out
        let room = ((area.width() - 200.0) / 90.0).clamp(1.0, 4.0) as usize;
        let skip = places.len().saturating_sub(room + 1);
        let mut path = vec![];
        Area::new(Id::unique("path")).order(Order::Foreground).fixed_pos(area.min + vec2(S1, S1)).constrain(false).show(&self.ctx.clone(), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (n, (id, name)) in places.iter().enumerate().skip(skip) {
                    let here = n + 1 == places.len();
                    let first = n == skip;
                    let most = ((area.width() - 160.0) / (places.len() - skip) as f32).clamp(24.0, 180.0);
                    let g = crate::chrome::elide(
                        ui.painter(),
                        name,
                        if here { theme::medium(theme::TEXT_MD) } else { theme::sans(theme::TEXT_MD) },
                        if here { t.text } else { t.muted },
                        most,
                    );
                    let lead = if first { theme::ICON + S1 } else { 0.0 };
                    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + lead + 2.0 * S2, theme::CONTROL), if here { Sense::hover() } else { Sense::click() });
                    let aim = aimed == Some(*id);
                    ui.painter().rect(rect, theme::RADIUS, if aim { t.accent } else { t.menu }, Stroke::new(1.0, t.border), StrokeKind::Inside);
                    if r.hovered() && !here && !aim {
                        ui.painter().rect_filled(rect, theme::RADIUS, t.hover);
                    }
                    let ink = if aim {
                        t.on_accent
                    } else if here {
                        t.text
                    } else {
                        t.muted
                    };
                    if first {
                        ui.painter().text(pos2(rect.min.x + S2 + theme::ICON / 2.0, rect.center().y), Align2::CENTER_CENTER, icon::BACK, theme::icon_font(theme::ICON), ink);
                    }
                    ui.painter().galley_with_override_text_color(pos2(rect.min.x + S2 + lead, rect.center().y - g.size().y / 2.0), g, ink);
                    if !here {
                        path.push((*id, rect));
                        let r = r
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(RichText::new(format!("Back to {name}{}", if n + 2 == places.len() { "  Esc" } else { "" })).font(theme::sans(theme::TEXT_SM)));
                        if r.clicked() {
                            out = Some(*id);
                        }
                    }
                }
            });
        });
        self.canvas.path = path;
        if let Some(to) = out {
            self.go_out(area, to);
        }
    }
    /// The canvas on the path that is under the pointer.
    pub fn path_at(&self, p: Pos2) -> Option<FolderId> {
        self.canvas.path.iter().find(|(_, r)| r.contains(p)).map(|(f, _)| *f)
    }
}

/// An item as number `n` of a pile around `middle`.
fn in_pile(item: &Item, middle: Pos2, unit: f32, fan: &Fan, n: usize) -> Item {
    let (at, turned) = fan.photos.get(n).copied().unwrap_or_default();
    let k = fan.scale(item) * unit;
    let mut out = item.clone();
    out.sx *= k;
    out.sy *= k;
    out.rot = turned;
    out.set_centre(middle + at * unit);
    out
}
/// On the way from one place to another.
fn between(a: &Item, b: &Item, t: f32) -> Item {
    let mut out = b.clone();
    out.set_centre(a.centre() + (b.centre() - a.centre()) * t);
    let k = (a.sx / b.sx).abs().max(1e-6).powf(1.0 - t);
    out.sx *= k;
    out.sy *= k;
    let turn = (b.rot - a.rot + 180.0).rem_euclid(360.0) - 180.0;
    out.rot = a.rot + turn * t;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_spread_out_before_we_are_in_it() {
        assert_eq!((spread(0.3), spread(SHUT), spread(OPEN)), (0.0, 1.0, 1.0));
        let middle = pos2(100.0, 50.0);
        let mut i = crate::board::test_item(1, 0.0, 0.0);
        i.rot = 350.0;
        i.sx = -1.0;
        let mut p = i.clone();
        (p.sx, p.sy, p.rot) = (-3.0, 3.0, 6.0);
        p.set_centre(middle);
        let there = between(&p, &i, 1.0);
        assert!(there.centre() == i.centre() && (there.half() - i.half()).length() < 0.01);
        assert!((between(&p, &i, 0.0).half() - p.half()).length() < 0.01);
        assert!((between(&p, &i, 0.5).rot + 2.0).abs() < 0.01, "the short way round");
    }
}
