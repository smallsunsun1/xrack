use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl Instance {
    pub(super) fn select_view_key(&self, target: &str, key: i64) -> Result<()> {
        if key < 0 {
            return Ok(());
        }
        let (owner, view) = self.element_owner(target)?;
        if view.tree.is_some() {
            return owner.select_tree(view, xrack_runtime::TreeSelectionCommand::Key(key));
        }
        if view.table.is_some() {
            return owner.select_table_key(view, key);
        }
        if view
            .bindings
            .iter()
            .any(|binding| binding.input.id() == Prop::MULTI_SELECT)
        {
            return owner
                .programmatic_list_selection(view, xrack_runtime::ListSelectionCommand::Key(key));
        }
        let model = owner.view_model(view)?;
        let index = owner.index_for_business_key(view, &model, key)?;
        if index >= 0
            && owner.control_value(view, "current-key")? != Some(Value::Int(key))
            && owner.set_control_value(view, "current-key", Value::Int(key))?
        {
            owner.handler(view, "changed", &[Value::Int(index)])?;
        }
        Ok(())
    }

    pub(super) fn select_source(
        &self,
        target: &str,
        source: i64,
        column: Option<i64>,
    ) -> Result<()> {
        let Ok(source) = usize::try_from(source) else {
            return Ok(());
        };
        let (owner, view) = self.element_owner(target)?;
        if view.tree.is_some() {
            return owner.select_tree(view, xrack_runtime::TreeSelectionCommand::Source(source));
        }
        if view.table.is_some() {
            return owner.select_table_source(view, source, column);
        }
        if view
            .bindings
            .iter()
            .any(|binding| binding.input.id() == Prop::MULTI_SELECT)
        {
            return owner.programmatic_list_selection(
                view,
                xrack_runtime::ListSelectionCommand::Source(source),
            );
        }
        let model = owner.view_model(view)?;
        let Some(index) = xrack_runtime::try_prepare_source_selection(
            || Ok(model.visual_index(source)),
            || owner.list_selection_index(view, &model),
        )?
        else {
            return Ok(());
        };
        if let Some((property, value)) = owner.list_selection_value(view, &model, index)
            && owner.set_control_value(view, property, value)?
        {
            owner.handler(view, "changed", &[Value::Int(index)])?;
        }
        Ok(())
    }

    /// Retain errors for component methods that cannot return a Result.
    pub(super) fn apply_list_selection(
        &self,
        element: &Element,
        node: &Node,
        input: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        use xrack_runtime::{SelectionTarget, TableSelectionOptions};

        let model = OnceCell::new();
        let get_model = || -> Result<&crate::repeat::ViewModel> {
            if model.get().is_none() {
                let _ = model.set(self.view_model(element)?);
            }
            model
                .get()
                .ok_or_else(|| evaluation("list selection model is unavailable"))
        };
        let state = self.repeat_state(element);
        let Some(change) = state.list_selection.try_apply_control(
            node,
            input,
            || self.element_allows_routed_input(element, input),
            || {
                get_model()?
                    .selection_rows()
                    .ok_or_else(|| evaluation("list has no selection model"))
            },
            || {
                Ok(TableSelectionOptions {
                    target: SelectionTarget::Rows,
                    multiple: self.binding_value(element, "multi-select")?
                        == Some(Value::Bool(true)),
                    order: Default::default(),
                    drag_select: false,
                })
            },
            || self.list_selection_index(element, get_model()?),
        )?
        else {
            return Ok(false);
        };
        self.notify_list_selection(element, Some(node), get_model()?, change)
    }

    fn notify_list_selection(
        &self,
        element: &Element,
        node: Option<&Node>,
        model: &crate::repeat::ViewModel,
        change: xrack_runtime::TableSelectionChange,
    ) -> Result<bool> {
        use xrack_runtime::TableSelectionEvent;
        change.try_notify(false, |event| {
            match event {
                TableSelectionEvent::CurrentRowChanged(row) => {
                    if let Some((property, value)) =
                        self.list_selection_value(element, model, row as i64)
                    {
                        let updated = if let Some(node) = node {
                            self.update_control(element, node, property, value)?
                        } else {
                            self.set_control_value(element, property, value)?
                        };
                        if updated {
                            self.handler(element, "changed", &[Value::Int(row as i64)])?;
                        }
                    }
                }
                TableSelectionEvent::SelectionChanged(count) => {
                    self.handler(element, "selection-changed", &[Value::Int(count as i64)])?;
                }
                TableSelectionEvent::CurrentCellChanged => {}
            }
            Ok(())
        })
    }

    pub(crate) fn list_selection_info(&self, view: &Element, row: i64) -> Result<(i64, bool)> {
        let model = OnceCell::new();
        let read = || self.programmatic_list_model(view, &model);
        let state = self.repeat_state(view);
        xrack_runtime::TableSelection::try_list_info(
            Some(&state.list_selection),
            || Ok(Self::list_rows_or_empty(read()?)),
            || self.list_selection_index(view, read()?),
            || Ok(self.binding_value(view, "multi-select")? == Some(Value::Bool(true))),
            row,
        )
    }

    pub(super) fn selected_view_keys(&self, target: &str) -> Result<Value> {
        let (owner, view) = self.element_owner(target)?;
        if view.tree.is_some() {
            return owner.selected_tree_keys(view);
        }
        let field = view
            .row_key_field
            .clone()
            .ok_or_else(|| evaluation("missing row key field"))?;
        let state = owner.repeat_state(view);
        let read_keys =
            |rows: &xrack_runtime::TableRows<Model>, selection: &BTreeSet<_>| match rows.source() {
                Model::Records(records) => {
                    state
                        .selection_keys()
                        .keys_for_rows(records.model(), selection, move |row| {
                            crate::repeat::list_key(row, &field)
                        })
                }
                _ => Vec::new(),
            };
        let keys = if view.table.is_some() {
            let rows = owner.view_model(view)?.table_rows()?;
            let snapshot = owner.table_snapshot(view, &rows, state.table_state())?;
            read_keys(&rows, snapshot.keys())
        } else {
            let model = OnceCell::new();
            let read = || owner.programmatic_list_model(view, &model);
            xrack_runtime::TableSelection::try_list_selected_keys(
                Some(&state.list_selection),
                || Ok(Self::list_rows_or_empty(read()?)),
                || owner.list_selection_index(view, read()?),
                || owner.table_flag(view, "multi-select", false),
                read_keys,
            )?
        };
        Ok(Value::IntModel(keys.into()))
    }

    pub(super) fn replace_view_selection(&self, target: &str, keys: Value) -> Result<()> {
        let keys = match keys {
            Value::IntModel(model) => model.into_snapshot(),
            Value::IntList(keys) => keys,
            _ => return Err(evaluation("selection requires a list of int keys")),
        };
        let (owner, view) = self.element_owner(target)?;
        if view.tree.is_some() {
            return owner.replace_tree_selection(view, &keys);
        }
        let table = view.table.is_some();
        let field = view
            .row_key_field
            .clone()
            .ok_or_else(|| evaluation("missing row key field"))?;
        let model = OnceCell::new();
        let read = || owner.programmatic_list_model(view, &model);
        let state = owner.repeat_state(view);
        let selection = if table {
            &state.table_state().selection
        } else {
            &state.list_selection
        };
        if let Some(change) = selection.try_replace_list_keys(
            || Ok(Self::list_rows_or_empty(read()?)),
            || {
                if table {
                    owner.current_row(view)
                } else {
                    owner.list_selection_index(view, read()?)
                }
            },
            || {
                Ok(owner.table_flag(view, "multi-select", false)?
                    && (!table
                        || owner.table_selection_target(view)?
                            == xrack_runtime::SelectionTarget::Rows))
            },
            |rows| match rows.source() {
                Model::Records(records) => {
                    state
                        .selection_keys()
                        .resolve_keys(records.model(), &keys, move |row| {
                            crate::repeat::list_key(row, &field)
                        })
                }
                _ => None,
            },
        )? {
            if table {
                owner.notify_table_selection(view, state.table_state(), change, false)?;
            } else {
                owner.notify_list_selection(view, None, read()?, change)?;
            }
        }
        Ok(())
    }

    pub(crate) fn programmatic_list_selection(
        &self,
        view: &Element,
        command: xrack_runtime::ListSelectionCommand,
    ) -> Result<()> {
        let model = OnceCell::new();
        let read = || self.programmatic_list_model(view, &model);
        let state = self.repeat_state(view);
        if let Some(change) = state.list_selection.try_apply_list_command(
            command,
            || Ok(Self::list_rows_or_empty(read()?)),
            || self.list_selection_index(view, read()?),
            || Ok(self.binding_value(view, "multi-select")? == Some(Value::Bool(true))),
            |rows, key| self.business_key_source_index(view, rows.source(), key),
        )? {
            self.notify_list_selection(view, None, read()?, change)?;
        }
        Ok(())
    }

    fn programmatic_list_model<'a>(
        &self,
        view: &Element,
        model: &'a OnceCell<crate::repeat::ViewModel>,
    ) -> Result<&'a crate::repeat::ViewModel> {
        if model.get().is_none() {
            let _ = model.set(self.view_model(view)?);
        }
        model
            .get()
            .ok_or_else(|| evaluation("list selection model is unavailable"))
    }

    fn list_rows_or_empty(
        model: &crate::repeat::ViewModel,
    ) -> xrack_runtime::TableRows<crate::repeat::Model> {
        model.selection_rows().unwrap_or_else(|| {
            xrack_runtime::TableRows::from_source(Rc::new(crate::repeat::Model::Count(0)))
        })
    }
}
