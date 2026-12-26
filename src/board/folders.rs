//! Folders on the board: a frame around some items with a name on it, that can be closed to a small one.
//! A folder has no place or size of its own. Both follow from what lies in it.

use super::ties::Tie;
use super::{Board, GAP, Item, ItemId, Items, union};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub type FolderId = u64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    /// The folder it lies in, 0 = none.
    #[serde(default)]
    pub parent: FolderId,
    #[serde(default)]
    pub closed: bool,
    /// The group it is in, 0 = none.
    #[serde(default)]
    pub tie: Tie,
}

pub type Folders = Arc<Vec<Folder>>;

// Everything about the frame is a part of how tall the items in it are, so it scales along with them.
const PAD: f32 = 0.05;
const TITLE: f32 = 0.14;
const CLOSED_WIDTH: f32 = 1.3;
/// Deeper than this is a damaged file.
const DEEPEST: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub rect: Rect,
    /// Height of the strip with the name.
    pub title: f32,
    pub pad: f32,
}
impl Frame {
    /// Where the contents are, below the name.
    pub fn inside(&self) -> Rect {
        Rect::from_min_max(self.rect.min + vec2(self.pad, self.title), self.rect.max - Vec2::splat(self.pad))
    }
}

/// What follows from items and folders, worked out again on every change.
#[derive(Default)]
pub(super) struct Layout {
    frames: HashMap<FolderId, Frame>,
    members: HashMap<FolderId, HashSet<ItemId>>,
    /// Items in a closed folder, with the outermost closed one: that is what is seen of them.
    hidden: HashMap<ItemId, FolderId>,
}

/// Something is being moved: folders it is taken from keep their frame, so it can be put back or taken out.
pub(super) struct Hold {
    items: HashSet<ItemId>,
    frames: HashMap<FolderId, Frame>,
}

/// One thing at one level: an item, or a folder with everything in it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Unit {
    Item(ItemId),
    Folder(FolderId),
}

/// The folders around something in `group`, outermost first.
fn path(folders: &[Folder], group: FolderId) -> Vec<FolderId> {
    let mut out = vec![];
    let mut at = group;
    while at != 0 && out.len() < DEEPEST {
        let Some(f) = folders.iter().find(|f| f.id == at) else { break };
        out.push(at);
        at = f.parent;
    }
    out.reverse();
    out
}

/// No empty folders, nothing in a folder that is not there, and what lies in a folder lies together in depth.
pub(super) fn tidy(items: &mut Items, folders: &mut Folders) {
    if folders.is_empty() && items.iter().all(|i| i.group == 0) {
        return;
    }
    if items.iter().any(|i| i.group != 0 && !folders.iter().any(|f| f.id == i.group)) {
        for i in Arc::make_mut(items) {
            if i.group != 0 && !folders.iter().any(|f| f.id == i.group) {
                Arc::make_mut(i).group = 0;
            }
        }
    }
    let paths: Vec<Vec<FolderId>> = items.iter().map(|i| path(folders, i.group)).collect();
    let mut top: HashMap<FolderId, usize> = HashMap::new();
    for (n, p) in paths.iter().enumerate() {
        for f in p {
            top.insert(*f, n);
        }
    }
    if folders.iter().any(|f| !top.contains_key(&f.id) || f.parent != 0 && !folders.iter().any(|p| p.id == f.parent)) {
        let there: HashSet<FolderId> = top.keys().copied().collect();
        let all = Arc::make_mut(folders);
        all.retain(|f| there.contains(&f.id));
        for f in all {
            if !there.contains(&f.parent) {
                f.parent = 0;
            }
        }
    }
    let keys: Vec<Vec<usize>> = paths.iter().enumerate().map(|(n, p)| p.iter().map(|f| top[f]).chain([n]).collect()).collect();
    if !keys.is_sorted() {
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by(|a, b| keys[*a].cmp(&keys[*b]));
        *items = Arc::new(order.into_iter().map(|n| items[n].clone()).collect());
    }
}

/// Boards from before there were folders have groups in the same place.
pub(super) fn groups_of_old(items: &mut [Item], folders: &[Folder]) {
    for i in items {
        if i.group != 0 && !folders.iter().any(|f| f.id == i.group) {
            i.tie = std::mem::take(&mut i.group);
        }
    }
}

fn free_name(folders: &[Folder]) -> String {
    (1..).map(|n| format!("Folder {n}")).find(|n| folders.iter().all(|f| f.name != *n)).unwrap_or_default()
}

impl Board {
    pub(super) fn refresh(&mut self) {
        let mut l = Layout::default();
        // in solo there are only the items
        if !self.unfolded && !self.folders.is_empty() {
            let mut heights: HashMap<FolderId, f32> = HashMap::new();
            let mut deep: Vec<(usize, FolderId)> = self.folders.iter().map(|f| (path(&self.folders, f.id).len(), f.id)).collect();
            deep.sort_unstable_by(|a, b| b.cmp(a));
            let mut inner: HashMap<FolderId, Rect> = HashMap::new();
            let grow = |all: &mut HashMap<FolderId, Rect>, f: FolderId, r: Rect| {
                all.entry(f).and_modify(|a| *a = a.union(r)).or_insert(r);
            };
            for i in self.items.iter().filter(|i| i.group != 0) {
                grow(&mut inner, i.group, i.bounds());
                for f in path(&self.folders, i.group) {
                    l.members.entry(f).or_default().insert(i.id);
                    *heights.entry(f).or_default() += i.half().y * 2.0;
                }
            }
            // the innermost first: the ones around them need their size
            for (_, id) in deep {
                let (Some(contents), Some(folder)) = (inner.get(&id).copied(), self.folder(id)) else { continue };
                let members = &l.members[&id];
                let u = heights[&id] / members.len() as f32;
                let (pad, title) = (PAD * u, TITLE * u);
                let min = contents.min - vec2(pad, title);
                let size = if folder.closed { vec2(CLOSED_WIDTH * u + 2.0 * pad, u + title + pad) } else { contents.max + Vec2::splat(pad) - min };
                let mut frame = Frame { rect: Rect::from_min_size(min, size), title, pad };
                if let Some(h) = &self.hold
                    && members.iter().any(|i| h.items.contains(i))
                    && !members.iter().all(|i| h.items.contains(i))
                    && let Some(f) = h.frames.get(&id)
                {
                    frame = *f;
                }
                l.frames.insert(id, frame);
                if folder.parent != 0 {
                    grow(&mut inner, folder.parent, frame.rect);
                }
            }
            for i in self.items.iter().filter(|i| i.group != 0) {
                if let Some(f) = path(&self.folders, i.group).into_iter().find(|f| self.folder(*f).is_some_and(|f| f.closed)) {
                    l.hidden.insert(i.id, f);
                }
            }
        }
        self.layout = l;
    }

    // ---------- asking ----------

    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }
    pub fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }
    /// The folders around an item, outermost first. None in solo, where there are only items.
    pub fn around(&self, item: &Item) -> Vec<FolderId> {
        if self.unfolded || item.group == 0 { vec![] } else { path(&self.folders, item.group) }
    }
    pub fn frame(&self, id: FolderId) -> Option<Frame> {
        self.layout.frames.get(&id).copied()
    }
    pub fn members(&self, id: FolderId) -> HashSet<ItemId> {
        self.layout.members.get(&id).cloned().unwrap_or_default()
    }
    /// The closed folder that is seen instead of this item.
    pub fn hidden_in(&self, id: ItemId) -> Option<FolderId> {
        self.layout.hidden.get(&id).copied()
    }
    /// Where something is seen on the board.
    pub fn place_of(&self, unit: Unit) -> Option<Rect> {
        match unit {
            Unit::Item(i) => match self.hidden_in(i) {
                Some(f) => self.frame(f).map(|f| f.rect),
                None => self.get(i).map(|i| i.bounds()),
            },
            Unit::Folder(f) => self.frame(f).map(|f| f.rect),
        }
    }
    /// All of a folder is picked, and it is the folder that is meant and not the only thing in it.
    fn whole(&self, id: FolderId, picked: &HashSet<ItemId>) -> bool {
        self.layout.members.get(&id).is_some_and(|m| m.iter().all(|i| picked.contains(i)) && (m.len() > 1 || self.picked == Some(id) || self.folder(id).is_some_and(|f| f.closed)))
    }
    /// What `ids` are at the highest level: whole folders, and items by themselves.
    pub fn units(&self, ids: &HashSet<ItemId>) -> Vec<Unit> {
        let whole: HashSet<FolderId> = self.folders.iter().map(|f| f.id).filter(|f| self.whole(*f, ids)).collect();
        let mut out = vec![];
        for i in self.items.iter().filter(|i| ids.contains(&i.id)) {
            let u = self.around(i).into_iter().find(|f| whole.contains(f)).map_or(Unit::Item(i.id), Unit::Folder);
            if out.last() != Some(&u) {
                out.push(u);
            }
        }
        out
    }
    pub fn selected_units(&self) -> Vec<Unit> {
        self.units(&self.selection)
    }
    /// The one folder that is selected, if that is all.
    pub fn selected_folder(&self) -> Option<FolderId> {
        // the innermost of folders with exactly the same in them is the one that was pointed at
        if let Some(f) = self.picked.filter(|f| self.layout.members.get(f) == Some(&self.selection)) {
            return Some(f);
        }
        match self.selected_units()[..] {
            [Unit::Folder(f)] => Some(f),
            _ => None,
        }
    }
    fn parent_of(&self, unit: Unit) -> FolderId {
        match unit {
            Unit::Item(i) => self.get(i).map_or(0, |i| i.group),
            Unit::Folder(f) => self.folder(f).map_or(0, |f| f.parent),
        }
    }
    /// What lies directly in a folder, or on the board with 0.
    pub(super) fn children(&self, parent: FolderId) -> Vec<Unit> {
        let folders = self.folders.iter().filter(|f| f.parent == parent).map(|f| Unit::Folder(f.id));
        self.items.iter().filter(|i| i.group == parent).map(|i| Unit::Item(i.id)).chain(folders).collect()
    }

    // ---------- changing ----------

    pub fn pick_folder(&mut self, id: FolderId, toggle: bool) {
        let members = self.members(id);
        let all = self.with_group(members.clone());
        let alone = all.len() == members.len();
        let members = all;
        if toggle {
            if members.iter().all(|i| self.selection.contains(i)) {
                self.selection.retain(|i| !members.contains(i));
            } else {
                self.selection.extend(members);
            }
            self.picked = None;
        } else {
            self.selection = members;
            self.picked = alone.then_some(id);
        }
    }

    /// Put what is selected in a new folder. It is closed, so it takes the place of the first thing in it and covers
    /// nothing. Whole folders come along as folders.
    pub fn fold(&mut self) -> bool {
        let units = self.selected_units();
        if units.is_empty() || matches!(units[..], [Unit::Folder(_)]) {
            return false;
        }
        let id = self.new_id();
        let parent = self.parent_of(units[0]);
        let parent = if units.iter().all(|u| self.parent_of(*u) == parent) { parent } else { 0 };
        let folder = Folder { id, name: free_name(&self.folders), parent, closed: true, tie: 0 };
        // picked from here and there: gathered, or the open folder would lie over everything in between
        let mut together: Vec<Item> = super::in_rows(units.iter().filter_map(|u| self.stand_in(*u)).collect());
        let all = union(together.iter().map(|i| i.bounds()));
        let others = self.children(parent).into_iter().filter(|u| !units.contains(u)).filter_map(|u| self.place_of(u));
        let mut gathered = HashMap::new();
        if let (Some(all), Some(first)) = (all, together.first().map(|i| i.bounds().min))
            && { others }.any(|o| o.intersects(all.shrink(GAP)))
        {
            super::layout_rows(&mut together, all.center());
            let now = union(together.iter().map(|i| i.bounds())).unwrap_or(all).min;
            together.iter_mut().for_each(|i| i.set_centre(i.centre() + (first - now)));
            gathered = self.follow(together);
        }
        self.change(|items, folders| {
            for i in items.iter_mut() {
                if let Some(n) = gathered.remove(&i.id) {
                    *i = Arc::new(n);
                }
            }
            folders.push(folder);
            move_to(items, folders, &units, id);
        });
        self.pick_folder(id, false);
        true
    }
    /// Take the folders away and leave what was in them.
    pub fn unfold_selected(&mut self) -> bool {
        let gone: Vec<FolderId> = match self.selected_folder() {
            Some(f) => vec![f],
            None => self.selected_units().into_iter().filter_map(|u| if let Unit::Folder(f) = u { Some(f) } else { None }).collect(),
        };
        if gone.is_empty() {
            return false;
        }
        self.change(|items, folders| {
            for id in gone {
                let parent = folders.iter().find(|f| f.id == id).map_or(0, |f| f.parent);
                folders.retain(|f| f.id != id);
                for f in folders.iter_mut().filter(|f| f.parent == id) {
                    f.parent = parent;
                }
                for i in items.iter_mut().filter(|i| i.group == id) {
                    Arc::make_mut(i).group = parent;
                }
            }
        });
        self.picked = None;
        true
    }
    pub fn rename_folder(&mut self, id: FolderId, name: &str) {
        self.change(|_, folders| {
            if let Some(f) = folders.iter_mut().find(|f| f.id == id) {
                f.name = name.into();
            }
        });
    }
    pub fn close_folder(&mut self, id: FolderId, closed: bool) {
        let members = self.members(id);
        self.change(|items, folders| {
            if let Some(f) = folders.iter_mut().find(|f| f.id == id) {
                f.closed = closed;
            }
            if !closed {
                // it needs more room than it had: over what lies there now
                let (inside, rest): (Vec<_>, Vec<_>) = items.drain(..).partition(|i| members.contains(&i.id));
                items.extend(rest.into_iter().chain(inside));
            }
        });
    }
    /// Open every folder around an item, so it can be seen.
    pub fn reveal(&mut self, id: ItemId) {
        while let Some(f) = self.hidden_in(id) {
            self.close_folder(f, false);
        }
    }

    /// Something is on the move. Until `let_go`, the folders it came from stand still.
    pub fn hold(&mut self, items: impl Iterator<Item = ItemId>) {
        if self.hold.is_none() {
            self.hold = Some(Hold { items: items.collect(), frames: self.layout.frames.clone() });
            self.refresh();
        }
    }
    pub fn let_go(&mut self) {
        if self.hold.take().is_some() {
            self.refresh();
        }
    }
    pub fn held(&self, id: ItemId) -> bool {
        self.hold.as_ref().is_some_and(|h| h.items.contains(&id))
    }
    pub fn on_the_move(&self, id: FolderId) -> bool {
        self.hold.as_ref().is_some_and(|h| self.layout.members.get(&id).is_some_and(|m| m.iter().all(|i| h.items.contains(i))))
    }
    /// The folder something would land in at `p`. Never one that is itself on the move.
    pub fn folder_at(&self, p: Pos2) -> Option<FolderId> {
        // the frontmost at the outer level, then as deep in that as there is one
        let mut best: Vec<FolderId> = vec![];
        for i in self.items.iter().rev().filter(|i| !self.held(i.id)) {
            let mut around = self.around(i);
            if let Some(shut) = around.iter().position(|f| self.folder(*f).is_some_and(|f| f.closed)) {
                around.truncate(shut + 1);
            }
            while around.last().is_some_and(|f| self.on_the_move(*f) || !self.frame(*f).is_some_and(|f| f.rect.contains(p))) {
                around.pop();
            }
            if around.len() > best.len() && (best.is_empty() || best[0] == around[0]) {
                best = around;
            }
        }
        best.last().copied()
    }
    /// Would letting go here change which folder anything lies in?
    pub fn moves_to(&self, folder: Option<FolderId>) -> bool {
        let Some(h) = &self.hold else { return false };
        !self.unfolded && self.units(&h.items).into_iter().any(|u| self.parent_of(u) != folder.unwrap_or(0))
    }
    /// What is held now lies in `folder`, or on the open board.
    pub fn put_in(&mut self, folder: Option<FolderId>) {
        if !self.moves_to(folder) {
            return;
        }
        let Some(h) = &self.hold else { return };
        let ids = h.items.clone();
        let units = self.units(&ids);
        let to = folder.unwrap_or(0);
        // dropped on a closed one it goes below what is there, not on top of it
        let shift = self.below(folder, union(units.iter().filter_map(|u| self.place_of(*u))));
        self.change(|items, folders| {
            move_to(items, folders, &units, to);
            for i in items.iter_mut().filter(|i| ids.contains(&i.id)) {
                let c = i.centre() + shift;
                Arc::make_mut(i).set_centre(c);
            }
        });
        if folder.is_some_and(|f| self.folder(f).is_some_and(|f| f.closed)) {
            self.selection.clear();
        }
    }
    /// How far to move something that lands in a closed folder.
    pub fn below(&self, folder: Option<FolderId>, what: Option<Rect>) -> Vec2 {
        let Some(id) = folder.filter(|f| self.folder(*f).is_some_and(|f| f.closed)) else { return Vec2::ZERO };
        let inside = union(self.items.iter().filter(|i| !self.held(i.id) && self.layout.members[&id].contains(&i.id)).map(|i| i.bounds()));
        match (inside, what) {
            (Some(a), Some(b)) => pos2(a.min.x, a.max.y + GAP) - b.min,
            _ => Vec2::ZERO,
        }
    }

    /// New numbers for items and folders that are copied. A folder that did not come along whole is not theirs:
    /// on the `same` board the item stays in it, elsewhere it lies free.
    pub fn renumber(&mut self, mut items: Vec<Item>, mut folders: Vec<Folder>, same: bool) -> (Vec<Item>, Vec<Folder>) {
        let mut new: HashMap<FolderId, FolderId> = HashMap::new();
        for f in &mut folders {
            let id = self.new_id();
            new.insert(f.id, id);
            f.id = id;
        }
        let there: HashSet<FolderId> = self.folders.iter().map(|f| f.id).collect();
        let to = |old: FolderId| new.get(&old).copied().unwrap_or(if same && there.contains(&old) { old } else { 0 });
        for f in &mut folders {
            f.parent = to(f.parent);
        }
        for i in &mut items {
            i.group = to(i.group);
        }
        let mut ties: HashMap<Tie, Tie> = HashMap::new();
        for tie in items.iter_mut().map(|i| &mut i.tie).chain(folders.iter_mut().map(|f| &mut f.tie)).filter(|t| **t != 0) {
            *tie = *ties.entry(*tie).or_insert_with(|| self.new_id());
        }
        for i in &mut items {
            i.id = self.new_id();
        }
        (items, folders)
    }
    /// The folders that are selected whole, for a copy.
    pub fn selected_folders(&self) -> Vec<Folder> {
        self.folders.iter().filter(|f| self.whole(f.id, &self.selection)).cloned().collect()
    }

    /// The units to lay out in rows: what is selected, what lies in the one selected folder, or everything on the board.
    pub(super) fn to_arrange(&self) -> Vec<Item> {
        let units = match self.selected_folder() {
            Some(f) => self.children(f),
            None if self.selection.len() > 1 => self.selected_units(),
            // notes stay where they were written
            None => self.children(0).into_iter().filter(|u| if let Unit::Item(i) = u { self.get(*i).is_some_and(|i| i.media().is_some()) } else { true }).collect(),
        };
        units.into_iter().filter_map(|u| self.stand_in(u)).collect()
    }
    /// A folder as an item of its size, to be laid out like one.
    pub(super) fn stand_in(&self, unit: Unit) -> Option<Item> {
        match unit {
            Unit::Item(i) => self.get(i).cloned(),
            Unit::Folder(f) => {
                let r = self.frame(f)?.rect;
                Some(Item {
                    id: f,
                    content: super::Content::Note(String::new()),
                    name: String::new(),
                    x: r.center().x,
                    y: r.center().y,
                    w: r.width(),
                    h: r.height(),
                    sx: 1.0,
                    sy: 1.0,
                    rot: 0.0,
                    crop: super::FULL_CROP,
                    group: 0,
                    tie: 0,
                })
            }
        }
    }
    /// What a stand-in went through happens to everything in its folder.
    pub(super) fn follow(&self, stand_ins: Vec<Item>) -> HashMap<ItemId, Item> {
        let mut out = HashMap::new();
        for s in stand_ins {
            let Some(from) = self.frame(s.id).map(|f| f.rect) else {
                out.insert(s.id, s);
                continue;
            };
            for i in self.items.iter().filter(|i| self.layout.members[&s.id].contains(&i.id)) {
                let mut i = (**i).clone();
                i.set_centre(s.centre() + (i.centre() - from.center()) * s.sx);
                i.sx *= s.sx;
                i.sy *= s.sy;
                out.insert(i.id, i);
            }
        }
        out
    }
}

/// Everything in `units` lies in `to`, in front of what was there.
fn move_to(items: &mut Vec<Arc<Item>>, folders: &mut [Folder], units: &[Unit], to: FolderId) {
    let moved = |i: &Item| units.contains(&Unit::Item(i.id)) || path(folders, i.group).iter().any(|f| units.contains(&Unit::Folder(*f)));
    let (picked, rest): (Vec<_>, Vec<_>) = items.drain(..).partition(|i| moved(i));
    items.extend(rest.into_iter().chain(picked));
    for i in items.iter_mut().filter(|i| units.contains(&Unit::Item(i.id)) && i.group != to) {
        Arc::make_mut(i).group = to;
    }
    for f in folders.iter_mut().filter(|f| units.contains(&Unit::Folder(f.id))) {
        f.parent = to;
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_item;
    use super::*;

    fn three() -> Board {
        Board::new(vec![test_item(1, 0.0, 0.0), test_item(2, 200.0, 0.0), test_item(3, 1000.0, 0.0)])
    }
    fn folder_of_two() -> (Board, FolderId) {
        let mut b = three();
        b.selection = [1, 2].into();
        assert!(b.fold());
        let id = b.folders()[0].id;
        (b, id)
    }

    #[test]
    fn a_folder_is_one_step_and_goes_away_with_ungroup() {
        let (mut b, id) = folder_of_two();
        assert_eq!((b.selected_folder(), b.folder(id).unwrap().name.as_str()), (Some(id), "Folder 1"));
        assert!(!b.fold(), "a folder in a folder of its own is no use");
        assert!(b.unfold_selected());
        assert!(b.folders().is_empty() && b.items().iter().all(|i| i.group == 0));
        b.undo();
        assert_eq!(b.members(id), [1, 2].into());
        b.undo();
        assert!(b.folders().is_empty());
    }

    #[test]
    fn a_closed_folder_is_small_and_moves_with_what_is_in_it() {
        let (mut b, id) = folder_of_two();
        let shut = b.frame(id).unwrap().rect;
        b.close_folder(id, false);
        let open = b.frame(id).unwrap().rect;
        b.close_folder(id, true);
        assert!(shut.width() < open.width() && (shut.min - open.min).length() < 0.01);
        assert_eq!((b.hidden_in(1), b.hidden_in(3)), (Some(id), None));
        b.edit_selected(|i| i.x += 50.0);
        assert!((b.frame(id).unwrap().rect.min.x - shut.min.x - 50.0).abs() < 0.01);
        b.reveal(2);
        assert_eq!(b.hidden_in(1), None);
    }

    #[test]
    fn what_was_picked_here_and_there_is_gathered() {
        let mut b = three();
        b.selection = [1, 3].into();
        b.fold();
        let id = b.folders()[0].id;
        b.close_folder(id, false);
        assert_eq!(b.get(1).unwrap().x, 0.0);
        assert!(b.frame(id).unwrap().rect.width() < 260.0);
        b.undo();
        b.undo();
        assert_eq!(b.get(3).unwrap().x, 1000.0);
        // side by side they stay where they are
        let (b, _) = folder_of_two();
        assert_eq!((b.get(1).unwrap().x, b.get(2).unwrap().x), (0.0, 200.0));
    }

    #[test]
    fn things_are_dragged_out_of_a_folder_and_into_it() {
        let (mut b, id) = folder_of_two();
        b.close_folder(id, false);
        b.select(Some(1), false);
        b.begin();
        b.hold([1].into_iter());
        let before = b.frame(id).unwrap();
        b.edit_selected(|i| i.x += 60.0);
        assert_eq!(b.frame(id).unwrap(), before, "the frame stands still while something in it moves");
        assert_eq!(b.folder_at(pos2(60.0, 0.0)), Some(id));
        assert!(!b.moves_to(Some(id)));
        b.edit_selected(|i| i.y += 5000.0);
        let to = b.folder_at(pos2(60.0, 5000.0));
        assert_eq!(to, None);
        b.put_in(to);
        b.commit();
        b.let_go();
        assert_eq!(b.members(id), [2].into());

        b.select(Some(3), false);
        b.begin();
        b.hold([3].into_iter());
        b.put_in(b.folder_at(pos2(200.0, 0.0)));
        b.commit();
        b.let_go();
        assert_eq!(b.members(id), [2, 3].into());
        b.undo();
        assert_eq!(b.members(id), [2].into());
    }

    #[test]
    fn dropped_on_a_closed_folder_it_does_not_cover_what_is_there() {
        let (mut b, id) = folder_of_two();
        b.close_folder(id, true);
        b.select(Some(3), false);
        b.hold([3].into_iter());
        b.put_in(Some(id));
        b.let_go();
        let new = b.get(3).unwrap().bounds();
        assert!([1, 2].iter().all(|i| !b.get(*i).unwrap().bounds().intersects(new)));
    }

    #[test]
    fn folders_lie_in_folders_and_an_emptied_one_is_gone() {
        let (mut b, inner) = folder_of_two();
        b.selection.insert(3);
        assert!(b.fold());
        let outer = b.selected_folder().unwrap();
        assert_eq!((b.folder(inner).unwrap().parent, b.members(outer).len()), (outer, 3));
        b.close_folder(outer, false);
        assert!(b.frame(outer).unwrap().rect.contains_rect(b.frame(inner).unwrap().rect));
        let at = |id| b.folder_at(b.frame(id).unwrap().inside().center());
        assert_eq!((at(inner), b.folder_at(b.get(3).unwrap().centre())), (Some(inner), Some(outer)));
        b.close_folder(outer, true);
        assert_eq!(b.hidden_in(1), Some(outer));
        b.pick_folder(outer, false);
        assert!(b.unfold_selected());
        assert_eq!((b.folders().len(), b.folder(inner).unwrap().parent), (1, 0));
        b.selection = [1, 2].into();
        b.delete_selected();
        assert!(b.folders().is_empty());
    }

    #[test]
    fn copies_of_a_folder_are_a_folder_of_their_own() {
        let (mut b, id) = folder_of_two();
        b.duplicate_selected();
        assert_eq!((b.folders().len(), b.members(id).len(), b.selection.len()), (2, 2, 2));
        assert_ne!(b.selected_folder(), Some(id));
        // one thing from a folder: its copy lies there too
        b.select(Some(1), false);
        b.duplicate_selected();
        assert_eq!((b.folders().len(), b.members(id).len()), (2, 3));
        // on another board it lies free
        let (items, _) = Board::new(vec![]).renumber(vec![b.get(1).unwrap().clone()], vec![], false);
        assert_eq!(items[0].group, 0);
    }

    #[test]
    fn what_lies_in_a_folder_lies_together_in_depth() {
        let mut b = three();
        b.selection = [1, 3].into();
        b.fold();
        let order: Vec<ItemId> = b.items().iter().map(|i| i.id).collect();
        assert_eq!(order, [2, 1, 3]);
        b.select(Some(2), false);
        b.reorder_selected(true);
        assert_eq!(b.items().last().unwrap().id, 2);
    }

    #[test]
    fn arranging_keeps_a_folder_together() {
        let (mut b, id) = folder_of_two();
        b.selection.clear();
        let apart = b.get(2).unwrap().x - b.get(1).unwrap().x;
        b.arrange();
        assert!((b.get(2).unwrap().x - b.get(1).unwrap().x - apart).abs() < 0.01);
        assert!(!b.frame(id).unwrap().rect.shrink(0.5).intersects(b.get(3).unwrap().bounds()));
    }

    #[test]
    fn scaling_a_folder_scales_its_frame() {
        let (mut b, id) = folder_of_two();
        let before = b.frame(id).unwrap().rect;
        b.edit_selected(|i| {
            i.x = before.min.x + (i.x - before.min.x) * 2.0;
            i.y = before.min.y + (i.y - before.min.y) * 2.0;
            i.sx *= 2.0;
            i.sy *= 2.0;
        });
        let after = b.frame(id).unwrap().rect;
        assert!((after.min - before.min).length() < 0.1 && (after.width() - before.width() * 2.0).abs() < 0.1);
    }
}
