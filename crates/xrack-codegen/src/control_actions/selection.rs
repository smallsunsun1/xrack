use super::*;

impl<'a> Generator<'a> {
    pub(super) fn radio_option_action(
        &self,
        element: OperationRef<'a>,
        kind: ItemKind,
    ) -> Result<TokenStream, String> {
        let key = radio_group_ref(element).ok_or("missing ButtonGroup reference")?;
        let group = *self.elements.get(key).ok_or("unknown ButtonGroup")?;
        let (property, ty) = controlled_property(group).ok_or("missing ButtonGroup selection")?;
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
        Ok(quote!({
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
        }))
    }

    fn selection_sources(
        &self,
        element: OperationRef<'a>,
        radio: bool,
    ) -> Result<(TokenStream, TokenStream), String> {
        Ok(
            if radio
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
            },
        )
    }

    fn tab_reselection(
        &self,
        element: OperationRef<'a>,
    ) -> Result<(TokenStream, TokenStream), String> {
        Ok(
            if element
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
            },
        )
    }

    fn tab_close_action(
        &self,
        element: OperationRef<'a>,
        behavior: Behavior,
        model_current: &TokenStream,
    ) -> Result<TokenStream, String> {
        Ok(
            if behavior == Behavior::TabGroup
                && element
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
            },
        )
    }

    pub(super) fn group_action(
        &self,
        element: OperationRef<'a>,
        behavior: Behavior,
    ) -> Result<TokenStream, String> {
        let radio = behavior == Behavior::RadioGroup;
        let (model_current, read_option) = self.selection_sources(element, radio)?;
        let (property, ty) = controlled_property(element).ok_or("missing group selection")?;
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
        let (reselect_pattern, reselect) = self.tab_reselection(element)?;
        let move_tab = if behavior == Behavior::TabGroup
            && element
                .children_of(OperationKind::Bind)
                .any(|bind| bind.property_id() == Some(Prop::REORDERABLE))
        {
            self.tab_move_arm(element)?
        } else {
            TokenStream::new()
        };
        let close_tab = self.tab_close_action(element, behavior, &model_current)?;
        Ok(quote!({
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
        }))
    }

    pub(super) fn wheel_action(
        &self,
        element: OperationRef<'a>,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let available = self.control_available(element, is_root)?;
        let changed = self.typed_event(element, "changed", &quote!(__xr_index))?;
        if let Some(combo) = self.record_combos.get(element_key(element)?) {
            let ty = self.record_field_type(combo.record.clone(), &combo.value)?;
            let variant = combo_value_variant(&ty)?;
            let items = self.combo_items(element, combo, &self.visuals)?;
            let (stored, ty) = controlled_property(element).ok_or("missing Tumbler selection")?;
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
            let selected = self.typed_event(element, "value-selected", &quote!(__xr_value))?;
            Ok(quote!({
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
            }))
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
            Ok(quote!({
                let ::core::option::Option::Some(__xr_index) = ::xrack_runtime::Tumbler::prepare_selection(
                    node, action, || #available, || #items, || #count, || #current,
                ) else {
                    return false;
                };
                if !input.is_current() { return false; }
                #set
                #changed
                true
            }))
        }
    }

    pub(super) fn indexed_selection_action(
        &self,
        element: OperationRef<'a>,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let value = quote!(__xr_index);
        let set = self.set_control(element, &value)?;
        let changed = self.typed_event(element, "changed", &value)?;
        let current = self.control_value(element, "current-index", Type::Int)?;
        let count = self.binding_value_or(element, "count", quote!(0_i64))?;
        let interactive = self.binding_value_or(element, "interactive", quote!(false))?;
        let available = self.control_available(element, is_root)?;
        Ok(quote!({
            let ::xrack_runtime::ControlAction::Select(index) = action else { return false; };
            ::xrack_runtime::apply_index_selection(
                input, index, || (#available) && (#interactive), || #count, || #current,
                |__xr_index| { #set true },
                |__xr_index| { #changed },
            )
        }))
    }
}
