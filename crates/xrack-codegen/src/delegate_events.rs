use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn delegate_event_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
        delegates: &mut TokenStream,
    ) -> Result<(), String> {
        if let Some(slot) = empty_state(element) {
            let mut slot_events = TokenStream::new();
            let mut slot_delegates = TokenStream::new();
            path.push(0);
            self.delegate_event_arms(slot, path, &mut slot_events, &mut slot_delegates)?;
            path.pop();
            let active = quote!(scene.at_path(&[#(#path,)* 0]).is_some_and(|node| node.kind == ::xrack_runtime::ItemKind::EmptyState));
            out.extend(quote! {
                [#(#path,)* 0, ..] if #active => match path { #slot_events _ => None },
            });
            delegates.extend(quote! {
                [#(#path,)* 0, ..] if #active => match path { #slot_delegates _ => None },
            });
        }
        if element.kind() == OperationKind::Instance {
            let field = instance_field(element_key(element)?);
            let component = ident(element.attr("component")?);
            let ui_arg = self.delegate_borrow(element.attr("component")?, quote!(ui))?;
            delegates.extend(quote! {
                [#(#path,)* rest @ ..] => Some(scene.at_path(&[#(#path),*]).map_or_else(
                    ::core::default::Default::default,
                    |child| {
                        let mut ui = #component { __state: self.__state.#field.__state.clone() };
                        visit(#ui_arg, child, rest, input)
                    },
                )),
            });
        } else if let Some((page, model)) = repeated_navigation_page(element) {
            if !self.empty_repeat(page) {
                self.repeated_component_delegate_arms(
                    page,
                    model,
                    path,
                    delegates,
                    &quote!(false),
                )?;
            }
        } else if element.require_item_kind() == Ok(ItemKind::StandardTableView) {
            let editors = self.standard_table_editors(element)?;
            if editors.is_empty() {
                return Ok(());
            }
            let model = self.editable_table_rows_model(element, &quote!(self), path.is_empty())?;
            let record_history = if table_history_item(element)?.is_some() {
                let enabled = table_history_method(element_key(element)?, "enabled");
                quote!(self.#enabled())
            } else {
                quote!(false)
            };
            let writes = editors.iter().map(|StandardTableEditor { column, field, enabled, ty: field_type }| {
                let field_path: Vec<_> = field.split('.').collect();
                let field = field_access(field_path.iter().copied());
                let matches = quote!(|record| ::xrack_runtime::TableField::matches_cell_text(&record #field, original));
                let update = quote!(|record| {
                        let mut updated = record.clone();
                        updated #field = next;
                        Some(updated)
                });
                let commit = self.table_cell_commit(
                    element, quote!(target.rows.source()), field_path, field_type.clone(), update,
                    Some(quote!(record_history)),
                )?;
                let field_type = ty(field_type);
                Ok(quote! {
                    #column => {
                        let Some((target, (next, record_history))) = ::xrack_runtime::table_cell_edit_target_matching(
                            view, *slot, || #model, #matches,
                            || input.available(|| #enabled),
                            || input.prepare(
                                || true,
                                || {
                                    let next = <#field_type as ::xrack_runtime::TableField>::parse_cell(text)?;
                                    Some((next, #record_history))
                                },
                            ),
                        ) else {
                            return Some(false);
                        };
                        if !input.is_current() { return Some(false); }
                        let index = target.index;
                        let key = target.key;
                        #commit
                    },
                })
            }).collect::<Result<TokenStream, String>>()?;
            out.extend(quote! {
                [#(#path,)* slot, 0, column] => {
                    let ::xrack_runtime::RoutedEvent::CommitCell { original, text } = action else { return Some(false); };
                    let view = scene.at_path(&[#(#path),*])?;
                    Some(match *column { #writes _ => false })
                }
            });
        } else if matches!(
            element.require_item_kind(),
            Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::TableView | ItemKind::TreeView)
        ) {
            let (row, model) = self.list_template(element)?;
            let repeat = &self.visuals.repeats[element_key(row)?];
            let field = repeat_field(repeat.index());
            let model_expr = self.expr(self.operand(model, 0)?)?;
            let resolved_model = quote!(repeater.resolve_model(|| #model_expr));
            let projected_target = match element.require_item_kind()? {
                ItemKind::TreeView => {
                    let project = tree_projection_method(element_key(element)?);
                    quote! {
                        let tree = view.tree_view().snapshot.as_ref()?;
                        let (live, model) = self.#project();
                        (tree.event_source_index(&live, index, key)?, model)
                    }
                }
                kind if kind == ItemKind::TableView || has_list_visibility(element) => {
                    let rows = if kind == ItemKind::TableView {
                        self.table_rows_model(element)?
                    } else {
                        let visible = visible_list_model(element_key(element)?);
                        quote!(self.#visible())
                    };
                    quote! {
                        let rows = #rows;
                        (rows.positions().event_source_index(view.model_stamp(), index)?, rows.source_model().clone())
                    }
                }
                _ => quote!((index, #resolved_model)),
            };
            if row.attribute("delegate").is_some() {
                return self.item_delegate_events(row, model, &projected_target, path, out);
            }
            for (delegate_slot, (delegate_path, delegate)) in repeat.delegates.iter().enumerate() {
                let row_state = row_local(repeat.index());
                let delegate_slot = Literal::usize_unsuffixed(delegate_slot);
                let component = ident(delegate.attr("component")?);
                let ui_arg = self.delegate_borrow(delegate.attr("component")?, quote!(__xr_ui))?;
                let parameters = RepeatRef::from_operation(model)?;
                let item = parameter_ident(parameters.item);
                let bind_index = parameters.index.map(|index| {
                    let index = parameter_ident(index);
                    quote!(let #index = __xr_row_index;)
                });
                let available = self.row_target_available(
                    row,
                    delegate_path,
                    &repeat.row,
                    &quote!(__xr_rest.is_empty()),
                    None,
                )?;
                delegates.extend(quote! {
                    [#(#path,)* slot, 0, #(#delegate_path,)* rest @ ..] => Some((|| {
                        let view = scene.at_path(&[#(#path),*])?;
                        let (index, key, __xr_row_node) = view.list_event_row(*slot)?;
                        let __xr_child = __xr_row_node.at_path(&[#(#delegate_path),*])?;
                        let repeater = &self.__state.__visuals.#field;
                        let (index, model) = if follow_row { (index, #resolved_model) } else { #projected_target };
                        let __xr_visit = visit;
                        let __xr_route = input;
                        let __xr_rest = rest;
                        repeater.with_resolved_event_row_state(
                            &*model, index, key, follow_row,
                            |__xr_delegates, #item, __xr_row_index, #row_state| {
                                #bind_index
                                let mut __xr_visibility_overridden = false;
                                if __xr_route.is_some_and(|__xr_input| !(#available)) {
                                    return ::core::default::Default::default();
                                }
                                let mut __xr_ui = #component { __state: __xr_delegates.#delegate_slot.__state.clone() };
                                __xr_visit(#ui_arg, __xr_child, __xr_rest, __xr_route.map(|input| {
                                    input.with_root_visibility_override(__xr_visibility_overridden)
                                }))
                            },
                        )
                    })().unwrap_or_default()),
                });
            }
            let mut groups = TokenStream::new();
            self.repeated_event_targets(row, &repeat.row, &mut Vec::new(), &mut groups)?;
            let row_route = if groups.is_empty() {
                TokenStream::new()
            } else {
                let route = self.with_repeat_event_row(
                    row,
                    &self.visuals,
                    repeat,
                    Some(quote!(&*model)),
                    &groups,
                )?;
                quote! {
                    if matches!(action,
                        ::xrack_runtime::RoutedEvent::Dispatch("clicked")
                        | ::xrack_runtime::RoutedEvent::Control(::xrack_runtime::ControlAction::ActivateTextLink(_) | ::xrack_runtime::ControlAction::HoverTextLink(_))) {
                        let __xr_rest = rest;
                        let __xr_row_node = row;
                        let handled = (|| {
                            let repeater = &self.__state.__visuals.#field;
                            let (__xr_source_index, model) = { #projected_target };
                            let __xr_row_key = key;
                            #route.flatten()
                        })();
                        if let Some(handled) = handled { return Some(handled); }
                    }
                }
            };
            let edits = if matches!(
                element.require_item_kind(),
                Ok(ItemKind::TableView | ItemKind::TreeView)
            ) {
                let model_index = if element.require_item_kind() == Ok(ItemKind::TreeView) {
                    let snapshot = tree_snapshot_method(element_key(element)?);
                    quote! {
                        let tree = view.tree_view().snapshot.as_ref()?;
                        let live = self.#snapshot();
                        let index = tree.event_source_index(&live, index, key)?;
                    }
                } else {
                    let model = self.table_model(element)?;
                    quote! {
                        let rows = #model;
                        let index = rows.positions().event_source_index(view.model_stamp(), index)?;
                    }
                };
                let record_history = table_history_item(element)?.is_some();
                let (resolve_model, table_rows) = if element.require_item_kind()
                    == Ok(ItemKind::TableView)
                {
                    let rows =
                        self.editable_table_rows_model(element, &quote!(self), path.is_empty())?;
                    (TokenStream::new(), Some(rows))
                } else {
                    (
                        quote! {
                            let repeater = &self.__state.__visuals.#field;
                            let (index, source) = { #projected_target };
                            if !input.is_current() { return Some(false); }
                            let model = &*source;
                        },
                        None,
                    )
                };
                let history = if record_history {
                    let enabled = table_history_method(element_key(element)?, "enabled");
                    quote!(self.#enabled())
                } else {
                    quote!(false)
                };
                let mut editors = Vec::new();
                row_editor_paths(row, &mut Vec::new(), &mut editors);
                let mut writes = TokenStream::new();
                for (cell_path, editor, link) in editors {
                    let operand = self.operand(link, 0)?;
                    let value_type = value_type(operand)?;
                    let prepare = match value_type {
                        Type::String => quote! {
                            let ::xrack_runtime::RoutedEvent::CommitCell { original, text } = action else { return Some(false); };
                            if !::xrack_runtime::editable_table_cell(cell) { return Some(false); }
                            let expected = *original;
                            let next = *text;
                        },
                        Type::Int => quote! {
                            let ::xrack_runtime::RoutedEvent::Control(::xrack_runtime::ControlAction::Spin(spin)) = action else { return Some(false); };
                            let expected = cell.int("value")?;
                            let Some(next) = ::xrack_runtime::spin_value_after(cell, *spin) else { return Some(false); };
                        },
                        Type::Bool => quote! {
                            let expected = cell.boolean("checked", false);
                            let Some(next) = action.checked_after(expected) else { return Some(false); };
                        },
                        Type::CheckState => quote! {
                            let ::xrack_runtime::RoutedEvent::Dispatch("clicked") = action else { return Some(false); };
                            let expected = cell.check_state();
                            let next = expected.next(cell.boolean("tristate", false));
                        },
                        Type::Float => quote! {
                            let expected = cell.number("value")?;
                            let next = match action {
                                ::xrack_runtime::RoutedEvent::Range(action) if cell.kind != ::xrack_runtime::ItemKind::DoubleSpinBox =>
                                    ::xrack_runtime::SliderRange::from_node(cell).apply(*action),
                                ::xrack_runtime::RoutedEvent::Control(::xrack_runtime::ControlAction::Spin(action)) =>
                                    ::xrack_runtime::decimal_spin_value_after(cell, *action),
                                _ => None,
                            };
                            let Some(next) = next else { return Some(false); };
                        },
                        _ => return Err("unsupported row editor field type".into()),
                    };
                    let field_path = self.record_path(operand)?;
                    let matches_field = if field_path.is_empty() {
                        quote!(|record| record == expected)
                    } else {
                        let field = field_access(field_path.iter().copied());
                        quote!(|record| record #field == expected)
                    };
                    let field_current = if table_rows.is_some() {
                        quote!(true)
                    } else {
                        quote!(model.row_matches(index, key, #matches_field))
                    };
                    let update = if !field_path.is_empty() {
                        let field = field_access(field_path.iter().copied());
                        let value = if value_type == Type::String {
                            quote!(next.into())
                        } else {
                            quote!(next)
                        };
                        quote! {
                            |record| {
                                if record #field != expected { return None; }
                                let mut updated = record.clone();
                                updated #field = #value;
                                Some(updated)
                            }
                        }
                    } else {
                        quote!(|record| (record == expected).then(|| next.into()))
                    };
                    let toggle = matches!(value_type, Type::Bool | Type::CheckState);
                    let check_state = value_type == Type::CheckState;
                    let commit = self.table_cell_commit(
                        element,
                        quote!(model),
                        field_path,
                        value_type,
                        update,
                        record_history.then(|| quote!(record_history)),
                    )?;
                    let text_editor = matches!(
                        editor.require_item_kind(),
                        Ok(ItemKind::TableCell | ItemKind::TreeCell)
                    );
                    let mut permission = quote!(|| true);
                    let preparation = if text_editor || toggle {
                        let nodes = Self::row_path(row, &cell_path)?;
                        let available = self.row_input_available(
                            &nodes,
                            &repeat.row,
                            text_editor,
                            &quote!(__xr_input),
                        )?;
                        let parameters = RepeatRef::from_operation(model)?;
                        let item = parameter_ident(parameters.item);
                        let bind_index = parameters.index.map(|index| {
                            let index = parameter_ident(index);
                            quote!(let #index = __xr_row_index;)
                        });
                        let field = repeat_field(repeat.index());
                        let row_state = row_local(repeat.index());
                        let source = self.expr(self.operand(model, 0)?)?;
                        let prepare = if toggle {
                            let tristate = if check_state {
                                let value = editor
                                    .children_of(OperationKind::Bind)
                                    .find(|binding| binding.property_id() == Some(Prop::TRISTATE))
                                    .map(|binding| self.visual_value(binding, &repeat.row))
                                    .transpose()?
                                    .unwrap_or_else(|| quote!(false));
                                quote!(::core::option::Option::Some(|| #value))
                            } else {
                                quote!(::core::option::Option::<fn() -> bool>::None)
                            };
                            let live_source = if table_rows.is_some() {
                                quote!(let __xr_live_source = __xr_repeater.resolve_model(|| #source);)
                            } else {
                                quote!(let __xr_live_source = model;)
                            };
                            quote! {
                                if !__xr_input.available(|| #available) || !(#field_current) {
                                    return ::core::option::Option::None;
                                }
                                #live_source
                                if !__xr_live_row() {
                                    return ::core::option::Option::None;
                                }
                                ::xrack_runtime::prepare_row_toggle_matching(
                                    __xr_cell, __xr_input, #tristate,
                                    || __xr_live_source.row_matches(index, key, #matches_field),
                                    || #history,
                                )
                            }
                        } else {
                            quote!(__xr_input.prepare(|| (#available) && (#field_current), || ::core::option::Option::Some(())))
                        };
                        let toggle_route = toggle.then(|| {
                            let live_row = if table_rows.is_none() {
                                quote! {
                                    let __xr_row_index = || {
                                        let index = visual_index;
                                        #model_index
                                        ::core::option::Option::Some(index)
                                    };
                                    let __xr_live_row = || __xr_row_index() == ::core::option::Option::Some(index);
                                }
                            } else {
                                quote!(let __xr_live_row = || true;)
                            };
                            quote! {
                                let __xr_cell = cell;
                                #live_row
                            }
                        });
                        let preparation_model = if table_rows.is_some() {
                            quote!(&__xr_repeater.resolve_model(|| #source))
                        } else {
                            quote!(&source)
                        };
                        let prepare_row = quote! {{
                            let __xr_input = input;
                            #toggle_route
                            let __xr_repeater = &self.__state.__visuals.#field;
                            __xr_repeater.with_resolved_row_state(
                                #preparation_model, index, key,
                                |#item, __xr_row_index, #row_state| {
                                    #bind_index
                                    #prepare
                                },
                            ).flatten()
                        }};
                        if text_editor && table_rows.is_some() {
                            permission = quote!(|| (|| { #model_index #prepare_row })().is_some());
                            Some(quote!(input.prepare(|| true, || Some(#history))))
                        } else {
                            Some(prepare_row)
                        }
                    } else if matches!(
                        editor.require_item_kind(),
                        Ok(ItemKind::SpinBox
                            | ItemKind::DoubleSpinBox
                            | ItemKind::Slider
                            | ItemKind::Dial)
                    ) {
                        let nodes = Self::row_path(row, &cell_path)?;
                        let view_available = if table_rows.is_some() {
                            quote!(true)
                        } else {
                            let receiver = quote!(self);
                            let projection = TableProjection::for_input(&receiver);
                            self.element_allows_routed_input(element, path.is_empty(), &projection)?
                        };
                        let guard = quote! {
                            if !(#view_available) { return ::core::option::Option::None; }
                            #model_index
                        };
                        Some(self.row_numeric_preparation(
                            &nodes,
                            model,
                            repeat,
                            operand,
                            &guard,
                            &field_current,
                            &history,
                            table_rows.is_none(),
                        )?)
                    } else {
                        None
                    };
                    let resolve_edit = if let Some(rows) = &table_rows {
                        let prepared = preparation
                            .map(|prepare| {
                                if text_editor {
                                    prepare
                                } else {
                                    quote!({ #model_index #prepare })
                                }
                            })
                            .unwrap_or_else(|| quote!(::core::option::Option::Some(#history)));
                        let target = quote!(::xrack_runtime::table_cell_edit_target_matching(
                            view, *slot, || #rows, #matches_field, #permission, || #prepared,
                        ));
                        quote! {
                            let ::core::option::Option::Some((target, record_history)) = #target
                            else {
                                return ::core::option::Option::Some(false);
                            };
                            let index = target.index;
                            let key = target.key;
                            let model = target.rows.source();
                        }
                    } else if let Some(prepare) = preparation {
                        quote! {
                            if (|| #prepare)().is_none() {
                                return ::core::option::Option::Some(false);
                            }
                        }
                    } else {
                        TokenStream::new()
                    };
                    writes.extend(quote!([#(#cell_path),*] => {
                        #prepare
                        #resolve_edit
                        if !input.is_current() { return Some(false); }
                        #commit
                    },));
                }
                (!writes.is_empty()).then(|| {
                    quote! {
                        let visual_index = index;
                        let cell = row.interactive_at_path(rest)?;
                        #resolve_model
                        Some(match rest { #writes _ => false })
                    }
                })
            } else {
                None
            };
            if edits.is_some() || !row_route.is_empty() {
                let edit = edits.unwrap_or_else(|| quote!(Some(false)));
                out.extend(quote! {
                    [#(#path,)* slot, 0, rest @ ..] => Some((|| {
                        let view = scene.at_path(&[#(#path),*])?;
                        let (index, key, row) = view.list_event_row(*slot)?;
                        #row_route
                        #edit
                    })().unwrap_or(false)),
                });
            }
        } else {
            if element.require_item_kind() == Ok(ItemKind::SplitView) {
                let key = element_key(element)?;
                let field = split_state_field(key);
                let resized = self.typed_event_values(element, "resized", &[])?;
                out.extend(quote! {
                    [#(#path),*] => {
                        let node = scene.at_path(path)?;
                        let changed = self.__state.#field.resize(node, input);
                        if changed { #resized }
                        Some(changed)
                    },
                });
            }
            for (index, child) in child_slots(element) {
                if child.item_kind() == Some(ItemKind::EmptyState) {
                    continue;
                }
                path.push(index);
                if let Some(model) = child.children_of(OperationKind::Repeat).next() {
                    if element.item_kind() == Some(ItemKind::Loader)
                        && child.kind() == OperationKind::Instance
                    {
                        self.loader_event_arm(child, model, path, delegates)?;
                    } else {
                        if !self.empty_repeat(child) {
                            self.repeated_component_delegate_arms(
                                child,
                                model,
                                path,
                                delegates,
                                &quote!(follow_row),
                            )?;
                        }
                        let slot = format_ident!("__xr_slot_{}", path.len());
                        let prefix = path.iter().map(|index| quote!(#index)).collect::<Vec<_>>();
                        self.repeated_events(child, &self.visuals, &slot, &prefix, out)?;
                    }
                } else {
                    self.delegate_event_arms(child, path, out, delegates)?;
                }
                path.pop();
            }
        }
        Ok(())
    }

    pub(super) fn loader_item_accessor(&self) -> Result<TokenStream, String> {
        let mut loaders = BTreeMap::<&str, TokenStream>::new();
        for &owner in &self.visuals.external_loaders {
            let loader = self.elements[owner];
            let id = loader.attr("id")?;
            let Some(id) = xrack_mlir::host_element_id(owner, id) else {
                continue;
            };
            let slot = external_loader_slot(owner);
            loaders.entry(id).or_default().extend(quote! {
                if let Some(item) = self.__state.__visuals.#slot.item::<T>() {
                    return Some(item);
                }
            });
        }
        for repeat in self.visuals.repeats.values() {
            let Some((owner, index)) = repeat.loader else {
                continue;
            };
            let loader = self.elements[owner];
            let id = loader.attr("id")?;
            let Some(id) = xrack_mlir::host_element_id(owner, id) else {
                continue;
            };
            let slot = loader_slot(owner);
            let storage = repeat.storage_type(&rust_name(self.component_name));
            loaders.entry(id).or_default().extend(quote! {
                if let Some(repeater) = self.__state.__visuals.#slot.get::<#storage>(#index) {
                    let key = ::xrack_runtime::ListModel::row_key(&1i64, 0);
                    let item = repeater.with_event_row(|| 1, 0, key, false, |delegates| {
                        self.__state.__visuals.#slot.item(#index, delegates.0.as_weak())?.cast::<T>()
                    }).flatten();
                    if item.is_some() { return item; }
                }
            });
        }
        if loaders.is_empty() {
            return Ok(TokenStream::new());
        }
        let branches = loaders
            .into_iter()
            .map(|(id, body)| quote!(#id => { #body },));
        Ok(quote! {
            pub fn loader_item<T: 'static>(&self, id: &str) -> ::core::option::Option<::xrack_runtime::LoaderItem<T>> {
                match id { #(#branches)* _ => {} }
                None
            }
        })
    }

    fn repeated_component_delegate_arms(
        &self,
        template: OperationRef<'a>,
        model: OperationRef<'a>,
        path: &[usize],
        delegates: &mut TokenStream,
        follow_row: &TokenStream,
    ) -> Result<(), String> {
        let Some(repeat) = self.visuals.repeats.get(element_key(template)?) else {
            return Ok(());
        };
        if repeat.delegates.is_empty() {
            return Ok(());
        }
        let field = repeat_field(repeat.index());
        let state = row_local(repeat.index());
        let parameters = RepeatRef::from_operation(model)?;
        let item = parameter_ident(parameters.item);
        let bind_index = parameters.index.map(|name| {
            let name = parameter_ident(name);
            quote!(let #name = __xr_row_index;)
        });
        let model = self.expr(self.operand(model, 0)?)?;
        for (delegate_slot, (delegate_path, delegate)) in repeat.delegates.iter().enumerate() {
            let delegate_slot = Literal::usize_unsuffixed(delegate_slot);
            let component = ident(delegate.attr("component")?);
            let ui_arg = self.delegate_borrow(delegate.attr("component")?, quote!(ui))?;
            let available = self.row_target_available(
                template,
                delegate_path,
                &repeat.row,
                &quote!(__xr_rest.is_empty()),
                None,
            )?;
            delegates.extend(quote! {
                [#(#path,)* slot, #(#delegate_path,)* rest @ ..] => Some((|| {
                    let view = scene.at_path(&[#(#path),*])?;
                    let __xr_row_node = view.child_at(*slot)?;
                    let key = __xr_row_node.row_key?;
                    let __xr_child = __xr_row_node.at_path(&[#(#delegate_path),*])?;
                    let __xr_rest = rest;
                    self.__state.__visuals.#field.with_event_row_state(
                        || #model, *slot, key, #follow_row,
                        |__xr_delegates, #item, __xr_row_index, #state| {
                            #bind_index
                            let mut __xr_visibility_overridden = false;
                            if input.is_some_and(|__xr_input| !(#available)) {
                                return ::core::default::Default::default();
                            }
                            let mut ui = #component { __state: __xr_delegates.#delegate_slot.__state.clone() };
                            visit(#ui_arg, __xr_child, rest, input.map(|input| {
                                input.with_root_visibility_override(__xr_visibility_overridden)
                            }))
                        },
                    )
                })().unwrap_or_default()),
            });
        }
        Ok(())
    }

    fn loader_event_arm(
        &self,
        candidate: OperationRef<'a>,
        model: OperationRef<'a>,
        path: &[usize],
        delegates: &mut TokenStream,
    ) -> Result<(), String> {
        let repeat = self
            .visuals
            .repeats
            .get(element_key(candidate)?)
            .ok_or("Loader candidate requires a materialized repeat")?;
        let (owner, candidate_index) = repeat.loader.ok_or("missing Loader owner")?;
        let slot_field = loader_slot(owner);
        let storage = repeat.storage_type(&rust_name(self.component_name));
        let row_state = row_local(repeat.index());
        let model = self.expr(self.operand(model, 0)?)?;
        let component = ident(candidate.attr("component")?);
        let ui_arg = self.delegate_borrow(candidate.attr("component")?, quote!(ui))?;
        let available =
            self.row_target_available(candidate, &[], &repeat.row, &quote!(rest.is_empty()), None)?;
        delegates.extend(quote! {
            [#(#path,)* slot, rest @ ..] => Some((|| {
                let __xr_row_node = scene.at_path(&[#(#path,)* *slot])?;
                let key = __xr_row_node.row_key?;
                let repeater = self.__state.__visuals.#slot_field.get::<#storage>(#candidate_index)?;
                if #model <= 0 {
                    return None;
                }
                repeater.with_event_row_state(|| 1, *slot, key, false, |__xr_delegates, _, _, #row_state| {
                    let mut __xr_visibility_overridden = false;
                    if input.is_some_and(|__xr_input| !(#available)) {
                        return ::core::default::Default::default();
                    }
                    let mut ui = #component { __state: __xr_delegates.0.__state.clone() };
                    if __xr_row_node.loader_mount().as_ref() != Some(ui.__state.__binding_lifetime.loader_mount()) {
                        return ::core::default::Default::default();
                    }
                    visit(#ui_arg, __xr_row_node, rest, input.map(|input| {
                        input.with_root_visibility_override(__xr_visibility_overridden)
                    }))
                })
            })().unwrap_or_default()),
        });
        Ok(())
    }

    fn repeated_events(
        &self,
        row: OperationRef<'a>,
        scope: &VisualScope<'_>,
        slot: &Ident,
        prefix: &[TokenStream],
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let Some(repeat) = scope.repeats.get(element_key(row)?) else {
            return Ok(());
        };
        if !repeat.uses_row_identity() {
            return Ok(());
        }
        let mut body = TokenStream::new();
        self.repeated_event_targets(row, &repeat.row, &mut Vec::new(), &mut body)?;
        if body.is_empty() {
            return Ok(());
        }
        let route = self.with_repeat_event_row(row, scope, repeat, None, &body)?;
        out.extend(quote! {
            [#(#prefix,)* #slot, __xr_rest @ ..] => Some((|| {
                if !matches!(action,
                    ::xrack_runtime::RoutedEvent::Dispatch("clicked")
                    | ::xrack_runtime::RoutedEvent::Control(::xrack_runtime::ControlAction::ActivateTextLink(_) | ::xrack_runtime::ControlAction::HoverTextLink(_))) {
                    return None;
                }
                let __xr_container = scene.at_path(&[#(#prefix),*])?;
                let __xr_source_index = *#slot;
                let __xr_row_node = __xr_container.child_at(__xr_source_index)?;
                let __xr_row_key = __xr_row_node.row_key?;
                #route.flatten()
            })().unwrap_or(false)),
        });
        Ok(())
    }

    fn with_repeat_event_row(
        &self,
        row: OperationRef<'a>,
        scope: &VisualScope<'_>,
        repeat: &RepeatScope<'_>,
        resolved_model: Option<TokenStream>,
        body: &TokenStream,
    ) -> Result<TokenStream, String> {
        let model = row
            .children_of(OperationKind::Repeat)
            .next()
            .ok_or("missing repeat model")?;
        let parameters = RepeatRef::from_operation(model)?;
        let item = parameter_ident(parameters.item);
        let bind_index = parameters.index.map(|name| {
            let name = parameter_ident(name);
            quote!(let #name = __xr_row_index;)
        });
        let field = repeat_field(repeat.index());
        let row_state = row_local(repeat.index());
        let receiver = scope.receiver();
        let checked = self.row_button_reads(&repeat.row)?;
        let toggles = self.row_button_toggles(&repeat.row)?;
        let route = quote! {
            #bind_index
            #checked
            #toggles
            let __xr_input = input;
            match __xr_rest { #body _ => None }
        };
        if let Some(model) = resolved_model {
            Ok(quote! {
                #receiver.#field.with_resolved_event_row_state(
                    #model, __xr_source_index, __xr_row_key, false,
                    |_, #item, __xr_row_index, #row_state| { #route },
                )
            })
        } else {
            let source = self.visual_expr(self.operand(model, 0)?, scope)?;
            Ok(quote! {
                #receiver.#field.with_row_state(
                    || #source, __xr_source_index, __xr_row_key,
                    |#item, __xr_row_index, #row_state| { #route },
                )
            })
        }
    }

    fn repeated_event_targets(
        &self,
        row: OperationRef<'a>,
        scope: &VisualScope<'_>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let node = *Self::row_path(row, path)?
            .last()
            .ok_or("missing repeated node")?;
        if has_repeated_check_state(node) {
            let available = self.row_target_available(row, path, scope, &quote!(true), None)?;
            let input = quote!(Some(input));
            let click = if has_button_check_state(node) {
                self.activate_checkable_button(node, scope, &input, &quote!(true))?
            } else {
                self.group_box_toggle(node, scope, &input)?
            };
            out.extend(quote!([#(#path),*] => Some(
                matches!(action, ::xrack_runtime::RoutedEvent::Dispatch("clicked"))
                    && (#available) && #click
            ),));
        }
        if xrack_mlir::has_text_link_handler(node) {
            let available = self.row_target_available(row, path, scope, &quote!(true), None)?;
            let receiver = quote!(self);
            let context = ExpressionContext {
                repeat_parameters: true,
                ..ExpressionContext::new(&receiver)
            };
            let activate = self.text_link_activation(node, context)?;
            out.extend(quote! {
                [#(#path),*] => {
                    let ::xrack_runtime::RoutedEvent::Control(link_action) = action else { return Some(false); };
                    let __xr_link_action = *link_action;
                    let node = __xr_row_node.at_path(&[#(#path),*])?;
                    Some((#available) && #activate)
                },
            });
        }
        for (index, child) in child_slots(node) {
            if let Some(repeat) = scope.repeats.get(element_key(child)?) {
                if repeat.uses_row_identity() {
                    let mut body = TokenStream::new();
                    self.repeated_event_targets(child, &repeat.row, &mut Vec::new(), &mut body)?;
                    if !body.is_empty() {
                        let available = self.row_target_available(
                            row,
                            path,
                            scope,
                            &quote!(false),
                            Some(index),
                        )?;
                        let route =
                            self.with_repeat_event_row(child, scope, repeat, None, &body)?;
                        out.extend(quote! {
                            [#(#path,)* #index, __xr_slot, __xr_rest @ ..] => Some((#available) && (|| {
                                let __xr_container = __xr_row_node.at_path(&[#(#path,)* #index])?;
                                let __xr_source_index = *__xr_slot;
                                let __xr_row_node = __xr_container.child_at(__xr_source_index)?;
                                let __xr_row_key = __xr_row_node.row_key?;
                                #route.flatten()
                            })().unwrap_or(false)),
                        });
                    }
                }
            } else if child.children_of(OperationKind::Repeat).next().is_none() {
                path.push(index);
                self.repeated_event_targets(row, scope, path, out)?;
                path.pop();
            }
        }
        Ok(())
    }

    fn item_delegate_events(
        &self,
        row: OperationRef<'a>,
        repeat: OperationRef<'a>,
        projected_target: &TokenStream,
        path: &[usize],
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let parameters = RepeatRef::from_operation(repeat)?;
        let parameter = parameter_ident(parameters.item);
        let index = parameters.index.unwrap_or_default();
        let index = (!index.is_empty()).then(|| {
            let index = parameter_ident(index);
            quote!(let #index = __xr_index as ::core::primitive::i64;)
        });
        let parameters = quote! {
            let #parameter = ::xrack_runtime::ListModel::item(&*__xr_model, __xr_index);
            #index
        };
        let mut field_check = TokenStream::new();
        let has_action = action_ref(row).is_some();
        let click = if let Some(action) = action_ref(row) {
            let activate = action_activate_method(action);
            quote! {
                if !matches!(action, ::xrack_runtime::RoutedEvent::Dispatch("clicked") |
                    ::xrack_runtime::RoutedEvent::Control(::xrack_runtime::ControlAction::ActivateAction)) {
                    return Some(false);
                }
                Some(self.#activate(|| true, Some(input)))
            }
        } else if let Some(link) = row.children_of(OperationKind::RowLink).next() {
            let operand = self.operand(link, 0)?;
            let field = field_access(self.record_path(operand)?);
            let (expected, next, state, tristate_check) = if link.attr("name")? == "check-state" {
                let scope = &self.visuals.repeats[element_key(row)?].row;
                let tristate = row
                    .children_of(OperationKind::Bind)
                    .find(|binding| binding.property_id() == Some(Prop::TRISTATE))
                    .map(|binding| self.visual_value(binding, scope))
                    .transpose()?
                    .unwrap_or_else(|| quote!(false));
                let tristate_check = quote! {
                    && ::xrack_runtime::prepare_row_toggle_matching(
                        node, input, ::core::option::Option::Some(|| #tristate),
                        || __xr_model.row_matches(__xr_index, __xr_key, |record| record #field == node.check_state()),
                        || false,
                    ).is_some()
                };
                (
                    quote!(node.check_state()),
                    quote!(__xr_expected.next(node.boolean("tristate", false))),
                    quote!(__xr_next),
                    tristate_check,
                )
            } else {
                (
                    quote!(node.boolean("checked", false)),
                    quote!({
                        let Some(next) = action.checked_after(__xr_expected) else {
                            return Some(false);
                        };
                        next
                    }),
                    quote!(::xrack_runtime::CheckState::from(__xr_next)),
                    TokenStream::new(),
                )
            };
            field_check = quote! {
                && (!matches!(action, ::xrack_runtime::RoutedEvent::Dispatch("clicked")
                    | ::xrack_runtime::RoutedEvent::Control(::xrack_runtime::ControlAction::SetSwitch(_)))
                    || (__xr_model.row_matches(__xr_index, __xr_key, |record| record #field == #expected)
                        #tristate_check))
            };
            let has_toggled = row
                .children_of(OperationKind::Handler)
                .any(|handler| handler.attr("name") == Ok("toggled"));
            let key = element_key(row)?;
            let receiver = quote!(self);
            let context = ExpressionContext {
                row_toggle_owner: Some(key),
                ..ExpressionContext::new(&receiver)
            };
            let read = if self.toggle_state_targets.contains(key) {
                let field_slot = repeat_field(self.visuals.repeats[key].index());
                let source = self.expr(self.operand(repeat, 0)?)?;
                quote! {
                    let __xr_read_toggle = || {
                        let model = self.__state.__visuals.#field_slot.resolve_model(|| #source);
                        ::xrack_runtime::ListModel::event_row_index(&*model, __xr_index, __xr_key, true)
                            .map(|index| ::xrack_runtime::CheckState::from(::xrack_runtime::ListModel::item(&*model, index) #field))
                            .unwrap_or_default()
                    };
                }
            } else {
                TokenStream::new()
            };
            let toggled = self.typed_event_values_in(row, "toggled", &[], context)?;
            let changed = self.typed_event_values_in(
                row,
                "check-state-changed",
                &[quote!(__xr_state)],
                context,
            )?;
            quote! {
                let __xr_change = match action {
                    ::xrack_runtime::RoutedEvent::Dispatch("clicked")
                    | ::xrack_runtime::RoutedEvent::Control(::xrack_runtime::ControlAction::SetSwitch(_)) => {
                        let __xr_expected = #expected;
                        let __xr_next = #next;
                        if !__xr_model.update_row_if_key(__xr_index, __xr_key, |record| {
                            if record #field != __xr_expected { return ::core::option::Option::None; }
                            let mut record = record.clone();
                            record #field = __xr_next;
                            ::core::option::Option::Some(record)
                        }) { return ::core::option::Option::Some(false); }
                        ::core::option::Option::Some(#state)
                    }
                    ::xrack_runtime::RoutedEvent::Dispatch("toggled") if #has_toggled =>
                        ::core::option::Option::None,
                    _ => return ::core::option::Option::Some(false),
                };
                #parameters
                #read
                #toggled
                if let ::core::option::Option::Some(__xr_state) = __xr_change {
                    #changed
                }
                ::core::option::Option::Some(true)
            }
        } else if let Some(handler) = row
            .children_of(OperationKind::Handler)
            .find(|handler| handler.attr("name") == Ok("clicked"))
        {
            let statements = self.statements(handler)?;
            quote! {
                if !matches!(action, ::xrack_runtime::RoutedEvent::Dispatch("clicked")) { return Some(false); }
                #parameters
                #statements
                Some(true)
            }
        } else {
            return Ok(());
        };
        let repeat_scope = &self.visuals.repeats[element_key(row)?];
        let field = repeat_field(repeat_scope.index());
        let row_state = row_local(repeat_scope.index());
        let available = self.item_delegate_available(row, &repeat_scope.row)?;
        let live_index = RepeatRef::from_operation(repeat)?.index.map(|name| {
            let index = parameter_ident(name);
            quote!(let #index = __xr_row_index;)
        });
        let track_item = has_action.then(|| {
            quote!(
                ::xrack_runtime::ListModel::track_item(&*__xr_model, __xr_index);
            )
        });
        out.extend(quote! {
            [#(#path,)* slot, 0] => {
                let view = scene.interactive_at_path(&[#(#path),*])?;
                let (index, __xr_key, _) = view.list_event_row(*slot)?;
                let node = view.interactive_at_path(&[*slot, 0])?;
                let repeater = &self.__state.__visuals.#field;
                let (__xr_index, __xr_model) = { #projected_target };
                if !input.is_current() { return Some(false); }
                let Some(__xr_index) = ::xrack_runtime::ListModel::event_row_index(
                    &*__xr_model, __xr_index, __xr_key, false,
                ) else { return Some(false); };
                if action.activates_item_delegate(#has_action)
                    && ::xrack_runtime::prepare_action_view(|| {
                        #track_item
                        let allowed = repeater.with_resolved_row_state(
                            &__xr_model, __xr_index, __xr_key,
                            |#parameter, __xr_row_index, #row_state| {
                                #live_index
                                (#available) #field_check
                            },
                        )?;
                        allowed.then_some(())
                    }).is_none()
                {
                    return ::core::option::Option::Some(false);
                }
                if !input.is_current() { return Some(false); }
                #click
            },
        });
        Ok(())
    }

    pub(super) fn item_delegate_available(
        &self,
        row: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        self.row_input_available(&[row], scope, false, &quote!(input))
    }

    pub(super) fn row_path(
        mut row: OperationRef<'a>,
        path: &[usize],
    ) -> Result<Vec<OperationRef<'a>>, String> {
        let mut nodes = vec![row];
        for &index in path {
            row = static_children(row)
                .find(|(slot, _)| *slot == index)
                .map(|(_, child)| child)
                .ok_or("invalid path in a row template")?;
            nodes.push(row);
        }
        Ok(nodes)
    }

    fn row_target_available(
        &self,
        row: OperationRef<'a>,
        path: &[usize],
        scope: &VisualScope<'_>,
        at_target: &TokenStream,
        child_slot: Option<usize>,
    ) -> Result<TokenStream, String> {
        let receiver = quote!(self);
        let projection = TableProjection::new(ExpressionContext {
            repeat_parameters: true,
            ..ExpressionContext::new(&receiver)
        });
        let mut checks = Vec::new();
        for (depth, node) in Self::row_path(row, path)?.into_iter().enumerate() {
            let visibility = if node.kind() == OperationKind::Instance {
                let visible = self.row_input_flag(
                    node,
                    "visible",
                    quote!(::core::option::Option::None),
                    scope,
                    &projection,
                    true,
                )?;
                quote!({
                    let visible = #visible;
                    __xr_visibility_overridden = visible.is_some();
                    visible.unwrap_or(true)
                })
            } else {
                self.row_input_flag(node, "visible", quote!(true), scope, &projection, false)?
            };
            let enabled =
                self.row_input_flag(node, "enabled", quote!(true), scope, &projection, false)?;
            let guards = self.row_input_conditions(node, scope)?;
            let prefix = &path[..depth];
            let target = if depth == path.len() {
                at_target.clone()
            } else {
                quote!(false)
            };
            let scope_guard = if node.require_item_kind() == Ok(ItemKind::GroupBox)
                && let Some(next) = path.get(depth).copied().or(child_slot)
            {
                let checkable = self.row_input_flag(
                    node,
                    "checkable",
                    quote!(false),
                    scope,
                    &projection,
                    false,
                )?;
                let checked = self.control_value_in(node, "checked", Type::Bool, scope)?;
                quote! {
                    && __xr_node.input_scope_available(__xr_node.child_at(#next), || false, || #checkable, || #checked, || ::xrack_runtime::SwipeSide::Closed)
                }
            } else {
                TokenStream::new()
            };
            checks.push(quote! {
                __xr_input.available(|| __xr_row_node.at_path(&[#(#prefix),*]).is_some_and(|__xr_node| {
                    (!__xr_node.input_requires_enabled(#target) || (#enabled))
                        && #((#guards) &&)* (#visibility) #scope_guard
                }))
            });
        }
        let selectors = self.input_selectors(&projection)?;
        Ok(quote!({ #selectors #((#checks) &&)* true }))
    }

    pub(super) fn row_input_available(
        &self,
        nodes: &[OperationRef<'a>],
        scope: &VisualScope<'_>,
        edit_text: bool,
        input: &TokenStream,
    ) -> Result<TokenStream, String> {
        let receiver = quote!(self);
        let projection = TableProjection::new(ExpressionContext {
            repeat_parameters: true,
            ..ExpressionContext::new(&receiver)
        });
        let flag = |node, name, default| {
            self.row_input_flag(node, name, default, scope, &projection, false)
        };
        let mut checks = Vec::new();
        for (index, &node) in nodes.iter().enumerate() {
            let enabled = flag(node, "enabled", quote!(true))?;
            let visible = flag(node, "visible", quote!(true))?;
            let guards = self.row_input_conditions(node, scope)?;
            let group =
                if index + 1 < nodes.len() && node.require_item_kind() == Ok(ItemKind::GroupBox) {
                    let checkable = flag(node, "checkable", quote!(false))?;
                    let checked = self.control_value_in(node, "checked", Type::Bool, scope)?;
                    quote!(&& (!(#checkable) || (#checked)))
                } else {
                    TokenStream::new()
                };
            checks.push(
                quote!(#input.available(|| (#enabled) && #((#guards) &&)* (#visible) #group)),
            );
        }
        if edit_text {
            let cell = *nodes.last().ok_or("a row editor path requires a cell")?;
            let editable = flag(cell, "editable", quote!(true))?;
            let read_only = flag(cell, "read-only", quote!(false))?;
            checks.push(quote!(#input.available(|| !(#read_only) && (#editable))));
        }
        let selectors = self.input_selectors(&projection)?;
        Ok(quote!({ #selectors #((#checks) &&)* true }))
    }

    fn row_input_conditions(
        &self,
        node: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<Vec<TokenStream>, String> {
        node.children_of(OperationKind::ShowIf)
            .map(|guard| self.visual_value(guard, scope))
            .collect()
    }

    pub(super) fn row_input_flag(
        &self,
        node: OperationRef<'a>,
        name: &str,
        default: TokenStream,
        scope: &VisualScope<'_>,
        projection: &TableProjection<'_, 'a>,
        optional: bool,
    ) -> Result<TokenStream, String> {
        let wrap = |value: TokenStream| {
            if optional {
                quote!(::core::option::Option::Some(#value))
            } else {
                value
            }
        };
        let base = node
            .children()
            .find(|binding| {
                matches!(
                    binding.kind(),
                    OperationKind::Bind | OperationKind::LayoutBind
                ) && binding.attribute("name") == Some(name)
            })
            .map(|binding| self.visual_value(binding, scope).map(wrap))
            .transpose()?
            .unwrap_or(default);
        self.row_state_value_mapped(node, name, base, projection, wrap)
    }
}
