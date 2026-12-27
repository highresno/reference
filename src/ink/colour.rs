//! Picking a colour: a round disc with one slider under it. Around the disc is which colour, from the middle and out how
//! strong. The slider is how bright.

use crate::palette::{Rgb, colour32};
use crate::theme::Tokens;
use egui::epaint::Vertex;
use egui::{Color32, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::f32::consts::TAU;

/// Hue in degrees, and how strong and how bright, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub h: f32,
    pub s: f32,
    pub v: f32,
}

impl Hsv {
    pub fn rgb(self) -> Rgb {
        [5.0, 3.0, 1.0].map(|n: f32| {
            let k = (n + self.h / 60.0) % 6.0;
            ((self.v - self.v * self.s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
        })
    }
    /// Grey has no hue and black has nothing: those keep what they had.
    pub fn of(c: Rgb, was: Self) -> Self {
        let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
        let v = r.max(g).max(b);
        let d = v - r.min(g).min(b);
        if d == 0.0 {
            return Self { h: was.h, s: if v > 0.0 { 0.0 } else { was.s }, v };
        }
        let sixth = if v == r {
            (g - b) / d + 6.0
        } else if v == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        Self { h: sixth * 60.0 % 360.0, s: d / v, v }
    }
}

/// With or without #, three figures or six.
pub fn read_hex(text: &str) -> Option<Rgb> {
    let t = text.trim().trim_start_matches('#');
    if !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(t, 16).ok()?;
    match t.len() {
        6 => Some([(n >> 16) as u8, (n >> 8) as u8, n as u8]),
        3 => Some([(n >> 8) as u8 * 17, (n >> 4 & 15) as u8 * 17, (n & 15) as u8 * 17]),
        _ => None,
    }
}

fn knob(ui: &Ui, at: Pos2, r: f32, fill: Color32) {
    let p = ui.painter();
    p.circle_filled(at, r + 1.0, Color32::from_black_alpha(110));
    p.circle(at, r - 1.0, fill, Stroke::new(2.0, Color32::WHITE));
}

/// True = it was changed.
pub fn disc(ui: &mut Ui, size: f32, now: &mut Hsv) -> bool {
    const AROUND: u32 = 120;
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColorWell, true, "Color"));
    let (c, radius) = (rect.center(), size / 2.0);
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex { pos: c, uv: Pos2::ZERO, color: Color32::WHITE });
    for n in 0..AROUND {
        let part = n as f32 / AROUND as f32;
        let colour = colour32(Hsv { h: part * 360.0, s: 1.0, v: 1.0 }.rgb());
        mesh.vertices.push(Vertex { pos: c + Vec2::angled(part * TAU) * (radius - 0.5), uv: Pos2::ZERO, color: colour });
        mesh.indices.extend([0, n + 1, (n + 1) % AROUND + 1]);
    }
    ui.painter().add(Shape::mesh(mesh));
    // the edge of a mesh is rough; a ring of short lines in the same colours is not
    for n in 0..AROUND {
        let at = |n: u32| c + Vec2::angled(n as f32 / AROUND as f32 * TAU) * (radius - 0.8);
        let colour = colour32(Hsv { h: (n as f32 + 0.5) / AROUND as f32 * 360.0, s: 1.0, v: 1.0 }.rgb());
        ui.painter().line_segment([at(n), at(n + 1)], Stroke::new(1.6, colour));
    }
    let mut changed = false;
    if r.is_pointer_button_down_on()
        && let Some(p) = r.interact_pointer_pos()
    {
        let d = (p - c) / radius;
        let far = d.length();
        if far >= 0.02 {
            now.h = d.angle().to_degrees().rem_euclid(360.0);
        }
        now.s = if far < 0.04 { 0.0 } else { far.min(1.0) };
        if now.v < 0.12 {
            now.v = 1.0; // from black, a colour on the disc is that colour
        }
        changed = true;
    }
    knob(ui, c + Vec2::angled(now.h.to_radians()) * now.s * (radius - 1.0), 8.0, colour32(now.rgb()));
    changed
}

/// How bright, in the colour that it is about.
pub fn brightness(ui: &mut Ui, width: f32, now: &mut Hsv) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 16.0), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Brightness"));
    let bar = rect.shrink2(vec2(0.0, 1.0));
    let full = colour32(Hsv { v: 1.0, ..*now }.rgb());
    let round = bar.height() / 2.0;
    ui.painter().rect_filled(Rect::from_min_max(bar.min, pos2(bar.min.x + 2.0 * round, bar.max.y)), round, Color32::BLACK);
    ui.painter().rect_filled(Rect::from_min_max(pos2(bar.max.x - 2.0 * round, bar.min.y), bar.max), round, full);
    let middle = bar.shrink2(vec2(round, 0.0));
    let mut mesh = Mesh::default();
    for (x, colour) in [(middle.min.x, Color32::BLACK), (middle.max.x, full)] {
        mesh.colored_vertex(pos2(x, middle.min.y), colour);
        mesh.colored_vertex(pos2(x, middle.max.y), colour);
    }
    mesh.indices.extend([0, 1, 2, 1, 2, 3]);
    ui.painter().add(Shape::mesh(mesh));
    let changed = pulled(&r, middle).inspect(|t| now.v = *t).is_some();
    knob(ui, pos2(middle.min.x + middle.width() * now.v, middle.center().y), 8.0, colour32(now.rgb()));
    changed
}

/// Where the pointer has it, 0..1.
fn pulled(r: &Response, along: Rect) -> Option<f32> {
    r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on()).map(|p| ((p.x - along.min.x) / along.width()).clamp(0.0, 1.0))
}

/// The plain slider of the pen, 0..1.
pub fn track(ui: &mut Ui, t: &Tokens, width: f32, at: f32, name: &str) -> (Option<f32>, Response) {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 20.0), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, name));
    let bar = Rect::from_center_size(rect.center(), vec2(width, 10.0));
    ui.painter().rect_filled(bar, 5.0, t.text.gamma_multiply(0.14));
    let inner = bar.shrink2(vec2(5.0, 0.0));
    let new = pulled(&r, inner);
    ui.painter().circle_filled(pos2(inner.min.x + inner.width() * new.unwrap_or(at).clamp(0.0, 1.0), bar.center().y), 6.0, t.text);
    (new, r)
}

/// A colour to press.
pub fn swatch(ui: &mut Ui, t: &Tokens, size: f32, c: Rgb, name: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let edge = if r.hovered() { t.text } else { t.text.gamma_multiply(0.25) };
    ui.painter().rect(rect, crate::theme::RADIUS, colour32(c), Stroke::new(1.0, edge), StrokeKind::Inside);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_go_there_and_back() {
        let start = Hsv { h: 200.0, s: 0.4, v: 1.0 };
        for c in [[255, 90, 60], [0, 0, 255], [18, 200, 190], [255, 255, 255], [120, 120, 120], [0, 0, 0]] {
            assert_eq!(Hsv::of(c, start).rgb(), c);
        }
        assert_eq!((Hsv::of([0, 0, 0], start).h, Hsv::of([0, 0, 0], start).s), (200.0, 0.4));
        assert_eq!(Hsv::of([9, 9, 9], start).h, 200.0);
    }

    #[test]
    fn hex_is_read_the_ways_it_is_written() {
        assert_eq!(read_hex(" #3dd6A6 "), Some([0x3D, 0xD6, 0xA6]));
        assert_eq!(read_hex("f0b"), Some([255, 0, 0xBB]));
        for bad in ["", "#", "12345", "zzz", "+12345", "1234567"] {
            assert_eq!(read_hex(bad), None, "{bad}");
        }
    }
}
