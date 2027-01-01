//! Persistent selection, ordering, navigation and view state.

use super::ComponentParts;
use crate::{
    Generator, ItemKind, OperationKind, TableProjection, TokenStream, Type, element_key,
    field_access, format_ident, has_list_visibility, has_virtual_rows, ident,
    list_key_index_method, list_key_locator_method, list_multi_selection, list_renderer_field,
    list_replace_selection_method, list_rows_method, list_select_key_method,
    list_selected_index_method, list_selection_command_method, list_selection_field,
    list_selection_index_method, list_selection_key_method, list_selection_keys_method,
    model_binding, operand_type, picker_field, quote, repeat_field, rust_key, scene_children,
    source_selection_method, split_restore_method, split_save_method, split_state_field,
    stack_field, stack_navigate_method, stack_snapshot_method, table_columns,
    table_has_managed_columns, table_move_method, table_move_row_method, table_order_field,
    table_row_cache_field, table_row_height_method, table_row_heights_field, table_row_order_field,
    table_rows_model_method, table_selection_command_method, table_selection_field,
    table_selection_input_method, table_selection_method, table_selection_snapshot_method,
    table_sort_field, table_sort_method, table_widths_field, tree_command_method,
    tree_input_method, tree_projection_method, tree_replace_selection_method,
    tree_selection_info_method, tree_selection_keys_method, tree_selection_method,
    tree_snapshot_method, tree_state_field, view_count_method, view_index_method,
    visible_list_model,
};
use xrack_syntax::property::PropertyId as Prop;
impl<'a> Generator<'a> {
    pub(super) fn declare_tables(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        let mut selection_reads = TokenStream::new();
        let mut selection_writes = TokenStream::new();
        let mut sort_reads = TokenStream::new();
        let mut sort_writes = TokenStream::new();
        for &table in &self.tables {
            let key = element_key(table)?;
            let field = table_sort_field(key);
            let sort_table = table_sort_method(key);
            let column_value = quote!(__xr_sort.column as ::core::primitive::i64);
            let ascending = self.typed_event(table, "sort-ascending", &column_value)?;
            let descending = self.typed_event(table, "sort-descending", &column_value)?;
            let sortable = table_columns(table)
                .enumerate()
                .map(|(index, column)| {
                    let allowed = self.binding_value_or(column, "sortable", quote!(true))?;
                    Ok(quote!(#index => #allowed,))
                })
                .collect::<Result<TokenStream, String>>()?;
            let id = xrack_mlir::host_element_id(key, table.attr("id")?);
            if let Some(id) = id {
                sort_reads.extend(quote!(#id => self.__state.#field.get(|| None),));
                sort_writes.extend(quote!(#id => self.#sort_table(sort, None),));
            }

            let widths = table_widths_field(key);
            let selection = table_selection_field(key);
            let order = table_order_field(key);
            let column_order = self.table_column_order_value(table)?;
            let managed_columns = table_has_managed_columns(table);
            let move_column = table_move_method(key);
            let row_order = table_row_order_field(key);
            let move_row = table_move_row_method(key);
            let heights = table_row_heights_field(key);
            let set_height = table_row_height_method(key);
            let rows = self.table_rows_model(table)?;
            let model = quote!(&#rows);
            let source = self.view_source_model(table)?;
            let current_row = self.control_value(table, "current-row", Type::Int)?;
            let set_current_row = self.set_control(table, &quote!(__xr_next))?;
            let current_row_changed =
                self.typed_event(table, "current-row-changed", &quote!(__xr_next))?;
            let selection_snapshot = table_selection_snapshot_method(key);
            let select_table = table_selection_method(key);
            let select_command = table_selection_command_method(key);
            let select_input = table_selection_input_method(key);
            let notify_selection = format_ident!("__table_notify_selection_{}", rust_key(key));
            let target = self.binding_value_or(
                table,
                "selection-target",
                quote!(::xrack_runtime::SelectionTarget::Rows),
            )?;
            let multiple = self.binding_value_or(table, "multi-select", quote!(false))?;
            let drag_select = self.binding_value_or(table, "drag-select", quote!(false))?;
            let receiver = quote!(self);
            let projection = TableProjection::for_input(&receiver);
            let available =
                self.element_allows_routed_input(table, key == self.root_key, &projection)?;
            let selected = self.typed_event(
                table,
                "selection-changed",
                &quote!(count as ::core::primitive::i64),
            )?;
            let cell_changed = self.typed_event_values(
                table,
                "current-cell-changed",
                &[current_row.clone(), quote!(__xr_column)],
            )?;
            let has_cell_handler = !cell_changed.is_empty();
            let cell_changed = has_cell_handler.then(|| {
                quote! {
                    let __xr_column = self.#selection_snapshot().current_column_index();
                    #cell_changed
                }
            });
            if let Some(id) = id {
                selection_reads.extend(quote!(#id => Some(self.#selection_snapshot()),));
                selection_writes.extend(quote!(#id => self.#select_table(action),));
            }
            let column_count = table_columns(table).count();
            methods.extend(quote! {
                fn #selection_snapshot(&self) -> ::xrack_runtime::TableSelectionSnapshot {
                    let model = #model;
                    self.__state.#selection.snapshot_with(
                        model, #column_count, || #current_row, || #target, || #multiple,
                        || #column_order,
                    )
                }
                fn #select_table(&self, action: ::xrack_runtime::TableSelectionAction) -> ::core::primitive::bool {
                    self.#select_command(::xrack_runtime::TableSelectionCommand::Visual(action))
                }
                fn #select_command(&self, command: ::xrack_runtime::TableSelectionCommand) -> ::core::primitive::bool {
                    let Some(change) = self.__state.#selection.apply_command(
                        command, #column_count, || #rows, || #current_row,
                        || ::xrack_runtime::TableSelectionOptions {
                            target: #target,
                            multiple: #multiple,
                            order: #column_order,
                            drag_select: false,
                        },
                    ) else { return false; };
                    self.#notify_selection(change, true)
                }
                fn #select_input(
                    &self, node: &::xrack_runtime::Node, action: ::xrack_runtime::ControlAction, input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    let ::core::option::Option::Some(change) = self.__state.#selection.apply_control(
                        node, input, || #available, || #rows,
                        || ::xrack_runtime::TableSelectionOptions {
                            target: #target,
                            multiple: #multiple,
                            order: #column_order,
                            drag_select: matches!(action, ::xrack_runtime::ControlAction::TableSelection(
                                ::xrack_runtime::TableSelectionAction::DragRange { .. },
                            )) && (#drag_select),
                        },
                        || #current_row,
                    ) else { return false; };
                    self.#notify_selection(change, node.list_view().selection.is_some())
                }
                fn #notify_selection(
                    &self, change: ::xrack_runtime::TableSelectionChange, notify_cell: ::core::primitive::bool,
                ) -> ::core::primitive::bool {
                    use ::xrack_runtime::TableSelectionEvent;
                    change.notify(notify_cell && #has_cell_handler, |event| match event {
                        TableSelectionEvent::CurrentRowChanged(index) => {
                            let __xr_next = index as ::core::primitive::i64;
                            #set_current_row
                            #current_row_changed
                        }
                        TableSelectionEvent::CurrentCellChanged => { #cell_changed }
                        TableSelectionEvent::SelectionChanged(count) => { #selected }
                    })
                }
            });

            if let Some(field) = self.record_field_binding(table, "row-key-field")? {
                let field = field_access(field.split('.'));
                let keys = format_ident!("__list_keys_{}", rust_key(key));
                fields.extend(quote!(#keys: ::std::rc::Rc<::xrack_runtime::ListSelectionKeys>,));
                defaults.extend(quote!(#keys: ::core::default::Default::default(),));
                let lookup = list_key_index_method(key);
                let select_key = list_select_key_method(key);
                let selected_keys = list_selection_keys_method(key);
                let replace_keys = list_replace_selection_method(key);
                methods.extend(quote! {
                    fn #lookup(&self, key: ::core::primitive::i64) -> ::core::primitive::i64 {
                        let rows = #rows;
                        self.__state.#keys.find(rows.source(), key, |row| row #field)
                            .and_then(|index| rows.positions().visual_index(index))
                            .map_or(-1, |index| index as ::core::primitive::i64)
                    }
                    fn #select_key(&self, key: ::core::primitive::i64) {
                        let change = self.__state.#selection.try_apply_command_for(
                            #column_count,
                            || ::core::result::Result::Ok::<_, ::core::convert::Infallible>(#rows),
                            || ::core::result::Result::Ok(#current_row),
                            || ::core::result::Result::Ok(::xrack_runtime::TableSelectionOptions {
                                target: #target,
                                multiple: #multiple,
                                order: #column_order,
                                drag_select: false,
                            }),
                            |rows| {
                                let row = self.__state.#keys.find(rows.source(), key, |row| row #field)?;
                                ::core::option::Option::Some(::xrack_runtime::TableSelectionCommand::Source {
                                    row, column: ::core::option::Option::None,
                                })
                            },
                        ).unwrap_or_else(|error| match error {});
                        if let ::core::option::Option::Some(change) = change {
                            self.#notify_selection(change, true);
                        }
                    }
                    fn #selected_keys(&self) -> ::xrack_runtime::VecModel<::core::primitive::i64> {
                        let rows = #rows;
                        let snapshot = self.__state.#selection.snapshot_with(
                            &rows, #column_count, || #current_row, || #target, || #multiple,
                            || #column_order,
                        );
                        self.__state.#keys.keys_for_rows(rows.source(), snapshot.keys(), |row| row #field).into()
                    }
                    fn #replace_keys(&self, keys: ::xrack_runtime::VecModel<::core::primitive::i64>) {
                        let keys = keys.into_snapshot();
                        let change = self.__state.#selection.try_replace_list_keys(
                            || ::core::result::Result::Ok::<_, ::core::convert::Infallible>(#rows),
                            || ::core::result::Result::Ok(#current_row),
                            || ::core::result::Result::Ok((#multiple) && (#target) == ::xrack_runtime::SelectionTarget::Rows),
                            |rows| self.__state.#keys.resolve_keys(rows.source(), &keys, |row| row #field),
                        ).unwrap_or_else(|error| match error {});
                        if let ::core::option::Option::Some(change) = change {
                            self.#notify_selection(change, false);
                        }
                    }
                });
                if self.key_scroll_targets.contains(key) {
                    let locator = list_key_locator_method(key);
                    methods.extend(quote! {
                        fn #locator(&self) -> ::xrack_runtime::ListRowLocator {
                            let rows = ::std::rc::Rc::new(#rows);
                            ::xrack_runtime::ListRowLocator::new(rows.clone()).with_business_keys(
                                self.__state.#keys.clone(),
                                rows.source_model().clone(),
                                ::core::option::Option::Some(rows.positions().clone()),
                                |row| row #field,
                            )
                        }
                    });
                }
            }

            let auto_sort = table.require_item_kind() == Ok(ItemKind::StandardTableView)
                && table
                    .children_of(OperationKind::Bind)
                    .any(|bind| bind.property_id() == Some(Prop::AUTO_SORT));
            let auto_sort_enabled = self.binding_value_or(table, "auto-sort", quote!(false))?;
            let filter_field = self.record_field_binding(table, "filter-field")?;
            let visible_field = self.record_field_binding(table, "row-visible-field")?;
            let projected = auto_sort || filter_field.is_some() || visible_field.is_some();
            let standard = table.require_item_kind() == Ok(ItemKind::StandardTableView);
            if standard {
                let cache = table_row_cache_field(key);
                fields.extend(quote!(#cache: ::xrack_runtime::StandardTableRowCache,));
                defaults.extend(quote!(#cache: ::core::default::Default::default(),));
            }
            if standard || visible_field.is_some() {
                let binding = if standard {
                    self.standard_table(table)?.model
                } else {
                    self.list_template(table)?.1
                };
                let Some(Type::RecordList(record)) = operand_type(binding) else {
                    return Err("table row projection requires a record list".into());
                };
                let row_type = ident(&record);
                let rows = table_rows_model_method(key);
                let body = if projected {
                    let compare = if auto_sort {
                        self.standard_table(table)?.columns.iter()
                            .enumerate()
                            .map(|(index, definition)| {
                                let field = field_access(definition.field.split('.'));
                                quote!(#index => ::xrack_runtime::TableField::compare_cells(&left #field, &right #field),)
                            })
                            .collect::<TokenStream>()
                    } else {
                        TokenStream::new()
                    };
                    let sort = quote!(|| if #auto_sort_enabled { self.__state.#field.get(|| None) } else { None });
                    let compare = quote!(|column, left, right| match column { #compare _ => ::core::cmp::Ordering::Equal });
                    if let Some(visible) = visible_field {
                        let visible = field_access(visible.split('.'));
                        let filter = filter_field
                            .as_ref()
                            .map(|filter| {
                                let filter = field_access(filter.split('.'));
                                quote!(Some(|item: &#row_type| (item #filter).as_str()))
                            })
                            .unwrap_or_else(|| quote!(None));
                        let query = self.binding_value_or(
                            table,
                            "filter-text",
                            quote!(::std::string::String::new()),
                        )?;
                        quote! {
                            self.__state.#row_order.projected_rows_with_visibility(
                                || #source, #sort, #compare, #filter, || #query, Some(|item: &#row_type| item #visible),
                            )
                        }
                    } else if let Some(filter) = filter_field {
                        let filter = field_access(filter.split('.'));
                        let query = self.binding_value_or(
                            table,
                            "filter-text",
                            quote!(::std::string::String::new()),
                        )?;
                        quote! {
                            self.__state.#row_order.projected_rows(
                                || #source, #sort, #compare, Some(|item| (item #filter).as_str()), || #query,
                            )
                        }
                    } else {
                        quote!(self.__state.#row_order.sorted_rows(|| #source, #sort, #compare))
                    }
                } else {
                    quote!(self.__state.#row_order.rows(#source))
                };
                methods.extend(quote! {
                    fn #rows(&self) -> ::xrack_runtime::TableRows<::xrack_runtime::VecModel<#row_type>> {
                        #body
                    }
                });
            }
            let apply_order = format_ident!("__table_apply_order_{}", rust_key(key));
            let row_moved = self.typed_event_values(
                table,
                "row-moved",
                &[
                    quote!(__xr_row as ::core::primitive::i64),
                    quote!(from),
                    quote!(to),
                ],
            )?;
            let count = table_columns(table).count();
            let moved = self.typed_event_values(
                table,
                "column-moved",
                &[
                    quote!(__xr_column as ::core::primitive::i64),
                    quote!(__xr_visual as ::core::primitive::i64),
                ],
            )?;
            fields.extend(quote!(#field: ::xrack_runtime::Property<::core::option::Option<::xrack_runtime::TableSort>>,));
            fields.extend(quote!(#widths: ::xrack_runtime::Property<::std::vec::Vec<::core::option::Option<::core::primitive::u32>>>,));
            fields.extend(quote!(#selection: ::xrack_runtime::TableSelection,));
            fields.extend(quote!(#heights: ::xrack_runtime::RowHeightOverrides,));
            fields.extend(quote!(#row_order: ::xrack_runtime::TableRowOrder,));
            fields.extend(
                quote!(#order: ::xrack_runtime::Property<::xrack_runtime::TableColumnOrder>,),
            );
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            defaults.extend(quote!(#widths: ::core::default::Default::default(),));
            defaults.extend(quote!(#selection: ::core::default::Default::default(),));
            defaults.extend(quote!(#order: ::core::default::Default::default(),));
            defaults.extend(quote!(#heights: ::core::default::Default::default(),));
            defaults.extend(quote!(#row_order: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #apply_order(
                    &self,
                    action: ::xrack_runtime::TableOrderAction,
                    input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>,
                ) -> ::core::primitive::bool {
                    use ::xrack_runtime::TableOrderEvent;
                    ::xrack_runtime::TableOrder {
                        rows: &self.__state.#row_order,
                        sort: &self.__state.#field,
                        columns: &self.__state.#order,
                    }.try_apply::<_, ::core::convert::Infallible>(
                        action, input, || (!#managed_columns).then_some(#count),
                        |column| ::core::result::Result::Ok(match column { #sortable _ => false }),
                        || ::core::result::Result::Ok(#auto_sort_enabled),
                        || ::core::result::Result::Ok(#rows),
                        || ::core::result::Result::Ok(#current_row),
                        |event| {
                            match event {
                                TableOrderEvent::CurrentRow(index) => {
                                    let __xr_next = index as ::core::primitive::i64;
                                    #set_current_row
                                    #current_row_changed
                                }
                                TableOrderEvent::Sorted(__xr_sort) => {
                                    if __xr_sort.descending { #descending } else { #ascending }
                                }
                                TableOrderEvent::RowMoved { source: __xr_row, from, to } => { #row_moved }
                                TableOrderEvent::ColumnMoved { source: __xr_column, to: __xr_visual } => { #moved }
                            }
                            ::core::result::Result::Ok(())
                        },
                    ).unwrap_or_else(|error| match error {})
                }
                fn #sort_table(&self, sort: ::core::option::Option<::xrack_runtime::TableSort>, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> ::core::primitive::bool {
                    self.#apply_order(::xrack_runtime::TableOrderAction::Sort(sort), input)
                }
                fn #set_height(&self, row: ::core::primitive::i64, height: ::xrack_runtime::Length) -> ::core::primitive::bool {
                    self.__state.#heights.set_row(row, height, || #rows)
                }
                fn #move_column(&self, from: ::core::primitive::i64, to: ::core::primitive::i64, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> ::core::primitive::bool {
                    self.#apply_order(::xrack_runtime::TableOrderAction::MoveColumn { from, to }, input)
                }
                fn #move_row(&self, from: ::core::primitive::i64, to: ::core::primitive::i64, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> ::core::primitive::bool {
                    self.#apply_order(::xrack_runtime::TableOrderAction::MoveRow { from, to }, input)
                }
            });
        }
        if !selection_reads.is_empty() {
            methods.extend(quote! {
                pub fn table_selection(&self, id: &::core::primitive::str) -> ::core::option::Option<::xrack_runtime::TableSelectionSnapshot> {
                    match id { #selection_reads _ => None }
                }
                pub fn select_table(&mut self, id: &::core::primitive::str, action: ::xrack_runtime::TableSelectionAction) -> ::core::primitive::bool {
                    match id { #selection_writes _ => false }
                }
            });
        }
        if !sort_reads.is_empty() {
            methods.extend(quote! {
                pub fn table_sort(&self, id: &::core::primitive::str) -> ::core::option::Option<::xrack_runtime::TableSort> {
                    match id { #sort_reads _ => None }
                }
                pub fn set_table_sort(&mut self, id: &::core::primitive::str, sort: ::core::option::Option<::xrack_runtime::TableSort>) -> ::core::primitive::bool {
                    match id { #sort_writes _ => false }
                }
            });
        }

        Ok(())
    }
    pub(super) fn declare_splits_and_pickers(
        &self,
        parts: &mut ComponentParts,
    ) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        for (key, ty) in &self.picker_popups {
            let field = picker_field(key);
            let state = match ty {
                Type::Date => quote!(::xrack_runtime::DatePopupState),
                Type::Time => quote!(::xrack_runtime::TimePopupState),
                Type::Color => quote!(::xrack_runtime::ColorPopupState),
                Type::Font => quote!(::xrack_runtime::FontPopupState),
                _ => return Err("unsupported picker state".into()),
            };
            fields.extend(quote!(#field: #state,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
        }
        let mut split_saves = TokenStream::new();
        let mut split_restores = TokenStream::new();
        for key in &self.splits {
            let field = split_state_field(key);
            let element = self.elements[key];
            let save = split_save_method(key);
            let restore = split_restore_method(key);
            let panes = xrack_mlir::split_pane_names(element)?;
            let resized = self.typed_event_values(element, "resized", &[])?;
            let fixed_sizes = xrack_mlir::split_fill_slot(element)?.is_some();
            fields.extend(quote!(#field: ::xrack_runtime::SplitState,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #save(&self) -> ::std::string::String {
                    self.__state.#field.save(&[#(#panes),*], #fixed_sizes)
                }
                fn #restore(&self, state: &::core::primitive::str) -> ::core::primitive::bool {
                    let Some(changed) = self.__state.#field.restore(&[#(#panes),*], #fixed_sizes, state) else { return false; };
                    if changed { #resized }
                    true
                }
            });
            if let Some(id) = xrack_mlir::host_element_id(key, element.attr("id")?) {
                split_saves.extend(quote!(#id => Some(self.#save()),));
                split_restores.extend(quote!(#id => self.#restore(state),));
            }
        }
        if !split_saves.is_empty() {
            methods.extend(quote! {
                pub fn save_split_state(&self, id: &::core::primitive::str) -> ::core::option::Option<::std::string::String> {
                    match id { #split_saves _ => None }
                }
                pub fn restore_split_state(&mut self, id: &::core::primitive::str, state: &::core::primitive::str) -> ::core::primitive::bool {
                    match id { #split_restores _ => false }
                }
            });
        }

        Ok(())
    }
    pub(super) fn declare_trees(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        let mut tree_reads = TokenStream::new();
        let mut tree_writes = TokenStream::new();
        for (&key, definition) in &self.trees {
            let field = tree_state_field(key);
            let element = self.elements[key];
            let repeater = repeat_field(self.visuals.repeats[element_key(definition.row)?].index());
            let model = self.expr(
                definition
                    .repeat
                    .model
                    .defining_operation()
                    .ok_or("missing tree model definition")?,
            )?;
            let tree = self.tree_projection(
                element,
                &quote!(self.__state.__visuals.#repeater.resolve_model(|| #model)),
            )?;
            let snapshot = tree_snapshot_method(key);
            let project = tree_projection_method(key);
            let record = ident(&definition.record);
            let command = tree_command_method(key);
            let select = tree_selection_method(key);
            let selection_info = tree_selection_info_method(key);
            let selection_keys = tree_selection_keys_method(key);
            let replace_selection = tree_replace_selection_method(key);
            let input = tree_input_method(key);
            let notify = format_ident!("__tree_notify_{}", rust_key(key));
            let current = self.control_value(element, "current-key", Type::Int)?;
            let receiver = quote!(self);
            let projection = TableProjection::for_input(&receiver);
            let available =
                self.element_allows_routed_input(element, key == self.root_key, &projection)?;
            let multiple = self.binding_value_or(element, "multi-select", quote!(false))?;
            let set = self.set_control(element, &quote!(key))?;
            let changed = self.typed_event(element, "changed", &quote!(key))?;
            let expanded = self.typed_event(element, "expanded", &quote!(__xr_event_key))?;
            let collapsed = self.typed_event(element, "collapsed", &quote!(__xr_event_key))?;
            let selected = self.typed_event(
                element,
                "selection-changed",
                &quote!(__xr_count as ::core::primitive::i64),
            )?;
            fields.extend(quote!(#field: ::xrack_runtime::TreeState,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #project(&self) -> (
                    ::std::sync::Arc<::xrack_runtime::TreeSnapshot>,
                    ::std::rc::Rc<::xrack_runtime::VecModel<#record>>,
                ) {
                    #tree
                }
                fn #snapshot(&self) -> ::std::sync::Arc<::xrack_runtime::TreeSnapshot> {
                    self.#project().0
                }
                fn #selection_info(&self, query: ::core::option::Option<::xrack_runtime::TreeSelectionLookup>)
                    -> (::core::primitive::i64, ::core::primitive::bool) {
                    let tree = self.#snapshot();
                    self.__state.#field.selection_info(&tree, #multiple, #current, query)
                }
                fn #selection_keys(&self) -> ::xrack_runtime::VecModel<::core::primitive::i64> {
                    let tree = self.#snapshot();
                    let current = (!#multiple).then(|| #current);
                    self.__state.#field.selected_keys(&tree, current).into()
                }
                fn #replace_selection(&self, keys: ::xrack_runtime::VecModel<::core::primitive::i64>) {
                    if let ::core::option::Option::Some(change) = self.__state.#field.replace_selection(
                        &keys.into_snapshot(), || self.#snapshot(), || #multiple,
                    ) {
                        self.#notify(::xrack_runtime::TreeControlChange::Selection(change));
                    }
                }
                fn #select(&self, command: ::xrack_runtime::TreeSelectionCommand) -> bool {
                    let ::core::option::Option::Some(change) = self.__state.#field.apply_selection(
                        command, || self.#snapshot(), || #multiple, || #current,
                    ) else { return false; };
                    self.#notify(::xrack_runtime::TreeControlChange::Selection(change))
                }
                fn #input(&self, node: &::xrack_runtime::Node, input: ::xrack_runtime::InputRoute<'_>) -> bool {
                    match self.__state.#field.apply_control(
                        node, input, || #available, || #multiple, || self.#snapshot(), || #current,
                    ) {
                        ::core::option::Option::Some(change) => self.#notify(change),
                        ::core::option::Option::None => false,
                    }
                }
                fn #notify(&self, change: ::xrack_runtime::TreeControlChange) -> bool {
                    change.notify(|event| match event {
                        ::xrack_runtime::TreeControlEvent::CurrentKeyChanged(key) => { #set #changed }
                        ::xrack_runtime::TreeControlEvent::SelectionChanged(__xr_count) => { #selected }
                        ::xrack_runtime::TreeControlEvent::Expanded(__xr_event_key) => { #expanded }
                        ::xrack_runtime::TreeControlEvent::Collapsed(__xr_event_key) => { #collapsed }
                    })
                }
                fn #command(&self, command: ::xrack_runtime::TreeCommand) -> bool {
                    let Some((change, current)) = self.__state.#field.apply_command(
                        command, || self.#snapshot(), || #current,
                    ) else { return false; };
                    self.#notify(::xrack_runtime::TreeControlChange::Expansion { change, current })
                }
            });
            if let Some(id) = xrack_mlir::host_element_id(key, element.attr("id")?) {
                tree_reads.extend(quote!(#id => Some(self.#snapshot()),));
                tree_writes.extend(quote!(#id => self.#command(command),));
            }
        }
        if !tree_reads.is_empty() {
            methods.extend(quote! {
                pub fn tree_snapshot(&self, id: &str) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::TreeSnapshot>> {
                    match id { #tree_reads _ => None }
                }
                pub fn command_tree(&mut self, id: &str, command: ::xrack_runtime::TreeCommand) -> bool {
                    match id { #tree_writes _ => false }
                }
            });
        }

        Ok(())
    }
    pub(super) fn declare_stacks(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        let mut stack_reads = TokenStream::new();
        let mut stack_writes = TokenStream::new();
        for (&key, &view) in &self.stacks {
            let field = stack_field(key);
            let snapshot = stack_snapshot_method(key);
            let navigate = stack_navigate_method(key);
            let mut routes = Vec::new();
            let mut guards = TokenStream::new();
            let mut activated = TokenStream::new();
            let mut deactivated = TokenStream::new();
            let mut removed = TokenStream::new();
            for page in scene_children(view) {
                let route = page.attr("id")?;
                routes.push(route);
                if let Some(handler) = page
                    .children_of(OperationKind::Handler)
                    .find(|handler| handler.attr("name") == Ok("leave-requested"))
                {
                    let body = self.typed_event_values(
                        page,
                        "leave-requested",
                        &[quote!(__xr_destination.to_owned()), quote!(__xr_removing)],
                    )?;
                    let result = handler
                        .children_of(OperationKind::Return)
                        .next()
                        .ok_or("missing leave-requested result")?;
                    let result = self.handler_result(
                        handler,
                        result,
                        crate::ExpressionContext::new(&quote!(self)),
                    )?;
                    guards.extend(quote!(#route => { #body #result },));
                }
                for (event, arms) in [
                    ("activated", &mut activated),
                    ("deactivated", &mut deactivated),
                    ("removed", &mut removed),
                ] {
                    let body = self.typed_event_values(page, event, &[])?;
                    if !body.is_empty() {
                        arms.extend(quote!(#route => { #body },));
                    }
                }
            }
            let initial = view
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::INITIAL_PAGE))
                .map(|binding| self.visual_value(binding, &self.visuals))
                .transpose()?
                .unwrap_or_else(|| quote!(::std::string::String::new()));
            let changed = self.typed_event_values(
                view,
                "changed",
                &[quote!(__xr_current.to_owned()), quote!(__xr_depth)],
            )?;
            fields.extend(quote!(#field: ::xrack_runtime::StackState,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #snapshot(&self) -> ::std::sync::Arc<::xrack_runtime::StackSnapshot> {
                    self.__state.#field.snapshot(&[#(#routes),*], || #initial)
                }
                fn #navigate(&self, expected: ::core::option::Option<::core::primitive::u64>, action: ::xrack_runtime::StackNavigation<'_>, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> bool {
                    self.__state.#field.navigate_guarded(
                        &[#(#routes),*], || #initial, expected, action,
                        |__xr_route, __xr_destination, __xr_removing| {
                            if input.is_some_and(|input| !input.is_current()) { return false; }
                            let check = || match __xr_route { #guards _ => true };
                            let allowed = match input {
                                Some(input) => input.without_new_reads(check),
                                None => check(),
                            };
                            allowed && input.is_none_or(|input| input.is_current())
                        },
                        |__xr_change| __xr_change.notify(|event| match event {
                            ::xrack_runtime::StackEvent::Deactivated(__xr_route) => match __xr_route { #deactivated _ => {} },
                            ::xrack_runtime::StackEvent::Removed(__xr_route) => match __xr_route { #removed _ => {} },
                            ::xrack_runtime::StackEvent::Activated(__xr_route) => match __xr_route { #activated _ => {} },
                            ::xrack_runtime::StackEvent::Changed { current: __xr_current, depth: __xr_depth } => { #changed }
                        }),
                    )
                }
            });
            if let Some(id) = xrack_mlir::host_element_id(key, view.attr("id")?) {
                stack_reads.extend(quote!(#id => Some(self.#snapshot()),));
                stack_writes.extend(quote!(#id => self.#navigate(None, action, None),));
            }
        }
        if !stack_reads.is_empty() {
            methods.extend(quote! {
                pub fn stack_snapshot(&self, id: &str) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::StackSnapshot>> {
                    match id { #stack_reads _ => None }
                }
                pub fn navigate_stack(&mut self, id: &str, action: ::xrack_runtime::StackNavigation<'_>) -> bool {
                    match id { #stack_writes _ => false }
                }
            });
        }

        Ok(())
    }
    pub(super) fn declare_virtual_rows(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        for (&key, &view) in &self.elements {
            if !has_virtual_rows(view) {
                continue;
            }
            if matches!(
                view.require_item_kind(),
                Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
            ) {
                methods.extend(self.list_selection_methods(view)?);
            }
            if self.view_count_targets.contains(key) {
                let count = view_count_method(key);
                let count_body = self.view_count_body(view)?;
                methods.extend(quote! {
                    fn #count(&self, source: ::core::primitive::bool) -> ::core::primitive::i64 {
                        #count_body
                    }
                });
            }
            if self.list_selection_targets.contains(key) {
                let method = list_selected_index_method(key);
                let index = self.list_selection_index(view)?;
                let count = view_count_method(key);
                let resolve = if xrack_resources::visual::keyed_list(view) {
                    index
                } else {
                    quote!({
                        let index = #index;
                        if index < 0 { return -1; }
                        ::xrack_runtime::ListMetrics::effective_index(index, self.#count(false) as ::core::primitive::usize)
                    })
                };
                methods.extend(quote! {
                    fn #method(&self) -> ::core::primitive::i64 { #resolve }
                });
            }
            let lookup = view_index_method(key);
            let index_body = self.view_index_body(view)?;
            if matches!(
                view.require_item_kind(),
                Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
            ) && let Some(field) = self.record_field_binding(view, "row-key-field")?
            {
                let field = field_access(field.split('.'));
                let keys = format_ident!("__list_keys_{}", rust_key(key));
                let current_key = self.control_value(view, "current-key", Type::Int)?;
                let (model, source, visible, original) = if has_list_visibility(view) {
                    let projection = visible_list_model(key);
                    (
                        quote!(self.#projection()),
                        quote!(model.source()),
                        quote!(model.positions().visual_index(index)),
                        quote!(model.positions().source_index(index)),
                    )
                } else {
                    (
                        self.view_source_model(view)?,
                        quote!(&*model),
                        quote!(::core::option::Option::Some(index)),
                        quote!(::core::option::Option::Some(index)),
                    )
                };
                let index = list_selection_index_method(key);
                let key_at = list_selection_key_method(key);
                fields.extend(quote!(#keys: ::std::rc::Rc<::xrack_runtime::ListSelectionKeys>,));
                defaults.extend(quote!(#keys: ::core::default::Default::default(),));
                let selected_keys = list_selection_keys_method(key);
                let replace_selection = list_replace_selection_method(key);
                let selection = list_selection_field(key);
                let selection_rows = self.list_selection_rows(view)?;
                let multiple = self.binding_value_or(view, "multi-select", quote!(false))?;
                let sample_rows = quote! {
                    let rows = ::std::cell::OnceCell::new();
                    let __xr_model = || rows.get_or_init(|| #selection_rows);
                    let read = || ::core::result::Result::Ok::<_, ::core::convert::Infallible>(__xr_model().clone());
                    let current = || {
                        let rows = __xr_model();
                        let key = #current_key;
                        ::core::result::Result::Ok(self.__state.#keys.find(rows.source(), key, |row| row #field)
                            .and_then(|index| rows.positions().visual_index(index))
                            .map_or(-1, |index| index as ::core::primitive::i64))
                    };
                };
                let (selection_ref, replace) = if list_multi_selection(view) {
                    let notify = self.list_selection_notifier(view)?;
                    (
                        quote!(::core::option::Option::Some(&self.__state.#selection)),
                        quote! {
                            #sample_rows
                            let keys = keys.into_snapshot();
                            let change = self.__state.#selection.try_replace_list_keys(
                                read, current, || ::core::result::Result::Ok(#multiple),
                                |rows| self.__state.#keys.resolve_keys(rows.source(), &keys, |row| row #field),
                            ).unwrap_or_else(|error| match error {});
                            if let ::core::option::Option::Some(change) = change {
                                change.notify(false, #notify);
                            }
                        },
                    )
                } else {
                    (quote!(::core::option::Option::None), quote!(let _ = keys;))
                };
                methods.extend(quote! {
                    fn #selected_keys(&self) -> ::xrack_runtime::VecModel<::core::primitive::i64> {
                        #sample_rows
                        ::xrack_runtime::TableSelection::try_list_selected_keys(
                            #selection_ref, read, current, || ::core::result::Result::Ok(#multiple),
                            |rows, selection| self.__state.#keys.keys_for_rows(rows.source(), selection, |row| row #field),
                        ).unwrap_or_else(|error| match error {}).into()
                    }
                    fn #replace_selection(&self, keys: ::xrack_runtime::VecModel<::core::primitive::i64>) {
                        #replace
                    }
                });
                let find = list_key_index_method(key);
                let select = list_select_key_method(key);
                let set = self.set_control_property(view, "current-key", &quote!(key))?;
                let changed = self.typed_event(view, "changed", &quote!(index))?;
                let select_body = if list_multi_selection(view) {
                    let method = list_selection_command_method(key);
                    quote!(self.#method(::xrack_runtime::ListSelectionCommand::Key(key));)
                } else {
                    quote! {
                        let index = self.#find(key);
                        if index >= 0 && key != (#current_key) {
                            #set
                            #changed
                        }
                    }
                };
                if self.key_scroll_targets.contains(key) {
                    let locator = list_key_locator_method(key);
                    let (model, source, order) = if has_list_visibility(view) {
                        let projection = visible_list_model(key);
                        (
                            quote!(::std::rc::Rc::new(self.#projection())),
                            quote!(model.source_model().clone()),
                            quote!(Some(model.positions().clone())),
                        )
                    } else {
                        (model.clone(), quote!(model.clone()), quote!(None))
                    };
                    methods.extend(quote! {
                        fn #locator(&self) -> ::xrack_runtime::ListRowLocator {
                            let model = #model;
                            ::xrack_runtime::ListRowLocator::new(model.clone()).with_business_keys(
                                self.__state.#keys.clone(), #source, #order, |row| row #field,
                            )
                        }
                    });
                }
                methods.extend(quote! {
                    fn #find(&self, key: ::core::primitive::i64) -> ::core::primitive::i64 {
                        if key < 0 { return -1; }
                        let model = #model;
                        self.__state.#keys.find(#source, key, |row| row #field)
                            .and_then(|index| #visible)
                            .map_or(-1, |index| index as ::core::primitive::i64)
                    }
                    fn #select(&self, key: ::core::primitive::i64) {
                        #select_body
                    }
                    fn #index(&self) -> ::core::primitive::i64 {
                        self.#find(#current_key)
                    }
                    fn #key_at(&self, index: ::core::primitive::usize) -> ::core::option::Option<::core::primitive::i64> {
                        let model = #model;
                        let index = (#original)?;
                        self.__state.#keys.key_at(#source, index, |row| row #field)
                    }
                });
            }
            let select = source_selection_method(key);
            let selection_body = self.source_selection_body(view)?;
            methods.extend(quote! {
                fn #lookup(
                    &self, index: ::core::primitive::usize, direction: ::xrack_runtime::ViewIndex,
                ) -> ::core::option::Option<::core::primitive::usize> {
                    #index_body
                }

                fn #select(&self, source: ::core::primitive::i64, column: ::core::option::Option<::core::primitive::i64>) {
                    let Ok(source) = <::core::primitive::usize as ::core::convert::TryFrom<_>>::try_from(source)
                    else { return; };
                    #selection_body
                }
            });
            if has_list_visibility(view) {
                let (binding, source) = if view.require_item_kind()
                    == Ok(ItemKind::StandardListView)
                {
                    let binding = model_binding(view).ok_or("list visibility requires a model")?;
                    let model = self.visual_value(binding, &self.visuals)?;
                    (binding, quote!(::std::rc::Rc::new(#model)))
                } else {
                    let (row, repeat) = self.list_template(view)?;
                    let field = repeat_field(self.visuals.repeats[element_key(row)?].index());
                    let model = self.expr(self.operand(repeat, 0)?)?;
                    (
                        repeat,
                        quote!(self.__state.__visuals.#field.resolve_model(|| #model)),
                    )
                };
                let Some(Type::RecordList(record)) = operand_type(binding) else {
                    return Err("list visibility requires a record list".into());
                };
                let record = ident(&record);
                let path = self
                    .record_field_binding(view, "row-visible-field")?
                    .ok_or("missing list visibility field")?;
                let visible = field_access(path.split('.'));
                let model = visible_list_model(key);
                let order = format_ident!("__list_visibility_order_{}", rust_key(key));
                fields.extend(quote!(#order: ::xrack_runtime::TableRowOrder,));
                defaults.extend(quote!(#order: ::core::default::Default::default(),));
                methods.extend(quote! {
                    fn #model(&self) -> ::xrack_runtime::TableRows<::xrack_runtime::VecModel<#record>> {
                        self.__state.#order.visible_rows(|| #source, |item: &#record| item #visible)
                    }
                });
            }
            let field = list_renderer_field(key);
            let method = list_rows_method(key);
            let body = self.list_row_body(view)?;
            let rows = match view.require_item_kind()? {
                ItemKind::TableView => quote!(__window.indices()),
                ItemKind::StandardTableView => quote!(__window),
                _ => quote!(__window.scrolling),
            };
            fields.extend(quote!(#field: ::std::cell::OnceCell<::xrack_runtime::ListRowRenderer>,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #method(
                    &self,
                    __window: ::xrack_runtime::ViewRowWindow,
                    __xr_columns: &::xrack_runtime::TableColumnWindow,
                    __xr_scene: ::core::option::Option<&::xrack_runtime::Node>,
                ) -> ::std::vec::Vec<::xrack_runtime::Node> {
                    let __range = #rows;
                    #body
                }
            });
        }

        Ok(())
    }
}
