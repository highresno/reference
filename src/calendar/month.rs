//! How a calendar looks: where everything is on the card, and drawing it. Far away the words go, and the photos and
//! the bars stay.

use super::days::{self, Day};
use super::{Calendar, End, Entry, EntryId, NAME, NAMELESS};
use crate::app::App;
use crate::board::Item;
use crate::folderview::{Frame, faded};
use crate::letters::Letters;
use crate::theme::{self, icon};
use egui::text::TextWrapping;
use egui::{Color32, Id, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};

// units of the card, before scaling
pub const WIDE: f32 = 620.0;
pub const LEAST_WIDE: f32 = 420.0;
pub const MOST_WIDE: f32 = 2600.0;
const HEAD: f32 = 44.0;
const SIDE: f32 = 14.0;
/// The numbers of the weeks.
const WEEKS: f32 = 30.0;
const WEEKDAYS: f32 = 20.0;
/// Right of the days and below them.
const EDGE: f32 = 8.0;
const DAY_HIGH: f32 = 74.0;
/// The number of the day, above the events.
const DAY_TOP: f32 = 24.0;
const NAV: f32 = 30.0;
const BAR: f32 = 20.0;
const BAR_STEP: f32 = 22.0;
const BAR_PAD: f32 = 7.0;
/// Where an end of an event is taken hold of.
const END: f32 = 7.0;
/// A field for writing is at least this wide.
const FIELD: f32 = 180.0;
/// That many photos have room beside each other in a day.
const PHOTOS: usize = 3;

const TITLE: Letters = Letters { size: 16.0, line: 22.0, font: theme::medium };
const PERIOD: Letters = Letters { size: 13.0, line: 18.0, font: theme::medium };
const EVENT: Letters = Letters { size: 13.0, line: 18.0, font: theme::medium };
const NUMBER: Letters = Letters { size: 13.0, line: 18.0, font: theme::medium };
const SMALL: Letters = Letters { size: 12.0, line: 16.0, font: theme::sans };
const FAR: Letters = Letters { size: 28.0, line: 34.0, font: theme::medium };

pub fn letters_of(entry: EntryId) -> Letters {
    if entry == NAME { TITLE } else { EVENT }
}

/// What lies somewhere on a calendar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Earlier,
    Later,
    /// The name of the month: back to today.
    Period,
    Name,
    Day(Day),
    Event(EntryId),
    End(EntryId, End),
    /// An event as a photo in its day.
    Photo(EntryId),
    /// Nothing in particular.
    Card,
    /// A press that was only about the writing, which it ended or which goes on.
    Done,
}
impl Spot {
    pub fn entry(self) -> Option<EntryId> {
        match self {
            Self::Event(e) | Self::End(e, _) | Self::Photo(e) => Some(e),
            _ => None,
        }
    }
    /// Turns the page. That works also when the calendar is not selected.
    pub fn turns(self) -> bool {
        matches!(self, Self::Earlier | Self::Later | Self::Period)
    }
    /// Something to press, where the frame around the calendar has to give way.
    pub fn control(self) -> bool {
        self.turns() || self.entry().is_some()
    }
}

pub struct Cell {
    pub day: Day,
    pub rect: Rect,
    /// In the month before or after.
    out: bool,
    photos: Vec<(EntryId, Rect)>,
}
/// An event in one week. One that goes on in the next has one there too.
pub struct Bar {
    pub entry: EntryId,
    pub rect: Rect,
    starts: bool,
    ends: bool,
}

/// Where everything is.
pub struct Month {
    pub size: Vec2,
    pub name: Rect,
    period: Rect,
    earlier: Rect,
    later: Rect,
    /// The number of each week, and where.
    weeks: Vec<(u32, Rect)>,
    pub cells: Vec<Cell>,
    pub bars: Vec<Bar>,
}

/// The first day that is shown with the month that `day` is in, and the first one that is not.
fn shown(day: Day) -> (Day, Day) {
    (days::monday(days::month(day, 0)), days::monday(days::month(day, 1) - 1) + 7)
}
/// This day can be seen when that month is shown.
pub fn shows(month: Day, day: Day) -> bool {
    let (from, to) = shown(month);
    (from..to).contains(&day)
}

/// The first line that is free from there on, for each of the events in a week.
fn lines(spans: &[(usize, usize)]) -> Vec<usize> {
    let mut free: Vec<usize> = vec![];
    let line = |&(from, to): &(usize, usize)| {
        let n = free.iter().position(|f| *f <= from).unwrap_or(free.len());
        if n == free.len() {
            free.push(0);
        }
        free[n] = to + 1;
        n
    };
    spans.iter().map(line).collect()
}

impl Month {
    /// `month`: a day in the month that is shown. `written` has a bar also when it is empty. `has_photo` says whether
    /// the photo of an event is still on the board.
    pub fn new(wide: f32, calendar: &Calendar, month: Day, written: Option<EntryId>, has_photo: impl Fn(&Entry) -> bool) -> Self {
        let first = days::month(month, 0);
        let (from, to) = shown(month);
        let next = days::month(month, 1);
        let day_wide = (wide - WEEKS - EDGE) / 7.0;
        let entries = calendar.in_order();
        let shown_on = |day: Day| entries.iter().filter(move |e| e.from == day).filter(|e| has_photo(e)).take(PHOTOS);
        // what has neither words nor a photo that is seen can still be pressed
        let has_bar = |e: &Entry| !e.blank() || written == Some(e.id) || !shown_on(e.from).any(|s| s.id == e.id);
        let mut y = HEAD + WEEKDAYS;
        let (mut weeks, mut cells, mut bars) = (vec![], vec![], vec![]);
        for monday in (from..to).step_by(7) {
            let sunday = monday + 6;
            let here: Vec<&&Entry> = entries.iter().filter(|e| e.from <= sunday && e.to.max(e.from) >= monday && has_bar(e)).collect();
            let spans: Vec<(usize, usize)> = here.iter().map(|e| ((e.from.max(monday) - monday) as usize, (e.to.max(e.from).min(sunday) - monday) as usize)).collect();
            let lines = lines(&spans);
            let count = lines.iter().max().map_or(0, |n| n + 1);
            let high = DAY_HIGH.max(DAY_TOP + count as f32 * BAR_STEP + theme::S1);
            for ((e, (a, b)), n) in here.iter().zip(&spans).zip(&lines) {
                let at = pos2(WEEKS + *a as f32 * day_wide + 3.0, y + high - 3.0 - (count - n) as f32 * BAR_STEP);
                let rect = Rect::from_min_size(at, vec2((b - a + 1) as f32 * day_wide - 6.0, BAR));
                bars.push(Bar { entry: e.id, rect, starts: e.from >= monday, ends: e.to <= sunday });
            }
            weeks.push((days::week(monday), Rect::from_min_size(pos2(0.0, y + 6.0), vec2(WEEKS, SMALL.line))));
            for day in monday..=sunday {
                let rect = Rect::from_min_size(pos2(WEEKS + (day - monday) as f32 * day_wide, y), vec2(day_wide, high));
                let on: Vec<EntryId> = shown_on(day).map(|e| e.id).collect();
                let part = day_wide / on.len().max(1) as f32;
                let photos = on.iter().enumerate().map(|(n, e)| (*e, Rect::from_min_size(rect.min + vec2(n as f32 * part, 0.0), vec2(part, high)))).collect();
                cells.push(Cell { day, rect, out: !(first..next).contains(&day), photos });
            }
            y += high;
        }
        let top = (HEAD - NAV) / 2.0;
        let later = Rect::from_min_size(pos2(wide - EDGE - NAV, top), Vec2::splat(NAV));
        let period = Rect::from_min_max(pos2(later.min.x - 128.0, top), pos2(later.min.x, top + NAV));
        let earlier = Rect::from_min_size(pos2(period.min.x - NAV, top), Vec2::splat(NAV));
        let name = Rect::from_min_max(pos2(SIDE, (HEAD - TITLE.line) / 2.0), pos2(earlier.min.x - theme::S2, (HEAD + TITLE.line) / 2.0));
        Self { size: vec2(wide, y + EDGE), name, period, earlier, later, weeks, cells, bars }
    }
    pub fn day_at(&self, p: Pos2) -> Option<Day> {
        self.cells.iter().find(|c| c.rect.contains(p)).map(|c| c.day)
    }
    pub fn event_at(&self, p: Pos2) -> Option<EntryId> {
        self.bars.iter().find(|b| b.rect.contains(p)).map(|b| b.entry)
    }
    pub fn spot(&self, p: Pos2) -> Spot {
        for (rect, spot) in [(self.earlier, Spot::Earlier), (self.later, Spot::Later), (self.period, Spot::Period), (self.name, Spot::Name)] {
            if rect.contains(p) {
                return spot;
            }
        }
        if let Some(b) = self.bars.iter().find(|b| b.rect.contains(p)) {
            return if b.starts && p.x < b.rect.min.x + END {
                Spot::End(b.entry, End::From)
            } else if b.ends && p.x > b.rect.max.x - END {
                Spot::End(b.entry, End::To)
            } else {
                Spot::Event(b.entry)
            };
        }
        let Some(cell) = self.cells.iter().find(|c| c.rect.contains(p)) else { return Spot::Card };
        cell.photos.iter().find(|q| q.1.contains(p)).map_or(Spot::Day(cell.day), |q| Spot::Photo(q.0))
    }
    /// Where one writes: over the name, or over the first bar of the event, with room for some words.
    pub fn field_of(&self, entry: EntryId) -> Option<Rect> {
        if entry == NAME {
            return Some(self.name);
        }
        let r = self.bars.iter().find(|b| b.entry == entry)?.rect;
        let wide = r.width().max(FIELD);
        Some(Rect::from_min_size(pos2(r.min.x.min(self.size.x - EDGE - 3.0 - wide), r.min.y), vec2(wide, BAR)))
    }
    /// The words in such a field.
    pub fn text_of(&self, entry: EntryId) -> Option<Rect> {
        let r = self.field_of(entry)?;
        let pad = if entry == NAME { Vec2::ZERO } else { vec2(BAR_PAD, (BAR - EVENT.line) / 2.0) };
        Some(r.shrink2(pad))
    }
}

impl App {
    pub fn month_card(&self, item: &Item, calendar: &Calendar) -> Month {
        let hand = &self.canvas.calendars;
        Month::new(item.w, calendar, hand.month(item.id), hand.written(item.id), |e| self.picture_of(e.picture.as_ref()).is_some())
    }
    /// On one line, with dots where it does not fit.
    fn one_line(&self, text: &str, letters: Letters, width: f32) -> (String, f32) {
        let mut job = letters.job(text, 1.0, Color32::WHITE, false, width);
        job.wrap = TextWrapping { max_rows: 1, max_width: width.max(1.0), break_anywhere: true, ..Default::default() };
        let galley = self.ctx.fonts_mut(|f| f.layout_job(job));
        (galley.rows.first().map(|r| r.text().trim_end().to_string()).unwrap_or_default(), galley.size().x)
    }

    pub fn draw_calendar(&mut self, painter: &Painter, f: Frame<'_>, item: &Item, calendar: &Calendar) {
        let t = f.t;
        let face = self.face(f.area, item);
        face.fill(painter, Rect::from_min_size(Pos2::ZERO, vec2(item.w, item.h)), theme::RADIUS_POPOVER, t.menu, Stroke::new(1.0, t.border));
        let card = self.month_card(item, calendar);
        let far = self.ctx.animate_bool_with_time(Id::unique(("calendar far", item.id)), face.far(), theme::FADE_TIME);
        let (near, away) = (faded(painter, 1.0 - far), faded(painter, far));
        let hand = &self.canvas.calendars;
        // drawn by its editor, which is away while a menu is open
        let written = hand.written(item.id).filter(|_| !self.chrome.modal());
        let chosen = self.chosen(item.id);
        let pointed = hand.pointed(item.id);
        let (aimed, held) = (hand.aimed_day(item.id), hand.held(item.id));
        let today = days::today();
        let line = Stroke::new((face.k * 0.8).clamp(0.4, 1.5), t.border_control.gamma_multiply(0.45));

        // the days, with their photos
        for c in &card.cells {
            for (entry, at) in &c.photos {
                let Some(link) = calendar.get(*entry).and_then(|e| e.picture.clone()) else { continue };
                let p = if c.out { faded(painter, 0.8) } else { painter.clone() };
                self.draw_small_picture(&p, f, face, *at, &link, 0.0, Stroke::NONE);
            }
            if aimed == Some(c.day) {
                face.fill(painter, c.rect, 0.0, t.accent.gamma_multiply(0.35), Stroke::new(2.0, t.accent));
            } else if chosen && pointed == Some(Spot::Day(c.day)) {
                face.fill(painter, c.rect, 0.0, t.text.gamma_multiply(0.06), Stroke::NONE);
            }
        }
        if let (Some(a), Some(b)) = (card.cells.first(), card.cells.last()) {
            let all = Rect::from_min_max(a.rect.min, b.rect.max);
            for c in card.cells.iter().take(7) {
                painter.line_segment([face.at(pos2(c.rect.min.x, all.min.y)), face.at(pos2(c.rect.min.x, all.max.y))], line);
            }
            for c in card.cells.iter().step_by(7) {
                painter.line_segment([face.at(pos2(all.min.x, c.rect.min.y)), face.at(pos2(all.max.x, c.rect.min.y))], line);
            }
        }

        // what happens
        for b in &card.bars {
            let Some(e) = calendar.get(b.entry) else { continue };
            if written == Some(e.id) {
                continue;
            }
            let past = e.to < today;
            let p = if past { faded(painter, 0.6) } else { painter.clone() };
            let edge = if held == Some(e.id) { Stroke::new(1.5, t.accent) } else { Stroke::NONE };
            if past {
                // what is over is faint, also when it lies on a photo
                face.fill(painter, b.rect, theme::RADIUS, t.menu, Stroke::NONE);
            }
            face.fill(&p, b.rect, theme::RADIUS, t.event, edge);
            if far < 1.0 {
                let p = faded(&p, 1.0 - far);
                let (text, _) = self.one_line(e.label(), EVENT, b.rect.width() - 2.0 * BAR_PAD);
                face.write(&p, b.rect.min + vec2(BAR_PAD, (BAR - EVENT.line) / 2.0), &text, EVENT, t.on_event, false);
                if chosen && pointed.and_then(Spot::entry) == Some(e.id) {
                    for (there, x) in [(b.starts, b.rect.min.x + 2.5), (b.ends, b.rect.max.x - 2.5)] {
                        if there {
                            face.fill(&p, Rect::from_center_size(pos2(x, b.rect.center().y), vec2(2.0, 10.0)), 1.0, t.on_event.gamma_multiply(0.7), Stroke::NONE);
                        }
                    }
                }
            }
        }

        // the words
        if far < 1.0 {
            for c in &card.cells {
                let text = days::number(c.day).to_string();
                let wide = self.one_line(&text, NUMBER, f32::INFINITY).1;
                let pill = Rect::from_min_size(c.rect.min + vec2(4.0, 3.0), vec2(20.0, 20.0));
                let colour = if c.day == today {
                    face.fill(&near, pill, 10.0, t.accent, Stroke::NONE);
                    t.on_accent
                } else if !c.photos.is_empty() {
                    face.fill(&near, pill, 10.0, theme::PHOTO_PLATE, Stroke::NONE);
                    theme::ON_PHOTO
                } else if c.out {
                    t.muted
                } else {
                    t.text
                };
                face.write(&near, pill.center() - vec2(wide, NUMBER.line) / 2.0, &text, NUMBER, colour, false);
            }
            for (c, name) in card.cells.iter().zip(days::WEEKDAYS) {
                face.write(&near, pos2(c.rect.min.x + BAR_PAD, HEAD), name, SMALL, t.muted, false);
            }
            for (n, at) in &card.weeks {
                let text = n.to_string();
                let wide = self.one_line(&text, SMALL, f32::INFINITY).1;
                face.write(&near, pos2(at.center().x - wide / 2.0, at.min.y), &text, SMALL, t.muted, false);
            }
            for (at, sign, spot) in [(card.earlier, icon::BACK, Spot::Earlier), (card.later, icon::RIGHT, Spot::Later)] {
                if pointed == Some(spot) {
                    face.fill(&near, at, theme::RADIUS, t.hover, Stroke::NONE);
                }
                face.sign(&near, at.center(), sign, 16.0, if pointed == Some(spot) { t.text } else { t.muted });
            }
            if pointed == Some(Spot::Period) {
                face.fill(&near, card.period, theme::RADIUS, t.hover, Stroke::NONE);
            }
            let period = days::month_name(self.canvas.calendars.month(item.id));
            let wide = self.one_line(&period, PERIOD, f32::INFINITY).1;
            face.write(&near, card.period.center() - vec2(wide, PERIOD.line) / 2.0, &period, PERIOD, t.text, false);
            if written != Some(NAME) {
                let (text, colour) = if item.name.is_empty() { (NAMELESS, t.muted) } else { (item.name.as_str(), t.text) };
                face.write(&near, card.name.min, &self.one_line(text, TITLE, card.name.width()).0, TITLE, colour, false);
            }
        }
        if far > 0.0 {
            let y = (HEAD + WEEKDAYS - FAR.line) / 2.0;
            let period = days::month_name(self.canvas.calendars.month(item.id));
            let wide = self.one_line(&period, FAR, f32::INFINITY).1;
            face.write(&away, pos2(item.w - SIDE - wide, y), &period, FAR, t.text, false);
            let room = item.w - 3.0 * SIDE - wide;
            face.write(&away, pos2(SIDE, y), &self.one_line(if item.name.is_empty() { NAMELESS } else { &item.name }, FAR, room).0, FAR, t.text, false);
        }
        if let Some(r) = written.filter(|e| *e != NAME).and_then(|e| card.field_of(e)) {
            face.fill(painter, r, theme::RADIUS, t.menu, Stroke::new(1.5, t.accent));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(what: &[(&str, Day, Day)], month: Day) -> Month {
        let mut c = Calendar::default();
        for (text, from, to) in what {
            let id = c.add(*from, None);
            let e = c.get_mut(id).unwrap();
            (e.text, e.to) = ((*text).into(), *to);
        }
        Month::new(WIDE, &c, month, None, |_| false)
    }

    #[test]
    fn whole_weeks_around_the_month() {
        let m = card(&[], days::on(2027, 1, 15));
        assert_eq!((m.cells.len(), m.cells[0].day), (35, days::on(2026, 12, 28)));
        assert!(m.cells[0].out && !m.cells[4].out);
        assert_eq!(m.weeks.iter().map(|w| w.0).collect::<Vec<_>>(), [53, 1, 2, 3, 4]);
        assert_eq!(card(&[], days::on(2021, 2, 1)).cells.len(), 28, "a month of exactly four weeks");
        assert_eq!(card(&[], days::on(2026, 8, 1)).cells.len(), 42);
    }

    #[test]
    fn an_event_has_a_bar_in_each_of_its_weeks() {
        let d = days::on(2027, 1, 4);
        let m = card(&[("long", d + 3, d + 8), ("beside", d, d + 2), ("over", d + 2, d + 3)], d);
        let of = |e| m.bars.iter().filter(|b| b.entry == e).map(|b| (b.starts, b.ends)).collect::<Vec<_>>();
        assert_eq!(of(1), [(true, false), (false, true)]);
        let y = |e| m.bars.iter().find(|b| b.entry == e).unwrap().rect.min.y;
        assert_eq!(y(1), y(2), "one after the other share a line");
        assert!(y(3) > y(1));
        for b in &m.bars {
            assert!(m.cells.iter().any(|c| c.rect.expand(0.1).contains(b.rect.min)), "bars lie in the days");
        }
    }

    #[test]
    fn a_week_grows_with_what_is_in_it() {
        let d = days::on(2027, 1, 4);
        let few = card(&[("a", d, d)], d);
        let many = card(&[("a", d, d), ("b", d, d), ("c", d, d), ("d", d, d)], d);
        assert_eq!(few.size, card(&[], d).size);
        assert!(many.size.y > few.size.y);
    }

    #[test]
    fn everything_can_be_reached() {
        let d = days::on(2027, 1, 6);
        let mut c = Calendar::default();
        for _ in 0..4 {
            c.add(d, Some(crate::tasks::Link { item: 9, hash: "x".into() }));
        }
        let m = Month::new(WIDE, &c, d, None, |_| true);
        assert_eq!(m.cells.iter().map(|c| c.photos.len()).sum::<usize>(), 3);
        assert_eq!(m.bars.iter().map(|b| b.entry).collect::<Vec<_>>(), [4], "the one there is no room for has a bar");
        assert_eq!(Month::new(WIDE, &c, d, None, |_| false).bars.len(), 4, "and so have those whose photo is gone");
    }

    #[test]
    fn odd_days_in_a_file_are_no_end_of_the_app() {
        let d = days::on(2027, 1, 6);
        let m = card(&[("turned", d + 2, d), ("ever", i32::MIN, i32::MAX), ("late", i32::MAX, i32::MIN)], d);
        assert!(m.bars.iter().all(|b| b.rect.width() > 0.0 && b.rect.max.x <= WIDE));
    }

    #[test]
    fn what_lies_where() {
        let d = days::on(2027, 1, 6);
        let m = card(&[("a", d, d + 1)], d);
        let r = m.bars[0].rect;
        assert_eq!(m.spot(r.center()), Spot::Event(1));
        assert_eq!(m.spot(r.left_center() + vec2(2.0, 0.0)), Spot::End(1, End::From));
        assert_eq!(m.spot(r.right_center() - vec2(2.0, 0.0)), Spot::End(1, End::To));
        assert_eq!(m.spot(r.min - vec2(0.0, 20.0)), Spot::Day(d));
        assert_eq!(m.spot(m.later.center()), Spot::Later);
        assert_eq!(m.spot(pos2(2.0, 300.0)), Spot::Card);
        // a field at the right edge stays on the card
        let m = card(&[("a", d + 4, d + 4)], d);
        assert!(m.field_of(1).unwrap().max.x <= WIDE);
    }
}
