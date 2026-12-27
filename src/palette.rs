//! Palettes: colours from the pictures, kept on the board as a card. Which colours say most, and how the card looks.

use crate::app::App;
use crate::board::{Content, Item, rotate};
use crate::theme::{self, Tokens, icon};
use egui::{Align2, Color32, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

pub type Rgb = [u8; 3];

/// One colour on the card, before scaling.
pub const CELL: f32 = 46.0;
/// The part to hold it by.
const GRIP: f32 = 20.0;
const PER_ROW: usize = 6;
/// Where the pointer holds a new card.
pub const HELD_AT: Pos2 = pos2(GRIP / 2.0, CELL / 2.0);
/// As many as a swipe gives.
const MOST: usize = 6;
/// Closer than this two colours look the same (distance in Oklab).
const ALIKE: f32 = 0.07;

pub fn hex(c: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}
pub fn colour32(c: Rgb) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}
/// What can be read on it.
fn on(c: Rgb) -> Color32 {
    let l = c.map(linear);
    if 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2] > 0.18 { Color32::from_rgb(17, 17, 19) } else { Color32::WHITE }
}
pub fn size(colours: usize) -> Vec2 {
    vec2(GRIP + CELL * colours.min(PER_ROW) as f32, CELL * colours.div_ceil(PER_ROW).max(1) as f32)
}
fn cell(n: usize) -> Rect {
    Rect::from_min_size(pos2(GRIP + CELL * (n % PER_ROW) as f32, CELL * (n / PER_ROW) as f32), Vec2::splat(CELL))
}

// ---------- which colours ----------

fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
type Lab = [f32; 3];
fn oklab(c: Rgb) -> Lab {
    let [r, g, b] = c.map(linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s]
}
fn apart(a: Lab, b: Lab) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

struct Group {
    /// The sample nearest to its middle: a colour that is really in the picture.
    at: usize,
    lab: Lab,
    part: f32,
}

fn groups(labs: &[Lab], most: usize) -> Vec<Group> {
    let Some(first) = labs.first() else { return vec![] };
    let mut middles = vec![*first];
    let mut near: Vec<f32> = labs.iter().map(|l| apart(*l, *first)).collect();
    while middles.len() < most {
        let Some((far, d)) = near.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)) else { break };
        if d < 0.015 {
            break;
        }
        middles.push(labs[far]);
        for (n, l) in near.iter_mut().zip(labs) {
            *n = n.min(apart(*l, labs[far]));
        }
    }
    let nearest = |l: Lab, middles: &[Lab]| middles.iter().map(|m| apart(l, *m)).enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0));
    for _ in 0..7 {
        let mut sums = vec![([0.0f32; 3], 0.0f32); middles.len()];
        for l in labs {
            let s = &mut sums[nearest(*l, &middles).0];
            (0..3).for_each(|n| s.0[n] += l[n]);
            s.1 += 1.0;
        }
        for (m, (sum, n)) in middles.iter_mut().zip(sums) {
            if n > 0.0 {
                *m = sum.map(|v| v / n);
            }
        }
    }
    let mut out: Vec<(usize, usize, f32)> = vec![(0, 0, f32::MAX); middles.len()];
    for (n, l) in labs.iter().enumerate() {
        let (g, d) = nearest(*l, &middles);
        out[g].0 += 1;
        if d < out[g].2 {
            (out[g].1, out[g].2) = (n, d);
        }
    }
    out.into_iter().filter(|g| g.0 > 0).map(|(n, at, _)| Group { at, lab: labs[at], part: n as f32 / labs.len() as f32 }).collect()
}

/// The colours that say most about `samples`, in the order they were crossed: common, strong and unlike each other.
pub fn along(samples: &[Rgb]) -> Vec<Rgb> {
    let step = (samples.len() as f32 / 900.0).max(1.0);
    let some: Vec<Rgb> = (0..).map(|n| (n as f32 * step) as usize).take_while(|n| *n < samples.len()).map(|n| samples[n]).collect();
    let labs: Vec<Lab> = some.iter().map(|c| oklab(*c)).collect();
    let all = groups(&labs, 14);
    let mut taken: Vec<&Group> = vec![];
    while taken.len() < MOST {
        let score = |g: &Group| {
            let d = taken.iter().map(|t| apart(t.lab, g.lab)).fold(1.0, f32::min);
            if d < ALIKE { 0.0 } else { d * g.part.powf(0.3) * (0.35 + 3.0 * g.lab[1].hypot(g.lab[2])) }
        };
        match all.iter().map(|g| (g, score(g))).max_by(|a, b| a.1.total_cmp(&b.1)) {
            Some((g, s)) if s > 0.0 => taken.push(g),
            _ => break,
        }
    }
    taken.sort_by_key(|g| g.at);
    taken.into_iter().map(|g| some[g.at]).collect()
}

// ---------- the card ----------

impl Item {
    pub fn colours(&self) -> Option<&[Rgb]> {
        if let Content::Palette(c) = &self.content { Some(c) } else { None }
    }
    /// A place on the board as a place on the card.
    fn on_card(&self, p: Pos2) -> Pos2 {
        let v = rotate(p - self.centre(), -self.rot);
        pos2(v.x / self.sx + self.w / 2.0, v.y / self.sy + self.h / 2.0)
    }
    fn off_card(&self, p: Pos2) -> Pos2 {
        self.centre() + rotate(vec2((p.x - self.w / 2.0) * self.sx, (p.y - self.h / 2.0) * self.sy), self.rot)
    }
    /// Which of its colours lies there.
    pub fn colour_at(&self, p: Pos2) -> Option<usize> {
        let p = self.on_card(p);
        (0..self.colours()?.len()).find(|n| cell(*n).contains(p))
    }
    /// Between which colours something dropped there goes.
    pub fn colour_slot(&self, p: Pos2) -> usize {
        let p = self.on_card(p);
        let row = (p.y / CELL).max(0.0) as usize;
        let across = ((p.x - GRIP) / CELL).round().clamp(0.0, PER_ROW as f32) as usize;
        (row * PER_ROW + across).min(self.colours().map_or(0, <[Rgb]>::len))
    }
    /// The card grows or shrinks to the right and down; its corner stays.
    pub fn set_colours(&mut self, colours: Vec<Rgb>) {
        let corner = self.off_card(Pos2::ZERO);
        let s = size(colours.len());
        (self.w, self.h) = (s.x, s.y);
        self.content = Content::Palette(colours);
        self.set_centre(self.centre() + (corner - self.off_card(Pos2::ZERO)));
    }
    /// Move it so that this place on the card lies there.
    pub fn hold_at(&mut self, on_card: Pos2, p: Pos2) {
        self.set_centre(self.centre() + (p - self.off_card(on_card)));
    }
}

/// A rectangle with its own rounding in every corner, clockwise from top left.
pub fn rounded(r: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    let mut out = vec![];
    for (n, (c, radius)) in corners.into_iter().zip(radii).enumerate() {
        if radius <= 0.0 {
            out.push(c);
            continue;
        }
        let inward = [vec2(1.0, 1.0), vec2(-1.0, 1.0), vec2(-1.0, -1.0), vec2(1.0, -1.0)][n];
        for step in 0..=6 {
            let a = std::f32::consts::FRAC_PI_2 * (n as f32 + 2.0 + step as f32 / 6.0);
            out.push(c + inward * radius + vec2(a.cos(), a.sin()) * radius);
        }
    }
    out
}

impl App {
    pub fn draw_palette(&self, painter: &egui::Painter, area: Rect, item: &Item, t: &Tokens) {
        let Some(colours) = item.colours() else { return };
        let scale = self.view.now.zoom * item.sx.abs();
        let shape = |r: Rect, radii: [f32; 4]| -> Vec<Pos2> { rounded(r, radii).into_iter().map(|p| self.view.to_screen(area, item.off_card(p))).collect() };
        let round = theme::RADIUS_POPOVER;
        let whole = Rect::from_min_size(Pos2::ZERO, size(colours.len()));
        painter.add(Shape::convex_polygon(shape(whole, [round; 4]), t.menu, Stroke::new(1.0, t.border)));
        for x in [-2.5, 2.5] {
            for y in [-5.0, 0.0, 5.0] {
                painter.circle_filled(self.view.to_screen(area, item.off_card(HELD_AT + vec2(x, y))), 1.1 * scale, t.muted);
            }
        }
        let rows = colours.len().div_ceil(PER_ROW);
        let last_in = |row: usize| ((row + 1) * PER_ROW).min(colours.len()) - 1;
        for (n, c) in colours.iter().enumerate() {
            let row = n / PER_ROW;
            // each goes on under the next one, so nothing shines through between them
            let r = cell(n).union(cell(last_in(row)));
            let top = if row == 0 { round } else { 0.0 };
            let bottom = if row + 1 == rows && last_in(row) == row * PER_ROW + PER_ROW.min(colours.len()) - 1 { round } else { 0.0 };
            painter.add(Shape::convex_polygon(shape(r, [0.0, top, bottom, 0.0]), colour32(*c), Stroke::NONE));
        }
        let copied = self.canvas.copied.filter(|c| c.0 == item.id).map(|c| c.1);
        if let Some((n, c)) = copied.and_then(|n| Some((n, *colours.get(n)?))) {
            painter.text(self.view.to_screen(area, item.off_card(cell(n).center())), Align2::CENTER_CENTER, icon::CHECK, theme::icon_font((18.0 * scale).clamp(6.0, 64.0)), on(c));
        }
        if let Some((n, c)) = self.canvas.pointed_colour.filter(|c| c.0 == item.id).and_then(|p| Some((p.1, *colours.get(p.1)?))) {
            painter.add(Shape::closed_line(shape(cell(n).shrink(1.5), [0.0; 4]), Stroke::new(2.0, on(c).gamma_multiply(0.7))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::test_item;

    fn card(colours: usize) -> Item {
        let mut i = test_item(1, 0.0, 0.0);
        i.set_colours((0..colours).map(|n| [n as u8, 0, 0]).collect());
        i
    }

    #[test]
    fn a_swipe_gives_the_real_colours_in_the_order_they_were_crossed() {
        let (red, blue, green) = ([200, 20, 30], [20, 40, 200], [30, 160, 60]);
        let swipe: Vec<Rgb> = [red, blue, green].into_iter().flat_map(|c| (0..200).map(move |n| [c[0] + n % 3, c[1], c[2]])).collect();
        let got = along(&swipe);
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(got.iter().all(|c| swipe.contains(c)));
        assert!(got[0][0] > 190 && got[1][2] > 190 && got[2][1] > 150, "{got:?}");
        assert_eq!(along(&[red]), [red]);
        assert!(along(&[]).is_empty());
    }

    #[test]
    fn colours_are_found_where_they_are_seen() {
        let mut i = card(8);
        assert_eq!((i.w, i.h), (GRIP + 6.0 * CELL, 2.0 * CELL));
        (i.x, i.y, i.sx, i.sy, i.rot) = (300.0, -40.0, 2.5, 2.5, 30.0);
        for n in 0..8 {
            assert_eq!(i.colour_at(i.off_card(cell(n).center())), Some(n));
        }
        assert_eq!(i.colour_at(i.off_card(HELD_AT)), None);
        assert_eq!(i.colour_at(i.off_card(cell(9).center())), None);
        assert_eq!(i.colour_slot(i.off_card(cell(2).left_center())), 2);
        assert_eq!(i.colour_slot(i.off_card(cell(5).right_center())), 6);
    }

    #[test]
    fn the_corner_stays_when_a_colour_goes() {
        let mut i = card(8);
        (i.sx, i.sy, i.rot) = (0.5, 0.5, 90.0);
        let corner = i.corners()[0];
        i.set_colours(vec![[1, 2, 3]]);
        assert!((i.corners()[0] - corner).length() < 0.01);
        assert_eq!((i.w, i.h), (GRIP + CELL, CELL));
    }

    #[test]
    fn hex_has_six_figures() {
        assert_eq!(hex([0, 10, 255]), "#000AFF");
    }
}
