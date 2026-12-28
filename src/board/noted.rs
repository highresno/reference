//! Pins in pictures. A pin that stands in a picture has no place of its own: it is where its spot in the picture is,
//! on the same canvas, and goes away with it.

use super::*;
use crate::notes::Kind;

impl Item {
    pub fn is_pin(&self) -> bool {
        self.note() == Some(Kind::Pin)
    }
    /// The picture this pin stands in.
    pub fn stands_in(&self) -> Option<ItemId> {
        self.pin().map(|p| p.on).filter(|on| *on != 0)
    }
    /// A spot in all of the picture, 0..1, as a place on the board.
    pub fn spot(&self, at: [f32; 2]) -> Pos2 {
        let c = self.crop;
        let v = vec2((at[0] - (c[0] + c[2]) / 2.0) * self.w * self.sx, (at[1] - (c[1] + c[3]) / 2.0) * self.h * self.sy);
        self.centre() + rotate(v, self.rot)
    }
    fn spot_at(&self, p: Pos2) -> [f32; 2] {
        let (v, c) = (rotate(p - self.centre(), -self.rot), self.crop);
        [v.x / (self.w * self.sx) + (c[0] + c[2]) / 2.0, v.y / (self.h * self.sy) + (c[1] + c[3]) / 2.0]
    }
    /// That spot is not cropped away.
    pub fn shows(&self, at: [f32; 2]) -> bool {
        let c = self.crop;
        (c[0]..=c[2]).contains(&at[0]) && (c[1]..=c[3]).contains(&at[1])
    }
}

/// Pins go where their pictures are.
pub(super) fn follow(items: &mut Vec<Arc<Item>>) {
    let wanted: HashSet<ItemId> = items.iter().filter_map(|i| i.stands_in()).collect();
    if wanted.is_empty() {
        return;
    }
    let pictures: HashMap<ItemId, Arc<Item>> = items.iter().filter(|i| wanted.contains(&i.id)).map(|i| (i.id, i.clone())).collect();
    items.retain(|i| i.stands_in().is_none_or(|on| pictures.contains_key(&on)));
    for i in items.iter_mut() {
        let Some((picture, at)) = i.pin().and_then(|p| Some((pictures.get(&p.on)?, p.at))) else { continue };
        let p = picture.spot(at);
        if i.centre() != p || i.group != picture.group {
            let i = Arc::make_mut(i);
            i.set_centre(p);
            i.group = picture.group;
        }
    }
}
/// A pin in a picture that is not there is one that stands free.
pub(super) fn free_lost_pins(items: &mut [Item]) {
    let there: HashSet<ItemId> = items.iter().filter(|i| i.media().is_some()).map(|i| i.id).collect();
    for i in items {
        if let Content::Pin(p) = &mut i.content
            && !there.contains(&p.on)
        {
            p.on = 0;
        }
    }
}

impl Board {
    /// The front picture at a place on a canvas.
    pub fn picture_at(&self, canvas: FolderId, p: Pos2) -> Option<&Item> {
        self.items.iter().rev().find(|i| i.group == canvas && i.media().is_some() && i.contains(p)).map(|i| &**i)
    }
    /// A pin belongs to the picture under it.
    pub fn stick(&self, pin: &mut Item) {
        let (canvas, p) = (pin.group, pin.centre());
        if let Content::Pin(pin) = &mut pin.content {
            let picture = self.picture_at(canvas, p);
            pin.on = picture.map_or(0, |i| i.id);
            pin.at = picture.map_or([0.0; 2], |i| i.spot_at(p));
        }
    }
    /// Pins that are moved, and not along with their picture, stick to what lies under them now.
    pub(super) fn stick_moved(&self, new: &HashMap<u64, Item>) -> HashMap<u64, Item> {
        let mut new = new.clone();
        let moved: Vec<ItemId> = new
            .values()
            .filter(|i| i.is_pin() && i.stands_in().is_none_or(|on| !new.contains_key(&on)))
            .filter(|i| i.pin().and_then(|p| Some(self.get(p.on)?.spot(p.at))).is_none_or(|p| (p - i.centre()).length() > 1e-3))
            .map(|i| i.id)
            .collect();
        for id in moved {
            if let Some(i) = new.get_mut(&id) {
                self.stick(i);
            }
        }
        new
    }
    /// The pins that stand in these pictures and are not among them: they come along in a copy.
    pub fn pins_in(&self, ids: &HashSet<ItemId>) -> Vec<Item> {
        self.items.iter().filter(|i| !ids.contains(&i.id) && i.stands_in().is_some_and(|on| ids.contains(&on))).map(|i| (**i).clone()).collect()
    }
    /// The number on each pin of a canvas: the oldest is 1.
    pub fn pins_on(&self, canvas: FolderId) -> Vec<&Item> {
        let mut pins: Vec<&Item> = self.items.iter().filter(|i| i.group == canvas && i.is_pin()).map(|i| &**i).collect();
        pins.sort_by_key(|i| i.id);
        pins
    }
    /// Notes that were moved lie in front of what they were moved onto.
    pub fn raise_notes(&mut self) {
        let ids: HashSet<ItemId> = self.items_here().filter(|i| self.selection.contains(&i.id) && i.note().is_some() && !i.is_pin()).map(|i| i.id).collect();
        let last = self.items.iter().rev().take_while(|i| ids.contains(&i.id) || i.group != self.at()).filter(|i| ids.contains(&i.id)).count();
        if last < ids.len() {
            self.edit(|items| {
                let (notes, rest): (Vec<_>, Vec<_>) = items.drain(..).partition(|i| ids.contains(&i.id));
                items.extend(rest);
                items.extend(notes);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::Paper;

    fn pin(id: ItemId, x: f32, y: f32) -> Item {
        Item { content: Kind::Pin.with("p".into(), Paper::Yellow), w: 1.0, h: 1.0, ..test_item(id, x, y) }
    }
    /// A picture of 100 x 50 in the middle, one far off, and a pin in the first.
    fn board() -> Board {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0), test_item(2, 500.0, 0.0)]);
        let mut p = pin(3, 25.0, 0.0);
        b.stick(&mut p);
        b.add(vec![p], vec![]);
        b
    }
    fn at(b: &Board, id: ItemId) -> Pos2 {
        let c = b.get(id).unwrap().centre();
        pos2(c.x.round(), c.y.round())
    }
    fn on(b: &Board, id: ItemId) -> Option<ItemId> {
        b.get(id).unwrap().stands_in()
    }

    #[test]
    fn a_pin_follows_its_picture_and_goes_with_it() {
        let mut b = board();
        assert_eq!(on(&b, 3), Some(1));
        b.edit_items(&[1].into(), |i| {
            (i.x, i.rot, i.sx, i.sy) = (100.0, 90.0, 2.0, 2.0);
        });
        assert_eq!(at(&b, 3), pos2(100.0, 50.0));
        b.edit_items(&[1].into(), |i| (i.rot, i.sx) = (0.0, -2.0));
        assert_eq!(at(&b, 3), pos2(50.0, 0.0), "mirrored along");
        b.edit_items(&[1].into(), |i| crate::transform::set_crop(i, [0.0, 0.0, 0.5, 1.0]));
        assert_eq!(at(&b, 3), pos2(50.0, 0.0), "a crop does not move it");
        assert!(!b.get(1).unwrap().shows(b.get(3).unwrap().pin().unwrap().at));
        b.select(Some(1), false);
        b.delete_selected();
        assert!(b.get(3).is_none());
        b.undo();
        assert_eq!(on(&b, 3), Some(1));
    }

    #[test]
    fn a_pin_that_is_moved_sticks_to_what_is_under_it() {
        let mut b = board();
        b.select(Some(3), false);
        b.shift_selected(vec2(480.0, 10.0));
        assert_eq!((on(&b, 3), at(&b, 3)), (Some(2), pos2(505.0, 10.0)));
        b.shift_selected(vec2(0.0, 200.0));
        assert_eq!((on(&b, 3), at(&b, 3)), (None, pos2(505.0, 210.0)));
        b.undo();
        b.selection = [2, 3].into();
        b.shift_selected(vec2(10.0, 0.0));
        assert_eq!((on(&b, 3), at(&b, 3)), (Some(2), pos2(515.0, 10.0)), "and stays in one that moves along");
    }

    #[test]
    fn pins_come_along_in_copies_and_into_folders() {
        let mut b = board();
        b.select(Some(1), false);
        b.duplicate_selected();
        let pins = b.pins_on(0);
        assert_eq!(pins.len(), 2);
        assert_ne!(pins[1].stands_in(), Some(1));
        assert!(b.get(pins[1].stands_in().unwrap()).is_some());
        let (alone, _) = b.renumber(vec![b.get(3).unwrap().clone()], vec![], false);
        assert_eq!(alone[0].stands_in(), None);
        b.selection = [1, 2].into();
        assert!(b.fold());
        let folder = b.get(1).unwrap().group;
        assert!(folder != 0 && b.get(3).unwrap().group == folder);
        assert!(!b.pile(folder).contains(&3));
    }

    #[test]
    fn a_note_that_is_moved_comes_to_the_front() {
        let note = |id| Item { content: Kind::Sticky.with("n".into(), Paper::Rose), ..test_item(id, 0.0, 0.0) };
        let mut b = Board::new(vec![note(1), test_item(2, 0.0, 0.0)]);
        b.select(Some(2), false);
        b.raise_notes();
        assert!(!b.undo(), "a picture stays where it is");
        b.select(Some(1), false);
        b.raise_notes();
        assert_eq!(b.items().last().unwrap().id, 1);
        let before = b.moment();
        b.raise_notes();
        assert_eq!(b.moment(), before);
    }
}
