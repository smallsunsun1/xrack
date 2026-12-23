use super::*;
use xrack_runtime::ControlBehavior as B;

impl<'a> Generator<'a> {
    pub(super) fn control_view_settings(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        properties: &[&str],
    ) -> Result<Vec<TokenStream>, String> {
        element
            .children_of(OperationKind::Bind)
            .filter_map(|binding| {
                let name = binding.attribute("name")?;
                properties.contains(&name).then_some((name, binding))
            })
            .map(|(name, binding)| {
                let value = self.visual_value(binding, scope)?;
                Ok(quote! {
                    #name => ::core::option::Option::Some(::xrack_runtime::Value::from(#value)),
                })
            })
            .collect()
    }

    pub(super) fn row_numeric_preparation(
        &self,
        nodes: &[OperationRef<'a>],
        model: OperationRef<'a>,
        repeat: &RepeatScope<'_>,
        operand: OperationRef<'a>,
        guard: &TokenStream,
        field_current: &TokenStream,
        history: &TokenStream,
        projected_tree: bool,
    ) -> Result<TokenStream, String> {
        let editor = *nodes.last().ok_or("missing numeric row editor")?;
        let available = self.row_input_available(nodes, &repeat.row, false, &quote!(input))?;
        let parameters = RepeatRef::from_operation(model)?;
        let item = parameter_ident(parameters.item);
        let index_binding = parameters.index.map(|name| {
            let index = parameter_ident(name);
            quote!(let #index = __xr_row_index;)
        });
        let repeater = repeat_field(repeat.index());
        let row = row_local(repeat.index());
        let source = self.expr(self.operand(model, 0)?)?;
        let kind = editor.require_item_kind()?;
        let range = matches!(kind.behavior(), B::Slider | B::Dial);
        let properties = if range {
            xrack_runtime::range_view_properties(kind)
        } else {
            xrack_runtime::SPIN_VIEW_PROPERTIES
        };
        let settings = self.control_view_settings(editor, &repeat.row, properties)?;
        let (event, prepare) = if range {
            (
                quote!(::xrack_runtime::RoutedEvent::Range(__xr_action)),
                quote! {
                    ::xrack_runtime::prepare_range_view(
                        __xr_node, *__xr_action, __xr_available, __xr_read,
                        || input.prepare(|| true, || ::core::option::Option::Some(#history)),
                    ).flatten()
                },
            )
        } else {
            let value = self.visual_expr(operand, &repeat.row)?;
            (
                quote!(::xrack_runtime::RoutedEvent::Control(
                    ::xrack_runtime::ControlAction::Spin(__xr_action)
                )),
                quote! {
                    ::xrack_runtime::prepare_spin_view(
                        __xr_node, *__xr_action, __xr_available,
                        || ::xrack_runtime::Value::from(#value),
                        __xr_read,
                        || input.prepare(|| true, || ::core::option::Option::Some(#history)),
                    )
                },
            )
        };
        let row_model = if projected_tree {
            quote!(&source)
        } else {
            quote!(&__xr_repeater.resolve_model(|| #source))
        };
        let live_source = if projected_tree {
            quote!(__xr_model)
        } else {
            quote!(&__xr_repeater.resolve_model(|| #source))
        };
        Ok(quote! {{
            let #event = action else {
                return ::core::option::Option::None;
            };
            let __xr_source_index = index;
            let __xr_repeater = &self.__state.__visuals.#repeater;
            let __xr_node = cell;
            let __xr_live_row = || {
                let index = visual_index;
                #guard
                ::core::option::Option::Some(index)
            };
            let __xr_model = #row_model;
            __xr_repeater.with_resolved_row_state(
                __xr_model, index, key,
                |#item, __xr_row_index, #row| {
                    #index_binding
                    let __xr_available = || {
                        if __xr_live_row() != ::core::option::Option::Some(__xr_source_index) {
                            return false;
                        }
                        ::xrack_runtime::ListModel::contents_stamp(&**#live_source);
                        (#available) && (#field_current)
                    };
                    let __xr_read = |__xr_property: &::core::primitive::str| match __xr_property {
                        #(#settings)* _ => ::core::option::Option::None,
                    };
                    #prepare
                },
            ).flatten()
        }})
    }

    fn range_view_preparation(
        &self,
        element: OperationRef<'a>,
        path: &[usize],
        values: TokenStream,
    ) -> Result<TokenStream, String> {
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        let available = self.element_allows_routed_input(element, path.is_empty(), &projection)?;
        let settings = self.control_view_settings(
            element,
            &self.visuals,
            xrack_runtime::range_view_properties(element.require_item_kind()?),
        )?;
        Ok(quote! {
            ::xrack_runtime::prepare_range_view(
                node, action, || #available,
                |name| match name { #(#settings)* _ => ::core::option::Option::None },
                || #values,
            )
        })
    }

    fn range_with_live_bounds(
        &self,
        element: OperationRef<'a>,
        range: TokenStream,
    ) -> Result<TokenStream, String> {
        let minimum = self.binding_value_or(element, "minimum", quote!(0.0_f64))?;
        let maximum = self.binding_value_or(element, "maximum", quote!(100.0_f64))?;
        Ok(quote!((#range).with_bounds(#minimum, #maximum)))
    }

    pub(super) fn range_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            return Ok(());
        }
        if matches!(
            element.item_kind().map(ItemKind::behavior),
            Some(B::Slider | B::Dial)
        ) {
            let current = self.control_value(element, "value", Type::Float)?;
            let prepared = self.range_view_preparation(element, path, current.clone())?;
            let set = self.set_control(element, &quote!(value))?;
            let changed = self.typed_event(element, "changed", &quote!(value))?;
            let released = self.typed_event(element, "released", &quote!(value))?;
            let released = if released.is_empty() {
                released
            } else {
                let live_range = self.range_with_live_bounds(element, quote!(range))?;
                quote! {
                    let value = (#live_range).with_value(#current).value();
                    #released
                }
            };
            out.extend(quote! {
                [#(#path),*] => {
                    let ::core::option::Option::Some(current) = #prepared else {
                        return false;
                    };
                    if !input.is_current() { return false; }
                    let range = ::xrack_runtime::SliderRange::from_node(node).with_value(current);
                    action.deliver(
                        range.apply(action),
                        |value| { #set #changed },
                        || { #released },
                    )
                },
            });
        } else if element.item_kind().map(ItemKind::behavior) == Some(B::ScrollBar)
            && element
                .children_of(OperationKind::ScrollTarget)
                .next()
                .is_none()
        {
            let position = self.control_value(element, "position", Type::Float)?;
            let prepared = self.range_view_preparation(element, path, position)?;
            let set = self.set_control(element, &quote!(value))?;
            let changed = self.typed_event(element, "changed", &quote!(value))?;
            out.extend(quote! {
                [#(#path),*] => {
                    if !node.boolean("interactive", true) { return false; }
                    let ::core::option::Option::Some(position) = #prepared else {
                        return false;
                    };
                    if !input.is_current() { return false; }
                    let range = ::xrack_runtime::ScrollBarRange::from_node(node).with_position(position);
                    let Some(value) = range.apply(action) else { return false; };
                    #set
                    #changed
                    true
                },
            });
        } else if element.item_kind().map(ItemKind::behavior) == Some(B::ColorPickerPopup) {
            let popup = picker_field(element_key(element)?);
            let show_alpha = self.binding_value_or(element, "show-alpha", quote!(false))?;
            let show_plane = self.binding_value_or(element, "show-color-plane", quote!(false))?;
            out.extend(quote! {
                [#(#path,)* 0, 0, 5, ..] => self.__state.#popup.accepts_input(node, input)
                    && (#show_plane) && input.is_current() && self.__state.#popup.adjust_plane(node, action),
                [#(#path,)* 0, 0, ..] => {
                    if !self.__state.#popup.accepts_input(node, input) { return false; }
                    let show_alpha = #show_alpha;
                    input.is_current() && self.__state.#popup.slide(show_alpha, node, action)
                },
            });
        } else if element.item_kind().map(ItemKind::behavior) == Some(B::RangeSlider) {
            let lower = self.control_value(element, "lower-value", Type::Float)?;
            let upper = self.control_value(element, "upper-value", Type::Float)?;
            let prepared = self.range_view_preparation(element, path, quote!([#lower, #upper]))?;
            let set_lower =
                self.set_control_property(element, "lower-value", &quote!(next_lower))?;
            let set_upper =
                self.set_control_property(element, "upper-value", &quote!(next_upper))?;
            let values = [quote!(__xr_lower), quote!(__xr_upper)];
            let handler = |event| {
                let body = self.typed_event_values(element, event, &values)?;
                if body.is_empty() {
                    return Ok::<_, String>(body);
                }
                let live_range = self.range_with_live_bounds(
                    element,
                    quote!(::xrack_runtime::SliderRange::from_node(node)),
                )?;
                Ok(quote! {
                    let [__xr_lower, __xr_upper] =
                        ::xrack_runtime::SliderInterval::from_range(#live_range, #lower, #upper).values();
                    #body
                })
            };
            let changed = handler("changed")?;
            let released = handler("released")?;
            out.extend(quote! {
                [#(#path,)* handle @ (0 | 1)] => {
                    let ::core::option::Option::Some([raw_lower, raw_upper]) = #prepared else {
                        return false;
                    };
                    if !input.is_current() { return false; }
                    let interval = ::xrack_runtime::SliderInterval::from_values(node, raw_lower, raw_upper);
                    action.deliver(
                        interval.changed_values(*handle, action, [raw_lower, raw_upper]),
                        |[next_lower, next_upper]| {
                            if let ::core::option::Option::Some(next_lower) = next_lower { #set_lower }
                            if let ::core::option::Option::Some(next_upper) = next_upper { #set_upper }
                            #changed
                        },
                        || { #released },
                    )
                },
            });
        }
        for (index, child) in static_children(element) {
            path.push(index);
            self.range_arms(child, path, out)?;
            path.pop();
        }
        Ok(())
    }
}
