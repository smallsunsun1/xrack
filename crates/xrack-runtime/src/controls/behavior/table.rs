use super::command::ControlAction;
use crate::{InputRoute, Node, Property, RoutedEvent, RowKey, TableRows};
use std::{rc::Rc, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableSort {
    pub column: usize,
    pub descending: bool,
}

impl TableSort {
    #[doc(hidden)]
    pub fn from_index(column: i64, descending: bool) -> Option<Self> {
        Some(Self {
            column: usize::try_from(column).ok()?,
            descending,
        })
    }

    #[doc(hidden)]
    pub fn column_index(sort: Option<Self>) -> i64 {
        sort.map_or(-1, |sort| sort.column as i64)
    }

    #[doc(hidden)]
    pub fn is_descending(sort: Option<Self>) -> bool {
        sort.is_some_and(|sort| sort.descending)
    }
}

/// Visual positions map to the declaration indices used by cells and model actions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableColumnOrder(Option<Arc<ColumnPermutation>>);

#[derive(Debug, PartialEq, Eq)]
struct ColumnPermutation {
    columns: Vec<usize>,
    positions: Vec<usize>,
}

impl TableColumnOrder {
    pub(crate) const NATURAL: Self = Self(None);

    /// Convert source-model ranks into the table's visual-to-logical order.
    #[doc(hidden)]
    pub fn from_ranks(ranks: &[i64]) -> Self {
        let mut columns: Vec<_> = (0..ranks.len()).collect();
        columns.sort_by_key(|&column| (ranks[column] < 0, ranks[column], column));
        if columns.iter().copied().eq(0..ranks.len()) {
            return Self::default();
        }
        let mut positions = vec![0; columns.len()];
        for (visual, &logical) in columns.iter().enumerate() {
            positions[logical] = visual;
        }
        Self(Some(Arc::new(ColumnPermutation { columns, positions })))
    }

    pub fn as_slice(&self, count: usize) -> Option<&[usize]> {
        self.0
            .as_deref()
            .filter(|order| order.columns.len() == count)
            .map(|order| order.columns.as_slice())
    }

    pub fn iter(&self, count: usize) -> impl DoubleEndedIterator<Item = usize> + ExactSizeIterator {
        let order = self.as_slice(count);
        (0..count).map(move |visual| order.map_or(visual, |order| order[visual]))
    }

    pub fn visual_index(&self, count: usize, column: usize) -> Option<usize> {
        if let Some(order) = self
            .0
            .as_deref()
            .filter(|order| order.columns.len() == count)
        {
            order.positions.get(column).copied()
        } else {
            (column < count).then_some(column)
        }
    }

    #[doc(hidden)]
    pub fn moved(&self, count: usize, from: usize, to: usize) -> Option<(usize, Self)> {
        if from >= count || to >= count || from == to {
            return None;
        }
        let mut order: Vec<_> = self.iter(count).collect();
        let column = order.remove(from);
        order.insert(to, column);
        let reordered = order.iter().copied().ne(0..count);
        Some((
            column,
            Self(reordered.then(|| {
                let mut positions = vec![0; count];
                for (visual, &logical) in order.iter().enumerate() {
                    positions[logical] = visual;
                }
                Arc::new(ColumnPermutation {
                    columns: order,
                    positions,
                })
            })),
        ))
    }
}

/// Manual width overrides use declaration indices. The common, unresized
/// case needs no allocation, even when a header is rebuilt each frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableColumnWidths(Option<Rc<[Option<u32>]>>);

impl From<Vec<Option<u32>>> for TableColumnWidths {
    fn from(values: Vec<Option<u32>>) -> Self {
        Self((!values.is_empty()).then(|| values.into()))
    }
}

impl AsRef<[Option<u32>]> for TableColumnWidths {
    fn as_ref(&self) -> &[Option<u32>] {
        self.0.as_deref().unwrap_or_default()
    }
}

impl TableColumnWidths {
    pub fn as_mut_slice(&mut self) -> &mut [Option<u32>] {
        self.0.as_mut().map(Rc::make_mut).unwrap_or_default()
    }

    pub fn shares_storage_with(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableHeader {
    /// Shared with earlier frames when only sorting or overrides change.
    pub columns: Rc<[Node]>,
    pub sort: Option<TableSort>,
    pub column_widths: TableColumnWidths,
}

pub fn resizable_table_column(table: &Node, column: usize) -> Option<&Node> {
    let definition = table.table_view().header.as_ref()?.columns.get(column)?;
    (table.boolean("resizable-columns", false) && definition.boolean("resizable", true))
        .then_some(definition)
}

#[doc(hidden)]
pub fn resize_table_column(widths: &Property<Vec<Option<u32>>>, column: usize, width: u32) -> bool {
    let mut next = widths.get(Vec::new);
    if next.get(column) == Some(&Some(width)) {
        return false;
    }
    if next.len() <= column {
        next.resize(column + 1, None);
    }
    next[column] = Some(width);
    widths.set(next);
    true
}

/// Validate a drag against both the originating scene and the current bindings.
#[doc(hidden)]
pub fn try_table_drag_available<E>(
    table: &Node,
    input: InputRoute<'_>,
    flag: impl FnOnce(&str) -> Result<bool, E>,
    column_resizable: impl FnOnce(usize) -> Result<bool, E>,
) -> Result<bool, E> {
    let (property, column) = match *input.event() {
        RoutedEvent::Control(ControlAction::ResizeColumn { column, .. }) => {
            if resizable_table_column(table, column).is_none() {
                return Ok(false);
            }
            ("resizable-columns", Some(column))
        }
        RoutedEvent::Control(ControlAction::ResizeRow { .. }) => ("resizable-rows", None),
        RoutedEvent::Control(ControlAction::MoveColumn { .. }) => ("movable-columns", None),
        RoutedEvent::Control(ControlAction::MoveRow { stamp, .. }) => {
            if table.model_stamp() != Some(stamp) {
                return Ok(false);
            }
            ("movable-rows", None)
        }
        _ => return Ok(true),
    };
    if !table.boolean(property, false) {
        return Ok(false);
    }
    input.try_available(|| {
        if !flag(property)? {
            return Ok(false);
        }
        column.map_or(Ok(true), column_resizable)
    })
}

#[doc(hidden)]
pub fn table_drag_available(
    table: &Node,
    input: InputRoute<'_>,
    flag: impl FnOnce(&str) -> bool,
    column_resizable: impl FnOnce(usize) -> bool,
) -> bool {
    try_table_drag_available(
        table,
        input,
        |name| Ok::<_, std::convert::Infallible>(flag(name)),
        |column| Ok(column_resizable(column)),
    )
    .unwrap_or_else(|error| match error {})
}

#[doc(hidden)]
pub enum TableHeaderAction {
    Sort(TableSort),
    MoveColumn {
        from: usize,
        to: usize,
    },
    ResizeColumn {
        column: usize,
        width: u32,
    },
    ResizeRow {
        row: usize,
        key: RowKey,
        height: u32,
    },
}

impl TableHeaderAction {
    /// Reject stale header actions before reading the row projection.
    pub fn try_prepare<M, E>(
        node: &Node,
        input: InputRoute<'_>,
        action: ControlAction,
        sort: impl FnOnce() -> Option<TableSort>,
        order: impl FnOnce() -> TableColumnOrder,
        rows: impl FnOnce() -> Result<TableRows<M>, E>,
    ) -> Result<Option<(Self, TableRows<M>)>, E> {
        let action = match action {
            ControlAction::SortColumn(column) => {
                let Some(sort) = node
                    .table_view()
                    .header
                    .as_ref()
                    .and_then(|header| header.next_sort_if_current(column, sort()))
                else {
                    return Ok(None);
                };
                Self::Sort(sort)
            }
            ControlAction::MoveColumn { from, to } => {
                if !node.table_column_move_is_current(from, to, &order()) {
                    return Ok(None);
                }
                Self::MoveColumn { from, to }
            }
            ControlAction::ResizeColumn { column, width } => Self::ResizeColumn { column, width },
            ControlAction::ResizeRow { row, key, height } => Self::ResizeRow { row, key, height },
            _ => return Ok(None),
        };
        let rows = rows()?;
        Ok(
            (input.is_current() && node.model_stamp() == Some(rows.positions().stamp()))
                .then_some((action, rows)),
        )
    }

    pub fn prepare<M>(
        node: &Node,
        input: InputRoute<'_>,
        action: ControlAction,
        sort: impl FnOnce() -> Option<TableSort>,
        order: impl FnOnce() -> TableColumnOrder,
        rows: impl FnOnce() -> TableRows<M>,
    ) -> Option<(Self, TableRows<M>)> {
        Self::try_prepare(node, input, action, sort, order, || {
            Ok::<_, std::convert::Infallible>(rows())
        })
        .unwrap_or_else(|error| match error {})
    }
}

impl TableHeader {
    /// Detach the column definitions only when editing a definition.
    pub fn columns_mut(&mut self) -> &mut [Node] {
        Rc::make_mut(&mut self.columns)
    }

    pub fn next_sort(&self, column: usize) -> Option<TableSort> {
        let definition = self.columns.get(column)?;
        definition.boolean("sortable", true).then_some(TableSort {
            column,
            descending: self
                .sort
                .is_some_and(|sort| sort.column == column && !sort.descending),
        })
    }

    /// Resolve a click using the sort indicator the user actually saw.
    #[doc(hidden)]
    pub fn next_sort_if_current(
        &self,
        column: usize,
        current: Option<TableSort>,
    ) -> Option<TableSort> {
        if self.sort != current {
            return None;
        }
        self.next_sort(column)
    }
}

impl Node {
    /// A column move uses visual positions from the originating scene.
    #[doc(hidden)]
    pub fn table_column_move_is_current(
        &self,
        from: usize,
        to: usize,
        current: &TableColumnOrder,
    ) -> bool {
        self.table_columns().order == *current
            && from != to
            && self
                .table_view()
                .header
                .as_ref()
                .is_some_and(|header| from < header.columns.len() && to < header.columns.len())
    }
}
