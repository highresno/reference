//! Frames on the board: how they look, their names, and what a drag does to them. What they are is in `board::fences`.

use crate::app::App;
use crate::board::{FolderId, Item, ItemId, Unit, union};
use crate::canvas::Gesture;
use crate::folderview::Frame;
use crate::theme::{self, S1, S2, Tokens};
use egui::{Align2, Area, Color32, CursorIcon, FontId, Id, Key, Order, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};

pub const NAMELESS: &str = "Frame";
const EMPTY: &str = "Drop photos here";
/// A new one on the screen, whatever the zoom.
pub const NEW: Vec2 = vec2(320.0, 210.0);
/// Where on the board that is, with its corner at `at`.
pub fn new_at(at: Pos2, zoom: f32) -> Rect {
    Rect::from_min_size(at, NEW / zoom.max(1e-4))
}
const LINE: f32 = 1.5;
const TARGET: f32 = 3.0;
/// The name keeps its size on the screen.
const NAME_HIGH: f32 = 20.0;
const NAME_IN: f32 = 6.0;
const LEAST_WIDE: f32 = 44.0;
/// How far outside its line a frame can be taken, on the screen.
pub const REACH: f32 = 6.0;
/// Something that is dragged stays in its frame until the pointer is this far outside where the frame was.
const STAYS: f32 = 20.0;

/// What the canvas knows about frames.
#[derive(Default)]
pub struct Fences {
    /// The boxes as drawn, on their way to where they belong.
    edges: Vec<(ItemId, Rect)>,
    /// Where the names are on the screen.
    names: Vec<(ItemId, Rect)>,
    writing: Option<Writing>,
    drag: Option<Drag>,
    /// Letting go now puts what is moved in this one.
    into: Option<ItemId>,
}
impl Fences {
    pub fn writes(&self) -> bool {
        self.writing.is_some()
    }
}

struct Writing {
    id: ItemId,
    text: String,
    first: bool,
}

/// The frames as they were when a drag began.
struct Drag {
    canvas: FolderId,
    homes: Vec<(Unit, ItemId)>,
    /// Each frame, its box without what is dragged, and all of it if something that is dragged came from it.
    boxes: Vec<(ItemId, Option<Rect>, Option<Rect>)>,
}
impl Drag {
    /// The frame that what is dragged belongs in with the pointer at `p`. The one it came from holds on to it.
    fn target(&self, p: Pos2, zoom: f32) -> Option<ItemId> {
        let held = self.boxes.iter().find(|b| b.2.is_some_and(|r| r.expand(STAYS / zoom).contains(p)));
        let under = || {
            let near = self.boxes.iter().filter_map(|b| Some((b, b.1?.expand(REACH / zoom)))).filter(|b| b.1.contains(p));
            near.min_by(|a, b| a.1.area().total_cmp(&b.1.area())).map(|b| b.0)
        };
        held.or_else(under).map(|b| b.0)
    }
}

impl App {
    // ---------- drawing ----------

    /// The frame as it is seen now: it glides to its new size, so one sees it grow and shrink.
    pub fn glided(&mut self, item: &Item) -> Item {
        let to = item.bounds();
        // what is in the hand is where the hand is
        let stuck = self.doc.board.held(Unit::Item(item.id)) || matches!(&self.canvas.gesture, Gesture::Transform(t) if t.start.contains_key(&item.id));
        let e = 1.0 - (-self.ctx.input(|i| i.stable_dt).min(0.05) / 0.045).exp();
        let zoom = self.view.now.zoom;
        let edges = &mut self.canvas.fences.edges;
        let now = edges.iter().find(|x| x.0 == item.id).map_or(to, |x| x.1);
        let mix = |a: Pos2, b: Pos2| a + (b - a) * e;
        let mut next = Rect::from_min_max(mix(now.min, to.min), mix(now.max, to.max));
        if stuck || ((next.min - to.min).length() + (next.max - to.max).length()) * zoom < 0.5 {
            next = to;
        } else {
            self.ctx.request_repaint();
        }
        edges.retain(|x| x.0 != item.id);
        edges.push((item.id, next));
        let mut out = item.clone();
        out.set_centre(next.center());
        (out.w, out.h) = (next.width() / item.sx.abs().max(1e-6), next.height() / item.sy.abs().max(1e-6));
        out
    }
    pub fn draw_fence(&self, painter: &Painter, f: Frame<'_>, item: &Item) {
        let Some(fence) = item.fence().filter(|_| !self.clean) else { return };
        let r = self.view.rect_to_screen(f.area, item.bounds());
        let radius = (10.0 * self.view.now.zoom * item.sx.abs() + 2.0).min(8.0).min(r.width().min(r.height()) / 2.0);
        let target = self.canvas.fences.into == Some(item.id);
        let line = if target { Stroke::new(TARGET, f.t.accent) } else { Stroke::new(LINE, f.t.border_control) };
        let empty = self.doc.board.inside(item.id).is_empty();
        if !empty {
            painter.rect_stroke(r, radius, line, StrokeKind::Middle);
        }
        // one that was just emptied is as good as gone
        if !empty || !fence.waits {
            return;
        }
        painter.extend(Shape::dashed_line(&round(r, radius), line, 6.0, 4.0));
        if r.width() > 130.0 && r.height() > 60.0 {
            painter.text(r.center(), Align2::CENTER_CENTER, EMPTY, theme::sans(theme::TEXT_MD), f.t.muted);
        }
    }
    /// The names, in the line at the top left. One hides where it would cover something that is not in its frame.
    pub fn draw_fence_names(&mut self, painter: &Painter, area: Rect, t: &Tokens) {
        self.canvas.fences.names.clear();
        let here: Vec<ItemId> = self.doc.board.fences_here().map(|i| i.id).collect();
        self.canvas.fences.edges.retain(|x| here.contains(&x.0));
        // a name that is written is seen in clean view too
        let here: Vec<ItemId> = here.into_iter().filter(|id| !self.clean || self.canvas.fences.writing.as_ref().is_some_and(|w| w.id == *id)).collect();
        if here.is_empty() {
            return;
        }
        let board = &self.doc.board;
        let others: Vec<(ItemId, Rect)> = board
            .on(board.at())
            .iter()
            .filter(|u| self.unit_shown(**u) && !board.get(u.id()).is_some_and(Item::is_fence))
            .filter_map(|u| Some((board.fence_of(*u), self.view.rect_to_screen(area, board.place_of(*u)?))))
            .collect();
        let mut names = vec![];
        for id in here {
            let Some(item) = board.get(id).filter(|_| self.unit_shown(Unit::Item(id))) else { continue };
            let written = self.canvas.fences.writing.as_ref().is_some_and(|w| w.id == id);
            let r = self.view.rect_to_screen(area, self.canvas.fences.edges.iter().find(|x| x.0 == id).map_or(item.bounds(), |x| x.1));
            if !written && (r.width() < LEAST_WIDE || !r.expand(NAME_HIGH).intersects(area)) {
                continue;
            }
            let colour = if item.name.is_empty() { t.muted } else { t.text };
            let g = crate::chrome::elide(painter, item.title(), name_font(), colour, (r.width() - 2.0 * (S2 + NAME_IN)).max(LEAST_WIDE - 2.0 * NAME_IN));
            // it lies in the line, and above it when there is too little air under that
            let air = item.fence().map_or(0.0, |f| f.pad) * item.sy.abs() * self.view.now.zoom;
            let y = if board.inside(id).is_empty() { r.min.y - NAME_HIGH / 2.0 } else { (r.min.y - NAME_HIGH / 2.0).min(r.min.y + air - NAME_HIGH - 1.0) };
            let name = Rect::from_min_size(pos2(r.min.x + S2, y), vec2(g.size().x + 2.0 * NAME_IN, NAME_HIGH));
            let lit = written || self.canvas.hover == Some(Unit::Item(id)) || board.is_selected(id) || self.canvas.fences.into == Some(id);
            if !lit && others.iter().any(|(fence, o)| *fence != id && o.intersects(name.shrink(1.0))) {
                continue;
            }
            names.push((id, name));
            if !written {
                painter.rect_filled(name, theme::RADIUS, t.board);
                painter.galley(pos2(name.min.x + NAME_IN, name.center().y - g.size().y / 2.0), g, colour);
            }
        }
        self.canvas.fences.names = names;
    }

    // ---------- the name ----------

    pub fn fence_name_at(&self, p: Pos2) -> Option<ItemId> {
        self.canvas.fences.names.iter().rev().find(|n| n.1.contains(p)).map(|n| n.0)
    }
    /// The name of the frame that is selected: a click on it writes.
    pub fn writes_fence_at(&self, p: Pos2) -> Option<ItemId> {
        self.fence_name_at(p).filter(|id| self.doc.board.selected_fence() == Some(*id))
    }
    /// Each frame: where a click would write, the pointer says so.
    pub fn watch_fences(&self, over: bool) {
        if over && matches!(self.canvas.gesture, Gesture::None) && self.ctx.pointer_latest_pos().is_some_and(|p| self.writes_fence_at(p).is_some()) {
            self.ctx.set_cursor_icon(CursorIcon::Text);
        }
    }
    pub fn write_fence(&mut self, id: ItemId) {
        self.finish_fence();
        let Some(text) = self.doc.board.get(id).map(|i| i.name.clone()) else { return };
        self.canvas.fences.writing = Some(Writing { id, text, first: true });
        self.ctx.request_repaint();
    }
    pub fn finish_fence(&mut self) {
        let Some(w) = self.canvas.fences.writing.take() else { return };
        let name = w.text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.doc.board.edit_items(&[w.id].into(), |i| i.name.clone_from(&name));
        self.ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
    }
    pub fn fence_editor(&mut self, area: Rect) {
        let Some(mut w) = self.canvas.fences.writing.take() else { return };
        let Some(name) = self.canvas.fences.names.iter().find(|n| n.0 == w.id).map(|n| n.1) else {
            // before it is drawn for the first time, or it is gone
            if self.doc.board.get(w.id).is_some() {
                self.canvas.fences.writing = Some(w);
                self.ctx.request_repaint();
            }
            return;
        };
        let t = self.tokens();
        let wide = self.ctx.fonts_mut(|f| f.layout_no_wrap(w.text.clone(), name_font(), Color32::WHITE).size().x).clamp(90.0, 280.0) + S2;
        let free = Rect::from_min_max(area.min, (area.max - vec2(wide + 2.0 * NAME_IN, NAME_HIGH + S1)).max(area.min));
        let mut done = false;
        Area::new(Id::unique("fence name")).order(Order::Middle).fixed_pos(free.clamp(name.min)).constrain(false).show(&self.ctx, |ui| {
            egui::Frame::new().fill(t.board).stroke(Stroke::new(LINE, t.accent)).corner_radius(theme::RADIUS).inner_margin(vec2(NAME_IN, 1.0)).show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 0.0; // as low as the name
                let edit = egui::TextEdit::singleline(&mut w.text).font(name_font()).margin(egui::Margin::ZERO).frame(egui::Frame::NONE).desired_width(wide).hint_text(NAMELESS);
                let mut out = edit.show(ui);
                if w.first {
                    out.response.request_focus();
                    let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(w.text.chars().count()));
                    out.state.cursor.set_char_range(Some(all));
                    out.state.store(ui.ctx(), out.response.id);
                }
                done = out.response.lost_focus() && !w.first;
            });
        });
        w.first = false;
        if self.ctx.input(|i| i.key_pressed(Key::Escape)) {
            return; // the name stays as it was
        }
        self.canvas.fences.writing = Some(w);
        if done {
            self.finish_fence();
        }
    }

    // ---------- in and out ----------

    /// The frame at `p` that something new comes into.
    pub fn fence_here(&self, p: Pos2) -> Option<ItemId> {
        self.doc.board.fence_at(p).filter(|f| !self.clean && self.unit_shown(Unit::Item(*f)))
    }
    /// The frames as they are before something is moved. Later calls in the same drag change nothing.
    pub fn begin_aim(&mut self) {
        let board = &self.doc.board;
        if self.canvas.fences.drag.as_ref().is_some_and(|d| d.canvas == board.at()) {
            return;
        }
        // frames do not lie in each other, and what is in a frame that is moved stays in that.
        // A pin in a picture is where the picture is
        let frames = board.selected_fences();
        // in solo and in clean view a frame that is not seen keeps what it has
        let seen = |f: ItemId| !self.clean && self.unit_shown(Unit::Item(f));
        let free = |u: &Unit| {
            !frames.contains(&u.id())
                && !frames.contains(&board.fence_of(*u))
                && (board.fence_of(*u) == 0 || seen(board.fence_of(*u)))
                && board.get(u.id()).is_none_or(|i| i.stands_in().is_none())
        };
        let units: Vec<Unit> = board.selected_units().into_iter().filter(free).collect();
        let boxes = board.fences_here().filter(|i| !frames.contains(&i.id) && seen(i.id)).map(|i| {
            let (own, rest): (Vec<Unit>, Vec<Unit>) = board.inside(i.id).iter().partition(|u| units.contains(u));
            // the air around it, that it keeps without them
            let air = i.fence().map_or(0.0, |f| f.pad) * i.sx.abs();
            let free = if own.is_empty() { Some(i.bounds()) } else { union(rest.iter().filter_map(|u| board.place_of(*u))).map(|r| r.expand(air)) };
            (i.id, free.filter(|_| frames.is_empty()), Some(i.bounds()).filter(|_| !own.is_empty()))
        });
        self.canvas.fences.drag = Some(Drag { canvas: board.at(), homes: units.iter().map(|u| (*u, board.fence_of(*u))).collect(), boxes: boxes.collect() });
    }
    /// While something is moved: it is in the frame under the pointer `at` now, or in none. `None` = where it came from.
    /// With `aside` it is about to land somewhere else than on this canvas.
    pub fn aim_fence(&mut self, at: Option<Pos2>, aside: bool) {
        let Some(p) = at else { return self.fences_as_before() };
        let Some(drag) = &self.canvas.fences.drag else { return };
        let into = drag.target(p, self.view.now.zoom).filter(|_| !aside);
        self.canvas.fences.into = into.filter(|f| drag.homes.iter().any(|h| h.1 != *f));
        let units: Vec<Unit> = drag.homes.iter().map(|h| h.0).collect();
        self.doc.board.set_fence(&units, into.unwrap_or(0));
    }
    /// What is in the hand is in the frames it came from.
    pub fn fences_as_before(&mut self) {
        self.canvas.fences.into = None;
        let Some(drag) = &self.canvas.fences.drag else { return };
        for (unit, home) in drag.homes.clone() {
            self.doc.board.set_fence(&[unit], home);
        }
    }
    /// The drag is over.
    pub fn end_fences(&mut self, keep: bool) {
        if !keep {
            self.fences_as_before();
        }
        (self.canvas.fences.drag, self.canvas.fences.into) = (None, None);
    }
}

fn name_font() -> FontId {
    theme::sans(theme::TEXT_MD)
}

/// The way around a box with round corners.
fn round(r: Rect, radius: f32) -> Vec<Pos2> {
    let i = r.shrink(radius);
    let corners = [(i.right_top(), -90.0f32), (i.right_bottom(), 0.0), (i.left_bottom(), 90.0), (i.left_top(), 180.0)];
    let mut out: Vec<Pos2> = corners.into_iter().flat_map(|(c, from)| (0..=6).map(move |n| c + Vec2::angled((from + 15.0 * n as f32).to_radians()) * radius)).collect();
    out.push(out[0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_holds_on_to_what_is_dragged_and_others_take_it_at_their_line() {
        let r = |x: f32| Rect::from_min_size(pos2(x, 0.0), vec2(100.0, 100.0));
        // the first was 100 wide and is 50 without what is dragged
        let left = Rect::from_min_size(pos2(0.0, 0.0), vec2(50.0, 100.0));
        let d = Drag { canvas: 0, homes: vec![], boxes: vec![(1, Some(left), Some(r(0.0))), (2, Some(r(200.0)), None), (3, None, Some(r(1000.0)))] };
        let at = |x: f32| d.target(pos2(x, 50.0), 1.0);
        assert_eq!([at(80.0), at(118.0), at(122.0), at(190.0), at(195.0), at(250.0), at(1050.0)], [Some(1), Some(1), None, None, Some(2), Some(2), Some(3)]);
        assert_eq!(d.target(pos2(112.0, 50.0), 4.0), None, "as far on the screen, whatever the zoom");
    }
}
