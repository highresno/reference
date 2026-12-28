//! Frames: a line around things on a canvas, always exactly around what is in it. In the code a frame is a fence,
//! because `Frame` and "frame" already mean other things here.
//!
//! A fence is an item of its own, at the back of its canvas, and what lies in it carries its number in `fence`. Its
//! place and size follow from that on every change. Selecting a fence selects everything in it too, so moving, copying
//! and scaling need to know nothing about fences.

use super::folders::{Folder, FolderId, Folders, Layout, Lens, Unit, free_spot, path};
use super::*;

/// Air around what is in a fence.
const PAD: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fence {
    pub pad: f32,
    /// New and still empty. One that has been used goes away with the last thing in it.
    pub waits: bool,
}

impl Item {
    pub fn fence(&self) -> Option<Fence> {
        if let Content::Fence(f) = self.content { Some(f) } else { None }
    }
    pub fn is_fence(&self) -> bool {
        self.fence().is_some()
    }
}

/// An empty one, that waits for something to be put in it.
pub fn new_fence(id: ItemId, group: FolderId, r: Rect) -> Item {
    fence_with(id, group, r, Fence { pad: PAD, waits: true })
}
fn fence_with(id: ItemId, group: FolderId, r: Rect, fence: Fence) -> Item {
    Item {
        id,
        content: Content::Fence(fence),
        name: String::new(),
        x: r.center().x,
        y: r.center().y,
        w: r.width(),
        h: r.height(),
        sx: 1.0,
        sy: 1.0,
        rot: 0.0,
        crop: FULL_CROP,
        group,
        tie: 0,
        fence: 0,
        ink: 0,
        ink_hidden: false,
    }
}

/// Nothing in a fence that is not there, no fence that everything has left, and fences behind the rest of their canvas.
/// With `keep` it is still undecided what stays in them: the hand that emptied or filled one may come back.
pub(super) fn tidy(items: &mut Items, folders: &mut Folders, keep: bool) {
    let fences: HashMap<ItemId, FolderId> = items.iter().filter(|i| i.is_fence()).map(|i| (i.id, i.group)).collect();
    // a pin in a picture is where the picture is
    let lost = |i: &Item| i.fence != 0 && (i.is_fence() || i.stands_in().is_some() || fences.get(&i.fence) != Some(&i.group));
    if items.iter().any(|i| lost(i)) {
        for i in Arc::make_mut(items).iter_mut().filter(|i| lost(i)) {
            Arc::make_mut(i).fence = 0;
        }
    }
    let lost = |f: &Folder| f.fence != 0 && fences.get(&f.fence) != Some(&f.parent);
    if folders.iter().any(lost) {
        Arc::make_mut(folders).iter_mut().filter(|f| lost(f)).for_each(|f| f.fence = 0);
    }
    if fences.is_empty() {
        return;
    }
    let used: HashSet<ItemId> = items.iter().map(|i| i.fence).chain(folders.iter().map(|f| f.fence)).collect();
    let left = |i: &Item| i.fence().is_some_and(|f| !f.waits) && !used.contains(&i.id);
    if !keep && items.iter().any(|i| left(i)) {
        Arc::make_mut(items).retain(|i| !left(i));
    }
    if !keep && items.iter().any(|i| i.fence().is_some_and(|f| f.waits) && used.contains(&i.id)) {
        for i in Arc::make_mut(items).iter_mut().filter(|i| used.contains(&i.id)) {
            if let Content::Fence(f) = &mut Arc::make_mut(i).content {
                f.waits = false;
            }
        }
    }
    let mut covered: HashSet<FolderId> = HashSet::new();
    let in_front = items.iter().any(|i| {
        if i.is_fence() {
            return covered.contains(&i.group);
        }
        // what lies in a folder is seen from the canvases around it too
        if !covered.contains(&i.group) {
            covered.extend(path(folders, i.group).into_iter().chain([0]));
        }
        false
    });
    if in_front {
        let (back, rest): (Vec<_>, Vec<_>) = items.iter().cloned().partition(|i| i.is_fence());
        *items = Arc::new(back.into_iter().chain(rest).collect());
    }
}

/// Every fence is exactly around what is in it.
pub(super) fn fit(items: &mut Items, folders: &[Folder]) {
    if !items.iter().any(|i| i.is_fence()) {
        return;
    }
    let mut inside: HashMap<ItemId, Rect> = HashMap::new();
    for (fence, r) in items.iter().map(|i| (i.fence, i)).filter(|x| x.0 != 0).map(|(f, i)| (f, i.bounds())).chain(folders.iter().map(|f| (f.fence, f.tile()))) {
        inside.entry(fence).and_modify(|a| *a = a.union(r)).or_insert(r);
    }
    let fitted = |i: &Item| {
        let fence = i.fence()?;
        // never turned or cropped, whatever is done to it
        let mut n = Item { rot: 0.0, crop: FULL_CROP, ..i.clone() };
        if let Some(r) = inside.get(&i.id) {
            let r = r.expand2(fence.pad * vec2(i.sx.abs(), i.sy.abs()));
            n.set_centre(r.center());
            (n.w, n.h) = (r.width() / i.sx.abs().max(1e-6), r.height() / i.sy.abs().max(1e-6));
        }
        (n != *i).then_some(n)
    };
    let new: Vec<(usize, Item)> = items.iter().enumerate().filter_map(|(n, i)| Some((n, fitted(i)?))).collect();
    if !new.is_empty() {
        let items = Arc::make_mut(items);
        for (n, i) in new {
            items[n] = Arc::new(i);
        }
    }
}

/// Change the places of things where a fence among them and what is in it is one thing. `change` sees the fences and
/// what lies free, and what is in the fences comes along.
pub(super) fn as_wholes(things: &mut [Item], change: impl FnOnce(&mut Vec<Item>)) {
    let fences: HashMap<ItemId, Item> = things.iter().filter(|i| i.is_fence()).map(|i| (i.id, i.clone())).collect();
    let mut outer: Vec<Item> = things.iter().filter(|i| !fences.contains_key(&i.fence)).cloned().collect();
    change(&mut outer);
    let outer: HashMap<u64, Item> = outer.into_iter().map(|i| (i.id, i)).collect();
    for i in things {
        if let Some(n) = outer.get(&i.id) {
            *i = n.clone();
        } else if let (Some(a), Some(b)) = (fences.get(&i.fence), outer.get(&i.fence)) {
            let scale = (b.sx / a.sx).abs();
            *i = Lens { scale, offset: b.centre().to_vec2() - a.centre().to_vec2() * scale }.item(i);
        }
    }
}

impl Board {
    pub(super) fn fences_in(&self, l: &mut Layout) {
        for i in self.items.iter().filter(|i| i.fence != 0) {
            l.fences.entry(i.fence).or_default().push(Unit::Item(i.id));
        }
        for f in self.folders.iter().filter(|f| f.fence != 0) {
            l.fences.entry(f.fence).or_default().push(Unit::Folder(f.id));
        }
    }
    /// What lies in a fence.
    pub fn inside(&self, fence: ItemId) -> &[Unit] {
        self.layout.fences.get(&fence).map_or(&[], Vec::as_slice)
    }
    /// The fence something lies in, 0 = none.
    pub fn fence_of(&self, unit: Unit) -> ItemId {
        match unit {
            Unit::Item(i) => self.get(i).map_or(0, |i| i.fence),
            Unit::Folder(f) => self.folder(f).map_or(0, |f| f.fence),
        }
    }
    /// The fences on the canvas we are at that can be seen: not one that was just emptied.
    pub fn fences_here(&self) -> impl Iterator<Item = &Arc<Item>> {
        self.items_here().filter(|i| i.fence().is_some_and(|f| f.waits || !self.inside(i.id).is_empty()))
    }
    /// Something was put in or taken out during the step that is going on, and that is now final.
    pub(super) fn fences_unsettled(&self) -> bool {
        self.items.iter().any(|i| i.fence().is_some_and(|f| f.waits != self.inside(i.id).is_empty()))
    }
    /// The innermost fence something would come into at `p` here.
    pub fn fence_at(&self, p: Pos2) -> Option<ItemId> {
        self.fences_here().filter(|i| i.contains(p)).min_by(|a, b| a.bounds().area().total_cmp(&b.bounds().area())).map(|i| i.id)
    }

    // ---------- what is selected ----------

    /// Everything in the fences among `ids` too.
    pub(super) fn add_inside(&self, ids: &mut HashSet<ItemId>) {
        let more: Vec<Unit> = ids.iter().flat_map(|i| self.inside(*i)).copied().collect();
        if !more.is_empty() {
            ids.extend(self.ids_of(&more));
        }
    }
    /// A fence is selected only with everything in it.
    pub(super) fn drop_parted(&mut self) {
        let parted: Vec<ItemId> = self.selected_fences().into_iter().filter(|f| !self.ids_of(self.inside(*f)).is_subset(&self.selection)).collect();
        for f in parted {
            self.selection.remove(&f);
        }
    }
    pub fn selected_fences(&self) -> Vec<ItemId> {
        self.selected().filter(|i| i.is_fence()).map(|i| i.id).collect()
    }
    /// The one fence that is selected, if that is all.
    pub fn selected_fence(&self) -> Option<ItemId> {
        let [one] = self.selected_fences()[..] else { return None };
        (self.selection.len() == 1 + self.ids_of(self.inside(one)).len()).then_some(one)
    }
    /// The selected things that lie in a fence, without it.
    fn picked_out(&self) -> Vec<Unit> {
        self.selected_units().into_iter().filter(|u| self.fence_of(*u) != 0 && !self.selection.contains(&self.fence_of(*u))).collect()
    }
    pub fn can_take_out(&self) -> bool {
        !self.picked_out().is_empty()
    }
    /// What is in the selected fence, without the fence.
    pub fn select_inside(&mut self) {
        if let Some(f) = self.selected_fence() {
            self.selection = self.ids_of(self.inside(f));
        }
    }

    // ---------- changing them ----------

    /// These lie in this fence now, or in none with 0.
    pub fn set_fence(&mut self, units: &[Unit], fence: ItemId) {
        let new: HashSet<Unit> = units.iter().copied().filter(|u| self.fence_of(*u) != fence).collect();
        if new.is_empty() {
            return;
        }
        // one that still waits is as it was when what only came by has left again
        let left: HashSet<ItemId> = new.iter().map(|u| self.fence_of(*u)).filter(|f| self.inside(*f).iter().all(|u| new.contains(u))).collect();
        let was: Vec<Arc<Item>> = self.pending.iter().flat_map(|p| p.items.iter()).filter(|i| left.contains(&i.id) && i.fence().is_some_and(|f| f.waits)).cloned().collect();
        self.change(|items, folders| {
            for i in items.iter_mut() {
                if let Some(was) = was.iter().find(|w| w.id == i.id) {
                    *i = was.clone();
                }
            }
            for i in items.iter_mut().filter(|i| new.contains(&Unit::Item(i.id))) {
                Arc::make_mut(i).fence = fence;
            }
            for f in folders.iter_mut().filter(|f| new.contains(&Unit::Folder(f.id))) {
                f.fence = fence;
            }
        });
    }
    /// An empty one near `at`, where it covers nothing.
    pub fn add_fence(&mut self, at: Pos2, size: Vec2) -> ItemId {
        let others: Vec<Rect> = self.on(self.at()).iter().filter_map(|u| self.place_of(*u)).collect();
        self.add_fence_in(free_spot(&others, size, at))
    }
    /// An empty fence exactly there.
    pub fn add_fence_in(&mut self, r: Rect) -> ItemId {
        let id = self.new_id();
        self.add(vec![new_fence(id, self.at(), r)], vec![]);
        id
    }
    fn to_enclose(&self) -> Vec<Unit> {
        // a pin in a picture is where the picture is
        let free = |u: &Unit| self.get(u.id()).is_none_or(|i| !i.is_fence() && i.stands_in().is_none());
        if self.selected_fence().is_some() { vec![] } else { self.selected_units().into_iter().filter(free).collect() }
    }
    pub fn can_enclose(&self) -> bool {
        !self.to_enclose().is_empty()
    }
    /// A fence around what is selected. Fences do not lie in each other: things leave the ones they were in, and a
    /// selected fence becomes a part of the new one.
    pub fn enclose(&mut self) -> bool {
        let old = self.selected_fences();
        let units = self.to_enclose();
        let Some(all) = union(units.iter().filter_map(|u| self.place_of(*u))) else { return false };
        // half the gap when others lie close
        let near = |u: &&Unit| !units.contains(u) && !self.get(u.id()).is_some_and(Item::is_fence) && self.place_of(**u).is_some_and(|r| r.intersects(all.expand(PAD)));
        let pad = if self.on(self.at()).iter().any(|u| near(&u)) { GAP / 2.0 } else { PAD };
        let id = self.new_id();
        let mut fence = fence_with(id, self.at(), all.expand(pad), Fence { pad, waits: true });
        if let [one] = old[..] {
            fence.name = self.get(one).map(|i| i.name.clone()).unwrap_or_default();
        }
        let began = self.pending.is_none();
        self.begin();
        self.edit(|items| {
            items.retain(|i| !old.contains(&i.id));
            items.insert(0, Arc::new(fence));
        });
        self.set_fence(&units, id);
        if began {
            self.commit();
        }
        self.select(Some(id), false);
        true
    }
    /// Take what is selected out of its fence and lay it beside that.
    pub fn take_out(&mut self) -> bool {
        let units = self.picked_out();
        let from: HashSet<ItemId> = units.iter().map(|u| self.fence_of(*u)).collect();
        if units.is_empty() {
            return false;
        }
        let began = self.pending.is_none();
        self.begin();
        self.set_fence(&units, 0);
        let mut things: Vec<Item> = units.iter().filter_map(|u| self.stand_in(*u)).collect();
        // with nothing left in it there is nothing to lie beside
        let left = union(from.iter().filter(|f| !self.inside(**f).is_empty()).filter_map(|f| self.place_of(Unit::Item(*f))));
        if let (Some(left), Some(all)) = (left, union(things.iter().map(|i| i.bounds()))) {
            let others: Vec<Rect> = self.on(self.at()).iter().filter(|u| !units.contains(u)).filter_map(|u| self.place_of(*u)).collect();
            let near = pos2(left.max.x + GAP + all.width() / 2.0, all.center().y);
            let by = free_spot(&others, all.size(), near).min - all.min;
            things.iter_mut().for_each(|i| i.set_centre(i.centre() + by));
            self.put(&things.into_iter().map(|i| (i.id, i)).collect());
        }
        if began {
            self.commit();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three in a row with room between them, and one far off. The first two are in a fence.
    fn board() -> (Board, ItemId) {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0), test_item(2, 200.0, 0.0), test_item(3, 400.0, 0.0), test_item(4, 2000.0, 0.0)]);
        b.selection = [1, 2].into();
        assert!(b.enclose());
        let f = b.selected_fence().unwrap();
        (b, f)
    }
    fn place(b: &Board, id: ItemId) -> Rect {
        b.get(id).unwrap().bounds()
    }
    fn near(a: Rect, b: Rect) -> bool {
        (a.min - b.min).length() + (a.max - b.max).length() < 0.01
    }
    fn around(b: &Board, ids: &[ItemId], pad: f32) -> Rect {
        union(ids.iter().map(|i| place(b, *i))).unwrap().expand(pad)
    }

    #[test]
    fn a_fence_is_around_what_is_in_it_and_is_one_step() {
        let (mut b, f) = board();
        assert_eq!((b.items()[0].id, b.selection.clone()), (f, [f, 1, 2].into()), "behind the rest, and selected with it all");
        assert!(near(place(&b, f), around(&b, &[1, 2], PAD)));
        b.edit_items(&[2].into(), |i| i.x = 260.0);
        assert!(near(place(&b, f), around(&b, &[1, 2], PAD)), "it grows");
        b.set_fence(&[Unit::Item(2)], 0);
        assert!(near(place(&b, f), around(&b, &[1], PAD)), "and shrinks at once");
        b.set_fence(&[Unit::Item(1)], 0);
        assert!(b.get(f).is_none(), "and goes with the last thing in it");
        (0..3).for_each(|_| _ = b.undo());
        assert_eq!(b.inside(f).len(), 2);
        b.undo();
        assert!(b.get(f).is_none() && b.items().iter().all(|i| i.fence == 0));
    }

    #[test]
    fn close_neighbours_get_half_the_gap() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0), test_item(2, 100.0 + GAP, 0.0)]);
        b.select(Some(1), false);
        b.enclose();
        let f = b.selected_fence().unwrap();
        assert!(near(place(&b, f), place(&b, 1).expand(GAP / 2.0)));
    }

    #[test]
    fn a_new_one_waits_and_one_that_was_emptied_in_a_drag_comes_back() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0)]);
        let f = b.add_fence(pos2(0.0, 0.0), vec2(200.0, 100.0));
        assert!(!place(&b, f).intersects(place(&b, 1)), "it covers nothing");
        b.edit_items(&[1].into(), |i| i.x = 5.0);
        assert!(b.get(f).is_some());
        b.set_fence(&[Unit::Item(1)], f);
        assert!(near(place(&b, f), place(&b, 1).expand(PAD)));
        b.begin();
        b.set_fence(&[Unit::Item(1)], 0);
        assert!(b.get(f).is_some() && b.fences_here().next().is_none());
        b.set_fence(&[Unit::Item(1)], f);
        b.commit();
        assert_eq!(b.inside(f), [Unit::Item(1)]);
        b.begin();
        b.set_fence(&[Unit::Item(1)], 0);
        b.commit();
        assert!(b.get(f).is_none());
        b.undo();
        assert_eq!(b.inside(f), [Unit::Item(1)]);
    }

    #[test]
    fn it_is_moved_and_scaled_with_its_air() {
        let (mut b, f) = board();
        b.shift_selected(vec2(50.0, 10.0));
        assert_eq!(b.get(1).unwrap().centre(), pos2(50.0, 10.0));
        let twice: HashMap<u64, Item> = b.in_hand().iter().map(|i| (i.id, Lens { scale: 2.0, offset: Vec2::ZERO }.item(i))).collect();
        b.put(&twice);
        b.put(&twice);
        assert!(near(place(&b, f), around(&b, &[1, 2], 2.0 * PAD)));
        b.edit_selected(|i| i.rot = 90.0);
        assert_eq!(b.get(f).unwrap().rot, 0.0);
    }

    #[test]
    fn delete_takes_the_line_and_leaves_what_is_in_it() {
        let (mut b, f) = board();
        b.delete_selected();
        assert!(b.get(f).is_none() && b.items().len() == 4 && b.selection.is_empty());
        b.undo();
        b.delete_inside();
        assert_eq!(b.items().iter().map(|i| i.id).collect::<Vec<_>>(), [3, 4]);
    }

    #[test]
    fn a_thing_that_is_taken_from_the_selection_parts_the_fence() {
        let (mut b, f) = board();
        b.select(Some(2), true);
        assert_eq!(b.selection, [1].into());
        b.select(Some(f), true);
        assert_eq!(b.selected_fence(), Some(f));
        b.select_inside();
        assert_eq!(b.selection, [1, 2].into());
    }

    #[test]
    fn fences_do_not_lie_in_each_other() {
        let (mut b, f) = board();
        b.edit_items(&[f].into(), |i| i.name = "Shoes".into());
        b.selection = [f, 1, 2, 3].into();
        assert!(b.enclose());
        let g = b.selected_fence().unwrap();
        assert!(b.get(f).is_none() && b.inside(g).len() == 3 && b.get(g).unwrap().name == "Shoes");
        assert!(!b.enclose(), "it is one already");
        b.selection = [3, 4].into();
        assert!(b.enclose());
        assert_eq!((b.inside(g).len(), b.inside(b.selected_fence().unwrap()).len()), (2, 2), "what was in another leaves it");
    }

    #[test]
    fn taken_out_it_lies_beside_the_fence() {
        let (mut b, f) = board();
        b.select(Some(1), false);
        assert!(b.take_out());
        assert_eq!(b.get(1).unwrap().fence, 0);
        assert!(!place(&b, 1).intersects(place(&b, f)) && !place(&b, 1).intersects(place(&b, 3)));
        assert!(!b.take_out());
        b.undo();
        assert_eq!((b.get(1).unwrap().fence, b.get(1).unwrap().x), (f, 0.0));
    }

    #[test]
    fn copies_get_a_fence_of_their_own() {
        let (mut b, f) = board();
        b.duplicate_selected();
        let g = b.selected_fence().unwrap();
        assert!(g != f && b.inside(g).len() == 2 && b.inside(f).len() == 2);
        b.select(Some(1), false);
        b.duplicate_selected();
        assert_eq!(b.inside(f).len(), 3, "a copy of one thing stays where that is");
        let (one, _) = b.renumber(vec![b.get(1).unwrap().clone()], vec![], false);
        assert_eq!(one[0].fence, 0);
    }

    #[test]
    fn rows_and_folders_take_it_as_one_thing() {
        let (mut b, f) = board();
        let before = place(&b, 2).min - place(&b, 1).min;
        b.select(None, false);
        b.arrange();
        assert!(near(place(&b, f), around(&b, &[1, 2], PAD)));
        assert_eq!((place(&b, 2).min - place(&b, 1).min).round(), before);
        assert!(!place(&b, f).intersects(place(&b, 3)) && !place(&b, f).intersects(place(&b, 4)));
        b.select(Some(4), false);
        b.fold();
        let folder = b.selected_folder().unwrap();
        b.select(Some(f), false);
        let units = b.selected_units();
        assert!(b.send(&units, folder, None).is_some());
        assert_eq!((b.get(f).unwrap().group, b.inside(f).len()), (folder, 2));
        assert!(near(place(&b, f), around(&b, &[1, 2], PAD)) && !place(&b, f).intersects(place(&b, 4)));
        assert!(!b.pile(folder).contains(&f));
    }

    #[test]
    fn a_folder_can_lie_in_one_and_what_leaves_the_canvas_leaves_it() {
        let (mut b, f) = board();
        b.select(Some(3), false);
        b.fold();
        let folder = b.selected_folder().unwrap();
        b.set_fence(&[Unit::Folder(folder)], f);
        assert!(place(&b, f).contains_rect(b.folder(folder).unwrap().tile()));
        b.select(Some(f), false);
        assert_eq!(b.selection, [f, 1, 2, 3].into());
        assert_eq!(b.selected_fence(), Some(f));
        b.send(&[Unit::Item(1)], folder, None);
        assert_eq!((b.get(1).unwrap().fence, b.inside(f).len()), (0, 2));
        let again = Board::load(b.items().iter().map(|i| (**i).clone()).collect(), b.folders().to_vec());
        assert_eq!(again.items(), b.items());
        assert_eq!(again.inside(f).len(), 2);
    }

    #[test]
    fn a_new_one_is_not_used_up_by_what_only_comes_by() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0)]);
        let f = b.add_fence(pos2(500.0, 0.0), vec2(300.0, 200.0));
        let before = place(&b, f);
        b.begin();
        b.set_fence(&[Unit::Item(1)], f);
        assert_ne!(place(&b, f), before);
        b.set_fence(&[Unit::Item(1)], 0);
        b.commit();
        assert_eq!((place(&b, f), b.get(f).unwrap().fence().unwrap().waits), (before, true));
        b.begin();
        b.set_fence(&[Unit::Item(1)], f);
        b.commit();
        assert!(!b.get(f).unwrap().fence().unwrap().waits);
    }

    #[test]
    fn a_folder_lies_in_front_of_its_fence_whatever_is_done() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0), test_item(2, 200.0, 0.0)]);
        b.selection = [1, 2].into();
        b.fold();
        let folder = b.selected_folder().unwrap();
        let f = b.add_fence(pos2(500.0, 0.0), vec2(300.0, 200.0));
        b.set_fence(&[Unit::Folder(folder)], f);
        assert_eq!(b.on(0), [Unit::Item(f), Unit::Folder(folder)]);
        b.pick_folder(folder, false);
        b.reorder_selected(false);
        assert_eq!(b.on(0), [Unit::Item(f), Unit::Folder(folder)]);
    }

    #[test]
    fn a_folder_made_and_dissolved_in_a_fence_stays_there() {
        let (mut b, f) = board();
        b.selection = [1, 2].into();
        assert!(b.fold());
        let folder = b.selected_folder().unwrap();
        assert_eq!(b.inside(f), [Unit::Folder(folder)]);
        assert!(b.unfold_selected());
        assert_eq!(b.inside(f), [Unit::Item(1), Unit::Item(2)]);
        b.undo();
        assert_eq!(b.inside(f), [Unit::Folder(folder)]);
    }

    #[test]
    fn what_arrives_in_the_middle_of_a_drag_does_not_take_the_emptied_fence() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0)]);
        b.select(Some(1), false);
        b.enclose();
        let f = b.selected_fence().unwrap();
        b.begin();
        b.set_fence(&[Unit::Item(1)], 0);
        b.arrive(vec![test_item(90, 900.0, 0.0)], vec![]);
        b.set_fence(&[Unit::Item(1)], f);
        b.commit();
        assert_eq!(b.inside(f), [Unit::Item(1)]);
    }

    #[test]
    fn a_free_pin_comes_along_and_one_in_a_picture_has_no_fence() {
        use crate::notes::{Kind, Paper};
        let pin = |id, x| Item { content: Kind::Pin.with("p".into(), Paper::Yellow), w: 1.0, h: 1.0, ..test_item(id, x, 0.0) };
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0), test_item(2, 3000.0, 900.0), pin(3, 80.0), pin(4, 10.0)]);
        b.select(Some(4), false);
        b.shift_selected(vec2(1.0, 0.0));
        assert!(!b.can_enclose() && !b.enclose());
        b.selection = [1, 3].into();
        assert!(b.enclose());
        let by = b.get(3).unwrap().x - b.get(1).unwrap().x;
        b.select(None, false);
        b.arrange();
        assert!((b.get(3).unwrap().x - b.get(1).unwrap().x - by).abs() < 0.01);
    }

    #[test]
    fn at_the_same_height_a_fence_is_one_thing_that_keeps_its_size() {
        let (mut b, f) = board();
        b.edit_items(&[3].into(), |i| (i.sx, i.sy) = (4.0, 4.0));
        b.selection = [f, 1, 2, 3, 4].into();
        let before = place(&b, f).size();
        b.same_height();
        assert!((place(&b, f).size() - before).length() < 0.01);
        assert!(!place(&b, f).intersects(place(&b, 3)) && !place(&b, f).intersects(place(&b, 4)));
        assert!((place(&b, 3).height() - place(&b, 4).height()).abs() < 0.01);
    }
}
