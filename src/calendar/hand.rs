//! What the mouse and the menu do with calendars.
//!
//! As with a task list, a calendar has to be selected on its own before a press does something with what is in it. Only
//! turning the page always works, and photos can always be dropped on a day.

use super::days::{self, Day};
use super::month::{Spot, WIDE};
use super::write::Writing;
use super::{Calendar, End, Entry, EntryId, NAME};
use crate::app::App;
use crate::board::{Content, GAP, Item, ItemId};
use crate::canvas::Gesture;
use crate::folderview::Frame;
use crate::keymap::Action;
use crate::letters::Face;
use crate::tasks::{Caret, Link};
use crate::theme;
use crate::transform::Transform;
use egui::{CursorIcon, Painter, PointerButton, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use std::collections::HashMap;

/// What is going on with the calendars.
#[derive(Default)]
pub struct Hand {
    pub writing: Option<Writing>,
    /// A day in the month that each one shows. Not here: the month we are in.
    months: HashMap<ItemId, Day>,
    /// The first day of the month that each one showed when its height was last worked out.
    fitted: HashMap<ItemId, Day>,
    today: Day,
    /// The calendar used last.
    lately: Option<ItemId>,
    /// What the menu was opened on.
    menu: Option<(ItemId, Spot, Option<Day>)>,
    pointed: Option<(ItemId, Spot)>,
    moved: Option<Moved>,
    /// The picture that is aimed at or pointed out.
    aim: Option<ItemId>,
    /// Letting go now shows what is dragged on this day.
    drop: Option<Drop>,
}
/// An event that is dragged, or one end of it.
struct Moved {
    calendar: ItemId,
    end: Option<End>,
    /// The day it was taken hold of.
    held: Day,
    was: Entry,
}
#[derive(Clone, Copy)]
pub struct Drop {
    calendar: ItemId,
    day: Day,
    on: Option<EntryId>,
}

impl Hand {
    pub fn written(&self, calendar: ItemId) -> Option<EntryId> {
        self.writing.as_ref().filter(|w| w.calendar == calendar).map(|w| w.entry)
    }
    pub fn month(&self, calendar: ItemId) -> Day {
        self.months.get(&calendar).copied().unwrap_or_else(days::today)
    }
    pub fn pointed(&self, calendar: ItemId) -> Option<Spot> {
        self.pointed.filter(|p| p.0 == calendar).map(|p| p.1)
    }
    /// The pointer is on something in a calendar that is pressed.
    pub fn on_control(&self) -> bool {
        self.pointed.is_some_and(|p| p.1.control())
    }
    /// It shows the month it showed the last time this was asked. Turning the page moves nothing on the board.
    pub fn same_page(&mut self, calendar: ItemId) -> bool {
        let page = days::month(self.month(calendar), 0);
        self.fitted.insert(calendar, page) == Some(page)
    }
    pub fn forget_day(&mut self) {
        self.drop = None;
    }
    /// The event that is dragged.
    pub fn held(&self, calendar: ItemId) -> Option<EntryId> {
        self.moved.as_ref().filter(|m| m.calendar == calendar).map(|m| m.was.id)
    }
    /// The day something is about to be dropped on.
    pub fn aimed_day(&self, calendar: ItemId) -> Option<Day> {
        self.drop.filter(|d| d.calendar == calendar).map(|d| d.day)
    }
    pub fn aims_at_day(&self) -> bool {
        self.drop.is_some()
    }
    /// Nothing is in the hand any more. What it was about to be dropped on, if anything.
    pub fn let_go(&mut self) -> Option<Drop> {
        (self.moved, self.aim) = (None, None);
        self.drop.take()
    }
}

impl App {
    pub fn chosen_calendar(&self) -> Option<ItemId> {
        // grouped with a list or a note, those have the keys and the menu
        let other = self.chosen_list().or(self.chosen_note());
        self.chosen_card(|i| i.calendar().is_some()).filter(|_| other.is_none())
    }
    fn calendar(&self, id: ItemId) -> Option<&Calendar> {
        self.doc.board.get(id)?.calendar()
    }
    /// What a press there would do something with.
    pub fn event_spot(&self, area: Rect, p: Pos2) -> Option<(ItemId, Spot)> {
        let item = self.doc.board.get(self.under(area, p)?.id())?;
        let calendar = item.calendar()?;
        let face = self.face(area, item);
        if face.far() {
            return None; // only a thing on the board
        }
        let spot = self.month_card(item, calendar).spot(face.on_card(p));
        Some((item.id, if spot.turns() || self.chosen(item.id) { spot } else { Spot::Card }))
    }
    /// Another month, so many further on, or the one we are in.
    fn turn(&mut self, calendar: ItemId, by: Option<i32>) {
        let hand = &mut self.canvas.calendars;
        let month = by.map_or_else(days::today, |by| days::month(hand.month(calendar), by));
        hand.months.insert(calendar, month);
        self.canvas.tasks.remeasure();
    }
    /// Turn to where this day can be seen.
    pub fn show_day(&mut self, calendar: ItemId, day: Day) {
        if !super::month::shows(self.canvas.calendars.month(calendar), day) {
            self.canvas.calendars.months.insert(calendar, day);
        }
        self.canvas.tasks.remeasure();
    }

    /// Each frame, before anything is drawn.
    pub fn watch_calendars(&mut self, area: Rect, over: bool) {
        if !self.chrome.modal() {
            self.canvas.calendars.menu = None;
        }
        let today = days::today();
        if std::mem::replace(&mut self.canvas.calendars.today, today) != today {
            self.canvas.tasks.remeasure(); // it may be another month
        }
        if !matches!(self.canvas.gesture, Gesture::None) || self.ctx.input(|i| i.pointer.button_down(PointerButton::Primary)) {
            self.canvas.calendars.pointed = None;
            return;
        }
        let at = self.ctx.pointer_latest_pos().filter(|_| over).and_then(|p| Some((p, self.event_spot(area, p)?)));
        self.canvas.calendars.pointed = at.map(|a| a.1);
        self.canvas.calendars.aim = None;
        let Some((p, (id, spot))) = at else { return };
        self.canvas.calendars.aim = spot.entry().and_then(|e| self.event_picture(id, e));
        match spot {
            Spot::End(..) => self.ctx.set_cursor_icon(CursorIcon::ResizeHorizontal),
            Spot::Name if self.grip(area, p).is_none() => self.ctx.set_cursor_icon(CursorIcon::Text),
            Spot::Event(_) => self.ctx.set_cursor_icon(CursorIcon::Text),
            _ => {}
        }
    }

    // ---------- the mouse ----------

    /// A click on a calendar. False = it was for the calendar as a thing on the board.
    pub fn click_event(&mut self, area: Rect, (id, spot): (ItemId, Spot), p: Pos2) -> bool {
        match spot {
            Spot::Earlier => self.turn(id, Some(-1)),
            Spot::Later => self.turn(id, Some(1)),
            Spot::Period => self.turn(id, None),
            Spot::Name => self.write_event(area, id, NAME, Caret::Point(p)),
            Spot::Day(day) => self.add_event(area, id, Some(day), None),
            Spot::Event(e) | Spot::End(e, _) => self.write_event(area, id, e, Caret::Point(p)),
            Spot::Photo(e) => self.write_event(area, id, e, Caret::End),
            Spot::Done => {}
            Spot::Card => return false,
        }
        true
    }
    /// A drag that starts there takes the event and not the calendar.
    pub fn lift_event(&mut self, area: Rect, (id, spot): (ItemId, Spot), p: Pos2) -> bool {
        let Some(was) = spot.entry().and_then(|e| self.calendar(id)?.get(e)).cloned() else { return false };
        let Some(item) = self.doc.board.get(id) else { return false };
        let end = if let Spot::End(_, end) = spot { Some(end) } else { None };
        let at = self.face(area, item).on_card(p);
        let held = item.calendar().and_then(|c| self.month_card(item, c).day_at(at)).unwrap_or(was.from);
        self.doc.board.begin();
        self.canvas.calendars.moved = Some(Moved { calendar: id, end, held, was });
        self.canvas.gesture = Gesture::Event;
        true
    }
    /// The event follows the pointer to another day, or onto the picture it is about.
    pub fn aim_event(&mut self, area: Rect, p: Pos2) {
        let Some(m) = &self.canvas.calendars.moved else { return };
        self.ctx.set_cursor_icon(if m.end.is_some() { CursorIcon::ResizeHorizontal } else { CursorIcon::Grabbing });
        let (id, was) = (m.calendar, m.was.clone());
        let picture = self.under(area, p).and_then(|u| self.doc.board.get(u.id())).filter(|i| m.end.is_none() && i.media().is_some()).map(|i| i.id);
        let day = self.doc.board.get(id).and_then(|i| self.month_card(i, i.calendar()?).day_at(self.face(area, i).on_card(p)));
        let mut next = Calendar { entries: vec![was.clone()] };
        match (picture, day, m.end) {
            (Some(_), ..) => {}
            // beside the days it stays where it is
            (None, None, _) => next.entries = self.calendar(id).and_then(|c| c.get(was.id)).cloned().into_iter().collect(),
            (None, Some(day), Some(end)) => next.stretch(was.id, end, day),
            (None, Some(day), None) => next.shift(was.id, day - m.held),
        }
        self.canvas.calendars.aim = picture;
        if let Some(next) = next.entries.pop()
            && self.calendar(id).and_then(|c| c.get(was.id)).is_some_and(|e| *e != next)
        {
            self.doc.board.edit_calendar(id, |c| {
                if let Some(e) = c.get_mut(was.id) {
                    *e = next;
                }
            });
        }
    }
    pub fn drop_event(&mut self) {
        if let Some(m) = &self.canvas.calendars.moved {
            let (id, entry) = (m.calendar, m.was.id);
            self.canvas.calendars.lately = Some(id);
            if let Some(link) = self.canvas.calendars.aim.and_then(|i| self.link_to(i)) {
                self.doc.board.edit_calendar(id, |c| {
                    if let Some(e) = c.get_mut(entry) {
                        e.picture = Some(link);
                    }
                });
                self.say("Linked to the photo");
            }
        }
        self.settle_gesture(true);
    }

    /// Pictures are dragged over a day of a calendar. They show on it and stay where they were.
    pub fn aim_day(&mut self, area: Rect, p: Pos2, t: &Transform) -> bool {
        self.canvas.calendars.drop = None;
        // the pins in a picture come along with it
        if t.modal || t.start.values().any(|i| i.media().is_none() && i.stands_in().is_none()) {
            return false;
        }
        let Some(item) = self.under_held(self.view.to_board(area, p)).and_then(|u| self.doc.board.get(u.id())) else { return false };
        let Some(calendar) = item.calendar() else { return false };
        let (card, at) = (self.month_card(item, calendar), self.face(area, item).on_card(p));
        self.canvas.calendars.drop = card.day_at(at).map(|day| Drop { calendar: item.id, day, on: card.event_at(at) });
        self.canvas.calendars.drop.is_some()
    }
    pub fn drop_on_day(&mut self, d: Drop) {
        let links: Vec<Link> = self.doc.board.selected().filter_map(|i| self.link_to(i.id)).collect();
        self.doc.board.edit_calendar(d.calendar, |c| {
            for link in links {
                c.show(d.day, d.on, link);
            }
        });
        self.canvas.calendars.lately = Some(d.calendar);
        self.say("The photo stays on the board too");
    }
    /// What is dragged onto a day, small at the pointer, and which day that is.
    pub fn draw_day_aim(&mut self, painter: &Painter, f: Frame<'_>) {
        if let Some(i) = self.canvas.calendars.aim {
            self.draw_aim(painter, f.area, f.t, i);
        }
        let (Some(d), Some(p)) = (self.canvas.calendars.drop, self.canvas.pointer()) else { return };
        let Some(link) = self.doc.board.selected().find_map(|i| self.link_to(i.id)) else { return };
        let picture = vec2(48.0, 36.0);
        let text = painter.layout_no_wrap(days::with_weekday(d.day), theme::medium(theme::TEXT_MD), f.t.text);
        let r = Rect::from_min_size(p + vec2(14.0, 14.0), vec2(picture.x + theme::S2 + text.size().x + theme::S3, picture.y) + vec2(theme::S1, 2.0 * theme::S1));
        painter.rect(r, theme::RADIUS_POPOVER, f.t.menu, Stroke::new(1.0, f.t.border), StrokeKind::Inside);
        let face = Face { corner: r.min + vec2(theme::S1, theme::S1), k: 1.0, rot: 0.0 };
        self.draw_small_picture(painter, f, face, Rect::from_min_size(Pos2::ZERO, picture), &link, theme::RADIUS, Stroke::NONE);
        painter.galley(pos2(face.corner.x + picture.x + theme::S2, r.center().y - text.size().y / 2.0), text, f.t.text);
    }

    // ---------- what can be done ----------

    fn event_picture(&self, calendar: ItemId, entry: EntryId) -> Option<ItemId> {
        self.picture_of(self.calendar(calendar)?.get(entry)?.picture.as_ref()).map(|i| i.id)
    }
    /// A calendar with its corner there, as large on the screen as any other.
    pub fn new_calendar(&mut self, at: Pos2) -> Item {
        self.new_card(at, Content::Calendar(Calendar::default()), WIDE)
    }
    /// A new calendar. One writes its name first.
    pub fn add_calendar(&mut self, area: Rect, at: Pos2) -> ItemId {
        self.finish_writing();
        let item = self.new_calendar(at);
        let id = item.id;
        self.doc.board.begin();
        self.doc.board.add(vec![item], vec![]);
        self.doc.board.commit(); // it is something also without a name
        self.write_event(area, id, NAME, Caret::End);
        id
    }
    /// A new event, on that day, or else today, or the first of the month that is shown.
    pub fn add_event(&mut self, area: Rect, calendar: ItemId, day: Option<Day>, picture: Option<Link>) {
        self.finish_writing();
        let (month, today) = (self.canvas.calendars.month(calendar), days::today());
        let first = days::month(month, 0);
        let day = day.unwrap_or(if (first..days::month(month, 1)).contains(&today) { today } else { first });
        self.doc.board.begin();
        if let Some(entry) = self.doc.board.edit_calendar(calendar, |c| c.add(day, picture)) {
            self.write_event(area, calendar, entry, Caret::End);
        }
    }
    /// An event about a picture: in the calendar that was used last, else the nearest one, else a new one beside it.
    fn event_about(&mut self, area: Rect) {
        let Some(picture) = self.doc.board.selected().find(|i| i.media().is_some()).cloned() else { return };
        let link = self.link_to(picture.id);
        let calendar = self.nearest(&picture, self.canvas.calendars.lately, |i| i.calendar().is_some()).unwrap_or_else(|| {
            let b = picture.bounds();
            self.add_calendar(area, pos2(b.max.x + GAP, b.min.y))
        });
        self.add_event(area, calendar, None, link);
    }
    pub fn calendar_used(&mut self, calendar: ItemId) {
        self.canvas.calendars.lately = Some(calendar);
    }

    /// Remember what the menu is opened on.
    pub fn menu_on_event(&mut self, area: Rect, p: Pos2) {
        self.canvas.calendars.menu = self.event_spot(area, p).map(|(id, spot)| {
            let day = self.doc.board.get(id).and_then(|i| self.month_card(i, i.calendar()?).day_at(self.face(area, i).on_card(p)));
            (id, spot, day)
        });
    }
    /// The event the menu is about.
    pub fn menu_event(&self) -> Option<(ItemId, &Entry)> {
        let (id, spot, _) = self.canvas.calendars.menu.filter(|m| self.chosen(m.0))?;
        Some((id, self.calendar(id)?.get(spot.entry()?)?))
    }
    pub fn menu_event_has_picture(&self) -> bool {
        self.menu_event().is_some_and(|(_, e)| self.picture_of(e.picture.as_ref()).is_some())
    }
    pub fn run_calendar(&mut self, a: Action, area: Rect) {
        match a {
            Action::AddCalendar => {
                let at = self.spot_for_new(area);
                self.add_calendar(area, at);
                return;
            }
            Action::EventAbout => return self.event_about(area),
            _ => {}
        }
        let Some(id) = self.chosen_calendar() else { return };
        match a {
            Action::AddTask => {
                let day = self.canvas.calendars.menu.and_then(|m| m.2);
                return self.add_event(area, id, day, None);
            }
            Action::Today => return self.turn(id, None),
            _ => {}
        }
        let Some(entry) = self.menu_event().map(|e| e.1.id) else {
            self.say("Right-click an event in the calendar");
            return;
        };
        match a {
            Action::WriteEvent => self.write_event(area, id, entry, Caret::End),
            Action::GoToPicture => {
                if let Some(picture) = self.event_picture(id, entry) {
                    self.go_to_picture(area, picture);
                }
            }
            Action::UnlinkPicture => {
                self.doc.board.edit_calendar(id, |c| c.unlink(entry));
            }
            Action::RemoveEvent => {
                self.doc.board.edit_calendar(id, |c| c.remove(entry));
            }
            _ => {}
        }
    }
}
