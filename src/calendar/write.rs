//! Writing in a calendar: one line of text over the event, or over the name. What is written is on the board at once,
//! and all that is done to one event is one step in the history.

use super::month::letters_of;
use super::{End, EntryId, NAME, NAMELESS};
use crate::app::App;
use crate::board::{ItemId, Unit};
use crate::tasks::{Caret, typing};
use egui::text::{CCursor, CCursorRange};
use egui::widgets::text_edit::TextEditState;
use egui::{Event, Id, Key, LayerId, Order, Pos2, Rect, RichText, TextBuffer, TextEdit, Ui};
use std::collections::VecDeque;

pub struct Writing {
    pub calendar: ItemId,
    pub entry: EntryId,
    /// Where it was clicked: the caret goes there as soon as the letters are laid out.
    clicked: Option<Pos2>,
    /// Keys that wait until the field has done what came before them.
    pub later: VecDeque<Event>,
}

fn field() -> Id {
    Id::unique("event text")
}
fn layer() -> LayerId {
    LayerId::new(Order::Middle, Id::unique("event"))
}

impl App {
    /// Start writing here. The calendar is selected, and turns to where the event is.
    pub fn write_event(&mut self, area: Rect, calendar: ItemId, entry: EntryId, caret: Caret) {
        self.finish_writing();
        let Some(text) = self.event_text(calendar, entry) else { return };
        // the key that started it is not text
        self.ctx.input_mut(|i| i.events.retain(|e| !typing(e)));
        let end = text.chars().count();
        let (at, clicked) = match caret {
            Caret::At(n) => (n.min(end), None),
            Caret::End => (end, None),
            Caret::Point(p) => (end, Some(p)),
        };
        let mut state = TextEditState::default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(&self.ctx, field());
        self.doc.board.begin();
        self.doc.board.select(Some(calendar), false);
        self.canvas.calendars.writing = Some(Writing { calendar, entry, clicked, later: VecDeque::new() });
        self.calendar_used(calendar);
        self.follow_event(area);
    }
    /// What is written in is seen, also when it goes to another day.
    fn follow_event(&mut self, area: Rect) {
        let Some((id, entry)) = self.canvas.calendars.writing.as_ref().map(|w| (w.calendar, w.entry)) else { return };
        if let Some(day) = self.doc.board.get(id).and_then(|i| i.calendar()?.get(entry)).map(|e| e.from) {
            self.show_day(id, day);
        }
        self.canvas.tasks.remeasure();
        self.fit_lists();
        if let Some(item) = self.doc.board.get(id).cloned()
            && let Some(at) = item.calendar().and_then(|c| self.month_card(&item, c).text_of(entry))
        {
            self.see_text(area, &item, at, letters_of(entry).size, 0.0);
        }
        self.ctx.request_repaint();
    }
    fn event_text(&self, calendar: ItemId, entry: EntryId) -> Option<String> {
        let item = self.doc.board.get(calendar)?;
        let events = item.calendar()?;
        if entry == NAME { Some(item.name.clone()) } else { events.get(entry).map(|e| e.text.clone()) }
    }
    fn set_event_text(&mut self, calendar: ItemId, entry: EntryId, text: String) {
        self.doc.board.begin();
        if entry == NAME {
            self.doc.board.edit_items(&[calendar].into(), |i| i.name.clone_from(&text));
        } else {
            self.doc.board.edit_calendar(calendar, |c| {
                if let Some(e) = c.get_mut(entry) {
                    e.text = text;
                }
            });
        }
    }
    /// The writing is done. An event nobody wrote anything in goes; the calendar stays.
    pub fn finish_event(&mut self) {
        let Some(mut w) = self.canvas.calendars.writing.take() else { return };
        if let Some(old) = self.event_text(w.calendar, w.entry)
            && let Some(text) = self.typed(field(), &mut w.later, &old)
        {
            self.set_event_text(w.calendar, w.entry, text);
        }
        self.doc.board.begin();
        if let Some(name) = self.doc.board.get(w.calendar).map(|i| i.name.trim().to_string()) {
            self.doc.board.edit_calendar(w.calendar, super::Calendar::drop_blanks);
            self.doc.board.edit_items(&[w.calendar].into(), |i| i.name.clone_from(&name));
        }
        self.canvas.tasks.remeasure();
        self.end_step(w.calendar);
        self.canvas.tasks.remeasure();
        self.ctx.memory_mut(|m| m.surrender_focus(field()));
        self.ctx.request_repaint();
    }

    /// The day of the event that is new and still empty, in this calendar: another click there changes nothing.
    pub fn blank_day(&self, calendar: ItemId) -> Option<super::days::Day> {
        let entry = self.canvas.calendars.written(calendar)?;
        self.doc.board.get(calendar)?.calendar()?.get(entry).filter(|e| e.blank()).map(|e| e.from)
    }

    // ---------- keys ----------

    /// Take the keys that are not text. What was typed before them reaches the text first.
    pub fn event_keys(&mut self, area: Rect) {
        if self.canvas.calendars.writing.is_none() || self.chrome.takes_keys() {
            return;
        }
        let mut events = self.canvas.calendars.writing.as_mut().map(|w| std::mem::take(&mut w.later)).unwrap_or_default();
        self.ctx.input_mut(|i| events.extend(i.events.extract_if(.., |e| typing(e))));
        let mut text = vec![];
        while let Some(e) = events.pop_front() {
            if !self.takes_event_key(&e, text.is_empty()) {
                text.push(e);
            } else if text.is_empty() {
                self.event_key(&e, area);
            } else {
                events.push_front(e);
                break;
            }
        }
        if let Some(w) = &mut self.canvas.calendars.writing
            && !events.is_empty()
        {
            w.later = events;
            self.ctx.request_repaint();
        }
        // to the field, or to the board when the writing is done
        self.ctx.input_mut(|i| i.events.extend(text));
    }
    /// `first`: the text is as it was before this key.
    fn takes_event_key(&self, e: &Event, first: bool) -> bool {
        let Some(w) = &self.canvas.calendars.writing else { return false };
        let Event::Key { key, modifiers: m, pressed: true, .. } = e else { return false };
        let ctrl = m.command || m.ctrl;
        match key {
            Key::Escape | Key::Enter | Key::Tab => true,
            Key::Z | Key::Y => ctrl && !m.alt,
            Key::Backspace => first && w.entry != NAME && self.event_text(w.calendar, w.entry).is_some_and(|t| t.is_empty()),
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => m.alt && !ctrl,
            _ => false,
        }
    }
    fn event_key(&mut self, e: &Event, area: Rect) {
        let (Event::Key { key, modifiers: m, .. }, Some(w)) = (e, &self.canvas.calendars.writing) else { return };
        let (id, entry) = (w.calendar, w.entry);
        let by = match key {
            Key::Escape | Key::Enter => return self.finish_event(),
            Key::Z => return self.undo_event(area, m.shift),
            Key::Y => return self.undo_event(area, true),
            Key::Backspace => {
                self.doc.board.edit_calendar(id, |c| c.remove(entry));
                return self.finish_event();
            }
            Key::ArrowLeft => -1,
            Key::ArrowRight => 1,
            Key::ArrowUp => -7,
            Key::ArrowDown => 7,
            _ => return,
        };
        self.doc.board.edit_calendar(id, |c| {
            if !m.shift {
                c.shift(entry, by);
            } else if let Some(to) = c.get(entry).map(|e| e.to) {
                c.stretch(entry, End::To, to.saturating_add(by));
            }
        });
        self.follow_event(area);
    }
    /// A step back or on. The writing goes on when the event is still there.
    fn undo_event(&mut self, area: Rect, redo: bool) {
        let Some((id, entry)) = self.canvas.calendars.writing.as_ref().map(|w| (w.calendar, w.entry)) else { return };
        let there = |app: &Self| entry == NAME || app.doc.board.get(id).and_then(|i| i.calendar()?.get(entry)).is_some();
        let new = self.doc.board.was(id).and_then(|i| i.calendar()?.get(entry)).is_none();
        self.finish_event();
        if !redo && new && !there(self) {
            return; // nothing was written yet: taking the event away was the step back
        }
        let done = if redo { self.doc.board.redo() } else { self.doc.board.undo() };
        if !done {
            self.say(if redo { "Nothing to redo" } else { "Nothing to undo" });
        }
        self.canvas.tasks.remeasure();
        if there(self) {
            self.write_event(area, id, entry, Caret::End);
        }
    }

    // ---------- the text field ----------

    /// The pointer is on what is being written.
    pub fn over_event_text(&self, p: Pos2) -> bool {
        self.canvas.calendars.writing.is_some() && self.ctx.layer_id_at(p) == Some(layer())
    }
    /// After everything else is drawn.
    pub fn event_editor(&mut self, area: Rect) {
        let Some(w) = &self.canvas.calendars.writing else { return };
        let (id, entry, clicked) = (w.calendar, w.entry, w.clicked);
        let (Some(item), Some(old)) = (self.doc.board.get(id).cloned(), self.event_text(id, entry)) else { return self.finish_event() };
        let face = self.face(area, &item);
        let Some(at) = item.calendar().and_then(|c| self.month_card(&item, c).text_of(entry)) else { return self.finish_event() };
        // it lies on another canvas now, or can't be read any more
        if item.group != self.doc.board.at() || !self.unit_shown(Unit::Item(id)) || !self.doc.board.is_selected(id) || face.far() && !self.view.moving() {
            return self.finish_event();
        }
        // it is not to be written in while something else has the keys
        if self.chrome.modal() {
            return;
        }
        let t = self.tokens();
        let letters = letters_of(entry);
        let mut text = old.clone();
        let wide = at.width() * face.k;
        let mut lay = |ui: &Ui, text: &dyn TextBuffer, _: f32| ui.fonts_mut(|f| f.layout_job(letters.job(text.as_str(), face.k, t.text, false, f32::INFINITY)));
        let hint = RichText::new(if entry == NAME { NAMELESS } else { "New event" })
            .font(letters.job("", face.k, t.text, false, wide).sections.first().map(|s| s.format.font_id.clone()).unwrap_or_default());
        self.ctx.memory_mut(|m| m.request_focus(field()));
        let shown = egui::Area::new(layer().id).order(layer().order).fixed_pos(face.at(at.min)).constrain(false).show(&self.ctx, |ui| {
            ui.set_clip_rect(area);
            ui.set_max_width(wide);
            TextEdit::singleline(&mut text)
                .id(field())
                .layouter(&mut lay)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_width(wide)
                .lock_focus(true)
                .hint_text(hint)
                .show(ui)
        });
        let out = shown.inner;
        if let Some(p) = clicked {
            let mut state = out.state;
            state.cursor.set_char_range(Some(CCursorRange::one(out.galley.cursor_from_pos(p - out.galley_pos))));
            state.store(&self.ctx, field());
            self.ctx.request_repaint();
        }
        if let Some(w) = &mut self.canvas.calendars.writing {
            w.clicked = None;
        }
        let text = text.replace(['\n', '\r'], " ");
        if text != old {
            self.set_event_text(id, entry, text);
            self.ctx.request_repaint();
        }
    }
}
