//! Changes between two concrete scene snapshots in logical child order.
//! A delta never owns a scene, a live control or its dependency subscriptions.
use crate::{ItemKind, Node, NodeChanges, SharedNodeIdentity};
use std::{ops::Range, rc::Rc};

/// A checked patch for exactly one pair of snapshots. The default is a full
/// comparison, used for a new mount, structural change or a dense replacement.
#[derive(Clone, Default)]
pub struct SceneDelta(State);

#[derive(Clone, Default)]
enum State {
    #[default]
    Full,
    Same(SharedNodeIdentity),
    Sparse(Rc<Patch>),
}

struct Patch {
    base: SharedNodeIdentity,
    target: SharedNodeIdentity,
    changes: NodeChanges,
    entries: Vec<(Range<usize>, NodeChanges, Option<SharedNodeIdentity>)>,
    paths: Vec<usize>,
}

/// A changed storage location. An ancestor may have unchanged own inputs
/// even when its children changed. Paths use logical table column indices.
#[derive(Clone, Copy)]
pub struct SceneUpdate<'a> {
    pub path: &'a [usize],
    pub changes: NodeChanges,
    source: Option<&'a SharedNodeIdentity>,
}

impl SceneUpdate<'_> {
    /// A fixed declaration can only update a slot from this exact source.
    pub fn replaces_slot(&self, old: &Node) -> bool {
        self.source.is_some_and(|id| id.matches(old))
    }
}

impl SceneDelta {
    /// Keep a bounded edit log. Dense scenes use the ordinary traversal
    /// instead of keeping a second unbounded index of their contents.
    pub fn between(before: &Node, after: &Node) -> Self {
        if before.shares_storage_with(after) {
            return Self(State::Same(after.snapshot_identity()));
        }
        let mut patch = Patch {
            base: before.snapshot_identity(),
            target: after.snapshot_identity(),
            changes: NodeChanges::default(),
            entries: Vec::new(),
            paths: Vec::new(),
        };
        let result = visit_changes(
            before,
            after,
            None,
            &mut Vec::new(),
            &mut |path, prev, next, parent| {
                if patch.entries.len() >= 512
                    || path.len() > 512
                    || patch.paths.len() + path.len() > 8192
                {
                    return None;
                }
                let changes = prev.changes_as_child(next, parent);
                let start = patch.paths.len();
                patch.paths.extend_from_slice(path);
                patch.entries.push((
                    start..patch.paths.len(),
                    changes,
                    prev.render_plan().map(|_| prev.snapshot_identity()),
                ));
                patch.changes.merge(changes);
                Some(())
            },
        );
        if result.is_some() {
            Self(State::Sparse(Rc::new(patch)))
        } else {
            Self::default()
        }
    }

    pub fn is_full(&self) -> bool {
        matches!(self.0, State::Full)
    }

    pub fn matches(&self, before: &Node, after: &Node) -> bool {
        match &self.0 {
            State::Full => false,
            State::Same(id) => id.matches(before) && id.matches(after),
            State::Sparse(p) => p.base.matches(before) && p.target.matches(after),
        }
    }

    pub fn matches_source(&self, before: &SharedNodeIdentity, after: &Node) -> bool {
        match &self.0 {
            State::Full => false,
            State::Same(id) => id == before && id.matches(after),
            State::Sparse(p) => &p.base == before && p.target.matches(after),
        }
    }

    pub fn changes(&self) -> Option<NodeChanges> {
        match &self.0 {
            State::Full => None,
            State::Same(_) => Some(NodeChanges::default()),
            State::Sparse(p) => Some(p.changes),
        }
    }

    pub fn updates(&self) -> impl ExactSizeIterator<Item = SceneUpdate<'_>> {
        let (paths, entries) = match &self.0 {
            State::Sparse(p) => (p.paths.as_slice(), p.entries.as_slice()),
            _ => (&[][..], &[][..]),
        };
        entries
            .iter()
            .map(move |(range, changes, source)| SceneUpdate {
                path: &paths[range.clone()],
                changes: *changes,
                source: source.as_ref(),
            })
    }

    pub fn permits_layout_reuse(&self) -> bool {
        self.changes().is_some_and(|c| !c.measure && !c.transform)
    }
}

// A storage match prunes the entire branch, even when a parent has
// changed. Logical indices matter for virtualized table columns.
pub(super) fn visit_changes<'a>(
    old: &Node,
    node: &'a Node,
    parent: Option<ItemKind>,
    path: &mut Vec<usize>,
    visit: &mut impl FnMut(&[usize], &Node, &'a Node, Option<ItemKind>) -> Option<()>,
) -> Option<()> {
    if old.shares_storage_with(node) {
        return Some(());
    }
    if !same_slot(old, node) || old.children.len() != node.children.len() {
        return None;
    }
    if node.kind == ItemKind::Empty {
        return old.same_frame_inputs(node).then_some(());
    }
    visit(path, old, node, parent)?;
    if node.children.is_empty() {
        return Some(());
    }
    // Identical dense lengths do not imply identical logical paths. A
    // different projection needs keyed reconciliation before publishing.
    let columns = &node.table_columns().window;
    if &old.table_columns().window != columns {
        return None;
    }
    old.changed_children_match(node, |slot, prior, child| {
        let Some(index) = columns.logical_index(slot) else {
            return false;
        };
        path.push(index);
        let valid = visit_changes(prior, child, Some(node.kind), path, visit).is_some();
        path.pop();
        valid
    })
    .then_some(())
}

pub(super) fn same_slot(old: &Node, new: &Node) -> bool {
    old.kind == new.kind
        && old.element_id() == new.element_id()
        && old.routing_row_key() == new.routing_row_key()
        && old.loader_mount() == new.loader_mount()
        && old.dynamic_mount_key() == new.dynamic_mount_key()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Length, PropertyId as Id, SceneIndex};
    #[test]
    fn one_proof_serves_geometry_and_scene_index_but_cannot_cross_a_skipped_frame() {
        let mut leaf = Node::builder(ItemKind::Rectangle, None)
            .input(Id::WIDTH, Length(50.))
            .build();
        leaf.mark_paint_only_background();
        let first = Node::builder(ItemKind::Window, None)
            .child(leaf.clone())
            .child(leaf)
            .build();
        let mut second = first.clone();
        second.children_mut()[0].write_input(Id::BACKGROUND, Color(0x334455ff));
        let patch = SceneDelta::between(&first, &second);
        assert!(patch.matches(&first, &second));
        assert!(patch.permits_layout_reuse());
        assert!(patch.updates().nth(1).unwrap().changes.paint);
        let mut third = second.clone();
        third.children_mut()[1].write_input(Id::WIDTH, Length(52.));
        let last = SceneDelta::between(&second, &third);
        assert!(!last.matches(&first, &third));
        assert!(!last.permits_layout_reuse());
        let mut direct = SceneIndex::default();
        let mut consumer = SceneIndex::default();
        for index in [&mut direct, &mut consumer] {
            index.synchronize(&first, 1);
        }
        let changed = consumer.synchronize_delta(&third, 1, &last);
        assert_eq!(changed, direct.synchronize(&third, 1));
        assert_eq!((changed.paint, changed.measure), (2, 1));
        assert_eq!(consumer.synchronize_delta(&second, 2, &patch).inserted, 3);
        third.push_child(Node::hidden());
        assert!(SceneDelta::between(&second, &third).is_full());
        let same = SceneDelta::between(&second, &second);
        assert!(same.matches(&second, &second) && same.updates().len() == 0);
    }

    #[test]
    fn virtual_columns_use_logical_paths_and_reject_address_remapping() {
        let columns = crate::TableColumnWindow::from_indices(100, vec![0, 97]);
        let mut first = Node::new(ItemKind::TableRow, None);
        let cell = Node::new(ItemKind::TableCell, None);
        first.replace_table_cells(columns, vec![cell.clone(), cell.clone()]);
        let mut next = first.clone();
        next.child_at_mut(97).unwrap().write_input(Id::TEXT, "new");
        let delta = SceneDelta::between(&first, &next);
        let paths = delta.updates().map(|m| m.path.to_vec()).collect::<Vec<_>>();
        assert_eq!(paths, [vec![], vec![97]]);
        assert!(next.child_at_mut(1).is_none());
        let mut index = SceneIndex::default();
        index.synchronize(&first, 0);
        let changes = index.synchronize_delta(&next, 0, &delta);
        assert_eq!(changes.paint, 1);
        next.replace_table_cells(
            crate::TableColumnWindow::from_indices(100, vec![0, 98]),
            vec![cell.clone(), cell],
        );
        assert!(SceneDelta::between(&first, &next).is_full());
    }

    #[test]
    fn view_projection_flags_agree_with_layout_checks() {
        let old = Node::new(ItemKind::Camera2D, None);
        for key in [Id::ZOOM, Id::ROTATION] {
            let mut next = old.clone();
            next.write_input(key, 2.0);
            let delta = SceneDelta::between(&old, &next);
            assert!(delta.changes().unwrap().transform);
            assert_eq!(delta.permits_layout_reuse(), old.same_frame_inputs(&next));
        }
        let group = Node::builder(ItemKind::Rectangle, None)
            .child(Node::new(ItemKind::Rectangle, None))
            .build();
        let mut clipped = group.clone();
        clipped.write_input(Id::CLIP, true);
        let delta = SceneDelta::between(&group, &clipped);
        assert!(delta.changes().unwrap().clip);
        assert_eq!(
            delta.permits_layout_reuse(),
            group.same_frame_inputs(&clipped)
        );
    }

    #[test]
    fn structural_and_dense_edits_do_not_publish_a_partial_log() {
        let make = |name| {
            Node::builder(ItemKind::Window, None)
                .children((0..600).map(|_| Node::new(ItemKind::Label, name)))
                .build()
        };
        let first = make(None);
        assert!(SceneDelta::between(&first, &make(None)).is_full());
        let mut other = first.clone();
        other.children_mut()[599] = Node::new(ItemKind::Label, Some("replaced"));
        assert!(SceneDelta::between(&first, &other).is_full());
    }
}
