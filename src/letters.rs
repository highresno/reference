//! Text on the cards of the board: it is sharp in every size and breaks at the same letters, however near one is.

use crate::app::App;
use crate::board::{Item, ItemId, rotate};
use crate::palette::rounded;
use crate::theme;
use egui::emath::TSTransform;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Color32, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke};
use std::sync::Arc;

/// Letters smaller than this on the screen can't be read.
const LEAST: f32 = 7.0;

/// A kind of text on a card.
#[derive(Clone, Copy)]
pub struct Letters {
    pub size: f32,
    pub line: f32,
    pub font: fn(f32) -> FontId,
}
/// What most of the text on a card is written in.
pub const BODY: Letters = Letters { size: 14.0, line: 20.0, font: theme::sans };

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
        BODY.size * self.k < LEAST
    }
    pub fn block(&self, r: Rect, radius: f32) -> Vec<Pos2> {
        rounded(r, [radius; 4]).into_iter().map(|p| self.at(p)).collect()
    }
    pub fn fill(&self, painter: &Painter, r: Rect, radius: f32, fill: Color32, edge: Stroke) {
        painter.add(Shape::convex_polygon(self.block(r, radius.min(r.width() / 2.0).min(r.height() / 2.0)), fill, edge));
    }
    /// An icon with its middle there.
    pub fn sign(&self, painter: &Painter, at: Pos2, sign: char, size: f32, colour: Color32) {
        let galley = painter.layout_no_wrap(sign.into(), theme::icon_font((size * self.k).clamp(4.0, 96.0)), colour);
        let shape = egui::epaint::TextShape::new(self.at(at) - galley.size() / 2.0, galley, colour).with_angle_and_anchor(self.rot.to_radians(), Align2::CENTER_CENTER);
        painter.add(Shape::Text(shape));
    }
    /// The letters are made in steps of size, so zooming does not fill the letter memory.
    pub fn write(&self, painter: &Painter, at: Pos2, text: &str, letters: Letters, colour: Color32, struck: bool) {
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
    /// It is being written in now, a list, a note or a calendar.
    pub fn writes_in(&self, id: ItemId) -> bool {
        self.written_in() == Some(id)
    }
    pub fn face(&self, area: Rect, item: &Item) -> Face {
        // it is written upright, in the middle of where it lies
        let rot = if self.writes_in(item.id) { 0.0 } else { item.rot };
        let corner = self.view.to_screen(area, item.centre()) - rotate(item.half() * self.view.now.zoom, rot);
        Face { corner, k: self.view.now.zoom * item.sx.abs(), rot }
    }
    pub fn measure(&self, text: &str, letters: Letters, width: f32, most: usize) -> Words {
        let mut job = letters.job(text, 1.0, Color32::WHITE, false, width);
        if most > 0 {
            job.wrap = TextWrapping { max_rows: most, max_width: width, ..Default::default() };
        }
        let galley: Arc<Galley> = self.ctx.fonts_mut(|f| f.layout_job(job));
        let lines: Vec<String> = galley.rows.iter().map(|r| r.text().trim_end().to_string()).collect();
        Words { lines: lines.len().max(1), width: galley.size().x, text: lines.join("\n") }
    }
}
