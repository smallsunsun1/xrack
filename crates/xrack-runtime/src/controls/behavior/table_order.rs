//! Table order changes share validation, lazy reads, and notification order.
//! Bindings supply the storage and evaluate only the callbacks requested here.
use crate::{
    InputRoute, ListModel, Property, TableColumnOrder, TableRowOrder, TableRows, TableSort,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOrderAction {
    Sort(Option<TableSort>),
    MoveRow { from: i64, to: i64 },
    MoveColumn { from: i64, to: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOrderEvent {
    CurrentRow(usize),
    Sorted(TableSort),
    RowMoved { source: usize, from: i64, to: i64 },
    ColumnMoved { source: usize, to: usize },
}

pub struct TableOrder<'a> {
    pub rows: &'a TableRowOrder,
    pub sort: &'a Property<Option<TableSort>>,
    pub columns: &'a Property<TableColumnOrder>,
}

impl TableOrder<'_> {
    /// Complete the projection before touching a linked cursor. A handler may
    /// synchronously mutate the model, so the order holds no borrow across it.
    pub fn try_apply<M: ListModel, E>(
        &self,
        action: TableOrderAction,
        input: Option<InputRoute<'_>>,
        columns: impl FnOnce() -> Option<usize>,
        sortable: impl FnOnce(usize) -> Result<bool, E>,
        auto_sort: impl FnOnce() -> Result<bool, E>,
        rows: impl FnMut() -> Result<TableRows<M>, E>,
        current: impl FnMut() -> Result<i64, E>,
        mut notify: impl FnMut(TableOrderEvent) -> Result<(), E>,
    ) -> Result<bool, E> {
        use TableOrderEvent::*;
        let (cursor, event) = match action {
            TableOrderAction::Sort(next) => {
                let Some(cursor) = self
                    .rows
                    .try_sort_rows(self.sort, next, input, sortable, auto_sort, rows, current)?
                else {
                    return Ok(false);
                };
                (cursor, next.map(Sorted))
            }
            TableOrderAction::MoveRow { from, to } => {
                if auto_sort()? && self.sort.get(|| None).is_some() {
                    return Ok(false);
                }
                let Some((source, cursor)) = self
                    .rows
                    .try_move_visible_row(from, to, input, rows, current)?
                else {
                    return Ok(false);
                };
                (cursor, Some(RowMoved { source, from, to }))
            }
            TableOrderAction::MoveColumn { from, to } => {
                let (Some(count), Ok(from), Ok(to)) =
                    (columns(), usize::try_from(from), usize::try_from(to))
                else {
                    return Ok(false);
                };
                let order = self.columns.get(Default::default);
                let Some((source, next)) = order.moved(count, from, to) else {
                    return Ok(false);
                };
                if input.is_some_and(|route| !route.is_current()) {
                    return Ok(false);
                }
                self.columns.set(next);
                (None, Some(ColumnMoved { source, to }))
            }
        };
        if let Some(index) = cursor {
            notify(CurrentRow(index))?;
        }
        if let Some(event) = event {
            notify(event)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VecModel;
    use std::rc::Rc;

    #[test]
    fn order_events_follow_the_cursor_and_skip_irrelevant_reads() {
        use TableOrderAction::*;
        use TableOrderEvent::*;
        let rows = TableRowOrder::default();
        let model = Rc::new(VecModel::from(vec![1, 2, 3]));
        let sort = Property::default();
        let columns = Property::default();
        let order = TableOrder {
            rows: &rows,
            sort: &sort,
            columns: &columns,
        };
        let mut events = Vec::new();
        let mut change = |action| {
            order
                .try_apply(
                    action,
                    None,
                    || {
                        assert!(matches!(action, MoveColumn { .. }));
                        Some(3)
                    },
                    |_| {
                        assert!(matches!(action, Sort(_)));
                        Ok::<_, ()>(true)
                    },
                    || {
                        assert!(!matches!(action, MoveColumn { .. }));
                        Ok(false)
                    },
                    || {
                        assert!(matches!(action, MoveRow { .. }));
                        Ok(rows.rows(model.clone()))
                    },
                    || Ok(0),
                    |e| {
                        events.push(e);
                        Ok(())
                    },
                )
                .unwrap()
        };
        assert!(change(MoveColumn { from: 0, to: 2 }));
        assert!(!change(MoveColumn { from: -1, to: 1 }));
        assert!(change(MoveRow { from: 0, to: 2 }));
        let descending = TableSort {
            column: 0,
            descending: true,
        };
        assert!(change(Sort(Some(descending))));
        assert!(!change(Sort(Some(descending))));
        assert!(change(Sort(None)));
        assert_eq!(
            events,
            [
                ColumnMoved { source: 0, to: 2 },
                CurrentRow(2),
                RowMoved {
                    source: 0,
                    from: 0,
                    to: 2
                },
                Sorted(descending)
            ]
        );
    }
}
