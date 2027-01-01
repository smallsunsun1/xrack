use super::*;

impl<'a> Generator<'a> {
    pub(super) fn table_action(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let key = element_key(element)?;
        let field = table_sort_field(key);
        let sort_table = table_sort_method(key);
        let widths = table_widths_field(key);
        let column_order = self.table_column_order_value(element)?;
        let move_column = table_move_method(key);
        let move_row = table_move_row_method(key);
        let heights = table_row_heights_field(key);
        let rows = self.table_rows_model(element)?;
        let select = table_selection_input_method(key);
        let drag_flags = [
            "resizable-columns",
            "resizable-rows",
            "movable-columns",
            "movable-rows",
        ]
        .into_iter()
        .map(|name| {
            let value = self.binding_value_or(element, name, quote!(false))?;
            Ok(quote!(#name => #value,))
        })
        .collect::<Result<TokenStream, String>>()?;
        let resize_columns = table_columns(element)
            .enumerate()
            .map(|(index, column)| {
                let value = self.binding_value_or(column, "resizable", quote!(true))?;
                Ok(quote!(#index => #value,))
            })
            .collect::<Result<TokenStream, String>>()?;
        Ok(quote!({
            if matches!(action, ::xrack_runtime::ControlAction::Select(_) | ::xrack_runtime::ControlAction::TableSelection(_)) {
                return self.#select(node, action, input);
            }
            if !::xrack_runtime::table_drag_available(
                node, input,
                |name| match name { #drag_flags _ => false },
                |column| match column { #resize_columns _ => false },
            ) { return false; }
            if let ::xrack_runtime::ControlAction::MoveRow { from, to, .. } = action {
                return self.#move_row(from as ::core::primitive::i64, to as ::core::primitive::i64, Some(input));
            }
            use ::xrack_runtime::TableHeaderAction;
            let Some((action, rows)) = TableHeaderAction::prepare(
                node, input, action,
                || self.__state.#field.get(|| None),
                || #column_order,
                || #rows,
            ) else { return false; };
            match action {
                TableHeaderAction::ResizeRow { row, key, height } => {
                    self.__state.#heights.set(&rows, row, Some(key), ::core::primitive::f64::from(height))
                }
                TableHeaderAction::MoveColumn { from, to } => {
                    self.#move_column(from as ::core::primitive::i64, to as ::core::primitive::i64, Some(input))
                }
                TableHeaderAction::ResizeColumn { column, width } => {
                    ::xrack_runtime::resize_table_column(&self.__state.#widths, column, width)
                }
                TableHeaderAction::Sort(sort) => self.#sort_table(Some(sort), Some(input)),
            }
        }))
    }

    pub(super) fn list_action(
        &self,
        element: OperationRef<'a>,
        kind: ItemKind,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let stamp = if has_list_visibility(element) {
            let model = visible_list_model(element_key(element)?);
            quote!(Some(self.#model().positions().stamp()))
        } else if kind == ItemKind::StandardListView {
            if let Some(binding) = model_binding(element) {
                let model = self.visual_value(binding, &self.visuals)?;
                quote!(Some(::xrack_runtime::ListModel::structure_stamp(&#model)))
            } else {
                quote!(None)
            }
        } else {
            let (row, repeat) = self.list_template(element)?;
            let field = repeat_field(self.visuals.repeats[element_key(row)?].index());
            let model = self.expr(self.operand(repeat, 0)?)?;
            quote!(Some(self.__state.__visuals.#field.with_model(
                || #model,
                ::xrack_runtime::ListModel::structure_stamp,
            )))
        };
        let current = self.list_selection_index(element)?;
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        let available = self.element_allows_routed_input(element, is_root, &projection)?;
        let value = quote!(__xr_index);
        let (prepare, selected) = match self.list_selection_value(element, &value)? {
            Some(key) => (
                quote!(let Some(__xr_selection) = input.prepare(|| true, || #key) else { return false; };),
                quote!(__xr_selection),
            ),
            None => (TokenStream::new(), value.clone()),
        };
        let set = self.set_control(element, &selected)?;
        let event = self.typed_event(element, "changed", &value)?;
        let extended = self.list_selection_input(element, &available, &current, &projection)?;
        Ok(quote!({
            #extended
            let ::xrack_runtime::ControlAction::Select(index) = action else { return false; };
            let ::core::option::Option::Some(__xr_index) = ::xrack_runtime::prepare_index_selection(
                index, || #available,
                |_| ::xrack_runtime::ListMetrics::has_row_in_model(node, index, #stamp),
                || #current,
            ) else { return false; };
            #prepare
            if !input.is_current() { return false; }
            #set
            #event
            true
        }))
    }
}
