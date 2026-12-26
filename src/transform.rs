//! Move, scale and rotate what is selected: with the mouse, or like Create and Blender with M, S and R.

use crate::board::{Item, rotate};
use egui::{Pos2, Rect, Vec2, vec2};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Move,
    Scale,
    Rotate,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Axis {
    X,
    Y,
}

/// Something that is going on right now.
pub struct Transform {
    pub kind: Kind,
    /// Started with a key: follows the pointer without a button, a click confirms.
    pub modal: bool,
    pub start: HashMap<u64, Arc<Item>>,
    bounds: Rect,
    /// Fixed point for scaling and rotating.
    pub pivot: Pos2,
    centre: Pos2,
    from: Pos2,
    /// Started while the pointer was elsewhere: it counts from where the pointer comes in.
    pub waiting: bool,
    pub axis: Option<Axis>,
    pub typed: String,
    turned: f32,
    last_angle: Option<f32>,
}

fn axis_of_number(a: Option<Axis>) -> &'static str {
    if a == Some(Axis::Y) { "Y" } else { "X" }
}

#[derive(Default, Clone, Copy)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Default)]
pub struct Outcome {
    pub items: HashMap<u64, Item>,
    pub label: String,
    /// Lines to show where it snapped: x or y on the board.
    pub guides: Vec<(Axis, f32)>,
}

impl Transform {
    /// `bounds` is what is seen of the items: with a folder there is a frame around them.
    pub fn new(kind: Kind, modal: bool, items: Vec<Arc<Item>>, bounds: Option<Rect>, from: Pos2, pivot: Option<Pos2>) -> Option<Self> {
        let bounds = bounds.or_else(|| crate::board::union(items.iter().map(|i| i.bounds())))?;
        Some(Self {
            kind,
            modal,
            pivot: pivot.unwrap_or(bounds.center()),
            centre: bounds.center(),
            bounds,
            start: items.into_iter().map(|i| (i.id, i)).collect(),
            from,
            waiting: false,
            axis: None,
            typed: String::new(),
            turned: 0.0,
            last_angle: None,
        })
    }

    /// The pointer is here now, and nothing has moved because of it.
    pub fn place(&mut self, at: Pos2) {
        self.from = at;
        self.waiting = false;
    }
    /// Where on the board it was taken hold of.
    pub fn taken_at(&self) -> Pos2 {
        self.from
    }
    pub fn number(&self) -> Option<f32> {
        self.typed.parse().ok()
    }

    /// Where everything is with the pointer at `p`. `others` are the bounds it can snap to with Ctrl.
    pub fn at(&mut self, p: Pos2, held: Held, others: &[Rect], reach: f32) -> Outcome {
        let number = self.number();
        let p = if self.waiting { self.from } else { p };
        let mut out = Outcome::default();
        match self.kind {
            Kind::Move => {
                let mut d = p - self.from;
                let mut axis = self.axis;
                if let Some(n) = number {
                    // a number without an axis is sideways
                    let a = *axis.get_or_insert(Axis::X);
                    d = if a == Axis::X { vec2(n, 0.0) } else { vec2(0.0, n) };
                }
                if axis.is_none() && held.shift {
                    axis = Some(if d.x.abs() >= d.y.abs() { Axis::X } else { Axis::Y });
                }
                match axis {
                    Some(Axis::X) => d.y = 0.0,
                    Some(Axis::Y) => d.x = 0.0,
                    None => {}
                }
                if held.ctrl && number.is_none() {
                    d += self.snap(d, axis, others, reach, &mut out.guides);
                }
                for i in self.start.values() {
                    let mut n = (**i).clone();
                    n.set_centre(i.centre() + d);
                    out.items.insert(n.id, n);
                }
                out.label = format!("X {:.0}  Y {:.0}", d.x, d.y);
            }
            Kind::Scale => {
                let pivot = if held.alt && !self.modal { self.centre } else { self.pivot };
                let (a, b) = (self.from - pivot, p - pivot);
                let mut k = if self.modal { b.length() / a.length().max(1e-3) } else { b.dot(a) / a.length_sq().max(1e-6) };
                if held.ctrl {
                    k = (k * 20.0).round() / 20.0;
                }
                let mut k = if k.is_finite() { k.clamp(0.001, 1000.0) } else { 1.0 };
                if let Some(n) = number.filter(|n| n.is_finite()) {
                    // below zero mirrors, as in Create
                    k = (n / 100.0).abs().clamp(0.001, 1000.0).copysign(n);
                }
                for i in self.start.values() {
                    let mut n = (**i).clone();
                    let mut offset = i.centre() - pivot;
                    // one axis: the item's own when it is alone, so a turned picture is not skewed
                    match self.axis {
                        None => {
                            offset *= k;
                            n.sx *= k;
                            n.sy *= k;
                        }
                        Some(Axis::X) => {
                            offset.x *= k;
                            n.sx *= k;
                        }
                        Some(Axis::Y) => {
                            offset.y *= k;
                            n.sy *= k;
                        }
                    }
                    n.set_centre(pivot + offset);
                    out.items.insert(n.id, n);
                }
                out.label = format!("{:.0}%", k * 100.0);
            }
            Kind::Rotate => {
                let angle = |q: Pos2| (q - self.pivot).angle().to_degrees();
                let now = angle(p);
                // count whole rounds, both ways
                let step = now - self.last_angle.unwrap_or_else(|| angle(self.from));
                self.turned += (step + 180.0).rem_euclid(360.0) - 180.0;
                self.last_angle = Some(now);
                let mut a = number.unwrap_or(self.turned);
                let single = if self.start.len() == 1 { self.start.values().next().map(|i| i.rot) } else { None };
                if held.ctrl && number.is_none() {
                    let base = single.unwrap_or(0.0);
                    a = ((base + a) / 15.0).round() * 15.0 - base;
                }
                for i in self.start.values() {
                    let mut n = (**i).clone();
                    n.rot = (i.rot + a + 180.0).rem_euclid(360.0) - 180.0;
                    n.set_centre(self.pivot + rotate(i.centre() - self.pivot, a));
                    out.items.insert(n.id, n);
                }
                out.label = format!("{:.1}°", single.unwrap_or(0.0) + a);
            }
        }
        if !self.typed.is_empty() {
            out.label = match (self.kind, axis_of_number(self.axis)) {
                (Kind::Scale, _) => format!("{}_ %", self.typed),
                (Kind::Rotate, _) => format!("{}_ °", self.typed),
                (Kind::Move, a) => format!("{a} {}_", self.typed),
            };
        }
        out
    }

    fn snap(&self, d: Vec2, axis: Option<Axis>, others: &[Rect], reach: f32, guides: &mut Vec<(Axis, f32)>) -> Vec2 {
        let b = self.bounds.translate(d);
        let best = |mine: [f32; 3], theirs: &dyn Fn(&Rect) -> [f32; 3], gap: &dyn Fn(&Rect) -> [(f32, usize); 2]| {
            let mut found: Option<(f32, f32)> = None;
            let mut offer = |delta: f32, line: f32| {
                if delta.abs() <= reach && found.is_none_or(|f| delta.abs() < f.0.abs()) {
                    found = Some((delta, line));
                }
            };
            for o in others {
                for t in theirs(o) {
                    for m in mine {
                        offer(t - m, t);
                    }
                }
                // side by side with the same gap as arranged rows
                for (t, m) in gap(o) {
                    offer(t - mine[m], t);
                }
            }
            found
        };
        let g = crate::board::GAP;
        let mut out = Vec2::ZERO;
        if axis != Some(Axis::Y)
            && let Some((dx, line)) = best([b.min.x, b.center().x, b.max.x], &|o| [o.min.x, o.center().x, o.max.x], &|o| [(o.max.x + g, 0), (o.min.x - g, 2)])
        {
            out.x = dx;
            guides.push((Axis::X, line));
        }
        if axis != Some(Axis::X)
            && let Some((dy, line)) = best([b.min.y, b.center().y, b.max.y], &|o| [o.min.y, o.center().y, o.max.y], &|o| [(o.max.y + g, 0), (o.min.y - g, 2)])
        {
            out.y = dy;
            guides.push((Axis::Y, line));
        }
        out
    }
}

/// Change the crop without the picture moving on the board.
pub fn set_crop(item: &mut Item, crop: [f32; 4]) {
    let middle = |c: [f32; 4]| vec2(((c[0] + c[2]) / 2.0 - 0.5) * item.w * item.sx, ((c[1] + c[3]) / 2.0 - 0.5) * item.h * item.sy);
    let d = rotate(middle(crop) - middle(item.crop), item.rot);
    item.crop = crop;
    item.set_centre(item.centre() + d);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::test_item;
    use egui::pos2;

    fn go(kind: Kind, modal: bool, items: Vec<Item>, from: Pos2, to: Pos2, pivot: Option<Pos2>, typed: &str, held: Held) -> HashMap<u64, Item> {
        let mut t = Transform::new(kind, modal, items.into_iter().map(Arc::new).collect(), None, from, pivot).unwrap();
        t.typed = typed.into();
        t.at(to, held, &[Rect::from_min_max(pos2(200.0, -25.0), pos2(300.0, 25.0))], 10.0).items
    }

    #[test]
    fn a_corner_scales_around_the_opposite_one() {
        let i = &go(Kind::Scale, false, vec![test_item(1, 0.0, 0.0)], pos2(50.0, 25.0), pos2(150.0, 75.0), Some(pos2(-50.0, -25.0)), "", Held::default())[&1];
        assert!((i.sx - 2.0).abs() < 1e-4);
        assert!((i.bounds().min - pos2(-50.0, -25.0)).length() < 1e-3);
    }

    #[test]
    fn typed_values_win_over_the_pointer() {
        let i = &go(Kind::Rotate, true, vec![test_item(1, 0.0, 0.0)], pos2(1.0, 0.0), pos2(0.0, 1.0), None, "45", Held::default())[&1];
        assert_eq!(i.rot, 45.0);
        let i = &go(Kind::Scale, true, vec![test_item(1, 0.0, 0.0)], pos2(1.0, 0.0), pos2(9.0, 1.0), None, "50", Held::default())[&1];
        assert_eq!(i.sx, 0.5);
        let i = &go(Kind::Scale, true, vec![test_item(1, 0.0, 0.0)], pos2(1.0, 0.0), pos2(9.0, 1.0), None, "-100", Held::default())[&1];
        assert_eq!((i.sx, i.sy), (-1.0, -1.0));
    }

    #[test]
    fn nothing_jumps_when_the_pointer_comes_in_from_outside() {
        let mut t = Transform::new(Kind::Move, true, vec![Arc::new(test_item(1, 0.0, 0.0))], None, pos2(400.0, 300.0), None).unwrap();
        t.waiting = true;
        assert_eq!(t.at(pos2(9.0, 9.0), Held::default(), &[], 1.0).items[&1].x, 0.0);
        t.place(pos2(9.0, 9.0));
        assert_eq!(t.at(pos2(12.0, 9.0), Held::default(), &[], 1.0).items[&1].x, 3.0);
    }

    #[test]
    fn ctrl_snaps_to_the_neighbour() {
        // 100 wide, its right edge ends 3 from the neighbour's left edge
        let i = &go(Kind::Move, false, vec![test_item(1, 0.0, 0.0)], pos2(0.0, 0.0), pos2(147.0, 2.0), None, "", Held { ctrl: true, ..Default::default() })[&1];
        assert_eq!((i.x, i.y), (150.0, 0.0));
    }

    #[test]
    fn cropping_leaves_the_picture_where_it_is() {
        let mut i = test_item(1, 10.0, 0.0);
        i.sx = -2.0; // mirrored: the left half of the file is on the right
        set_crop(&mut i, [0.0, 0.0, 0.5, 1.0]);
        assert_eq!(i.bounds(), Rect::from_min_max(pos2(10.0, -25.0), pos2(110.0, 25.0)));
        set_crop(&mut i, crate::board::FULL_CROP);
        assert_eq!((i.x, i.y), (10.0, 0.0));
    }
}
