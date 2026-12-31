//! Build a new snapshot or edit a retained one. Only the latter has
//! observers, compiled child plans and populated lazy caches.
use super::*;
type Key = PropertyKey<'static>;

/// Construct an unpublished snapshot. No Rc detachment or invalidation
/// is necessary until the node has been built.
#[must_use]
pub struct NodeBuilder(NodeData);

impl NodeBuilder {
    pub fn new(kind: impl Into<ItemKind>, id: Option<&'static str>) -> Self {
        Self(NodeData {
            children: Vec::new(),
            item: ItemData {
                kind: kind.into(),
                application_window: false,
                repeat_group: false,
                element: id.map(ElementId::Static),
                natural_order: false,
                update_plan: UpdatePlan::NONE,
                properties: NodeProperties::default(),
                row_key: None,
                row_scope: 0,
                plans: NodePlans::default(),
                common: NodeViewState::default(),
                metadata: NodeMetadata::default(),
            },
        })
    }

    pub fn property(mut self, key: impl Into<Key>, value: Value) -> Self {
        self.0.properties.insert(key, value);
        self
    }

    pub fn child(mut self, child: Node) -> Self {
        self.0.children.push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = Node>) -> Self {
        self.0.children.extend(children);
        self
    }

    pub fn build(self) -> Node {
        Node(Rc::new(NodeStorage {
            snapshot: SnapshotState::default(),
            data: self.0,
        }))
    }
}

impl Node {
    pub fn new(kind: impl Into<ItemKind>, id: Option<&'static str>) -> Self {
        Self::builder(kind, id).build()
    }

    pub fn builder(kind: impl Into<ItemKind>, id: Option<&'static str>) -> NodeBuilder {
        NodeBuilder::new(kind, id)
    }

    /// Apply a sequence of edits in order. A no-op keeps the original identity.
    /// Each write invalidates its dependencies before control returns to the caller.
    pub fn edit<R>(&mut self, apply: impl FnOnce(&mut NodeEdit<'_>) -> R) -> R {
        apply(&mut NodeEdit {
            node: self,
            placement_changed: false,
            stage: Stage::Direct,
            buffer: &mut EditBuffer::default(),
        })
    }

    fn structural_edit(&mut self) -> &mut NodeStorage {
        let storage = self.storage_mut();
        storage.snapshot.cache.invalidate_children();
        storage.snapshot.layout_dependencies = None;
        storage.data.invalidate_child_plans();
        storage
    }

    /// Edit existing children in dense order without changing the number of
    /// projected columns. Use child_at_mut for a logical scene index.
    #[doc(hidden)]
    pub fn children_mut(&mut self) -> &mut [Node] {
        let storage = self.structural_edit();
        storage.snapshot.needs_child_freeze = storage.snapshot.frozen;
        &mut storage.data.children
    }

    /// Append to a dense child list and return the new index. A projected row
    /// must be rebuilt with its column window and returns None without editing.
    pub fn push_child(&mut self, mut child: Node) -> Option<usize> {
        if self.table_columns().window.is_projected() {
            return None;
        }
        let storage = self.structural_edit();
        if storage.snapshot.frozen {
            child.freeze();
        }
        let index = storage.data.children.len();
        storage.data.children.push(child);
        Some(index)
    }

    /// Append a batch to a dense child list. Projected rows reject the whole batch.
    pub fn extend_children(
        &mut self,
        children: impl IntoIterator<Item = Node>,
    ) -> Option<std::ops::Range<usize>> {
        if self.table_columns().window.is_projected() {
            return None;
        }
        let start = self.children.len();
        let mut children = children.into_iter().peekable();
        if children.peek().is_some() {
            let storage = self.structural_edit();
            if storage.snapshot.frozen {
                storage
                    .data
                    .children
                    .extend(children.map(Node::into_shared));
            } else {
                storage.data.children.extend(children);
            }
        }
        Some(start..self.children.len())
    }

    /// Remove a dense child. A sparse row has no independently mutable columns.
    pub fn remove_child(&mut self, index: usize) -> Option<Node> {
        if self.table_columns().window.is_projected() || index >= self.children.len() {
            return None;
        }
        Some(self.structural_edit().data.children.remove(index))
    }

    pub(crate) fn replace_table_cells(&mut self, columns: TableColumnWindow, mut cells: Vec<Node>) {
        if self.table_columns().window != columns {
            self.table_row_mut().columns.window = columns;
        }
        let storage = self.structural_edit();
        if storage.snapshot.frozen {
            for cell in &mut cells {
                cell.freeze();
            }
        }
        storage.data.children = cells;
    }
}

/// A scoped editor. Child indices are logical scene indices, including
/// virtual columns. Each child callback commits only on a normal return.
pub struct NodeEdit<'a> {
    node: &'a mut Node,
    placement_changed: bool,
    stage: Stage,
    buffer: &'a mut EditBuffer,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    // The root or a private working copy already isolated by the callback.
    Direct,
    // An exclusive child. Its first operation can wait for the callback.
    Deferred,
    // This callback owns the operation currently in the shared buffer.
    Pending,
}

enum Write {
    Property(Key, Value),
    Remove(Key),
    Focus(FocusTarget),
    Keys(u8),
    Append(Node),
    Replace(Node),
}

// One slot per edit, regardless of nesting depth. Accumulate the address
// from the leaf up while callbacks return. Common paths use only the stack.
#[derive(Default)]
struct EditBuffer {
    write: Option<Write>,
    inline: [usize; 8],
    len: usize,
    overflow: Vec<usize>,
}

impl EditBuffer {
    fn push(&mut self, slot: usize) {
        if self.len < self.inline.len() {
            self.inline[self.len] = slot;
            self.len += 1;
        } else {
            self.overflow.push(slot);
        }
    }

    fn pop(&mut self) -> Option<usize> {
        if let Some(slot) = self.overflow.pop() {
            return Some(slot);
        }
        self.len = self.len.checked_sub(1)?;
        Some(self.inline[self.len])
    }

    fn commit(&mut self, node: &mut Node, placement: bool) {
        if let Some(slot) = self.pop() {
            // Addresses are resolved before staging. A subsequent edit
            // flushes this one before it can change those addresses.
            let storage = node.storage_mut();
            let child = &mut storage.data.children[slot];
            let before = child.0.snapshot.cache.summary();
            self.commit(child, placement);
            storage.child_edited(slot, before, placement);
        } else if let Some(write) = self.write.take() {
            match write {
                Write::Property(key, value) => {
                    node.storage_mut().write_property(key, value);
                }
                Write::Remove(key) => {
                    node.remove_property(key);
                }
                Write::Focus(target) => {
                    node.bindings_mut().focus_target = Some(target);
                }
                Write::Keys(mask) => node.set_key_handlers(mask),
                Write::Append(child) => {
                    node.push_child(child);
                }
                Write::Replace(next) => *node = next,
            }
        }
    }
}

impl NodeStorage {
    fn child_edited(&mut self, slot: usize, before: (Option<u32>, Option<bool>), placement: bool) {
        self.snapshot
            .cache
            .child_edited(before, &self.data.children[slot].0.snapshot.cache);
        if placement {
            self.snapshot.layout_dependencies = None;
            self.data.invalidate_child_plans();
        }
    }
}

impl Drop for NodeEdit<'_> {
    fn drop(&mut self) {
        // If an inner callback unwinds, its caller can catch the panic and
        // continue editing with the same buffer. Discard only that operation.
        if self.stage == Stage::Pending {
            self.buffer.len = 0;
            self.buffer.overflow.clear();
            self.buffer.write = None;
        }
    }
}

impl NodeEdit<'_> {
    fn defer(&mut self, write: Write) {
        self.buffer.write = Some(write);
        self.stage = Stage::Pending;
    }

    // More than one operation in this callback needs a private working
    // copy so reads and repeated writes see the preceding operation.
    fn flush(&mut self) {
        if self.stage == Stage::Pending {
            self.buffer.commit(self.node, self.placement_changed);
            self.stage = Stage::Direct;
        }
    }

    fn record(&mut self, key: Key) {
        use xrack_syntax::item_schema::PropertyEffect;
        self.placement_changed |= !matches!(
            key.id().map(|id| id.effect(self.node.kind)),
            Some(PropertyEffect::Paint | PropertyEffect::Accessibility)
        ) || matches!(
            key.id(),
            Some(PropertyId::Z | PropertyId::VISIBLE | PropertyId::OPEN)
        ) || (key.id() == Some(PropertyId::TEXTURE_SOURCE)
            && self.node.texture_source_affects_layout());
    }

    pub fn set_focus_handle(&mut self, handle: &FocusHandle) {
        self.flush();
        if self.stage == Stage::Deferred {
            let target = handle.target();
            if self.node.focus_target() != Some(&target) {
                self.defer(Write::Focus(target));
            }
        } else {
            self.node.set_focus_handle(handle);
        }
    }

    pub fn set_key_handlers(&mut self, mask: u8) {
        self.flush();
        if self.stage == Stage::Deferred {
            if self.node.key_handlers() != mask {
                self.defer(Write::Keys(mask));
            }
        } else {
            self.node.set_key_handlers(mask);
        }
    }

    pub fn set_property(&mut self, key: impl Into<Key>, value: Value) -> Option<Value> {
        self.flush();
        let key = key.into();
        if self.node.0.unchanged_value(key, &value) {
            return Some(value);
        }
        self.record(key);
        if self.stage == Stage::Deferred {
            self.defer(Write::Property(key, value));
            self.node.properties.get(key).cloned()
        } else {
            self.node.storage_mut().write_property(key, value)
        }
    }

    pub fn remove_property(&mut self, key: impl Into<Key>) -> Option<Value> {
        self.flush();
        let key = key.into();
        let removed = if self.stage == Stage::Deferred {
            let value = self.node.properties.get(key)?.clone();
            self.defer(Write::Remove(key));
            value
        } else {
            self.node.remove_property(key)?
        };
        self.record(key);
        Some(removed)
    }

    pub fn push_child(&mut self, child: Node) -> Option<usize> {
        self.flush();
        if self.node.table_columns().window.is_projected() {
            return None;
        }
        self.placement_changed = true;
        if self.stage == Stage::Deferred {
            self.defer(Write::Append(child));
            Some(self.node.children.len())
        } else {
            self.node.push_child(child)
        }
    }

    pub fn child<R>(
        &mut self,
        index: usize,
        apply: impl FnOnce(&mut NodeEdit<'_>) -> R,
    ) -> Option<R> {
        self.flush();
        let dense = self.node.child_slot(index)?;
        let original = self.node.children.get(dense)?;
        // If another snapshot owns this branch it must detach on a real
        // write anyway. Edit a cheap handle and publish it only on success.
        let shared =
            (self.stage == Stage::Direct && !self.node.owns_storage()) || !original.owns_storage();
        let mut next = original.clone();
        let (result, placement, pending) = {
            let mut child = NodeEdit {
                node: &mut next,
                placement_changed: false,
                stage: if shared {
                    Stage::Direct
                } else {
                    Stage::Deferred
                },
                buffer: self.buffer,
            };
            let result = apply(&mut child);
            let pending = child.stage == Stage::Pending;
            child.stage = Stage::Direct;
            (result, child.placement_changed, pending)
        };
        if !pending && next.shares_storage_with(original) {
            return Some(result);
        }
        self.placement_changed |= placement;
        if pending {
            drop(next);
            self.buffer.push(dense);
            if self.stage == Stage::Deferred {
                self.stage = Stage::Pending;
            } else {
                self.buffer.commit(self.node, placement);
            }
        } else if self.stage == Stage::Deferred {
            self.defer(Write::Replace(next));
            self.buffer.push(dense);
        } else {
            let before = original.0.snapshot.cache.summary();
            let storage = self.node.storage_mut();
            storage.data.children[dense] = next;
            storage.child_edited(dense, before, placement);
        }
        Some(result)
    }
}

impl NodeStorage {
    // Preserve copy-on-write identity only for self-contained values.
    // Models, resources and user handles must replace their backing storage.
    fn unchanged_value(&self, key: Key, value: &Value) -> bool {
        let Some(old) = self.data.properties.get(key) else {
            return false;
        };
        let bits = |xyz: [f64; 3]| xyz.map(f64::to_bits);
        match (old, value) {
            (Value::Point3D(a), Value::Point3D(b)) => {
                bits([a.x, a.y, a.z]) == bits([b.x, b.y, b.z])
            }
            (Value::Vector3D(a), Value::Vector3D(b)) => {
                bits([a.x, a.y, a.z]) == bits([b.x, b.y, b.z])
            }
            (Value::Quaternion3D(a), Value::Quaternion3D(b)) => {
                a.components().map(f64::to_bits) == b.components().map(f64::to_bits)
            }
            (
                _,
                Value::Int(_)
                | Value::Bool(_)
                | Value::Float(_)
                | Value::Length(_)
                | Value::Percent(_)
                | Value::Color(_)
                | Value::String(_),
            ) => old.same_property_value(value),
            _ => false,
        }
    }

    #[inline]
    fn write_property(&mut self, key: Key, value: Value) -> Option<Value> {
        let relative = matches!(value, Value::Percent(_));
        let previous = self.data.properties.insert(key, value);
        self.snapshot.cache.invalidate_property(
            self.data.kind,
            key,
            relative != matches!(previous, Some(Value::Percent(_))),
        );
        previous
    }
}

impl Node {
    /// Changes only the named property. The child's placement in its parent
    /// cannot invalidate the compiled layout or paint order of its own children.
    #[inline]
    pub fn set_property(&mut self, key: impl Into<Key>, value: Value) -> Option<Value> {
        let key = key.into();
        if (Rc::strong_count(&self.0) > 1 || Rc::weak_count(&self.0) != 0)
            && self.0.unchanged_value(key, &value)
        {
            return Some(value);
        }
        self.storage_mut().write_property(key, value)
    }

    /// Apply writes in source order with at most one copy-on-write detachment.
    pub fn set_properties<K: Into<Key>>(&mut self, values: impl IntoIterator<Item = (K, Value)>) {
        let mut values = values.into_iter();
        let shared = Rc::strong_count(&self.0) > 1 || Rc::weak_count(&self.0) != 0;
        // Scan only the unchanged prefix. After the first real edit keep
        // source order, including repeated writes to the same key.
        for (key, value) in values.by_ref() {
            let key = key.into();
            if shared && self.0.unchanged_value(key, &value) {
                continue;
            }
            let storage = self.storage_mut();
            storage.write_property(key, value);
            for (key, value) in values {
                storage.write_property(key.into(), value);
            }
            break;
        }
    }

    pub fn remove_property(&mut self, key: impl Into<Key>) -> Option<Value> {
        let key = key.into();
        if !self.properties.contains_key(key) {
            return None;
        }
        let storage = self.storage_mut();
        let removed = storage.data.properties.remove(key)?;
        storage.snapshot.cache.invalidate_property(
            storage.data.kind,
            key,
            matches!(removed, Value::Percent(_)),
        );
        Some(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_edits_keep_unrelated_snapshots_and_refresh_ancestor_features() {
        let mut grid = Node::builder(ItemKind::GridLayout, None)
            .property(PropertyId::Z, 2.0.into())
            .child(
                Node::builder(ItemKind::Row, None)
                    .child(Node::new(ItemKind::StyledText, None))
                    .build(),
            )
            .children([Node::new(ItemKind::Rectangle, None)])
            .build();
        grid.set_natural_paint_order();
        grid.set_static_grid(&[]);
        assert!(!grid.contains_scene_feature(SceneFeature::TextLinks));
        assert_eq!(grid.z(), 2.);
        let old = grid.clone();
        grid.edit(|edit| {
            assert!(edit.child(2, |_| unreachable!()).is_none());
            edit.child(0, |row| row.child(0, |text| text.remove_property("text")));
        });
        assert!(old.shares_storage_with(&grid));
        let document = StyledText::from_markdown("[link](https://example.org)").unwrap();
        grid.edit(|edit| {
            edit.child(0, |row| {
                row.child(0, |text| {
                    text.set_property("text", Value::StyledText(document));
                    text.set_property("visible", false.into());
                })
            });
        });
        assert_eq!(grid.0.snapshot.cache.stacking_order.get(), Some(&2.));
        assert!(grid.contains_scene_feature(SceneFeature::TextLinks));
        assert!(!old.contains_scene_feature(SceneFeature::TextLinks));
        assert!(grid.children[1].shares_storage_with(&old.children[1]));
        assert!(grid.static_grid().is_none() && !grid.has_natural_paint_order());
        assert!(old.static_grid().is_some() && old.has_natural_paint_order());
    }

    #[test]
    fn child_edits_use_logical_columns_and_skip_unmodified_paths() {
        let mut row = Node::builder(ItemKind::TableRow, None)
            .child(Node::new(ItemKind::Rectangle, None))
            .build();
        row.table_columns_mut().window = TableColumnWindow::new([false, true]);
        row.set_natural_paint_order();
        assert!(!row.contains_scene_feature(SceneFeature::WindowEffects));
        let old = row.clone();
        row.edit(|edit| {
            assert!(edit.child(0, |_| unreachable!()).is_none());
            edit.child(1, |cell| cell.set_key_handlers(0));
        });
        assert!(row.shares_storage_with(&old));
        row.edit(|edit| edit.child(1, |cell| cell.set_key_handlers(2)));
        assert_eq!(row.children[0].key_handlers(), 2);
        assert!(row.0.snapshot.cache.scene_features.get().is_some());
        assert!(row.has_natural_paint_order());
        row.edit(|edit| edit.child(1, |cell| cell.set_property("z", 3.0.into())));
        assert!(!row.has_natural_paint_order());
        assert_eq!(old.children[0].z(), 0.);
    }
}
