//! Where on the board we look. The movement is Create's: 10% per wheel notch, 140 ms, 260 ms for a jump.

use crate::theme::{FRAME_TIME, WHEEL_TIME};
use egui::{Pos2, Rect, Vec2, pos2};

const MIN: f32 = 0.005;
const MAX: f32 = 128.0;
const MARGIN: f32 = 0.04;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub zoom: f32,
    pub centre: Pos2,
}

enum Kind {
    /// The board point under the pointer stays there.
    Anchor {
        screen: Vec2,
        world: Pos2,
    },
    Free,
}
struct Anim {
    kind: Kind,
    start: f64,
    time: f64,
    from: Camera,
    to: Camera,
}

pub struct View {
    pub now: Camera,
    /// The user panned or zoomed since this was last cleared.
    pub by_hand: bool,
    anim: Option<Anim>,
}

impl Default for View {
    fn default() -> Self {
        Self { now: Camera { zoom: 1.0, centre: Pos2::ZERO }, by_hand: false, anim: None }
    }
}

fn clamp(z: f32) -> f32 {
    if z.is_finite() { z.clamp(MIN, MAX) } else { 1.0 }
}

impl View {
    /// Advance to `time`. True while it moves.
    pub fn tick(&mut self, time: f64) -> bool {
        let Some(a) = &self.anim else { return false };
        let t = ((time - a.start) / a.time).clamp(0.0, 1.0) as f32;
        let e = 1.0 - (1.0 - t).powi(3);
        // zoom evenly to the eye: by factor, not by amount
        let zoom = a.from.zoom * (a.to.zoom / a.from.zoom).powf(e);
        self.now = match a.kind {
            Kind::Anchor { screen, world } => Camera { zoom, centre: world - screen / zoom },
            Kind::Free => {
                // in step with the zoom, so the target does not swing past the window
                let k = if (a.to.zoom - a.from.zoom).abs() < 1e-6 { e } else { (1.0 / zoom - 1.0 / a.from.zoom) / (1.0 / a.to.zoom - 1.0 / a.from.zoom) };
                Camera { zoom, centre: a.from.centre + (a.to.centre - a.from.centre) * k }
            }
        };
        if t >= 1.0 {
            self.now = a.to;
            self.anim = None;
        }
        self.anim.is_some()
    }
    /// Where it is, or is on its way to.
    pub fn target(&self) -> Camera {
        self.anim.as_ref().map_or(self.now, |a| a.to)
    }

    pub fn to_screen(&self, r: Rect, p: Pos2) -> Pos2 {
        r.center() + (p - self.now.centre) * self.now.zoom
    }
    pub fn to_board(&self, r: Rect, p: Pos2) -> Pos2 {
        self.now.centre + (p - r.center()) / self.now.zoom
    }
    pub fn rect_to_screen(&self, r: Rect, b: Rect) -> Rect {
        Rect::from_min_max(self.to_screen(r, b.min), self.to_screen(r, b.max))
    }

    pub fn pan(&mut self, d: Vec2) {
        self.by_hand = true;
        self.anim = None;
        self.now.centre -= d / self.now.zoom;
    }
    pub fn zoom_by(&mut self, r: Rect, at: Pos2, factor: f32, time: Option<f64>) {
        let zoom = clamp(self.target().zoom * factor);
        self.zoom_to(r, at, zoom, time.map(|t| (t, WHEEL_TIME)));
    }
    pub fn zoom_to(&mut self, r: Rect, at: Pos2, zoom: f32, time: Option<(f64, f64)>) {
        self.by_hand = true;
        let zoom = clamp(zoom);
        let (screen, world) = (at - r.center(), self.to_board(r, at));
        let to = Camera { zoom, centre: world - screen / zoom };
        match time {
            Some((start, time)) => self.anim = Some(Anim { kind: Kind::Anchor { screen, world }, start, time, from: self.now, to }),
            None => {
                self.anim = None;
                self.now = to;
            }
        }
    }
    pub fn go(&mut self, to: Camera, start: f64) {
        self.anim = Some(Anim { kind: Kind::Free, start, time: FRAME_TIME, from: self.now, to });
    }
    pub fn set(&mut self, to: Camera) {
        self.anim = None;
        self.now = to;
    }
    /// The view in which `b` fills the window.
    pub fn fit(r: Rect, b: Rect) -> Camera {
        Self::fill(r.shrink2(r.size() * MARGIN), b)
    }
    /// The same without air around it.
    pub fn fill(r: Rect, b: Rect) -> Camera {
        let room = r.size();
        Camera { zoom: clamp((room.x / b.width().max(1e-3)).min(room.y / b.height().max(1e-3))), centre: b.center() }
    }
    pub fn load(v: [f32; 3]) -> Self {
        if v.iter().all(|x| x.is_finite()) { Self { now: Camera { zoom: clamp(v[0]), centre: pos2(v[1], v[2]) }, by_hand: false, anim: None } } else { Self::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_point_under_the_pointer_stays() {
        let r = Rect::from_min_size(pos2(10.0, 20.0), Vec2::new(800.0, 600.0));
        let mut v = View::default();
        v.pan(Vec2::new(33.0, -7.0));
        let at = pos2(500.0, 100.0);
        let before = v.to_board(r, at);
        for i in 0..5 {
            v.zoom_by(r, at, 1.1, Some(f64::from(i) * 0.02));
            v.tick(f64::from(i) * 0.02 + 0.01);
        }
        v.tick(10.0);
        assert!((v.to_board(r, at) - before).length() < 0.01);
        assert!((v.now.zoom - 1.1f32.powi(5)).abs() < 0.001);
    }
}
