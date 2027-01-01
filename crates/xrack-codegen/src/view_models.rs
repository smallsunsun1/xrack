use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn action_state_flag(
        &self,
        element: OperationRef<'a>,
        flag: &str,
    ) -> Result<Option<Ident>, String> {
        if !matches!(flag, "enabled" | "visible") || action_ref(element).is_none() {
            return Ok(None);
        }
        let Some(case) = element
            .children_of(OperationKind::StateSet)
            .find(|case| case.attribute("name") == Some(flag))
        else {
            return Ok(None);
        };
        let selector = self.operand(case, 0)?.attr("owner")?;
        if self
            .analysis
            .persistent_state_selectors
            .contains_key(selector)
        {
            Ok(Some(action_state_flag_method(element_key(element)?, flag)))
        } else {
            Ok(None)
        }
    }

    pub(super) fn table_projection_value(
        &self,
        binding: OperationRef<'a>,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        if projection.expression.repeat_parameters {
            // Sampled rows supply their own item and index, outside a rendered row's cache.
            self.expr_in(self.operand(binding, 0)?, projection.expression)
        } else {
            self.visual_value_in(binding, &self.visuals, projection.expression.receiver)
        }
    }

    pub(super) fn row_state_value(
        &self,
        element: OperationRef<'a>,
        property: &str,
        base: TokenStream,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        self.row_state_value_mapped(element, property, base, projection, |value| value)
    }

    pub(super) fn row_state_value_mapped(
        &self,
        element: OperationRef<'a>,
        property: &str,
        base: TokenStream,
        projection: &TableProjection<'_, 'a>,
        map: impl Fn(TokenStream) -> TokenStream,
    ) -> Result<TokenStream, String> {
        let cases: Vec<_> = element
            .children_of(OperationKind::StateSet)
            .filter(|case| case.attr("name") == Ok(property))
            .collect();
        let Some(first) = cases.first() else {
            return Ok(base);
        };
        let selector = self.operand(*first, 0)?;
        let owner = selector.attr("owner")?;
        let name = state_selector_name(owner);
        let selected = if self.analysis.persistent_state_selectors.contains_key(owner) {
            let receiver = projection.expression.receiver;
            quote!(#receiver.#name())
        } else if projection.routed_input {
            let receiver = projection.expression.receiver;
            let choice = self.state_choice(selector, |condition| {
                self.expr_in(condition, projection.expression)
            })?;
            quote!(#receiver.__state.__binding_lifetime.input_state(#owner, || #choice))
        } else if projection.expression.repeat_parameters {
            projection.selectors.borrow_mut().insert(owner, selector);
            quote!(#name())
        } else {
            self.state_choice(selector, |condition| {
                self.expr_in(condition, projection.expression)
            })?
        };
        let mut arms = TokenStream::new();
        for case in cases {
            let case = StateCaseRef::from_operation(case)?;
            let index = case.index;
            let value = case
                .value
                .defining_operation()
                .ok_or("state value has no definition")?;
            let value = map(self.expr_in(value, projection.expression)?);
            arms.extend(quote!(#index => #value,));
        }
        Ok(quote!(match #selected { #arms _ => #base }))
    }

    pub(super) fn render_view_empty_state(
        &self,
        view: OperationRef<'a>,
        scope: &VisualScope<'_>,
        out: &mut TokenStream,
        next: &mut usize,
        name: &Ident,
        model: Option<&TokenStream>,
    ) -> Result<(), String> {
        if xrack_resources::visual::keyed_list(view) {
            let index = list_selection_index_method(element_key(view)?);
            out.extend(quote!(#name.write_input(::xrack_runtime::PropertyId::CURRENT_INDEX, self.#index());));
        }
        if list_multi_selection(view)
            && let Some(model) = model
        {
            let selection = list_selection_field(element_key(view)?);
            out.extend(quote!(self.__state.#selection.populate_list_scene(&mut #name, #model);));
        }
        if self.key_scroll_targets.contains(element_key(view)?) {
            let locator = list_key_locator_method(element_key(view)?);
            out.extend(quote!(#name.set_row_locator(Some(self.#locator()));));
        }
        if let Some(slot) = empty_state(view) {
            let mut content = TokenStream::new();
            let child = self.render(slot, scope, &mut content, next)?;
            out.extend(quote! {
                if #name.list_view().metrics.is_some_and(|list| list.row_count == 0) {
                    #content
                    #name.push_child(#child);
                }
            });
        }
        Ok(())
    }

    pub(super) fn table_column_order_value(
        &self,
        table: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        if table_has_managed_columns(table) {
            let ranks = table_columns(table)
                .map(|column| self.binding_value_or(column, "__column-rank", quote!(-1i64)))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(quote!(::xrack_runtime::TableColumnOrder::from_ranks(&[#(#ranks),*])))
        } else {
            let order = table_order_field(element_key(table)?);
            Ok(quote!(self.__state.#order.get(::core::default::Default::default)))
        }
    }

    pub(super) fn render_table_header(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        out: &mut TokenStream,
        next: &mut usize,
        name: &Ident,
        model: &TokenStream,
    ) -> Result<(), String> {
        let columns = table_columns(element)
            .map(|column| self.render(column, scope, out, next))
            .collect::<Result<Vec<_>, _>>()?;
        let key = element_key(element)?;
        let sort = table_sort_field(key);
        let widths = table_widths_field(key);
        let column_order = self.table_column_order_value(element)?;
        let heights = table_row_heights_field(key);
        let selection = table_selection_field(key);
        let base = quote!(::xrack_runtime::ListMetrics::row_height(&#name));
        let geometry =
            if let Some(projected) = self.project_row_heights(element, name, model, None)? {
                quote!(self.__state.#heights.snapshot_over(#model, #base, #projected))
            } else {
                quote!(self.__state.#heights.snapshot(#model, #base))
            };
        out.extend(quote! {
            #name.table_view_mut().header = Some(::xrack_runtime::TableHeader {
                columns: ::std::rc::Rc::from([#(#columns.into_shared()),*]),
                sort: self.__state.#sort.get(|| None),
                column_widths: self.__state.#widths.get(::std::vec::Vec::new).into(),
            });
            #name.set_table_column_order(&(#column_order));
            #name.list_view_mut().row_heights = #geometry;
            self.__state.#selection.populate_scene(&mut #name, #model);
        });
        Ok(())
    }

    pub(super) fn record_field_type(&self, record: Box<str>, path: &str) -> Result<Type, String> {
        let mut ty = Type::Record(record);
        for name in path.split('.') {
            let Type::Record(record) = ty else {
                return Err(format!("missing verified record field {path}"));
            };
            ty = self.records[record.as_ref()]
                .iter()
                .find(|field| field.name == name)
                .ok_or_else(|| format!("missing verified record field {path}"))?
                .ty
                .clone();
        }
        Ok(ty)
    }

    pub(super) fn record_field_binding(
        &self,
        element: OperationRef<'a>,
        name: &str,
    ) -> Result<Option<String>, String> {
        xrack_mlir::record_role(element, name)
    }

    pub(super) fn project_row_heights(
        &self,
        element: OperationRef<'a>,
        node: &Ident,
        model: &TokenStream,
        tree: Option<&TokenStream>,
    ) -> Result<Option<TokenStream>, String> {
        let Some(field) = self.record_field_binding(element, "row-height-field")? else {
            return Ok(None);
        };
        let field = field_access(field.split('.'));
        let projection = row_height_projection_field(element_key(element)?);
        let base = quote!(::xrack_runtime::ListMetrics::row_height(&#node));
        let value = if matches!(
            element.require_item_kind(),
            Ok(ItemKind::TableView | ItemKind::StandardTableView)
        ) || has_list_visibility(element)
        {
            quote!(self.__state.#projection.table_snapshot((#model).source(), #base, (#model).positions(), |row| row #field))
        } else if let Some(tree) = tree {
            quote!(self.__state.#projection.tree_snapshot(#model, #base, #tree, |row| row #field))
        } else {
            quote!(self.__state.#projection.snapshot(#model, #base, |row| row #field))
        };
        Ok(Some(value))
    }

    pub(super) fn project_list_sections(
        &self,
        element: OperationRef<'a>,
        node: &Ident,
        model: &TokenStream,
    ) -> Result<TokenStream, String> {
        let Some(field) = self.record_field_binding(element, "section-field")? else {
            return Ok(TokenStream::new());
        };
        let field = field_access(field.split('.'));
        let state = format_ident!("__list_sections_{}", rust_key(element_key(element)?));
        let project = quote!(|row| (row #field).as_str());
        let projection = if has_list_visibility(element) {
            quote!(self.__state.#state.snapshot((#model).source(), Some((#model).positions()), #project))
        } else {
            quote!(self.__state.#state.snapshot(#model, None, #project))
        };
        Ok(quote!(#node.list_view_mut().sections = Some(#projection);))
    }

    pub(super) fn list_text_search(
        &self,
        element: OperationRef<'a>,
        node: &Ident,
        model: &TokenStream,
    ) -> Result<TokenStream, String> {
        if !matches!(
            element.require_item_kind(),
            Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
        ) {
            return Ok(TokenStream::new());
        }
        let field = self.record_field_binding(element, "typeahead-field")?;
        if field.is_none()
            && !element
                .children_of(OperationKind::Bind)
                .any(|binding| binding.property_id() == Some(Prop::TYPEAHEAD_ENABLED))
        {
            return Ok(TokenStream::new());
        }
        let standard = element.require_item_kind() == Ok(ItemKind::StandardListView);
        let binding = if standard {
            model_binding(element)
        } else {
            Some(self.list_template(element)?.1)
        };
        let Some(binding) = binding else {
            return Ok(TokenStream::new());
        };
        let default_enabled = field.is_some();
        let label = match value_type(self.operand(binding, 0)?)? {
            Type::StringList => quote!(|row| row.as_str()),
            Type::RecordList(_) => {
                let field = if standard {
                    field
                        .or(self.record_field_binding(element, "text-role")?)
                        .or_else(|| Some("text".into()))
                } else {
                    field
                };
                let Some(field) = field else {
                    return Ok(TokenStream::new());
                };
                let field = field_access(field.split('.'));
                quote!(|row| (row #field).as_str())
            }
            _ => return Ok(TokenStream::new()),
        };
        let (source, order) = if has_list_visibility(element) {
            (
                quote!((#model).source().clone()),
                quote!(Some((#model).positions().clone())),
            )
        } else {
            (quote!((*#model).clone()), quote!(None))
        };
        Ok(quote! {
            if #node.boolean("typeahead-enabled", #default_enabled) {
                #node.set_list_text_search(Some(::xrack_runtime::ListTextSearch::new(#source, #order, #label)));
            }
        })
    }

    pub(super) fn table_model(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let rows = self.table_rows_model(element)?;
        Ok(quote!(&#rows))
    }

    pub(super) fn table_rows_model(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        self.table_rows_model_in(element, &quote!(self))
    }

    fn table_rows_model_in(
        &self,
        element: OperationRef<'a>,
        receiver: &TokenStream,
    ) -> Result<TokenStream, String> {
        if element.require_item_kind() == Ok(ItemKind::StandardTableView)
            || element
                .children_of(OperationKind::Bind)
                .any(|binding| binding.property_id() == Some(Prop::ROW_VISIBLE_FIELD))
        {
            let rows = table_rows_model_method(element_key(element)?);
            return Ok(quote!(#receiver.#rows()));
        }
        let source = self.repeated_view_source_model(element, receiver)?;
        let order = table_row_order_field(element_key(element)?);
        Ok(quote!(#receiver.__state.#order.rows(#source)))
    }

    pub(super) fn editable_table_rows_model(
        &self,
        table: OperationRef<'a>,
        receiver: &TokenStream,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let projection = TableProjection::for_input(receiver);
        let available = if is_root {
            let enabled = self.row_binding_or(table, "enabled", quote!(true), &projection)?;
            let conditions = self.row_conditions_met(table, &projection)?;
            let visible = self.row_binding_or(table, "visible", quote!(true), &projection)?;
            quote!((#enabled) && (#conditions) && #receiver.__state.__binding_lifetime.input_root_visible(|| #visible))
        } else {
            self.element_allows_editing(table, &projection)?
        };
        let rows = self.table_rows_model_in(table, receiver)?;
        Ok(quote!((#available).then(|| #rows)))
    }

    pub(super) fn table_action_rows_model(
        &self,
        table: OperationRef<'a>,
        flag: &str,
        column_order: &TokenStream,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        let enabled = self.row_binding_or(table, flag, quote!(false), &projection)?;
        let available = self.element_allows_routed_input(table, is_root, &projection)?;
        let order = self.table_column_order_value(table)?;
        let rows = self.table_rows_model(table)?;
        Ok(quote! {
            ((#enabled) && (#available)
                && (#order).eq(#column_order))
                .then(|| #rows)
        })
    }

    pub(super) fn view_source_model(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        if element.require_item_kind() == Ok(ItemKind::StandardTableView) {
            let model = self.standard_table_model(element, &self.visuals)?;
            Ok(quote!(::std::rc::Rc::new(#model)))
        } else if element.require_item_kind() == Ok(ItemKind::StandardListView) {
            let model = model_binding(element)
                .map(|binding| self.visual_value(binding, &self.visuals))
                .transpose()?
                .unwrap_or_else(|| quote!(<::xrack_runtime::VecModel<::std::string::String> as ::core::default::Default>::default()));
            Ok(quote!(::std::rc::Rc::new(#model)))
        } else {
            self.repeated_view_source_model(element, &quote!(self))
        }
    }

    fn repeated_view_source_model(
        &self,
        element: OperationRef<'a>,
        receiver: &TokenStream,
    ) -> Result<TokenStream, String> {
        let (row, repeat) = self.list_template(element)?;
        let repeater = repeat_field(self.visuals.repeats[element_key(row)?].index());
        let model = self.expr_in(self.operand(repeat, 0)?, ExpressionContext::new(receiver))?;
        Ok(quote!(#receiver.__state.__visuals.#repeater.resolve_model(|| #model)))
    }

    pub(super) fn view_index_body(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let key = element_key(element)?;
        if element.require_item_kind() == Ok(ItemKind::TreeView) {
            let snapshot = tree_snapshot_method(key);
            return Ok(quote! {
                self.#snapshot().view_index(index, direction)
            });
        }
        if let Some(model) = self.projected_view_model(element)? {
            Ok(quote! {
                (#model).positions().view_index(index, direction)
            })
        } else {
            let model = self.view_source_model(element)?;
            Ok(quote!((index < ::xrack_runtime::ListModel::row_count(&*#model)).then_some(index)))
        }
    }

    fn projected_view_model(
        &self,
        element: OperationRef<'a>,
    ) -> Result<Option<TokenStream>, String> {
        if matches!(
            element.require_item_kind(),
            Ok(ItemKind::TableView | ItemKind::StandardTableView)
        ) {
            Ok(Some(self.table_model(element)?))
        } else if has_list_visibility(element) {
            let model = visible_list_model(element_key(element)?);
            Ok(Some(quote!(&self.#model())))
        } else {
            Ok(None)
        }
    }

    pub(super) fn view_count_body(&self, view: OperationRef<'a>) -> Result<TokenStream, String> {
        let model = self.view_source_model(view)?;
        let source = quote!(::xrack_runtime::ListModel::row_count(&*#model));
        let rows = if view.require_item_kind() == Ok(ItemKind::TreeView) {
            let snapshot = tree_snapshot_method(element_key(view)?);
            quote!(self.#snapshot().rows().len())
        } else if let Some(model) = self.projected_view_model(view)? {
            quote!((#model).positions().row_count())
        } else {
            source.clone()
        };
        Ok(quote!((if source { #source } else { #rows }) as ::core::primitive::i64))
    }
}
