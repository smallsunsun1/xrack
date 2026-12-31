use super::*;

impl<'a> Generator<'a> {
    pub(super) fn list_selection_index(
        &self,
        view: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        if xrack_resources::visual::keyed_list(view) {
            let method = list_selection_index_method(element_key(view)?);
            Ok(quote!(self.#method()))
        } else {
            self.control_value(view, "current-index", Type::Int)
        }
    }

    pub(super) fn list_selection_value(
        &self,
        view: OperationRef<'a>,
        index: &TokenStream,
    ) -> Result<Option<TokenStream>, String> {
        if xrack_resources::visual::keyed_list(view) {
            let method = list_selection_key_method(element_key(view)?);
            Ok(Some(
                quote!(self.#method(#index as ::core::primitive::usize)),
            ))
        } else {
            Ok(None)
        }
    }

    pub(super) fn list_selection_input(
        &self,
        view: OperationRef<'a>,
        available: &TokenStream,
        current: &TokenStream,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        if !list_multi_selection(view) {
            return Ok(TokenStream::new());
        }
        let state = list_selection_field(element_key(view)?);
        let rows = self.list_selection_rows(view)?;
        let multiple = self.row_binding_or(view, "multi-select", quote!(false), projection)?;
        let notify = self.list_selection_notifier(view)?;
        Ok(quote! {
            if node.list_view().selection.is_some() || matches!(action, ::xrack_runtime::ControlAction::TableSelection(_)) {
                let __xr_rows = ::std::cell::OnceCell::new();
                let __xr_model = || __xr_rows.get_or_init(|| #rows);
                let Some(__xr_change) = self.__state.#state.apply_control(
                    node, input, || #available, || __xr_model().clone(),
                    || ::xrack_runtime::TableSelectionOptions {
                        target: ::xrack_runtime::SelectionTarget::Rows,
                        multiple: #multiple,
                        order: ::core::default::Default::default(),
                        drag_select: false,
                    },
                    || #current,
                ) else { return false; };
                return __xr_change.notify(false, #notify);
            }
        })
    }

    pub(super) fn list_selection_rows(
        &self,
        view: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        if has_list_visibility(view) {
            let method = visible_list_model(element_key(view)?);
            Ok(quote!(self.#method()))
        } else {
            let model = self.view_source_model(view)?;
            Ok(quote!(::xrack_runtime::TableRows::from_source(#model)))
        }
    }

    pub(super) fn list_selection_notifier(
        &self,
        view: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let selected = if let Some(field) = self.record_field_binding(view, "row-key-field")? {
            let field = field_access(field.split('.'));
            quote!(::xrack_runtime::ListModel::item(__xr_model(), __xr_row) #field)
        } else {
            quote!(__xr_index)
        };
        let set = self.set_control(view, &selected)?;
        let changed = self.typed_event(view, "changed", &quote!(__xr_index))?;
        let selected = self.typed_event(view, "selection-changed", &quote!(__xr_count))?;
        Ok(quote! {
                 |event| match event {
                    ::xrack_runtime::TableSelectionEvent::CurrentRowChanged(__xr_row) => {
                        let __xr_index = __xr_row as ::core::primitive::i64;
                        #set
                        #changed
                    }
                    ::xrack_runtime::TableSelectionEvent::SelectionChanged(count) => {
                        let __xr_count = count as ::core::primitive::i64;
                        #selected
                    }
                    _ => {}
                }
        })
    }

    pub(super) fn list_selection_methods(
        &self,
        view: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let key = element_key(view)?;
        let reads = self.list_selection_info_targets.contains(key);
        let multiple_bound = list_multi_selection(view);
        let commands = multiple_bound || self.list_selection_command_targets.contains(key);
        if !reads && !commands {
            return Ok(TokenStream::new());
        }
        let rows = self.list_selection_rows(view)?;
        let current = self.list_selection_index(view)?;
        let multiple = self.binding_value_or(view, "multi-select", quote!(false))?;
        let state = list_selection_field(key);
        let mut methods = TokenStream::new();
        if reads {
            let info = list_selection_info_method(key);
            let state = if multiple_bound {
                quote!(::core::option::Option::Some(&self.__state.#state))
            } else {
                quote!(::core::option::Option::None)
            };
            methods.extend(quote! {
                fn #info(&self, row: ::core::primitive::i64) -> (::core::primitive::i64, ::core::primitive::bool) {
                    ::xrack_runtime::TableSelection::try_list_info(
                        #state,
                        || ::core::result::Result::Ok::<_, ::core::convert::Infallible>(#rows),
                        || ::core::result::Result::Ok(#current),
                        || ::core::result::Result::Ok(#multiple),
                        row,
                    ).unwrap_or_else(|error| match error {})
                }
            });
        }
        if commands {
            let method = list_selection_command_method(key);
            let notify = self.list_selection_notifier(view)?;
            let selection = if multiple_bound {
                quote!(self.__state.#state)
            } else {
                quote!(::xrack_runtime::TableSelection::default())
            };
            let key_source = if let Some(field) =
                self.record_field_binding(view, "row-key-field")?
            {
                let field = field_access(field.split('.'));
                let keys = format_ident!("__list_keys_{}", rust_key(key));
                quote!(|rows, key| self.__state.#keys.find(rows.source(), key, |row| row #field))
            } else {
                quote!(|_, _| ::core::option::Option::None)
            };
            methods.extend(quote! {
                fn #method(&self, command: ::xrack_runtime::ListSelectionCommand) -> ::core::primitive::bool {
                    let __xr_rows = ::std::cell::OnceCell::new();
                    let __xr_model = || __xr_rows.get_or_init(|| #rows);
                    let change = #selection.try_apply_list_command(
                        command,
                        || ::core::result::Result::Ok::<_, ::core::convert::Infallible>(__xr_model().clone()),
                        || ::core::result::Result::Ok(#current),
                        || ::core::result::Result::Ok(#multiple),
                        #key_source,
                    ).unwrap_or_else(|error| match error {});
                    change.is_some_and(|change| change.notify(false, #notify))
                }
            });
        }
        Ok(methods)
    }

    pub(super) fn source_selection_body(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let key = element_key(element)?;
        if matches!(
            element.require_item_kind(),
            Ok(ItemKind::TableView | ItemKind::StandardTableView)
        ) {
            let select = table_selection_command_method(key);
            return Ok(quote! {
                let column = match column {
                    Some(column) => {
                        let Ok(column) = <::core::primitive::usize as ::core::convert::TryFrom<_>>::try_from(column) else { return; };
                        Some(column)
                    }
                    None => None,
                };
                self.#select(::xrack_runtime::TableSelectionCommand::Source { row: source, column });
            });
        }
        if element.require_item_kind() == Ok(ItemKind::TreeView) {
            let select = tree_selection_method(key);
            return Ok(
                quote!(self.#select(::xrack_runtime::TreeSelectionCommand::Source(source));),
            );
        }
        if list_multi_selection(element) {
            let select = list_selection_command_method(key);
            return Ok(quote! {
                self.#select(::xrack_runtime::ListSelectionCommand::Source(source));
            });
        }
        let lookup = view_index_method(key);
        let current = self.list_selection_index(element)?;
        let value = quote!(index);
        let (prepare, selected) = match self.list_selection_value(element, &value)? {
            Some(key) => (
                quote!(let Some(selection) = #key else { return; };),
                quote!(selection),
            ),
            None => (TokenStream::new(), value.clone()),
        };
        let set = self.set_control(element, &selected)?;
        let changed = self.typed_event(element, "changed", &value)?;
        Ok(quote! {
            if let Some(index) = ::xrack_runtime::prepare_source_selection(
                || self.#lookup(source, ::xrack_runtime::ViewIndex::FromSource), || #current,
            ) {
                #prepare
                #set
                #changed
            }
        })
    }

    pub(super) fn render_combo_model(
        &self,
        element: OperationRef<'a>,
        combo: &RecordComboRef<'a>,
        scope: &VisualScope<'_>,
        node: &Ident,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let items = self.combo_items(element, combo, scope)?;
        let populate = if matches!(
            element.item_kind(),
            Some(ItemKind::Tumbler | ItemKind::PathView)
        ) {
            format_ident!("populate_tumbler")
        } else {
            format_ident!("populate_scene")
        };
        out.extend(quote!((#items).#populate(&mut #node);));
        Ok(())
    }

    pub(super) fn combo_items(
        &self,
        element: OperationRef<'a>,
        combo: &RecordComboRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        let label = field_access(combo.label.split('.'));
        let value = field_access(combo.value.split('.'));
        let key = element_key(element)?;
        let items = combo_items_field(key);
        let model = self.visual_value(combo.model, scope)?;
        let project_label = quote!(|record| record #label.as_str());
        let project_value = quote!(|record| ::xrack_runtime::Value::from(record #value.clone()));
        let items_input = if let Some(enabled) = &combo.enabled {
            let enabled = field_access(enabled.split('.'));
            quote!(::xrack_runtime::ComboItems::with_enabled(#model, #project_label, #project_value, |record| record #enabled))
        } else {
            quote!(::xrack_runtime::ComboItems::new(#model, #project_label, #project_value))
        };
        Ok(quote!(self.__state.#items.get(|| #items_input)))
    }

    pub(super) fn combo_state_model(
        &self,
        element: OperationRef<'a>,
        record: Option<&RecordComboRef<'a>>,
    ) -> Result<TokenStream, String> {
        let model = if let Some(record) = record {
            let items = self.combo_items(element, record, &self.visuals)?;
            if matches!(
                element.item_kind(),
                Some(ItemKind::Tumbler | ItemKind::PathView)
            ) {
                quote!(::xrack_runtime::ComboStateModel::Tumbler(#items))
            } else {
                quote!(::xrack_runtime::ComboStateModel::Records(#items))
            }
        } else {
            let model = self.binding_value_or(
                element,
                "model",
                quote!(::xrack_runtime::VecModel::<::std::string::String>::default()),
            )?;
            quote!(::xrack_runtime::ComboStateModel::Strings(#model))
        };
        Ok(model)
    }

    pub(super) fn combo_state_value(
        &self,
        element: OperationRef<'a>,
        property: &str,
    ) -> Result<(Type, TokenStream), String> {
        let key = element_key(element)?;
        let record = self.record_combos.get(key);
        let (stored, stored_type) =
            controlled_property(element).ok_or("missing ComboBox selection")?;
        if property == "current-value" && stored == "current-value" {
            let value = self.control_value(element, stored, stored_type.clone())?;
            return Ok((stored_type, value));
        }
        let draft = if property == "edit-text" && combo_editor(element) {
            if !default_combo_edit_text(element) {
                return Ok((
                    Type::String,
                    self.control_value(element, "edit-text", Type::String)?,
                ));
            }
            let field = control_field(key, "edit-text");
            quote! {
                if let ::core::option::Option::Some(text) = self.__state.#field.explicit_value() {
                    return text;
                }
            }
        } else {
            TokenStream::new()
        };
        let model = self.combo_state_model(element, record)?;
        if property == "count" {
            return Ok((Type::Int, quote!((#model).count() as i64)));
        }
        let value = self.control_value(element, stored, stored_type)?;
        let selection = if stored == "current-value" {
            quote!(__xr_model.selected_index(0, ::core::option::Option::Some(&::xrack_runtime::Value::from(#value))))
        } else {
            quote!(__xr_model.selected_index(#value, ::core::option::Option::None))
        };
        let (ty, result) = match property {
            "current-index" => (
                Type::Int,
                quote!(__xr_index.map_or(-1_i64, |index| index as i64)),
            ),
            "current-value" => {
                let ty = record.map_or(Ok(Type::String), |combo| {
                    self.record_field_type(combo.record.clone(), &combo.value)
                })?;
                let variant = combo_value_variant(&ty)?;
                (
                    ty,
                    quote! {
                        __xr_index.and_then(|index| match __xr_model.value_at(index) {
                            ::core::option::Option::Some(::xrack_runtime::Value::#variant(value)) =>
                                ::core::option::Option::Some(value),
                            _ => ::core::option::Option::None,
                        }).unwrap_or_default()
                    },
                )
            }
            _ => (
                Type::String,
                quote!(
                    __xr_index
                        .and_then(|index| __xr_model.text_at(index))
                        .unwrap_or_default()
                ),
            ),
        };
        Ok((
            ty,
            quote! {
                #draft
                let __xr_model = #model;
                let __xr_index = #selection;
                #result
            },
        ))
    }
}
