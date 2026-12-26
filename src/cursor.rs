//! Pointers of our own, for what no system has one for: turning, and arrows that follow a turned frame.

use egui::CustomCursorImage;
use std::collections::HashMap;

/// Side of a pointer, in points. What it points at is the middle.
const SIZE: f32 = 28.0;
/// Degrees between two pointers that are drawn apart.
const STEP: f32 = 5.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Arrow {
    /// Straight, with a head at both ends.
    Scale,
    /// Bent around a corner.
    Turn,
}

/// Drawn once each: the system is given a new pointer only when the picture is another one.
#[derive(Default)]
pub struct Cursors(HashMap<(Arrow, i32, u16), CustomCursorImage>);

impl Cursors {
    /// `to` is where it points, in degrees clockwise from the right.
    pub fn get(&mut self, arrow: Arrow, to: f32, pixels_per_point: f32) -> Option<CustomCursorImage> {
        // both ends of a straight arrow are the same
        let around = if arrow == Arrow::Scale { 180.0 } else { 360.0 };
        let step = ((to / STEP).round() as i32).rem_euclid((around / STEP) as i32);
        let side = (SIZE * pixels_per_point).round().clamp(16.0, 256.0) as u16;
        let key = (arrow, step, side);
        if !self.0.contains_key(&key) {
            self.0.insert(key, draw(arrow, step as f32 * STEP, side)?);
        }
        self.0.get(&key).cloned()
    }
}

fn draw(arrow: Arrow, to: f32, side: u16) -> Option<CustomCursorImage> {
    use resvg::{tiny_skia, usvg};
    let d = match arrow {
        Arrow::Scale => "M5 14H23M9 10L5 14L9 18M19 10L23 14L19 18",
        Arrow::Turn => "M11 5A12 12 0 0 1 11 23M15.5 4.5L11 5L12.6 9.4M15.5 23.5L11 23L12.6 18.6",
    };
    // dark with a light edge, so it is seen on any picture
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}"><g transform="rotate({to} 14 14)" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="{d}" stroke="#fff" stroke-width="4.5"/><path d="{d}" stroke="#111" stroke-width="2"/></g></svg>"##
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
    let mut map = tiny_skia::Pixmap::new(side.into(), side.into())?;
    let scale = f32::from(side) / SIZE;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut map.as_mut());
    let rgba: Vec<u8> = map
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(CustomCursorImage { rgba: rgba.into(), size: [side; 2], hotspot: [side / 2; 2] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_pointer_is_drawn_once_and_follows_the_turn() {
        let mut c = Cursors::default();
        let mut get = |arrow, to, scale| c.get(arrow, to, scale).unwrap();
        let right = get(Arrow::Turn, 0.0, 1.0);
        assert!(right.rgba.chunks(4).any(|p| p[3] == 255 && p[0] < 40) && right.rgba.chunks(4).any(|p| p[3] == 255 && p[0] > 240));
        assert!(Arc::ptr_eq(&right.rgba, &get(Arrow::Turn, 361.0, 1.0).rgba));
        assert_ne!(right.rgba, get(Arrow::Turn, 180.0, 1.0).rgba);
        assert!(Arc::ptr_eq(&get(Arrow::Scale, 45.0, 1.0).rgba, &get(Arrow::Scale, -135.0, 1.0).rgba));
        assert_eq!((get(Arrow::Scale, 0.0, 1.5).size, get(Arrow::Scale, 0.0, 1.5).hotspot), ([42; 2], [21; 2]));
    }
}
