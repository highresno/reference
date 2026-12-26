//! The frame around what is selected: a thin line, whose points come forward near the pointer.

use crate::board::rotate;
use crate::theme::Tokens;
use egui::{CursorIcon, Painter, Pos2, Shape, Stroke, Vec2, vec2};

/// How near a point or a side the pointer takes hold of it.
const POINT: f32 = 11.0;
const SIDE: f32 = 6.0;
/// Outside a corner, for turning.
const TURN: f32 = 26.0;
/// A picture smaller than this on screen has its points outside, so it can still be taken hold of.
const SMALL: f32 = 64.0;
/// A side shorter than this has no point.
const SHORT: f32 = 46.0;
const LEAST: f32 = 5.0;
const ARC: f32 = 17.0;

/// -1, 0 or 1 on each axis, from the middle of the frame.
type Point = Vec2;
const POINTS: [Point; 8] = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0), vec2(0.0, -1.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(-1.0, 0.0)];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grip {
    /// A corner or a side.
    Scale(Point),
    /// Outside a corner.
    Turn(Point),
}

pub fn is_side(p: Point) -> bool {
    p.x == 0.0 || p.y == 0.0
}

/// A frame, turned or not. On the board or on the screen.
#[derive(Clone, Copy, Debug)]
pub struct Handles {
    pub middle: Pos2,
    pub half: Vec2,
    /// Degrees, clockwise.
    pub turned: f32,
}

impl Handles {
    /// Top left, top right, bottom right, bottom left.
    pub fn new(c: [Pos2; 4]) -> Self {
        let across = c[1] - c[0];
        Self { middle: c[0] + (c[2] - c[0]) / 2.0, half: vec2(across.length(), (c[3] - c[0]).length()) / 2.0, turned: across.angle().to_degrees() }
    }
    pub fn corners(&self) -> [Pos2; 4] {
        [0, 1, 2, 3].map(|i| self.at(POINTS[i]))
    }
    pub fn at(&self, p: Point) -> Pos2 {
        self.middle + rotate(p * self.half, self.turned)
    }
    fn small(&self) -> bool {
        self.half.min_elem() * 2.0 < SMALL
    }
    /// Where the line and the points are drawn, on the screen.
    fn drawn(&self) -> Self {
        let out = ((SMALL - self.half.min_elem() * 2.0) / 6.0).clamp(0.0, 7.0);
        Self { half: self.half + Vec2::splat(out), ..*self }
    }
    fn has(&self, p: Point) -> bool {
        let size = self.half * 2.0;
        match (p.x == 0.0, p.y == 0.0) {
            (true, _) => size.x > SHORT,
            (_, true) => size.y > SHORT,
            _ => size.min_elem() > LEAST,
        }
    }

    /// What the pointer would take hold of.
    pub fn grip(&self, p: Pos2, turns: bool) -> Option<Grip> {
        let drawn = self.drawn();
        let q = rotate(p - self.middle, -self.turned);
        let inside = q.x.abs() < self.half.x && q.y.abs() < self.half.y;
        if !(self.small() && inside) {
            let far = |s: &Point| (q - *s * drawn.half).length();
            if let Some(s) = POINTS.into_iter().filter(|s| self.has(*s) && far(s) < POINT).min_by(|a, b| far(a).total_cmp(&far(b))) {
                return Some(Grip::Scale(s));
            }
            // anywhere along a side
            let beside = vec2(q.x.abs(), q.y.abs()) - drawn.half;
            if beside.x.abs() < SIDE && beside.y < 0.0 {
                return Some(Grip::Scale(vec2(q.x.signum(), 0.0)));
            }
            if beside.y.abs() < SIDE && beside.x < 0.0 {
                return Some(Grip::Scale(vec2(0.0, q.y.signum())));
            }
        }
        let outside = |s: &Point| {
            let d = (q - *s * drawn.half) * *s;
            d.x > -4.0 && d.y > -4.0 && d.length() < TURN
        };
        POINTS[..4].iter().find(|s| turns && self.has(**s) && outside(s)).map(|s| Grip::Turn(*s))
    }

    /// The pointer over a grip, or while it is held.
    pub fn cursor(&self, grip: Grip, held: bool) -> CursorIcon {
        match grip {
            Grip::Turn(_) if held => CursorIcon::Grabbing,
            Grip::Turn(_) => CursorIcon::Grab,
            // the nearest of the four arrows there are
            Grip::Scale(s) => match ((s.angle().to_degrees() + self.turned) / 45.0).round().rem_euclid(4.0) as i32 {
                0 => CursorIcon::ResizeHorizontal,
                1 => CursorIcon::ResizeNwSe,
                2 => CursorIcon::ResizeVertical,
                _ => CursorIcon::ResizeNeSw,
            },
        }
    }

    pub fn draw_line(&self, painter: &Painter, t: &Tokens) {
        let c = self.drawn().corners().to_vec();
        painter.add(Shape::closed_line(c.clone(), Stroke::new(3.25, t.halo)));
        painter.add(Shape::closed_line(c, Stroke::new(1.25, t.accent)));
    }
    /// The points and arcs near the pointer, the nearer the clearer.
    pub fn draw_points(&self, painter: &Painter, pointer: Pos2, turns: bool, t: &Tokens) {
        let drawn = self.drawn();
        let grip = self.grip(pointer, turns);
        let line = |points: Vec<Pos2>, width: f32, n: f32| {
            painter.add(Shape::line(points.clone(), Stroke::new(width + 2.0, t.halo.gamma_multiply(n))));
            painter.add(Shape::line(points, Stroke::new(width, t.accent.gamma_multiply(n))));
        };
        if let Some(Grip::Scale(s)) = grip
            && is_side(s)
        {
            let along = vec2(s.y.abs(), s.x.abs());
            line(vec![drawn.at(s - along), drawn.at(s + along)], 3.0, 1.0);
        }
        for s in POINTS.into_iter().filter(|s| self.has(*s)) {
            let at = drawn.at(s);
            let n = (1.35 - (pointer - at).length() / 110.0).clamp(0.0, 1.0);
            if n == 0.0 {
                continue;
            }
            if turns && !is_side(s) && n > 0.3 {
                let to = s.angle().to_degrees() + self.turned;
                let arc = (-7..=7).map(|i| at + rotate(vec2(ARC, 0.0), to + i as f32 * 6.0)).collect();
                line(arc, if grip == Some(Grip::Turn(s)) { 4.0 } else { 2.0 }, n);
            }
            dot(painter, at, if is_side(s) { 4.5 } else { 6.0 } * n, n, grip == Some(Grip::Scale(s)), t);
        }
    }
}

/// `hot` is what would be taken hold of.
pub fn dot(painter: &Painter, at: Pos2, radius: f32, opacity: f32, hot: bool, t: &Tokens) {
    let (fill, edge) = if hot { (t.on_accent, t.accent) } else { (t.accent, t.on_accent) };
    let stroke = Stroke::new(if hot { 2.0 } else { 1.25 }, edge.gamma_multiply(opacity));
    painter.circle(at, radius + if hot { 1.0 } else { 0.0 }, fill.gamma_multiply(opacity), stroke);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2};

    fn frame(w: f32, h: f32, turned: f32) -> Handles {
        Handles { middle: pos2(500.0, 400.0), half: vec2(w, h) / 2.0, turned }
    }

    #[test]
    fn every_point_is_found_also_on_a_turned_frame() {
        for turned in [0.0, 30.0, -100.0] {
            let f = frame(300.0, 200.0, turned);
            for s in POINTS {
                assert_eq!(f.grip(f.at(s), true), Some(Grip::Scale(s)));
            }
            assert_eq!(f.grip(f.at(vec2(1.0, 0.5)), true), Some(Grip::Scale(vec2(1.0, 0.0))));
            assert_eq!(f.grip(f.at(vec2(1.08, 1.12)), true), Some(Grip::Turn(vec2(1.0, 1.0))));
            assert_eq!(f.grip(f.at(vec2(1.08, 1.12)), false), None);
            assert_eq!(f.grip(f.middle, true), None);
        }
    }

    #[test]
    fn a_small_picture_can_still_be_moved() {
        let f = frame(30.0, 20.0, 0.0);
        for s in POINTS {
            assert_eq!(f.grip(f.at(s * 0.95), true), None);
        }
        assert_eq!(f.grip(f.drawn().at(vec2(1.0, 1.0)), true), Some(Grip::Scale(vec2(1.0, 1.0))));
    }

    #[test]
    fn corners_give_the_same_frame_back() {
        let c = frame(300.0, 200.0, 30.0).corners();
        assert!(Handles::new(c).corners().iter().zip(c).all(|(a, b)| (*a - b).length() < 1e-2));
        let r = Rect::from_min_max(pos2(0.0, 0.0), pos2(30.0, 20.0));
        assert_eq!(Handles::new([r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]).turned, 0.0);
    }

    #[test]
    fn the_arrow_follows_the_turn() {
        let right = Grip::Scale(vec2(1.0, 0.0));
        assert_eq!(frame(300.0, 200.0, 0.0).cursor(right, false), CursorIcon::ResizeHorizontal);
        assert_eq!(frame(300.0, 200.0, 90.0).cursor(right, false), CursorIcon::ResizeVertical);
        assert_eq!(frame(300.0, 200.0, 0.0).cursor(Grip::Scale(vec2(-1.0, 1.0)), false), CursorIcon::ResizeNeSw);
    }
}
