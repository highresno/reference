//! Writing in a note. The text field lies over the letters of the note and breaks them the same way. What is written is
//! on the board at once. All of it, from the note is opened until it is left, is one step.

use super::Kind;
use super::look::{hint, pad};
use crate::app::App;
use crate::board::{ItemId, Unit};
use crate::canvas::Gesture;
use crate::letters::Face;
use crate::tasks::{Caret, typing};
use crate::theme;
use egui::text::{CCursor, CCursorRange};
use egui::widgets::text_edit::TextEditState;
use egui::{Event, Id, Key, LayerId, Order, Pos2, Rect, RichText, Shape, TextBuffer, TextEdit, Ui};

/// Letters are at least this large on the screen while one writes, and become this large when they were not.
const READABLE: f32 = 10.0;
const COMFORTABLE: f32 = 16.0;

pub struct Writing {
    pub id: ItemId,
    /// How many lines the title takes in the field, and the rest. Only a card has a title.
    pub lines: [usize; 2],
    /// Where it was clicked: the caret goes there as soon as the letters are laid out.
    clicked: Option<Pos2>,
}

fn layer() -> LayerId {
    LayerId::new(Order::Middle, Id::unique("note"))
}
fn field() -> Id {
    Id::unique("note text")
}

impl App {
    /// Start or go on writing here.
    pub fn write_note(&mut self, area: Rect, id: ItemId, caret: Caret) {
        if self.canvas.note.as_ref().is_some_and(|n| n.id != id) {
            self.finish_note();
        }
        let Some(end) = self.doc.board.get(id).and_then(|i| i.words()).map(|t| t.chars().count()) else { return };
        // the key that started it is not text
        self.ctx.input_mut(|i| i.events.retain(|e| !typing(e)));
        let (at, clicked) = match caret {
            Caret::At(n) => (n.min(end), None),
            Caret::End => (end, None),
            Caret::Point(p) => (end, Some(p)),
        };
        let mut state = TextEditState::default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(&self.ctx, field());
        self.doc.board.begin();
        self.doc.board.select(Some(id), false);
        self.canvas.note = Some(Writing { id, lines: [1, 1], clicked });
        self.see_note(area);
        self.ctx.request_repaint();
    }
    /// One can read what one writes, and see it.
    fn see_note(&mut self, area: Rect) {
        let Some(item) = self.canvas.note.as_ref().and_then(|n| self.doc.board.get(n.id)).filter(|i| !i.is_pin()) else { return };
        let Some(look) = self.look(item) else { return };
        let (now, free) = (self.time(), self.free(area).shrink(theme::S4));
        let (mut to, k, b) = (self.view.target(), item.sx.abs(), item.bounds());
        if look.letters.size * to.zoom * k < READABLE {
            let fits = self.fit(area, b).zoom;
            to.zoom = (COMFORTABLE / look.letters.size / k).min(fits.max(READABLE / look.letters.size / k));
            to.centre = b.center() - (free.center() - area.center()) / to.zoom;
        }
        let seen = Rect::from_center_size(area.center() + (b.center() - to.centre) * to.zoom, b.size() * to.zoom);
        // its corner wins when there is no room for all of it
        let by = |least: f32, most: f32, from: f32, end: f32| if from < least { least - from } else { (most - end).min(0.0).max(least - from) };
        to.centre.x -= by(free.min.x, free.max.x, seen.min.x, seen.max.x) / to.zoom;
        to.centre.y -= by(free.min.y, free.max.y, seen.min.y, seen.max.y) / to.zoom;
        if to != self.view.target() {
            self.view.go(to, now);
            self.canvas.fitted = None;
        }
    }
    /// Text that came in the same frame as the key that started the writing.
    pub fn write_note_later(&mut self, mut events: std::collections::VecDeque<Event>) {
        if matches!(events.front(), Some(Event::Text(_))) {
            events.pop_front(); // the letter of that key
        }
        self.ctx.input_mut(|i| i.events.extend(events.into_iter().filter(typing)));
    }

    /// The pointer is on what is being written.
    pub fn over_note_text(&self, p: Pos2) -> bool {
        self.canvas.note.is_some() && self.ctx.layer_id_at(p) == Some(layer())
    }
    /// After everything else is drawn.
    pub fn note_editor(&mut self, area: Rect) {
        let Some(n) = &self.canvas.note else { return };
        let (id, clicked) = (n.id, n.clicked);
        let Some(item) = self.doc.board.get(id).cloned() else {
            self.canvas.note = None;
            return;
        };
        if item.group != self.doc.board.at() || !self.unit_shown(Unit::Item(id)) || !self.doc.board.is_selected(id) {
            self.finish_note();
            return;
        }
        // the letters are drawn on the note while something else has the keys
        if self.chrome.modal() {
            return;
        }
        let (Some(kind), Some(old), Some(look)) = (item.note(), item.words().map(str::to_string), self.look(&item)) else { return };
        let t = self.tokens();
        let face = if kind == Kind::Pin { Face { corner: self.bubble(area, &item).min, k: 1.0, rot: 0.0 } } else { self.face(area, &item) };
        let ink = self.ink_of_note(&item, t);
        let mut text = old.clone();
        let mut lay = |ui: &Ui, text: &dyn TextBuffer, _: f32| ui.fonts_mut(|f| f.layout_job(look.job(text.as_str(), face.k, ink)));
        let first = look.first();
        let faint = RichText::new(hint(kind)).font((first.font)(first.size * face.k));
        let hand = !matches!(self.canvas.gesture, Gesture::None | Gesture::Press { .. });
        // a tab is nothing in a note, and keys are about what is being moved
        self.ctx.input_mut(|i| i.events.retain(|e| !(hand && typing(e) || matches!(e, Event::Key { key: Key::Tab, .. }))));
        self.ctx.memory_mut(|m| m.request_focus(field()));
        let wide = look.width * face.k;
        let glow = if kind == Kind::Text { self.glow(&item, look.letters.size * face.k, t) } else { vec![] };
        let shown = egui::Area::new(layer().id).order(layer().order).fixed_pos(face.at(pad(kind).to_pos2())).constrain(false).show(&self.ctx, |ui| {
            ui.set_clip_rect(area);
            ui.set_max_width(wide);
            ui.visuals_mut().text_cursor.stroke.color = ink;
            ui.visuals_mut().weak_text_color = Some(ink.gamma_multiply(0.6)); // the hint
            let behind = ui.painter().add(Shape::Noop);
            let out = TextEdit::multiline(&mut text)
                .id(field())
                .layouter(&mut lay)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_width(wide)
                .desired_rows(1)
                .lock_focus(true)
                .hint_text(faint)
                .show(ui);
            let halo = glow.iter().map(|(by, colour)| Shape::galley_with_override_text_color(out.galley_pos + *by, out.galley.clone(), *colour)).collect();
            ui.painter().set(behind, Shape::Vec(halo));
            out
        });
        let out = shown.inner;
        if let Some(p) = clicked {
            let mut state = out.state;
            state.cursor.set_char_range(Some(CCursorRange::one(out.galley.cursor_from_pos(p - out.galley_pos))));
            state.store(&self.ctx, field());
            self.ctx.request_repaint();
        }
        let rows = out.galley.rows.len().max(1);
        let title = out.galley.rows.iter().position(|r| r.ends_with_newline).map_or(rows, |n| n + 1);
        let lines = if kind == Kind::Card { [title, (rows - title).max(1)] } else { [rows, 1] };
        if let Some(n) = &mut self.canvas.note {
            if n.lines != lines {
                self.canvas.tasks.remeasure();
                self.ctx.request_repaint();
            }
            (n.lines, n.clicked) = (lines, None);
        }
        if text != old {
            self.doc.board.edit_items(&[id].into(), |i| i.write(text.clone()));
            self.ctx.request_repaint();
        }
        if self.ctx.input(|i| i.key_pressed(Key::Escape)) && !hand {
            self.finish_note();
        }
    }
    /// The writing is done. A note nobody wrote anything in goes.
    pub fn finish_note(&mut self) {
        let Some(n) = self.canvas.note.take() else { return };
        self.canvas.tasks.remeasure();
        let (saved, mut same) = (!self.doc.unsaved(), false);
        self.doc.board.begin();
        let text = self.doc.board.get(n.id).and_then(|i| i.words()).map(|t| t.trim_end().trim_start_matches(['\n', '\r']).to_string());
        match text {
            Some(t) if t.is_empty() => {
                self.doc.board.edit(|items| items.retain(|i| i.id != n.id));
                self.doc.board.selection.remove(&n.id);
            }
            Some(t) if self.doc.board.get(n.id).and_then(|i| i.words()) != Some(&t) => self.doc.board.edit_items(&[n.id].into(), |i| i.write(t.clone())),
            // only looked at: there is nothing to save
            _ => same = true,
        }
        self.end_step(n.id);
        if same && saved {
            self.doc.saved = self.doc.board.revision;
        }
        self.canvas.tasks.remeasure();
        self.ctx.memory_mut(|m| m.surrender_focus(field()));
        self.ctx.request_repaint();
    }
}
