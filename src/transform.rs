//! Move, scale and rotate what is selected: with the mouse, or like Create and Blender with M, S and R.

use crate::board::{Item, rotate};
use crate::handles::{Grip, Handles, is_side};
use egui::{Pos2, Rect, Vec2, vec2};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Move,
    Scale,
    Rotate,
    /// One cropped picture moves behind its crop, which stands still.
    Slide,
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
    /// Taken by the frame: how it was, and where it was taken.
    pub hold: Option<(Handles, Grip)>,
    /// The picture whose crop changes right now.
    pub cropping: Option<u64>,
    from: Pos2,
    /// Started while the pointer was elsewhere: it counts from where the pointer comes in.
    pub waiting: bool,
    pub axis: Option<Axis>,
    pub typed: String,
    turned: f32,
    /// Degrees it is turned now, with the steps of Ctrl.
    by: f32,
    last_angle: Option<f32>,
}

/// On the board.
const LEAST_SIZE: f32 = 4.0;
/// Part of the picture that is always left.
const LEAST_CROP: f32 = 0.01;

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
    pub fn new(kind: Kind, modal: bool, items: Vec<Arc<Item>>, bounds: Option<Rect>, from: Pos2, hold: Option<(Handles, Grip)>) -> Option<Self> {
        let bounds = bounds.or_else(|| crate::board::union(items.iter().map(|i| i.bounds())))?;
        Some(Self {
            kind,
            modal,
            pivot: bounds.center(),
            hold,
            cropping: None,
            bounds,
            start: items.into_iter().map(|i| (i.id, i)).collect(),
            from,
            waiting: false,
            axis: None,
            typed: String::new(),
            turned: 0.0,
            by: 0.0,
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
    /// The frame around everything while it is turned by its arc.
    pub fn turned_frame(&self) -> Option<Handles> {
        let (frame, _) = self.hold.filter(|_| self.kind == Kind::Rotate)?;
        Some(Handles { turned: frame.turned + self.by, ..frame })
    }
    pub fn number(&self) -> Option<f32> {
        self.typed.parse().ok()
    }

    /// Where everything is with the pointer at `p`. `others` are the bounds it can snap to with Ctrl.
    pub fn at(&mut self, p: Pos2, held: Held, others: &[Rect], reach: f32) -> Outcome {
        let number = self.number();
        let p = if self.waiting { self.from } else { p };
        let mut out = Outcome::default();
        if let (Kind::Scale, Some((frame, Grip::Scale(point)))) = (self.kind, self.hold) {
            return self.pull(frame, point, p, held);
        }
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
                let pivot = self.pivot;
                let (a, b) = (self.from - pivot, p - pivot);
                let mut k = b.length() / a.length().max(1e-3);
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
                    if let Some(axis) = self.axis {
                        reshape(&mut n, i, axis, if self.start.len() == 1 { k.abs() } else { 1.0 });
                    }
                    out.items.insert(n.id, n);
                }
                out.label = format!("{:.0}%", k * 100.0);
            }
            Kind::Slide => {
                for i in self.start.values() {
                    let n = Item { crop: slid_crop(i, rotate(p - self.from, -i.rot)), ..(**i).clone() };
                    self.cropping = Some(n.id);
                    out.items.insert(n.id, n);
                }
                out.label = "Crop".into();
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
                self.by = a;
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
                (Kind::Slide, _) => out.label,
            };
        }
        out
    }

    /// A corner or a side follows the pointer. The opposite one stands still, with Alt the middle does.
    /// Ctrl crops one picture, Shift stretches from a side.
    fn pull(&mut self, frame: Handles, point: Vec2, p: Pos2, held: Held) -> Outcome {
        let mut out = Outcome::default();
        let moved = rotate(p - self.from, -frame.turned);
        self.pivot = if held.alt { frame.middle } else { frame.at(-point) };
        let one = self.start.len() == 1;
        let pictures = self.start.values().all(|i| i.media().is_some());
        let axis_of = if point.x != 0.0 { Axis::X } else { Axis::Y };
        // lists and notes: their letters are never stretched, it is the paper that gets another shape
        let shape = self.start.values().next().filter(|_| one && is_side(point)).and_then(|i| Some((i, i.reshapes(axis_of)?)));
        let text = shape.as_ref().is_some_and(|s| s.0.note() == Some(crate::notes::Kind::Text));
        self.cropping = None;
        if held.ctrl
            && one
            && pictures
            && let Some(i) = self.start.values().next()
        {
            let mut n = (**i).clone();
            set_crop(&mut n, pulled_crop(i, point, moved, held.alt));
            out.label = format!("Crop {:.0} × {:.0}%", (n.crop[2] - n.crop[0]) * 100.0, (n.crop[3] - n.crop[1]) * 100.0);
            self.cropping = Some(n.id);
            out.items.insert(n.id, n);
            return out;
        }
        let arm = point * frame.half * if held.alt { 1.0 } else { 2.0 };
        let k = (arm + moved).dot(arm) / arm.length_sq().max(1e-6);
        // never through the anchor: that would mirror it
        let least = (LEAST_SIZE / (frame.half.max_elem() * 2.0).max(1e-3)).min(1.0);
        let k = if k.is_finite() { k.clamp(least, 1000.0) } else { 1.0 };
        // the side of a text is how long its lines are, also without Shift
        let stretch = is_side(point) && (held.shift && (pictures || shape.is_some()) || text);
        let axis = self.axis.or(stretch.then_some(axis_of));
        let k = shape.filter(|_| axis == Some(axis_of)).map_or(k, |(_, r)| k.clamp(*r.start(), *r.end()));
        let by = match axis {
            None => vec2(k, k),
            Some(Axis::X) => vec2(k, 1.0),
            Some(Axis::Y) => vec2(1.0, k),
        };
        for i in self.start.values() {
            let mut n = (**i).clone();
            // one that lies on its side among several is stretched the other way
            let across = !one && i.rot.to_radians().sin().abs() > 0.7;
            n.sx *= if across { by.y } else { by.x };
            n.sy *= if across { by.x } else { by.y };
            if let Some(axis) = axis {
                reshape(&mut n, i, axis, if one { k } else { 1.0 });
            }
            n.set_centre(self.pivot + rotate(rotate(i.centre() - self.pivot, -frame.turned) * by, frame.turned));
            out.items.insert(n.id, n);
        }
        out.label = format!("{:.0}%", k * 100.0);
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

/// Lists, calendars and notes are not stretched like a picture: the paper gets this much larger, as far as it can, and the letters
/// stay as they are.
fn reshape(n: &mut Item, before: &Item, axis: Axis, by: f32) {
    if let Some(room) = before.reshapes(axis) {
        n.reshape(before, axis, by.clamp(*room.start(), *room.end()));
    } else if before.grows() || before.note().is_some() {
        (n.sx, n.sy) = (before.sx, before.sy);
    }
}

/// The crop when a corner or side is moved, seen from the picture. With `both` the opposite side follows.
fn pulled_crop(i: &Item, point: Vec2, moved: Vec2, both: bool) -> [f32; 4] {
    let mut c = i.crop;
    // a mirrored picture has its left side on the right
    for (k, side, by) in [(0, point.x * i.sx.signum(), moved.x / (i.w * i.sx)), (1, point.y * i.sy.signum(), moved.y / (i.h * i.sy))] {
        if side == 0.0 {
            continue;
        }
        let (before, after) = (c[k], 1.0 - c[k + 2]);
        let least = ((LEAST_CROP - (c[k + 2] - c[k])) / if both { 2.0 } else { 1.0 }).min(0.0);
        let room = if both {
            before.min(after)
        } else if side > 0.0 {
            after
        } else {
            before
        };
        let out = (side * by).clamp(least, room.max(0.0));
        if both || side < 0.0 {
            c[k] -= out;
        }
        if both || side > 0.0 {
            c[k + 2] += out;
        }
    }
    c
}

/// The crop when the picture is moved behind it, as far as there is picture.
fn slid_crop(i: &Item, moved: Vec2) -> [f32; 4] {
    let c = i.crop;
    let x = (-moved.x / (i.w * i.sx)).clamp(-c[0], 1.0 - c[2]);
    let y = (-moved.y / (i.h * i.sy)).clamp(-c[1], 1.0 - c[3]);
    [c[0] + x, c[1] + y, c[2] + x, c[3] + y]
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

    fn go(kind: Kind, modal: bool, items: Vec<Item>, from: Pos2, to: Pos2, typed: &str, held: Held) -> HashMap<u64, Item> {
        let mut t = Transform::new(kind, modal, items.into_iter().map(Arc::new).collect(), None, from, None).unwrap();
        t.typed = typed.into();
        t.at(to, held, &[Rect::from_min_max(pos2(200.0, -25.0), pos2(300.0, 25.0))], 10.0).items
    }

    /// Pull a point of the frame around a 100 x 50 picture, turned and maybe mirrored.
    fn pull(point: Vec2, by: Vec2, held: Held, rot: f32, sx: f32) -> (Handles, Item) {
        let mut i = test_item(1, 10.0, 0.0);
        (i.rot, i.sx) = (rot, sx);
        let frame = Handles::new(i.corners());
        let from = frame.at(point);
        let mut t = Transform::new(Kind::Scale, false, vec![Arc::new(i)], None, from, Some((frame, Grip::Scale(point)))).unwrap();
        (frame, t.at(from + rotate(by, rot), held, &[], 1.0).items.remove(&1).unwrap())
    }
    const POINTS: [Vec2; 8] = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0), vec2(0.0, -1.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(-1.0, 0.0)];

    #[test]
    fn a_point_scales_from_the_opposite_one_and_with_alt_from_the_middle() {
        for point in POINTS {
            for rot in [0.0, 35.0] {
                for alt in [false, true] {
                    let (before, i) = pull(point, point * vec2(50.0, 25.0), Held { alt, ..Default::default() }, rot, 1.0);
                    let after = Handles::new(i.corners());
                    let k = if alt { 2.0 } else { 1.5 };
                    assert!((i.sx - k).abs() < 1e-3 && (i.sy - k).abs() < 1e-3, "{point} {alt} {}", i.sx);
                    let still = if alt { Vec2::ZERO } else { -point };
                    assert!((before.at(still) - after.at(still)).length() < 1e-2, "{point} {alt}");
                }
            }
        }
    }

    #[test]
    fn shift_stretches_from_a_side_only() {
        let shift = Held { shift: true, ..Default::default() };
        let (_, i) = pull(vec2(1.0, 0.0), vec2(50.0, 0.0), shift, 35.0, 1.0);
        assert!((i.sx - 1.5).abs() < 1e-3 && i.sy == 1.0);
        let (_, i) = pull(vec2(1.0, 1.0), vec2(50.0, 25.0), shift, 0.0, 1.0);
        assert_eq!(i.sx, i.sy);
    }

    #[test]
    fn ctrl_crops_and_the_rest_of_the_picture_stands_still() {
        let whole = |i: &Item| {
            let mut i = i.clone();
            set_crop(&mut i, crate::board::FULL_CROP);
            i.centre()
        };
        for point in POINTS {
            for (rot, sx) in [(0.0, 1.0), (35.0, 1.0), (0.0, -1.0)] {
                for alt in [false, true] {
                    let (before, i) = pull(point, -point * vec2(20.0, 10.0), Held { ctrl: true, alt, ..Default::default() }, rot, sx);
                    let after = Handles::new(i.corners());
                    assert!((whole(&i) - pos2(10.0, 0.0)).length() < 1e-2);
                    assert_eq!((i.sx, i.sy), (sx, 1.0));
                    let left = if alt { 0.6 } else { 0.8 };
                    let part = |side: f32| if side == 0.0 { 1.0 } else { left };
                    assert!((after.half - before.half * vec2(part(point.x), part(point.y))).length() < 1e-2, "{point} {alt}");
                    let still = if alt { Vec2::ZERO } else { -point };
                    assert!((before.at(still) - after.at(still)).length() < 1e-2, "{point} {alt} {sx}");
                }
            }
        }
        // no further out than the picture goes
        let (_, i) = pull(vec2(1.0, 1.0), vec2(50.0, 50.0), Held { ctrl: true, ..Default::default() }, 0.0, 1.0);
        assert_eq!(i.crop, crate::board::FULL_CROP);
    }

    #[test]
    fn a_list_gets_wider_and_is_never_stretched() {
        let i = Item { content: crate::board::Content::Tasks(Default::default()), w: 300.0, h: 100.0, ..test_item(1, 0.0, 0.0) };
        let wide = |by: f32, shift: bool| {
            let frame = Handles::new(i.corners());
            let from = pos2(150.0, 0.0);
            let mut t = Transform::new(Kind::Scale, false, vec![Arc::new(i.clone())], None, from, Some((frame, Grip::Scale(vec2(1.0, 0.0))))).unwrap();
            t.at(from + vec2(by, 0.0), Held { shift, ..Default::default() }, &[], 0.0).items.remove(&1).unwrap()
        };
        let n = wide(60.0, true);
        assert_eq!((n.w, n.sx, n.sy), (360.0, 1.0, 1.0));
        assert!((n.bounds().min.x + 150.0).abs() < 1e-3, "the other side stays");
        assert!((wide(5000.0, true).w - 900.0).abs() < 0.1 && (wide(-280.0, true).w - 200.0).abs() < 0.1);
        let n = wide(60.0, false);
        assert_eq!((n.w, n.sx, n.sy), (300.0, 1.2, 1.2));
    }

    #[test]
    fn pulling_past_the_anchor_neither_mirrors_nor_loses_it() {
        let (_, i) = pull(vec2(1.0, 0.0), vec2(-500.0, 0.0), Held::default(), 0.0, 1.0);
        assert!(i.sx > 0.0 && i.half().x * 2.0 > 3.9);
    }

    #[test]
    fn typed_values_win_over_the_pointer() {
        let i = &go(Kind::Rotate, true, vec![test_item(1, 0.0, 0.0)], pos2(1.0, 0.0), pos2(0.0, 1.0), "45", Held::default())[&1];
        assert_eq!(i.rot, 45.0);
        let i = &go(Kind::Scale, true, vec![test_item(1, 0.0, 0.0)], pos2(1.0, 0.0), pos2(9.0, 1.0), "50", Held::default())[&1];
        assert_eq!(i.sx, 0.5);
        let i = &go(Kind::Scale, true, vec![test_item(1, 0.0, 0.0)], pos2(1.0, 0.0), pos2(9.0, 1.0), "-100", Held::default())[&1];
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
        let i = &go(Kind::Move, false, vec![test_item(1, 0.0, 0.0)], pos2(0.0, 0.0), pos2(147.0, 2.0), "", Held { ctrl: true, ..Default::default() })[&1];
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

    #[test]
    fn a_picture_slides_behind_its_crop() {
        let ctrl = Held { ctrl: true, ..Held::default() };
        for (rot, sx) in [(0.0, 1.0), (30.0, 2.0), (-100.0, -1.0)] {
            let mut i = test_item(1, 0.0, 0.0);
            (i.rot, i.sx, i.crop) = (rot, sx, [0.2, 0.2, 0.6, 0.6]);
            let start = i.clone();
            // a point of the picture on the board, from its place in the picture
            let on_board = |i: &Item, u: Vec2| {
                let middle = vec2(i.crop[0] + i.crop[2], i.crop[1] + i.crop[3]) / 2.0;
                i.centre() + rotate((u - middle) * vec2(i.w * i.sx, i.h * i.sy), i.rot)
            };
            let from = pos2(10.0, 10.0);
            let d = rotate(vec2(8.0 * sx, 5.0), rot);
            let n = &go(Kind::Slide, false, vec![i.clone()], from, from + d, "", ctrl)[&1];
            // the crop stands still and the picture follows the pointer
            assert!((n.centre() - start.centre()).length() < 1e-3 && (n.half() - start.half()).length() < 1e-3);
            assert!((on_board(n, vec2(0.3, 0.3)) - on_board(&start, vec2(0.3, 0.3)) - d).length() < 1e-2);
            // and stops where there is no more of it
            let n = &go(Kind::Slide, false, vec![i], from, from + d * 100.0, "", ctrl)[&1];
            assert!(n.crop[0].abs() < 1e-5 && n.crop[1].abs() < 1e-5 && (n.crop[2] - 0.4).abs() < 1e-5 && (n.half() - start.half()).length() < 1e-3);
        }
    }
}
