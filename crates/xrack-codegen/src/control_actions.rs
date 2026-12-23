use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn control_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            return Ok(());
        }
        match element.require_item_kind()? {
            ItemKind::TextInput | ItemKind::LineEdit | ItemKind::TextEdit | ItemKind::TextArea => {
                let accepts = self.text_acceptance_expression(element)?;
                out.extend(quote! {
                    [#(#path),*] => action == ::xrack_runtime::ControlAction::ValidateTextSubmission
                        && input.available(|| #accepts),
                });
            }
            ItemKind::Expander => {
                let change =
                    self.expander_change(element, &quote!(Some(input)), &quote!(Some(expanded)))?;
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::Expander(expanded) = action else { return false; };
                        #change
                    },
                });
            }
            ItemKind::Switch => out.extend(quote! {
                [#(#path),*] => matches!(action, ::xrack_runtime::ControlAction::SetSwitch(_))
                    && self.__dispatch_path(path, "clicked", input),
            }),
            ItemKind::StyledText if xrack_mlir::has_text_link_handler(element) => {
                let receiver = quote!(self);
                let activate =
                    self.text_link_activation(element, ExpressionContext::new(&receiver))?;
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::ActivateTextLink(index) = action else { return false; };
                        #activate
                    }
                });
            }

            kind @ (ItemKind::MenuItem
            | ItemKind::Button
            | ItemKind::ToolButton
            | ItemKind::RoundButton
            | ItemKind::Shortcut)
                if action_ref(element).is_some() =>
            {
                let activate =
                    action_activate_method(action_ref(element).ok_or("missing action reference")?);
                let expected = match kind {
                    ItemKind::MenuItem => quote!(ActivateMenuItem),
                    ItemKind::Shortcut => quote!(ActivateShortcut),
                    _ => quote!(ActivateAction),
                };
                out.extend(quote! {
                    [#(#path),*] => action == ::xrack_runtime::ControlAction::#expected
                        && self.#activate(|| true, Some(input)),
                });
            }
            ItemKind::Shortcut => {
                let activated = self.typed_event_values(element, "activated", &[])?;
                let ambiguous = self.typed_event_values(element, "activated-ambiguously", &[])?;
                out.extend(quote! {
                    [#(#path),*] => {
                        match action {
                            ::xrack_runtime::ControlAction::ActivateShortcut => { #activated }
                            ::xrack_runtime::ControlAction::AmbiguousShortcut => { #ambiguous }
                            _ => return false,
                        }
                        true
                    },
                });
            }
            ItemKind::MenuItem => {
                let checked = self.control_value(element, "checked", Type::Bool)?;
                let toggle = self.set_control(element, &quote!(__xr_next))?;
                let receiver = quote!(self);
                let projection = TableProjection::for_input(&receiver);
                let available =
                    self.element_allows_routed_input(element, path.is_empty(), &projection)?;
                let checkable = self.binding_value_or(element, "checkable", quote!(false))?;
                let activated = element
                    .children_of(OperationKind::Handler)
                    .find(|handler| handler.attr("name") == Ok("activated"))
                    .map(|handler| self.statements(handler))
                    .transpose()?
                    .unwrap_or_default();
                out.extend(quote! {
                    [#(#path),*] => {
                        if action != ::xrack_runtime::ControlAction::ActivateMenuItem { return false; }
                        let ::core::option::Option::Some(next) = ::xrack_runtime::prepare_action_activation(
                            || #available, || #checkable, || #checked,
                        ) else { return false; };
                        if !input.is_current() { return false; }
                        if let ::core::option::Option::Some(__xr_next) = next { #toggle }
                        #activated
                        true
                    },
                });
            }
            ItemKind::Dialog => {
                let open = self.control_value(element, "open", Type::Bool)?;
                let close = self.set_control(element, &quote!(false))?;
                let mut handlers = TokenStream::new();
                use xrack_runtime::DialogEvent;
                for (event, variant) in [
                    (DialogEvent::Accepted, quote!(Accepted)),
                    (DialogEvent::Rejected, quote!(Rejected)),
                    (DialogEvent::Applied, quote!(Applied)),
                    (DialogEvent::Reset, quote!(Reset)),
                    (DialogEvent::HelpRequested, quote!(HelpRequested)),
                    (DialogEvent::Discarded, quote!(Discarded)),
                ] {
                    let body = self.typed_event_values(element, event.handler(), &[])?;
                    handlers.extend(quote!(::xrack_runtime::DialogEvent::#variant => { #body },));
                }
                out.extend(quote! {
                    [#(#path),*] => ::xrack_runtime::DialogEvent::deliver(
                        action, input, || #open, || { #close }, |event| match event { #handlers },
                    ),
                });
            }
            ItemKind::Drawer => {
                let open = self.control_value(element, "open", Type::Bool)?;
                let set = self.set_control(element, &quote!(__xr_open))?;
                let opened = self.typed_event_values(element, "opened", &[])?;
                let closed = self.typed_event_values(element, "closed", &[])?;
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::Drawer(open) = action else { return false; };
                        ::xrack_runtime::set_overlay_open(
                            open, Some(input), || #open, |__xr_open| { #set },
                            |__xr_open| { if __xr_open { #opened } else { #closed } },
                        )
                    },
                });
            }
            ItemKind::ComboPopup if scene_children(element).next().is_some() => {
                out.extend(quote! {
                    [#(#path),*] => action == ::xrack_runtime::ControlAction::Popup(false)
                        && node.dismiss_combo_surface(input),
                });
            }
            ItemKind::PopupWindow => {
                let method = popup_method(element_key(element)?);
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::Popup(open) = action else { return false; };
                        self.#method(open, Some(input))
                    },
                });
            }
            ItemKind::SwipeDelegate => {
                let current = self.control_value(element, "open-side", Type::SwipeSide)?;
                let set = self.set_control(element, &quote!(__xr_side))?;
                let changed = self.typed_event(element, "changed", &quote!(__xr_side))?;
                let full_swiped = self.typed_event(element, "full-swiped", &quote!(__xr_side))?;
                let receiver = quote!(self);
                let projection = TableProjection::for_input(&receiver);
                let mut panels = TokenStream::new();
                let mut full_panels = TokenStream::new();
                for panel in scene_children(element) {
                    let kind = panel.require_item_kind()?;
                    if matches!(kind, ItemKind::SwipeLeft | ItemKind::SwipeRight) {
                        let visible =
                            self.row_binding_or(panel, "visible", quote!(true), &projection)?;
                        let enabled =
                            self.row_binding_or(panel, "enabled", quote!(true), &projection)?;
                        let flag = if kind == ItemKind::SwipeLeft {
                            "full-swipe-left"
                        } else {
                            "full-swipe-right"
                        };
                        let full =
                            self.row_binding_or(element, flag, quote!(false), &projection)?;
                        let variant = format_ident!("{}", kind.name());
                        panels.extend(quote!(::xrack_runtime::ItemKind::#variant => #visible,));
                        full_panels.extend(quote!(::xrack_runtime::ItemKind::#variant => (#visible) && (#enabled) && (#full),));
                    }
                }
                out.extend(quote! {
                    [#(#path),*] => {
                        if let ::xrack_runtime::ControlAction::FullSwipe { side: __xr_side, from } = action {
                            if node.swipe_side() != from || !node.allows_full_swipe(__xr_side)
                                || !input.available(|| #current == from && __xr_side.panel().is_some_and(|panel| match panel { #full_panels _ => false }))
                            {
                                return false;
                            }
                            #full_swiped
                            return true;
                        }
                        let ::xrack_runtime::ControlAction::SwipeDelegate(__xr_side) = action else { return false; };
                        if !::xrack_runtime::prepare_swipe_side(
                            node, __xr_side, input, || #current,
                            |panel| match panel { #panels _ => false },
                        ) {
                            return false;
                        }
                        #set
                        #changed
                        true
                    },
                });
            }
            kind @ (ItemKind::SpinBox | ItemKind::DoubleSpinBox) => {
                let (apply, ty) = if kind == ItemKind::DoubleSpinBox {
                    (
                        quote!(::xrack_runtime::decimal_spin_value_after),
                        Type::Float,
                    )
                } else {
                    (quote!(::xrack_runtime::spin_value_after), Type::Int)
                };
                let current = self.control_value(element, "value", ty)?;
                let set = self.set_control(element, &quote!(__xr_value))?;
                let edited = self.typed_event(element, "edited", &quote!(__xr_value))?;
                let receiver = quote!(self);
                let projection = TableProjection::for_input(&receiver);
                let available =
                    self.element_allows_routed_input(element, path.is_empty(), &projection)?;
                let settings = self.control_view_settings(
                    element,
                    &self.visuals,
                    xrack_runtime::SPIN_VIEW_PROPERTIES,
                )?;
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::Spin(action) = action else { return false; };
                        let Some(__xr_value) = #apply(node, action) else { return false; };
                        if !::xrack_runtime::spin_view_is_current(
                            node, action,
                            || #available,
                            || ::xrack_runtime::Value::from(#current),
                            |name| match name { #(#settings)* _ => ::core::option::Option::None },
                        ) {
                            return false;
                        }
                        if !input.is_current() { return false; }
                        #set
                        #edited
                        true
                    },
                });
            }
            ItemKind::TreeView => {
                let method = tree_input_method(element_key(element)?);
                out.extend(quote!([#(#path),*] => self.#method(node, input),));
            }
            ItemKind::TableView | ItemKind::StandardTableView => {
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
                out.extend(quote! {
                    [#(#path),*] => {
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
                                self.#move_column(from as ::core::primitive::i64, to as ::core::primitive::i64)
                            }
                            TableHeaderAction::ResizeColumn { column, width } => {
                                ::xrack_runtime::resize_table_column(&self.__state.#widths, column, width)
                            }
                            TableHeaderAction::Sort(sort) => self.#sort_table(Some(sort), Some(input)),
                        }
                    },
                });
            }
            kind @ (ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView) => {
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
                let available =
                    self.element_allows_routed_input(element, path.is_empty(), &projection)?;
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
                let extended =
                    self.list_selection_input(element, &available, &current, &projection)?;
                out.extend(quote! {
                    [#(#path),*] => {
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
                    },
                });
            }
            kind @ (ItemKind::RadioButton
            | ItemKind::Button
            | ItemKind::ToolButton
            | ItemKind::RoundButton)
                if radio_group_ref(element).is_some() =>
            {
                let key = radio_group_ref(element).ok_or("missing ButtonGroup reference")?;
                let group = *self.elements.get(key).ok_or("unknown ButtonGroup")?;
                let (property, ty) =
                    controlled_property(group).ok_or("missing ButtonGroup selection")?;
                let current = self.control_value(group, property, ty)?;
                let receiver = quote!(self);
                let projection = TableProjection::new(ExpressionContext::new(&receiver));
                let enabled = self.row_binding_or(group, "enabled", quote!(true), &projection)?;
                let label = self.live_radio_value(element, &self.visuals)?;
                let selection = if property == "current-value" {
                    quote!(Value)
                } else {
                    quote!(Index)
                };
                let next = if property == "current-value" {
                    quote!(__xr_value.clone())
                } else {
                    quote!(__xr_index as ::core::primitive::i64)
                };
                let set = self.set_control(group, &quote!(__xr_next))?;
                let selected = self.typed_event(group, "selected", &quote!(__xr_value))?;
                let toggled = self.typed_event_values(element, "toggled", &[])?;
                let clicked = self.typed_event_values(element, "clicked", &[])?;
                let push_button = kind.is_push_button();
                out.extend(quote! {
                    [#(#path),*] => {
                        if action != ::xrack_runtime::ControlAction::ActivateRadioOption { return false; }
                        let ::core::option::Option::Some((__xr_index, __xr_value, __xr_changed)) = ::xrack_runtime::prepare_button_group_option(
                            node, #key, input, || #enabled, || #label,
                            || ::xrack_runtime::ButtonGroupSelection::#selection(#current),
                        ) else { return false; };
                        if __xr_changed {
                            let __xr_next = #next;
                            #set
                            #toggled
                            #selected
                        }
                        let __xr_click = #push_button && matches!(input.event(), ::xrack_runtime::RoutedEvent::Dispatch("clicked"));
                        if __xr_click { #clicked }
                        __xr_changed || __xr_click
                    },
                });
            }
            ItemKind::RadioGroup | ItemKind::TabWidget | ItemKind::TabBar | ItemKind::SwipeView => {
                let radio = element.require_item_kind()? == ItemKind::RadioGroup;
                let (model_current, read_option) = if radio
                    && scene_children(element)
                        .any(|child| child.children_of(OperationKind::Repeat).next().is_some())
                {
                    self.radio_group_options(element)?
                } else {
                    let model = self
                        .group_option_model(element, &self.visuals)?
                        .map_or_else(
                            || quote!(::core::option::Option::Some(())),
                            |model| {
                                quote!({
                                    let model = #model;
                                    node.group_options_are_current(&*model).then_some(model)
                                })
                            },
                        );
                    (
                        model,
                        self.group_option_reader(
                            element,
                            GroupOptionRead::Select(radio || navigation_selects_by_value(element)),
                        )?,
                    )
                };
                let (property, ty) =
                    controlled_property(element).ok_or("missing group selection")?;
                let current = self.control_value(element, property, ty)?;
                let selection = if property == "current-value" {
                    quote!(Value)
                } else {
                    quote!(Index)
                };
                let value = if property == "current-value" {
                    quote!(__xr_label.clone())
                } else {
                    quote!(index as ::core::primitive::i64)
                };
                let set = self.set_control(element, &value)?;
                let event = if radio {
                    self.typed_event(element, "selected", &quote!(__xr_label))?
                } else {
                    self.typed_event(element, "changed", &quote!(index as ::core::primitive::i64))?
                };
                let (reselect_pattern, reselect) = if element
                    .children_of(OperationKind::Handler)
                    .any(|handler| handler.attr("name") == Ok("tab-reselected"))
                {
                    let event = self.typed_event(
                        element,
                        "tab-reselected",
                        &quote!(index as ::core::primitive::i64),
                    )?;
                    (
                        quote!(| ::xrack_runtime::ControlAction::ReselectTab(index)),
                        quote! {
                            if matches!(action, ::xrack_runtime::ControlAction::ReselectTab(_)) {
                                #event
                                return true;
                            }
                        },
                    )
                } else {
                    (TokenStream::new(), TokenStream::new())
                };
                let move_tab = if matches!(
                    element.item_kind(),
                    Some(ItemKind::TabBar | ItemKind::TabWidget)
                ) && element
                    .children_of(OperationKind::Bind)
                    .any(|bind| bind.property_id() == Some(Prop::REORDERABLE))
                {
                    self.tab_move_arm(element)?
                } else {
                    TokenStream::new()
                };
                let close_tab = if matches!(
                    element.item_kind(),
                    Some(ItemKind::TabBar | ItemKind::TabWidget)
                ) && element
                    .children_of(OperationKind::Handler)
                    .any(|handler| handler.attr("name") == Ok("tab-close-requested"))
                {
                    let read = self.group_option_reader(element, GroupOptionRead::Close)?;
                    let receiver = quote!(self);
                    let projection = TableProjection::for_input(&receiver);
                    let enabled =
                        self.row_binding_or(element, "tabs-closable", quote!(false), &projection)?;
                    let event = self.typed_event_values(
                        element,
                        "tab-close-requested",
                        &[quote!(request.index as i64), quote!(__xr_tab_value)],
                    )?;
                    quote! {
                        if let ::xrack_runtime::ControlAction::CloseTab(request) = action {
                            let __xr_tabs_closable = || #enabled;
                            let ::core::option::Option::Some(__xr_tab_value) =
                                ::xrack_runtime::prepare_tab_close(node, request, input, || #model_current, #read)
                                else { return false; };
                            #event
                            return true;
                        }
                    }
                } else {
                    TokenStream::new()
                };
                out.extend(quote! {
                    [#(#path),*] => {
                        #close_tab
                        #move_tab
                        let index = match action {
                            ::xrack_runtime::ControlAction::Select(index) #reselect_pattern => index,
                            _ => return false,
                        };
                        let ::core::option::Option::Some(__xr_label) = ::xrack_runtime::prepare_group_selection_with_model(
                            node, index, input, || #model_current,
                            || ::xrack_runtime::ButtonGroupSelection::#selection(#current), #read_option,
                        ) else { return false; };
                        #reselect
                        #set
                        #event
                        true
                    },
                });
            }
            ItemKind::SearchField => {
                let control = search_method(element_key(element)?, "control");
                out.extend(quote!([#(#path),*] => self.#control(node, action, input),));
            }
            ItemKind::DelayButton => {
                let current = self.control_value(element, "checked", Type::Bool)?;
                let set = self.set_control(element, &quote!(__xr_checked))?;
                let activated = self.typed_event_values(element, "activated", &[])?;
                let receiver = quote!(self);
                let projection = TableProjection::for_input(&receiver);
                let available =
                    self.element_allows_routed_input(element, path.is_empty(), &projection)?;
                let delay = element
                    .children_of(OperationKind::Bind)
                    .find(|binding| binding.property_id() == Some(Prop::DELAY))
                    .map(|binding| {
                        let value = self.visual_value(binding, &self.visuals)?;
                        Ok::<_, String>(quote!(::core::option::Option::Some(#value)))
                    })
                    .transpose()?
                    .unwrap_or_else(|| quote!(::core::option::Option::None));
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::DelayButton(__xr_checked) = action else { return false; };
                        if !::xrack_runtime::delay_button_transition_is_current(
                            node, __xr_checked, || #available, || #delay, || #current,
                        ) {
                            return false;
                        }
                        if !input.is_current() { return false; }
                        #set
                        if __xr_checked { #activated }
                        true
                    },
                });
            }
            ItemKind::Tumbler | ItemKind::PathView => {
                let receiver = quote!(self);
                let projection = TableProjection::for_input(&receiver);
                let available =
                    self.element_allows_routed_input(element, path.is_empty(), &projection)?;
                let changed = self.typed_event(element, "changed", &quote!(__xr_index))?;
                if let Some(combo) = self.record_combos.get(element_key(element)?) {
                    let ty = self.record_field_type(combo.record.clone(), &combo.value)?;
                    let variant = combo_value_variant(&ty)?;
                    let items = self.combo_items(element, combo, &self.visuals)?;
                    let (stored, ty) =
                        controlled_property(element).ok_or("missing Tumbler selection")?;
                    let current = self.control_value(element, stored, ty)?;
                    let (index, value, chosen) = if stored == "current-value" {
                        (
                            quote!(0),
                            quote!(::core::option::Option::Some(&::xrack_runtime::Value::from(#current))),
                            quote!(__xr_value.clone()),
                        )
                    } else {
                        (
                            quote!(#current),
                            quote!(::core::option::Option::None),
                            quote!(__xr_index),
                        )
                    };
                    let set = self.set_control(element, &chosen)?;
                    let selected =
                        self.typed_event(element, "value-selected", &quote!(__xr_value))?;
                    out.extend(quote! {
                        [#(#path),*] => {
                            if !(#available) { return false; }
                            let ::core::option::Option::Some((__xr_index, ::xrack_runtime::Value::#variant(__xr_value))) =
                                ::xrack_runtime::Tumbler::prepare_record_selection(
                                    node, action, #items, #index, #value,
                                )
                            else { return false; };
                            if !input.is_current() { return false; }
                            #set
                            #changed
                            #selected
                            true
                        },
                    });
                } else {
                    let current = self.control_value(element, "current-index", Type::Int)?;
                    let set = self.set_control(element, &quote!(__xr_index))?;
                    let items = if let Some(binding) = element
                        .children_of(OperationKind::Bind)
                        .find(|binding| binding.property_id() == Some(Prop::MODEL))
                    {
                        let model = self.visual_value(binding, &self.visuals)?;
                        quote! {
                            ::core::option::Option::Some(::xrack_runtime::TumblerItems::new(#model))
                        }
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    let count = self.binding_value_or(element, "count", quote!(0))?;
                    out.extend(quote! {
                    [#(#path),*] => {
                        let ::core::option::Option::Some(__xr_index) = ::xrack_runtime::Tumbler::prepare_selection(
                            node, action, || #available, || #items, || #count, || #current,
                        ) else {
                            return false;
                        };
                        if !input.is_current() { return false; }
                        #set
                        #changed
                        true
                    },
                });
                }
            }
            kind @ (ItemKind::Calendar | ItemKind::MonthGrid) => {
                let set_date = self.set_control_property(element, "date", &quote!(__xr_date))?;
                let set_month =
                    self.set_control_property(element, "display-month", &quote!(__xr_month))?;
                let date_changed = self.typed_event(element, "changed", &quote!(__xr_date))?;
                let month_changed =
                    self.typed_event(element, "month-changed", &quote!(__xr_month))?;
                let activated = if kind == ItemKind::MonthGrid {
                    self.typed_event(element, "activated", &quote!(__xr_activated))?
                } else {
                    TokenStream::new()
                };
                let minimum = self.binding_value_or(element, "minimum-date", quote!(fallback))?;
                let maximum = self.binding_value_or(element, "maximum-date", quote!(fallback))?;
                let date = self.control_value(element, "date", Type::Date)?;
                let month = self.control_value(element, "display-month", Type::Date)?;
                let week_start = self.binding_value_or(element, "week-start", quote!(1))?;
                let weekdays = self.disabled_calendar_weekdays(element)?;
                let dates = self.disabled_calendar_dates(element)?;
                let fixed_month = self.binding_value_or(element, "fixed-month", quote!(false))?;
                out.extend(quote! {
                    [#(#path),*] => {
                        use ::xrack_runtime::CalendarUpdate;
                        let ::xrack_runtime::ControlAction::Calendar(action) = action else { return false; };
                        if !::xrack_runtime::calendar_input_is_current(node, input, |name, fallback| match name {
                            "minimum-date" => #minimum,
                            "maximum-date" => #maximum,
                            "date" => #date,
                            "display-month" => #month,
                            _ => fallback,
                        }, || #week_start, || #weekdays, || #dates, || #fixed_month) || !input.is_current() {
                            return false;
                        }
                        ::xrack_runtime::apply_calendar_action(node, action, |update| match update {
                            CalendarUpdate::SetDate(__xr_date) => { #set_date }
                            CalendarUpdate::SetMonth(__xr_month) => { #set_month }
                            CalendarUpdate::DateChanged(__xr_date) => { #date_changed }
                            CalendarUpdate::MonthChanged(__xr_month) => { #month_changed }
                            CalendarUpdate::Activated(__xr_activated) => { #activated }
                        })
                    },
                });
            }
            ItemKind::TimePicker => {
                let current = self.control_value(element, "time", Type::Time)?;
                let options = self.time_picker_options(element)?;
                let set = self.set_control(element, &quote!(__xr_time))?;
                let changed = self.typed_event(element, "changed", &quote!(__xr_time))?;
                out.extend(quote! {
                    [#(#path,)* slot] => {
                        let Some(__xr_time) = ::xrack_runtime::TimePickerOptions::select_input(
                            node, *slot, action, input, || #options, || #current,
                        ) else { return false; };
                        #set
                        #changed
                        true
                    },
                });
            }
            kind @ (ItemKind::TimePickerPopup
            | ItemKind::DatePickerPopup
            | ItemKind::ColorPickerPopup
            | ItemKind::FontPickerPopup) => {
                let popup = picker_field(element_key(element)?);
                let close = self.set_control_property(element, "open", &quote!(false))?;
                let (property, _) = picker_value(kind).ok_or("missing picker value")?;
                let assignment = if kind == ItemKind::FontPickerPopup {
                    quote!(__xr_value.clone())
                } else {
                    quote!(__xr_value)
                };
                let set = self.set_control_property(element, property, &assignment)?;
                let accepted = self.typed_event(element, "accepted", &quote!(__xr_value))?;
                let canceled = self.typed_event_values(element, "canceled", &[])?;
                let finish = match kind {
                    ItemKind::TimePickerPopup => {
                        let options = self.time_picker_options(element)?;
                        out.extend(quote! {
                            [#(#path,)* 0, slot] => {
                                self.__state.#popup.edit_input(node, *slot, action, input, || #options)
                            },
                        });
                        quote!(self.__state.#popup.finish_input(node, role, input, || #options))
                    }
                    ItemKind::DatePickerPopup => {
                        let bounds = self.date_picker_bounds(element)?;
                        out.extend(quote! {
                            [#(#path,)* 0] => {
                                if !self.__state.#popup.accepts_input(node, input) { return false; }
                                let bounds = #bounds;
                                input.is_current() && self.__state.#popup.edit(bounds, node, action)
                            },
                        });
                        quote!(self.__state.#popup.finish_input(node, role, input, || #bounds))
                    }
                    ItemKind::FontPickerPopup => {
                        out.extend(quote! {
                            [#(#path,)* 0, 0, ..] => input.is_current() && self.__state.#popup.edit(node, action),
                        });
                        quote!(self.__state.#popup.finish_with_role(node, role))
                    }
                    _ => {
                        let show_alpha =
                            self.binding_value_or(element, "show-alpha", quote!(false))?;
                        out.extend(quote! {
                            [#(#path,)* 0, 0, ..] => {
                                let ::xrack_runtime::ControlAction::Spin(action) = action else { return false; };
                                if !self.__state.#popup.accepts_input(node, input) { return false; }
                                let show_alpha = #show_alpha;
                                input.is_current() && self.__state.#popup.spin(show_alpha, node, action)
                            },
                        });
                        quote!(self.__state.#popup.finish_input(node, role, input, || #show_alpha))
                    }
                };
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::Dialog(role) = action else { return false; };
                        let Some(__xr_value) = (#finish) else { return false; };
                        #close
                        match role {
                            ::xrack_runtime::DialogRole::Accept => { #set #accepted }
                            ::xrack_runtime::DialogRole::Reject => { #canceled }
                        }
                        true
                    },
                });
            }
            ItemKind::ComboBox => {
                let body = self.combo_actions(element, path.is_empty())?;
                out.extend(quote!([#(#path),*] => { #body },));
            }
            ItemKind::PageIndicator => {
                let value = quote!(__xr_index);
                let set = self.set_control(element, &value)?;
                let changed = self.typed_event(element, "changed", &value)?;
                let current = self.control_value(element, "current-index", Type::Int)?;
                let count = self.binding_value_or(element, "count", quote!(0_i64))?;
                let interactive = self.binding_value_or(element, "interactive", quote!(false))?;
                let receiver = quote!(self);
                let projection = TableProjection::for_input(&receiver);
                let available =
                    self.element_allows_routed_input(element, path.is_empty(), &projection)?;
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::Select(index) = action else { return false; };
                        let ::core::option::Option::Some(__xr_index) = ::xrack_runtime::prepare_index_selection(
                            index, || (#available) && (#interactive), |index| index < #count, || #current,
                        ) else { return false; };
                        if !input.is_current() { return false; }
                        #set
                        #changed
                        true
                    },
                });
            }
            ItemKind::StackView => {
                let method = stack_navigate_method(element_key(element)?);
                out.extend(quote! {
                    [#(#path),*] => {
                        let ::xrack_runtime::ControlAction::StackBack { revision } = action else { return false; };
                        if !node.stack.as_ref().is_some_and(|stack| stack.revision() == revision) {
                            return false;
                        }
                        self.#method(Some(revision), ::xrack_runtime::StackNavigation::Pop, Some(input))
                    },
                });
            }
            _ => {}
        }
        for (index, child) in static_children(element) {
            path.push(index);
            self.control_arms(child, path, out)?;
            path.pop();
        }
        Ok(())
    }
}
