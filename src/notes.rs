//! Notes: writing and drawing them.

use crate::app::App;
use crate::board::{Content, Item, rotate};
use crate::theme::{self, Tokens};
use egui::{Key, Pos2, Rect, Shape, Stroke, Vec2, vec2};

const TEXT: f32 = 22.0;
const PAD: f32 = 16.0;
const WIDTH: f32 = 320.0;

/// What a note is called in the panel and in search.
pub fn name_of(text: &str) -> String {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Note");
    first.chars().take(40).collect()
}

impl App {
    /// Size of a new note with this text in it.
    pub fn note_size(&self, text: &str) -> (f32, f32) {
        let wrap = WIDTH - 2.0 * PAD;
        let h = self.ctx.fonts_mut(|f| f.layout(text.to_string(), theme::sans(TEXT), egui::Color32::WHITE, wrap).size().y);
        (WIDTH, (h + 2.0 * PAD).max(64.0))
    }

    pub fn draw_note(&self, painter: &egui::Painter, area: Rect, item: &Item, text: &str, t: &Tokens) {
        let quad = item.corners().map(|c| self.view.to_screen(area, c));
        painter.add(Shape::convex_polygon(quad.to_vec(), t.note, Stroke::new(1.0, t.border)));
        let scale = self.view.now.zoom * item.sx.abs();
        // letters are drawn in steps of size, so zooming does not fill the letter memory
        let size = TEXT * scale;
        if size < 3.0 {
            return;
        }
        let step = if size < 24.0 { size.ceil() } else { (size / 8.0).ceil() * 8.0 }.min(160.0);
        let k = step / TEXT;
        let galley = painter.layout(text.to_string(), theme::sans(step), t.text, (item.w - 2.0 * PAD) * k);
        let at = quad[0] + rotate(Vec2::splat(PAD) * scale, item.rot);
        let mut shape = Shape::Text(egui::epaint::TextShape::new(Pos2::ZERO, galley, t.text).with_angle(item.rot.to_radians()));
        shape.transform(egui::emath::TSTransform::new(at.to_vec2(), size / step));
        painter.add(shape);
    }

    pub fn note_editor(&mut self, area: Rect) {
        let Some((id, mut text, first)) = self.canvas.note.take() else { return };
        let Some(item) = self.doc.board.get(id).cloned() else { return };
        let t = self.tokens();
        let scale = (self.view.now.zoom * item.sx.abs()).max(0.4);
        // it is written upright, in the middle of where it lies
        let at = self.view.to_screen(area, item.centre()) - vec2(item.w, item.h) * scale / 2.0;
        let mut done = false;
        let shown = egui::Area::new(egui::Id::unique("note")).order(egui::Order::Middle).fixed_pos(at).constrain(false).show(&self.ctx, |ui| {
            // as wide as the note, also at the edge of the window
            ui.set_max_width(item.w * scale);
            egui::Frame::new().fill(t.note).stroke(Stroke::new(1.5, t.accent)).inner_margin(PAD * scale).show(ui, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .font(theme::sans(TEXT * scale))
                        .frame(egui::Frame::NONE)
                        .desired_rows(1)
                        .desired_width((item.w - 2.0 * PAD) * scale)
                        .hint_text("Write a note"),
                );
                if first {
                    r.request_focus();
                }
                done = r.lost_focus() && !first;
            })
        });
        let h = shown.response.rect.height() / scale;
        if (h - item.h).abs() > 1.0 && h.is_finite() {
            self.doc.board.edit_items(&[id].into(), |i| {
                let top = i.centre() - rotate(vec2(0.0, i.half().y), i.rot);
                i.h = h;
                i.set_centre(top + rotate(vec2(0.0, i.half().y), i.rot));
            });
        }
        // what is written lies on the board at once, so saving and closing take it along
        if !matches!(&item.content, Content::Note(t) if *t == text) {
            self.doc.board.edit_items(&[id].into(), |i| {
                i.content = Content::Note(text.clone());
                i.name = name_of(&text);
            });
        }
        self.canvas.note = Some((id, text, false));
        if done || self.ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.finish_note();
        }
    }
    pub fn finish_note(&mut self) {
        let Some((id, text, _)) = self.canvas.note.take() else { return };
        if text.trim().is_empty() {
            self.doc.board.edit(|items| items.retain(|i| i.id != id));
            self.doc.board.selection.remove(&id);
        }
        self.doc.board.commit();
        self.ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
    }
}
