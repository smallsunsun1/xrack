use crate::scene3d::{
    SceneModel, SceneMountPlacement,
    hierarchy::{
        delegate_events::{
            DelegateLifecycle, SceneDelegateCommit, SceneDelegateEvent, SceneDelegateRow,
        },
        delegates::DelegateScenes,
    },
};
use crate::{
    ListModel, Node, Property, RowKey, RowLifetime, TableCellEditTarget, TableEditHistory,
    TableRowPatch, TableRows, VecModel,
    list::try_render_rows_from_source,
    table_rows::{prepare_matching_table_edit, try_prepare_table_write},
};
use std::sync::Arc;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ops::Range,
    rc::Rc,
};

// A visual binding may depend on just one scalar in a row. Keep whole-row
// dependencies for calls, edits, detached handles and unprojected expressions.
struct FieldRead<Item> {
    name: Box<str>,
    changed: fn(&Item, &Item, &str) -> bool,
    signal: crate::ChangeSignal,
}

struct Input<Item> {
    fields: RefCell<Vec<FieldRead<Item>>>,
    key: Cell<RowKey>,
    item: Property<Item>,
    index: Property<i64>,
    detached: Cell<bool>,
    sampled: bool,
}

const SCENE_DELEGATE_LIMIT: usize = 4096;

/// Model inputs shared by a delegate's generated bindings.
pub struct RowContext<Item>(Rc<Input<Item>>);

impl<Item> Clone for RowContext<Item> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<Item: Clone> RowContext<Item> {
    pub(crate) fn new(key: RowKey, index: usize) -> Self {
        Self::create(key, index, None)
    }

    fn create(key: RowKey, index: usize, sample: Option<Item>) -> Self {
        let context = Self(Rc::new(Input {
            fields: Default::default(),
            key: Cell::new(key),
            item: Property::default(),
            index: Property::default(),
            detached: Cell::default(),
            sampled: sample.is_some(),
        }));
        context.0.index.set(index as i64);
        if let Some(value) = sample {
            context.0.item.set(value);
        }
        context
    }

    /// The caller samples the model's row and structure in the enclosing
    /// binding. Reads of these temporary copies must not subscribe that
    /// binding to their destruction at the end of the projection.
    #[doc(hidden)]
    pub fn with_sample(key: RowKey, index: usize, item: Item) -> Self {
        Self::create(key, index, Some(item))
    }

    fn read<T: Clone>(&self, input: &Property<T>) -> T {
        if self.0.sampled {
            input
                .cached_value()
                .unwrap_or_else(|| unreachable!("sampled row inputs are initialized"))
        } else {
            input.get(|| unreachable!("mounted row inputs are initialized"))
        }
    }

    pub(crate) fn set_key(&self, key: RowKey) {
        self.0.key.set(key);
    }

    pub fn item(&self) -> Item {
        self.read(&self.0.item)
    }

    /// Read a generated field under its own signal. The selector and
    /// comparator must describe the same field and may not evaluate DSL code.
    #[doc(hidden)]
    pub fn project_field<F>(
        &self,
        name: &str,
        read: impl FnOnce(&Item) -> F,
        changed: fn(&Item, &Item, &str) -> bool,
    ) -> F {
        if self.0.sampled || self.0.detached.get() {
            return read(&self.item());
        }
        if crate::ChangeSignal::is_tracking() {
            let mut fields = self.0.fields.borrow_mut();
            let slot = match fields.iter().position(|field| &*field.name == name) {
                Some(slot) => slot,
                None => {
                    fields.push(FieldRead {
                        name: name.into(),
                        changed,
                        signal: Default::default(),
                    });
                    fields.len() - 1
                }
            };
            fields[slot].signal.track();
        }
        self.0.item.read_row_value(read)
    }

    #[doc(hidden)]
    pub fn key(&self) -> RowKey {
        self.0.key.get()
    }

    fn with_detached<R>(&self, read: impl FnOnce() -> R) -> R {
        struct Restore<'a>(&'a Cell<bool>, bool);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let _restore = Restore(&self.0.detached, self.0.detached.replace(true));
        read()
    }

    #[doc(hidden)]
    pub fn detached_item(&self) -> Option<Item> {
        self.0.detached.get().then(|| self.item())
    }

    pub fn index(&self) -> i64 {
        self.read(&self.0.index)
    }

    /// Prepare a write through a row input and recheck its source after user code runs.
    #[doc(hidden)]
    pub fn try_table_edit_target<M: ListModel + Clone, A, E>(
        &self,
        rows: impl Fn() -> Result<Option<TableRows<M>>, E>,
        prepare: impl FnOnce() -> Result<Option<A>, E>,
    ) -> Result<Option<(TableCellEditTarget<M>, A)>, E> {
        self.try_table_edit_target_for_field(rows, |_| Ok(Some(())), prepare)
    }

    /// Validate an edit from a displayed row without tracking unrelated fields.
    #[doc(hidden)]
    pub fn try_table_edit_target_matching<M: ListModel + Clone, A, E>(
        &self,
        rows: impl Fn() -> Result<Option<TableRows<M>>, E>,
        matches: impl Fn(&TableCellEditTarget<M>) -> bool,
        available: impl FnOnce() -> Result<bool, E>,
        prepare: impl FnOnce() -> Result<Option<A>, E>,
    ) -> Result<Option<(TableCellEditTarget<M>, A)>, E> {
        if !crate::property::input_path_is_current() {
            return Ok(None);
        }
        let edit = try_prepare_table_write(
            || Ok(self.table_edit_target(rows()?)),
            |target, current| {
                prepare_matching_table_edit(target, current, &matches, available, prepare)
            },
            TableCellEditTarget::edit_key,
        )?;
        Ok(edit.filter(|(target, _)| crate::property::input_path_is_current() && matches(target)))
    }

    /// Check that the field being written still has the same value after preparation.
    #[doc(hidden)]
    pub fn try_table_edit_target_for_field<M: ListModel + Clone, A, E, F: Clone + PartialEq>(
        &self,
        rows: impl Fn() -> Result<Option<TableRows<M>>, E>,
        field: impl Fn(&TableCellEditTarget<M>) -> Result<Option<F>, E>,
        prepare: impl FnOnce() -> Result<Option<A>, E>,
    ) -> Result<Option<(TableCellEditTarget<M>, A)>, E> {
        if !crate::property::input_path_is_current() {
            return Ok(None);
        }
        let result = try_prepare_table_write(
            || {
                let Some(target) = self.table_edit_target(rows()?) else {
                    return Ok(None);
                };
                Ok(field(&target)?.map(|value| (target, value)))
            },
            |_, _| prepare(),
            |(target, value)| (target.edit_key(), value.clone()),
        )?;
        Ok(result
            .filter(|_| crate::property::input_path_is_current())
            .map(|((target, _), prepared)| (target, prepared)))
    }

    fn table_edit_target<M: ListModel>(
        &self,
        rows: Option<TableRows<M>>,
    ) -> Option<TableCellEditTarget<M>> {
        let rows = rows?;
        let key = self.key();
        let index = rows
            .source()
            .index_of_source_key(key, self.index() as usize)?;
        Some(TableCellEditTarget { rows, index, key })
    }
}

impl<Item: Clone + PartialEq> RowContext<Item> {
    fn current_index<T>(&self, model: &VecModel<T>) -> Option<usize> {
        if self.0.detached.get() {
            return None;
        }
        let hint = self.index() as usize;
        if model.row_key(hint) == Some(self.key()) {
            Some(hint)
        } else {
            model.row_index(self.key())
        }
    }

    /// Read a row by identity even if it has moved since the last layout.
    #[doc(hidden)]
    pub fn read_from<T, R>(&self, model: &VecModel<T>, project: impl FnOnce(&T) -> R) -> Option<R> {
        model.project_row(self.current_index(model)?, project)
    }

    #[doc(hidden)]
    pub fn update_in(&self, model: &VecModel<Item>, update: impl FnOnce(&Item) -> Item) {
        self.update_projected_in(model, |row| Some(update(row)), Clone::clone);
    }

    #[doc(hidden)]
    pub fn read_scene_row<R>(
        &self,
        model: impl FnOnce() -> VecModel<Item>,
        project: impl FnOnce(&Item) -> R,
    ) -> Option<R> {
        if let Some(item) = self.detached_item() {
            Some(project(&item))
        } else {
            self.read_live_scene_row(&model(), project)
        }
    }

    #[doc(hidden)]
    pub fn read_live_scene_row<T, R>(
        &self,
        model: &VecModel<T>,
        project: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        let hint = self.0.index.cached_value().unwrap_or_default() as usize;
        model.project_row_by_key(self.key(), hint, project)
    }

    /// Update a typed row and synchronize the delegate's projected input.
    #[doc(hidden)]
    pub fn update_projected_in<T: PartialEq>(
        &self,
        model: &VecModel<T>,
        update: impl FnOnce(&T) -> Option<T>,
        project: impl FnOnce(&T) -> Item,
    ) -> bool {
        self.write_projected_in(
            model,
            |index, key| model.update_row_if_key(index, key, update),
            project,
        )
    }

    #[doc(hidden)]
    pub fn update_in_with_history(
        &self,
        model: &VecModel<Item>,
        history: &TableEditHistory<Item>,
        enabled: bool,
        update: impl FnOnce(&Item) -> Item,
        capture: impl Fn(&Item, &Item, &mut TableRowPatch<Item>),
    ) {
        self.update_projected_in_with_history(
            model,
            history,
            enabled,
            |row| Some(update(row)),
            capture,
            Clone::clone,
        );
    }

    #[doc(hidden)]
    pub fn update_projected_in_with_history<T: Clone + PartialEq>(
        &self,
        model: &VecModel<T>,
        history: &TableEditHistory<T>,
        enabled: bool,
        update: impl FnOnce(&T) -> Option<T>,
        capture: impl Fn(&T, &T, &mut TableRowPatch<T>),
        project: impl FnOnce(&T) -> Item,
    ) -> bool {
        self.write_projected_in(
            model,
            |index, key| {
                history.commit_cell_if_enabled(model, index, key, enabled, update, capture)
            },
            project,
        )
    }

    fn write_projected_in<T>(
        &self,
        model: &VecModel<T>,
        write: impl FnOnce(usize, RowKey) -> bool,
        project: impl FnOnce(&T) -> Item,
    ) -> bool {
        let Some(index) = self.current_index(model) else {
            return false;
        };
        if !write(index, self.key()) {
            return false;
        }
        if let Some(item) = model.project_row(index, project) {
            self.set_item(item);
        }
        true
    }
}

impl<Item: Clone + PartialEq> RowContext<Item> {
    pub(crate) fn set_item(&self, item: Item) {
        self.0.item.set_if_changed_by(item, |old, new| {
            if old == new {
                return true;
            }
            for field in self.0.fields.borrow().iter() {
                if (field.changed)(old, new, &field.name) {
                    field.signal.notify();
                }
            }
            false
        });
    }

    fn sync_item(&self, synchronize: &Property<()>, item: impl FnOnce() -> Item) {
        synchronize.get(|| {
            // A record can move without notifying its old slot's value readers.
            self.index();
            self.set_item(item());
        });
    }
}

struct Delegate<Item, State, Ui> {
    input: RowContext<Item>,
    synchronize: Property<()>,
    lifetime: RowLifetime,
    state: State,
    ui: Ui,
}

impl<Item: Clone + PartialEq, State, Ui> Delegate<Item, State, Ui> {
    fn sync(&self, index: usize, item: impl FnOnce() -> Item) {
        self.input.0.index.set_if_changed(index as i64);
        self.input.sync_item(&self.synchronize, item);
    }
}

type SceneLifecycle<Item, State, Ui> = DelegateLifecycle<Rc<Delegate<Item, State, Ui>>>;

type DelegateRows<Item, State, Ui> = BTreeMap<RowKey, Rc<Delegate<Item, State, Ui>>>;

#[derive(Clone, Copy)]
enum SceneRetention {
    None,
    Equal,
    Reactive { reads_index: bool },
}

fn retain_visible_rows<T>(cache: &mut BTreeMap<RowKey, T>, sorted_visible: &[RowKey]) {
    let mut visible = sorted_visible.iter().copied();
    let mut current = visible.next();
    // BTreeMap::retain visits keys in ascending order. Match the projection
    // in one pass, including when the model displays rows in a different order.
    cache.retain(|key, _| {
        while current.is_some_and(|visible| visible < *key) {
            current = visible.next();
        }
        current == Some(*key)
    });
}

#[derive(Default)]
struct RetainedScene {
    node: Property<Node>,
    invokes_callback: Cell<bool>,
}

impl RetainedScene {
    fn render<E>(&self, draw: impl FnOnce() -> Result<Node, E>) -> Result<Node, E> {
        if self.invokes_callback.get() {
            return draw().map(Node::into_shared);
        }
        self.node.try_get(|| {
            let reads = crate::callback::callback_reads();
            let result = draw();
            // An installed callback can observe or modify state outside the
            // property graph. Keep rendering this row when its parent updates.
            self.invokes_callback
                .set(crate::callback::callback_reads() != reads);
            result.map(Node::into_shared)
        })
    }
}

pub struct ComponentRepeater<Model: ListModel, State, Ui> {
    model: Property<Rc<Model>>,
    stamp: Cell<Option<(u64, u64)>>,
    rows: RefCell<DelegateRows<Model::Item, State, Ui>>,
    scenes: RefCell<BTreeMap<RowKey, Rc<RetainedScene>>>,
    previous: RefCell<BTreeMap<RowKey, Node>>,
    scene_exports: RefCell<Option<Box<DelegateScenes>>>,
    scene_lifecycle: RefCell<Option<Box<SceneLifecycle<Model::Item, State, Ui>>>>,
}

impl<Model: ListModel, State, Ui> Default for ComponentRepeater<Model, State, Ui> {
    fn default() -> Self {
        Self {
            model: Property::default(),
            stamp: Cell::default(),
            rows: RefCell::default(),
            scenes: RefCell::default(),
            previous: RefCell::default(),
            scene_exports: RefCell::default(),
            scene_lifecycle: RefCell::default(),
        }
    }
}

impl<Model: ListModel, State: Default, Ui> ComponentRepeater<Model, State, Ui> {
    pub fn resolve_model(&self, model: impl FnOnce() -> Model) -> Rc<Model> {
        self.model.get(|| Rc::new(model()))
    }

    #[doc(hidden)]
    pub fn try_resolve_model<E>(
        &self,
        model: impl FnOnce() -> Result<Model, E>,
    ) -> Result<Rc<Model>, E> {
        self.model.try_get(|| model().map(Rc::new))
    }

    pub fn with_model<R>(
        &self,
        model: impl FnOnce() -> Model,
        read: impl FnOnce(&Model) -> R,
    ) -> R {
        read(&self.resolve_model(model))
    }

    pub fn row_count(&self, model: impl FnOnce() -> Model) -> usize {
        self.with_model(model, ListModel::row_count)
    }

    pub fn render_range(
        &self,
        model: impl FnOnce() -> Model,
        range: Range<usize>,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        render: impl Fn(&Ui, usize, &dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> Node,
    ) -> Vec<Node> {
        self.render_rows(
            model,
            |count| range.start..range.end.min(count),
            SceneRetention::Equal,
            create,
            render,
        )
    }

    #[doc(hidden)]
    pub fn render_cached_range(
        &self,
        model: impl FnOnce() -> Model,
        range: Range<usize>,
        reads_index: bool,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        render: impl Fn(&Ui, usize, &dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> Node,
    ) -> Vec<Node> {
        self.render_rows(
            model,
            |count| range.start..range.end.min(count),
            SceneRetention::Reactive { reads_index },
            create,
            render,
        )
    }

    pub fn render_indices(
        &self,
        model: impl FnOnce() -> Model,
        indices: impl IntoIterator<Item = usize>,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        render: impl Fn(&Ui, usize, &dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> Node,
    ) -> Vec<Node> {
        self.render_rows(
            model,
            |count| indices.into_iter().filter(move |&index| index < count),
            SceneRetention::None,
            create,
            render,
        )
    }

    /// Reuse the rendered scenes for rows that remain in the requested set.
    /// Delegate state itself still follows the model's row lifetime.
    #[doc(hidden)]
    pub fn render_cached_rows(
        &self,
        model: impl FnOnce() -> Model,
        indices: impl IntoIterator<Item = usize>,
        reads_index: bool,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        render: impl Fn(&Ui, usize, &dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> Node,
    ) -> Vec<Node> {
        self.render_rows(
            model,
            |count| indices.into_iter().filter(move |&index| index < count),
            SceneRetention::Reactive { reads_index },
            create,
            render,
        )
    }

    fn render_rows<I: Iterator<Item = usize>>(
        &self,
        model: impl FnOnce() -> Model,
        indices: impl FnOnce(usize) -> I,
        retention: SceneRetention,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        render: impl Fn(&Ui, usize, &dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> Node,
    ) -> Vec<Node> {
        try_render_rows_from_source(
            || Ok(self.resolve_model(model)),
            |resolved| {
                self.try_render_rows(
                    &resolved,
                    indices,
                    retention,
                    |input| Ok(create(input)),
                    |ui, index, item, row_index, state| {
                        Ok::<_, std::convert::Infallible>(render(ui, index, item, row_index, state))
                    },
                )
            },
        )
        .unwrap_or_else(|error| match error {})
    }

    /// Render a row projection, caching only successful scenes when requested.
    #[doc(hidden)]
    pub fn try_render_indices<E>(
        &self,
        model: impl FnOnce() -> Model,
        indices: impl IntoIterator<Item = usize>,
        cache_reads_index: Option<bool>,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        render: impl Fn(
            &Ui,
            usize,
            &dyn Fn() -> Model::Item,
            &dyn Fn() -> i64,
            &State,
        ) -> Result<Node, E>,
    ) -> Result<Vec<Node>, E> {
        try_render_rows_from_source(
            || Ok(self.resolve_model(model)),
            |resolved| {
                self.try_render_resolved_indices(
                    &resolved,
                    indices,
                    cache_reads_index,
                    |input| Ok(create(input)),
                    render,
                )
            },
        )
    }

    /// Materialize rows against the same model used to resolve their indices.
    #[doc(hidden)]
    pub fn render_resolved_indices(
        &self,
        model: &Model,
        indices: impl IntoIterator<Item = usize>,
        cache_reads_index: Option<bool>,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        render: impl Fn(&Ui, usize, &dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> Node,
    ) -> Vec<Node> {
        self.try_render_resolved_indices(
            model,
            indices,
            cache_reads_index,
            |input| Ok(create(input)),
            |ui, index, item, row_index, state| {
                Ok::<_, std::convert::Infallible>(render(ui, index, item, row_index, state))
            },
        )
        .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn try_render_resolved_indices<E>(
        &self,
        model: &Model,
        indices: impl IntoIterator<Item = usize>,
        cache_reads_index: Option<bool>,
        create: impl Fn(RowContext<Model::Item>) -> Result<Ui, E>,
        render: impl Fn(
            &Ui,
            usize,
            &dyn Fn() -> Model::Item,
            &dyn Fn() -> i64,
            &State,
        ) -> Result<Node, E>,
    ) -> Result<Vec<Node>, E> {
        self.try_render_rows(
            model,
            |count| indices.into_iter().filter(move |&index| index < count),
            cache_reads_index.map_or(SceneRetention::None, |reads_index| {
                SceneRetention::Reactive { reads_index }
            }),
            create,
            render,
        )
    }

    /// Preserve identical scenes for ordinary repeats after evaluating the row.
    #[doc(hidden)]
    pub fn try_render_retained_range<E>(
        &self,
        model: &Model,
        range: Range<usize>,
        create: impl Fn(RowContext<Model::Item>) -> Result<Ui, E>,
        render: impl Fn(
            &Ui,
            usize,
            &dyn Fn() -> Model::Item,
            &dyn Fn() -> i64,
            &State,
        ) -> Result<Node, E>,
    ) -> Result<Vec<Node>, E> {
        self.try_render_rows(
            model,
            |count| range.start..range.end.min(count),
            SceneRetention::Equal,
            create,
            render,
        )
    }

    fn try_render_rows<I: Iterator<Item = usize>, E>(
        &self,
        model: &Model,
        indices: impl FnOnce(usize) -> I,
        retention: SceneRetention,
        create: impl Fn(RowContext<Model::Item>) -> Result<Ui, E>,
        render: impl Fn(
            &Ui,
            usize,
            &dyn Fn() -> Model::Item,
            &dyn Fn() -> i64,
            &State,
        ) -> Result<Node, E>,
    ) -> Result<Vec<Node>, E> {
        let mut visible = Vec::new();
        let nodes = self.try_visit_rows(model, indices, create, |index, key, row| {
            let draw = || {
                let mut node = render(
                    &row.ui,
                    index,
                    &|| row.input.item(),
                    &|| row.input.index(),
                    &row.state,
                )?;
                node.set_row_key(Some(key));
                Ok(node)
            };
            match retention {
                SceneRetention::Reactive { reads_index } => {
                    visible.push(key);
                    let scene = self.scenes.borrow_mut().entry(key).or_default().clone();
                    scene.render(|| {
                        if reads_index {
                            row.input.index();
                        }
                        draw()
                    })
                }
                SceneRetention::Equal => {
                    let scene = draw()?;
                    visible.push(key);
                    let mut previous = self.previous.borrow_mut();
                    if let Some(old) = previous.get(&key)
                        && *old == scene
                    {
                        return Ok(old.clone());
                    }
                    let scene = scene.into_shared();
                    previous.insert(key, scene.clone());
                    Ok(scene)
                }
                SceneRetention::None => draw(),
            }
        });
        visible.sort_unstable();
        retain_visible_rows(&mut self.scenes.borrow_mut(), &visible);
        retain_visible_rows(&mut self.previous.borrow_mut(), &visible);
        nodes
    }

    #[doc(hidden)]
    pub fn scene_model(
        &self,
        model: impl FnOnce() -> Model,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        project: impl Fn(&Ui) -> Option<Arc<SceneModel>>,
    ) -> Arc<SceneModel> {
        self.scene_model_placed(model, create, project, None)
    }

    #[doc(hidden)]
    pub fn scene_model_placed(
        &self,
        model: impl FnOnce() -> Model,
        create: impl Fn(RowContext<Model::Item>) -> Ui,
        project: impl Fn(&Ui) -> Option<Arc<SceneModel>>,
        placement: Option<SceneMountPlacement>,
    ) -> Arc<SceneModel> {
        self.try_scene_model_placed(
            || Ok::<_, std::convert::Infallible>(self.resolve_model(model)),
            |input| Ok(create(input)),
            project,
            placement,
        )
        .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn prepare_first(&self, model: &Model, create: impl Fn(RowContext<Model::Item>) -> Ui) {
        self.try_prepare_first(model, |input| {
            Ok::<_, std::convert::Infallible>(create(input))
        })
        .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn try_prepare_first<E>(
        &self,
        model: &Model,
        create: impl Fn(RowContext<Model::Item>) -> Result<Ui, E>,
    ) -> Result<(), E> {
        self.try_visit_rows(model, |count| 0..count.min(1), create, |_, _, _| Ok(()))?;
        Ok(())
    }

    /// Read scene exports from retained delegates without creating layout nodes.
    #[doc(hidden)]
    pub fn try_scene_model<E>(
        &self,
        model: impl FnOnce() -> Result<Rc<Model>, E>,
        create: impl Fn(RowContext<Model::Item>) -> Result<Ui, E>,
        project: impl Fn(&Ui) -> Option<Arc<SceneModel>>,
    ) -> Result<Arc<SceneModel>, E> {
        self.try_scene_model_placed(model, create, project, None)
    }

    #[doc(hidden)]
    pub fn try_scene_model_placed<E>(
        &self,
        model: impl FnOnce() -> Result<Rc<Model>, E>,
        create: impl Fn(RowContext<Model::Item>) -> Result<Ui, E>,
        project: impl Fn(&Ui) -> Option<Arc<SceneModel>>,
        placement: Option<SceneMountPlacement>,
    ) -> Result<Arc<SceneModel>, E> {
        let exports = try_render_rows_from_source(model, |model| {
            self.try_visit_rows(
                model.as_ref(),
                |count| 0..count.min(SCENE_DELEGATE_LIMIT),
                create,
                |index, key, row| {
                    Ok(project(&row.ui)
                        .map(|scene| (key, scene, model.scene_instance_placement(index))))
                },
            )
        })?;
        Ok(self
            .scene_exports
            .borrow_mut()
            .get_or_insert_with(Box::default)
            .project(exports.into_iter().flatten(), placement))
    }

    fn try_visit_rows<T, I: Iterator<Item = usize>, E>(
        &self,
        model: &Model,
        indices: impl FnOnce(usize) -> I,
        create: impl Fn(RowContext<Model::Item>) -> Result<Ui, E>,
        mut visit: impl FnMut(usize, RowKey, &Delegate<Model::Item, State, Ui>) -> Result<T, E>,
    ) -> Result<Vec<T>, E> {
        let (count, stamp) = self.synchronize_rows(model);
        crate::list::try_render_stable_rows(model, stamp, indices(count), |index| {
            let key = model.row_key_untracked(index);
            let row = match self.rows.borrow_mut().entry(key) {
                std::collections::btree_map::Entry::Occupied(row) => row.get().clone(),
                std::collections::btree_map::Entry::Vacant(row) => {
                    let input = RowContext::new(key, index);
                    let synchronize = Property::default();
                    // Component initializers can read the row during creation.
                    input.sync_item(&synchronize, || model.item(index));
                    row.insert(Rc::new(Delegate {
                        synchronize,
                        lifetime: model.row_lifetime(key),
                        state: State::default(),
                        ui: create(input.clone())?,
                        input,
                    }))
                    .clone()
                }
            };
            row.sync(index, || model.item(index));
            visit(index, key, &row)
        })
    }

    /// Capture notification delivery for this component's prepared scene.
    #[doc(hidden)]
    pub fn scene_delegate_commit(
        &self,
        listener: impl Fn(SceneDelegateEvent) + 'static,
    ) -> Option<SceneDelegateCommit>
    where
        Model::Item: 'static,
        State: 'static,
        Ui: 'static,
    {
        let mut exports = self.scene_exports.borrow_mut();
        let exports = exports.get_or_insert_with(Box::default);
        let revision = exports.observed_revision();
        if revision == 0 {
            return None;
        }
        let mut lifecycle = self.scene_lifecycle.borrow_mut();
        let lifecycle = lifecycle.get_or_insert_with(Box::default);
        Some(lifecycle.commit(
            revision,
            || {
                let live = self.rows.borrow();
                exports
                    .event_rows()
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, (key, handle))| {
                        Some(SceneDelegateRow {
                            index: index as i64,
                            handle,
                            delegate: live.get(&key)?.clone(),
                        })
                    })
                    .collect()
            },
            move |event, detached| {
                if let Some(row) = detached {
                    row.input.with_detached(|| listener(event));
                } else {
                    listener(event);
                }
            },
        ))
    }

    /// Return a handle to a published delegate at the current source index.
    #[doc(hidden)]
    pub fn scene_handle_at(&self, model: impl FnOnce() -> Model, index: i64) -> i64 {
        self.resolved_scene_handle_at(&self.resolve_model(model), index)
    }

    #[doc(hidden)]
    pub fn resolved_scene_handle_at(&self, model: &Model, index: i64) -> i64 {
        let (count, _) = self.synchronize_rows(model);
        let Some(index) = usize::try_from(index)
            .ok()
            .filter(|&index| index < count.min(SCENE_DELEGATE_LIMIT))
        else {
            return 0;
        };
        let key = model.row_key_untracked(index);
        let mounted = self.rows.borrow().contains_key(&key);
        self.scene_exports
            .borrow_mut()
            .get_or_insert_with(Box::default)
            .handle_at(key, index, mounted)
    }

    /// Resolve a delegate by identity without constructing or laying it out.
    #[doc(hidden)]
    pub fn with_scene_handle<T>(
        &self,
        model: impl FnOnce() -> Model,
        id: i64,
        read: impl FnOnce(&Ui) -> T,
    ) -> Option<T> {
        self.with_resolved_scene_handle(&self.resolve_model(model), id, read)
    }

    #[doc(hidden)]
    pub fn with_resolved_scene_handle<T>(
        &self,
        model: &Model,
        id: i64,
        read: impl FnOnce(&Ui) -> T,
    ) -> Option<T> {
        let removing = self
            .scene_lifecycle
            .borrow()
            .as_ref()
            .and_then(|state| state.removing(id));
        if let Some(row) = removing {
            return Some(read(&row.ui));
        }
        self.with_resolved_live_scene_handle(model, id, read)
    }

    #[doc(hidden)]
    pub fn with_live_scene_handle<T>(
        &self,
        model: impl FnOnce() -> Model,
        id: i64,
        read: impl FnOnce(&Ui) -> T,
    ) -> Option<T> {
        self.with_resolved_live_scene_handle(&self.resolve_model(model), id, read)
    }

    #[doc(hidden)]
    pub fn with_resolved_live_scene_handle<T>(
        &self,
        model: &Model,
        id: i64,
        read: impl FnOnce(&Ui) -> T,
    ) -> Option<T> {
        self.synchronize_rows(model);
        let (key, hint) = self.scene_exports.borrow().as_ref()?.handle_row(id)?;
        let index = model.index_of_source_key(key, hint)?;
        if index >= SCENE_DELEGATE_LIMIT {
            return None;
        }
        let row = self.event_row(model, index, key, false)?;
        Some(read(&row.ui))
    }

    fn synchronize_rows(&self, model: &Model) -> (usize, (u64, u64)) {
        let count = model.row_count();
        let stamp = model.structure_stamp();
        if self.stamp.replace(Some(stamp)) != Some(stamp) {
            let mut rows = self.rows.borrow_mut();
            rows.retain(|key, row| row.lifetime.is_live(*key, model, stamp.0));
            self.scenes
                .borrow_mut()
                .retain(|key, _| rows.contains_key(key));
            if let Some(exports) = &mut *self.scene_exports.borrow_mut() {
                exports.retain_handles(|key| rows.contains_key(&key));
            }
        }
        (count, stamp)
    }

    /// Resolve a hit against the current model, so an old viewport cannot edit
    /// the delegate that has since moved into the same slot.
    pub fn with_row<T>(
        &self,
        model: impl FnOnce() -> Model,
        index: usize,
        key: RowKey,
        action: impl FnOnce(&Ui) -> T,
    ) -> Option<T> {
        self.with_event_row(model, index, key, false, action)
    }

    /// A terminal event can reach a retained delegate even after its row moves.
    #[doc(hidden)]
    pub fn with_event_row<T>(
        &self,
        model: impl FnOnce() -> Model,
        index: usize,
        key: RowKey,
        follow_row: bool,
        action: impl FnOnce(&Ui) -> T,
    ) -> Option<T> {
        self.with_event_row_state(model, index, key, follow_row, |ui, _, _, _| action(ui))
    }

    #[doc(hidden)]
    pub fn with_row_state<T>(
        &self,
        model: impl FnOnce() -> Model,
        index: usize,
        key: RowKey,
        read: impl FnOnce(&dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> T,
    ) -> Option<T> {
        let model = self.resolve_model(model);
        self.with_resolved_row_state(&model, index, key, read)
    }

    #[doc(hidden)]
    pub fn with_resolved_row_state<T>(
        &self,
        model: &Rc<Model>,
        index: usize,
        key: RowKey,
        read: impl FnOnce(&dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> T,
    ) -> Option<T> {
        self.with_resolved_event_row_state(model, index, key, false, |_, item, index, state| {
            read(item, index, state)
        })
    }

    #[doc(hidden)]
    pub fn with_event_row_state<T>(
        &self,
        model: impl FnOnce() -> Model,
        index: usize,
        key: RowKey,
        follow_row: bool,
        read: impl FnOnce(&Ui, &dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> T,
    ) -> Option<T> {
        let model = self.resolve_model(model);
        self.with_resolved_event_row_state(&model, index, key, follow_row, read)
    }

    /// Route through the same source model that resolved a projected row.
    #[doc(hidden)]
    pub fn with_resolved_event_row_state<T>(
        &self,
        model: &Model,
        index: usize,
        key: RowKey,
        follow_row: bool,
        read: impl FnOnce(&Ui, &dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> T,
    ) -> Option<T> {
        let row = self.event_row(model, index, key, follow_row)?;
        Some(read(
            &row.ui,
            &|| row.input.item(),
            &|| row.input.index(),
            &row.state,
        ))
    }

    #[doc(hidden)]
    pub fn with_resolved_event_row<T>(
        &self,
        model: &Model,
        index: usize,
        key: RowKey,
        follow_row: bool,
        action: impl FnOnce(&Ui) -> T,
    ) -> Option<T> {
        self.with_resolved_event_row_state(model, index, key, follow_row, |ui, _, _, _| action(ui))
    }

    fn event_row(
        &self,
        model: &Model,
        index: usize,
        key: RowKey,
        follow_row: bool,
    ) -> Option<Rc<Delegate<Model::Item, State, Ui>>> {
        let index = model.event_row_index(index, key, follow_row)?;
        let row = self.rows.borrow().get(&key).cloned()?;
        crate::property::without_read_watches(|| row.sync(index, || model.item(index)));
        Some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_navigation_samples_track_model_changes_not_the_copy() {
        let model = VecModel::from(vec![12_i64, 34]);
        let cached = Property::<i64>::default();
        let read = || {
            let row = RowContext::with_sample(ListModel::row_key(&model, 0), 0, model.item(0));
            row.item() + row.index()
        };
        assert_eq!(cached.get(read), 12);
        assert!(!cached.is_dirty());
        assert_eq!(cached.get(|| unreachable!("must reuse the result")), 12);
        model.set_row(0, 91);
        assert!(cached.is_dirty());
        assert_eq!(cached.get(read), 91);
        model.move_row(0, 1);
        assert!(cached.is_dirty());
        assert_eq!(cached.get(read), 34);
        assert!(!cached.is_dirty());
    }

    #[test]
    fn mounted_rows_still_invalidate_on_item_index_and_removal() {
        let model = VecModel::from(vec![1_i64]);
        let row = RowContext::new(ListModel::row_key(&model, 0), 0);
        row.set_item(1_i64);
        let cached = Property::<i64>::default();
        assert_eq!(cached.get(|| row.item() + row.index()), 1);
        row.set_item(2);
        assert!(cached.is_dirty());
        assert_eq!(cached.get(|| row.item() + row.index()), 2);
        row.0.index.set(1);
        assert!(cached.is_dirty());
        assert_eq!(cached.get(|| row.item() + row.index()), 3);
        drop(row);
        assert!(cached.is_dirty());
    }

    #[test]
    fn scene_handles_follow_published_rows_and_are_local_to_their_owner() {
        let rows = VecModel::from(vec![10, 20]);
        let scene = || rows.clone();
        let repeater = ComponentRepeater::<VecModel<i64>, (), i64>::default();
        let other = ComponentRepeater::<VecModel<i64>, (), i64>::default();
        assert_eq!(repeater.scene_handle_at(scene, 0), 0);
        for owner in [&repeater, &other] {
            owner.scene_model(scene, |row| row.item(), |_| Some(Arc::default()));
        }
        let handle = repeater.scene_handle_at(scene, 0);
        assert_ne!(handle, 0);
        assert_eq!(other.with_scene_handle(scene, handle, |item| *item), None);
        assert!(rows.move_row(0, 1));
        assert_eq!(repeater.scene_handle_at(scene, 1), handle);
        assert_eq!(
            repeater.with_scene_handle(scene, handle, |item| *item),
            Some(10)
        );
        rows.remove(1);
        assert_eq!(
            repeater.with_scene_handle(scene, handle, |item| *item),
            None
        );
        assert_eq!(repeater.scene_handle_at(scene, -1), 0);
        assert_eq!(repeater.scene_handle_at(scene, 2), 0);
    }

    #[test]
    fn failed_delegate_creation_retries_without_replacing_other_rows() {
        let model = VecModel::from(vec!["first".to_owned(), "second".to_owned()]);
        let repeater = ComponentRepeater::<VecModel<String>, (), String>::default();
        let attempts = RefCell::new(Vec::new());
        let render = |fail| {
            repeater.try_render_resolved_indices(
                &model,
                0..2,
                Some(false),
                |input| {
                    let index = input.index();
                    attempts.borrow_mut().push(index);
                    if fail && index == 1 {
                        return Err("delegate creation failed");
                    }
                    Ok(format!("delegate {}", input.item()))
                },
                |ui, _, _, _, _| {
                    let mut node = Node::new("Text", None);
                    node.properties.insert("text", ui.clone().into());
                    Ok(node)
                },
            )
        };
        assert_eq!(render(true), Err("delegate creation failed"));
        let first = render(false).unwrap();
        let second = render(false).unwrap();
        assert_eq!(*attempts.borrow(), [0, 1, 1]);
        assert_eq!(first[1].text("text"), Some("delegate second"));
        assert!(
            first
                .iter()
                .zip(&second)
                .all(|(a, b)| a.shares_storage_with(b))
        );
    }

    #[test]
    fn failed_row_scenes_can_be_retried_without_recreating_delegate_state() {
        let model = VecModel::from(vec!["item".to_owned()]);
        let repeater = ComponentRepeater::<VecModel<String>, (), ()>::default();
        let creates = Cell::new(0);
        let draws = Cell::new(0);
        let render = |fail| {
            repeater.try_render_indices(
                || model.clone(),
                [0],
                Some(false),
                |_| creates.set(creates.get() + 1),
                |_, _, item, _, _| {
                    draws.set(draws.get() + 1);
                    if fail {
                        return Err("render error");
                    }
                    let mut node = Node::new("Text", None);
                    node.properties.insert("text", item().into());
                    Ok(node)
                },
            )
        };

        assert_eq!(render(true), Err("render error"));
        let first = render(false).unwrap();
        let reused = render(false).unwrap();
        assert_eq!((creates.get(), draws.get()), (1, 2));
        assert_eq!(first[0].text("text"), Some("item"));
        assert!(first[0].shares_storage_with(&reused[0]));
    }

    #[test]
    fn cached_rows_reuse_only_visible_unchanged_scenes() {
        let model = VecModel::from(vec!["b".to_owned(), "a".to_owned(), "c".to_owned()]);
        let repeater = ComponentRepeater::<VecModel<String>, (), ()>::default();
        let source = Property::default();
        source.set(model.clone());
        let draws = Cell::new(0);
        let render = |range| {
            repeater.render_cached_rows(
                || source.get(|| unreachable!()),
                range,
                true,
                |_| (),
                |_, index, item, _, _| {
                    draws.set(draws.get() + 1);
                    let mut node = Node::new("Text", None);
                    node.properties
                        .insert("text", format!("{index}:{}", item()).into());
                    node
                },
            )
        };

        let original = render(0..2);
        let overlapping = render(1..3);
        assert_eq!(draws.get(), 3);
        assert!(original[1].shares_storage_with(&overlapping[0]));

        assert!(model.set_row(1, "aa".into()));
        let changed = render(1..3);
        assert_eq!(draws.get(), 4);
        assert!(changed[1].shares_storage_with(&overlapping[1]));
        assert_eq!(changed[0].text("text"), Some("1:aa"));

        assert!(model.sort_by(String::cmp));
        let reordered = render(0..2);
        assert_eq!(reordered[0].row_key, changed[0].row_key);
        assert_eq!(reordered[0].text("text"), Some("0:aa"));
        assert_eq!(reordered[1].text("text"), Some("1:b"));
        assert_eq!(draws.get(), 6);

        source.set(VecModel::from(vec!["replacement".to_owned()]));
        let replaced = render(0..1);
        assert_ne!(replaced[0].row_key, reordered[0].row_key);
        assert_eq!(replaced[0].text("text"), Some("0:replacement"));
        assert_eq!(draws.get(), 7);
    }

    #[test]
    fn cached_range_updates_only_changed_rows_and_keeps_host_calls_live() {
        let model = VecModel::from(vec!["history".to_owned(), "stream".to_owned()]);
        let repeater = ComponentRepeater::<VecModel<String>, (), ()>::default();
        let root = Property::default();
        let revision = Property::default();
        let suffix = Property::default();
        let callback = crate::CallbackSlot::default();
        let draws = RefCell::new(Vec::new());
        let render = || {
            root.get(|| {
                revision.get(|| 0);
                repeater.render_cached_range(
                    || model.clone(),
                    0..2,
                    true,
                    |_| (),
                    |_, index, item, _, _| {
                        draws.borrow_mut().push(index);
                        let mut text = item();
                        if index == 1 {
                            callback.track();
                            if callback.get().is_some() {
                                text.push_str(&suffix.get(String::new));
                            }
                        }
                        let mut node = Node::new("Label", None);
                        node.properties.insert("text", text.into());
                        node
                    },
                )
            })
        };

        let initial = render();
        assert!(model.set_row(1, "updated".into()));
        let updated = render();
        assert_eq!(*draws.borrow(), [0, 1, 1]);
        assert!(initial[0].shares_storage_with(&updated[0]));
        assert_eq!(updated[1].text("text"), Some("updated"));

        callback.set(());
        render();
        suffix.set("!".into());
        assert_eq!(render()[1].text("text"), Some("updated!"));
        revision.set(1);
        let again = render();
        assert_eq!(*draws.borrow(), [0, 1, 1, 1, 1, 1]);
        assert!(again[0].shares_storage_with(&initial[0]));
    }

    #[test]
    fn captured_context_follows_its_row_and_rejects_a_replacement_model() {
        let model = VecModel::from(vec![String::from("b"), String::from("a")]);
        let repeater = ComponentRepeater::<VecModel<String>, (), RowContext<String>>::default();
        let mut contexts = RefCell::new(Vec::new());
        repeater.render_range(
            || model.clone(),
            0..2,
            |context| context,
            |context, _, _, _, _| {
                contexts.borrow_mut().push(context.clone());
                Node::new("LineEdit", None)
            },
        );
        let context = contexts.get_mut().remove(0);
        assert!(model.sort_by(|left, right| left.cmp(right)));
        assert_eq!(context.index(), 0);
        assert_eq!(
            context.read_from(&model, String::clone).as_deref(),
            Some("b")
        );
        context.update_in(&model, |_| String::from("changed"));
        assert_eq!(model.row(0).as_deref(), Some("a"));
        assert_eq!(model.row(1).as_deref(), Some("changed"));
        assert_eq!(context.item(), "changed");

        let replacement = VecModel::from(model.snapshot());
        assert_eq!(context.read_from(&replacement, String::clone), None);
        context.update_in(&replacement, |_| String::from("stale"));
        assert_eq!(replacement.row(1).as_deref(), Some("changed"));
    }
}
