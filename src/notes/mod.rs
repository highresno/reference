//! Notes on the board, of four kinds: a card with a title and text, a sticky whose letters fill the paper, letters
//! without a card, and a pin that stands on a spot in a picture. Here is what they are; how they look is in `look`,
//! pins are in `pins`, the writing is in `write` and what the mouse and the menus do in `hand`.

mod hand;
mod look;
mod pins;
mod write;
pub use hand::kind_of;
pub use write::Writing;

use crate::board::{Content, Item, ItemId};
use crate::transform::Axis;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Card,
    Sticky,
    Text,
    Pin,
}

/// The colour of a sticky. `Tokens::papers` has them in this order.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Paper {
    #[default]
    Yellow,
    Rose,
    Green,
    Blue,
    Violet,
}
impl Paper {
    pub const ALL: [(Self, &str); 5] = [(Self::Yellow, "Yellow"), (Self::Rose, "Rose"), (Self::Green, "Green"), (Self::Blue, "Blue"), (Self::Violet, "Violet")];
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sticky {
    pub text: String,
    #[serde(default)]
    pub paper: Paper,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub text: String,
    /// The width was set by hand. Until then it is as wide as what is written.
    #[serde(default)]
    pub wide: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub text: String,
    /// The picture it stands in, 0 = free on the board.
    #[serde(default)]
    pub on: ItemId,
    /// Where in that picture, 0..1, also what is cropped away.
    #[serde(default)]
    pub at: [f32; 2],
}

/// What a note is called in search and in messages.
pub fn name_of(text: &str) -> String {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Note");
    first.chars().take(40).collect()
}
/// The title of a card, and the text below it when there is any.
pub fn parts(text: &str) -> (&str, Option<&str>) {
    text.split_once('\n').map_or((text, None), |(title, rest)| (title, Some(rest)))
}

impl Kind {
    pub fn with(self, text: String, paper: Paper) -> Content {
        match self {
            Self::Card => Content::Note(text),
            Self::Sticky => Content::Sticky(Sticky { text, paper }),
            Self::Text => Content::Text(Text { text, wide: false }),
            Self::Pin => Content::Pin(Pin { text, ..Default::default() }),
        }
    }
    /// What it is called in search.
    pub fn name(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Sticky => "sticky",
            Self::Text => "text",
            Self::Pin => "pin",
        }
    }
}

impl Item {
    pub fn note(&self) -> Option<Kind> {
        match self.content {
            Content::Note(_) => Some(Kind::Card),
            Content::Sticky(_) => Some(Kind::Sticky),
            Content::Text(_) => Some(Kind::Text),
            Content::Pin(_) => Some(Kind::Pin),
            Content::Media(_) | Content::Palette(_) | Content::Drawing(_) | Content::Tasks(_) | Content::Calendar(_) | Content::Fence(_) => None,
        }
    }
    /// What is written in a note.
    pub fn words(&self) -> Option<&str> {
        match &self.content {
            Content::Note(text) | Content::Sticky(Sticky { text, .. }) | Content::Text(Text { text, .. }) | Content::Pin(Pin { text, .. }) => Some(text),
            Content::Media(_) | Content::Palette(_) | Content::Drawing(_) | Content::Tasks(_) | Content::Calendar(_) | Content::Fence(_) => None,
        }
    }
    pub fn write(&mut self, new: String) {
        self.name = name_of(&new);
        if let Content::Note(text) | Content::Sticky(Sticky { text, .. }) | Content::Text(Text { text, .. }) | Content::Pin(Pin { text, .. }) = &mut self.content {
            *text = new;
        }
    }
    pub fn pin(&self) -> Option<&Pin> {
        if let Content::Pin(p) = &self.content { Some(p) } else { None }
    }
    pub fn sticky(&self) -> Option<&Sticky> {
        if let Content::Sticky(s) = &self.content { Some(s) } else { None }
    }
    /// It is as high as what is in it, and what lies right below makes room.
    pub fn grows(&self) -> bool {
        self.list().is_some() || self.calendar().is_some() || self.note() == Some(Kind::Card)
    }
    /// How many times as wide or high it can become when its shape is changed and the letters are not. None: it can't.
    pub fn reshapes(&self, axis: Axis) -> Option<RangeInclusive<f32>> {
        let (size, least, most) = match (self.note(), axis) {
            (Some(Kind::Card), Axis::X) => (self.w, look::LEAST_WIDE, look::MOST_WIDE),
            (Some(Kind::Text), Axis::X) => (self.w, look::LEAST_TEXT, look::MOST_WIDE),
            (Some(Kind::Sticky), Axis::X) => (self.w, look::LEAST_PAPER, look::MOST_WIDE),
            (Some(Kind::Sticky), Axis::Y) => (self.h, look::LEAST_PAPER, look::MOST_WIDE),
            _ if self.list().is_some() && axis == Axis::X => return Some(crate::tasks::widening(self.w)),
            _ if self.calendar().is_some() && axis == Axis::X => (self.w, crate::calendar::LEAST_WIDE, crate::calendar::MOST_WIDE),
            _ => return None,
        };
        Some(least.min(size) / size..=most.max(size) / size)
    }
    /// The size and shape of the letters stay as they were `before`: it is the paper that becomes larger.
    pub fn reshape(&mut self, before: &Self, axis: Axis, by: f32) {
        (self.sx, self.sy) = (before.sx, before.sy);
        match axis {
            Axis::X => self.w = before.w * by,
            Axis::Y => self.h = before.h * by,
        }
        if let Content::Text(t) = &mut self.content {
            // as it was: its lines are still what makes it wide
            t.wide |= by != 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_of_every_kind_are_saved_and_old_ones_are_cards() {
        for (kind, paper) in [(Kind::Card, Paper::Yellow), (Kind::Sticky, Paper::Violet), (Kind::Text, Paper::Yellow), (Kind::Pin, Paper::Yellow)] {
            let item = Item { content: kind.with("Hi\nthere".into(), paper), ..crate::board::test_item(1, 0.0, 0.0) };
            let read: Item = serde_json::from_str(&serde_json::to_string(&item).unwrap()).unwrap();
            assert_eq!(read, item);
            assert_eq!((read.note(), read.words()), (Some(kind), Some("Hi\nthere")));
        }
        let old: Content = serde_json::from_str(r#"{"note":"from before"}"#).unwrap();
        assert_eq!(old, Kind::Card.with("from before".into(), Paper::Yellow));
        let short: Content = serde_json::from_str(r#"{"sticky":{"text":"a"}}"#).unwrap();
        assert_eq!(short, Kind::Sticky.with("a".into(), Paper::Yellow));
    }

    #[test]
    fn the_first_line_is_the_title_and_the_name() {
        assert_eq!(parts("a"), ("a", None));
        assert_eq!(parts("a\n"), ("a", Some("")));
        assert_eq!(parts("a\nb\nc"), ("a", Some("b\nc")));
        assert_eq!(name_of("\n  Light from the left \nmore"), "Light from the left");
        assert_eq!(name_of(" "), "Note");
    }
}
