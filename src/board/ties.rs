//! Groups: things that hang together when one of them is picked, without being put away anywhere.

use super::folders::{FolderId, Unit};
use super::{Board, ItemId};
use std::collections::HashSet;
use std::sync::Arc;

/// What items and folders in the same group share. 0 = none.
pub type Tie = u64;

impl Board {
    fn tie_of(&self, unit: Unit) -> Tie {
        match unit {
            Unit::Item(i) => self.get(i).map_or(0, |i| i.tie),
            Unit::Folder(f) => self.folder(f).map_or(0, |f| f.tie),
        }
    }
    fn ties(&self, units: &[Unit]) -> HashSet<Tie> {
        units.iter().map(|u| self.tie_of(*u)).filter(|t| *t != 0).collect()
    }
    /// `ids`, everything grouped with them, and what lies in the frames among all that.
    pub fn with_group(&self, mut ids: HashSet<ItemId>) -> HashSet<ItemId> {
        self.add_inside(&mut ids);
        let ties = self.ties(&self.units(&ids));
        if ties.is_empty() {
            return ids;
        }
        ids.extend(self.items.iter().filter(|i| ties.contains(&i.tie)).map(|i| i.id));
        for f in self.folders.iter().filter(|f| ties.contains(&f.tie)) {
            ids.extend(self.members(f.id));
        }
        self.add_inside(&mut ids);
        ids
    }
    /// Something selected is in a group.
    pub fn grouped(&self) -> bool {
        !self.ties(&self.selected_units()).is_empty()
    }

    /// More than one thing, that is not one group already.
    pub fn can_tie(&self) -> bool {
        let units = self.selected_units();
        let ties: HashSet<Tie> = units.iter().map(|u| self.tie_of(*u)).collect();
        units.len() > 1 && (ties.len() > 1 || ties.contains(&0))
    }
    /// Make one group of what is selected. Whole folders are in it as folders.
    pub fn tie(&mut self) -> bool {
        if !self.can_tie() {
            return false;
        }
        let units = self.selected_units();
        let tie = self.new_id();
        self.set_tie(&units, tie);
        true
    }
    /// Dissolve the groups in what is selected.
    pub fn untie(&mut self) -> bool {
        let ties = self.ties(&self.selected_units());
        self.change(|items, folders| {
            for i in items.iter_mut().filter(|i| ties.contains(&i.tie)) {
                Arc::make_mut(i).tie = 0;
            }
            for f in folders.iter_mut().filter(|f| ties.contains(&f.tie)) {
                f.tie = 0;
            }
        });
        !ties.is_empty()
    }
    fn set_tie(&mut self, units: &[Unit], tie: Tie) {
        let folders_in: HashSet<FolderId> = units.iter().filter_map(|u| if let Unit::Folder(f) = u { Some(*f) } else { None }).collect();
        let items_in: HashSet<ItemId> = units.iter().filter_map(|u| if let Unit::Item(i) = u { Some(*i) } else { None }).collect();
        self.change(|items, folders| {
            for i in items.iter_mut().filter(|i| items_in.contains(&i.id)) {
                Arc::make_mut(i).tie = tie;
            }
            for f in folders.iter_mut().filter(|f| folders_in.contains(&f.id)) {
                f.tie = tie;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_item;
    use super::*;

    fn three() -> Board {
        Board::new(vec![test_item(1, 0.0, 0.0), test_item(2, 200.0, 0.0), test_item(3, 1000.0, 0.0)])
    }

    #[test]
    fn one_of_a_group_picks_them_all_until_it_is_dissolved() {
        let mut b = three();
        b.selection = [1, 2].into();
        assert!(b.tie() && !b.tie());
        b.select(Some(3), false);
        b.select(Some(1), true);
        assert_eq!(b.selection.len(), 3);
        b.select(Some(2), true);
        assert_eq!(b.selection, [3].into());
        b.select(Some(2), false);
        assert!(b.grouped() && b.untie() && !b.grouped());
        b.select(Some(2), false);
        assert_eq!(b.selection, [2].into());
        b.undo();
        assert_eq!(b.with_group([1].into()).len(), 2);
    }

    #[test]
    fn copies_of_a_group_are_a_group_of_their_own() {
        let mut b = three();
        b.selection = [1, 2].into();
        b.tie();
        b.duplicate_selected();
        let copy = *b.selection.iter().next().unwrap();
        assert_eq!((b.with_group([copy].into()).len(), b.with_group([1].into()).len()), (2, 2));
    }

    #[test]
    fn a_folder_can_be_in_a_group() {
        let mut b = three();
        b.selection = [1, 2].into();
        b.fold();
        let f = b.selected_folder().unwrap();
        b.selection.insert(3);
        assert!(b.tie());
        b.select(Some(3), false);
        assert_eq!(b.selection.len(), 3);
        b.pick_folder(f, false);
        assert_eq!(b.selection.len(), 3);
        assert!(b.untie() && b.folder(f).is_some());
    }

    #[test]
    fn numbers_from_boards_older_than_folders_are_groups() {
        let mut items = vec![test_item(1, 0.0, 0.0), test_item(2, 200.0, 0.0)];
        items.iter_mut().for_each(|i| i.group = 7);
        let b = Board::load(items, vec![]);
        assert!(b.folders().is_empty() && b.items().iter().all(|i| i.group == 0));
        assert_eq!(b.with_group([1].into()).len(), 2);
    }
}
