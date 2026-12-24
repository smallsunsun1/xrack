use crate::{
    ChangeSignal, ListModel, Node, Property, RowContext, RowKey, TableColumnWindow,
    list::{try_render_rows_from_source, try_render_stable_rows},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    rc::Rc,
};

/// Build a scene for a compiler-proven static integer repeat.
#[doc(hidden)]
pub fn static_repeat_scene(template: Node, count: i64, positioned: bool) -> Node {
    let template = template.into_shared();
    let children = (0..count.row_count())
        .map(|index| {
            let mut row = template.clone();
            row.set_row_key(Some(count.row_key(index)));
            row
        })
        .collect();
    repeat_scene(children, positioned).into_shared()
}

/// Wrap the materialized rows of an ordinary repeat in their scene container.
#[doc(hidden)]
pub fn repeat_scene(children: Vec<Node>, positioned: bool) -> Node {
    if children.is_empty() {
        return Node::hidden();
    }
    let kind = if positioned {
        "Rectangle"
    } else {
        "VerticalLayout"
    };
    let mut scene = Node::new(kind, None);
    scene.repeat_group = true;
    scene.children = children;
    scene
}

struct Row<Model: ListModel, State> {
    synchronize: Property<()>,
    model: Property<Rc<Model>>,
    context: RowContext<Model::Item>,
    state: State,
    scene: Property<Node>,
}

impl<Model: ListModel, State: Default> Row<Model, State> {
    fn new(index: usize, key: RowKey) -> Self {
        Self {
            synchronize: Property::default(),
            model: Property::default(),
            context: RowContext::new(key, index),
            state: State::default(),
            scene: Property::default(),
        }
    }
}

impl<Model: ListModel, State> Row<Model, State> {
    fn sync(&self, model: &Rc<Model>, index: usize, key: RowKey) {
        self.context.set_key(key);
        self.model.set_if_changed_by(model.clone(), Rc::ptr_eq);
        self.synchronize.get(|| {
            let model = self
                .model
                .get(|| unreachable!("repeat model is initialized"));
            self.context.set_item(model.item(index));
        });
    }
}

/// Scene and binding caches scoped to each position in a generated repeat.
pub struct Repeater<Model: ListModel, State> {
    rows: RefCell<BTreeMap<usize, Rc<Row<Model, State>>>>,
    model: Property<Rc<Model>>,
    columns: RefCell<TableColumnWindow>,
    columns_changed: ChangeSignal,
    group: Property<Node>,
}

impl<Model: ListModel, State> Default for Repeater<Model, State> {
    fn default() -> Self {
        Self {
            rows: RefCell::default(),
            model: Property::default(),
            columns: RefCell::default(),
            columns_changed: ChangeSignal::default(),
            group: Property::default(),
        }
    }
}

impl<Model: ListModel, State: Default> Repeater<Model, State> {
    #[doc(hidden)]
    pub fn column_window(&self, columns: &TableColumnWindow) -> &ChangeSignal {
        if &*self.columns.borrow() != columns {
            self.columns.replace(columns.clone());
            self.columns_changed.notify();
        }
        &self.columns_changed
    }

    pub fn resolve_model(&self, model: impl FnOnce() -> Model) -> Rc<Model> {
        self.model.get(|| Rc::new(model()))
    }
    pub fn with_model<R>(
        &self,
        model: impl FnOnce() -> Model,
        read: impl FnOnce(&Model) -> R,
    ) -> R {
        read(&self.model.get(|| Rc::new(model())))
    }

    #[doc(hidden)]
    pub fn with_row_state<R>(
        &self,
        model: impl FnOnce() -> Model,
        index: usize,
        key: RowKey,
        read: impl FnOnce(&dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> R,
    ) -> Option<R> {
        let model = self.resolve_model(model);
        self.with_resolved_row_state(&model, index, key, read)
    }

    #[doc(hidden)]
    pub fn with_resolved_row_state<R>(
        &self,
        model: &Rc<Model>,
        index: usize,
        key: RowKey,
        read: impl FnOnce(&dyn Fn() -> Model::Item, &dyn Fn() -> i64, &State) -> R,
    ) -> Option<R> {
        let index = model.event_row_index(index, key, false)?;
        let row = self
            .rows
            .borrow()
            .get(&index)
            .cloned()
            .unwrap_or_else(|| Rc::new(Row::new(index, key)));
        crate::property::without_read_watches(|| row.sync(model, index, key));
        Some(read(&|| row.context.item(), &|| index as i64, &row.state))
    }

    /// Access a materialized row after confirming the displayed key still matches.
    #[doc(hidden)]
    pub fn with_resolved_row<R>(
        &self,
        model: &Rc<Model>,
        index: usize,
        key: RowKey,
        read: impl FnOnce(&State) -> R,
    ) -> Option<R> {
        let index = model.event_row_index(index, key, false)?;
        let row = self.rows.borrow().get(&index).cloned()?;
        crate::property::without_read_watches(|| row.sync(model, index, key));
        Some(read(&row.state))
    }

    pub fn row_count(&self, model: impl FnOnce() -> Model) -> usize {
        self.model.get(|| Rc::new(model())).row_count()
    }

    /// Cache the complete inline repeat only. A virtualized view must
    /// resolve its current range and mounted delegates retain their lifecycle.
    #[doc(hidden)]
    pub fn try_inline_scene<E>(
        &self,
        positioned: bool,
        build: impl FnOnce() -> Result<Vec<Node>, E>,
    ) -> Result<Node, E> {
        self.group
            .try_get(|| Ok(repeat_scene(build()?, positioned).into_shared()))
    }

    #[doc(hidden)]
    pub fn render_inline(
        &self,
        model: impl Fn() -> Model,
        positioned: bool,
        render_row: impl Fn(usize, &RowContext<Model::Item>, &State) -> Node,
    ) -> Node {
        self.try_inline_scene(positioned, || {
            Ok::<_, std::convert::Infallible>(self.render_context_range(model, 0..4096, render_row))
        })
        .unwrap_or_else(|error| match error {})
    }

    pub fn render(
        &self,
        model: impl Fn() -> Model,
        render_row: impl Fn(usize, &dyn Fn() -> Model::Item, &State) -> Node,
    ) -> Node {
        repeat_scene(self.render_range(model, 0..4096, render_row), false)
    }

    #[doc(hidden)]
    pub fn render_positioned(
        &self,
        model: impl Fn() -> Model,
        render_row: impl Fn(usize, &dyn Fn() -> Model::Item, &State) -> Node,
    ) -> Node {
        repeat_scene(self.render_range(model, 0..4096, render_row), true)
    }

    pub fn render_range(
        &self,
        model: impl Fn() -> Model,
        range: Range<usize>,
        render_row: impl Fn(usize, &dyn Fn() -> Model::Item, &State) -> Node,
    ) -> Vec<Node> {
        self.render_context_range(model, range, |i, row, state| {
            render_row(i, &|| row.item(), state)
        })
    }

    #[doc(hidden)]
    pub fn render_context_range(
        &self,
        model: impl Fn() -> Model,
        range: Range<usize>,
        render_row: impl Fn(usize, &RowContext<Model::Item>, &State) -> Node,
    ) -> Vec<Node> {
        try_render_rows_from_source(
            || Ok(self.resolve_model(model)),
            |resolved| {
                let range = range.start..range.end.min(resolved.row_count());
                self.retain_range(&range);
                self.try_render_rows(&resolved, range, |index, context, state| {
                    Ok::<_, std::convert::Infallible>(render_row(index, context, state))
                })
            },
        )
        .unwrap_or_else(|error| match error {})
    }

    pub fn render_indices(
        &self,
        model: impl Fn() -> Model,
        indices: impl IntoIterator<Item = usize>,
        render_row: impl Fn(usize, &dyn Fn() -> Model::Item, &State) -> Node,
    ) -> Vec<Node> {
        try_render_rows_from_source(
            || Ok::<_, std::convert::Infallible>(self.resolve_model(model)),
            |resolved| Ok(self.render_resolved_indices(&resolved, indices, render_row)),
        )
        .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn render_resolved_indices(
        &self,
        resolved: &Rc<Model>,
        indices: impl IntoIterator<Item = usize>,
        render_row: impl Fn(usize, &dyn Fn() -> Model::Item, &State) -> Node,
    ) -> Vec<Node> {
        self.try_render_resolved_indices(resolved, indices, |index, context, state| {
            Ok::<_, std::convert::Infallible>(render_row(index, &|| context.item(), state))
        })
        .unwrap_or_else(|error| match error {})
    }

    #[doc(hidden)]
    pub fn render_context_indices(
        &self,
        resolved: &Rc<Model>,
        indices: impl IntoIterator<Item = usize>,
        render_row: impl Fn(usize, &RowContext<Model::Item>, &State) -> Node,
    ) -> Vec<Node> {
        self.try_render_resolved_indices(resolved, indices, |i, row, state| {
            Ok::<_, std::convert::Infallible>(render_row(i, row, state))
        })
        .unwrap_or_else(|error| match error {})
    }

    /// Cache only successful renders, retaining bindings at positions that remain visible.
    #[doc(hidden)]
    pub fn try_render_resolved_indices<E>(
        &self,
        resolved: &Rc<Model>,
        indices: impl IntoIterator<Item = usize>,
        render_row: impl Fn(usize, &RowContext<Model::Item>, &State) -> Result<Node, E>,
    ) -> Result<Vec<Node>, E> {
        let count = resolved.row_count();
        // Most virtual views request a contiguous window. Consume the whole
        // request before entering any user bindings, but only allocate an
        // index vector and a membership set if the projection has a gap,
        // duplicate or reordering. The incoming order must survive intact.
        let mut requested = indices.into_iter().filter(|&index| index < count);
        let mut range = requested.next().map_or(0..0, |first| first..first + 1);
        let gap = requested.find(|&index| {
            if index != range.end {
                return true;
            }
            range.end += 1;
            false
        });
        let Some(next) = gap else {
            // Exhaustion alone does not release guards captured by the
            // iterator. Row bindings may borrow the same projection again.
            drop(requested);
            self.retain_range(&range);
            return self.try_render_rows(resolved, range, render_row);
        };
        let indices: Vec<_> = range.chain([next]).chain(requested).collect();
        let retained: BTreeSet<_> = indices.iter().copied().collect();
        self.rows
            .borrow_mut()
            .retain(|index, _| retained.contains(index));
        self.try_render_rows(resolved, indices, render_row)
    }

    fn retain_range(&self, range: &Range<usize>) {
        // The map is ordered. During a one-row scroll, only the departing
        // edge needs removal. Keep all overlapping state in place.
        let mut rows = self.rows.borrow_mut();
        if range.is_empty() {
            rows.clear();
            return;
        }
        while rows
            .first_key_value()
            .is_some_and(|(&i, _)| i < range.start)
        {
            rows.pop_first();
        }
        while rows.last_key_value().is_some_and(|(&i, _)| i >= range.end) {
            rows.pop_last();
        }
    }

    fn try_render_rows<E>(
        &self,
        resolved: &Rc<Model>,
        indices: impl IntoIterator<Item = usize>,
        render_row: impl Fn(usize, &RowContext<Model::Item>, &State) -> Result<Node, E>,
    ) -> Result<Vec<Node>, E> {
        try_render_stable_rows(
            resolved.as_ref(),
            resolved.structure_stamp(),
            indices,
            |index| {
                let key = resolved.row_key_untracked(index);
                let row = self
                    .rows
                    .borrow_mut()
                    .entry(index)
                    .or_insert_with(|| Rc::new(Row::new(index, key)))
                    .clone();
                row.sync(resolved, index, key);
                let mut node = row.scene.try_get(|| {
                    let mut node = render_row(index, &row.context, &row.state)?;
                    node.set_row_key(Some(key));
                    Ok(node.into_shared())
                })?;
                // A position can switch to an equal-valued row with a new key.
                node.set_row_key(Some(key));
                Ok(node)
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VecModel;
    use std::cell::Cell;

    #[test]
    fn inline_group_survives_unrelated_work_but_tracks_structure_and_row_dependencies() {
        let rows = VecModel::from(vec![1_i64, 2, 3]);
        let repeat = Repeater::<_, ()>::default();
        let offset = Property::default();
        let visits = Cell::new(0);
        let render = || {
            repeat.render_inline(
                || rows.clone(),
                true,
                |_, row, _| {
                    visits.set(visits.get() + 1);
                    let mut node = Node::new("Rectangle", None);
                    node.set_property(
                        crate::PropertyId::X,
                        crate::Value::Int(row.item() + offset.get(|| 0)),
                    );
                    node
                },
            )
        };
        let first = render();
        assert!(render().shares_storage_with(&first));
        rows.set_row(1, 7);
        let next = render();
        assert_eq!(visits.get(), 4);
        assert_eq!(next.children[1].int("x"), Some(7));
        assert_eq!(first.children[1].int("x"), Some(2));
        offset.set(10);
        assert_eq!(render().children[2].int("x"), Some(13));
        rows.move_row(0, 2);
        let moved = render();
        assert_eq!(moved.children[2].row_key, first.children[0].row_key);
        assert_eq!(moved.children[2].int("x"), Some(11));
        rows.clear();
        assert!(render().children.is_empty());
    }

    #[test]
    fn contiguous_and_projected_windows_preserve_order_and_live_bindings() {
        let repeat = Repeater::<i64, ()>::default();
        let model = Rc::new(8);
        let visits = Cell::new(0);
        let draw = |indices: &[usize]| {
            repeat.render_resolved_indices(&model, indices.iter().copied(), |index, _, _| {
                visits.set(visits.get() + 1);
                let mut node = Node::new("Rectangle", None);
                node.set_property("x", crate::Value::Int(index as i64));
                node
            })
        };
        let first = draw(&[1, 2, 3]);
        let shifted = draw(&[2, 3, 4]);
        assert!(shifted[0].shares_storage_with(&first[1]));
        assert_eq!(visits.get(), 4);
        let projected = draw(&[2, 3, 7, 3, 99, 0]);
        assert_eq!(
            projected
                .iter()
                .filter_map(|n| n.int("x"))
                .collect::<Vec<_>>(),
            [2, 3, 7, 3, 0]
        );
        assert_eq!(visits.get(), 6);
        assert!(draw(&[8, usize::MAX]).is_empty());
        assert!(draw(&[]).is_empty());
        assert!(!draw(&[2])[0].shares_storage_with(&shifted[0]));

        let projection = RefCell::new(4..6);
        let guard = projection.borrow();
        repeat.render_resolved_indices(
            &model,
            (4..6).filter(move |i| guard.contains(i)),
            |_, _, _| {
                assert!(projection.try_borrow_mut().is_ok());
                Node::hidden()
            },
        );
    }

    #[test]
    fn changing_a_coordinate_keeps_the_style_and_invalidates_whole_row_reads() {
        #[derive(Default)]
        struct State {
            style: Property<String>,
            x: Property<i32>,
        }
        let rows = VecModel::from(vec![(1i32, String::from("blue"))]);
        let repeat = Repeater::<_, State>::default();
        let styles = Cell::new(0);
        let coords = Cell::new(0);
        let render = || {
            repeat.render_context_range(
                || rows.clone(),
                0..2,
                |_, r, s| {
                    let x = s.x.get(|| {
                        coords.set(coords.get() + 1);
                        r.project_field("x", |v| v.0, |a, b, _| a.0 != b.0)
                    });
                    let style = s.style.get(|| {
                        styles.set(styles.get() + 1);
                        r.project_field("style", |v| v.1.clone(), |a, b, _| a.1 != b.1)
                    });
                    assert_eq!(r.item(), (x, style));
                    Node::new("Rectangle", None)
                },
            )
        };
        let first = render();
        rows.set_row(0, (2, "blue".into()));
        let second = render();
        assert_eq!(first[0].row_key, second[0].row_key);
        assert_eq!((styles.get(), coords.get()), (1, 2));
        rows.set_row(0, (2, "red".into()));
        render();
        assert_eq!((styles.get(), coords.get()), (2, 2));
    }
}
