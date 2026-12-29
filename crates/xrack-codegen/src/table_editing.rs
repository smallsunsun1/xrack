use super::*;

// Enabled, visible and conditional rows all default to true. Drop only
// literal defaults and preserve the order and short-circuiting of bindings.
fn input_guards(checks: impl IntoIterator<Item = TokenStream>) -> TokenStream {
    let mut checks = checks.into_iter().filter(|check| {
        let mut tokens = check.clone().into_iter();
        !matches!(
            (tokens.next(), tokens.next()),
            (Some(proc_macro2::TokenTree::Ident(id)), None) if id == "true"
        )
    });
    let Some(first) = checks.next() else {
        return quote!(true);
    };
    quote!((#first) #(&& (#checks))*)
}

impl<'a> Generator<'a> {
    pub(super) fn standard_table_model(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        self.visual_value(self.standard_table(element)?.model, scope)
    }

    pub(super) fn standard_table(
        &self,
        element: OperationRef<'a>,
    ) -> Result<&StandardTableRef<'a>, String> {
        self.standard_tables
            .get(element_key(element)?)
            .ok_or_else(|| "missing standard table metadata".into())
    }

    pub(super) fn standard_table_editors(
        &self,
        element: OperationRef<'a>,
    ) -> Result<Vec<StandardTableEditor>, String> {
        let table = self.standard_table(element)?;
        let mut editors = Vec::new();
        for (column, definition) in table.columns.iter().enumerate() {
            let Some(binding) = definition.editable else {
                continue;
            };
            let ty = self.record_field_type(table.record.clone(), &definition.field)?;
            editors.push(StandardTableEditor {
                column,
                field: definition.field.clone(),
                ty,
                enabled: self.visual_value(binding, &self.visuals)?,
            });
        }
        Ok(editors)
    }

    pub(super) fn table_cell_commit(
        &self,
        element: OperationRef<'a>,
        model: TokenStream,
        path: Vec<&str>,
        ty: Type,
        update: TokenStream,
        history_enabled: Option<TokenStream>,
    ) -> Result<TokenStream, String> {
        let direct = quote!((#model).update_row_if_key(index, key, #update));
        if table_history_item(element)?.is_none() {
            return Ok(direct);
        }
        let key = element_key(element)?;
        let history = table_history_field(key);
        let enabled = history_enabled.unwrap_or_else(|| {
            let method = table_history_method(key, "enabled");
            quote!(self.#method())
        });
        let capture = Self::table_edit_capture(BTreeMap::from([(path, ty)]));
        Ok(quote!(self.__state.#history.commit_cell_if_enabled(
            #model, index, key, #enabled, #update, #capture,
        )))
    }

    pub(super) fn table_edit_navigation_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            return Ok(());
        }
        if matches!(
            element.require_item_kind(),
            Ok(ItemKind::TableView | ItemKind::StandardTableView)
        ) && table_option_configured(element, "edit-on-tab")
            && let Some((guard, projection)) = self.table_edit_navigation_projection(element)?
        {
            let rows = self.table_action_rows_model(
                element,
                "edit-on-tab",
                &quote!(&view.table_column_order),
                path.is_empty(),
            )?;
            out.extend(quote! {
                [#(#path),*] => {
                    let view = scene.at_path(path)?;
                    #guard
                    ::xrack_runtime::next_table_edit_cell_while_current(
                        view, navigation, || input.is_current(), || #rows, #projection,
                    )
                },
            });
        }
        for (index, child) in static_children(element) {
            path.push(index);
            self.table_edit_navigation_arms(child, path, out)?;
            path.pop();
        }
        Ok(())
    }

    fn table_edit_navigation_projection(
        &self,
        element: OperationRef<'a>,
    ) -> Result<Option<(TokenStream, TokenStream)>, String> {
        if element.require_item_kind() == Ok(ItemKind::StandardTableView) {
            let editors = self.standard_table_editors(element)?;
            if editors.is_empty() {
                return Ok(None);
            }
            let columns = editors.iter().map(|editor| editor.column);
            let flags = editors.iter().map(|editor| {
                let column = editor.column;
                let enabled = &editor.enabled;
                quote!(#column => #enabled,)
            });
            return Ok(Some((
                quote!(if !columns.iter().any(|column| [#(#columns),*].contains(column)) { return None; }),
                quote!(|_, column, _, _| match column { #(#flags)* _ => false }),
            )));
        }
        let (row, repeat) = self.list_template(element)?;
        let parameters = RepeatRef::from_operation(repeat)?;
        let item = parameter_ident(parameters.item);
        let index = parameters.index.unwrap_or_default();
        let index_binding = (!index.is_empty()).then(|| {
            let index = parameter_ident(index);
            quote!(let #index = || __xr_index as ::core::primitive::i64;)
        });
        let receiver = quote!(self);
        let projection = TableProjection::new(ExpressionContext {
            repeat_parameters: true,
            ..ExpressionContext::new(&receiver)
        });
        let mut columns = Vec::new();
        let mut editors = TokenStream::new();
        for (column, cell) in scene_children(row).enumerate() {
            if cell.require_item_kind() == Ok(ItemKind::TableCell)
                && cell.children_of(OperationKind::RowLink).next().is_some()
            {
                columns.push(column);
                let editable = self.row_editable(cell, &projection)?;
                editors.extend(quote!(#column => row_editable() && (#editable),));
            }
        }
        if columns.is_empty() {
            return Ok(None);
        }
        let record_type = value_type(self.operand(repeat, 0)?)?
            .list_item()
            .ok_or("editable table requires a list model")?;
        let record_type = ty(&record_type);
        let visible = self.row_shown(row, &projection)?;
        let enabled = self.row_binding_or(row, "enabled", quote!(true), &projection)?;
        Ok(Some((
            quote! {
                if !columns.iter().any(|column| [#(#columns),*].contains(column)) { return None; }
            },
            self.project_table_rows(
                &projection,
                quote!(__xr_index, column, _key, __xr_record: &#record_type),
                quote! {
                    let #item = || (*__xr_record).clone();
                    #index_binding
                },
                quote!({
                    let row_editable = || (#visible) && (#enabled);
                    match column { #editors _ => false }
                }),
            )?,
        )))
    }

    pub(super) fn table_clipboard_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        arms: &mut TableClipboardArms,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            return Ok(());
        }
        if matches!(
            element.require_item_kind(),
            Ok(ItemKind::TableView | ItemKind::StandardTableView)
        ) && table_option_configured(element, "copyable")
        {
            let model = self.table_action_rows_model(
                element,
                "copyable",
                &quote!(&node.table_column_order),
                path.is_empty(),
            )?;
            let projection = if element.require_item_kind() == Ok(ItemKind::StandardTableView) {
                let table = self.standard_table(element)?;
                let row_type = ident(&table.record);
                let arms = table.columns.iter().enumerate().map(|(column, definition)| {
                    let field = field_access(definition.field.split('.'));
                    quote!(#column => ::core::option::Option::Some(::xrack_runtime::TableField::cell_text(&__xr_row #field)),)
                });
                quote!(|_, column, _, __xr_row: &#row_type| match column {
                    #(#arms)*
                    _ => ::core::option::Option::None,
                })
            } else {
                self.custom_table_projection(element)?
            };
            arms.copies.extend(quote! {
                [#(#path),*] => ::xrack_runtime::copy_table_text_while_current(node, columns, || input.is_current(), || #model, #projection),
            });
        }
        self.table_history_arms(element, path, arms)?;
        for (index, child) in static_children(element) {
            path.push(index);
            self.table_clipboard_arms(child, path, arms)?;
            path.pop();
        }
        Ok(())
    }

    fn table_history_arms(
        &self,
        element: OperationRef<'a>,
        path: &[usize],
        arms: &mut TableClipboardArms,
    ) -> Result<(), String> {
        let Some(item) = table_history_item(element)? else {
            return Ok(());
        };
        let item = ty(&item);
        let key = element_key(element)?;
        let history = table_history_field(key);
        let active = table_history_method(key, "enabled");
        let available = table_history_method(key, "available");
        let replay = table_history_method(key, "replay");
        let replay_from_view = table_history_method(key, "replay_from_view");
        let source = self.view_source_model(element)?;
        let receiver = quote!(self);
        let state = TableProjection::new(ExpressionContext::new(&receiver));
        let flag = |name| self.row_binding_or(element, name, quote!(false), &state);
        let undoable = flag("undoable")?;
        let pasteable = flag("pasteable")?;
        let input_state = TableProjection::for_input(&receiver);
        let editable = self.element_allows_routed_input(element, path.is_empty(), &input_state)?;
        arms.fields
            .extend(quote!(#history: ::xrack_runtime::TableEditHistory<#item>,));
        arms.defaults
            .extend(quote!(#history: ::core::default::Default::default(),));
        arms.replays.extend(quote! {
            [#(#path),*] => self.#replay_from_view(model, redo, route),
        });
        arms.methods.extend(quote! {
            fn #active(&self) -> ::core::primitive::bool {
                #undoable || #pasteable
            }
            fn #available(&self, redo: ::core::primitive::bool) -> ::core::primitive::bool {
                self.#active() && self.__state.#history.can_replay(&#source, redo)
            }
            fn #replay(&self, redo: ::core::primitive::bool) -> ::core::primitive::bool {
                let source = ::xrack_runtime::try_prepare_history_replay(
                    ::core::option::Option::None,
                    || ::core::result::Result::<_, ::core::convert::Infallible>::Ok(
                        ::core::option::Option::Some(#source),
                    ),
                    || ::core::result::Result::Ok(self.#active()),
                ).unwrap_or_else(|error| match error {});
                source.is_some_and(|source| self.__state.#history.replay(&source, redo))
            }

            fn #replay_from_view(
                &self,
                model: ::core::primitive::u64,
                redo: ::core::primitive::bool,
                input: ::xrack_runtime::InputRoute<'_>,
            ) -> ::core::primitive::bool {
                let source = ::xrack_runtime::try_history_replay_source(
                    model,
                    || ::core::result::Result::<_, ::core::convert::Infallible>::Ok(
                        (#editable).then(|| #source),
                    ),
                    || ::core::result::Result::Ok(self.#active()),
                ).unwrap_or_else(|error| match error {});
                input.is_current() && source.is_some_and(|source| self.__state.#history.replay(&source, redo))
            }
        });
        if !table_option_configured(element, "pasteable") {
            return Ok(());
        }
        let Some((projection, capture)) = self.table_paste_projection(element)? else {
            return Ok(());
        };
        let method = format_ident!("__xr_table_paste_{}", rust_key(key));
        let model = self.table_rows_model(element)?;
        let paste_model = self.table_action_rows_model(
            element,
            "pasteable",
            &quote!(column_order),
            path.is_empty(),
        )?;
        arms.methods.extend(quote! {
            fn #method(
                &self,
                order_stamp: (::core::primitive::u64, ::core::primitive::u64),
                column_order: &::xrack_runtime::TableColumnOrder,
                paste: ::xrack_runtime::TablePasteInput<'_>,
                input: ::xrack_runtime::InputRoute<'_>,
            ) -> ::core::primitive::bool {
                ::xrack_runtime::with_table_paste_target(
                    input,
                    || (#paste_model).filter(|rows| {
                        rows.positions().stamp() == order_stamp
                            && rows.source().edit_stamp() == paste.stamp
                    }),
                    |rows, current| {
                        self.__state.#history.paste_in_order_guarded(
                            rows, paste, current, #projection, #capture,
                        ).unwrap_or(false)
                    },
                )
            }
        });
        arms.paste_stamps.extend(quote! {
            [#(#path),*] => {
                let rows = #model;
                let stamp = rows.source().edit_stamp();
                let order_stamp = rows.positions().stamp();
                if node.standard_list_stamp != Some(order_stamp) {
                    return ::core::option::Option::None;
                }
                ::core::option::Option::Some(stamp)
            }
        });
        arms.pastes.extend(quote! {
            [#(#path),*] => node.standard_list_stamp.is_some_and(|stamp| {
                self.#method(stamp, &node.table_column_order, paste, route)
            }),
        });
        Ok(())
    }

    fn custom_table_projection(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let (row, repeat) = self.list_template(element)?;
        let parameters = RepeatRef::from_operation(repeat)?;
        let row_type = value_type(self.operand(repeat, 0)?)?
            .list_item()
            .unwrap_or(Type::Int);
        let row_type = ty(&row_type);
        let item = parameter_ident(parameters.item);
        let index = parameters.index.unwrap_or_default();
        let index_binding = if index.is_empty() {
            TokenStream::new()
        } else {
            let index = parameter_ident(index);
            quote!(let #index = || __xr_index as ::core::primitive::i64;)
        };
        let receiver = quote!(self);
        let projection = TableProjection::new(ExpressionContext {
            repeat_parameters: true,
            ..ExpressionContext::new(&receiver)
        });
        let expression = |binding| self.expr_in(self.operand(binding, 0)?, projection.expression);
        let row_visible = self.row_shown(row, &projection)?;
        let mut arms = TokenStream::new();
        for (column, cell) in scene_children(row).enumerate() {
            let instance_text = if cell.kind() == OperationKind::Instance {
                self.analysis
                    .instances
                    .get(element_key(cell)?)
                    .and_then(|bindings| bindings.clipboard_text)
            } else {
                None
            };
            let text = match TableClipboardRef::from_cell(cell, instance_text) {
                Some(TableClipboardRef::Value(binding)) => {
                    let value = expression(binding)?;
                    match value_type(self.operand(binding, 0)?)? {
                        Type::String => value,
                        Type::CheckState => quote!(::std::format!("{:?}", #value)),
                        _ => quote!((#value).to_string()),
                    }
                }
                Some(TableClipboardRef::Text(binding)) => {
                    let base = binding
                        .map(expression)
                        .transpose()?
                        .unwrap_or_else(|| quote!(::std::string::String::new()));
                    self.row_state_value(cell, "text", base, &projection)?
                }
                None => continue,
            };
            let shown = self.row_shown(cell, &projection)?;
            arms.extend(quote!(#column if __xr_row_shown() && (#shown) => ::core::option::Option::Some(#text),));
        }
        if arms.is_empty() {
            return Ok(quote!(|_, _, _, _: &#row_type| ::core::option::Option::None));
        }
        self.project_table_rows(
            &projection,
            quote!(__xr_index, __xr_column, _key, __xr_row: &#row_type),
            quote! {
                let #item = || (*__xr_row).clone();
                #index_binding
            },
            quote! {
                let __xr_row_shown = || #row_visible;
                match __xr_column { #arms _ => ::core::option::Option::None }
            },
        )
    }

    pub(super) fn row_conditions_met(
        &self,
        element: OperationRef<'a>,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        let mut guards = element
            .children_of(OperationKind::ShowIf)
            .map(|guard| self.table_projection_value(guard, projection))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(&owner) = self.view_empty_state_owners.get(element_key(element)?) {
            let count = view_count_method(owner);
            let receiver = projection.expression.receiver;
            guards.push(quote!(#receiver.#count(false) == 0));
        }
        Ok(input_guards(guards))
    }

    fn row_shown(
        &self,
        element: OperationRef<'a>,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        let conditions = self.row_conditions_met(element, projection)?;
        let visible = self.row_binding_or(element, "visible", quote!(true), projection)?;
        Ok(input_guards([conditions, visible]))
    }

    pub(super) fn element_allows_editing(
        &self,
        element: OperationRef<'a>,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        let enabled = self.row_binding_or(element, "enabled", quote!(true), projection)?;
        let shown = self.row_shown(element, projection)?;
        Ok(input_guards([enabled, shown]))
    }

    pub(super) fn element_allows_routed_input(
        &self,
        element: OperationRef<'a>,
        is_root: bool,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        if !is_root {
            return self.element_allows_editing(element, projection);
        }
        let enabled = self.row_binding_or(element, "enabled", quote!(true), projection)?;
        let conditions = self.row_conditions_met(element, projection)?;
        let visible = self.row_binding_or(element, "visible", quote!(true), projection)?;
        Ok(input_guards([
            enabled,
            conditions,
            quote!(input.visible(|| #visible)),
        ]))
    }

    fn table_paste_projection(
        &self,
        element: OperationRef<'a>,
    ) -> Result<Option<(TokenStream, TokenStream)>, String> {
        if element.require_item_kind() == Ok(ItemKind::StandardTableView) {
            let editors = self.standard_table_editors(element)?;
            if editors.is_empty() {
                return Ok(None);
            }
            let mut edited_fields = BTreeMap::new();
            let mut writes = TokenStream::new();
            for StandardTableEditor {
                column,
                field,
                ty: field_type,
                enabled,
            } in &editors
            {
                let path: Vec<_> = field.split('.').collect();
                let access = field_access(path.iter().copied());
                edited_fields.insert(path, field_type.clone());
                let field_type = ty(field_type);
                writes.extend(quote! {
                    #column if (#enabled) && __xr_current_target() => {
                        next #access = <#field_type as ::xrack_runtime::TableField>::parse_cell(text)?;
                        ::core::option::Option::Some(())
                    }
                });
            }
            let projection = quote!(|_, column, _, next, text, __xr_current_target| match column {
                #writes
                _ => ::core::option::Option::None,
            });
            return Ok(Some((projection, Self::table_edit_capture(edited_fields))));
        }
        let (row, repeat) = self.list_template(element)?;
        let parameters = RepeatRef::from_operation(repeat)?;
        let item = parameter_ident(parameters.item);
        let index = parameters.index.unwrap_or_default();
        let index_binding = (!index.is_empty()).then(|| {
            let index = parameter_ident(index);
            quote!(let #index = || __xr_index as ::core::primitive::i64;)
        });
        let receiver = quote!(self);
        let projection = TableProjection::new(ExpressionContext {
            repeat_parameters: true,
            ..ExpressionContext::new(&receiver)
        });
        let row_shown = self.row_shown(row, &projection)?;
        let row_enabled = self.row_binding_or(row, "enabled", quote!(true), &projection)?;
        let row_available = quote!((#row_shown) && __xr_current_target()
            && (#row_enabled) && __xr_current_target());
        let mut writes = TokenStream::new();
        let mut edited_fields = BTreeMap::new();
        for (column, cell) in scene_children(row).enumerate() {
            let Some(paste) = TablePasteRef::from_cell(cell)? else {
                continue;
            };
            let field = self.paste_field(paste.target, &mut edited_fields)?;
            if let Some(parser) = paste.parser {
                let result = parser
                    .result
                    .defining_operation()
                    .ok_or("missing clipboard parser definition")?;
                let value = self.expr_in(result, projection.expression)?;
                let text = parameter_ident(parser.parameter);
                let mut guards = vec![self.row_editable(cell, &projection)?];
                let mut node = cell;
                for index in parser.path {
                    node = scene_children(node)
                        .nth(index)
                        .ok_or("invalid clipboard parser path")?;
                    guards.push(self.row_editable(node, &projection)?);
                }
                writes.extend(quote! {
                    #column if (#row_available)
                        #(&& (#guards) && __xr_current_target())* => {
                        let #text = || __xr_text.to_owned();
                        let __xr_parsed = #value;
                        if !__xr_parsed.accepted {
                            return ::core::option::Option::None;
                        }
                        #field = __xr_parsed.value;
                        ::core::option::Option::Some(())
                    }
                });
                continue;
            }
            let allowed = self.row_editable(cell, &projection)?;
            let kind = cell.require_item_kind()?;
            let editable = if xrack_runtime::is_spin_box(kind) {
                self.row_binding_or(cell, "editable", quote!(true), &projection)?
            } else {
                quote!(true)
            };
            let value = match paste.target.xr_type()? {
                Type::String => quote!(__xr_text.to_owned()),
                Type::Bool => quote!(::xrack_runtime::table_paste_bool(__xr_text)?),
                Type::CheckState => {
                    let tristate =
                        self.row_binding_or(cell, "tristate", quote!(false), &projection)?;
                    quote!(::xrack_runtime::table_paste_check_state(__xr_text, #tristate)?)
                }
                ty @ (Type::Int | Type::Float) => {
                    let (default_min, default_max, variant, upper_bound) = if ty == Type::Int {
                        (
                            quote!(0_i64),
                            quote!(100_i64),
                            quote!(Int),
                            quote!(::core::primitive::i64::max),
                        )
                    } else {
                        (
                            quote!(0.0_f64),
                            quote!(100.0_f64),
                            quote!(Float),
                            quote!(::core::primitive::f64::max),
                        )
                    };
                    let min = self.row_binding_or(cell, "minimum", default_min, &projection)?;
                    let max = self.row_binding_or(cell, "maximum", default_max, &projection)?;
                    quote!({
                        let Some(::xrack_runtime::Value::#variant(value)) =
                            ::xrack_runtime::TableCellEditor::#variant.parse(__xr_text)
                        else {
                            return ::core::option::Option::None;
                        };
                        ::xrack_runtime::table_paste_number(
                            ::core::option::Option::Some(value),
                            &mut *__xr_current_target, || #min, || #max, #upper_bound,
                        )?
                    })
                }
                _ => return Err("unsupported table paste field type".into()),
            };
            writes.extend(quote! {
                #column if (#row_available)
                    && (#allowed) && __xr_current_target()
                    && (#editable) && __xr_current_target() => {
                    #field = #value;
                    ::core::option::Option::Some(())
                }
            });
        }
        if writes.is_empty() {
            return Ok(None);
        }
        let projection = self.project_table_rows(
            &projection,
            quote!(
                __xr_index,
                __xr_column,
                __xr_current,
                __xr_next,
                __xr_text,
                __xr_current_target
            ),
            quote! {
                let #item = || (*__xr_current).clone();
                #index_binding
            },
            quote!(match __xr_column { #writes _ => ::core::option::Option::None }),
        )?;
        Ok(Some((projection, Self::table_edit_capture(edited_fields))))
    }

    pub(super) fn table_edit_capture(edited_fields: BTreeMap<Vec<&str>, Type>) -> TokenStream {
        let fields = edited_fields.into_iter().map(|(path, value_type)| {
            let (before, after, access) = if !path.is_empty() {
                let field = field_access(path.iter().copied());
                (
                    quote!(&before #field),
                    quote!(&after #field),
                    quote!(|row| &mut row #field),
                )
            } else {
                (quote!(before), quote!(after), quote!(|row| row))
            };
            let same = match value_type {
                Type::Float => quote!(|a, b| a == b || a.to_bits() == b.to_bits()),
                Type::Length => quote!(|a, b| a == b || a.0.to_bits() == b.0.to_bits()),
                _ => quote!(|a, b| a == b),
            };
            let bytes = match value_type {
                Type::String
                | Type::Font
                | Type::KeyEvent
                | Type::StyledText
                | Type::Brush
                | Type::Record(_) => {
                    quote!(::xrack_runtime::TableHistoryPayload::history_payload_bytes)
                }
                _ => quote!(|_| 0),
            };
            quote!(patch.record_field(&[#(#path),*], #before, #after, #access, #same, #bytes);)
        });
        quote!(|before, after, patch| { #(#fields)* })
    }

    fn paste_field(
        &self,
        operand: ValueRef<'a>,
        edited: &mut BTreeMap<Vec<&'a str>, Type>,
    ) -> Result<TokenStream, String> {
        let (_, mut path) = xrack_mlir::record_field_path(operand)?;
        let target = if path.is_empty() {
            quote!(*__xr_next)
        } else {
            let field = field_access(path.iter().copied());
            quote!(__xr_next #field)
        };
        self.record_paste_leaves(&mut path, &operand.xr_type()?, edited);
        Ok(target)
    }

    pub(super) fn record_paste_leaves(
        &self,
        path: &mut Vec<&'a str>,
        ty: &Type,
        edited: &mut BTreeMap<Vec<&'a str>, Type>,
    ) {
        if let Type::Record(name) = ty
            && !self.enums.contains_key(name.as_ref())
        {
            for field in &self.records[name.as_ref()] {
                path.push(&field.name);
                self.record_paste_leaves(path, &field.ty, edited);
                path.pop();
            }
        } else {
            edited.insert(path.clone(), ty.clone());
        }
    }

    /// Share lazy state selectors across the cells sampled from one row.
    fn project_table_rows(
        &self,
        projection: &TableProjection<'_, 'a>,
        arguments: TokenStream,
        bindings: TokenStream,
        body: TokenStream,
    ) -> Result<TokenStream, String> {
        let selectors = projection.selectors.borrow();
        if selectors.is_empty() {
            return Ok(quote!(|#arguments| { #bindings #body }));
        }
        let mut caches = TokenStream::new();
        let mut resets = TokenStream::new();
        let mut reads = TokenStream::new();
        for (&owner, &selector) in selectors.iter() {
            let name = state_selector_name(owner);
            let cache = format_ident!("{name}_cache");
            let value = self.state_choice(selector, |condition| {
                self.expr_in(condition, projection.expression)
            })?;
            caches.extend(quote! {
                let mut #cache =
                    ::xrack_runtime::Property::<::core::primitive::i64>::default();
            });
            resets.extend(quote!(#cache = ::core::default::Default::default();));
            reads.extend(quote!(let #name = || #cache.get(|| #value);));
        }
        Ok(quote!({
            let mut __xr_sampled_row = ::core::option::Option::None;
            #caches
            move |#arguments| {
                if __xr_sampled_row != ::core::option::Option::Some(__xr_index) {
                    __xr_sampled_row = ::core::option::Option::Some(__xr_index);
                    #resets
                }
                #bindings
                #reads
                #body
            }
        }))
    }

    fn row_editable(
        &self,
        element: OperationRef<'a>,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        let shown = self.row_shown(element, projection)?;
        let enabled = self.row_binding_or(element, "enabled", quote!(true), projection)?;
        let read_only = self.row_binding_or(element, "read-only", quote!(false), projection)?;
        Ok(quote!((#shown) && (#enabled) && !(#read_only)))
    }

    pub(super) fn row_binding_or(
        &self,
        element: OperationRef<'a>,
        property: &str,
        default: TokenStream,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        if let Some(flag) = self.action_state_flag(element, property)? {
            let receiver = projection.expression.receiver;
            return Ok(quote!(#receiver.#flag().unwrap_or(#default)));
        }
        let base = element
            .children()
            .find(|binding| {
                matches!(
                    binding.kind(),
                    OperationKind::Bind | OperationKind::LayoutBind
                ) && binding.attr("name") == Ok(property)
            })
            .map(|binding| self.table_projection_value(binding, projection))
            .transpose()?
            .unwrap_or(default);
        self.row_state_value(element, property, base, projection)
    }
}
