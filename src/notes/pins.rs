//! Pins: a small numbered dot on a spot, as large on the screen whatever the zoom, with a bubble that opens when one
//! points at it or selects it.

use super::look::{BUBBLE, hint, pad};
use crate::app::App;
use crate::board::{Item, ItemId, Unit};
use crate::canvas::Gesture;
use crate::letters::Face;
use crate::theme::{self, Tokens};
use egui::{Align2, Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

const DOT: f32 = 13.0;
/// In a picture that is small on the screen.
const TINY: f32 = 5.0;
const SMALL: f32 = 90.0;
/// From the dot to its bubble, and from the bubble to the edge of the window.
const BESIDE: f32 = 22.0;
const EDGE: f32 = 8.0;

/// What of a pin lies there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Dot,
    Bubble,
}

impl App {
    /// Its spot is not cropped away, and it is not left out in solo.
    pub fn pin_seen(&self, pin: &Item) -> bool {
        let shown = |on| self.doc.board.get(on).zip(pin.pin()).is_some_and(|(i, p)| i.shows(p.at));
        self.shown(pin.id) && pin.stands_in().is_none_or(shown)
    }
    /// The pin whose bubble is open: the one that is written in, else the one that is selected, else pointed at.
    pub fn open_pin(&self) -> Option<&Item> {
        if self.canvas.moving() || matches!(self.canvas.gesture, Gesture::Pick(_) | Gesture::Carry { .. } | Gesture::Place(_) | Gesture::Box { .. }) || self.pen.up() {
            return None;
        }
        let board = &self.doc.board;
        let pin = |id: ItemId| board.get(id).filter(|i| i.is_pin() && i.group == board.at() && self.pin_seen(i));
        let written = self.canvas.note.as_ref().map(|n| n.id).and_then(pin);
        let chosen = || self.chosen_note().and_then(pin);
        let pointed = || if let Some(Unit::Item(id)) = self.canvas.hover { pin(id) } else { None };
        written.or_else(chosen).or_else(pointed)
    }
    fn tiny(&self, pin: &Item) -> bool {
        let photo = pin.stands_in().and_then(|on| self.doc.board.get(on));
        photo.is_some_and(|i| i.half().min_elem() * 2.0 * self.view.now.zoom < SMALL)
    }
    /// Where the bubble is on the screen: to the right of the dot, or to the left where there is no room.
    pub fn bubble(&self, area: Rect, pin: &Item) -> Rect {
        let (p, free) = (self.view.to_screen(area, pin.centre()), self.free(area).shrink(EDGE));
        let size = vec2(BUBBLE, self.look(pin).map_or(0.0, |l| l.size.y));
        let right = p.x + BESIDE;
        let left = p.x - BESIDE - size.x;
        let x = if right + size.x > free.max.x && left > free.min.x { left } else { right.min(free.max.x - size.x).max(free.min.x) };
        let y = (p.y - DOT - 1.0).min(free.max.y - size.y).max(free.min.y);
        Rect::from_min_size(pos2(x, y), size)
    }
    pub fn pin_at(&self, area: Rect, p: Pos2) -> Option<(ItemId, Part)> {
        let open = self.open_pin();
        if let Some(pin) = open {
            // one gets from the dot to the bubble without losing it
            let bubble = self.bubble(area, pin);
            if bubble.contains(p) {
                return Some((pin.id, Part::Bubble));
            }
            let dot = self.view.to_screen(area, pin.centre());
            if (dot - p).length() > DOT && Rect::from_two_pos(dot, pos2(bubble.center().x, dot.y)).expand2(vec2(0.0, DOT)).contains(p) && self.chosen_note() != Some(pin.id) {
                return Some((pin.id, Part::Bubble));
            }
        }
        let pins = self.doc.board.pins_on(self.doc.board.at());
        // a picture as small as that is easier to take hold of than what stands in it
        let there = |i: &&&Item| self.pin_seen(i) && (!self.tiny(i) || open.is_some_and(|o| o.id == i.id));
        let near = |i: &&&Item| (self.view.to_screen(area, i.centre()) - p).length() <= DOT;
        pins.iter().rev().filter(there).find(near).map(|i| (i.id, Part::Dot))
    }

    /// Above everything else on the canvas.
    pub fn draw_pins(&self, painter: &Painter, area: Rect, t: &Tokens) {
        let open = self.open_pin();
        for (n, pin) in self.doc.board.pins_on(self.doc.board.at()).into_iter().enumerate() {
            let p = self.view.to_screen(area, pin.centre());
            if !self.pin_seen(pin) || !area.expand(DOT).contains(p) {
                continue;
            }
            let picked = self.doc.board.is_selected(pin.id);
            if self.tiny(pin) && open.is_none_or(|o| o.id != pin.id) {
                painter.circle(p, TINY, t.accent, Stroke::new(1.5, if picked { t.text } else { t.halo }));
                continue;
            }
            if picked {
                painter.circle(p, DOT + 4.0, Color32::TRANSPARENT, Stroke::new(2.0, t.accent));
            }
            self.draw_dot(painter, p, n + 1, t);
        }
        let Some(pin) = open else { return };
        let r = self.bubble(area, pin);
        painter.rect(r, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, t.border), StrokeKind::Inside);
        if self.writes_in(pin.id) && !self.chrome.modal() {
            return;
        }
        let Some(look) = self.look(pin) else { return };
        let face = Face { corner: r.min, k: 1.0, rot: 0.0 };
        let at = pad(look.kind).to_pos2();
        match pin.words().filter(|w| !w.is_empty()) {
            Some(_) => face.write(painter, at, look.text(), look.letters, t.text, false),
            None => face.write(painter, at, hint(look.kind), look.letters, t.muted, false),
        }
    }
    pub fn draw_dot(&self, painter: &Painter, p: Pos2, number: usize, t: &Tokens) {
        painter.circle_filled(p + vec2(0.0, 1.5), DOT + 1.5, Color32::from_black_alpha(70));
        painter.circle(p, DOT, t.accent, Stroke::new(1.5, t.on_accent));
        painter.text(p, Align2::CENTER_CENTER, number, theme::medium(theme::TEXT_SM), t.on_accent);
    }
    /// What to look at to see a pin: the picture it stands in, or some room around it.
    pub fn around_pin(&self, pin: &Item) -> Rect {
        let photo = pin.stands_in().and_then(|on| self.doc.board.get(on));
        photo.map_or_else(|| Rect::from_center_size(pin.centre(), Vec2::splat(600.0)), Item::bounds)
    }
}
