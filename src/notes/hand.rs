//! What the mouse, the keys and the menus do with notes. The rule is that of the task lists: the first click selects a
//! note, the next one writes in it.

use super::look::{PAPER, WIDE};
use super::pins::Part;
use super::{Kind, Paper, name_of};
use crate::app::App;
use crate::board::{Content, FULL_CROP, Item, ItemId, Unit};
use crate::canvas::Gesture;
use crate::chrome::popover;
use crate::keymap::Action;
use crate::tasks::Caret;
use crate::theme::{self, Tokens};
use egui::{Area, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2};

const SWATCH: f32 = 24.0;

/// Which kind an action makes.
pub fn kind_of(a: Action) -> Option<Kind> {
    match a {
        Action::Note => Some(Kind::Card),
        Action::AddSticky => Some(Kind::Sticky),
        Action::AddText => Some(Kind::Text),
        Action::AddPin => Some(Kind::Pin),
        _ => None,
    }
}

impl App {
    /// The one note that is selected.
    pub fn chosen_note(&self) -> Option<ItemId> {
        let mut notes = self.doc.board.selected().filter(|i| i.note().is_some());
        let one = notes.next()?.id;
        (notes.next().is_none() && self.chosen(one)).then_some(one)
    }

    /// A note with its corner there, or a pin with its point. It is as large on the screen as any other.
    pub fn new_note(&mut self, kind: Kind, at: Pos2, text: String) -> Item {
        let last = || self.doc.board.items().iter().filter_map(|i| Some((i.id, i.sticky()?.paper))).max_by_key(|s| s.0).map(|s| s.1);
        let paper = self.canvas.paper.or_else(last).unwrap_or_default();
        let (w, h) = match kind {
            Kind::Card => (WIDE, 1.0),
            Kind::Sticky => (PAPER, PAPER),
            Kind::Text | Kind::Pin => (1.0, 1.0),
        };
        // a pin has no size of its own
        let k = if kind == Kind::Pin { 1.0 } else { 1.0 / self.view.target().zoom.max(1e-4) };
        let (group, fence) = (self.doc.board.at(), self.fence_here(at).unwrap_or(0));
        let (id, name) = (self.doc.board.new_id(), name_of(&text));
        let content = kind.with(text, paper);
        let mut item = Item { id, content, name, x: at.x, y: at.y, w, h, sx: k, sy: k, rot: 0.0, crop: FULL_CROP, group, tie: 0, fence, ink: 0, ink_hidden: false };
        if kind == Kind::Pin {
            self.doc.board.stick(&mut item);
        } else {
            (item.w, item.h) = self.look(&item).map_or((w, h), |l| l.size.into());
            item.set_centre(at + item.half());
        }
        item
    }
    /// A new note to write in.
    pub fn add_note(&mut self, area: Rect, kind: Kind, at: Pos2) -> ItemId {
        self.finish_note();
        let item = self.new_note(kind, at, String::new());
        let id = item.id;
        self.doc.board.begin();
        self.doc.board.add(vec![item], vec![]);
        self.write_note(area, id, Caret::End);
        id
    }

    /// A click on a thing here. False = it was not for the writing.
    pub fn click_note(&mut self, area: Rect, unit: Option<Unit>, p: Pos2) -> bool {
        let Some(Unit::Item(id)) = unit.filter(|u| self.chosen_note() == Some(u.id())) else { return false };
        // the dot of an open pin closes it
        if self.pin_at(area, p) == Some((id, Part::Dot)) {
            self.finish_note();
            self.doc.board.select(None, false);
        } else {
            self.write_note(area, id, Caret::Point(p));
        }
        true
    }
    /// Each frame: where a click would write, the pointer says so.
    pub fn watch_notes(&mut self, area: Rect, over: bool) {
        let still = over && matches!(self.canvas.gesture, Gesture::None);
        let Some(p) = self.ctx.pointer_latest_pos().filter(|_| still) else { return };
        let text = self.chosen_note().is_some_and(|id| self.canvas.hover == Some(Unit::Item(id)) && self.grip(area, p).is_none());
        if text && !self.pin_at(area, p).is_some_and(|x| x.1 == Part::Dot) {
            self.ctx.set_cursor_icon(CursorIcon::Text);
        }
    }

    pub fn over_papers(&self, p: Pos2) -> bool {
        self.ctx.layer_id_at(p) == Some(LayerId::new(Order::Middle, Id::unique("papers")))
    }
    /// The five papers, under the sticky that is selected.
    pub fn papers_ui(&mut self, area: Rect, t: &'static Tokens) {
        let Some((id, now, b)) = self.chosen_note().and_then(|id| self.doc.board.get(id)).and_then(|i| Some((i.id, i.sticky()?.paper, i.bounds()))) else { return };
        let still = matches!(self.canvas.gesture, Gesture::None | Gesture::Press { .. });
        let seen = self.view.rect_to_screen(area, b);
        if !still || self.clean || self.pen.up() || self.chrome.modal() || !self.unit_shown(Unit::Item(id)) || !seen.intersects(area) {
            return;
        }
        let gap = theme::S1;
        let count = Paper::ALL.len() as f32;
        let size = Vec2::new(count * SWATCH + (count - 1.0) * gap + 2.0 * gap, SWATCH + 2.0 * gap) + Vec2::splat(2.0);
        let free = self.free(area).shrink(theme::S2);
        let under = seen.max.y + theme::S4;
        let y = if under + size.y > free.max.y { (seen.min.y - theme::S4 - size.y).max(free.min.y) } else { under };
        let x = (seen.center().x - size.x / 2.0).min(free.max.x - size.x).max(free.min.x);
        let mut picked = None;
        Area::new(Id::unique("papers")).order(Order::Middle).fixed_pos(pos2(x, y)).constrain(false).show(&self.ctx, |ui| {
            popover(t).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (paper, name) in Paper::ALL {
                        let (r, response) = ui.allocate_exact_size(Vec2::splat(SWATCH), Sense::click());
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, paper == now, name));
                        let edge = if paper == now { Stroke::new(2.0, t.text) } else { Stroke::new(1.0, t.text.gamma_multiply(if response.hovered() { 0.8 } else { 0.25 })) };
                        ui.painter().rect(r.shrink(2.0), theme::RADIUS, t.papers[paper as usize], edge, StrokeKind::Outside);
                        if response.on_hover_text(name).clicked() {
                            picked = Some(paper);
                        }
                    }
                });
            });
        });
        if let Some(paper) = picked {
            self.canvas.paper = Some(paper);
            self.doc.board.edit_items(&[id].into(), |i| {
                if let Content::Sticky(s) = &mut i.content {
                    s.paper = paper;
                }
            });
        }
    }
}
