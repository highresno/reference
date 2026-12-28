//! Task lists and calendars on the board: changing one, and the height they get from what is in them.

use super::*;
use crate::calendar::Calendar;
use crate::tasks::{Link, Tasks};

impl Item {
    pub fn list(&self) -> Option<&Tasks> {
        if let Content::Tasks(l) = &self.content { Some(l) } else { None }
    }
    pub fn calendar(&self) -> Option<&Calendar> {
        if let Content::Calendar(c) = &self.content { Some(c) } else { None }
    }
    /// The pictures that something in it is about.
    pub fn links_mut(&mut self) -> Vec<&mut Link> {
        match &mut self.content {
            Content::Tasks(l) => l.tasks.iter_mut().filter_map(|t| t.picture.as_mut()).collect(),
            Content::Calendar(c) => c.entries.iter_mut().filter_map(|e| e.picture.as_mut()).collect(),
            _ => vec![],
        }
    }
    /// The same place and size, but for how high it is.
    pub fn lies_as(&self, o: &Self) -> bool {
        let shape = |i: &Self| (i.w, i.sx, i.sy, i.rot, i.group);
        shape(self) == shape(o) && (self.corners()[0] - o.corners()[0]).length() < 0.1 * self.sx.abs().max(1e-3)
    }
    /// What it is called where it can't be seen.
    pub fn title(&self) -> &str {
        match &self.content {
            Content::Tasks(_) if self.name.is_empty() => crate::tasks::NAMELESS,
            Content::Calendar(_) if self.name.is_empty() => crate::calendar::NAMELESS,
            Content::Fence(_) if self.name.is_empty() => crate::fence::NAMELESS,
            _ => &self.name,
        }
    }
}

impl Board {
    /// How something was before the step that is going on.
    pub fn was(&self, id: ItemId) -> Option<&Item> {
        self.pending.as_ref()?.items.iter().find(|i| i.id == id).map(|i| &**i)
    }
    pub fn stepping(&self) -> bool {
        self.pending.is_some()
    }
    /// The step that is going on came to nothing: everything is as it was, but what is selected stays.
    pub fn drop_step(&mut self) {
        let selection = self.selection.clone();
        self.cancel();
        self.selection = selection.into_iter().filter(|i| self.index(*i).is_some()).collect();
    }
    pub fn edit_list<R>(&mut self, id: ItemId, change: impl FnOnce(&mut Tasks) -> R) -> Option<R> {
        self.edit_card(id, |c| if let Content::Tasks(l) = c { Some(change(l)) } else { None })
    }
    pub fn edit_calendar<R>(&mut self, id: ItemId, change: impl FnOnce(&mut Calendar) -> R) -> Option<R> {
        self.edit_card(id, |c| if let Content::Calendar(l) = c { Some(change(l)) } else { None })
    }
    fn edit_card<R>(&mut self, id: ItemId, change: impl FnOnce(&mut Content) -> Option<R>) -> Option<R> {
        let mut change = Some(change);
        let mut out = None;
        self.edit_items(&[id].into(), |i| {
            if let Some(change) = change.take() {
                out = change(&mut i.content);
            }
        });
        out
    }
    /// Something is as large as what is in it. Its top left corner stays, and with `follow` the lists and cards right
    /// below it come along. While it is seen upright that is where its corner is. It follows from what was done, so it
    /// is no step of its own. Pictures never move by themselves.
    pub fn fit_size(&mut self, id: ItemId, size: Vec2, follow: bool, upright: bool) {
        let Some(item) = self.get(id) else { return };
        let grown = (size - vec2(item.w, item.h)) * vec2(item.sx.abs(), item.sy.abs());
        let mut below: HashSet<ItemId> = HashSet::new();
        if follow {
            self.find_below(item, &mut below);
        }
        self.change_now(|items, _| {
            for i in items.iter_mut() {
                if i.id == id {
                    let i = Arc::make_mut(i);
                    (i.w, i.h) = size.into();
                    i.set_centre(i.centre() + rotate(grown / 2.0, if upright { 0.0 } else { i.rot }));
                } else if below.contains(&i.id) {
                    Arc::make_mut(i).y += grown.y;
                }
            }
        });
    }
    pub fn fit_height(&mut self, id: ItemId, h: f32, follow: bool, upright: bool) {
        if let Some(w) = self.get(id).map(|i| i.w) {
            self.fit_size(id, vec2(w, h), follow, upright);
        }
    }
    fn find_below(&self, item: &Item, found: &mut HashSet<ItemId>) {
        if item.rot != 0.0 || !item.grows() {
            return;
        }
        let b = item.bounds();
        let reach = 2.0 * GAP * item.sy.abs().max(1.0);
        for i in self.items.iter().filter(|i| i.id != item.id && i.grows() && i.rot == 0.0 && i.group == item.group) {
            let c = i.bounds();
            if (c.min.y - b.max.y).abs() <= reach && (c.center().x - b.center().x).abs() < b.width().min(c.width()) / 2.0 && found.insert(i.id) {
                self.find_below(i, found);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(id: ItemId, y: f32) -> Item {
        Item { content: Content::Tasks(Tasks::default()), h: 100.0, ..test_item(id, 0.0, y) }
    }

    #[test]
    fn lists_below_follow_and_pictures_stay() {
        let mut far = list(4, 220.0);
        far.x = 500.0;
        let mut b = Board::new(vec![list(1, 50.0), list(2, 166.0), list(3, 282.0), far, test_item(5, 0.0, 141.0)]);
        b.fit_height(1, 130.0, true, false);
        let y = |id| b.get(id).unwrap().y;
        assert_eq!([y(1), y(2), y(3), y(4), y(5)], [65.0, 196.0, 312.0, 220.0, 141.0]);
        assert_eq!(b.get(1).unwrap().bounds().min.y, 0.0);
        assert!(!b.undo(), "it is no step");
        b.fit_height(1, 100.0, false, false);
        assert_eq!(b.get(2).unwrap().y, 196.0);
    }

    #[test]
    fn the_top_of_a_turned_list_stays() {
        let mut i = list(1, 0.0);
        (i.rot, i.sx, i.sy) = (90.0, 2.0, 2.0);
        let corner = i.corners()[0];
        let mut b = Board::new(vec![i]);
        b.fit_height(1, 40.0, true, false);
        assert!((b.get(1).unwrap().corners()[0] - corner).length() < 1e-3);
    }

    #[test]
    fn a_link_follows_a_picture_that_is_copied_along() {
        let link = Some(crate::tasks::Link { item: 2, hash: "x".into() });
        let task = crate::tasks::Task { id: 1, text: "a".into(), picture: link, ..Default::default() };
        let with = Item { content: Content::Tasks(Tasks { tasks: vec![task], hide: false }), ..list(1, 0.0) };
        let picture = test_item(2, 300.0, 0.0);
        let mut b = Board::new(vec![with.clone(), picture.clone()]);
        let about = |i: &Item| i.list().unwrap().tasks[0].picture.clone().unwrap().item;
        let (both, _) = b.renumber(vec![with.clone(), picture], vec![], true);
        assert_eq!(about(&both[0]), both[1].id);
        let (alone, _) = b.renumber(vec![with], vec![], true);
        assert_eq!(about(&alone[0]), 2);
    }

    #[test]
    fn growing_and_shrinking_again_is_no_change() {
        let mut i = list(1, 1234.567);
        i.sx = 0.37;
        i.sy = 0.37;
        let mut b = Board::new(vec![i.clone()]);
        for h in [131.3, 77.7, 402.1, 100.0] {
            b.fit_height(1, h, true, false);
        }
        assert!(b.get(1).unwrap().lies_as(&i));
        i.x += 1.0;
        assert!(!b.get(1).unwrap().lies_as(&i));
    }

    #[test]
    fn a_step_that_came_to_nothing_leaves_the_selection() {
        let mut b = Board::new(vec![list(1, 0.0)]);
        b.begin();
        b.select(Some(1), false);
        b.edit_list(1, |l| l.hide = true);
        assert!(!b.was(1).unwrap().list().unwrap().hide);
        b.drop_step();
        assert!(!b.get(1).unwrap().list().unwrap().hide && b.is_selected(1) && !b.undo());
    }
}
