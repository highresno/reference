//! How a task list looks: where everything is on the card, and drawing it. Far away it is only its name and how far
//! along it is.

use super::{Link, NAME, NAMELESS, Task, TaskId, Tasks};
use crate::app::App;
use crate::board::{Item, rotate};
use crate::folderview::{Frame, faded};
use crate::palette::rounded;
use crate::theme::{self, icon};
use egui::emath::TSTransform;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Color32, FontId, Galley, Id, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use std::sync::Arc;

// units of the card, before scaling
pub const WIDE: f32 = 300.0;
pub const LEAST_WIDE: f32 = 200.0;
pub const MOST_WIDE: f32 = 900.0;
const TOP: f32 = 12.0;
const SIDE: f32 = 14.0;
/// A task on one line.
pub const ROW: f32 = 30.0;
const ROW_PAD: f32 = 5.0;
const BAR: f32 = 4.0;
/// How far in a subtask is.
const IN: f32 = 26.0;
const DOTS: f32 = 14.0;
const TICK: Vec2 = vec2(28.0, ROW);
const BOX: f32 = 18.0;
/// Between the box and the text.
const TICK_GAP: f32 = 2.0;
const PICTURE: Vec2 = vec2(34.0, 24.0);
const PART_GAP: f32 = 10.0;

/// Letters smaller than this on the screen can't be read.
const LEAST: f32 = 7.0;

/// A kind of text on the card.
#[derive(Clone, Copy)]
pub struct Letters {
    pub size: f32,
    pub line: f32,
    font: fn(f32) -> FontId,
}
const TASK: Letters = Letters { size: 14.0, line: 20.0, font: theme::sans };
const TITLE: Letters = Letters { size: 16.0, line: 22.0, font: theme::medium };
const NUMBER: Letters = Letters { size: 14.0, line: 20.0, font: theme::code };

pub fn letters_of(task: TaskId) -> Letters {
    if task == NAME { TITLE } else { TASK }
}

impl Letters {
    /// `k` times as large.
    pub fn job(self, text: &str, k: f32, colour: Color32, struck: bool, width: f32) -> LayoutJob {
        let strikethrough = if struck { Stroke::new(k.max(1.0), colour) } else { Stroke::NONE };
        let format = TextFormat { font_id: (self.font)(self.size * k), line_height: Some(self.line * k), color: colour, strikethrough, ..Default::default() };
        let mut job = LayoutJob::single_section(text.into(), format);
        job.wrap.max_width = width;
        job
    }
}

/// Text that is measured, with a new line wherever it breaks, so it breaks there in every size.
pub struct Words {
    pub text: String,
    pub lines: usize,
    pub width: f32,
}

/// What lies somewhere on a card.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Tick(TaskId),
    Dots(TaskId),
    Picture(TaskId),
    Text(TaskId),
    Name,
    Add,
    /// How many are not shown.
    Hidden,
    /// Nothing in particular.
    Card,
}
impl Spot {
    pub fn task(self) -> Option<TaskId> {
        match self {
            Self::Tick(t) | Self::Dots(t) | Self::Picture(t) | Self::Text(t) => Some(t),
            Self::Name | Self::Add | Self::Hidden | Self::Card => None,
        }
    }
    /// Something to press, where the frame around the list has to give way.
    pub fn control(self) -> bool {
        !matches!(self, Self::Text(_) | Self::Name | Self::Card)
    }
}

pub struct Row {
    pub id: TaskId,
    pub done: bool,
    /// All across the card.
    pub rect: Rect,
    /// Where it starts.
    left: f32,
    pub text: Rect,
    words: Words,
    /// "1/3" for a task with subtasks.
    part: Option<(String, f32)>,
    picture: Option<Rect>,
}

/// Where everything is.
pub struct Card {
    pub size: Vec2,
    pub name: Rect,
    title: Words,
    count: String,
    bar: Rect,
    pub rows: Vec<Row>,
    foot: Rect,
    hidden: Option<Rect>,
    hides: usize,
}

impl Card {
    pub fn spot(&self, p: Pos2) -> Spot {
        if let Some(r) = self.rows.iter().find(|r| r.rect.contains(p)) {
            let x = p.x - r.left;
            return if x >= 0.0 && x < DOTS {
                Spot::Dots(r.id)
            } else if x >= DOTS && x < DOTS + TICK.x && p.y < r.rect.min.y + TICK.y {
                Spot::Tick(r.id)
            } else if r.picture.is_some_and(|q| q.contains(p)) {
                Spot::Picture(r.id)
            } else {
                Spot::Text(r.id)
            };
        }
        if self.name.contains(p) {
            Spot::Name
        } else if self.hidden.is_some_and(|r| r.contains(p)) {
            Spot::Hidden
        } else if self.foot.contains(p) {
            Spot::Add
        } else {
            Spot::Card
        }
    }
    /// The place on the card where the writing in this task is.
    pub fn text_of(&self, task: TaskId) -> Option<Rect> {
        if task == NAME { Some(self.name) } else { self.rows.iter().find(|r| r.id == task).map(|r| r.text) }
    }
    /// Above which task something dropped at this height goes.
    pub fn slot(&self, y: f32) -> Option<TaskId> {
        self.rows.iter().find(|r| y < r.rect.center().y).map(|r| r.id)
    }
}

/// Where a card is on the screen: its corner, pixels for one unit and degrees.
#[derive(Clone, Copy)]
pub struct Face {
    pub corner: Pos2,
    pub k: f32,
    pub rot: f32,
}
impl Face {
    pub fn at(&self, p: Pos2) -> Pos2 {
        self.corner + rotate(p.to_vec2() * self.k, self.rot)
    }
    /// A place on the screen as a place on the card.
    pub fn on_card(&self, p: Pos2) -> Pos2 {
        (rotate(p - self.corner, -self.rot) / self.k).to_pos2()
    }
    pub fn far(&self) -> bool {
        TASK.size * self.k < LEAST
    }
    fn block(&self, r: Rect, radius: f32) -> Vec<Pos2> {
        rounded(r, [radius; 4]).into_iter().map(|p| self.at(p)).collect()
    }
    fn fill(&self, painter: &Painter, r: Rect, radius: f32, fill: Color32, edge: Stroke) {
        painter.add(Shape::convex_polygon(self.block(r, radius.min(r.width() / 2.0).min(r.height() / 2.0)), fill, edge));
    }
    /// The letters are made in steps of size, so zooming does not fill the letter memory.
    fn write(&self, painter: &Painter, at: Pos2, text: &str, letters: Letters, colour: Color32, struck: bool) {
        let size = letters.size * self.k;
        if size < 3.0 || text.is_empty() {
            return;
        }
        let step = if size < 24.0 { size.ceil() } else { (size / 8.0).ceil() * 8.0 }.min(160.0);
        let galley = painter.layout_job(letters.job(text, step / letters.size, colour, struck, f32::INFINITY));
        let mut shape = Shape::Text(egui::epaint::TextShape::new(Pos2::ZERO, galley, colour).with_angle(self.rot.to_radians()));
        shape.transform(TSTransform::new(self.at(at).to_vec2(), size / step));
        painter.add(shape);
    }
}

impl App {
    pub fn face(&self, area: Rect, item: &Item) -> Face {
        // it is written upright, in the middle of where it lies
        let rot = if self.canvas.tasks.writes(item.id) { 0.0 } else { item.rot };
        let corner = self.view.to_screen(area, item.centre()) - rotate(item.half() * self.view.now.zoom, rot);
        Face { corner, k: self.view.now.zoom * item.sx.abs(), rot }
    }
    fn measure(&self, text: &str, letters: Letters, width: f32, most: usize) -> Words {
        let mut job = letters.job(text, 1.0, Color32::WHITE, false, width);
        if most > 0 {
            job.wrap = TextWrapping { max_rows: most, max_width: width, ..Default::default() };
        }
        let galley: Arc<Galley> = self.ctx.fonts_mut(|f| f.layout_job(job));
        let lines: Vec<String> = galley.rows.iter().map(|r| r.text().trim_end().to_string()).collect();
        Words { lines: lines.len().max(1), width: galley.size().x, text: lines.join("\n") }
    }
    /// The picture a task is about, when it is still on the board.
    pub fn picture_of(&self, link: Option<&Link>) -> Option<&Item> {
        let link = link?;
        self.doc.board.get(link.item).filter(|i| i.media() == Some(&link.hash))
    }
    pub fn card(&self, item: &Item, list: &Tasks) -> Card {
        let (w, hand) = (item.w, &self.canvas.tasks);
        let count = count_text(list);
        let count_wide = self.measure(&count, NUMBER, f32::INFINITY, 0).width;
        let wide = w - 2.0 * SIDE - if !count.is_empty() { count_wide + TOP } else { 0.0 };
        // what is being written may break at another letter in another size
        let lines = |task: TaskId, words: &Words| words.lines.max(hand.lines_of(item.id, task));
        let title = self.measure(&item.name, TITLE, wide, 0);
        let name = Rect::from_min_size(pos2(SIDE, TOP), vec2(wide, TITLE.line * lines(NAME, &title) as f32));
        let bar = Rect::from_min_size(pos2(SIDE, name.max.y + theme::S2), vec2(w - 2.0 * SIDE, BAR));
        let mut y = bar.max.y + theme::S2;
        let mut hides = 0;
        let mut rows = vec![];
        for (n, t) in list.tasks.iter().enumerate() {
            if list.hide && t.done && !hand.keeps(item.id, t.id) {
                hides += 1;
                continue;
            }
            let left = if t.sub { IN } else { 0.0 };
            let mut right = w - SIDE;
            let picture = self.picture_of(t.picture.as_ref()).map(|_| {
                right -= PICTURE.x;
                let r = Rect::from_min_size(pos2(right, y + (ROW - PICTURE.y) / 2.0), PICTURE);
                right -= PART_GAP;
                r
            });
            let (part_done, parts) = list.parts(n);
            let part = (parts > 0).then(|| {
                let text = format!("{part_done}/{parts}");
                right -= self.measure(&text, NUMBER, f32::INFINITY, 0).width;
                let x = right;
                right -= PART_GAP;
                (text, x)
            });
            let from = left + DOTS + TICK.x + TICK_GAP;
            let words = self.measure(&t.text, TASK, right - from, 0);
            let high = TASK.line * lines(t.id, &words) as f32;
            let text = Rect::from_min_size(pos2(from, y + ROW_PAD), vec2(right - from, high));
            let rect = Rect::from_min_size(pos2(0.0, y), vec2(w, high + 2.0 * ROW_PAD));
            y = rect.max.y;
            rows.push(Row { id: t.id, done: t.done, rect, left, text, words, part, picture });
        }
        let foot = Rect::from_min_size(pos2(0.0, y), vec2(w, ROW));
        let hidden = (hides > 0).then(|| {
            let wide = self.measure(&hidden_text(hides), TASK, f32::INFINITY, 0).width + 2.0 * SIDE;
            Rect::from_min_max(pos2(w - wide, foot.min.y), foot.max)
        });
        Card { size: vec2(w, foot.max.y + theme::S1), name, title, count, bar, rows, foot, hidden, hides }
    }

    pub fn draw_tasks(&mut self, painter: &Painter, f: Frame<'_>, item: &Item, list: &Tasks) {
        let face = self.face(f.area, item);
        let whole = Rect::from_min_size(Pos2::ZERO, vec2(item.w, item.h));
        face.fill(painter, whole, theme::RADIUS_POPOVER, f.t.menu, Stroke::new(1.0, f.t.border));
        let done = self.ctx.animate_value_with_time(Id::unique(("task bar", item.id)), list.part(), theme::FRAME_TIME as f32);
        let far = self.ctx.animate_bool_with_time(Id::unique(("task far", item.id)), face.far(), theme::FADE_TIME);
        if far < 1.0 {
            self.draw_near(&faded(painter, 1.0 - far), f, item, list, face, done);
        }
        if far > 0.0 {
            self.draw_far(&faded(painter, far), f, item, list, face, done);
        }
    }

    fn draw_progress(&self, painter: &Painter, f: Frame<'_>, face: Face, bar: Rect, done: f32) {
        face.fill(painter, bar, bar.height() / 2.0, f.t.hover, Stroke::NONE);
        if done > 0.0 {
            // never narrower than it is high, so its ends stay round
            let wide = (bar.width() * done).max(bar.height());
            face.fill(painter, Rect::from_min_size(bar.min, vec2(wide, bar.height())), bar.height() / 2.0, f.t.accent, Stroke::NONE);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_near(&mut self, painter: &Painter, f: Frame<'_>, item: &Item, list: &Tasks, face: Face, done: f32) {
        let t = f.t;
        let card = self.card(item, list);
        let hand = &self.canvas.tasks;
        // drawn by its editor, which is away while a menu is open
        let written = hand.written(item.id).filter(|_| !self.chrome.modal());
        let chosen = self.chosen(item.id);
        let pointed = hand.pointed(item.id);
        let lifted = hand.lifted(item.id, list);
        let slot = hand.slot(item.id);

        if written != Some(NAME) {
            let (text, colour) = if item.name.is_empty() { (NAMELESS, t.muted) } else { (card.title.text.as_str(), t.text) };
            face.write(painter, card.name.min, text, TITLE, colour, false);
        }
        let full = list.part() >= 1.0;
        let count = pos2(card.size.x - SIDE - self.measure(&card.count, NUMBER, f32::INFINITY, 0).width, TOP + 1.0);
        face.write(painter, count, &card.count, NUMBER, if full { t.accent } else { t.muted }, false);
        self.draw_progress(painter, f, face, card.bar, done);

        for (r, task) in card.rows.iter().filter_map(|r| Some((r, list.get(r.id)?))) {
            if face.rot == 0.0 && (face.at(r.rect.max).y < f.area.min.y || face.at(r.rect.min).y > f.area.max.y) {
                continue;
            }
            let p = if lifted.contains(&r.id) { faded(painter, 0.3) } else { painter.clone() };
            if written == Some(r.id) {
                face.fill(&p, r.rect, 0.0, t.accent.gamma_multiply(0.12), Stroke::NONE);
            } else if task.blank() {
                face.write(&p, r.text.min, NEW_TASK, TASK, t.muted, false);
            } else {
                face.write(&p, r.text.min, &r.words.text, TASK, if r.done { t.muted } else { t.text }, r.done);
            }
            let here = pointed.filter(|s| s.task() == Some(r.id));
            if chosen && here.is_some() {
                draw_dots(&p, face, pos2(r.left + 7.0, r.rect.min.y + ROW / 2.0), t.muted);
            }
            let ticked = self.ctx.animate_bool_with_time(Id::unique(("task tick", item.id, r.id)), r.done, theme::FADE_TIME);
            draw_tick(&p, face, pos2(r.left + DOTS + TICK.x / 2.0, r.rect.min.y + ROW / 2.0), ticked, here == Some(Spot::Tick(r.id)), t);
            if let Some((text, x)) = &r.part {
                face.write(&p, pos2(*x, r.text.min.y), text, NUMBER, t.muted, false);
            }
            if let Some(at) = r.picture {
                let edge = if chosen && here == Some(Spot::Picture(r.id)) { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.border) };
                self.draw_small_picture(&p, f, face, at, task, edge);
            }
        }
        let middle = card.foot.center().y;
        let text_top = middle - TASK.line / 2.0;
        let pointed = pointed.filter(|_| chosen);
        if chosen {
            let colour = if pointed == Some(Spot::Add) { t.text } else { t.muted };
            let at = face.at(pos2(DOTS + TICK.x / 2.0, middle));
            painter.add(plus(painter, at, face, colour));
            face.write(painter, pos2(DOTS + TICK.x + TICK_GAP, text_top), ADD_TASK, TASK, colour, false);
        }
        if let Some(r) = card.hidden {
            let colour = if pointed == Some(Spot::Hidden) { t.text } else { t.muted };
            face.write(painter, pos2(r.min.x + SIDE, text_top), &hidden_text(card.hides), TASK, colour, false);
        }
        if let Some(before) = slot {
            let row = before.and_then(|b| card.rows.iter().find(|r| r.id == b));
            let (y, left) = row.map_or((card.foot.min.y, 0.0), |r| (r.rect.min.y, r.left));
            face.fill(painter, Rect::from_min_max(pos2(SIDE + left, y - 1.0), pos2(card.size.x - SIDE, y + 1.0)), 1.0, t.accent, Stroke::NONE);
        }
    }

    /// The name, how many are done and a thick bar, as large as the card has room for.
    fn draw_far(&self, painter: &Painter, f: Frame<'_>, item: &Item, list: &Tasks, face: Face, done: f32) {
        let t = f.t;
        let k = (item.w / WIDE).min(item.h / 172.0);
        let pad = 16.0 * k;
        let bar = Rect::from_min_max(pos2(pad, item.h - pad - 16.0 * k), pos2(item.w - pad, item.h - pad));
        self.draw_progress(painter, f, face, bar, done);
        let number = Letters { size: 64.0 * k, line: 64.0 * k, font: theme::medium };
        let top = bar.min.y - (12.0 + 64.0) * k;
        face.write(painter, pos2(pad, top), &count_text(list), number, if list.part() >= 1.0 { t.accent } else { t.text }, false);
        let title = Letters { size: 36.0 * k, line: 41.0 * k, font: theme::medium };
        let name = if item.name.is_empty() { NAMELESS } else { &item.name };
        let fits = ((top - pad) / title.line).floor().clamp(1.0, 2.0) as usize;
        let words = self.measure(name, title, item.w - 2.0 * pad, fits);
        face.write(painter, pos2(pad, pad), &words.text, title, t.text, false);
    }

    /// The middle of the picture, as much of it as there is room for.
    fn draw_small_picture(&mut self, painter: &Painter, f: Frame<'_>, face: Face, at: Rect, task: &Task, edge: Stroke) {
        let Some(item) = self.picture_of(task.picture.as_ref()).cloned() else { return };
        let Some(m) = self.doc.media(&item) else { return };
        let pixels = at.width() * face.k * self.ctx.pixels_per_point() * 2.0;
        let texture = if m.kind == crate::board::MediaKind::File { None } else { self.doc.pictures.get(&m, pixels, 0.0) };
        face.fill(painter, at, theme::RADIUS - 1.0, f.t.raised, edge);
        let Some(texture) = texture else { return };
        let c = item.crop;
        let seen = vec2(m.width * (c[2] - c[0]), m.height * (c[3] - c[1])).max(Vec2::splat(1e-3));
        // the part of what is seen of it that has the shape of the small one
        let part = at.size() / seen;
        let part = part / part.max_elem();
        let uv = |p: Pos2| {
            let v = (p - at.center()) / at.size() * part;
            pos2(c[0] + (c[2] - c[0]) * (0.5 + v.x), c[1] + (c[3] - c[1]) * (0.5 + v.y))
        };
        let mut mesh = Mesh::with_texture(texture);
        for p in rounded(at, [theme::RADIUS - 1.0; 4]) {
            mesh.vertices.push(egui::epaint::Vertex { pos: face.at(p), uv: uv(p), color: Color32::WHITE });
        }
        for n in 2..mesh.vertices.len() as u32 {
            mesh.indices.extend([0, n - 1, n]);
        }
        painter.add(Shape::mesh(mesh));
        painter.add(Shape::closed_line(face.block(at, theme::RADIUS - 1.0), edge));
    }
}

pub const NEW_TASK: &str = "New task";
const ADD_TASK: &str = "Add task";
fn count_text(list: &Tasks) -> String {
    let (done, all) = list.count();
    if all > 0 { format!("{done}/{all}") } else { String::new() }
}
fn hidden_text(n: usize) -> String {
    format!("{n} hidden")
}

fn plus(painter: &Painter, at: Pos2, face: Face, colour: Color32) -> Shape {
    let size = (16.0 * face.k).clamp(4.0, 96.0);
    let galley = painter.layout_no_wrap(icon::PLUS.into(), theme::icon_font(size), colour);
    let shape = egui::epaint::TextShape::new(at - galley.size() / 2.0, galley, colour).with_angle_and_anchor(face.rot.to_radians(), Align2::CENTER_CENTER);
    Shape::Text(shape)
}

fn draw_dots(painter: &Painter, face: Face, middle: Pos2, colour: Color32) {
    for x in [-2.5, 2.5] {
        for y in [-5.0, 0.0, 5.0] {
            painter.circle_filled(face.at(middle + vec2(x, y)), 1.1 * face.k, colour);
        }
    }
}

/// `done` goes from 0 to 1 while it is ticked.
fn draw_tick(painter: &Painter, face: Face, middle: Pos2, done: f32, pointed: bool, t: &theme::Tokens) {
    let r = Rect::from_center_size(middle, Vec2::splat(BOX - 2.0));
    let edge = if pointed { t.accent } else { t.border_control };
    if done < 1.0 {
        face.fill(painter, r, theme::RADIUS, Color32::TRANSPARENT, Stroke::new(1.5 * face.k, edge));
    }
    if done > 0.0 {
        let p = faded(painter, done);
        face.fill(&p, r, theme::RADIUS, t.accent, Stroke::new(1.5 * face.k, t.accent));
        let line = [vec2(-4.0, 0.4), vec2(-1.2, 3.2), vec2(4.0, -2.8)].map(|v| face.at(middle + v));
        p.add(Shape::line(line.to_vec(), Stroke::new(2.0 * face.k, t.on_accent)));
    }
}
