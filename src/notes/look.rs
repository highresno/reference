//! How cards, stickies and texts look. Where the letters are is worked out here, for drawing them and for the size of
//! what they lie on.

use super::{Kind, parts};
use crate::app::App;
use crate::board::Item;
use crate::folderview::{Frame, faded};
use crate::letters::{BODY, Face, Letters, Words};
use crate::theme::{self, Tokens};
use egui::text::LayoutJob;
use egui::{Color32, Id, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};

// units of a note, before scaling
pub const WIDE: f32 = 300.0;
pub const LEAST_WIDE: f32 = 200.0;
pub const LEAST_TEXT: f32 = 60.0;
pub const LEAST_PAPER: f32 = 70.0;
pub const MOST_WIDE: f32 = 900.0;
/// A new sticky.
pub const PAPER: f32 = 180.0;
/// A text is as wide as this before its lines break by themselves.
const HUGS: f32 = 420.0;
/// How wide a text is that nobody has written in yet.
const BLANK: f32 = 72.0;
/// The bubble of a pin, in points on the screen.
pub const BUBBLE: f32 = 260.0;

const TITLE: Letters = Letters { size: 16.0, line: 24.0, font: theme::medium };
const TEXT: Letters = Letters { size: 22.0, line: 27.5, font: theme::medium };
/// On a sticky, from the largest letters to the smallest.
const LARGEST: f32 = 44.0;
const SMALLEST: f32 = 9.0;

fn on_paper(size: f32) -> Letters {
    Letters { size, line: size * 1.2, font: theme::medium }
}
/// Between the edge and the letters.
pub fn pad(kind: Kind) -> Vec2 {
    match kind {
        Kind::Card => vec2(14.0, 12.0),
        Kind::Sticky => Vec2::splat(14.0),
        Kind::Text => vec2(6.0, 4.0),
        Kind::Pin => vec2(12.0, 10.0),
    }
}
/// Where nothing is written yet.
pub fn hint(kind: Kind) -> &'static str {
    match kind {
        Kind::Card => "Note",
        Kind::Sticky | Kind::Text => "Write",
        Kind::Pin => "Write about this spot",
    }
}

/// The letters of a note.
pub struct Look {
    pub kind: Kind,
    /// Of what is not the title.
    pub letters: Letters,
    title: Option<Words>,
    body: Option<Words>,
    /// What the lines have to fit in.
    pub width: f32,
    /// What the whole note needs.
    pub size: Vec2,
}
impl Look {
    /// The letters of its first line.
    pub fn first(&self) -> Letters {
        if self.kind == Kind::Card { TITLE } else { self.letters }
    }
    /// As it breaks, without the title.
    pub fn text(&self) -> &str {
        self.body.as_ref().map_or("", |b| &b.text)
    }
    /// All of it for the text field, `k` times as large. The title ends at the first new line.
    pub fn job(&self, text: &str, k: f32, colour: Color32) -> LayoutJob {
        let width = self.width * k;
        let mut job = self.first().job("", k, colour, false, width);
        let Some(first) = job.sections.first().map(|s| s.format.clone()) else { return job };
        job.sections.clear();
        let end = if self.kind == Kind::Card { text.find('\n').map_or(text.len(), |n| n + 1) } else { text.len() };
        job.append(&text[..end], 0.0, first);
        let rest = self.letters.job("", k, colour, false, width).sections.first().map(|s| s.format.clone()).unwrap_or_default();
        if end < text.len() || self.kind == Kind::Card && text.ends_with('\n') {
            job.append(&text[end..], 0.0, rest);
        }
        job
    }
}

impl App {
    pub fn look(&self, item: &Item) -> Option<Look> {
        let (kind, text) = (item.note()?, item.words()?);
        let pad = pad(kind);
        // while it is written it may break at other letters than it will afterwards
        let written = self.canvas.note.as_ref().filter(|n| n.id == item.id).map_or([1, 1], |n| n.lines);
        let high = |w: &Words, n: usize, l: Letters| w.lines.max(written[n]) as f32 * l.line;
        let look = match kind {
            Kind::Card => {
                let width = item.w - 2.0 * pad.x;
                let (title, rest) = parts(text);
                let title = self.measure(title, TITLE, width, 0);
                let body = rest.map(|t| self.measure(t, BODY, width, 0));
                let h = high(&title, 0, TITLE) + body.as_ref().map_or(0.0, |b| high(b, 1, BODY));
                Look { kind, letters: BODY, title: Some(title), body, width, size: vec2(item.w, h + 2.0 * pad.y) }
            }
            Kind::Text => {
                let wide = matches!(&item.content, crate::board::Content::Text(t) if t.wide);
                let width = if wide { item.w } else { HUGS } - 2.0 * pad.x;
                let words = self.measure(text, TEXT, width, 0);
                let w = if wide { item.w } else { (words.width.ceil() + 2.0 * pad.x).max(if text.is_empty() { BLANK } else { 20.0 }) };
                let h = high(&words, 0, TEXT) + 2.0 * pad.y;
                Look { kind, letters: TEXT, title: None, body: Some(words), width, size: vec2(w, h) }
            }
            Kind::Sticky => {
                let room = vec2(item.w, item.h) - 2.0 * pad;
                let letters = on_paper(self.largest(text, room));
                let words = self.measure(text, letters, room.x, 0);
                // when the letters are as small as they get it is the paper that grows
                let h = if letters.size > SMALLEST { item.h } else { item.h.max(high(&words, 0, letters) + 2.0 * pad.y) };
                Look { kind, letters, title: None, body: Some(words), width: room.x, size: vec2(item.w, h) }
            }
            Kind::Pin => {
                let width = BUBBLE - 2.0 * pad.x;
                let words = self.measure(text, BODY, width, 0);
                let h = high(&words, 0, BODY) + 2.0 * pad.y;
                Look { kind, letters: BODY, title: None, body: Some(words), width, size: vec2(BUBBLE, h) }
            }
        };
        Some(look)
    }
    /// The largest letters with which the text fits on the paper, with no word broken.
    fn largest(&self, text: &str, room: Vec2) -> f32 {
        let fits = |size: f32| {
            let l = on_paper(size);
            self.measure(text, l, room.x, 0).lines as f32 * l.line <= room.y + 0.5
        };
        // with room for the space after it, which would otherwise begin the next line
        let space = 0.3 * LARGEST;
        let longest = text.split_whitespace().map(|w| self.measure(w, on_paper(LARGEST), f32::INFINITY, 0).width + space).fold(1.0, f32::max);
        let (mut low, mut high) = (SMALLEST, (LARGEST * (room.x - 1.0) / longest).floor().clamp(SMALLEST, LARGEST));
        while low < high {
            let middle = ((low + high) / 2.0).ceil();
            if fits(middle) { low = middle } else { high = middle - 1.0 }
        }
        low
    }

    /// The colour of the letters.
    pub fn ink_of_note(&self, item: &Item, t: &Tokens) -> Color32 {
        match item.note() {
            Some(Kind::Sticky) => theme::ON_PAPER,
            Some(Kind::Text) if self.over_picture(item) => Color32::WHITE,
            _ => t.text,
        }
    }
    /// Most of it lies on a picture.
    pub fn over_picture(&self, item: &Item) -> bool {
        // seen from outside its folder it has another place. A new one is not on the board yet
        let i = self.doc.board.get(item.id).unwrap_or(item);
        self.doc.board.picture_at(i.group, i.centre()).is_some()
    }

    pub fn draw_note(&self, painter: &Painter, f: Frame<'_>, item: &Item) {
        let Some(kind) = item.note() else { return };
        let (face, t) = (self.face(f.area, item), f.t);
        let whole = Rect::from_min_size(Pos2::ZERO, vec2(item.w, item.h));
        match kind {
            Kind::Card => face.fill(painter, whole, theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, t.border)),
            Kind::Sticky => {
                for (n, dark) in [(6.0, 10), (3.5, 16), (1.5, 26)] {
                    face.fill(painter, whole.expand(n - 1.0).translate(vec2(0.0, n)), theme::RADIUS + n, Color32::from_black_alpha(dark), Stroke::NONE);
                }
                let paper = item.sticky().map_or(0, |s| s.paper as usize);
                face.fill(painter, whole, theme::RADIUS, t.papers[paper], Stroke::NONE);
            }
            // a pin is seen from its own canvas only: from elsewhere it is a dot
            Kind::Pin => {
                if self.pin_seen(item) {
                    painter.circle_filled(self.view.to_screen(f.area, item.centre()), 3.5, t.accent);
                }
                return;
            }
            Kind::Text => {}
        }
        // drawn by its editor, which is away while a menu is open
        if self.canvas.note.as_ref().is_some_and(|n| n.id == item.id) && !self.chrome.modal() {
            return;
        }
        let far = if kind == Kind::Card { self.ctx.animate_bool_with_time(Id::unique(("note far", item.id)), face.far(), theme::FADE_TIME) } else { 0.0 };
        if far < 1.0
            && let Some(look) = self.look(item)
        {
            self.draw_words(&faded(painter, 1.0 - far), item, &look, face, t);
        }
        if far > 0.0 {
            self.draw_far_note(&faded(painter, far), item, face, t);
        }
    }

    fn draw_words(&self, painter: &Painter, item: &Item, look: &Look, face: Face, t: &Tokens) {
        let ink = self.ink_of_note(item, t);
        let at = pad(look.kind).to_pos2();
        if item.words().is_some_and(str::is_empty) {
            // also seen on a light picture, while it is on its way there
            if look.kind == Kind::Text {
                for (by, colour) in self.glow(item, look.letters.size * face.k, t) {
                    Face { corner: face.corner + by, ..face }.write(painter, at, hint(look.kind), look.first(), colour.gamma_multiply(0.6), false);
                }
            }
            face.write(painter, at, hint(look.kind), look.first(), ink.gamma_multiply(0.6), false);
            return;
        }
        let mut y = at.y;
        if let Some(title) = &look.title {
            face.write(painter, at, &title.text, TITLE, ink, false);
            y += title.lines as f32 * TITLE.line;
        }
        let Some(body) = &look.body else { return };
        if look.kind == Kind::Text {
            for (by, colour) in self.glow(item, look.letters.size * face.k, t) {
                let moved = Face { corner: face.corner + by, ..face };
                moved.write(painter, pos2(at.x, y), &body.text, look.letters, colour, false);
            }
        }
        let soft = if look.kind == Kind::Card { 0.86 } else { 1.0 };
        face.write(painter, pos2(at.x, y), &body.text, look.letters, ink.gamma_multiply(soft), false);
    }
    /// What lies behind letters without a card, so they can be read on anything. `size` is that of the letters.
    pub fn glow(&self, item: &Item, size: f32, t: &Tokens) -> Vec<(Vec2, Color32)> {
        let round = |by: f32, colour: Color32| (0..8).map(move |n| (Vec2::angled(n as f32 * std::f32::consts::FRAC_PI_4) * by, colour));
        if self.over_picture(item) {
            let by = (size * 0.05).clamp(1.0, 5.0);
            return round(by, Color32::from_black_alpha(70)).chain([(vec2(0.0, by * 1.4), Color32::from_black_alpha(120))]).collect();
        }
        round((size * 0.07).clamp(1.0, 6.0), t.board.gamma_multiply(0.7)).collect()
    }

    /// Only the title, as large as there is room for.
    fn draw_far_note(&self, painter: &Painter, item: &Item, face: Face, t: &Tokens) {
        let k = (item.w / WIDE).min(item.h / 76.0);
        let (pad, l) = (14.0 * k, Letters { size: 30.0 * k, line: 36.0 * k, font: theme::medium });
        let title = item.words().map(|w| parts(w).0).filter(|w| !w.trim().is_empty()).unwrap_or(&item.name);
        let most = ((item.h - 2.0 * pad) / l.line).floor().clamp(1.0, 4.0) as usize;
        let words = self.measure(title, l, item.w - 2.0 * pad, most);
        face.write(painter, pos2(pad, pad), &words.text, l, t.text, false);
    }
}
