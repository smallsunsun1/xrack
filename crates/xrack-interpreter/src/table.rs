use crate::{
    repeat::{Model, RepeatState, ViewModel},
    *,
};
use std::cmp::Ordering;
use xrack_mlir::TableRead;
use xrack_runtime::ItemKind;
use xrack_runtime::{
    ControlAction, ListMetrics, Property, RecordValue, RowHeightOverrides, SelectionTarget,
    StandardTableRowCache, TableCellEditor, TableColumnOrder, TableColumnWindow, TableField,
    TableHeader, TableHeaderAction, TableOrderAction, TableRows, TableSelection,
    TableSelectionAction, TableSelectionChange, TableSelectionCommand, TableSelectionMethod,
    TableSelectionOptions, TableSelectionSnapshot, TableSort, VecModel,
};
use xrack_syntax::property::PropertyId as Prop;

pub(crate) struct Definition {
    pub(crate) model: Option<Expr>,
    pub(crate) columns: Rc<[StandardColumn]>,
    pub(crate) history: bool,
    pub(crate) paste: bool,
    pub(crate) filter_field: Option<Rc<[String]>>,
    pub(crate) row_header: Option<Rc<[String]>>,
}

pub(crate) struct StandardColumn {
    pub(crate) path: Box<[String]>,
    pub(crate) editor: Option<(TableCellEditor, Expr)>,
}

pub(crate) enum ClipboardText {
    Expression(Expr),
    Text(Option<Expr>),
}

#[derive(Default)]
pub(crate) struct State {
    sort: Property<Option<TableSort>>,
    widths: Property<Vec<Option<u32>>>,
    columns: Property<TableColumnOrder>,
    heights: RowHeightOverrides,
    row_cache: StandardTableRowCache,
    pub(crate) selection: TableSelection,
    pub(crate) history: xrack_runtime::TableEditHistory<RecordValue>,
    pub(crate) string_history: xrack_runtime::TableEditHistory<String>,
}

impl State {
    pub(crate) fn column_order(&self) -> TableColumnOrder {
        self.columns.get(Default::default)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Command {
    SetHeight,
    Undo,
    Redo,
    MoveRow,
    MoveColumn,
    Sort,
    ClearSort,
    Select(TableSelectionMethod),
}

impl Command {
    pub(crate) fn parse(kind: xrack_mlir::OperationKind, method: &str) -> Option<Self> {
        use xrack_mlir::OperationKind;
        match kind {
            OperationKind::SetRowHeight => return Some(Self::SetHeight),
            OperationKind::MoveRow => return Some(Self::MoveRow),
            OperationKind::MoveColumn => return Some(Self::MoveColumn),
            _ => {}
        }
        Some(match method {
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "sort-by" => Self::Sort,
            "clear-sort" => Self::ClearSort,
            _ => Self::Select(TableSelectionMethod::parse(method)?),
        })
    }
}

impl Element {
    fn has_managed_columns(&self) -> bool {
        self.table_columns().any(|column| {
            column
                .bindings
                .iter()
                .any(|binding| binding.input.id() == Prop::COLUMN_RANK)
        })
    }

    pub(crate) fn table_columns(&self) -> impl Iterator<Item = &Element> {
        self.children
            .iter()
            .filter(|column| matches!(column.visual, Visual::Builtin(ItemKind::TableColumn)))
    }

    #[expect(
        clippy::expect_used,
        reason = "table callers resolve a table view before accessing its definition"
    )]
    pub(crate) fn table_definition(&self) -> &Definition {
        self.table.as_ref().expect("table definition")
    }
}

pub(crate) fn field_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(value)) => value.cell_text(),
        Some(Value::Int(value)) => value.cell_text(),
        Some(Value::Float(value)) => value.cell_text(),
        Some(Value::Bool(value)) => value.cell_text(),
        Some(Value::Time(value)) => value.cell_text(),
        Some(Value::Date(value)) => value.cell_text(),
        Some(Value::CheckState(value)) => format!("{value:?}"),
        _ => String::new(),
    }
}

pub(crate) fn matches_field_text(value: Option<&Value>, text: &str) -> bool {
    match value {
        Some(Value::String(value)) => value.matches_cell_text(text),
        Some(Value::Int(value)) => value.matches_cell_text(text),
        Some(Value::Float(value)) => value.matches_cell_text(text),
        Some(Value::Bool(value)) => value.matches_cell_text(text),
        Some(Value::Time(value)) => value.matches_cell_text(text),
        Some(Value::Date(value)) => value.matches_cell_text(text),
        _ => false,
    }
}

fn compare_fields(left: Option<&Value>, right: Option<&Value>) -> Ordering {
    match (left, right) {
        (Some(Value::String(a)), Some(Value::String(b))) => a.compare_cells(b),
        (Some(Value::Int(a)), Some(Value::Int(b))) => a.compare_cells(b),
        (Some(Value::Float(a)), Some(Value::Float(b))) => a.compare_cells(b),
        (Some(Value::Bool(a)), Some(Value::Bool(b))) => a.compare_cells(b),
        (Some(Value::Date(a)), Some(Value::Date(b))) => a.compare_cells(b),
        (Some(Value::Time(a)), Some(Value::Time(b))) => a.compare_cells(b),
        _ => Ordering::Equal,
    }
}

fn filter_text(path: Rc<[String]>) -> impl Fn(&RecordValue) -> &str + Clone {
    move |row| match row.field_path(&path) {
        Some(Value::String(value)) => value.as_str(),
        _ => "",
    }
}

fn index(value: i64) -> Option<usize> {
    usize::try_from(value).ok()
}

impl Instance {
    /// Read the current selection of a table in this component.
    pub fn table_selection(&self, id: &str) -> Result<TableSelectionSnapshot> {
        let view = self.host_element(id, |view| view.table.is_some())?;
        let rows = self.view_model(view)?.table_rows()?;
        let state = self.repeat_state(view);
        self.table_snapshot(view, &rows, state.table_state())
    }

    /// Apply a host selection command using the same path as a DSL command.
    pub fn select_table(&mut self, id: &str, action: TableSelectionAction) -> Result<bool> {
        let view = self.host_element(id, |view| view.table.is_some())?;
        self.apply_table_selection(view, TableSelectionCommand::Visual(action))
    }

    /// Read the active sort indicator of a table in this component.
    pub fn table_sort(&self, id: &str) -> Result<Option<TableSort>> {
        let view = self.host_element(id, |view| view.table.is_some())?;
        Ok(self.repeat_state(view).table_state().sort.get(|| None))
    }

    /// Set or clear a table sort using the same path as a DSL command.
    pub fn set_table_sort(&mut self, id: &str, sort: Option<TableSort>) -> Result<bool> {
        let view = self.host_element(id, |view| view.table.is_some())?;
        self.apply_order(view, TableOrderAction::Sort(sort), None)
    }

    pub(crate) fn project_table(
        &self,
        view: &Element,
        state: &RepeatState,
    ) -> Result<(TableRows<VecModel<RecordValue>>, Rc<Model>)> {
        let definition = view.table_definition();
        let columns = definition.columns.clone();
        state.row_order.try_project_model(
            || {
                let source = self.view_source_model(view)?;
                source
                    .filter(|source| matches!(source.as_ref(), Model::Records(_)))
                    .ok_or_else(|| Error::Invalid("expected a record table model".into()))
            },
            |source| {
                let Model::Records(records) = source.as_ref() else {
                    unreachable!("validated record table model");
                };
                Rc::new(records.model().clone())
            },
            || {
                if definition.model.is_some() && self.table_flag(view, "auto-sort", false)? {
                    Ok(state.table_state().sort.get(|| None))
                } else {
                    Ok(None)
                }
            },
            move |column, left, right| {
                let Some(column) = columns.get(column) else {
                    return Ordering::Equal;
                };
                compare_fields(
                    left.field_path(&column.path),
                    right.field_path(&column.path),
                )
            },
            definition.filter_field.clone().map(filter_text),
            || match self.binding_value(view, "filter-text")? {
                Some(Value::String(text)) => Ok(text),
                _ => Ok(String::new()),
            },
            view.visible_field.clone().map(|path| {
                move |row: &RecordValue| row.field_path(&path) == Some(&Value::Bool(true))
            }),
        )
    }

    pub(crate) fn table_column_order(&self, view: &Element) -> Result<TableColumnOrder> {
        if !view.has_managed_columns() {
            return Ok(self.repeat_state(view).table_state().column_order());
        }
        let ranks = view
            .table_columns()
            .map(|column| {
                Ok(match self.binding_value(column, "__column-rank")? {
                    Some(Value::Int(rank)) => rank,
                    _ => -1,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(TableColumnOrder::from_ranks(&ranks))
    }

    pub(crate) fn render_table(
        &self,
        view: &Element,
        model: &ViewModel,
        state: &RepeatState,
        node: &mut Node,
    ) -> Result<()> {
        let rows = model.table_rows()?;
        if rows.positions().projected() {
            node.write_input("movable-rows", false);
        }
        if view.table_definition().model.is_some() {
            node.write_input("__standard-table", true);
            node.write_default_input("follow-current", || true);
        }
        node.table_view_mut().header = Some(TableHeader {
            columns: view
                .table_columns()
                .map(|column| self.render_element(column).map(Node::into_shared))
                .collect::<Result<_>>()?,
            sort: state.table_state().sort.get(|| None),
            column_widths: state.table_state().widths.get(Vec::new).into(),
        });
        node.set_table_column_order(&self.table_column_order(view)?);
        node.list_view_mut().row_heights = state.table_state().heights.snapshot_over(
            &rows,
            ListMetrics::row_height(node),
            node.list_view_mut().row_heights.take(),
        );
        state.table_state().selection.populate_scene(node, &rows);
        Ok(())
    }

    pub(crate) fn standard_table_rows(
        &self,
        view: &Element,
        range: xrack_runtime::ViewRowWindow,
        window: &TableColumnWindow,
        stamp: Option<(u64, u64)>,
    ) -> Result<Vec<Node>> {
        let definition = view.table_definition();
        let columns = &definition.columns;
        let header = definition.row_header.as_deref();
        let state = self.repeat_state(view);
        state.table_state().row_cache.try_render(
            || {
                self.view_model(view)?
                    .projected
                    .ok_or_else(|| Error::Invalid("standard table needs records".into()))
            },
            range,
            window,
            stamp,
            columns.len(),
            |record| header.map(|path| field_text(record.field_path(path))),
            |record, column| field_text(record.field_path(&columns[column].path)),
            |index| self.standard_column_editor(&columns[index]),
        )
    }

    pub(crate) fn standard_column_editor(
        &self,
        column: &StandardColumn,
    ) -> Result<Option<TableCellEditor>> {
        let Some((editor, enabled)) = &column.editor else {
            return Ok(None);
        };
        Ok((self.evaluate(enabled, &[])? == Value::Bool(true)).then_some(*editor))
    }

    pub(crate) fn table_flag(&self, element: &Element, name: &str, default: bool) -> Result<bool> {
        Ok(match self.binding_value(element, name)? {
            Some(Value::Bool(value)) => value,
            _ => default,
        })
    }

    pub(crate) fn current_row(&self, view: &Element) -> Result<i64> {
        Ok(match self.control_value(view, "current-row")? {
            Some(Value::Int(value)) => value,
            _ => -1,
        })
    }

    fn update_current_row(&self, view: &Element, row: usize) -> Result<()> {
        let value = Value::Int(row as i64);
        self.set_control_value(view, "current-row", value.clone())?;
        self.handler(view, "current-row-changed", &[value])?;
        Ok(())
    }

    pub(crate) fn table_selection_target(&self, view: &Element) -> Result<SelectionTarget> {
        Ok(match self.binding_value(view, "selection-target")? {
            Some(Value::SelectionTarget(target)) => target,
            _ => SelectionTarget::Rows,
        })
    }

    pub(crate) fn table_snapshot(
        &self,
        view: &Element,
        model: &TableRows<Model>,
        state: &State,
    ) -> Result<TableSelectionSnapshot> {
        let order = self.table_column_order(view)?;
        state.selection.try_snapshot_with(
            model,
            view.table_columns().count(),
            || self.current_row(view),
            || self.table_selection_target(view),
            || self.table_flag(view, "multi-select", false),
            || order,
        )
    }

    fn apply_table_selection(
        &self,
        view: &Element,
        command: TableSelectionCommand,
    ) -> Result<bool> {
        self.apply_table_selection_for(view, |_| Some(command))
    }

    fn apply_table_selection_for(
        &self,
        view: &Element,
        command: impl FnOnce(&TableRows<Model>) -> Option<TableSelectionCommand>,
    ) -> Result<bool> {
        let state = self.repeat_state(view);
        let state = state.table_state();
        let Some(change) = state.selection.try_apply_command_for(
            view.table_columns().count(),
            || self.view_model(view)?.table_rows(),
            || self.current_row(view),
            || {
                Ok(TableSelectionOptions {
                    target: self.table_selection_target(view)?,
                    multiple: self.table_flag(view, "multi-select", false)?,
                    order: self.table_column_order(view)?,
                    drag_select: false,
                })
            },
            command,
        )?
        else {
            return Ok(false);
        };
        self.notify_table_selection(view, state, change, true)
    }

    pub(crate) fn notify_table_selection(
        &self,
        view: &Element,
        state: &State,
        change: TableSelectionChange,
        notify_cell: bool,
    ) -> Result<bool> {
        use xrack_runtime::TableSelectionEvent;

        let notify_cell = notify_cell
            && view
                .handlers
                .get("current-cell-changed")
                .is_some_and(|handler| !handler.body.is_empty());
        change.try_notify(notify_cell, |event| match event {
            TableSelectionEvent::CurrentRowChanged(row) => self.update_current_row(view, row),
            TableSelectionEvent::CurrentCellChanged => {
                let column = self
                    .table_snapshot(view, &self.view_model(view)?.table_rows()?, state)?
                    .current_column_index();
                self.handler(
                    view,
                    "current-cell-changed",
                    &[Value::Int(self.current_row(view)?), Value::Int(column)],
                )
                .map(|_| ())
            }
            TableSelectionEvent::SelectionChanged(count) => self
                .handler(view, "selection-changed", &[Value::Int(count as i64)])
                .map(|_| ()),
        })
    }

    pub(crate) fn select_table_source(
        &self,
        view: &Element,
        row: usize,
        column: Option<i64>,
    ) -> Result<()> {
        let column = match column {
            Some(column) => {
                let Some(column) = index(column) else {
                    return Ok(());
                };
                Some(column)
            }
            None => None,
        };
        self.apply_table_selection(view, TableSelectionCommand::Source { row, column })?;
        Ok(())
    }

    pub(crate) fn select_table_key(&self, view: &Element, key: i64) -> Result<()> {
        self.apply_table_selection_for(view, |rows| {
            let row = self.business_key_source_index(view, rows.source(), key)?;
            Some(TableSelectionCommand::Source { row, column: None })
        })?;
        Ok(())
    }

    fn apply_order(
        &self,
        view: &Element,
        action: TableOrderAction,
        input: Option<xrack_runtime::InputRoute<'_>>,
    ) -> Result<bool> {
        use xrack_runtime::TableOrderEvent::*;
        let repeat = self.repeat_state(view);
        let state = repeat.table_state();
        xrack_runtime::TableOrder {
            rows: &repeat.row_order,
            sort: &state.sort,
            columns: &state.columns,
        }
        .try_apply(
            action,
            input,
            || (!view.has_managed_columns()).then(|| view.table_columns().count()),
            |column| match view.table_columns().nth(column) {
                Some(column) => self.table_flag(column, "sortable", true),
                None => Ok(false),
            },
            || {
                Ok(view.table_definition().model.is_some()
                    && self.table_flag(view, "auto-sort", false)?)
            },
            || self.view_model(view)?.table_rows(),
            || self.current_row(view),
            |event| {
                match event {
                    CurrentRow(row) => self.update_current_row(view, row)?,
                    Sorted(sort) => {
                        let name = if sort.descending {
                            "sort-descending"
                        } else {
                            "sort-ascending"
                        };
                        self.handler(view, name, &[Value::Int(sort.column as i64)])?;
                    }
                    RowMoved { source, from, to } => {
                        self.handler(
                            view,
                            "row-moved",
                            &[Value::Int(source as i64), Value::Int(from), Value::Int(to)],
                        )?;
                    }
                    ColumnMoved { source, to } => {
                        self.handler(
                            view,
                            "column-moved",
                            &[Value::Int(source as i64), Value::Int(to as i64)],
                        )?;
                    }
                }
                Ok(())
            },
        )
    }

    pub(crate) fn table_read(&self, key: &str, read: TableRead) -> Result<Value> {
        let (owner, view) = self.element_owner(key)?;
        if view.table.is_none() {
            let (count, _) = if view.tree.is_some() {
                owner.tree_selection_info(view, None)?
            } else {
                owner.list_selection_info(view, -1)?
            };
            return match read {
                TableRead::SelectionCount => Ok(count.into()),
                TableRead::HasSelection => Ok((count != 0).into()),
                _ => Err(Error::Invalid("unsupported row selection query".into())),
            };
        }
        let state = owner.repeat_state(view);
        let sort = || state.table_state().sort.get(|| None);
        let snapshot = || {
            let model = owner.view_model(view)?.table_rows()?;
            owner.table_snapshot(view, &model, state.table_state())
        };
        Ok(match read {
            TableRead::History { redo } => owner.can_replay_table(view, redo)?.into(),
            TableRead::SortColumn => TableSort::column_index(sort()).into(),
            TableRead::SortDescending => TableSort::is_descending(sort()).into(),
            TableRead::CurrentColumn => snapshot()?.current_column_index().into(),
            TableRead::SelectionCount => snapshot()?.selection_count().into(),
            TableRead::HasSelection => (!snapshot()?.is_empty()).into(),
            TableRead::SelectionActive => (state.table_state().selection.dragging()
                || snapshot()?.drag_range().is_some())
            .into(),
            TableRead::SelectionDragging => state.table_state().selection.dragging().into(),
        })
    }

    pub(crate) fn table_command(
        &self,
        target: &str,
        command: Command,
        args: &[Value],
    ) -> Result<()> {
        let (owner, view) = self.element_owner(target)?;
        use Command::*;
        use Value::Int;
        match (command, args) {
            (Undo | Redo, []) => {
                owner.replay_table(view, matches!(command, Redo))?;
                return Ok(());
            }
            (SetHeight, [Int(row), Value::Length(height)]) => {
                owner.repeat_state(view).table_state().heights.try_set_row(
                    *row,
                    *height,
                    || owner.view_model(view)?.table_rows(),
                )?;
                return Ok(());
            }
            (MoveRow, [Int(from), Int(to)]) => {
                owner.apply_order(
                    view,
                    TableOrderAction::MoveRow {
                        from: *from,
                        to: *to,
                    },
                    None,
                )?;
                return Ok(());
            }
            (MoveColumn, [Int(from), Int(to)]) => {
                owner.apply_order(
                    view,
                    TableOrderAction::MoveColumn {
                        from: *from,
                        to: *to,
                    },
                    None,
                )?;
                return Ok(());
            }
            (Sort, [Int(column), Value::Bool(descending)]) => {
                if let Some(sort) = TableSort::from_index(*column, *descending) {
                    owner.apply_order(view, TableOrderAction::Sort(Some(sort)), None)?;
                }
                return Ok(());
            }
            (ClearSort, []) => {
                owner.apply_order(view, TableOrderAction::Sort(None), None)?;
                return Ok(());
            }
            (Select(method), args) => {
                let indices = args
                    .iter()
                    .map(|arg| match arg {
                        Int(value) => Ok(*value),
                        _ => Err(Error::Invalid("invalid table selection operand".into())),
                    })
                    .collect::<Result<Vec<_>>>()?;
                if let Some(action) = method.action(&indices) {
                    if view.table.is_some() {
                        owner.apply_table_selection(view, TableSelectionCommand::Visual(action))?;
                    } else if view.tree.is_some() {
                        owner.select_tree(
                            view,
                            xrack_runtime::TreeSelectionCommand::Visual(action),
                        )?;
                    } else {
                        owner.programmatic_list_selection(
                            view,
                            xrack_runtime::ListSelectionCommand::Visual(action),
                        )?;
                    }
                }
            }
            _ => return Err(Error::Invalid("invalid table command operands".into())),
        }
        Ok(())
    }

    pub(crate) fn copy_table(
        &self,
        view: &Element,
        node: &Node,
        columns: &[usize],
        input: xrack_runtime::InputRoute<'_>,
    ) -> Result<Option<String>> {
        if !node.boolean("copyable", false) {
            return Ok(None);
        }
        let rows = || {
            self.table_action_view_model(view, "copyable", &node.table_columns().order, input)?
                .map(|model| model.table_rows())
                .transpose()
        };
        if view.table_definition().model.is_some() {
            let fields = &view.table_definition().columns;
            return xrack_runtime::try_copy_table_text_while_current(
                node,
                columns,
                || input.is_current(),
                rows,
                |_, column, _, item| {
                    let Value::Record(record) = item else {
                        return Ok(None);
                    };
                    Ok(fields
                        .get(column)
                        .map(|field| field_text(record.field_path(&field.path))))
                },
            );
        }
        let template = view
            .view_template()
            .ok_or_else(|| Error::Invalid("missing table row template".into()))?;
        let mut sampled = None::<(usize, Instance)>;
        xrack_runtime::try_copy_table_text_while_current(
            node,
            columns,
            || input.is_current(),
            rows,
            |source, column, key, item| {
                let Some(cell) = template.children.get(column) else {
                    return Ok(None);
                };
                let Some(text) = &cell.clipboard_text else {
                    return Ok(None);
                };
                if sampled.as_ref().is_none_or(|(index, _)| *index != source) {
                    sampled = Some((
                        source,
                        self.sample_table_row(template, source, key, item.clone())?,
                    ));
                }
                let row = &sampled
                    .as_ref()
                    .ok_or_else(|| Error::Evaluation("failed to sample table row".into()))?
                    .1;
                if !row.element_shown(template)? || !row.element_shown(cell)? {
                    return Ok(None);
                }
                let value = match text {
                    ClipboardText::Expression(expression) => Some(row.evaluate(expression, &[])?),
                    ClipboardText::Text(base) => {
                        if let Some(cases) = cell.state_bindings.get("text")
                            && let Some(value) = row.state_value(cases)?
                        {
                            Some(value)
                        } else {
                            base.as_ref()
                                .map(|base| row.evaluate(base, &[]))
                                .transpose()?
                        }
                    }
                };
                Ok(Some(field_text(value.as_ref())))
            },
        )
    }

    pub(crate) fn table_control(
        &self,
        view: &Element,
        node: &Node,
        action: ControlAction,
        input: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        let state = self.repeat_state(view);
        if matches!(
            action,
            ControlAction::Select(_) | ControlAction::TableSelection(_)
        ) {
            let state = state.table_state();
            let change = state.selection.try_apply_control(
                node,
                input,
                || self.element_allows_routed_input(view, input),
                || self.view_model(view)?.table_rows(),
                || {
                    Ok(TableSelectionOptions {
                        target: self.table_selection_target(view)?,
                        multiple: self.table_flag(view, "multi-select", false)?,
                        order: self.table_column_order(view)?,
                        drag_select: matches!(
                            action,
                            ControlAction::TableSelection(TableSelectionAction::DragRange { .. })
                        ) && self.table_flag(view, "drag-select", false)?,
                    })
                },
                || self.current_row(view),
            )?;
            return match change {
                Some(change) => self.notify_table_selection(
                    view,
                    state,
                    change,
                    node.list_view().selection.is_some(),
                ),
                None => Ok(false),
            };
        }
        if !xrack_runtime::try_table_drag_available(
            node,
            input,
            |name| self.table_flag(view, name, false),
            |column| match view.table_columns().nth(column) {
                Some(column) => self.table_flag(column, "resizable", true),
                None => Ok(false),
            },
        )? {
            return Ok(false);
        }
        if let ControlAction::MoveRow { from, to, .. } = action {
            return self.apply_order(
                view,
                TableOrderAction::MoveRow {
                    from: from as i64,
                    to: to as i64,
                },
                Some(input),
            );
        }
        let state = state.table_state();
        let order = self.table_column_order(view)?;
        let Some((action, rows)) = TableHeaderAction::try_prepare(
            node,
            input,
            action,
            || state.sort.get(|| None),
            || order,
            || self.view_model(view)?.table_rows(),
        )?
        else {
            return Ok(false);
        };
        match action {
            TableHeaderAction::ResizeRow { row, key, height } => {
                Ok(state.heights.set(&rows, row, Some(key), f64::from(height)))
            }
            TableHeaderAction::ResizeColumn { column, width } => Ok(
                xrack_runtime::resize_table_column(&state.widths, column, width),
            ),
            TableHeaderAction::MoveColumn { from, to } => self.apply_order(
                view,
                TableOrderAction::MoveColumn {
                    from: from as i64,
                    to: to as i64,
                },
                Some(input),
            ),
            TableHeaderAction::Sort(sort) => {
                self.apply_order(view, TableOrderAction::Sort(Some(sort)), Some(input))
            }
        }
    }
}
