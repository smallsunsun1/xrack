//! Follow local tile edits without retaining the source model or tracking
//! every tile as a separate dependency of the UI.
use crate::{ChangeSignal, VecModel};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

const MAX_EDITS: usize = 1024;

#[doc(hidden)]
pub struct TileEdits {
    storage: Weak<dyn std::any::Any>,
    structure: (u64, u64),
    revision: u64,
    _subscription: Rc<ChangeSignal>,
    pending: Rc<RefCell<Vec<usize>>>,
}
impl TileEdits {
    pub fn watch(model: &VecModel<i64>) -> Self {
        let pending = Rc::new(RefCell::new(Vec::new()));
        let changes = Rc::downgrade(&pending);
        let subscription = model.observe_projection_changes(usize::MAX, move |index, _, _| {
            if let Some(changes) = changes.upgrade() {
                let mut rows = changes.borrow_mut();
                // One extra element marks overflow. Fall back to rebuilding
                // on the next paint if this observer has fallen behind.
                if rows.len() <= MAX_EDITS {
                    rows.push(index);
                }
            }
            false
        });
        Self {
            storage: model.weak_storage(),
            structure: model.structure_stamp_untracked(),
            revision: model.edit_stamp().1,
            _subscription: subscription,
            pending,
        }
    }
    /// Append changed indices in write order. False invalidates the cache,
    /// including edits supplied by a different projected model snapshot.
    pub fn drain(&mut self, model: &VecModel<i64>, indices: &mut Vec<usize>) -> bool {
        if self.structure != model.structure_stamp_untracked()
            || !self.storage.ptr_eq(&model.weak_storage())
        {
            return false;
        }
        let next = model.edit_stamp().1;
        let mut pending = self.pending.borrow_mut();
        if pending.len() > MAX_EDITS || (next != self.revision && pending.is_empty()) {
            return false;
        }
        self.revision = next;
        indices.append(&mut pending);
        true
    }
}

#[test]
fn independent_consumers_track_only_live_edits_and_reject_reorder() {
    let tiles = VecModel::from(vec![0i64; 2048]);
    let mut a = TileEdits::watch(&tiles);
    let mut b = TileEdits::watch(&tiles);
    assert_eq!(tiles.set_sorted_rows(vec![(4, 1), (19, 3), (111, 6)]), 3);
    let mut edits = vec![];
    assert!(a.drain(&tiles, &mut edits));
    assert_eq!(edits, [4, 19, 111]);
    edits.clear();
    assert!(a.drain(&tiles, &mut edits) && edits.is_empty());
    assert!(tiles.set_row(19, 1));
    assert!(b.drain(&tiles, &mut edits));
    assert_eq!(edits, [4, 19, 111, 19]);
    assert!(!a.drain(&VecModel::from(vec![0; 2048]), &mut edits));
    assert!(tiles.move_row(0, 12));
    assert!(!a.drain(&tiles, &mut edits));
    drop(tiles);
    assert!(b.storage.upgrade().is_none());
}

#[test]
fn long_gaps_do_not_create_an_unbounded_edit_log() {
    let tiles = VecModel::from(vec![0i64; 2048]);
    let mut observer = TileEdits::watch(&tiles);
    assert_eq!(
        tiles.set_sorted_rows((0..2048).map(|i| (i, 1)).collect()),
        2048
    );
    assert_eq!(observer.pending.borrow().len(), MAX_EDITS + 1);
    assert!(!observer.drain(&tiles, &mut Vec::new()));
}
