//! The board: what lies where. No drawing, no files, no window.

use crate::ink::{Ink, InkId};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Imported media get this height on the board, so a 24 px icon and a 6000 px photo arrive equally readable.
pub const IMPORT_HEIGHT: f32 = 512.0;
/// Very wide media are held back to this width instead.
pub const IMPORT_MAX_WIDTH: f32 = 1024.0;
pub const GAP: f32 = 16.0;
const HISTORY_LIMIT: usize = 300;

mod drawn;
mod fences;
mod folders;
mod lists;
mod noted;
mod pack;
mod ties;
pub use drawn::Place;
pub use fences::{Fence, new_fence};
pub use folders::{Fan, Folder, FolderId, Folders, Lens, Unit};

pub type ItemId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    /// GIF, animated WebP, APNG: decoded in the app.
    Animation,
    Video,
    /// SVG, PDF and Illustrator: redrawn sharp at every zoom.
    Vector,
    /// Kept and handed on, but it can't be drawn (EPS, unknown files).
    File,
}

/// What a file is. The bytes live in the store under `hash`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Media {
    pub hash: String,
    pub name: String,
    pub ext: String,
    pub kind: MediaKind,
    pub width: f32,
    pub height: f32,
    pub bytes: u64,
    #[serde(default)]
    pub alpha: bool,
    /// Large videos stay where they are; everything else lies inside the board file.
    #[serde(default)]
    pub linked: Option<String>,
    /// The file it was added from.
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub fps: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    Media(String),
    /// A card. The first line is its title.
    Note(String),
    Sticky(crate::notes::Sticky),
    /// Letters without a card.
    Text(crate::notes::Text),
    /// A note on a spot in a picture.
    Pin(crate::notes::Pin),
    /// Colours picked from the pictures.
    Palette(Vec<[u8; 3]>),
    /// Lines on the empty board. Where its top left corner is in the units they are drawn in.
    Drawing([f32; 2]),
    /// Things to do. Its name is the name of the item.
    Tasks(crate::tasks::Tasks),
    Calendar(crate::calendar::Calendar),
    /// A line around other things. Its name is the name of the item.
    Fence(Fence),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub content: Content,
    pub name: String,
    /// Centre on the board.
    pub x: f32,
    pub y: f32,
    /// Size before scaling and cropping.
    pub w: f32,
    pub h: f32,
    pub sx: f32,
    pub sy: f32,
    /// Degrees, clockwise.
    pub rot: f32,
    /// Visible part, 0..1: left, top, right, bottom.
    pub crop: [f32; 4],
    /// The folder it lies in, 0 = none.
    #[serde(default)]
    pub group: FolderId,
    /// The group it is in, 0 = none.
    #[serde(default)]
    pub tie: ties::Tie,
    /// The frame it lies in, 0 = none.
    #[serde(default)]
    pub fence: ItemId,
    /// What is drawn on it, 0 = nothing.
    #[serde(default)]
    pub ink: InkId,
    #[serde(default)]
    pub ink_hidden: bool,
}

pub const FULL_CROP: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

impl Item {
    pub fn centre(&self) -> Pos2 {
        pos2(self.x, self.y)
    }
    pub fn set_centre(&mut self, p: Pos2) {
        self.x = p.x;
        self.y = p.y;
    }
    /// Half the visible size on the board, never negative.
    pub fn half(&self) -> Vec2 {
        vec2(self.w * (self.crop[2] - self.crop[0]) * self.sx.abs(), self.h * (self.crop[3] - self.crop[1]) * self.sy.abs()) * 0.5
    }
    /// Top left, top right, bottom right, bottom left as shown (before mirroring).
    pub fn corners(&self) -> [Pos2; 4] {
        let h = self.half();
        [vec2(-h.x, -h.y), vec2(h.x, -h.y), vec2(h.x, h.y), vec2(-h.x, h.y)].map(|v| self.centre() + rotate(v, self.rot))
    }
    pub fn bounds(&self) -> Rect {
        Rect::from_points(&self.corners())
    }
    pub fn contains(&self, p: Pos2) -> bool {
        let v = rotate(p - self.centre(), -self.rot);
        let h = self.half();
        v.x.abs() <= h.x && v.y.abs() <= h.y
    }
    pub fn media(&self) -> Option<&str> {
        match &self.content {
            Content::Media(h) => Some(h),
            _ => None,
        }
    }
    pub fn cropped(&self) -> bool {
        self.crop != FULL_CROP
    }
}

pub fn rotate(v: Vec2, degrees: f32) -> Vec2 {
    if degrees == 0.0 {
        return v;
    }
    let (s, c) = degrees.to_radians().sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Size on the board for something that is `w` x `h` pixels.
pub fn import_scale(w: f32, h: f32) -> f32 {
    (IMPORT_HEIGHT / h.max(1.0)).min(IMPORT_MAX_WIDTH / w.max(1.0))
}

pub type Items = Arc<Vec<Arc<Item>>>;

#[derive(Clone)]
struct Step {
    items: Items,
    folders: Folders,
    selection: HashSet<ItemId>,
}

/// Items in drawing order (last = in front), selection and the one undo history.
#[derive(Default)]
pub struct Board {
    items: Items,
    folders: Folders,
    pub selection: HashSet<ItemId>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    next_id: ItemId,
    /// Goes up on every change, so others can see that something happened.
    pub revision: u64,
    /// State before a drag, a typed value or anything else that is still going on.
    pending: Option<Step>,
    layout: folders::Layout,
    hold: Option<folders::Hold>,
    /// The folders we are in, outermost first.
    trail: Vec<FolderId>,
    /// The drawings, outside the undo history: they have their own.
    inks: HashMap<InkId, Ink>,
    /// Changes with every step that is taken, undone or done again.
    moment: u64,
}

impl Board {
    #[cfg(test)]
    pub fn new(items: Vec<Item>) -> Self {
        Self::load(items, vec![])
    }
    pub fn load(mut items: Vec<Item>, mut folders: Vec<Folder>) -> Self {
        folders::groups_of_old(&mut items, &folders);
        noted::free_lost_pins(&mut items);
        let named = folders::piles_with_names(&folders);
        let piles = folders::piles_of_old(&mut folders);
        let old = folders::tiles_of_old(&items, &mut folders);
        let next_id = items.iter().map(|i| i.id.max(i.group).max(i.tie)).chain(folders.iter().map(|f| f.id.max(f.tie))).max().unwrap_or(0) + 1;
        let mut b = Self { items: Arc::new(items.into_iter().map(Arc::new).collect()), folders: Arc::new(folders), next_id, ..Default::default() };
        fences::tidy(&mut b.items, &mut b.folders, false);
        folders::tidy(&mut b.items, &mut b.folders);
        b.refresh();
        b.pile_again(&piles);
        b.place(&old);
        b.close_in(&named);
        b
    }
    pub fn items(&self) -> &[Arc<Item>] {
        &self.items
    }
    pub fn new_id(&mut self) -> ItemId {
        self.next_id += 1;
        self.next_id - 1
    }
    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.index(id).map(|n| &*self.items[n])
    }
    pub fn selected(&self) -> impl Iterator<Item = &Arc<Item>> {
        self.items.iter().filter(|i| self.selection.contains(&i.id))
    }
    pub fn is_selected(&self, id: ItemId) -> bool {
        self.selection.contains(&id)
    }

    fn step(&self) -> Step {
        Step { items: self.items.clone(), folders: self.folders.clone(), selection: self.selection.clone() }
    }
    /// Start something that changes many times but is one undo step.
    pub fn begin(&mut self) {
        if self.pending.is_none() {
            self.pending = Some(self.step());
        }
    }
    /// Everything added from now on has an id from here up.
    pub fn next(&self) -> ItemId {
        self.next_id
    }
    pub fn commit(&mut self) {
        if let Some(before) = self.pending.take() {
            if self.fences_unsettled() {
                self.change_now(|_, _| {});
            }
            if self.differs(&before) {
                self.push(before);
            }
        }
    }
    fn differs(&self, from: &Step) -> bool {
        from.items != self.items || from.folders != self.folders
    }
    pub fn cancel(&mut self) {
        if let Some(before) = self.pending.take() {
            self.restore(before);
        }
    }
    /// The same number means that nothing has been done or undone on the board since.
    pub fn moment(&self) -> u64 {
        self.moment
    }
    fn push(&mut self, before: Step) {
        self.moment += 1;
        self.undo.push(before);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    /// Change the items. Inside `begin`..`commit` it joins that step, otherwise it is a step of its own.
    pub fn edit(&mut self, change: impl FnOnce(&mut Vec<Arc<Item>>)) {
        self.change(|items, _| change(items));
    }
    fn change(&mut self, change: impl FnOnce(&mut Vec<Arc<Item>>, &mut Vec<Folder>)) {
        let before = self.pending.is_none().then(|| self.step());
        self.change_now(change);
        if let Some(before) = before
            && self.differs(&before)
        {
            self.push(before);
        }
    }
    /// Change every item whose id is in `ids`.
    pub fn edit_items(&mut self, ids: &HashSet<ItemId>, mut change: impl FnMut(&mut Item)) {
        self.edit(|items| {
            for item in items.iter_mut().filter(|i| ids.contains(&i.id)) {
                change(Arc::make_mut(item));
            }
        });
    }
    /// Change the items that are selected here. What lies in a selected folder stays as it is.
    pub fn edit_selected(&mut self, change: impl FnMut(&mut Item)) {
        let ids = self.items_here().map(|i| i.id).filter(|i| self.selection.contains(i)).collect();
        self.edit_items(&ids, change);
    }
    pub fn undo(&mut self) -> bool {
        self.cancel();
        let Some(step) = self.undo.pop() else { return false };
        let now = self.step();
        self.redo.push(now);
        self.restore(step);
        true
    }
    pub fn redo(&mut self) -> bool {
        self.cancel();
        let Some(step) = self.redo.pop() else { return false };
        let now = self.step();
        self.undo.push(now);
        self.restore(step);
        true
    }
    fn restore(&mut self, step: Step) {
        self.moment += 1;
        let before = std::mem::replace(&mut self.items, step.items);
        self.folders = step.folders;
        self.keep_new_inks(&before);
        self.hold = None;
        self.selection = step.selection;
        self.refresh();
        // only what can be seen from here
        let there = self.ids_of(self.on(self.at()));
        self.selection.retain(|i| there.contains(i));
        self.revision += 1;
    }

    pub fn add(&mut self, new: Vec<Item>, new_folders: Vec<Folder>) {
        self.selection = new.iter().map(|i| i.id).collect();
        self.change(|items, folders| {
            items.extend(new.into_iter().map(Arc::new));
            folders.extend(new_folders);
        });
    }
    /// Something that came by itself. If the user is in the middle of something, it is a step before that,
    /// so giving up the move does not take it away.
    pub fn arrive(&mut self, new: Vec<Item>, new_folders: Vec<Folder>) {
        let Some(before) = self.pending.take() else {
            self.add(new, new_folders);
            return;
        };
        let new: Vec<Arc<Item>> = new.into_iter().map(Arc::new).collect();
        let mut after = before.clone();
        Arc::make_mut(&mut after.items).extend(new.iter().cloned());
        Arc::make_mut(&mut after.folders).extend(new_folders.iter().cloned());
        self.push(before);
        self.pending = Some(after);
        self.change_now(|items, folders| {
            items.extend(new);
            folders.extend(new_folders);
        });
    }
    fn change_now(&mut self, change: impl FnOnce(&mut Vec<Arc<Item>>, &mut Vec<Folder>)) {
        change(Arc::make_mut(&mut self.items), Arc::make_mut(&mut self.folders));
        noted::follow(Arc::make_mut(&mut self.items));
        fences::tidy(&mut self.items, &mut self.folders, self.pending.is_some());
        folders::tidy(&mut self.items, &mut self.folders);
        self.refresh();
        self.revision += 1;
    }
    /// Of a frame only the line goes: what is in it stays.
    pub fn delete_selected(&mut self) {
        let stays: Vec<Unit> = self.selected_fences().into_iter().flat_map(|f| self.inside(f)).copied().collect();
        let stays = self.ids_of(&stays);
        self.delete(&self.selection - &stays);
    }
    /// What is in a selected frame goes too.
    pub fn delete_inside(&mut self) {
        self.delete(self.selection.clone());
    }
    fn delete(&mut self, gone: HashSet<ItemId>) {
        self.edit(|items| items.retain(|i| !gone.contains(&i.id)));
        self.selection.clear();
    }
    /// The copies are selected and lie in front.
    pub fn duplicate_selected(&mut self) {
        let mut copies: Vec<Item> = self.selected().map(|i| (**i).clone()).collect();
        copies.extend(self.pins_in(&self.selection));
        let (copies, folders) = self.renumber(copies, self.selected_folders(), true);
        self.add(copies, folders);
    }
    pub fn reorder_selected(&mut self, to_front: bool) {
        let ids = self.selection.clone();
        self.edit(|items| {
            let (picked, rest): (Vec<_>, Vec<_>) = items.drain(..).partition(|i| ids.contains(&i.id));
            let (a, b) = if to_front { (rest, picked) } else { (picked, rest) };
            items.extend(a);
            items.extend(b);
        });
    }
    pub fn select(&mut self, id: Option<ItemId>, toggle: bool) {
        self.pick_ids(id.into_iter().collect(), toggle);
    }
    /// Select these and what is grouped with them.
    fn pick_ids(&mut self, ids: HashSet<ItemId>, toggle: bool) {
        let ids = self.with_group(ids);
        if !toggle {
            self.selection = ids;
        } else if ids.iter().all(|i| self.selection.contains(i)) {
            self.selection.retain(|i| !ids.contains(i));
        } else {
            self.selection.extend(ids);
        }
        self.drop_parted();
    }

    /// Around everything on the canvas we are at.
    pub fn bounds(&self) -> Option<Rect> {
        self.contents(self.at())
    }
    pub fn selection_bounds(&self) -> Option<Rect> {
        union(self.selected_units().into_iter().filter_map(|u| self.place_of(u)))
    }

    /// Row by row, left to right, as it lies now.
    pub fn reading_order(&self, which: impl Fn(&Item) -> bool) -> Vec<Item> {
        in_rows(self.items.iter().filter(|i| which(i)).map(|i| (**i).clone()).collect())
    }

    /// Lay the selected items (or all) out in tidy rows around where they are now. Notes stay where they
    /// were written, unless they are selected too.
    pub fn arrange(&mut self) {
        self.lay_out(in_rows(self.to_arrange()));
    }
    /// The selected media as tall as the middle one of them.
    pub fn same_height(&mut self) {
        let things = self.to_arrange();
        // of several things a frame is one, and that keeps its size
        let whole: HashSet<ItemId> = things.iter().filter(|i| i.is_fence()).map(|i| i.id).collect();
        let in_whole = |i: &Item| whole.contains(&i.id) || whole.contains(&i.fence);
        let scales = |i: &Item| !in_whole(i) && self.get(i.id).is_none_or(|i| i.media().is_some());
        let mut order = in_rows(things.into_iter().filter(|i| scales(i) || in_whole(i)).collect());
        let row = middle_height(order.iter().filter(|i| scales(i)).map(|i| i.bounds().height()));
        for i in order.iter_mut().filter(|i| scales(i)) {
            let k = row / i.bounds().height().max(1e-3);
            i.sx *= k;
            i.sy *= k;
        }
        self.lay_out(order);
    }
    fn lay_out(&mut self, mut order: Vec<Item>) {
        // sizes may have changed on the way here: it stays around the middle of where everything was
        let Some(area) = union(order.iter().filter_map(|i| self.place_of(if self.folder(i.id).is_some() { Unit::Folder(i.id) } else { Unit::Item(i.id) }))) else { return };
        fences::as_wholes(&mut order, |o| layout_rows(o, area.center()));
        self.put(&order.into_iter().map(|i| (i.id, i)).collect());
    }
}

/// Row by row, left to right.
fn in_rows(mut order: Vec<Item>) -> Vec<Item> {
    let row = middle_height(order.iter().map(|i| i.bounds().height()));
    order.sort_by(|a, b| (a.y / row).round().total_cmp(&(b.y / row).round()).then(a.x.total_cmp(&b.x)));
    order
}

fn middle_height(heights: impl Iterator<Item = f32>) -> f32 {
    let mut heights: Vec<f32> = heights.collect();
    heights.sort_by(f32::total_cmp);
    heights.get(heights.len() / 2).copied().unwrap_or(1.0).max(1.0)
}

pub fn union(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    rects.reduce(|a, b| a.union(b))
}

/// Place items in rows that together are about as wide as a screen, centred on `centre`.
pub fn layout_rows(items: &mut [Item], centre: Pos2) {
    if items.is_empty() {
        return;
    }
    let area: f32 = items.iter().map(|i| (i.bounds().width() + GAP) * (i.bounds().height() + GAP)).sum();
    let widest = items.iter().map(|i| i.bounds().width()).fold(0.0, f32::max);
    let limit = (area * 1.6).sqrt().max(widest);
    let (mut x, mut y, mut row_h) = (0.0f32, 0.0f32, 0.0f32);
    for item in items.iter_mut() {
        let size = item.bounds().size();
        if x > 0.0 && x + size.x > limit {
            x = 0.0;
            y += row_h + GAP;
            row_h = 0.0;
        }
        item.set_centre(pos2(x + size.x / 2.0, y + size.y / 2.0));
        x += size.x + GAP;
        row_h = row_h.max(size.y);
    }
    if let Some(b) = union(items.iter().map(|i| i.bounds())) {
        let d = centre - b.center();
        for item in items {
            item.set_centre(item.centre() + d);
        }
    }
}

#[cfg(test)]
pub fn test_item(id: ItemId, x: f32, y: f32) -> Item {
    Item {
        id,
        content: Content::Media("x".into()),
        name: String::new(),
        x,
        y,
        w: 100.0,
        h: 50.0,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_shrink_when_the_outermost_item_is_deleted() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0), test_item(2, 5000.0, 0.0)]);
        assert!(b.bounds().unwrap().width() > 5000.0);
        b.select(Some(2), false);
        b.delete_selected();
        assert_eq!(b.bounds().unwrap().width(), 100.0);
        assert!(b.undo());
        assert!(b.bounds().unwrap().width() > 5000.0);
    }

    #[test]
    fn a_drag_is_one_undo_step_and_can_be_cancelled() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0)]);
        b.select(Some(1), false);
        b.begin();
        for _ in 0..10 {
            b.edit_selected(|i| i.x += 1.0);
        }
        b.commit();
        assert_eq!(b.get(1).unwrap().x, 10.0);
        b.begin();
        b.edit_selected(|i| i.x += 1.0);
        b.cancel();
        assert_eq!(b.get(1).unwrap().x, 10.0);
        b.undo();
        assert_eq!(b.get(1).unwrap().x, 0.0);
        assert!(!b.undo());
        b.redo();
        assert_eq!(b.get(1).unwrap().x, 10.0);
    }

    #[test]
    fn what_arrives_during_a_move_stays_when_the_move_is_given_up() {
        let mut b = Board::new(vec![test_item(1, 0.0, 0.0)]);
        b.select(Some(1), false);
        b.begin();
        b.edit_selected(|i| i.x = 50.0);
        b.arrive(vec![test_item(2, 300.0, 0.0)], vec![]);
        b.edit_selected(|i| i.x = 70.0);
        b.cancel();
        assert_eq!((b.items().len(), b.get(1).unwrap().x), (2, 0.0));
        b.undo();
        assert_eq!(b.items().len(), 1);
    }

    #[test]
    fn arranging_keeps_sizes_and_leaves_notes_alone() {
        let mut big = test_item(1, 0.0, 0.0);
        big.sx = 3.0;
        big.sy = 3.0;
        let mut note = test_item(3, 5.0, 5.0);
        note.content = Content::Note("n".into());
        let mut b = Board::new(vec![big, test_item(2, 10.0, 0.0), note]);
        b.arrange();
        assert_eq!((b.get(1).unwrap().sx, b.get(2).unwrap().sx), (3.0, 1.0));
        assert_eq!(b.get(3).unwrap().x, 5.0);
        b.selection = [1, 2].into();
        b.same_height();
        assert!((b.get(1).unwrap().bounds().height() - b.get(2).unwrap().bounds().height()).abs() < 0.1);
    }

    #[test]
    fn arranged_items_do_not_overlap() {
        let mut b = Board::new((1..40).map(|n| test_item(n, (n % 3) as f32 * 7.0, 0.0)).collect());
        b.arrange();
        for a in b.items() {
            for c in b.items().iter().filter(|c| c.id != a.id) {
                assert!(!a.bounds().shrink(0.5).intersects(c.bounds()));
            }
        }
    }
}
