//! Writing in a task list. There is one text field, which lies over the name or the task that is written in. The keys
//! that change the list are taken before the field sees them.
//!
//! What is written is on the board at once. A step in the history is what is done in one task: going on to the next one
//! ends it. A new list is no step, and is taken away again, as long as nobody has written anything in it.

use super::card::{NEW_TASK, ROW, letters_of};
use super::{NAME, NAMELESS, TaskId, Tasks, cut, lines};
use crate::app::App;
use crate::board::{Item, ItemId, Unit};
use crate::canvas::Gesture;
use egui::text::{CCursor, CCursorRange};
use egui::widgets::text_edit::TextEditState;
use egui::{Event, Galley, Id, Key, LayerId, Order, Pos2, Rect, RichText, TextBuffer, TextEdit, Ui};
use std::collections::VecDeque;
use std::sync::Arc;

/// Text is at least this large while one writes, and the view does not come closer than the other for it.
const READABLE: f32 = 10.0;
const CLOSEST: f32 = 1.4;

pub struct Writing {
    pub list: ItemId,
    pub task: TaskId,
    /// How many lines it takes in the field.
    pub lines: usize,
    /// Where it was clicked: the caret goes there as soon as the letters are laid out.
    clicked: Option<Pos2>,
    /// As it was last laid out.
    galley: Option<Arc<Galley>>,
    /// Keys that wait until the field has done what came before them.
    later: VecDeque<Event>,
}

pub enum Caret {
    /// After so many letters.
    At(usize),
    End,
    /// Here on the screen.
    Point(Pos2),
}

/// What became of a key.
enum Taken {
    Used,
    /// It is for the text field.
    Passed,
    /// It has to wait for the text to be laid out.
    Wait,
}

fn field() -> Id {
    Id::unique("task text")
}
fn layer() -> LayerId {
    LayerId::new(Order::Middle, Id::unique("task"))
}
/// Changes what is written, or where.
pub fn typing(e: &Event) -> bool {
    matches!(e, Event::Key { pressed: true, .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(_))
}

impl App {
    /// Start or go on writing here. The list is selected and comes into view.
    pub fn write_task(&mut self, area: Rect, list: ItemId, task: TaskId, caret: Caret) {
        self.finish_event();
        if self.canvas.tasks.writing.as_ref().is_some_and(|w| w.list != list) {
            self.finish_tasks();
        }
        self.flush();
        let Some(text) = self.text_in(list, task) else { return };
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
        self.fit_lists();
        self.doc.board.begin();
        self.doc.board.select(Some(list), false);
        self.canvas.tasks.writing = Some(Writing { list, task, lines: 1, clicked, galley: None, later: VecDeque::new() });
        self.canvas.tasks.used(list);
        self.canvas.tasks.remeasure();
        self.fit_lists();
        self.see_writing(area);
        self.ctx.request_repaint();
    }
    /// What was typed in the same frame as a click somewhere else belongs where the writing was.
    fn flush(&mut self) {
        let Some(w) = &mut self.canvas.tasks.writing else { return };
        let (list, task) = (w.list, w.task);
        let mut later = std::mem::take(&mut w.later);
        let Some(text) = self.text_in(list, task) else { return };
        if let Some(text) = self.typed(field(), &mut later, &text) {
            self.set_text(list, task, text);
        }
    }
    /// The text of a field with what it has not seen yet: what waited, and what was typed in this frame.
    pub fn typed(&self, field: Id, later: &mut VecDeque<Event>, text: &str) -> Option<String> {
        self.ctx.input_mut(|i| later.extend(i.events.extract_if(.., |e| typing(e))));
        let new: String = later.drain(..).filter_map(|e| if let Event::Text(t) = e { Some(t) } else { None }).collect();
        if new.is_empty() {
            return None;
        }
        let (from, to) = self.marked_in(field).map_or((usize::MAX, usize::MAX), |r| {
            let r = r.as_sorted_char_range();
            (r.start.0, r.end.0)
        });
        Some(cut(text, from).0 + &new + &cut(text, to).1)
    }
    fn marked(&self) -> Option<CCursorRange> {
        self.marked_in(field())
    }
    fn marked_in(&self, field: Id) -> Option<CCursorRange> {
        TextEditState::load(&self.ctx, field)?.cursor.char_range()
    }
    fn set_text(&mut self, list: ItemId, task: TaskId, text: String) {
        self.doc.board.begin();
        if task == NAME {
            self.doc.board.edit_items(&[list].into(), |i| i.name.clone_from(&text));
        } else {
            self.doc.board.edit_list(list, |l| {
                if let Some(t) = l.get_mut(task) {
                    t.text = text;
                }
                l.tidy();
            });
        }
    }
    fn text_in(&self, list: ItemId, task: TaskId) -> Option<String> {
        let item = self.doc.board.get(list)?;
        let tasks = item.list()?;
        if task == NAME { Some(item.name.clone()) } else { tasks.get(task).map(|t| t.text.clone()) }
    }
    /// One can read what one writes, and see it, with room for the next task below.
    fn see_writing(&mut self, area: Rect) {
        let Some(w) = &self.canvas.tasks.writing else { return };
        let Some(item) = self.doc.board.get(w.list).cloned() else { return };
        let Some(text) = item.list().and_then(|l| self.card(&item, l).text_of(w.task)) else { return };
        self.see_text(area, &item, text, letters_of(w.task).size, 2.0 * ROW);
    }
    /// Text on a card can be read and seen, with this much room below it.
    pub fn see_text(&mut self, area: Rect, item: &Item, text: Rect, size: f32, below: f32) {
        let now = self.time();
        let mut to = self.view.target();
        let k = item.sx.abs();
        let free = self.free(area);
        if size * to.zoom * k < READABLE {
            to = self.fit(area, item.bounds());
            to.zoom = readable(to.zoom * k) / k;
            to.centre = item.centre() - (free.center() - area.center()) / to.zoom;
        }
        // where it will be on the screen
        let top = area.center().y + (item.centre().y - item.half().y + text.min.y * k - to.centre.y) * to.zoom;
        let bottom = top + (text.height() + below) * k * to.zoom;
        let (first, last) = (free.min.y + crate::theme::S4, free.max.y - crate::theme::S4);
        if bottom > last || top < first {
            // the top wins when there is no room for both
            let by = if top < first { first - top } else { (last - bottom).max(first - top) };
            to.centre.y -= by / to.zoom;
        }
        if to != self.view.target() {
            self.view.go(to, now);
            self.canvas.fitted = None;
        }
    }

    /// What was done until now is a step of its own. A new list with nothing in it goes on being one that is new.
    pub fn next_step(&mut self, list: ItemId) {
        if !self.writes_in(list) {
            return;
        }
        if self.nothing_yet(list) {
            return;
        }
        self.end_step(list);
        self.doc.board.begin();
    }
    /// The step that is going on is only about something nobody has written in yet, a list or a task.
    pub fn nothing_yet(&self, list: ItemId) -> bool {
        let Some(is) = self.doc.board.get(list) else { return false };
        match self.doc.board.was(list) {
            None => untouched(is) && self.doc.board.stepping(),
            Some(was) => {
                let same = |a: &Tasks, b: &Tasks| a != b && a.without_blanks() == b.without_blanks();
                was.name == is.name && was.list().zip(is.list()).is_some_and(|(a, b)| same(a, b))
            }
        }
    }
    pub fn end_step(&mut self, list: ItemId) {
        self.fit_lists();
        let same = match (self.doc.board.was(list), self.doc.board.get(list)) {
            (Some(a), Some(b)) => a.name == b.name && a.content == b.content && a.lies_as(b),
            (None, None) => true,
            _ => false,
        };
        // only the height changed, or nothing did
        if same { self.doc.board.drop_step() } else { self.doc.board.commit() }
    }
    /// Nothing is written in any more, whatever it was.
    pub fn finish_writing(&mut self) {
        self.finish_tasks();
        self.finish_note();
        self.finish_event();
    }
    /// The writing is done: what nobody wrote anything in goes, also the list.
    pub fn finish_tasks(&mut self) {
        self.flush();
        let Some(w) = self.canvas.tasks.writing.take() else { return };
        self.doc.board.begin();
        if let Some(item) = self.doc.board.get(w.list) {
            let name = item.name.trim().to_string();
            if untouched(item) {
                self.doc.board.edit(|items| items.retain(|i| i.id != w.list));
                self.doc.board.selection.remove(&w.list);
            } else if let Some(tidy) = item.list().map(Tasks::without_blanks) {
                self.doc.board.edit_list(w.list, |l| *l = tidy);
                self.doc.board.edit_items(&[w.list].into(), |i| i.name.clone_from(&name));
            }
        }
        self.canvas.tasks.remeasure();
        self.end_step(w.list);
        self.canvas.tasks.remeasure();
        self.ctx.memory_mut(|m| m.surrender_focus(field()));
        self.ctx.request_repaint();
    }

    // ---------- keys ----------

    /// Keys are about what is being moved.
    fn hand_is_full(&self) -> bool {
        !matches!(self.canvas.gesture, Gesture::None | Gesture::Press { .. })
    }

    /// Take the keys that change the list. What was typed before them reaches the text first.
    pub fn write_keys(&mut self, area: Rect) {
        if self.canvas.tasks.writing.is_none() || self.chrome.takes_keys() || self.hand_is_full() {
            return;
        }
        let mut events = self.canvas.tasks.writing.as_mut().map(|w| std::mem::take(&mut w.later)).unwrap_or_default();
        self.ctx.input_mut(|i| events.extend(i.events.extract_if(.., |e| typing(e))));
        let mut field = vec![];
        while let Some(e) = events.pop_front() {
            if self.canvas.tasks.writing.is_none() {
                field.push(e); // the rest is for the board
                continue;
            }
            match self.write_key(&e, area, !field.is_empty()) {
                Taken::Used => {}
                Taken::Passed => field.push(e),
                Taken::Wait => {
                    events.push_front(e);
                    break;
                }
            }
        }
        if let Some(w) = &mut self.canvas.tasks.writing
            && !events.is_empty()
        {
            w.later = events;
            self.ctx.request_repaint();
        }
        self.ctx.input_mut(|i| i.events.extend(field));
    }
    /// Text that came in the same frame as the key that started the writing.
    pub fn write_later(&mut self, mut events: VecDeque<Event>) {
        if matches!(events.front(), Some(Event::Text(_))) {
            events.pop_front(); // the letter of that key
        }
        let (list, event) = (&mut self.canvas.tasks.writing, &mut self.canvas.calendars.writing);
        if let Some(later) = list.as_mut().map(|w| &mut w.later).or(event.as_mut().map(|w| &mut w.later)) {
            later.extend(events.into_iter().filter(typing));
            self.ctx.request_repaint();
        }
    }

    fn write_key(&mut self, e: &Event, area: Rect, after_text: bool) -> Taken {
        let Some(w) = &self.canvas.tasks.writing else { return Taken::Passed };
        let (list, task) = (w.list, w.task);
        if let Event::Paste(text) = e {
            let plain = !text.trim_end().contains('\n') && lines(text).first().is_none_or(|l| l.text == text.trim());
            if plain && !text.contains('\n') {
                return Taken::Passed;
            }
            if after_text {
                return Taken::Wait;
            }
            self.paste_tasks(area, list, task, lines(text));
            return Taken::Used;
        }
        let Event::Key { key, modifiers: m, .. } = e else { return Taken::Passed };
        let ctrl = m.command || m.ctrl;
        let sideways = m.shift || ctrl;
        let ours = match key {
            Key::Escape | Key::Enter | Key::Tab => true,
            Key::Z | Key::Y => ctrl && !m.alt,
            Key::Backspace => !ctrl && !m.alt,
            Key::ArrowUp | Key::ArrowDown => m.alt || !sideways,
            _ => false,
        };
        if !ours {
            return Taken::Passed;
        }
        if after_text {
            return Taken::Wait;
        }
        let Some(item) = self.doc.board.get(list) else { return Taken::Passed };
        let (Some(l), Some(text)) = (item.list(), self.text_in(list, task)) else { return Taken::Passed };
        let marked = self.marked().unwrap_or_else(|| CCursorRange::one(CCursor::new(0)));
        let range = marked.as_sorted_char_range();
        let (from, to) = (range.start.0, range.end.0);
        let at = marked.primary.index.0;
        let n = l.at(task);
        let shown: Vec<TaskId> = self.card(item, l).rows.iter().map(|r| r.id).collect();
        let place = shown.iter().position(|t| *t == task);
        let last = |n: usize| shown.get(n).copied();
        match key {
            Key::Escape => self.finish_tasks(),
            Key::Z => self.undo_writing(area, m.shift),
            Key::Y => {}
            Key::Enter if ctrl => {
                if task != NAME {
                    self.tick(list, task);
                }
            }
            Key::Enter => {
                let Some(n) = n else {
                    // from the name to the first task
                    if let Some(first) = l.tasks.first().filter(|t| t.blank()).map(|t| t.id) {
                        self.write_task(area, list, first, Caret::At(0));
                    } else {
                        self.change(area, list, |l| (l.split(NAME, 0), 0));
                    }
                    return Taken::Used;
                };
                let sub = l.tasks[n].sub;
                if text.trim().is_empty() && l.parts(n).1 == 0 {
                    if sub {
                        self.change(area, list, |l| {
                            l.indent(task, false);
                            (task, 0)
                        });
                    } else {
                        self.finish_tasks();
                    }
                    return Taken::Used;
                }
                self.change(area, list, |l| {
                    if from < to
                        && let Some(t) = l.get_mut(task)
                    {
                        t.text = cut(&text, from).0 + &cut(&text, to).1;
                    }
                    (l.split(task, from), 0)
                });
            }
            Key::Tab => {
                if n.is_some_and(|n| n > 0 && l.tasks[n].sub == m.shift) {
                    self.change(area, list, |l| {
                        l.indent(task, !m.shift);
                        (task, at)
                    });
                }
            }
            Key::Backspace => {
                let Some(n) = n.filter(|_| from == 0 && to == 0) else { return Taken::Passed };
                if l.tasks[n].sub {
                    self.change(area, list, |l| {
                        l.indent(task, false);
                        (task, 0)
                    });
                } else if let Some(above) = place.and_then(|p| p.checked_sub(1)).and_then(last) {
                    self.change(area, list, |l| (above, l.join(task, above)));
                } else if text.is_empty() {
                    let end = item.name.chars().count();
                    self.change(area, list, |l| {
                        l.tasks.remove(n);
                        l.tidy();
                        (NAME, end)
                    });
                }
            }
            Key::ArrowUp | Key::ArrowDown if m.alt => {
                if task != NAME && !ctrl && !m.shift {
                    let up = *key == Key::ArrowUp;
                    self.change(area, list, |l| {
                        l.shift(task, up);
                        (task, at)
                    });
                }
            }
            Key::ArrowUp | Key::ArrowDown => {
                let Some(galley) = self.canvas.tasks.writing.as_ref().and_then(|w| w.galley.clone()) else { return Taken::Wait };
                let line = galley.layout_from_cursor(marked.primary).row;
                let next = if *key == Key::ArrowUp {
                    if line > 0 {
                        return Taken::Passed;
                    }
                    if task == NAME { None } else { Some(place.and_then(|p| p.checked_sub(1)).and_then(last).unwrap_or(NAME)) }
                } else {
                    if line + 1 < galley.rows.len() {
                        return Taken::Passed;
                    }
                    last(place.map_or(0, |p| p + 1))
                };
                if let Some(next) = next {
                    self.write_task(area, list, next, Caret::At(at));
                }
            }
            _ => return Taken::Passed,
        }
        Taken::Used
    }
    /// A step that ends in this task, after this many letters.
    fn change(&mut self, area: Rect, list: ItemId, change: impl FnOnce(&mut Tasks) -> (TaskId, usize)) {
        self.next_step(list);
        if let Some((task, at)) = self.doc.board.edit_list(list, change) {
            self.write_task(area, list, task, Caret::At(at));
        }
    }
    fn paste_tasks(&mut self, area: Rect, list: ItemId, task: TaskId, mut new: Vec<super::Pasted>) {
        if new.is_empty() {
            return;
        }
        let Some(text) = self.text_in(list, task) else { return };
        let range = self.marked().map_or(0..0, |r| {
            let r = r.as_sorted_char_range();
            r.start.0..r.end.0
        });
        let (head, tail) = (cut(&text, range.start).0, cut(&text, range.end).1);
        if task != NAME {
            self.change(area, list, |l| {
                if let Some(t) = l.get_mut(task) {
                    t.text = head + &tail;
                }
                l.paste(task, range.start, new)
            });
            return;
        }
        // the first line is part of the name, the others are tasks at the top
        self.next_step(list);
        let name = head + &new.remove(0).text;
        let end = name.chars().count();
        self.doc.board.edit_items(&[list].into(), |i| i.name = name.clone() + &tail);
        if new.is_empty() {
            self.write_task(area, list, NAME, Caret::At(end));
            return;
        }
        if let Some((task, at)) = self.doc.board.edit_list(list, |l| {
            let first = l.split(NAME, 0);
            l.paste(first, 0, new)
        }) {
            self.write_task(area, list, task, Caret::At(at));
        }
    }
    /// A step back or on without leaving the list.
    fn undo_writing(&mut self, area: Rect, redo: bool) {
        let Some((list, task)) = self.canvas.tasks.writing.as_ref().map(|w| (w.list, w.task)) else { return };
        self.end_step(list);
        let before = self.doc.board.get(list).and_then(Item::list).cloned().unwrap_or_default();
        let done = if redo { self.doc.board.redo() } else { self.doc.board.undo() };
        if !done {
            self.say(if redo { "Nothing to redo" } else { "Nothing to undo" });
        }
        let Some(l) = self.doc.board.get(list).and_then(Item::list) else {
            self.canvas.tasks.writing = None;
            self.ctx.memory_mut(|m| m.surrender_focus(field()));
            return;
        };
        // one looks at what came back
        let changed = l.tasks.iter().rev().find(|t| before.get(t.id).is_none_or(|b| b.text != t.text)).map(|t| t.id);
        let task = changed.or(l.get(task).map(|t| t.id)).unwrap_or_else(|| l.tasks.last().map_or(NAME, |t| t.id));
        self.write_task(area, list, task, Caret::End);
    }

    // ---------- the text field ----------

    /// The pointer is on what is being written.
    pub fn over_task_text(&self, p: Pos2) -> bool {
        self.canvas.tasks.writing.is_some() && self.ctx.layer_id_at(p) == Some(layer())
    }
    /// After everything else is drawn.
    pub fn task_editor(&mut self, area: Rect) {
        let Some(w) = &self.canvas.tasks.writing else { return };
        let (list, task, clicked) = (w.list, w.task, w.clicked);
        let (Some(item), Some(old)) = (self.doc.board.get(list).cloned(), self.text_in(list, task)) else {
            self.finish_tasks();
            return;
        };
        let face = self.face(area, &item);
        // it lies on another canvas now, or can't be read any more
        if item.group != self.doc.board.at() || !self.unit_shown(Unit::Item(list)) || !self.doc.board.is_selected(list) || face.far() && !self.view.moving() {
            self.finish_tasks();
            return;
        }
        // the letters are drawn on the card while something else has the keys
        if self.chrome.modal() {
            return;
        }
        let Some((card, tasks)) = item.list().map(|l| (self.card(&item, l), l)) else { return };
        let Some(at) = card.text_of(task) else { return };
        let t = self.tokens();
        let done = tasks.get(task).is_some_and(|t| t.done);
        let letters = letters_of(task);
        let colour = if done { t.muted } else { t.text };
        let mut text = old.clone();
        let wide = at.width() * face.k;
        let mut lay = |ui: &Ui, text: &dyn TextBuffer, _: f32| ui.fonts_mut(|f| f.layout_job(letters.job(text.as_str(), face.k, colour, done, wide)));
        let hint = RichText::new(if task == NAME { NAMELESS } else { NEW_TASK })
            .font(letters.job("", face.k, colour, false, wide).sections.first().map(|s| s.format.font_id.clone()).unwrap_or_default());
        if self.hand_is_full() {
            self.ctx.input_mut(|i| i.events.retain(|e| !typing(e)));
        }
        self.ctx.memory_mut(|m| m.request_focus(field()));
        let shown = egui::Area::new(layer().id).order(layer().order).fixed_pos(face.at(at.min)).constrain(false).show(&self.ctx, |ui| {
            ui.set_clip_rect(area);
            ui.set_max_width(wide);
            TextEdit::multiline(&mut text)
                .id(field())
                .layouter(&mut lay)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_width(wide)
                .desired_rows(1)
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
        let lines = out.galley.rows.len().max(1);
        if let Some(w) = &mut self.canvas.tasks.writing {
            if w.lines != lines {
                w.lines = lines;
                self.canvas.tasks.remeasure();
                self.ctx.request_repaint();
            } else {
                w.lines = lines;
            }
        }
        if let Some(w) = &mut self.canvas.tasks.writing {
            (w.clicked, w.galley) = (None, Some(out.galley));
        }
        let text = text.replace(['\n', '\r'], " ");
        if text != old {
            self.set_text(list, task, text);
            self.ctx.request_repaint();
        }
    }
}

/// Pixels for one unit of a card, when all of it would fit with `fits`. A long list is not seen whole.
fn readable(fits: f32) -> f32 {
    fits.clamp(READABLE / letters_of(NAME + 1).size, CLOSEST)
}

/// Nobody has written anything in it yet, a list or a note.
pub fn untouched(item: &Item) -> bool {
    item.list().is_some_and(|l| l.untouched(&item.name)) || item.words().is_some_and(|w| w.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_still_large_enough_to_write_in() {
        assert!(readable(0.1) * letters_of(1).size >= READABLE);
        assert_eq!(readable(1.0), 1.0);
        assert_eq!(readable(9.0), CLOSEST);
    }
}
