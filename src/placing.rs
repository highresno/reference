//! What is picked in the menu for adding hangs on the pointer until a click puts it down.

use crate::app::App;
use crate::board::{Item, new_fence};
use crate::canvas::Gesture;
use crate::fence;
use crate::folderview::Frame;
use crate::keymap::Action;
use crate::notes::{Kind, kind_of};
use crate::tasks::Tasks;
use egui::{Painter, Pos2, Rect};

/// Something new that is not on the board yet.
pub struct Placing {
    action: Action,
    /// What it will look like.
    item: Item,
}

impl App {
    /// Picked in the menu. The dropper comes first for a palette, which then hangs on the pointer by itself.
    pub fn add_by_hand(&mut self, a: Action, area: Rect) {
        let at = self.pointer_on_board(area);
        let item = match a {
            Action::AddTaskList => self.new_list(at, Tasks::default()),
            Action::AddCalendar => self.new_calendar(at),
            Action::AddFence => new_fence(self.doc.board.new_id(), self.doc.board.at(), fence::new_at(at, self.view.target().zoom)),
            _ => match kind_of(a) {
                Some(kind) => self.new_note(kind, at, String::new()),
                None => return self.run(a, area),
            },
        };
        self.canvas.gesture = Gesture::Place(Box::new(Placing { action: a, item }));
        self.ctx.request_repaint();
    }
    /// The click. From here on it is as if its own key was pressed there.
    pub fn put_down(&mut self, placing: &Placing, area: Rect, at: Pos2) {
        self.canvas.add_at = Some(at);
        self.run(placing.action, area);
        self.canvas.add_at = None;
    }
    pub fn draw_placing(&mut self, painter: &Painter, f: Frame<'_>) {
        let Some(p) = self.ctx.pointer_latest_pos().filter(|p| f.area.contains(*p)) else { return };
        let Gesture::Place(placing) = &self.canvas.gesture else { return };
        let mut item = placing.item.clone();
        let at = self.view.to_board(f.area, p);
        if item.note() == Some(Kind::Pin) {
            self.draw_dot(painter, p, self.doc.board.pins_on(self.doc.board.at()).len() + 1, f.t);
            return;
        }
        // as large on the screen as it will be, also when one zooms on the way
        let k = 1.0 / self.view.now.zoom.max(1e-4);
        if item.is_fence() {
            (item.w, item.h) = (fence::NEW * k).into();
        } else {
            (item.sx, item.sy) = (k, k);
        }
        item.group = self.doc.board.at();
        item.set_centre(at + item.half());
        self.draw_item(painter, f, &item);
    }
}
