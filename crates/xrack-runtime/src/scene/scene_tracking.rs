use crate::ItemKind;
use crate::{Node, RowKey};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering},
};

/// Identity of one node within a committed scene, independent of its path.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SceneNodeId(u64);

impl SceneNodeId {
    pub fn number(self) -> u64 {
        self.0
    }

    fn allocate() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneChanges {
    pub inserted: usize,
    pub removed: usize,
    pub moved: usize,
    pub pooled_rows: usize,
    pub reused_rows: usize,
    pub measure: usize,
    pub transform: usize,
    pub clip: usize,
    pub paint: usize,
    pub input: usize,
    pub accessibility: usize,
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
enum Slot {
    Root,
    Child(usize),
    Named(Cow<'static, str>, usize),
    Row(RowKey, usize),
    Mount(RowKey),
}

type Address = (Option<SceneNodeId>, Slot);

struct PathEntry {
    live: bool,
    id: SceneNodeId,
    address: Address,
}

struct Entry {
    live: bool,
    id: SceneNodeId,
    scene: Node,
    ordinal: usize,
    pooled: bool,
}

/// Reconciles committed scene nodes without using a row's position as its identity.
#[derive(Default)]
pub struct SceneIndex {
    entries: BTreeMap<Address, Entry>,
    paths: BTreeMap<Vec<usize>, PathEntry>,
    scene: Option<Node>,
    generation: u64,
    views: BTreeMap<SceneNodeId, crate::ListRowLocator>,
}

impl SceneIndex {
    pub fn node_at(&self, path: &[usize]) -> Option<SceneNodeId> {
        self.paths.get(path).map(|entry| entry.id)
    }

    pub fn is_pooled(&self, id: SceneNodeId) -> bool {
        self.entries
            .values()
            .any(|entry| entry.id == id && entry.pooled)
    }

    pub fn synchronize(&mut self, scene: &Node, generation: u64) -> SceneChanges {
        if self.generation == generation
            && let Some(old) = &self.scene
        {
            if old.shares_storage_with(scene) {
                crate::update_profile::sync_scene(0, self.paths.len(), false);
                return SceneChanges::default();
            }
            // Commit only after checking all changed branches. A late mismatch
            // must leave the previous tree intact for keyed reconciliation.
            if self.entries.len() == self.paths.len()
                && let Some(changes) = self.patch(scene)
            {
                self.scene = Some(scene.clone());
                return changes;
            }
        }
        self.reconcile(scene, generation)
    }

    fn patch(&mut self, scene: &Node) -> Option<SceneChanges> {
        let mut patches = Vec::new();
        collect_changes(
            self.scene.as_ref()?,
            scene,
            None,
            &self.paths,
            &mut Vec::new(),
            &mut patches,
        )?;
        // A list locator can change independently of its mounted rows.
        // Preserve the keyed path and its bounded pool in this case.
        if patches.iter().any(|(slot, node, _)| {
            self.views.contains_key(&slot.id) || node.row_locator().is_some()
        }) {
            return None;
        }
        let mut changes = SceneChanges::default();
        crate::update_profile::sync_scene(
            patches.len(),
            self.paths.len().saturating_sub(patches.len()),
            false,
        );
        for (slot, node, parent) in patches {
            let entry = self.entries.get_mut(&slot.address)?;
            compare(&entry.scene, node, parent, &mut changes);
            entry.scene = node.clone();
        }
        Some(changes)
    }

    fn reconcile(&mut self, scene: &Node, generation: u64) -> SceneChanges {
        let mut changes = SceneChanges::default();
        if self.generation != generation {
            changes.removed = self.entries.len();
            self.entries.clear();
            self.paths.clear();
        }
        self.generation = generation;
        self.views.clear();
        let mut shared = 0;
        // Relink changing paths in place. Rows that just shifted in the
        // viewport keep their address, ID and previous paint inputs.

        self.visit(
            scene,
            None,
            Slot::Root,
            &mut Vec::new(),
            &mut shared,
            &mut changes,
        );
        self.paths
            .retain(|_, entry| std::mem::take(&mut entry.live));
        // A logical row can still be in the model after its renderer leaves
        // the viewport. Keep a bounded set of detached identities for it and
        // its children. A deleted model key is always retired.
        const MAX_POOLED_NODES: usize = 256;
        let mut kept = BTreeSet::new();
        self.entries.retain(|(parent, slot), entry| {
            if std::mem::take(&mut entry.live) {
                return true;
            }
            let keep = kept.len() < MAX_POOLED_NODES
                && parent.is_some_and(|parent| {
                    kept.contains(&parent)
                        || match slot {
                            Slot::Row(key, _) => self.views.get(&parent).is_some_and(|locator| {
                                locator
                                    .first_position(&[(key.in_view(0), entry.ordinal)])
                                    .is_some()
                            }),
                            _ => false,
                        }
                });
            if keep {
                if !entry.pooled && matches!(slot, Slot::Row(..)) {
                    changes.pooled_rows += 1;
                }
                entry.pooled = true;
                kept.insert(entry.id);
            } else {
                changes.removed += 1;
            }
            keep
        });
        crate::update_profile::sync_scene(self.paths.len().saturating_sub(shared), shared, true);
        self.scene = Some(scene.clone());
        changes
    }

    fn visit(
        &mut self,
        node: &Node,
        parent: Option<(SceneNodeId, ItemKind)>,
        slot: Slot,
        path: &mut Vec<usize>,
        shared: &mut usize,
        changes: &mut SceneChanges,
    ) {
        if node.kind == ItemKind::Empty {
            return;
        }
        let parent_kind = parent.map(|(_, kind)| kind);
        let parent = parent.map(|(id, _)| id);
        let ordinal = path.last().copied().unwrap_or_default();
        let address = (parent, slot);
        let id = if let Some(entry) = self.entries.get_mut(&address) {
            if same_slot(&entry.scene, node) {
                changes.moved += usize::from(ordinal != entry.ordinal);
                changes.reused_rows +=
                    usize::from(entry.pooled && matches!(address.1, Slot::Row(..)));
                if entry.scene.shares_storage_with(node) {
                    *shared += 1;
                } else {
                    compare(&entry.scene, node, parent_kind, changes);
                    entry.scene = node.clone();
                }
            } else {
                changes.removed += 1;
                changes.inserted += 1;
                entry.id = SceneNodeId::allocate();
                entry.scene = node.clone();
            }
            entry.live = true;
            entry.ordinal = ordinal;
            entry.pooled = false;
            entry.id
        } else {
            changes.inserted += 1;
            let id = SceneNodeId::allocate();
            self.entries.insert(
                address.clone(),
                Entry {
                    live: true,
                    id,
                    scene: node.clone(),
                    ordinal,
                    pooled: false,
                },
            );
            id
        };
        let next = PathEntry {
            live: true,
            id,
            address,
        };
        if let Some(existing) = self.paths.get_mut(path.as_slice()) {
            *existing = next;
        } else {
            self.paths.insert(path.clone(), next);
        }
        if let Some(locator) = &node.row_locator() {
            self.views.insert(id, locator.clone());
        }
        let mut occurrences = BTreeMap::new();
        let mut names = BTreeMap::new();
        let parent = Some((id, node.kind));
        for (index, child) in node.materialized_children() {
            let slot = if let Some(mount) = child.loader_mount() {
                Slot::Mount(mount.key)
            } else if let Some(row) = child.routing_row_key() {
                let occurrence = occurrences.entry(row).or_insert(0);
                let slot = Slot::Row(row, *occurrence);
                *occurrence += 1;
                slot
            } else if let Some(name) = child.element_id_owned() {
                let occurrence = names.entry(name.clone()).or_insert(0);
                let slot = Slot::Named(name, *occurrence);
                *occurrence += 1;
                slot
            } else {
                Slot::Child(index)
            };
            path.push(index);
            self.visit(child, parent, slot, path, shared, changes);
            path.pop();
        }
    }
}

// A storage match prunes the entire branch, even when a parent has
// changed. Logical indices matter for virtualized table columns.
fn collect_changes<'a>(
    old: &Node,
    node: &'a Node,
    parent: Option<ItemKind>,
    paths: &'a BTreeMap<Vec<usize>, PathEntry>,
    path: &mut Vec<usize>,
    patches: &mut Vec<(&'a PathEntry, &'a Node, Option<ItemKind>)>,
) -> Option<()> {
    if old.shares_storage_with(node) {
        return Some(());
    }
    if !same_slot(old, node) || old.children.len() != node.children.len() {
        return None;
    }
    if node.kind == ItemKind::Empty {
        return Some(());
    }
    let slot = paths.get(path)?;
    patches.push((slot, node, parent));
    if node.children.is_empty() {
        return Some(());
    }
    // Identical dense lengths do not imply identical logical paths. A
    // different projection needs keyed reconciliation before publishing.
    let columns = &node.table_columns().window;
    if &old.table_columns().window != columns {
        return None;
    }
    for (slot, (prior, child)) in old.children.iter().zip(&node.children).enumerate() {
        if !prior.shares_storage_with(child) {
            path.push(columns.logical_index(slot)?);
            collect_changes(prior, child, Some(node.kind), paths, path, patches)?;
            path.pop();
        }
    }
    Some(())
}

fn same_slot(old: &Node, new: &Node) -> bool {
    old.kind == new.kind
        && old.element_id() == new.element_id()
        && old.routing_row_key() == new.routing_row_key()
        && old.loader_mount() == new.loader_mount()
}

fn compare(old: &Node, new: &Node, parent_kind: Option<ItemKind>, changes: &mut SceneChanges) {
    let delta = old.changes_as_child(new, parent_kind);
    if let Some(id) = new.element_id() {
        for (changed, kind) in [
            (delta.measure, "measure"),
            (delta.transform, "transform"),
            (delta.clip, "clip"),
            (delta.paint, "paint"),
            (delta.input, "input"),
            (delta.accessibility, "accessibility"),
        ] {
            if changed {
                crate::update_profile::record("dirty", id, Some(kind));
            }
        }
    }
    changes.measure += usize::from(delta.measure);
    changes.transform += usize::from(delta.transform);
    changes.clip += usize::from(delta.clip);
    changes.paint += usize::from(delta.paint);
    changes.input += usize::from(delta.input);
    changes.accessibility += usize::from(delta.accessibility);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, VecModel};

    fn grouped(n: usize) -> Node {
        let mut root = Node::new("Window", None);
        for _ in 0..n {
            let mut group = Node::new("Rectangle", None);
            for _ in 0..n {
                let mut leaf = Node::new("Rectangle", Some("tile"));
                leaf.mark_paint_only_background();
                group.children.push(leaf);
            }
            root.children.push(group);
        }
        root
    }

    #[test]
    fn a_shifted_sparse_window_retires_old_paths_even_at_the_same_dense_length() {
        use crate::TableColumnWindow;
        let mut row = Node::new(ItemKind::TableRow, None);
        let cell = Node::new(ItemKind::TableCell, None).into_shared();
        let project = |row: &mut Node, window| {
            row.project_table_cells(TableColumnWindow::new(window), 4, |_| cell.clone());
        };
        project(&mut row, [true, false, true, false]);
        let mut index = SceneIndex::default();
        index.synchronize(&row, 1);
        let pinned = index.node_at(&[0]).unwrap();
        assert!(index.node_at(&[2]).is_some());
        project(&mut row, [true, false, false, true]);
        index.synchronize(&row, 1);
        assert_eq!(index.node_at(&[0]), Some(pinned));
        assert!(index.node_at(&[2]).is_none());
        assert!(index.node_at(&[3]).is_some());
        assert!(index.node_at(&[1]).is_none());
        row.child_at_mut(3)
            .unwrap()
            .set_property("background", Color(0x123456ff).into());
        assert_eq!(index.synchronize(&row, 1).paint, 1);
    }

    #[test]
    fn patch_only_replaces_changed_ancestors_and_preserves_sibling_ids() {
        let mut root = grouped(10);
        let mut index = SceneIndex::default();
        assert_eq!(index.synchronize(&root, 0).inserted, 111);
        let id = index.node_at(&[9, 9]);
        root.children[4].children[6]
            .properties
            .insert("background", Color(0x123456ff).into());
        let sample = crate::update_profile::measure(|| {
            let changes = index.synchronize(&root, 0);
            assert_eq!((changes.paint, changes.measure), (1, 0));
        })
        .unwrap();
        assert_eq!(
            (
                sample.scene_compared,
                sample.scene_reused,
                sample.scene_reconciled
            ),
            (3, 108, 0)
        );
        assert_eq!(index.node_at(&[9, 9]), id);
        assert!(sample.causes.iter().any(|e| e.kind == "dirty"
            && e.target == "tile"
            && e.source.as_deref() == Some("paint")));
        // A structural edit after a paint edit must not swallow the paint.
        root.children[0].children[1]
            .properties
            .insert("background", Color(0xffffffff).into());
        root.children[9].children.pop();
        let changes = index.synchronize(&root, 0);
        assert_eq!((changes.removed, changes.paint), (1, 1));
        assert_eq!(index.node_at(&[9, 9]), None);
    }

    #[test]
    #[ignore = "local CPU benchmark; compare the same updates on both paths"]
    fn sparse_scene_sync_benchmark() {
        let mut root = grouped(100);
        let mut retained = SceneIndex::default();
        let mut rebuilt = SceneIndex::default();
        retained.synchronize(&root, 0);
        rebuilt.synchronize(&root, 0);
        let mut timings = [Vec::new(), Vec::new()];
        for j in 0..110 {
            let leaf = &mut root.children[j % 100].children[(j * 7) % 100];
            leaf.properties
                .insert("background", Color(0x123400ff + (j as u32) * 256).into());
            let mut result = [SceneChanges::default(); 2];
            for k in [j % 2, 1 - j % 2] {
                let start = std::time::Instant::now();
                result[k] = if k == 0 {
                    rebuilt.reconcile(&root, 0)
                } else {
                    retained.synchronize(&root, 0)
                };
                if j >= 10 {
                    timings[k].push(start.elapsed().as_nanos());
                }
            }
            assert_eq!(result[0], result[1]);
            assert_eq!(result[1].paint, 1);
        }
        for (name, mut t) in ["reconcile", "patch"].into_iter().zip(timings) {
            t.sort_unstable();
            println!("{name} p50={}ns p95={}ns", t[49], t[94]);
        }
    }

    #[test]
    fn row_ids_follow_reordering_and_are_replaced_after_removal() {
        let model = VecModel::from(vec!["one", "two"]);
        let mut scene = Node::new("ListView", None);
        for index in 0..2 {
            let mut row = Node::new("ListRow", None);
            row.row_key = model.row_key(index);
            scene.children.push(row);
        }
        let mut index = SceneIndex::default();
        assert_eq!(index.synchronize(&scene, 0).inserted, 3);
        let first = index.node_at(&[0]);
        scene.children.swap(0, 1);
        assert_eq!(index.synchronize(&scene, 0).moved, 2);
        assert_eq!(index.node_at(&[1]), first);
        let temporarily_removed = scene.children.pop().unwrap();
        assert_eq!(index.synchronize(&scene, 0).removed, 1);
        scene.children.push(temporarily_removed);
        assert_eq!(index.synchronize(&scene, 0).inserted, 1);
        assert_ne!(index.node_at(&[1]), first);
    }

    #[test]
    fn marks_a_paint_only_property_without_measurement() {
        let mut node = Node::new("Rectangle", None);
        node.mark_paint_only_background();
        let mut index = SceneIndex::default();
        index.synchronize(&node, 0);
        node.properties
            .insert("background", Color(0xff0000ff).into());
        let changes = index.synchronize(&node, 0);
        assert_eq!(changes.paint, 1);
        assert_eq!(changes.measure, 0);
        assert_eq!(index.synchronize(&node, 0), SceneChanges::default());
    }

    #[test]
    fn names_and_parent_instance_qualify_a_retained_node() {
        let mut view = Node::new("Window", None);
        view.children.push(Node::new("Rectangle", Some("first")));
        view.children.push(Node::new("Rectangle", Some("second")));
        let mut index = SceneIndex::default();
        index.synchronize(&view, 0);
        let id = index.node_at(&[0]);
        view.children.swap(0, 1);
        assert_eq!(index.synchronize(&view, 0).moved, 2);
        assert_eq!(index.node_at(&[1]), id);
        index.synchronize(&view, 1);
        assert_ne!(index.node_at(&[1]), id);
    }

    #[test]
    fn a_virtual_row_stays_identifiable_while_outside_the_viewport() {
        use std::rc::Rc;

        let model = Rc::new(VecModel::from(vec!["one", "two"]));
        let mut view = Node::new("ListView", None);
        let mut row = Node::new("ListRow", None);
        row.row_key = model.row_key(0);
        row.children.push(Node::new("Text", None));
        view.set_row_locator(Some(crate::ListRowLocator::new(model.clone())));
        view.children.push(row.clone());
        let mut index = SceneIndex::default();
        index.synchronize(&view, 0);
        let id = index.node_at(&[0, 0]);
        view.children.clear();
        assert_eq!(index.synchronize(&view, 0).pooled_rows, 1);
        assert!(index.node_at(&[0, 0]).is_none());
        view.children.push(row);
        assert_eq!(index.synchronize(&view, 0).reused_rows, 1);
        assert_eq!(index.node_at(&[0, 0]), id);
        model.remove(0);
        view.children.clear();
        assert_eq!(index.synchronize(&view, 0).removed, 2);
    }
}
