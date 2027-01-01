use super::{ItemView, ItemViewState, Node, NodeChanges, SceneFeature};
use crate::{
    ControlBehavior, ItemKind, ListMetrics, ListSection, RowHeights, RowKey, TableCellEditor,
    TableColumnOrder, TableColumnWindow, TableHeader, TableSelectionSnapshot, TreeSnapshot,
};
use std::{collections::BTreeMap, rc::Rc, sync::Arc};

fn same_shared<T: PartialEq>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b) || **a == **b,
        (None, None) => true,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowLayout {
    List,
    StandardList,
    Grid,
    Tree,
    Table,
    Row,
}

pub struct Rows(pub RowLayout);
pub struct TableRow;
pub struct TableCell {
    pub tree: bool,
}

/// A source revision protects actions queued against an earlier model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelViewState {
    pub stamp: Option<(u64, u64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListViewState {
    pub metrics: Option<ListMetrics>,
    pub frozen_row_count: usize,
    pub row_heights: Option<Arc<RowHeights>>,
    pub sections: Option<Arc<[ListSection]>>,
    pub model: ModelViewState,
    pub selection: Option<Rc<TableSelectionSnapshot>>,
    pub(crate) selection_parts: Option<Rc<[Option<Node>; 2]>>,
}

impl ListViewState {
    const INITIAL: Self = Self {
        metrics: None,
        frozen_row_count: 0,
        row_heights: None,
        sections: None,
        model: ModelViewState { stamp: None },
        selection: None,
        selection_parts: None,
    };
    pub(super) const EMPTY: &'static Self = &Self::INITIAL;
}

impl ItemView<ListViewState> for Rows {
    const SUBTREE_FEATURES: bool = true;
    fn features(state: &ListViewState) -> u32 {
        if state.metrics.is_some() {
            SceneFeature::VirtualList as u32 | SceneFeature::ListPreparation as u32
        } else {
            0
        }
    }

    fn changes<const FULL: bool>(a: &ListViewState, b: &ListViewState) -> NodeChanges {
        let heights_changed = || match (&a.row_heights, &b.row_heights) {
            (Some(x), Some(y)) => !Arc::ptr_eq(x, y) && x != y,
            (None, None) => false,
            _ => true,
        };
        let mut changes = NodeChanges::geometry(
            a.metrics != b.metrics
                || a.frozen_row_count != b.frozen_row_count
                || heights_changed()
                || a.sections != b.sections,
        );
        if FULL {
            let selection = !same_shared(&a.selection, &b.selection)
                || !same_shared(&a.selection_parts, &b.selection_parts);
            changes.input = changes.measure || selection || a.model != b.model;
            changes.accessibility = changes.input;
            changes.paint |= selection;
        }
        changes
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableColumns {
    pub order: TableColumnOrder,
    pub window: TableColumnWindow,
}

impl TableColumns {
    const EMPTY: Self = Self {
        order: TableColumnOrder::NATURAL,
        window: TableColumnWindow::ALL,
    };
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableViewState {
    pub list: ListViewState,
    pub header: Option<TableHeader>,
    pub(crate) columns: TableColumns,
}
impl TableViewState {
    pub(super) const EMPTY: &'static Self = &Self {
        list: ListViewState::INITIAL,
        header: None,
        columns: TableColumns::EMPTY,
    };
}

impl ItemView<TableViewState> for Rows {
    const SUBTREE_FEATURES: bool = true;
    fn features(state: &TableViewState) -> u32 {
        Self::features(&state.list)
    }
    fn changes<const FULL: bool>(a: &TableViewState, b: &TableViewState) -> NodeChanges {
        let mut changes = Self::changes::<FULL>(&a.list, &b.list);
        let (geometry, sort) = match (&a.header, &b.header) {
            (Some(old), Some(new)) => {
                let widths = !old.column_widths.shares_storage_with(&new.column_widths)
                    && old.column_widths != new.column_widths;
                let geometry = widths
                    || (!Rc::ptr_eq(&old.columns, &new.columns)
                        && (old.columns.len() != new.columns.len()
                            || old
                                .columns
                                .iter()
                                .zip(new.columns.iter())
                                .any(|(x, y)| !x.shares_storage_with(y) && x != y)));
                (geometry, FULL && old.sort != new.sort)
            }
            (Some(_), None) | (None, Some(_)) => (true, false),
            _ => (false, false),
        };
        if geometry || a.columns != b.columns {
            changes.merge(NodeChanges {
                input: true,
                accessibility: true,
                ..NodeChanges::geometry(true)
            });
        } else if sort {
            changes.paint = true;
            changes.input = true;
            changes.accessibility = true;
        }
        changes
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeViewState {
    pub list: ListViewState,
    pub snapshot: Option<Arc<TreeSnapshot>>,
    /// Includes folded descendants.
    pub selection: Option<Arc<BTreeMap<i64, RowKey>>>,
}
impl TreeViewState {
    pub(super) const EMPTY: &'static Self = &Self {
        list: ListViewState::INITIAL,
        snapshot: None,
        selection: None,
    };
}

impl ItemView<TreeViewState> for Rows {
    const SUBTREE_FEATURES: bool = true;
    fn features(state: &TreeViewState) -> u32 {
        Self::features(&state.list)
    }
    fn changes<const FULL: bool>(a: &TreeViewState, b: &TreeViewState) -> NodeChanges {
        let mut changes = Self::changes::<FULL>(&a.list, &b.list);
        if a.snapshot != b.snapshot {
            changes.merge(NodeChanges {
                input: true,
                accessibility: true,
                ..NodeChanges::geometry(true)
            });
        } else if FULL && a.selection != b.selection {
            changes.input = true;
            changes.accessibility = true;
            changes.paint = true;
        }
        changes
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableRowState {
    pub(crate) columns: TableColumns,
}
impl TableRowState {
    pub(super) const EMPTY: &'static Self = &Self {
        columns: TableColumns::EMPTY,
    };
}
impl ItemView<TableRowState> for TableRow {
    fn changes<const FULL: bool>(a: &TableRowState, b: &TableRowState) -> NodeChanges {
        let changed = a.columns != b.columns;
        NodeChanges {
            input: changed,
            accessibility: changed,
            ..NodeChanges::geometry(changed)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TableCellState {
    pub editor: Option<TableCellEditor>,
}
impl TableCellState {
    pub(super) const EMPTY: &'static Self = &Self { editor: None };
}
impl ItemView<TableCellState> for TableCell {
    fn changes<const FULL: bool>(a: &TableCellState, b: &TableCellState) -> NodeChanges {
        let changed = FULL && a != b;
        NodeChanges {
            input: changed,
            accessibility: changed,
            paint: changed,
            ..Default::default()
        }
    }
}

impl Node {
    /// Common list geometry is embedded directly in table and tree snapshots.
    #[inline]
    pub fn list_view(&self) -> &ListViewState {
        match self.item_view_state() {
            ItemViewState::List(s) => s,
            ItemViewState::Table(t) => &t.list,
            ItemViewState::Tree(t) => &t.list,
            _ => ListViewState::EMPTY,
        }
    }

    /// Update the materialized window without detaching immutable column
    /// definitions or model selection on an unchanged frame.
    #[doc(hidden)]
    pub fn set_visible_rows(&mut self, metrics: ListMetrics, frozen_row_count: usize) {
        let current = self.list_view();
        if current.metrics != Some(metrics) || current.frozen_row_count != frozen_row_count {
            let state = self.list_view_mut();
            state.metrics = Some(metrics);
            state.frozen_row_count = frozen_row_count;
        }
    }

    pub fn list_view_mut(&mut self) -> &mut ListViewState {
        match self.kind.behavior() {
            ControlBehavior::TableSelection => &mut self.table_view_mut().list,
            ControlBehavior::TreeView => &mut self.tree_view_mut().list,
            _ => self.plain_list_view_mut(),
        }
    }

    #[doc(hidden)]
    pub fn set_table_selection_part(&mut self, index: usize, part: Node) {
        let parts = self
            .list_view_mut()
            .selection_parts
            .get_or_insert_with(Default::default);
        if let Some(slot) = Rc::make_mut(parts).get_mut(index) {
            *slot = Some(part);
        }
    }

    #[doc(hidden)]
    pub fn table_selection_part(&self, index: usize) -> Option<&Node> {
        self.list_view()
            .selection_parts
            .as_ref()?
            .get(index)?
            .as_ref()
    }

    #[inline]
    fn stored_columns(&self) -> Option<&TableColumns> {
        match self.item_view_state() {
            ItemViewState::Table(t) => Some(&t.columns),
            ItemViewState::Row(r) => Some(&r.columns),
            _ => None,
        }
    }

    #[inline]
    pub fn table_columns(&self) -> &TableColumns {
        self.stored_columns().unwrap_or(&TableColumns::EMPTY)
    }

    /// Ordinary children are already dense. Only projected columns need
    /// a lookup when following a logical input or editing path.
    #[inline]
    pub(crate) fn child_slot(&self, index: usize) -> Option<usize> {
        self.stored_columns()
            .map_or(Some(index), |columns| columns.window.dense_index(index))
    }

    #[doc(hidden)]
    pub fn set_table_column_order(&mut self, order: &TableColumnOrder) {
        if &self.table_columns().order != order {
            self.table_columns_mut().order = order.clone();
        }
    }

    fn table_columns_mut(&mut self) -> &mut TableColumns {
        if self.kind == ItemKind::TableRow {
            &mut self.table_row_mut().columns
        } else {
            &mut self.table_view_mut().columns
        }
    }
}
