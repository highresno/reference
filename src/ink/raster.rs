//! Strokes as pixels. The same rules as Create's paint tool: the curve runs through the middles between the points, so a
//! fast mouse still gives a round line. Hard and full flow is one shape with a clean edge; anything else is soft dabs
//! that build up.

use super::Stroke;
use crate::media::Pixels;
use crate::palette::Rgb;
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::sync::Arc;

/// x, y, radius and the length of the line so far.
pub type Dab = [f32; 4];

fn solid(s: &Stroke) -> bool {
    s.flow >= 1.0 && s.hard >= 0.985
}

/// Points in, dabs out.
#[derive(Clone)]
pub struct Walker {
    pub dabs: Vec<Dab>,
    size: f32,
    gap: f32,
    points: usize,
    /// How far the line is drawn, and the last point, which it only comes halfway to.
    at: [f32; 3],
    last: [f32; 3],
    length: f32,
    next: f32,
}
impl Walker {
    pub fn new(s: &Stroke) -> Self {
        Self { dabs: vec![], size: s.size, gap: if solid(s) { 0.2 } else { 0.1 }, points: 0, at: [0.0; 3], last: [0.0; 3], length: 0.0, next: 0.0 }
    }
    fn put(&mut self, [x, y, p]: [f32; 3]) {
        let r = (self.size / 2.0 * p).max(self.size * 0.01);
        self.dabs.push([x, y, r, self.length]);
        self.next = self.length + (r * 2.0 * self.gap).max(self.size * 0.02);
    }
    fn line(&mut self, to: [f32; 3]) {
        let from = self.at;
        let l = (to[0] - from[0]).hypot(to[1] - from[1]);
        if l < self.size * 1e-5 {
            return;
        }
        let began = self.length;
        while self.next <= began + l {
            let t = (self.next - began) / l;
            self.length = self.next;
            self.put(std::array::from_fn(|n| from[n] + (to[n] - from[n]) * t));
        }
        self.length = began + l;
        self.at = to;
    }
    pub fn to(&mut self, p: [f32; 3]) {
        self.points += 1;
        if self.points == 1 {
            (self.at, self.last) = (p, p);
            self.put(p);
            return;
        }
        let (a, c) = (self.at, self.last);
        let mid: [f32; 3] = std::array::from_fn(|n| (c[n] + p[n]) / 2.0);
        let way = (c[0] - a[0]).hypot(c[1] - a[1]) + (mid[0] - c[0]).hypot(mid[1] - c[1]);
        let parts = (way / (self.size * 0.1)).ceil().clamp(1.0, 24.0);
        for i in 1..=parts as usize {
            let t = i as f32 / parts;
            let u = 1.0 - t;
            self.line(std::array::from_fn(|n| u * u * a[n] + 2.0 * u * t * c[n] + t * t * mid[n]));
        }
        self.last = p;
    }
    pub fn end(&mut self) {
        if self.points > 1 {
            self.line(self.last);
            if self.dabs.last().is_some_and(|d| (d[0] - self.last[0]).hypot(d[1] - self.last[1]) > self.size * 1e-3) {
                self.put(self.last);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub dabs: Vec<Dab>,
    pub bounds: Rect,
}
impl Shape {
    pub fn of(s: &Stroke) -> Self {
        let mut w = Walker::new(s);
        s.points.iter().for_each(|p| w.to(*p));
        w.end();
        let bounds = around(&w.dabs);
        Self { dabs: w.dabs, bounds }
    }
}
fn around(dabs: &[Dab]) -> Rect {
    dabs.iter().fold(Rect::NOTHING, |r, d| r.union(Rect::from_center_size(pos2(d[0], d[1]), Vec2::splat(d[2] * 2.0))))
}

/// Which pixels a piece of the drawing is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub min: Pos2,
    /// Pixels for one unit.
    pub k: f32,
    pub w: usize,
    pub h: usize,
}
/// Left, top, right, bottom in pixels, the last two not included.
pub type Part = [usize; 4];
pub const NO_PART: Part = [usize::MAX, usize::MAX, 0, 0];

pub fn both(a: Part, b: Part) -> Part {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}
pub fn is_empty(p: Part) -> bool {
    p[0] >= p[2] || p[1] >= p[3]
}

impl Plane {
    /// Over `rect` with `k` pixels for a unit, but no side above `most`.
    pub fn over(rect: Rect, k: f32, most: u32) -> Self {
        let k = k.min(most as f32 / rect.width().max(rect.height()).max(1e-6)).max(1e-6);
        let side = |v: f32| ((v * k - 1e-3).ceil() as usize).clamp(1, most as usize);
        Self { min: rect.min, k, w: side(rect.width()), h: side(rect.height()) }
    }
    pub fn rect(&self) -> Rect {
        Rect::from_min_size(self.min, vec2(self.w as f32, self.h as f32) / self.k)
    }
    /// The pixels that `r` touches, with a little room for soft edges.
    fn part(&self, r: Rect) -> Part {
        if !(r.width() >= 0.0 && r.height() >= 0.0) {
            return NO_PART;
        }
        let along = |v: f32, from: f32, most: usize, up: f32| ((v - from) * self.k + up).clamp(0.0, most as f32) as usize;
        [along(r.min.x, self.min.x, self.w, -1.0), along(r.min.y, self.min.y, self.h, -1.0), along(r.max.x, self.min.x, self.w, 2.0), along(r.max.y, self.min.y, self.h, 2.0)]
    }
}

/// How much of one stroke lies on each pixel, 0..1.
pub struct Mask {
    pub plane: Plane,
    pub cover: Vec<f32>,
}

impl Mask {
    pub fn new(plane: Plane) -> Self {
        Self { plane, cover: vec![0.0; plane.w * plane.h] }
    }
    pub fn clear(&mut self, part: Part) {
        for y in part[1]..part[3] {
            self.cover[y * self.plane.w + part[0]..y * self.plane.w + part[2]].fill(0.0);
        }
    }
    /// Lay the dabs from number `from` on. Gives back what was touched.
    pub fn lay(&mut self, s: &Stroke, dabs: &[Dab], from: usize) -> Part {
        if from >= dabs.len() {
            return NO_PART;
        }
        if solid(s) { self.lay_solid(dabs, from) } else { self.lay_soft(s, &dabs[from..]) }
    }
    fn lay_solid(&mut self, dabs: &[Dab], from: usize) -> Part {
        let k = self.plane.k;
        let mut touched = NO_PART;
        let mut a = dabs[from.saturating_sub(1)];
        for (n, b) in dabs.iter().enumerate().skip(from) {
            // closer than a pixel says nothing new
            if n > 0 && n + 1 < dabs.len() && (b[0] - a[0]).hypot(b[1] - a[1]) * k < 0.7 && (b[2] - a[2]).abs() * k < 0.1 {
                continue;
            }
            let part = self.plane.part(around(&[a, *b]));
            touched = both(touched, part);
            let px = |d: &Dab| ((d[0] - self.plane.min.x) * k, (d[1] - self.plane.min.y) * k, d[2] * k);
            let ((ax, ay, ar), (bx, by, br)) = (px(&a), px(b));
            let (dx, dy) = (bx - ax, by - ay);
            let long = (dx * dx + dy * dy).max(1e-9);
            for y in part[1]..part[3] {
                let row = &mut self.cover[y * self.plane.w + part[0]..y * self.plane.w + part[2]];
                let fy = y as f32 + 0.5 - ay;
                for (x, c) in row.iter_mut().enumerate() {
                    let fx = (part[0] + x) as f32 + 0.5 - ax;
                    let t = ((fx * dx + fy * dy) / long).clamp(0.0, 1.0);
                    let r = ar + (br - ar) * t;
                    let away = (fx - dx * t).hypot(fy - dy * t);
                    // thinner than a pixel: fainter, not thicker
                    *c = c.max((r.max(0.5) + 0.5 - away).clamp(0.0, 1.0) * (r * 2.0).min(1.0));
                }
            }
            a = *b;
        }
        touched
    }
    fn lay_soft(&mut self, s: &Stroke, dabs: &[Dab]) -> Part {
        let k = self.plane.k;
        let mut touched = NO_PART;
        for d in dabs {
            let real = d[2] * k;
            let r = real.max(0.5);
            let part = self.plane.part(around(&[[d[0], d[1], r / k, 0.0]]));
            touched = both(touched, part);
            let (cx, cy) = ((d[0] - self.plane.min.x) * k, (d[1] - self.plane.min.y) * k);
            let hard = s.hard.min(1.0 - 1.0 / r.max(1.0)).max(0.0);
            let flow = s.flow * (real * 2.0).min(1.0);
            for y in part[1]..part[3] {
                let row = &mut self.cover[y * self.plane.w + part[0]..y * self.plane.w + part[2]];
                let fy = y as f32 + 0.5 - cy;
                for (x, c) in row.iter_mut().enumerate() {
                    let away = ((part[0] + x) as f32 + 0.5 - cx).hypot(fy) / r;
                    if away < 1.0 {
                        *c += (1.0 - *c) * flow * fall(away, hard);
                    }
                }
            }
        }
        touched
    }
}
/// From the middle of a dab, 0, to its edge, 1.
fn fall(away: f32, hard: f32) -> f32 {
    if away <= hard { 1.0 } else { 0.5 + 0.5 * (std::f32::consts::PI * (away - hard) / (1.0 - hard).max(1e-4)).cos() }
}

/// The stroke in `mask`, on what is there. Pixels are premultiplied.
fn blend(under: [u8; 4], cover: f32, s: &Stroke) -> [u8; 4] {
    let a = cover * s.opacity;
    let c = if s.erase { [0.0; 4] } else { [f32::from(s.colour[0]), f32::from(s.colour[1]), f32::from(s.colour[2]), 255.0] };
    std::array::from_fn(|n| (c[n] * a + f32::from(under[n]) * (1.0 - a) + 0.5) as u8)
}

/// The pixels of `part`: the stroke in the mask over `under`, or over nothing.
pub fn compose(mask: &Mask, under: Option<&[u8]>, s: &Stroke, part: Part) -> Vec<u8> {
    let mut out = Vec::with_capacity((part[2] - part[0]) * (part[3] - part[1]) * 4);
    for y in part[1]..part[3] {
        for n in y * mask.plane.w + part[0]..y * mask.plane.w + part[2] {
            let below = under.map_or([0; 4], |u| [u[n * 4], u[n * 4 + 1], u[n * 4 + 2], u[n * 4 + 3]]);
            out.extend(blend(below, mask.cover[n], s));
        }
    }
    out
}

/// More strokes on `pixels`, which are those of `plane`.
pub fn paint(pixels: &mut [u8], plane: Plane, strokes: &[Arc<Stroke>]) {
    for s in strokes {
        let shape = s.shape();
        let part = plane.part(shape.bounds);
        if is_empty(part) {
            continue;
        }
        // only as large as the stroke
        let own = Plane { min: plane.min + vec2(part[0] as f32, part[1] as f32) / plane.k, k: plane.k, w: part[2] - part[0], h: part[3] - part[1] };
        let mut mask = Mask::new(own);
        mask.lay(s, &shape.dabs, 0);
        for y in 0..own.h {
            let row = &mut pixels[((y + part[1]) * plane.w + part[0]) * 4..][..own.w * 4];
            for (p, c) in row.as_chunks_mut::<4>().0.iter_mut().zip(&mask.cover[y * own.w..]) {
                if *c > 0.0 {
                    *p = blend(*p, *c, s);
                }
            }
        }
    }
}
/// Premultiplied, with nothing behind.
pub fn picture(plane: Plane, strokes: &[Arc<Stroke>]) -> Pixels {
    let mut rgba = vec![0; plane.w * plane.h * 4];
    paint(&mut rgba, plane, strokes);
    Pixels { width: plane.w as u32, height: plane.h as u32, rgba }
}

/// Is there a line closer than `near`?
pub fn hit(strokes: &[Arc<Stroke>], p: Pos2, near: f32) -> bool {
    strokes.iter().filter(|s| !s.erase).any(|s| {
        let shape = s.shape();
        shape.bounds.expand(near).contains(p) && shape.dabs.iter().any(|d| (d[0] - p.x).hypot(d[1] - p.y) <= d[2] + near)
    })
}

/// The colour that lies there, where the drawing covers what is under it.
pub fn colour_at(strokes: &[Arc<Stroke>], p: Pos2) -> Option<Rgb> {
    // one pixel, small against every stroke that is there
    let size = strokes.iter().filter(|s| s.shape().bounds.contains(p)).map(|s| s.size).fold(f32::MAX, f32::min);
    if size == f32::MAX {
        return None;
    }
    let k = 8.0 / size;
    let c = picture(Plane { min: p - Vec2::splat(0.5 / k), k, w: 1, h: 1 }, strokes).rgba;
    let whole = |v: u8| (u32::from(v) * 255 / u32::from(c[3].max(1))).min(255) as u8;
    (c[3] > 127).then(|| [whole(c[0]), whole(c[1]), whole(c[2])])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(erase: bool, hard: f32, opacity: f32, flow: f32, points: &[[f32; 3]]) -> Arc<Stroke> {
        let mut s = Stroke::new(erase, 10.0, hard, opacity, flow, [200, 100, 0]);
        s.points = points.to_vec();
        Arc::new(s)
    }
    const ACROSS: [[f32; 3]; 2] = [[10.0, 20.0, 1.0], [50.0, 20.0, 1.0]];
    fn at(p: &Pixels, x: usize, y: usize) -> [u8; 4] {
        p.rgba[(y * p.width as usize + x) * 4..][..4].try_into().unwrap()
    }
    fn plane() -> Plane {
        Plane { min: Pos2::ZERO, k: 1.0, w: 60, h: 40 }
    }

    #[test]
    fn a_hard_line_is_as_wide_as_the_pen_from_end_to_end() {
        let p = picture(plane(), &[stroke(false, 1.0, 1.0, 1.0, &ACROSS)]);
        for (x, y, there) in [(30, 20, true), (30, 15, true), (30, 24, true), (30, 13, false), (30, 26, false), (6, 20, true), (54, 20, true), (3, 20, false), (57, 20, false)] {
            assert_eq!(at(&p, x, y)[3] > 200, there, "{x} {y}");
        }
        assert_eq!(at(&p, 30, 20), [200, 100, 0, 255]);
    }

    #[test]
    fn opacity_counts_once_where_a_line_crosses_itself_and_the_eraser_takes_away() {
        let back = [[10.0, 20.0, 1.0], [50.0, 20.0, 1.0], [10.0, 20.0, 1.0]];
        for hard in [1.0, 0.5] {
            let half = stroke(false, hard, 0.5, 1.0, &back);
            let p = picture(plane(), std::slice::from_ref(&half));
            assert!((126..=129).contains(&at(&p, 25, 20)[3]), "{:?}", at(&p, 25, 20));
            let gone = stroke(true, 1.0, 1.0, 1.0, &[[25.0, 10.0, 1.0], [25.0, 30.0, 1.0]]);
            let p = picture(plane(), &[half, gone]);
            assert_eq!(at(&p, 25, 20)[3], 0);
            assert!(at(&p, 40, 20)[3] > 100);
        }
    }

    #[test]
    fn a_line_drawn_bit_by_bit_is_the_line_drawn_at_once() {
        for (hard, flow) in [(1.0, 1.0), (0.3, 0.6)] {
            let s = stroke(false, hard, 1.0, flow, &[[8.0, 8.0, 0.4], [30.0, 30.0, 1.0], [50.0, 12.0, 0.7]]);
            let mut mask = Mask::new(plane());
            let mut w = Walker::new(&s);
            let mut done = 0;
            for p in &s.points {
                w.to(*p);
                mask.lay(&s, &w.dabs, done);
                done = w.dabs.len();
            }
            w.end();
            mask.lay(&s, &w.dabs, done);
            let bits = compose(&mask, None, &s, [0, 0, 60, 40]);
            let whole = picture(plane(), &[s]).rgba;
            let worst = bits.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 2, "{worst}");
        }
    }

    #[test]
    fn lines_are_found_and_so_is_their_colour() {
        let all = [stroke(false, 1.0, 1.0, 1.0, &ACROSS), stroke(true, 1.0, 1.0, 1.0, &[[45.0, 20.0, 1.0]])];
        assert!(hit(&all, pos2(30.0, 24.0), 0.0) && !hit(&all, pos2(30.0, 30.0), 2.0) && hit(&all, pos2(30.0, 30.0), 6.0));
        assert_eq!(colour_at(&all, pos2(20.0, 22.0)), Some([200, 100, 0]));
        assert_eq!(colour_at(&all, pos2(45.0, 20.0)), None);
        assert_eq!(colour_at(&all, pos2(20.0, 35.0)), None);
    }
}
