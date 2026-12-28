//! Folders: a pile on the board with a canvas of its own inside.
//! What lies in a folder has its place on that canvas. The pile, called the tile, has a place and a size where the
//! folder itself lies. A `Lens` says where something inside is seen when the tile is looked into.

use super::ties::Tie;
use super::{Board, GAP, Item, ItemId, Items, fences, in_rows, middle_height, pack, union};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// 0 is the board itself.
pub type FolderId = u64;

/// Air around the contents where they are seen in the tile, as a part of its height.
const PORT_PAD: f32 = 0.05;
/// Each photo in a pile covers as much as a square with this side. The pile is measured in the same.
const PHOTO: f32 = 160.0;
/// How far the photos are turned, the one in front first.
const TURNS: [f32; PILE] = [0.0, 9.0, -11.7, 18.0, -5.4, -20.7, 14.4];
/// How much a turn differs from pile to pile, and how far a photo lies from the middle at most.
const UNEVEN: f32 = 2.2;
const ASTRAY: Vec2 = vec2(0.17 * PHOTO, 0.145 * PHOTO);
/// No photo is wider or higher than the first one by more than this: a wide one under a tall one would make a cross.
const PAST: f32 = 1.14;
/// The tile once had room for a name, and was always of this shape.
const NAMED: Vec2 = vec2(250.0, 220.0);
/// Where the pile was in that.
const NAMED_PILE: Vec2 = vec2(125.0, 88.0);
/// Deeper than this is a damaged file.
const DEEPEST: usize = 32;
/// Pictures in a pile.
const PILE: usize = 7;
/// Goes up when piles get another shape: tiles from before keep their height.
const PILED: u8 = 1;

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    /// The folder it lies in, 0 = the board.
    #[serde(default)]
    pub parent: FolderId,
    /// Centre and size of the tile, which is as wide as the pile in it. No size in boards from before folders had canvases.
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub w: f32,
    #[serde(default)]
    pub h: f32,
    /// The group it is in, 0 = none.
    #[serde(default)]
    pub tie: Tie,
    /// The kind of pile the tile was made for.
    #[serde(default)]
    pub piled: u8,
    /// The frame it lies in, 0 = none.
    #[serde(default)]
    pub fence: ItemId,
}
impl Folder {
    pub fn tile(&self) -> Rect {
        Rect::from_center_size(pos2(self.x, self.y), vec2(self.w, self.h))
    }
    fn set_tile(&mut self, r: Rect) {
        (self.x, self.y) = (r.center().x, r.center().y);
        (self.w, self.h) = (r.width(), r.height());
    }
    /// The place and size of its stand-in. A tile is never turned, and keeps its shape.
    fn take(&mut self, n: &Item) {
        let k = (n.sx * n.sy).abs().sqrt();
        self.set_tile(Rect::from_center_size(n.centre(), vec2(n.w, n.h) * k));
    }
}

pub type Folders = Arc<Vec<Folder>>;

/// From one canvas to another: a point `p` there is `offset + p * scale` here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub scale: f32,
    pub offset: Vec2,
}
impl Lens {
    pub const SAME: Self = Self { scale: 1.0, offset: Vec2::ZERO };
    /// `contents` as large as they can be in `tile`.
    fn new(tile: Rect, contents: Rect) -> Self {
        let port = tile.shrink(PORT_PAD * tile.height());
        let scale = (port.width() / contents.width().max(1e-3)).min(port.height() / contents.height().max(1e-3));
        Self { scale, offset: port.center().to_vec2() - contents.center().to_vec2() * scale }
    }
    pub fn point(self, p: Pos2) -> Pos2 {
        (p.to_vec2() * self.scale + self.offset).to_pos2()
    }
    pub fn rect(self, r: Rect) -> Rect {
        Rect::from_min_max(self.point(r.min), self.point(r.max))
    }
    pub fn item(self, i: &Item) -> Item {
        let mut i = i.clone();
        i.set_centre(self.point(i.centre()));
        i.sx *= self.scale;
        i.sy *= self.scale;
        i
    }
    /// First `inner`, then this.
    pub fn after(self, inner: Self) -> Self {
        Self { scale: self.scale * inner.scale, offset: inner.offset * self.scale + self.offset }
    }
    pub fn back(self) -> Self {
        Self { scale: 1.0 / self.scale, offset: -self.offset / self.scale }
    }
}

/// One thing on a canvas: an item, or a folder with everything in it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Unit {
    Item(ItemId),
    Folder(FolderId),
}
impl Unit {
    pub fn id(self) -> u64 {
        match self {
            Self::Item(i) | Self::Folder(i) => i,
        }
    }
}

/// What follows from items and folders, worked out again on every change.
#[derive(Default)]
pub(super) struct Layout {
    index: HashMap<ItemId, usize>,
    /// What lies directly on each canvas, last = in front.
    canvases: HashMap<FolderId, Vec<Unit>>,
    contents: HashMap<FolderId, Rect>,
    /// Everything in a folder, however deep.
    members: HashMap<FolderId, HashSet<ItemId>>,
    piles: HashMap<FolderId, Vec<ItemId>>,
    fans: HashMap<FolderId, Fan>,
    /// What lies in each frame.
    pub(super) fences: HashMap<ItemId, Vec<Unit>>,
}

/// Something is being moved.
pub(super) struct Hold {
    /// Items and folders.
    ids: HashSet<u64>,
    /// The canvas it is moved on, which keeps its size meanwhile: the board around it must not move.
    contents: Option<(FolderId, Rect)>,
}

/// The folders around something in `group`, outermost first.
pub(super) fn path(folders: &[Folder], group: FolderId) -> Vec<FolderId> {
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
fn paths(folders: &[Folder]) -> HashMap<FolderId, Vec<FolderId>> {
    folders.iter().map(|f| (f.id, path(folders, f.id))).chain([(0, vec![])]).collect()
}

/// No empty folders, nothing in a folder that is not there, and what lies in a folder lies together in depth.
pub(super) fn tidy(items: &mut Items, folders: &mut Folders) {
    if folders.is_empty() && items.iter().all(|i| i.group == 0) {
        return;
    }
    let mut paths = paths(folders);
    if items.iter().any(|i| !paths.contains_key(&i.group)) {
        for i in Arc::make_mut(items) {
            if !paths.contains_key(&i.group) {
                Arc::make_mut(i).group = 0;
            }
        }
    }
    let mut top: HashMap<FolderId, usize> = HashMap::new();
    for (n, i) in items.iter().enumerate() {
        for f in &paths[&i.group] {
            top.insert(*f, n);
        }
    }
    if folders.iter().any(|f| !top.contains_key(&f.id) || !paths.contains_key(&f.parent)) {
        let all = Arc::make_mut(folders);
        all.retain(|f| top.contains_key(&f.id));
        for f in all {
            if !top.contains_key(&f.parent) {
                f.parent = 0;
            }
        }
        paths = self::paths(folders);
    }
    let keys: Vec<Vec<usize>> = items.iter().enumerate().map(|(n, i)| paths[&i.group].iter().map(|f| top[f]).chain([n]).collect()).collect();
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

/// A tile that is given its place when its pile is known: the folder, the corner and the height of the tile.
pub(super) type Placed = (FolderId, Pos2, f32);

/// Folders that were a frame around their contents become a tile where that began. The contents stay as they lay.
pub(super) fn tiles_of_old(items: &[Item], folders: &mut [Folder]) -> Vec<Placed> {
    let mut order: Vec<(usize, usize)> = folders.iter().enumerate().filter(|(_, f)| !(f.w > 0.0 && f.h > 0.0)).map(|(n, f)| (path(folders, f.id).len(), n)).collect();
    // the innermost first: they are a part of what the ones around them hold
    order.sort_unstable_by(|a, b| b.cmp(a));
    let mut out = vec![];
    for (_, n) in order {
        let id = folders[n].id;
        let inside: Vec<Rect> = items.iter().filter(|i| i.group == id).map(Item::bounds).chain(folders.iter().filter(|f| f.parent == id && f.h > 0.0).map(Folder::tile)).collect();
        let Some(all) = union(inside.iter().copied()) else { continue };
        let height = inside.iter().map(|r| r.height()).sum::<f32>() / inside.len() as f32;
        folders[n].set_tile(Rect::from_min_size(all.min, Vec2::splat(height)));
        out.push((id, all.min, height));
    }
    out
}
/// Where the piles lie in tiles that had room for a name.
pub(super) fn piles_with_names(folders: &[Folder]) -> Vec<(FolderId, Pos2, f32)> {
    folders
        .iter()
        .filter(|f| f.piled != PILED && f.h > 0.0 && (f.w / f.h - NAMED.x / NAMED.y).abs() < 1e-5)
        .map(|f| (f.id, f.tile().min + NAMED_PILE * (f.h / NAMED.y), f.h / NAMED.y))
        .collect()
}

/// Tiles around another kind of pile than today's: the folder, the middle and the height.
pub(super) fn piles_of_old(folders: &mut [Folder]) -> Vec<(FolderId, Pos2, f32)> {
    let mut out = vec![];
    for f in folders.iter_mut().filter(|f| f.piled != PILED) {
        f.piled = PILED;
        if f.h > 0.0 {
            out.push((f.id, f.tile().center(), f.h));
        }
    }
    out
}

/// How the photos of a pile lie: on top of each other around one middle, each turned a little its own way.
#[derive(Clone)]
pub struct Fan {
    pub size: Vec2,
    /// The size of the first photo.
    front: Vec2,
    /// Of each photo: its middle from the middle of the pile, and how it is turned.
    pub photos: Vec<(Vec2, f32)>,
}
impl Fan {
    /// The same folder always gets the same pile.
    fn new(folder: FolderId, photos: &[&Item]) -> Self {
        let mut out = Self { size: Vec2::ZERO, front: Vec2::splat(PHOTO), photos: vec![] };
        if let Some(i) = photos.first() {
            out.front = i.half() * 2.0 * alike(i);
        }
        let mut chance = Chance(folder);
        let side = if chance.next() < 0.0 { -1.0 } else { 1.0 };
        let mut all = Rect::from_center_size(Pos2::ZERO, out.front);
        for (n, (i, turned)) in photos.iter().zip(TURNS).enumerate() {
            let (turned, at) = if n == 0 { (0.0, Vec2::ZERO) } else { (side * (turned + chance.next() * UNEVEN), vec2(chance.next(), chance.next()) * ASTRAY) };
            let (sin, cos) = turned.to_radians().sin_cos();
            let size = i.half() * 2.0 * out.scale(i);
            all = all.union(Rect::from_center_size(at.to_pos2(), vec2(size.x * cos + size.y * sin.abs(), size.x * sin.abs() + size.y * cos)));
            out.photos.push((at, turned));
        }
        for p in &mut out.photos {
            p.0 -= all.center().to_vec2();
        }
        out.size = all.size();
        out
    }
    /// What makes an item as large as it is in this pile.
    pub fn scale(&self, item: &Item) -> f32 {
        let (k, half) = (alike(item), item.half().max(Vec2::splat(1e-3)));
        let most = self.front * PAST / 2.0 / half;
        k.min(most.x).min(most.y)
    }
}
/// What makes an item cover as much as every other photo.
fn alike(item: &Item) -> f32 {
    let half = item.half().max(Vec2::splat(1e-3));
    PHOTO / 2.0 / (half.x * half.y).sqrt()
}
/// Wide or tall: 0 = a square.
fn shape(item: &Item) -> f32 {
    let half = item.half().max(Vec2::splat(1e-3));
    (half.x / half.y).ln()
}
/// Numbers between -1 and 1 that are the same every time (splitmix64).
struct Chance(u64);
impl Chance {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

fn free_name(folders: &[Folder]) -> String {
    (1..).map(|n| format!("Folder {n}")).find(|n| folders.iter().all(|f| f.name != *n)).unwrap_or_default()
}

/// The place for something of this size nearest to `near` that covers nothing: there, or beside or below one of `others`.
pub(super) fn free_spot(others: &[Rect], size: Vec2, near: Pos2) -> Rect {
    let there = Rect::from_center_size(near, size);
    let clear = |r: &Rect| !others.iter().any(|o| o.intersects(r.expand(GAP * 0.5)));
    if clear(&there) {
        return there;
    }
    let corners =
        others.iter().flat_map(|o| [pos2(o.max.x + GAP, o.min.y), pos2(o.min.x, o.max.y + GAP), pos2(o.min.x - GAP - size.x, o.min.y), pos2(o.min.x, o.min.y - GAP - size.y)]);
    let mut spots: Vec<Rect> = corners.map(|c| Rect::from_min_size(c, size)).collect();
    spots.sort_by(|a, b| (a.center() - near).length_sq().total_cmp(&(b.center() - near).length_sq()));
    spots.into_iter().find(clear).unwrap_or(there)
}

impl Board {
    pub(super) fn refresh(&mut self) {
        while self.trail.last().is_some_and(|f| self.folder(*f).is_none()) {
            self.trail.pop();
        }
        // a folder can also have been moved into another
        if let Some(f) = self.trail.last() {
            self.trail = path(&self.folders, *f);
        }
        let mut l = Layout { index: self.items.iter().enumerate().map(|(n, i)| (i.id, n)).collect(), ..Default::default() };
        let paths = paths(&self.folders);
        let grow = |all: &mut HashMap<FolderId, Rect>, f: FolderId, r: Rect| {
            all.entry(f).and_modify(|a| *a = a.union(r)).or_insert(r);
        };
        for i in self.items.iter() {
            let around = &paths[&i.group];
            // a folder lies in front as far as the frontmost thing in it: its items are together
            for (n, f) in around.iter().enumerate() {
                let members = l.members.entry(*f).or_default();
                if members.is_empty() {
                    let parent = if n == 0 { 0 } else { around[n - 1] };
                    l.canvases.entry(parent).or_default().push(Unit::Folder(*f));
                }
                members.insert(i.id);
            }
            l.canvases.entry(i.group).or_default().push(Unit::Item(i.id));
        }
        for f in self.folders.iter() {
            let pile = self.pile_of(&l, f.id);
            l.fans.insert(f.id, Fan::new(f.id, &pile.iter().map(|i| &*self.items[l.index[i]]).collect::<Vec<_>>()));
            l.piles.insert(f.id, pile);
        }
        // a tile has the shape of its pile and takes as much room as before; not while something is moved in it, or the
        // board around would move too
        let shape = |f: &Folder| l.fans[&f.id].size * (f.w * f.h / l.fans[&f.id].size.x / l.fans[&f.id].size.y).sqrt();
        if self.hold.as_ref().is_none_or(|h| h.contents.is_none()) && self.folders.iter().any(|f| (f.w - shape(f).x).abs() > f.h * 1e-4) {
            for f in Arc::make_mut(&mut self.folders) {
                (f.w, f.h) = shape(f).into();
            }
        }
        fences::fit(&mut self.items, &self.folders);
        self.fences_in(&mut l);
        for i in self.items.iter() {
            grow(&mut l.contents, i.group, i.bounds());
        }
        for f in self.folders.iter().filter(|f| l.members.contains_key(&f.id)) {
            grow(&mut l.contents, f.parent, f.tile());
        }
        if let Some((canvas, r)) = self.hold.as_ref().and_then(|h| h.contents) {
            l.contents.entry(canvas).and_modify(|c| *c = r);
        }
        self.layout = l;
        let (selection, layout) = (std::mem::take(&mut self.selection), &self.layout);
        self.selection = selection.into_iter().filter(|i| layout.index.contains_key(i)).collect();
    }

    /// The first picture in a folder and those that are most like it in shape, or a pile of wide and tall ones is not
    /// one. The ones in folders in it only when it has none of its own.
    fn pile_of(&self, l: &Layout, f: FolderId) -> Vec<ItemId> {
        let mut own: Vec<&Arc<Item>> = l.members.get(&f).into_iter().flatten().map(|i| &self.items[l.index[i]]).filter(|i| !i.is_fence()).collect();
        let row = middle_height(own.iter().map(|i| i.bounds().height()));
        own.sort_by(|a, b| {
            let key = |i: &Item| (rank(i), i.group != f);
            key(a).cmp(&key(b)).then((a.y / row).round().total_cmp(&(b.y / row).round())).then(a.x.total_cmp(&b.x)).then(a.id.cmp(&b.id))
        });
        let kind = own.first().map(|i| (rank(i), i.group != f));
        own.retain(|i| Some((rank(i), i.group != f)) == kind);
        if own.len() > PILE {
            let first = shape(own[0]);
            // in steps, so that it is still the first ones among those that are about the same
            own[1..].sort_by_key(|i| ((shape(i) - first).abs() * 5.0).round() as i32);
        }
        own.into_iter().take(PILE).map(|i| i.id).collect()
    }

    // ---------- where we are ----------

    /// The canvas that is worked on. 0 = the board itself.
    pub fn at(&self) -> FolderId {
        self.trail.last().copied().unwrap_or(0)
    }
    /// The folders we are in, outermost first.
    pub fn trail(&self) -> &[FolderId] {
        &self.trail
    }
    pub fn enter(&mut self, id: FolderId) {
        self.trail = path(&self.folders, id);
        self.selection.clear();
    }
    /// Out to the canvas around, with the folder we were in.
    pub fn leave(&mut self) -> Option<FolderId> {
        self.selection.clear();
        self.trail.pop()
    }
    /// The canvas an item lies on.
    pub fn canvas_of(&self, id: ItemId) -> FolderId {
        self.get(id).map_or(0, |i| i.group)
    }

    // ---------- asking ----------

    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }
    pub fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }
    pub(super) fn index(&self, id: ItemId) -> Option<usize> {
        self.layout.index.get(&id).copied()
    }
    pub fn members(&self, id: FolderId) -> HashSet<ItemId> {
        self.layout.members.get(&id).cloned().unwrap_or_default()
    }
    pub fn pile(&self, id: FolderId) -> &[ItemId] {
        self.layout.piles.get(&id).map_or(&[], Vec::as_slice)
    }
    pub fn fan(&self, id: FolderId) -> Fan {
        self.layout.fans.get(&id).cloned().unwrap_or_else(|| Fan::new(id, &[]))
    }
    /// Tiles with the corner here and this high. Not a step for undo.
    pub(super) fn place(&mut self, tiles: &[Placed]) {
        for (id, min, height) in tiles {
            let size = self.fan(*id).size;
            if let Some(f) = Arc::make_mut(&mut self.folders).iter_mut().find(|f| f.id == *id) {
                f.set_tile(Rect::from_min_size(*min, size * (height / size.y)));
            }
        }
        self.refresh();
    }
    /// Tiles that had room for a name close in around their piles, which stay as they are.
    pub(super) fn close_in(&mut self, piles: &[(FolderId, Pos2, f32)]) {
        let tiles: Vec<Placed> = piles
            .iter()
            .map(|(id, middle, unit)| {
                let size = self.fan(*id).size * *unit;
                (*id, *middle - size / 2.0, size.y)
            })
            .collect();
        self.place(&tiles);
    }
    /// Tiles from before today's piles close in around them, as high as they were.
    pub(super) fn pile_again(&mut self, tiles: &[(FolderId, Pos2, f32)]) {
        let tiles: Vec<Placed> = tiles
            .iter()
            .map(|(id, middle, height)| {
                let size = self.fan(*id).size;
                (*id, *middle - size * (height / size.y) / 2.0, *height)
            })
            .collect();
        self.place(&tiles);
    }
    /// What lies directly on a canvas, last = in front.
    pub fn on(&self, canvas: FolderId) -> &[Unit] {
        self.layout.canvases.get(&canvas).map_or(&[], Vec::as_slice)
    }
    /// The items on the canvas we are at, without folders.
    pub fn items_here(&self) -> impl Iterator<Item = &Arc<Item>> {
        let at = self.at();
        self.items.iter().filter(move |i| i.group == at)
    }
    pub fn contents(&self, canvas: FolderId) -> Option<Rect> {
        self.layout.contents.get(&canvas).copied()
    }
    /// From the canvas in a folder to the one it lies on.
    pub fn lens(&self, id: FolderId) -> Lens {
        match (self.folder(id), self.contents(id)) {
            (Some(f), Some(c)) => Lens::new(f.tile(), c),
            _ => Lens::SAME,
        }
    }
    /// An item in a folder as it would be seen from here, spread out in the tile.
    pub fn seen(&self, item: &Item) -> Item {
        let mut out = item.clone();
        for f in path(&self.folders, item.group).into_iter().rev().take_while(|f| *f != self.at()) {
            out = self.lens(f).item(&out);
        }
        out
    }
    /// Where something is on its canvas.
    pub fn place_of(&self, unit: Unit) -> Option<Rect> {
        match unit {
            Unit::Item(i) => self.get(i).map(|i| i.bounds()),
            Unit::Folder(f) => self.folder(f).map(Folder::tile),
        }
    }
    /// Which things here `ids` are: items, and folders with everything in them.
    pub fn units(&self, ids: &HashSet<ItemId>) -> Vec<Unit> {
        let whole = |u: &&Unit| match u {
            Unit::Item(i) => ids.contains(i),
            Unit::Folder(f) => self.layout.members[f].iter().all(|i| ids.contains(i)),
        };
        if ids.is_empty() { vec![] } else { self.on(self.at()).iter().filter(whole).copied().collect() }
    }
    pub fn selected_units(&self) -> Vec<Unit> {
        self.units(&self.selection)
    }
    /// The one folder that is selected, if that is all.
    pub fn selected_folder(&self) -> Option<FolderId> {
        match self.selected_units()[..] {
            [Unit::Folder(f)] => Some(f),
            _ => None,
        }
    }
    /// The items in these, however deep.
    pub fn ids_of(&self, units: &[Unit]) -> HashSet<ItemId> {
        let mut out = HashSet::new();
        for u in units {
            match u {
                Unit::Item(i) => _ = out.insert(*i),
                Unit::Folder(f) => out.extend(self.layout.members.get(f).into_iter().flatten()),
            }
        }
        out
    }
    /// The folders among these, and the ones in them.
    pub fn folders_of(&self, units: &[Unit]) -> Vec<Folder> {
        self.folders.iter().filter(|f| path(&self.folders, f.id).iter().any(|p| units.contains(&Unit::Folder(*p)))).cloned().collect()
    }

    // ---------- moving things as wholes ----------

    /// A thing as an item of its size and with its number: a folder is moved and laid out like a picture.
    pub fn stand_in(&self, unit: Unit) -> Option<Item> {
        match unit {
            Unit::Item(i) => self.get(i).cloned(),
            Unit::Folder(f) => self.folder(f).map(stand_in),
        }
    }
    /// What is selected here, to be moved.
    pub fn in_hand(&self) -> Vec<Arc<Item>> {
        self.selected_units().into_iter().filter_map(|u| self.stand_in(u)).map(Arc::new).collect()
    }
    /// Items and stand-ins as they are to be now. They stay on the canvas they are on.
    pub fn put(&mut self, new: &HashMap<u64, Item>) {
        let new = &self.stick_moved(new);
        let same = |i: &Item| new.get(&i.id).is_none_or(|n| Item { group: i.group, fence: i.fence, ..n.clone() } == *i);
        if self.items.iter().all(|i| same(i)) && self.folders.iter().filter(|f| new.contains_key(&f.id)).all(|f| same(&stand_in(f))) {
            return;
        }
        self.change(|items, folders| put(items, folders, new));
    }
    pub fn shift_selected(&mut self, by: Vec2) {
        let hand = self.in_hand();
        let moved = hand.iter().map(|i| {
            let mut i = (**i).clone();
            i.set_centre(i.centre() + by);
            (i.id, i)
        });
        self.put(&moved.collect());
    }

    pub fn pick_folder(&mut self, id: FolderId, toggle: bool) {
        self.pick_ids(self.members(id), toggle);
    }

    /// Pins are in nobody's way, and are no size to go by.
    fn is_pin(&self, unit: Unit) -> bool {
        matches!(unit, Unit::Item(i) if self.get(i).is_some_and(Item::is_pin))
    }

    /// Put what is selected in a new folder. Its tile takes the place of the first thing in it. Folders come along as folders.
    pub fn fold(&mut self) -> bool {
        let units = self.selected_units();
        if units.is_empty() || matches!(units[..], [Unit::Folder(_)]) {
            return false;
        }
        // made of things in one frame it lies there too
        let fences: HashSet<ItemId> = units.iter().filter(|u| !self.is_pin(**u)).map(|u| self.fence_of(*u)).collect();
        let fence = fences.iter().next().copied().filter(|f| fences.len() == 1 && !self.selection.contains(f)).unwrap_or(0);
        let id = self.new_id();
        let mut inside: Vec<Item> = in_rows(units.iter().filter(|u| !self.is_pin(**u)).filter_map(|u| self.stand_in(*u)).collect());
        let height = inside.iter().map(|i| i.bounds().height()).sum::<f32>() / inside.len().max(1) as f32;
        let all = union(inside.iter().map(|i| i.bounds()));
        let (Some(all), Some(first)) = (all, inside.first().map(|i| i.bounds().min)) else { return false };
        // picked from here and there: gathered, or they would be specks on a large canvas
        let others: Vec<Rect> = self.on(self.at()).iter().filter(|u| !units.contains(u) && !self.is_pin(**u)).filter_map(|u| self.place_of(*u)).collect();
        if others.iter().any(|o| o.intersects(all.shrink(GAP))) {
            fences::as_wholes(&mut inside, |o| super::layout_rows(o, all.center()));
        }
        let mut folder = Folder { id, name: free_name(&self.folders), parent: self.at(), piled: PILED, fence, ..Default::default() };
        folder.set_tile(Rect::from_min_size(first, Vec2::splat(height)));
        let inside: HashMap<u64, Item> = inside.into_iter().map(|i| (i.id, i)).collect();
        let began = self.pending.is_none();
        self.begin();
        self.change(|items, folders| {
            put(items, folders, &inside);
            folders.push(folder);
            move_to(items, folders, &units, id);
        });
        // a pile can be wider than the first photo: a little lower where another thing is in the way
        for part in [1.0, 0.85, 0.7] {
            self.place(&[(id, first, height * part)]);
            if self.folder(id).is_some_and(|f| !others.iter().any(|o| o.intersects(f.tile().shrink(0.5)))) {
                break;
            }
        }
        if began {
            self.commit();
        }
        self.pick_folder(id, false);
        true
    }
    /// Take the folders away and leave what was in them, where the tile was if there is room.
    pub fn unfold_selected(&mut self) -> bool {
        let gone: Vec<FolderId> = self.selected_units().into_iter().filter_map(|u| if let Unit::Folder(f) = u { Some(f) } else { None }).collect();
        if gone.is_empty() {
            return false;
        }
        let began = self.pending.is_none();
        self.begin();
        for id in gone {
            let units = self.on(id).to_vec();
            // what was in it takes its place in a frame
            let fence = self.folder(id).map_or(0, |f| f.fence);
            let free: Vec<Unit> = units.iter().copied().filter(|u| self.fence_of(*u) == 0 && !self.get(u.id()).is_some_and(Item::is_fence)).collect();
            self.send(&units, self.at(), None);
            self.set_fence(&free, fence);
        }
        if began {
            self.commit();
        }
        true
    }
    pub fn rename_folder(&mut self, id: FolderId, name: &str) {
        self.change(|_, folders| {
            if let Some(f) = folders.iter_mut().find(|f| f.id == id) {
                f.name = name.into();
            }
        });
    }

    /// Move things to another canvas, to a place where they cover nothing. Out of a folder they stay as large as they
    /// are and lie beside its tile, unless it is said where. Into one they take the size of what is there and close
    /// ranks with it. The place, if they moved.
    pub fn send(&mut self, units: &[Unit], to: FolderId, near: Option<Pos2>) -> Option<Rect> {
        let mut things: Vec<Item> = units.iter().filter_map(|u| self.stand_in(*u)).collect();
        let all = union(things.iter().map(|i| i.bounds()))?;
        let from = match units.first()? {
            Unit::Item(i) => self.canvas_of(*i),
            Unit::Folder(f) => self.folder(*f).map_or(0, |f| f.parent),
        };
        if from == to {
            return None;
        }
        if near.is_none() && to != 0 && (from == 0 || path(&self.folders, to).contains(&from)) {
            self.close_ranks(to, &mut things, true);
            let spot = union(things.iter().map(|i| i.bounds()));
            self.carry(units, to, &things.into_iter().map(|i| (i.id, i)).collect());
            return spot;
        }
        // a folder that will be empty makes room
        let leaves = |f: FolderId| f == from && self.on(f).iter().all(|u| units.contains(u) || self.is_pin(*u));
        let others: Vec<Rect> = self.on(to).iter().filter(|u| !matches!(u, Unit::Folder(f) if leaves(*f)) && !self.is_pin(**u)).filter_map(|u| self.place_of(*u)).collect();
        // seen from the canvas they go to, the folder they come from
        let tile = path(&self.folders, from).into_iter().find(|f| self.folder(*f).is_some_and(|f| f.parent == to)).and_then(|f| self.place_of(Unit::Folder(f)));
        let near = near.or(tile.map(|t| t.min + all.size() / 2.0)).or(self.contents(to).map(|c| pos2(c.min.x + all.width() / 2.0, c.max.y + GAP + all.height() / 2.0)));
        let spot = free_spot(&others, all.size(), near.unwrap_or(all.center()));
        for i in &mut things {
            i.set_centre(i.centre() + (spot.min - all.min));
        }
        let things: HashMap<u64, Item> = things.into_iter().map(|i| (i.id, i)).collect();
        self.change(|items, folders| {
            put(items, folders, &things);
            move_to(items, folders, units, to);
        });
        Some(spot)
    }
    /// Give new things a place around what lies on a canvas, and with `fit` the size of the pictures there.
    fn close_ranks(&self, canvas: FolderId, things: &mut [Item], fit: bool) {
        let there: Vec<Rect> = self.on(canvas).iter().filter_map(|u| self.place_of(*u)).collect();
        let pictures: Vec<Rect> = self.items.iter().filter(|i| i.group == canvas && i.media().is_some()).map(|i| i.bounds()).collect();
        fences::as_wholes(things, |things| {
            for i in things.iter_mut().filter(|i| fit && (i.media().is_some() || self.folder(i.id).is_some())) {
                let k = pack::as_large_as(&pictures, i.bounds().size());
                (i.sx, i.sy) = (i.sx * k, i.sy * k);
            }
            let sizes: Vec<Vec2> = things.iter().map(|i| i.bounds().size()).collect();
            for (i, c) in things.iter_mut().zip(pack::pack(&there, &sizes)) {
                i.set_centre(c);
            }
        });
    }
    /// Move things to another canvas, to exactly these places.
    pub fn carry(&mut self, units: &[Unit], to: FolderId, places: &HashMap<u64, Item>) {
        self.change(|items, folders| {
            put(items, folders, places);
            move_to(items, folders, units, to);
        });
    }

    /// Something is on the move. Until `let_go`, the canvas it is on does not change its size.
    pub fn hold(&mut self, ids: impl Iterator<Item = u64>) {
        if self.hold.is_none() {
            let at = self.at();
            self.hold = Some(Hold { ids: ids.collect(), contents: self.contents(at).filter(|_| at != 0).map(|c| (at, c)) });
        }
    }
    pub fn let_go(&mut self) {
        if self.hold.take().is_some() {
            self.refresh();
        }
    }
    pub fn held(&self, unit: Unit) -> bool {
        self.hold.as_ref().is_some_and(|h| h.ids.contains(&unit.id()))
    }
    /// The folder something would land in at `p` here. Never one that is itself on the move.
    pub fn folder_at(&self, p: Pos2) -> Option<FolderId> {
        // what lies in front of a tile is not in the way: it is the tile that is aimed at
        self.on(self.at()).iter().rev().filter(|u| !self.held(**u)).find_map(|u| match u {
            Unit::Folder(f) if self.folder(*f).is_some_and(|f| f.tile().contains(p)) => Some(*f),
            _ => None,
        })
    }

    /// New numbers for items and folders that are copied. A folder that did not come along is not theirs:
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
        let mut there: HashMap<ItemId, ItemId> = HashMap::new();
        for i in &mut items {
            let id = self.new_id();
            there.insert(i.id, id);
            i.id = id;
        }
        // a frame that did not come along is no more theirs than a folder
        let fence = |old: ItemId| there.get(&old).copied().unwrap_or(if same { old } else { 0 });
        items.iter_mut().map(|i| &mut i.fence).chain(folders.iter_mut().map(|f| &mut f.fence)).filter(|f| **f != 0).for_each(|f| *f = fence(*f));
        // tasks, events and pins are about the copy of their picture, when that came along
        for i in &mut items {
            if let super::Content::Pin(p) = &mut i.content {
                p.on = there.get(&p.on).copied().unwrap_or(if same { p.on } else { 0 });
            }
            for link in i.links_mut() {
                link.item = there.get(&link.item).copied().unwrap_or(link.item);
            }
        }
        self.copy_inks(&mut items);
        (items, folders)
    }
    /// The folders that are selected, for a copy.
    pub fn selected_folders(&self) -> Vec<Folder> {
        self.folders_of(&self.selected_units())
    }
    /// Lay new things, that all lie free, on a canvas: on the board around `at`, in a folder close around what is there.
    /// With `fit` they are as large as the pictures there.
    pub fn land(&self, canvas: FolderId, fit: bool, at: Option<Pos2>, items: &mut [Item], folders: &mut [Folder]) {
        let mut things: Vec<Item> = items.iter().filter(|i| i.group == 0).cloned().chain(folders.iter().filter(|f| f.parent == 0).map(stand_in)).collect();
        let Some(all) = union(things.iter().map(|i| i.bounds())) else { return };
        if canvas != 0 {
            self.close_ranks(canvas, &mut things, fit);
        } else if let Some(at) = at {
            for i in &mut things {
                i.set_centre(i.centre() + (at - all.center()));
            }
        }
        let things: HashMap<u64, Item> = things.into_iter().map(|i| (i.id, i)).collect();
        for i in items.iter_mut().filter(|i| i.group == 0) {
            *i = Item { group: canvas, ..things[&i.id].clone() };
        }
        for f in folders.iter_mut().filter(|f| f.parent == 0) {
            f.take(&things[&f.id]);
            f.parent = canvas;
        }
    }

    /// The things to lay out in rows: what is selected, what lies in the one selected folder, or everything here.
    pub(super) fn to_arrange(&self) -> Vec<Item> {
        let units = match self.selected_folder() {
            Some(f) => self.on(f).to_vec(),
            None if let Some(f) = self.selected_fence() => self.inside(f).to_vec(),
            None if self.selection.len() > 1 => self.selected_units(),
            // notes stay where they were written, but in a frame everything comes along with that
            None => self
                .on(self.at())
                .iter()
                .filter(|u| if let Unit::Item(i) = u { self.get(*i).is_some_and(|i| i.media().is_some() || i.is_fence() || i.fence != 0) } else { true })
                .copied()
                .collect(),
        };
        // a pin lies where its picture does
        let mut things: Vec<Item> = units.into_iter().filter_map(|u| self.stand_in(u)).collect();
        let fences: HashSet<ItemId> = things.iter().filter(|i| i.is_fence()).map(|i| i.id).collect();
        // but a free one in a frame comes along with that
        things.retain(|i| !i.is_pin() || fences.contains(&i.fence));
        things
    }
}

/// Photos come first in a pile, and pins last.
fn rank(i: &Item) -> u8 {
    if i.media().is_some() { 0 } else { 1 + u8::from(i.is_pin()) }
}

/// A folder as a thing on the board. It is none of the kinds that behave in a way of their own.
fn stand_in(f: &Folder) -> Item {
    Item {
        id: f.id,
        content: super::Content::Palette(vec![]),
        name: String::new(),
        x: f.x,
        y: f.y,
        w: f.w,
        h: f.h,
        sx: 1.0,
        sy: 1.0,
        rot: 0.0,
        crop: super::FULL_CROP,
        group: f.parent,
        tie: f.tie,
        fence: f.fence,
        ink: 0,
        ink_hidden: false,
    }
}
fn put(items: &mut [Arc<Item>], folders: &mut [Folder], new: &HashMap<u64, Item>) {
    for i in items {
        if let Some(n) = new.get(&i.id) {
            *i = Arc::new(Item { group: i.group, fence: i.fence, ..n.clone() });
        }
    }
    for f in folders {
        if let Some(n) = new.get(&f.id) {
            f.take(n);
        }
    }
}

/// Everything in `units` lies in `to`, in front of what was there.
fn move_to(items: &mut Vec<Arc<Item>>, folders: &mut [Folder], units: &[Unit], to: FolderId) {
    let units: HashSet<Unit> = units.iter().copied().collect();
    let paths = paths(folders);
    let moved = |i: &Item| units.contains(&Unit::Item(i.id)) || paths.get(&i.group).is_some_and(|p| p.iter().any(|f| units.contains(&Unit::Folder(*f))));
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
    fn tile(b: &Board, id: FolderId) -> Rect {
        b.folder(id).unwrap().tile()
    }

    #[test]
    fn a_folder_is_one_step_and_goes_away_with_ungroup() {
        let (mut b, id) = folder_of_two();
        assert_eq!((b.selected_folder(), b.folder(id).unwrap().name.as_str()), (Some(id), "Folder 1"));
        assert_eq!((b.on(0), b.on(id)), (&[Unit::Item(3), Unit::Folder(id)][..], &[Unit::Item(1), Unit::Item(2)][..]));
        assert!(!b.fold(), "a folder in a folder of its own is no use");
        assert!(b.unfold_selected());
        assert!(b.folders().is_empty() && b.items().iter().all(|i| i.group == 0));
        assert_eq!(b.get(2).unwrap().x - b.get(1).unwrap().x, 200.0);
        b.undo();
        assert_eq!(b.members(id), [1, 2].into());
        b.undo();
        assert!(b.folders().is_empty());
        assert_eq!(b.get(2).unwrap().x, 200.0);
    }

    #[test]
    fn the_lens_shows_the_contents_in_the_tile() {
        let (b, id) = folder_of_two();
        let l = b.lens(id);
        let seen = l.rect(b.contents(id).unwrap());
        assert!(tile(&b, id).contains_rect(seen) && (seen.center() - tile(&b, id).center()).length() < 0.01);
        assert!((l.back().point(l.point(pos2(3.0, 4.0))) - pos2(3.0, 4.0)).length() < 0.01);
        assert!((b.seen(b.get(1).unwrap()).centre() - l.point(Pos2::ZERO)).length() < 0.01);
        assert_eq!(b.pile(id), [1, 2]);
    }

    #[test]
    fn a_tile_is_as_large_as_its_pile() {
        let (mut b, id) = folder_of_two();
        let shape = |b: &Board| tile(b, id).width() / tile(b, id).height();
        let first = b.get(1).unwrap().bounds();
        assert!((tile(&b, id).min - first.min).length() < 0.01 && (tile(&b, id).height() - first.height()).abs() < 0.01, "in the place of the first");
        let (was, room) = (shape(&b), tile(&b, id).area());
        for n in [1, 2] {
            let mut i = b.get(n).unwrap().clone();
            i.sx /= 4.0;
            b.put(&[(n, i)].into());
        }
        assert!(shape(&b) < was * 0.6 && (tile(&b, id).area() / room - 1.0).abs() < 0.01, "tall photos, narrow tile");
        // saved when a tile had room for a name: the pile stays, the tile closes in
        let mut old = b.folder(id).unwrap().clone();
        (old.x, old.y, old.w, old.h, old.piled) = (500.0, 440.0, 1000.0, 880.0, 0);
        let items: Vec<Item> = b.items().iter().map(|i| (**i).clone()).collect();
        let b = Board::load(items, vec![old]);
        assert!((tile(&b, id).center() - pos2(500.0, 352.0)).length() < 0.01);
        assert!(
            (tile(&b, id).size() - b.fan(id).size * 4.0).length() < 0.01
                && (shape(&b) - shape(&Board::load(b.items().iter().map(|i| (**i).clone()).collect(), b.folders().to_vec()))).abs() < 1e-4
        );
    }

    #[test]
    fn inside_there_is_only_what_lies_there() {
        let (mut b, id) = folder_of_two();
        b.enter(id);
        assert_eq!((b.at(), b.items_here().count()), (id, 2));
        b.selection = [1, 3].into();
        assert_eq!(b.selected_units(), [Unit::Item(1)]);
        b.selection = [1, 2].into();
        assert!(b.fold(), "a folder in a folder");
        let inner = b.selected_folder().unwrap();
        assert_eq!((b.folder(inner).unwrap().parent, b.members(id).len()), (id, 2));
        b.enter(inner);
        assert_eq!(b.trail(), [id, inner]);
        // what we are in goes away: out to what is left
        b.undo();
        assert_eq!(b.at(), id);
        b.selection = [1, 2].into();
        b.delete_selected();
        assert!(b.at() == 0 && b.folders().is_empty());
    }

    #[test]
    fn things_move_between_canvases_and_cover_nothing() {
        let (mut b, id) = folder_of_two();
        b.select(Some(3), false);
        let size = b.get(3).unwrap().bounds().size();
        b.hold([3].into_iter());
        assert_eq!(b.folder_at(tile(&b, id).center()), Some(id));
        b.send(&[Unit::Item(3)], id, None);
        b.let_go();
        let new = b.get(3).unwrap().bounds();
        assert_eq!((b.members(id).len(), new.size()), (3, size));
        assert!([1, 2].iter().all(|i| !b.get(*i).unwrap().bounds().intersects(new)));
        b.enter(id);
        b.send(&[Unit::Item(1)], 0, None);
        assert_eq!((b.canvas_of(1), b.members(id).len()), (0, 2));
        assert!(!b.get(1).unwrap().bounds().intersects(tile(&b, id)));
        b.undo();
        b.undo();
        assert_eq!((b.canvas_of(3), b.get(3).unwrap().x), (0, 1000.0));
    }

    #[test]
    fn a_folder_is_moved_and_scaled_as_one_thing() {
        let (mut b, id) = folder_of_two();
        let before = tile(&b, id);
        let mut i = (*b.in_hand()[0]).clone();
        i.sx = 2.0;
        i.sy = 2.0;
        i.rot = 30.0;
        i.x += 50.0;
        b.put(&[(id, i)].into());
        let now = tile(&b, id);
        assert!((now.size() - before.size() * 2.0).length() < 0.01 && (now.center() - before.center() - vec2(50.0, 0.0)).length() < 0.01);
        assert_eq!(b.get(1).unwrap().x, 0.0, "what is in it lies where it lay");
        b.shift_selected(vec2(1.0, 0.0));
        assert!((tile(&b, id).center().x - before.center().x - 51.0).abs() < 0.01);
    }

    #[test]
    fn copies_of_a_folder_are_a_folder_of_their_own() {
        let (mut b, id) = folder_of_two();
        b.duplicate_selected();
        assert_eq!((b.folders().len(), b.members(id).len(), b.selection.len()), (2, 2, 2));
        assert_ne!(b.selected_folder(), Some(id));
        // one thing from a folder: its copy lies there too
        b.enter(id);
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
    fn picked_from_here_and_there_they_are_gathered() {
        let mut b = three();
        b.selection = [1, 3].into();
        b.fold();
        let id = b.folders()[0].id;
        assert!(b.contents(id).unwrap().width() < 260.0);
        b.undo();
        assert_eq!(b.get(3).unwrap().x, 1000.0);
    }

    #[test]
    fn arranging_moves_the_tile_and_not_what_is_in_it() {
        let (mut b, id) = folder_of_two();
        b.selection.clear();
        b.arrange();
        assert_eq!((b.get(1).unwrap().x, b.get(2).unwrap().x), (0.0, 200.0));
        assert!(!tile(&b, id).shrink(0.5).intersects(b.get(3).unwrap().bounds()));
        // with the folder selected it is what lies in it
        b.pick_folder(id, false);
        let before = tile(&b, id);
        b.arrange();
        assert!(tile(&b, id) == before && b.get(2).unwrap().x != 200.0);
    }

    #[test]
    fn folders_from_older_boards_get_a_tile() {
        let mut items = vec![test_item(1, 0.0, 0.0), test_item(2, 200.0, 0.0), test_item(3, 500.0, 0.0)];
        items[0].group = 8;
        items[1].group = 8;
        items[2].group = 7;
        let old: Vec<Folder> = serde_json::from_str(r#"[{"id":7,"name":"Out","closed":true},{"id":8,"name":"In","parent":7,"closed":false}]"#).unwrap();
        let b = Board::load(items, old);
        assert_eq!((b.on(0), b.on(7)), (&[Unit::Folder(7)][..], &[Unit::Folder(8), Unit::Item(3)][..]));
        let apart = (tile(&b, 7).min - b.contents(7).unwrap().min).length();
        assert!((tile(&b, 8).height() - b.get(1).unwrap().bounds().height()).abs() < 0.01 && apart < 0.01, "{apart}");
        assert_eq!(b.get(2).unwrap().x, 200.0);
    }

    #[test]
    fn a_pile_is_no_row_and_the_same_every_time() {
        let mut b = Board::new((1..=12).map(|n| test_item(n, n as f32 * 300.0, 0.0)).collect());
        // every other one is tall
        for n in (2..=12).step_by(2) {
            let mut i = b.get(n).unwrap().clone();
            (i.w, i.h) = (i.h, i.w);
            b.put(&[(n, i)].into());
        }
        b.selection = (1..=12).collect();
        assert!(b.fold());
        let id = b.folders()[0].id;
        assert_eq!(b.pile(id), [1, 3, 5, 7, 9, 11, 2], "those with the shape of the first one come first");
        let fan = b.fan(id);
        assert!(fan.size.x < fan.front.x * 1.7 && fan.size.y < fan.front.y * 2.0, "{:?} {:?}", fan.size, fan.front);
        let items: Vec<Item> = b.items().iter().map(|i| (**i).clone()).collect();
        // from before there were such piles: as high as it was, in the same place
        let mut old = b.folder(id).unwrap().clone();
        (old.w, old.h, old.piled) = (500.0, 200.0, 0);
        let again = Board::load(items, vec![old.clone()]);
        assert_eq!(again.fan(id).photos, fan.photos);
        let t = tile(&again, id);
        assert!((t.height() - 200.0).abs() < 0.01 && (t.center() - old.tile().center()).length() < 0.01 && t.width() < 400.0);
    }
}
