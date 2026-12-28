//! The board and what is drawn on it. A drawing has a history of its own (ink), which the undo of the board leaves alone:
//! an item only says which drawing is its own.

use super::{Board, Content, FULL_CROP, Item, ItemId, folders, rotate};
use crate::ink::{Ink, InkId};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::sync::Arc;

/// Where the units that something is drawn in lie on the board.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// This point of its own lies in `centre`.
    mid: Pos2,
    centre: Pos2,
    scale: Vec2,
    rot: f32,
}
impl Place {
    /// The units are those of the board.
    pub const BOARD: Self = Self { mid: Pos2::ZERO, centre: Pos2::ZERO, scale: Vec2::splat(1.0), rot: 0.0 };

    pub fn of(i: &Item) -> Self {
        let c = i.crop;
        let mid = i.origin() + vec2((c[0] + c[2]) / 2.0 * i.w, (c[1] + c[3]) / 2.0 * i.h);
        Self { mid, centre: i.centre(), scale: vec2(i.sx, i.sy), rot: i.rot }
    }
    pub fn to_own(self, p: Pos2) -> Pos2 {
        let v = rotate(p - self.centre, -self.rot);
        self.mid + vec2(v.x / self.scale.x, v.y / self.scale.y)
    }
    pub fn to_board(self, p: Pos2) -> Pos2 {
        let v = p - self.mid;
        self.centre + rotate(vec2(v.x * self.scale.x, v.y * self.scale.y), self.rot)
    }
    /// Units of the board for one of its own.
    pub fn unit(self) -> f32 {
        (self.scale.x * self.scale.y).abs().sqrt()
    }
    /// The same where it is largest.
    pub fn most(self) -> f32 {
        self.scale.abs().max_elem()
    }
    /// The smallest upright box in its own units that has all of `r` in it.
    pub fn around(self, r: Rect) -> Rect {
        Rect::from_points(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| self.to_own(p)))
    }
}

impl Item {
    /// Its top left corner in the units it is drawn in.
    pub fn origin(&self) -> Pos2 {
        if let Content::Drawing([x, y]) = self.content { pos2(x, y) } else { Pos2::ZERO }
    }
    pub fn is_drawing(&self) -> bool {
        matches!(self.content, Content::Drawing(_))
    }
    /// All of it, and the part that is not cropped away.
    pub fn own_box(&self) -> Rect {
        Rect::from_min_size(self.origin(), vec2(self.w, self.h))
    }
    pub fn seen_box(&self) -> Rect {
        let (o, c) = (self.origin(), self.crop);
        Rect::from_min_max(o + vec2(c[0] * self.w, c[1] * self.h), o + vec2(c[2] * self.w, c[3] * self.h))
    }
    /// A new one on the board, for lines in the units of the board.
    pub fn drawing(id: ItemId, around: Rect) -> Self {
        Self {
            id,
            content: Content::Drawing(around.min.into()),
            name: "Drawing".into(),
            x: around.center().x,
            y: around.center().y,
            w: around.width(),
            h: around.height(),
            sx: 1.0,
            sy: 1.0,
            rot: 0.0,
            crop: FULL_CROP,
            group: 0,
            tie: 0,
            fence: 0,
            ink: 0,
            ink_hidden: false,
        }
    }
    /// A drawing on the board is exactly as large as what is drawn. The lines stay where they are.
    fn fit_to(&mut self, b: Rect) {
        let place = Place::of(self);
        self.set_centre(place.to_board(b.center()));
        self.content = Content::Drawing(b.min.into());
        (self.w, self.h) = (b.width().max(1e-3), b.height().max(1e-3));
    }
}

impl Board {
    pub fn load_inks(&mut self, inks: Vec<(InkId, Ink)>) {
        for (id, ink) in inks {
            self.next_id = self.next_id.max(id + 1);
            self.inks.insert(id, ink.read());
        }
    }
    /// Those that belong to something in `items`, for a file or a copy.
    pub fn inks_of<'a>(&self, items: impl Iterator<Item = &'a Item>) -> Vec<(InkId, Ink)> {
        items.filter_map(|i| Some((i.ink, self.inks.get(&i.ink)?.clone()))).collect()
    }
    /// Items from elsewhere bring theirs along.
    pub fn bring_inks(&mut self, items: &mut [Item], inks: Vec<(InkId, Ink)>) {
        let mut inks: HashMap<InkId, Ink> = inks.into_iter().collect();
        for i in items.iter_mut().filter(|i| i.ink != 0) {
            i.ink = inks.remove(&i.ink).map_or(0, |ink| self.keep(ink.read()));
        }
    }
    /// Copies get a history of their own from here on.
    pub(super) fn copy_inks(&mut self, items: &mut [Item]) {
        for i in items.iter_mut().filter(|i| i.ink != 0) {
            i.ink = self.inks.get(&i.ink).cloned().map_or(0, |ink| self.keep(ink));
        }
    }
    fn keep(&mut self, ink: Ink) -> InkId {
        let id = self.new_id();
        self.inks.insert(id, ink);
        id
    }
    pub fn ink(&self, item: &Item) -> Option<&Ink> {
        self.inks.get(&item.ink)
    }
    pub fn ink_of(&self, id: ItemId) -> Option<&Ink> {
        self.ink(self.get(id)?)
    }

    /// Something happened to a drawing. Not a step for the undo of the board.
    pub fn change_ink(&mut self, id: ItemId, change: impl FnOnce(&mut Ink)) {
        let Some(n) = self.index(id) else { return };
        if !self.inks.contains_key(&self.items[n].ink) {
            let ink = self.keep(Ink::default());
            Arc::make_mut(&mut Arc::make_mut(&mut self.items)[n]).ink = ink;
        }
        if let Some(ink) = self.inks.get_mut(&self.items[n].ink) {
            change(ink);
        }
        self.fit_drawings();
        self.refresh();
        self.revision += 1;
    }
    /// The item gets another drawing. A step for the undo of the board, which has the old one back.
    pub fn replace_ink(&mut self, id: ItemId, ink: Ink) {
        let ink = self.keep(ink);
        self.edit_items(&[id].into(), |i| i.ink = ink);
        self.fit_drawings();
        self.refresh();
    }
    /// A drawing that was hidden shows again when one draws on it. No step: the undo of the board is not about drawing.
    pub fn show_ink(&mut self, id: ItemId) {
        if let Some(n) = self.index(id).filter(|n| self.items[*n].ink_hidden) {
            Arc::make_mut(&mut Arc::make_mut(&mut self.items)[n]).ink_hidden = false;
            self.revision += 1;
        }
    }
    pub(super) fn fit_drawings(&mut self) {
        let off: Vec<(usize, Rect)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.is_drawing())
            .filter_map(|(n, i)| Some((n, self.inks.get(&i.ink)?.bounds()?)).filter(|(_, b)| *b != i.own_box()))
            .collect();
        if !off.is_empty() {
            let items = Arc::make_mut(&mut self.items);
            for (n, b) in off {
                Arc::make_mut(&mut items[n]).fit_to(b);
            }
        }
    }
    /// What was drawn on since an older step stays drawn on: undoing a move must not take the drawing.
    pub(super) fn keep_new_inks(&mut self, before: &[Arc<Item>]) {
        let had: HashMap<ItemId, InkId> = before.iter().filter(|i| i.ink != 0).map(|i| (i.id, i.ink)).collect();
        if self.items.iter().any(|i| i.ink == 0 && had.contains_key(&i.id)) {
            for i in Arc::make_mut(&mut self.items).iter_mut().filter(|i| i.ink == 0) {
                if let Some(ink) = had.get(&i.id) {
                    Arc::make_mut(i).ink = *ink;
                }
            }
        }
        self.fit_drawings();
        folders::tidy(&mut self.items, &mut self.folders);
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_item;
    use super::*;
    use crate::ink::Stroke;

    fn line(from: [f32; 2], to: [f32; 2]) -> Arc<Stroke> {
        let mut s = Stroke::new(false, 4.0, 1.0, 1.0, 1.0, [9, 9, 9]);
        s.points = vec![[from[0], from[1], 1.0], [to[0], to[1], 1.0]];
        Arc::new(s)
    }
    fn drawn(b: &mut Board, id: ItemId, s: Arc<Stroke>) {
        b.change_ink(id, |ink| {
            let r = ink.start_round(1);
            ink.add(Some(s), r);
        });
    }
    fn count(b: &Board, id: ItemId) -> usize {
        b.ink_of(id).map_or(0, |i| i.shown().len())
    }

    #[test]
    fn a_place_is_found_also_cropped_mirrored_and_turned() {
        let mut i = test_item(1, 300.0, -40.0);
        (i.sx, i.sy, i.rot, i.crop) = (-2.0, 1.5, 30.0, [0.25, 0.0, 0.75, 0.5]);
        let p = Place::of(&i);
        for c in i.corners() {
            assert!(i.seen_box().expand(1e-2).contains(p.to_own(c)));
            assert!((p.to_board(p.to_own(c)) - c).length() < 1e-2);
        }
        assert!((p.to_own(i.centre()) - i.seen_box().center()).length() < 1e-3);
    }

    #[test]
    fn undoing_a_move_leaves_the_drawing_and_undoing_a_deletion_of_the_history_brings_it_back() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0)]);
        b.edit_items(&[1].into(), |i| i.x = 50.0);
        drawn(&mut b, 1, line([0.0, 0.0], [20.0, 0.0]));
        assert!(b.undo());
        assert_eq!((b.get(1).unwrap().x, count(&b, 1)), (0.0, 1));
        assert!(b.redo() && count(&b, 1) == 1);
        drawn(&mut b, 1, line([0.0, 5.0], [20.0, 5.0]));
        b.replace_ink(1, Ink::with_base(b.ink_of(1).unwrap().shown().to_vec()));
        assert_eq!((count(&b, 1), b.ink_of(1).unwrap().has_history()), (2, false));
        b.replace_ink(1, Ink::default());
        assert_eq!(count(&b, 1), 0);
        b.undo();
        b.undo();
        assert_eq!((count(&b, 1), b.ink_of(1).unwrap().has_history()), (2, true));
    }

    #[test]
    fn a_drawing_grows_with_its_lines_which_stay_where_they_are() {
        let mut b = Board::default();
        let id = b.new_id();
        b.add(vec![Item::drawing(id, Rect::from_min_max(pos2(98.0, 98.0), pos2(142.0, 102.0)))], vec![]);
        drawn(&mut b, id, line([100.0, 100.0], [140.0, 100.0]));
        b.edit_items(&[id].into(), |i| (i.sx, i.sy, i.rot, i.x) = (2.0, 2.0, 90.0, 500.0));
        let on_board = Place::of(b.get(id).unwrap()).to_board(pos2(100.0, 100.0));
        drawn(&mut b, id, line([100.0, 100.0], [100.0, 300.0]));
        let i = b.get(id).unwrap();
        assert!((Place::of(i).to_board(pos2(100.0, 100.0)) - on_board).length() < 0.01);
        assert!((i.h - 204.0).abs() < 0.5 && (i.w - 44.0).abs() < 0.5, "{} x {}", i.w, i.h);
        // back to before it was moved: the frame still fits all of it
        b.undo();
        assert!((b.get(id).unwrap().h - 204.0).abs() < 0.5);
        assert!(b.bounds().unwrap().height() > 200.0);
    }

    #[test]
    fn a_copy_has_a_history_of_its_own() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0)]);
        drawn(&mut b, 1, line([0.0, 0.0], [20.0, 0.0]));
        b.select(Some(1), false);
        b.duplicate_selected();
        let copy = *b.selection.iter().next().unwrap();
        drawn(&mut b, copy, line([0.0, 9.0], [20.0, 9.0]));
        assert_eq!((count(&b, 1), count(&b, copy)), (1, 2));
        // and so has one that is brought to another board
        let mut items = vec![b.get(copy).unwrap().clone()];
        let inks = b.inks_of(items.iter());
        let mut other = Board::new(vec![]);
        other.bring_inks(&mut items, inks);
        other.add(items, vec![]);
        assert_eq!(count(&other, copy), 2);
    }
}
