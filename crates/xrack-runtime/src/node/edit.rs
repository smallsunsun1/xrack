//! Build a new snapshot or edit a retained one. Only the latter has
//! observers, compiled child plans and populated lazy caches.
use super::properties::{Location, PropertyError};
use super::*;
type Key<'a> = PropertyKey<'a>;

/// Construct an unpublished snapshot. No Rc detachment or invalidation
/// is necessary until the node has been built.
#[must_use]
pub struct NodeBuilder(NodeData);

impl NodeBuilder {
    pub fn new(kind: impl Into<ItemKind>, id: Option<&'static str>) -> Self {
        let kind = kind.into();
        Self(NodeData {
            children: NodeChildren::default(),
            item: ItemData {
                kind,
                application_window: false,
                repeat_group: false,
                element: id.map(ElementId::Static),
                natural_order: false,
                update_plan: UpdatePlan::NONE,
                properties: NodeProperties::for_kind(kind),
                row_key: None,
                row_scope: 0,
                plans: NodePlans::default(),
                common: NodeViewState::default(),
                metadata: NodeMetadata::default(),
            },
        })
    }

    pub fn input<'a>(mut self, key: impl Into<Key<'a>>, value: impl Into<PropertyValue>) -> Self {
        self.install(key.into(), Some(value.into()), false);
        self
    }
    pub(crate) fn input_kind(&self) -> ItemKind {
        self.0.kind
    }

    /// Keep the materialized owner with a reusable group of literals.
    #[doc(hidden)]
    pub fn into_inputs(self) -> PreparedInputs {
        PreparedInputs {
            kind: self.0.kind,
            properties: self.0.item.properties,
        }
    }

    /// Share the initial fields of the same kind, or copy compatible inputs
    /// across kinds. This never copies identity, observations or children.
    pub fn inputs_from(mut self, source: &Node) -> Self {
        let mut inputs = source.properties.clone();
        if self.0.kind != source.kind {
            inputs.change_kind(source.kind, self.0.kind)
        }
        self.0.properties = inputs;
        self
    }

    pub(crate) fn repeat_group(mut self) -> Self {
        self.0.repeat_group = true;
        self
    }

    pub fn child(mut self, child: Node) -> Self {
        self.0.children.dense_mut().push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = Node>) -> Self {
        if self.0.children.is_empty() {
            self.0.children = NodeChildren::stage(children.into_iter().collect());
        } else {
            self.0.children.dense_mut().extend(children);
        }
        self
    }

    #[inline]
    pub fn build(mut self) -> Node {
        self.0.children.publish(false);
        Node(Rc::new(NodeStorage {
            snapshot: SnapshotState::default(),
            data: self.0,
        }))
    }
}

impl Node {
    pub fn new(kind: impl Into<ItemKind>, id: Option<&'static str>) -> Self {
        Self::from_kind(kind.into(), id)
    }

    // Share initialization and allocation across all Into<ItemKind> callers.
    fn from_kind(kind: ItemKind, id: Option<&'static str>) -> Self {
        NodeBuilder::new(kind, id).build()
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

    #[doc(hidden)]
    pub fn set_application_window(&mut self, enabled: bool) {
        if self.application_window != enabled {
            self.storage_mut().data.application_window = enabled;
        }
    }

    #[doc(hidden)]
    pub fn set_row_scope(&mut self, scope: u64) {
        if self.row_scope != scope {
            self.storage_mut().data.row_scope = scope;
        }
    }

    // A ComboBox may use the authored surface as a popup window. Any
    // compiled plans and item state belong to the old kind.
    pub(crate) fn set_kind(&mut self, kind: ItemKind) {
        if self.kind != kind {
            let storage = self.structural_edit();
            storage.snapshot.cache = NodeCache::default();
            storage.snapshot.render_plan = None;
            storage.snapshot.instance_fill = false;
            storage.data.update_plan = UpdatePlan::NONE;
            storage.data.plans = NodePlans::default();
            storage.data.metadata.item = ItemViewState::default();
            storage.data.repeat_group = false;
            let old = storage.data.kind;
            storage.data.properties.change_kind(old, kind);
            storage.data.kind = kind;
        }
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
    pub fn children_mut(&mut self) -> ChildSlots<'_> {
        let storage = self.structural_edit();
        storage.snapshot.needs_child_freeze = storage.snapshot.frozen;
        ChildSlots(&mut storage.data.children)
    }

    /// Follow physical template slots, not logical columns of a projected row.
    /// A missing slot must leave both storage and invalidation state untouched.
    #[doc(hidden)]
    pub fn stored_at_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        path.iter()
            .try_fold(&*self, |node, &i| node.children.get(i))?;
        path.iter()
            .try_fold(self, |node, &i| node.children_mut().get_mut(i))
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
        storage.data.children.push(
            child,
            storage.snapshot.frozen && !storage.snapshot.needs_child_freeze,
        );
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
                storage.data.children.extend(
                    children.map(Node::into_shared),
                    !storage.snapshot.needs_child_freeze,
                );
            } else {
                storage.data.children.extend(children, false);
            }
        }
        Some(start..self.children.len())
    }

    /// Replace a dense child list. A projected row can only replace its
    /// materialized cells together with its column window.
    pub fn set_children(&mut self, children: Vec<Node>) -> bool {
        if self.table_columns().window.is_projected() {
            return false;
        }
        if !self.children.is_empty() || !children.is_empty() {
            self.replace_dense_children(children);
        }
        true
    }

    pub fn insert_child(&mut self, index: usize, mut child: Node) -> bool {
        if index > self.children.len() || self.table_columns().window.is_projected() {
            return false;
        }
        let storage = self.structural_edit();
        if storage.snapshot.frozen {
            child.freeze();
        }
        if index == storage.data.children.len() {
            storage.data.children.push(
                child,
                storage.snapshot.frozen && !storage.snapshot.needs_child_freeze,
            );
        } else {
            storage.data.children.dense_mut().insert(index, child);
            storage
                .data
                .children
                .publish(storage.snapshot.frozen && !storage.snapshot.needs_child_freeze);
        }
        true
    }

    pub fn truncate_children(&mut self, len: usize) -> bool {
        if self.table_columns().window.is_projected() {
            return false;
        }
        if len < self.children.len() {
            self.structural_edit().data.children.truncate(len);
        }
        true
    }

    pub fn retain_children(&mut self, keep: impl FnMut(&Node) -> bool) -> bool {
        if self.table_columns().window.is_projected() {
            return false;
        }
        if !self.children.is_empty() {
            let storage = self.structural_edit();
            storage.data.children.dense_mut().retain(keep);
            storage
                .data
                .children
                .publish(storage.snapshot.frozen && !storage.snapshot.needs_child_freeze);
        }
        true
    }

    /// Move the children out of a dense list. Projected rows stay intact.
    pub fn take_children(&mut self) -> Option<Vec<Node>> {
        if self.table_columns().window.is_projected() {
            return None;
        }
        if self.children.is_empty() {
            return Some(Vec::new());
        }
        Some(std::mem::take(&mut self.structural_edit().data.children).into_vec())
    }

    pub fn pop_child(&mut self) -> Option<Node> {
        self.remove_child(self.children.len().checked_sub(1)?)
    }

    /// Remove a dense child. A sparse row has no independently mutable columns.
    pub fn remove_child(&mut self, index: usize) -> Option<Node> {
        if self.table_columns().window.is_projected() || index >= self.children.len() {
            return None;
        }
        let storage = self.structural_edit();
        if index + 1 == storage.data.children.len() {
            let last = storage.data.children.last()?.clone();
            storage.data.children.truncate(index);
            return Some(last);
        }
        let removed = storage.data.children.dense_mut().remove(index);
        storage
            .data
            .children
            .publish(storage.snapshot.frozen && !storage.snapshot.needs_child_freeze);
        Some(removed)
    }

    pub(crate) fn replace_table_cells(&mut self, columns: TableColumnWindow, cells: Vec<Node>) {
        if self.table_columns().window != columns {
            self.table_row_mut().columns.window = columns;
        }
        self.replace_dense_children(cells);
    }

    fn replace_dense_children(&mut self, mut cells: Vec<Node>) {
        let storage = self.structural_edit();
        if storage.snapshot.frozen {
            for cell in &mut cells {
                cell.freeze();
            }
        }
        storage.data.children = NodeChildren::stage(cells);
        storage.data.children.publish(storage.snapshot.frozen);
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
    Property(InputWrite),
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
                Write::Property(write) => {
                    let key = write.key.clone();
                    if node.storage_mut().write_property(write).is_err() {
                        PropertyError::invalid(node.kind, key.borrowed()).report();
                    }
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

    pub(crate) fn input_kind(&self) -> ItemKind {
        self.node.kind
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

/// Addresses within a compact input set are valid until the next write.
/// A pending operation is flushed before resolving another address.
pub(super) struct InputWrite {
    location: Location,
    key: OwnedPropertyKey,
    value: Option<PropertyValue>,
}

#[derive(Default)]
pub(super) struct InputChange {
    pub(super) changed: bool,
    previous: Option<PropertyValue>,
}

// Keep errors out of the hot result. Resolve names and allocate a diagnostic
// only when the field rejected a write.
pub(super) struct InvalidInput;

type Applied = Result<Option<PropertyValue>, InvalidInput>;

pub(super) trait InputSink {
    fn owner(&self) -> ItemKind;
    fn inputs(&mut self) -> &NodeProperties;
    fn commit(&mut self, write: InputWrite, keep_previous: bool) -> Applied;

    #[inline]
    fn change_input(
        &mut self,
        key: Key,
        value: Option<PropertyValue>,
        keep_previous: bool,
    ) -> Result<InputChange, InvalidInput> {
        let fields = self.inputs();
        let location = fields.locate(key);
        if let Some(next) = &value {
            if !fields.accepts(location, next) {
                return Err(InvalidInput);
            }
            if fields
                .at(location)
                .is_some_and(|old| old.can_retain(next.as_ref()))
            {
                return Ok(InputChange {
                    changed: false,
                    previous: value,
                });
            }
        } else if fields.at(location).is_none() {
            return Ok(InputChange::default());
        }
        let key = fields.write_name(location, key);
        let previous = self.commit(
            InputWrite {
                location,
                key,
                value,
            },
            keep_previous,
        )?;
        Ok(InputChange {
            changed: true,
            previous,
        })
    }

    fn checked_input(
        &mut self,
        key: Key,
        value: Option<PropertyValue>,
    ) -> Result<bool, PropertyError> {
        self.change_input(key, value, false)
            .map(|change| change.changed)
            .map_err(|_| PropertyError::invalid(self.owner(), key))
    }

    // Only for already prepared scene data. Dynamic writes go through the
    // checked API, where the caller receives the original error.
    #[inline]
    fn install(
        &mut self,
        key: Key,
        value: Option<PropertyValue>,
        keep_previous: bool,
    ) -> InputChange {
        match self.change_input(key, value, keep_previous) {
            Ok(change) => change,
            Err(_) => {
                PropertyError::invalid(self.owner(), key).report();
                InputChange::default()
            }
        }
    }
}

impl NodeStorage {
    fn write_property(&mut self, write: InputWrite) -> Applied {
        let InputWrite {
            location,
            key,
            value,
        } = write;
        let relative = matches!(value, Some(PropertyValue::Percent(_)));
        let previous = self
            .data
            .properties
            .exchange_at(location, &key, value)
            .map_err(|_| InvalidInput)?;
        self.snapshot.cache.invalidate_property(
            self.data.kind,
            key.borrowed(),
            relative != matches!(previous, Some(PropertyValue::Percent(_))),
        );
        Ok(previous)
    }
}

impl InputSink for NodeBuilder {
    fn owner(&self) -> ItemKind {
        self.input_kind()
    }
    fn inputs(&mut self) -> &NodeProperties {
        &self.0.properties
    }
    fn commit(&mut self, write: InputWrite, _: bool) -> Applied {
        self.0
            .properties
            .exchange_at(write.location, &write.key, write.value)
            .map_err(|_| InvalidInput)
    }
}

impl InputSink for Node {
    fn owner(&self) -> ItemKind {
        self.kind
    }
    fn inputs(&mut self) -> &NodeProperties {
        &self.properties
    }
    fn commit(&mut self, write: InputWrite, _: bool) -> Applied {
        self.storage_mut().write_property(write)
    }
}

impl InputSink for NodeEdit<'_> {
    fn owner(&self) -> ItemKind {
        self.input_kind()
    }
    fn inputs(&mut self) -> &NodeProperties {
        self.flush();
        &self.node.properties
    }
    fn commit(&mut self, write: InputWrite, keep_previous: bool) -> Applied {
        self.record(write.key.borrowed());
        if self.stage != Stage::Deferred {
            return self.node.storage_mut().write_property(write);
        }
        let previous = if keep_previous {
            self.node
                .properties
                .owned_at(write.location, write.key.borrowed())
        } else {
            None
        };
        self.defer(Write::Property(write));
        Ok(previous)
    }
}

macro_rules! input_methods {
    ($target:ty) => {
        impl $target {
            /// Write a prepared input and report whether the snapshot changed.
            /// Use try_set_property for external dynamic values.
            #[inline]
            pub fn write_input<'a>(
                &mut self,
                key: impl Into<Key<'a>>,
                value: impl Into<PropertyValue>,
            ) -> bool {
                self.install(key.into(), Some(value.into()), false).changed
            }
            /// Explicitly request ownership of the previous value.
            pub fn replace_input<'a>(
                &mut self,
                key: impl Into<Key<'a>>,
                value: impl Into<PropertyValue>,
            ) -> Option<PropertyValue> {
                self.install(key.into(), Some(value.into()), true).previous
            }
            pub fn remove_input<'a>(&mut self, key: impl Into<Key<'a>>) -> Option<PropertyValue> {
                self.install(key.into(), None, true).previous
            }
            /// Resolve missing defaults lazily, including inside a deferred edit.
            pub fn write_default_input<'a, T: Into<PropertyValue>>(
                &mut self,
                key: impl Into<Key<'a>>,
                make: impl FnOnce() -> T,
            ) {
                let key = key.into();
                if !self.inputs().contains_key(key) {
                    self.write_input(key, make());
                }
            }
            /// Apply writes in source order, including repeated keys.
            pub fn write_inputs<'a, K: Into<Key<'a>>>(
                &mut self,
                inputs: impl IntoIterator<Item = (K, PropertyValue)>,
            ) {
                for (key, value) in inputs {
                    self.write_input(key, value);
                }
            }
        }
    };
}
input_methods!(Node);
input_methods!(NodeEdit<'_>);

impl Node {
    pub(crate) fn restore_input<T: Into<PropertyValue>>(
        &mut self,
        key: PropertyId,
        value: Option<T>,
    ) {
        self.install(key.into(), value.map(Into::into), false);
    }

    pub fn retain_properties(&mut self, mut keep: impl FnMut(&str, PropertyRef<'_>) -> bool) {
        let removed: Vec<_> = self
            .properties
            .entries()
            .filter_map(|(k, v)| (!keep(k.name(), v)).then(|| k.owned()))
            .collect();
        for key in removed {
            self.remove_input(key.borrowed());
        }
    }

    /// Prepared literals for the same item kind can share entire field blocks.
    #[doc(hidden)]
    pub fn apply_literals(&mut self, literals: &PreparedInputs) -> Result<(), ItemMismatch> {
        if literals.kind != self.kind {
            return Err(ItemMismatch {
                expected: literals.kind,
                actual: self.kind,
            });
        }
        if literals.is_empty() {
            return Ok(());
        }
        if self.properties.is_empty() {
            let storage = self.storage_mut();
            storage.snapshot.cache = NodeCache::default();
            storage.data.properties = literals.properties.clone();
        } else {
            for (key, value) in literals.entries() {
                self.write_input(key, value.to_input());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_edits_keep_unrelated_snapshots_and_refresh_ancestor_features() {
        let mut grid = Node::builder(ItemKind::GridLayout, None)
            .input(PropertyId::Z, 2.0)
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
            edit.child(0, |row| row.child(0, |text| text.remove_input("text")));
        });
        assert!(old.shares_storage_with(&grid));
        let document = StyledText::from_markdown("[link](https://example.org)").unwrap();
        grid.edit(|edit| {
            edit.child(0, |row| {
                row.child(0, |text| {
                    text.write_input("text", document);
                    text.write_input("visible", false);
                })
            });
        });
        assert_eq!(grid.z(), 2.);
        assert!(grid.contains_scene_feature(SceneFeature::TextLinks));
        assert!(!old.contains_scene_feature(SceneFeature::TextLinks));
        assert!(grid.children[1].shares_storage_with(&old.children[1]));
        assert!(grid.static_grid().is_none() && !grid.has_natural_paint_order());
        assert!(old.static_grid().is_some() && old.has_natural_paint_order());
    }

    #[test]
    fn child_edits_use_logical_columns_and_skip_unmodified_paths() {
        let mut row = Node::new(ItemKind::TableRow, None);
        row.project_table_cells(TableColumnWindow::new([false, true]), 2, |_| {
            Node::new(ItemKind::Rectangle, None)
        });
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
        row.edit(|edit| edit.child(1, |cell| cell.write_input("z", 3.0)));
        assert!(!row.has_natural_paint_order());
        assert_eq!(old.children[0].z(), 0.);
    }
}
