//! Calendars: a card on the board with a month, what happens in it, and photos in its days. Here is what a calendar is
//! and what can be done to it; how it looks is in `month`, what the mouse does in `hand` and the writing in `write`.
//! Its name is the name of the item.

mod check;
pub mod days;
mod hand;
mod month;
mod write;
pub use hand::Hand;
pub use month::{LEAST_WIDE, MOST_WIDE, Spot};

use crate::tasks::Link;
use days::Day;
use serde::{Deserialize, Serialize};

/// What a calendar without a name is called.
pub const NAMELESS: &str = "Calendar";

/// The number of an event in its calendar, from 1. The name of the calendar is written like an event, as number 0.
pub type EntryId = u32;
pub const NAME: EntryId = 0;

/// Something on one day or several. Called an event in the app.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: EntryId,
    pub text: String,
    /// The first and the last day, see `days`.
    pub from: Day,
    pub to: Day,
    /// The photo that fills its first day.
    #[serde(default)]
    pub picture: Option<Link>,
}
impl Entry {
    pub fn blank(&self) -> bool {
        self.text.trim().is_empty()
    }
    fn label(&self) -> &str {
        if self.blank() { "Photo" } else { self.text.trim() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Calendar {
    pub entries: Vec<Entry>,
}

/// An end of an event.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    From,
    To,
}

impl Calendar {
    pub fn get(&self, id: EntryId) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }
    pub fn get_mut(&mut self, id: EntryId) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }
    pub fn add(&mut self, day: Day, picture: Option<Link>) -> EntryId {
        let id = self.entries.iter().map(|e| e.id).max().unwrap_or(NAME).saturating_add(1);
        self.entries.push(Entry { id, from: day, to: day, picture, ..Default::default() });
        id
    }
    pub fn remove(&mut self, id: EntryId) {
        self.entries.retain(|e| e.id != id);
    }
    /// The first ones first, and of those that start together the longest.
    pub fn in_order(&self) -> Vec<&Entry> {
        let mut all: Vec<&Entry> = self.entries.iter().collect();
        all.sort_by_key(|e| (e.from, std::cmp::Reverse(e.to), e.id));
        all
    }
    pub fn shift(&mut self, id: EntryId, by: Day) {
        if let Some(e) = self.get_mut(id) {
            (e.from, e.to) = (e.from.saturating_add(by), e.to.saturating_add(by));
        }
    }
    /// An end goes to this day, but never past the other one.
    pub fn stretch(&mut self, id: EntryId, end: End, to: Day) {
        if let Some(e) = self.get_mut(id) {
            match end {
                End::From => e.from = to.min(e.to),
                End::To => e.to = to.max(e.from),
            }
        }
    }
    /// Show a photo on a day. What starts there and has no photo gets it, else it is an event of its own.
    pub fn show(&mut self, day: Day, on: Option<EntryId>, picture: Link) {
        if self.entries.iter().any(|e| e.from == day && e.picture.as_ref() == Some(&picture)) {
            return;
        }
        let free = |e: &Entry| e.picture.is_none() && !e.blank();
        let there = on.filter(|id| self.get(*id).is_some_and(free)).or_else(|| self.entries.iter().find(|e| e.from == day && free(e)).map(|e| e.id));
        match there.and_then(|id| self.get_mut(id)) {
            Some(e) => e.picture = Some(picture),
            None => {
                self.add(day, Some(picture));
            }
        }
    }
    /// Take the photo off an event. One that was nothing but the photo goes.
    pub fn unlink(&mut self, id: EntryId) {
        if let Some(e) = self.get_mut(id) {
            e.picture = None;
        }
        self.drop_blanks();
    }
    /// Without what nobody wrote anything in, or put a photo in.
    pub fn drop_blanks(&mut self) {
        self.entries.retain(|e| !e.blank() || e.picture.is_some());
        for e in &mut self.entries {
            if e.text.trim() != e.text {
                e.text = e.text.trim().into();
            }
        }
    }
    /// For other programs.
    pub fn as_text(&self, name: &str) -> String {
        let name = Some(name.trim()).filter(|n| !n.is_empty()).map(str::to_string);
        let line = |e: &&Entry| format!("{}: {}", days::span(e.from, e.to), e.label());
        name.into_iter().chain(self.in_order().iter().filter(|e| !e.blank() || e.picture.is_some()).map(line)).collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(item: u64) -> Link {
        Link { item, hash: "x".into() }
    }
    fn with(what: &[(&str, Day, Day)]) -> Calendar {
        let mut c = Calendar::default();
        for (text, from, to) in what {
            let id = c.add(*from, None);
            let e = c.get_mut(id).unwrap();
            (e.text, e.to) = ((*text).into(), *to);
        }
        c
    }

    #[test]
    fn a_photo_joins_the_words_of_its_day() {
        let mut c = with(&[("Shoot", 5, 6)]);
        c.show(5, None, photo(1));
        assert_eq!(c.entries.len(), 1);
        c.show(5, None, photo(1));
        assert_eq!(c.entries.len(), 1, "the same photo again changes nothing");
        c.show(5, None, photo(2));
        c.show(6, None, photo(3));
        assert_eq!(c.entries.iter().map(|e| (e.text.as_str(), e.from)).collect::<Vec<_>>(), [("Shoot", 5), ("", 5), ("", 6)]);
        c.unlink(1);
        c.unlink(2);
        assert_eq!(c.entries.iter().map(|e| e.id).collect::<Vec<_>>(), [1, 3], "words stay, and what was only a photo goes");
        c.show(6, Some(1), photo(4));
        assert_eq!(c.get(1).unwrap().picture, Some(photo(4)), "dropped on a later day of an event it is still about that");
    }

    #[test]
    fn a_calendar_gets_wider_and_not_higher_or_stretched() {
        use crate::transform::Axis;
        let i = crate::board::Item { content: crate::board::Content::Calendar(Calendar::default()), w: 620.0, ..crate::board::test_item(1, 0.0, 0.0) };
        let room = i.reshapes(Axis::X).unwrap();
        assert!((room.start() * i.w - LEAST_WIDE).abs() < 0.1 && (room.end() * i.w - MOST_WIDE).abs() < 0.1);
        assert!(i.grows() && i.reshapes(Axis::Y).is_none());
    }

    #[test]
    fn events_move_and_stretch_and_never_turn_around() {
        let mut c = with(&[("a", 3, 5)]);
        c.shift(1, -2);
        c.stretch(1, End::From, 9);
        assert_eq!((c.entries[0].from, c.entries[0].to), (3, 3));
        c.stretch(1, End::To, 8);
        c.stretch(1, End::To, 0);
        assert_eq!((c.entries[0].from, c.entries[0].to), (3, 3));
    }

    #[test]
    fn as_text_in_the_order_of_the_days() {
        let d = days::on(2026, 12, 28);
        let mut c = with(&[("Shoot", d + 8, d + 9), ("Scout ", d, d), ("Collect", d, d + 2), (" ", d, d)]);
        c.drop_blanks();
        c.show(d + 1, None, photo(1));
        assert_eq!(c.as_text("Shoes "), "Shoes\n28–30 Dec: Collect\n28 Dec: Scout\n29 Dec: Photo\n5–6 Jan: Shoot");
        let all = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Calendar>(&all).unwrap(), c);
    }
}
