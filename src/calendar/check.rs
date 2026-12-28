//! The part of `--check` that is about calendars: what a hand and a keyboard would do with one, and what came of it.

use super::days::{self, Day};
use super::{Calendar, Entry, EntryId, Spot};
use crate::app::App;
use crate::bench::Bench;
use crate::board::{Item, MediaKind};
use crate::camera::View;
use crate::keymap::Action;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, vec2};

const NAME: &str = "Shoe campaign";

impl App {
    /// Something in the first calendar, where it is on the screen.
    fn on_calendar(&self, area: Rect, find: impl Fn(&super::month::Month) -> Option<Pos2>) -> Pos2 {
        let at = self.first_calendar().and_then(|(i, c)| Some(self.face(area, i).at(find(&self.month_card(i, c))?)));
        at.unwrap_or_default()
    }
    fn first_calendar(&self) -> Option<(&Item, &Calendar)> {
        self.doc.board.items().iter().find_map(|i| Some((&**i, i.calendar()?)))
    }
    pub fn calendar_text(&self) -> String {
        self.first_calendar().map(|(i, c)| c.as_text(&i.name)).unwrap_or_default()
    }
    fn day_on_screen(&self, area: Rect, day: Day) -> Pos2 {
        self.on_calendar(area, |m| m.cells.iter().find(|c| c.day == day).map(|c| c.rect.center_top() + vec2(8.0, 14.0)))
    }
    fn event_on_screen(&self, area: Rect, entry: EntryId, across: f32) -> Pos2 {
        self.on_calendar(area, |m| m.bars.iter().find(|b| b.entry == entry).map(|b| b.rect.left_center() + vec2(b.rect.width() * across, 0.0)))
    }
    fn spot_on_screen(&self, area: Rect, spot: Spot) -> Pos2 {
        let find = |m: &super::month::Month| (0..m.size.x as usize).map(|x| Pos2::new(x as f32 + 0.5, 22.0)).find(|p| m.spot(*p) == spot).map(|p| p + vec2(8.0, 0.0));
        self.on_calendar(area, find)
    }
    fn photo_beside(&self) -> Option<&Item> {
        let to = self.first_calendar()?.0.centre();
        let photo = |i: &Item| self.doc.media(i).is_some_and(|m| m.kind == MediaKind::Image) && self.under_point(i.centre()).is_some_and(|u| u.id() == i.id);
        self.doc.board.items().iter().map(|i| &**i).filter(|i| photo(i)).min_by(|a, b| (a.centre() - to).length().total_cmp(&(b.centre() - to).length()))
    }

    /// The next step, when the one before is done. True when there are no more.
    pub fn check_calendar(&mut self, b: &mut Bench, area: Rect, t: f32) -> bool {
        if !b.events.is_empty() || t < 0.5 || self.view.moving() {
            return false;
        }
        // a week that lies in this month whatever the day is
        let day = days::monday(days::month(days::today(), 0)) + 7;
        let click = |b: &mut Bench, at: Pos2, button| b.drag([at].into_iter(), button, Modifiers::NONE);
        let write = |b: &mut Bench, text: &str| b.events.extend(text.chars().map(|c| Event::Text(c.into())));
        let entry = |app: &Self, id: EntryId| app.first_calendar().and_then(|(_, c)| c.get(id).cloned()).unwrap_or_default();
        let is = |e: &Entry, text: &str, from: Day, to: Day| (e.text.as_str(), e.from, e.to) == (text, from, to);
        let id = self.first_calendar().map_or(0, |c| c.0.id);
        match b.calendar {
            0 => {
                // one that was left open the last time would lie over the calendar
                if self.panel_takes(area) > 0.0 {
                    self.run(Action::Panel, area);
                    b.again(); // the board gets its room when the panel is gone
                    return false;
                }
                let all = self.doc.board.bounds().unwrap_or(area);
                let room = Rect::from_min_max(all.min, all.max + vec2(all.width() * 1.6, 0.0));
                self.view.set(View::fit(area, room));
                let at = self.view.to_screen(area, all.right_top()) + vec2(20.0, 0.0);
                b.key(Key::Escape, Modifiers::NONE);
                let at = Pos2::new(at.x.min(area.max.x - 660.0), at.y.max(60.0));
                b.events.push_back(Event::PointerMoved(area.center()));
                b.key(Key::A, Modifiers::SHIFT);
                (0..5).for_each(|_| b.key(Key::ArrowDown, Modifiers::NONE));
                b.key(Key::Enter, Modifiers::NONE);
                click(b, at, PointerButton::Primary);
                write(b, NAME);
                b.key(Key::Enter, Modifiers::NONE);
            }
            1 => {
                b.expect(self.calendar_text() == NAME && self.written_in().is_none(), "a calendar from the menu, with its name");
                click(b, self.day_on_screen(area, day), PointerButton::Primary);
                write(b, "Collect references");
                b.key(Key::Enter, Modifiers::NONE);
            }
            2 => {
                b.expect(is(&entry(self, 1), "Collect references", day, day), "a click on a day writes an event there");
                b.drag(
                    [self.event_on_screen(area, 1, 0.5), self.day_on_screen(area, day + 4), self.day_on_screen(area, day + 8)].into_iter(),
                    PointerButton::Primary,
                    Modifiers::NONE,
                );
            }
            3 => {
                b.expect(is(&entry(self, 1), "Collect references", day + 8, day + 8), "an event is dragged to another day");
                b.drag(
                    [self.event_on_screen(area, 1, 0.98), self.day_on_screen(area, day + 9), self.day_on_screen(area, day + 10)].into_iter(),
                    PointerButton::Primary,
                    Modifiers::NONE,
                );
            }
            4 => {
                b.expect(is(&entry(self, 1), "Collect references", day + 8, day + 10), "and made longer by its end");
                b.key(Key::Enter, Modifiers::NONE);
                write(b, "Shoot");
                b.key(Key::ArrowDown, Modifiers::ALT);
                b.key(Key::ArrowRight, Modifiers::ALT | Modifiers::SHIFT);
                write(b, " in Oslo");
                b.key(Key::Enter, Modifiers::NONE);
            }
            5 => {
                let today = days::today();
                b.expect(is(&entry(self, 2), "Shoot in Oslo", today + 7, today + 8), "Enter makes one today, and Alt and the arrows move and stretch it");
                b.key(Key::Z, Modifiers::CTRL);
            }
            6 => {
                b.expect(entry(self, 2).id == 0 && entry(self, 1).id == 1, "all of that is one step back");
                click(b, self.spot_on_screen(area, Spot::Period), PointerButton::Primary);
                // beside everything, then a page on without the calendar being selected
                b.key(Key::Escape, Modifiers::NONE);
            }
            7 => click(b, self.spot_on_screen(area, Spot::Later), PointerButton::Primary),
            8 => {
                let shown = self.canvas.calendars.month(id);
                b.expect(days::month(shown, 0) == days::month(days::today(), 1) && !self.doc.board.is_selected(id), "the page turns also when the calendar is not selected");
                click(b, self.spot_on_screen(area, Spot::Period), PointerButton::Primary);
            }
            9 => {
                let Some(photo) = self.photo_beside() else { return true };
                b.photo = Some((photo.id, photo.centre()));
                let from = self.view.to_screen(area, photo.centre());
                b.drag([from, from + vec2(20.0, 0.0), self.day_on_screen(area, day + 2)].into_iter(), PointerButton::Primary, Modifiers::NONE);
            }
            10 => {
                let e = entry(self, 2);
                let same = b.photo.is_some_and(|(id, at)| self.doc.board.get(id).is_some_and(|i| i.centre() == at) && e.picture.as_ref().is_some_and(|l| l.item == id));
                b.expect(same && e.from == day + 2 && e.blank(), "a photo dropped on a day shows there and stays where it was");
                self.doc.board.select(Some(id), false);
                let photo = b.photo.map_or(Pos2::ZERO, |p| self.view.to_screen(area, p.1));
                b.drag([self.event_on_screen(area, 1, 0.5), self.day_on_screen(area, day + 11), photo].into_iter(), PointerButton::Primary, Modifiers::NONE);
            }
            11 => {
                let e = entry(self, 1);
                b.expect(
                    is(&e, "Collect references", day + 8, day + 10) && e.picture.map(|l| l.item) == b.photo.map(|p| p.0),
                    "an event dropped on a photo is linked to it and stays on its days",
                );
                click(b, self.day_on_screen(area, day + 3), PointerButton::Primary);
                b.key(Key::Escape, Modifiers::NONE);
            }
            12 => {
                b.expect(self.first_calendar().is_some_and(|(_, c)| c.entries.len() == 2), "a day nobody wrote anything on stays empty");
                click(b, self.event_on_screen(area, 1, 0.5), PointerButton::Primary);
                b.key(Key::A, Modifiers::CTRL);
                b.key(Key::Backspace, Modifiers::NONE);
                b.key(Key::Z, Modifiers::CTRL);
            }
            13 => {
                b.expect(entry(self, 1).text == "Collect references" && self.written_in() == Some(id), "a step back while writing brings the words back, and one goes on writing");
                b.key(Key::Escape, Modifiers::NONE);
                let from = self.event_on_screen(area, 1, 0.5);
                b.events.push_back(Event::PointerMoved(from));
                b.events.push_back(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                b.events.push_back(Event::PointerMoved(from + vec2(20.0, 0.0)));
                b.events.push_back(Event::PointerMoved(self.day_on_screen(area, day + 1)));
                b.key(Key::Escape, Modifiers::NONE);
                b.events.push_back(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            }
            14 => {
                b.expect(entry(self, 1).from == day + 8, "Esc gives a drag up");
                let at = self.day_on_screen(area, day + 5);
                click(b, at, PointerButton::Primary);
                click(b, at, PointerButton::Primary);
                write(b, "Twice");
                b.key(Key::Enter, Modifiers::NONE);
            }
            15 => {
                b.expect(self.calendar_text().contains("Twice"), "a double click on a day writes there too");
                b.key(Key::Z, Modifiers::CTRL);
            }
            16 => {
                click(b, self.event_on_screen(area, 1, 0.5), PointerButton::Secondary);
            }
            17 => b.picture(&self.ctx, "13-calendar-menu"),
            18 => {
                self.chrome.close();
                self.run(Action::Theme, area);
                click(b, self.day_on_screen(area, day + 9), PointerButton::Primary);
                write(b, "Fitting");
            }
            19 => b.picture(&self.ctx, "14-calendar-light"),
            20 => {
                self.run(Action::Theme, area);
                b.key(Key::Escape, Modifiers::NONE);
            }
            21 => b.picture(&self.ctx, "15-calendar"),
            22 => {
                let mut far = self.view.target();
                far.zoom *= 0.35;
                self.view.set(far);
                self.doc.board.select(None, false);
            }
            23 => b.picture(&self.ctx, "16-calendar-far"),
            _ => {
                b.written = self.calendar_text();
                b.say(format!("the calendar: {:?}", b.written));
                return true;
            }
        }
        b.calendar += 1;
        b.again();
        false
    }
}
