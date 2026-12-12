use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn bind_button_groups(
        &self,
        groups: &GroupMembers<'a>,
        node: &Ident,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        for (&key, members) in groups {
            let group = *self.elements.get(key).ok_or("unknown ButtonGroup")?;
            let name = self.binding_value_or(
                group,
                "accessible-name",
                quote!(::std::string::String::new()),
            )?;
            let enabled = self.binding_value_or(group, "enabled", quote!(true))?;
            let paths = members.iter().map(|(path, _)| quote!(&[#(#path),*]));
            let selection = if non_exclusive_button_group(group) {
                quote!(::core::option::Option::None)
            } else {
                let (property, ty) =
                    controlled_property(group).ok_or("missing ButtonGroup selection")?;
                let current = self.control_value(group, property, ty)?;
                let mode = if property == "current-value" {
                    quote!(Value)
                } else {
                    quote!(Index)
                };
                quote!(::core::option::Option::Some(::xrack_runtime::ButtonGroupSelection::#mode(#current)))
            };
            out.extend(quote! {
                ::xrack_runtime::bind_button_group_options(
                    &mut #node, #key, &[#(#paths),*],
                    ::xrack_runtime::ButtonGroupOptions::read(|| #name, || #selection, || #enabled),
                );
            });
        }
        Ok(())
    }

    pub(super) fn declare_check_groups(
        &self,
        groups: &GroupMembers<'a>,
        fields: &mut TokenStream,
        defaults: &mut TokenStream,
        methods: &mut TokenStream,
    ) -> Result<(), String> {
        for (&key, _) in self
            .elements
            .iter()
            .filter(|(_, group)| non_exclusive_button_group(**group))
        {
            let mut values = Vec::new();
            let mut writes = TokenStream::new();
            for (_, member) in groups.get(key).into_iter().flatten() {
                let (property, ty) =
                    controlled_property(*member).ok_or("missing check group member property")?;
                let checked = ty == Type::Bool;
                let current = self.control_value(*member, property, ty)?;
                let read = if checked {
                    quote!(::xrack_runtime::CheckState::from(#current))
                } else {
                    current
                };
                let value = if checked {
                    quote!(state == ::xrack_runtime::CheckState::Checked)
                } else {
                    quote!(state)
                };
                values.push(read);
                writes.extend(self.set_control_property(*member, property, &value)?);
            }
            let read = check_group_method(key, "state");
            let set = check_group_method(key, "set");
            fields.extend(quote!(#read: ::xrack_runtime::Property<::xrack_runtime::CheckState>,));
            defaults.extend(quote!(#read: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #read(&self) -> ::xrack_runtime::CheckState {
                    self.__state.#read.get(|| ::xrack_runtime::summarize_checks(&[#(&|| #values),*]))
                }

                fn #set(&self, state: ::xrack_runtime::CheckState) {
                    if state == ::xrack_runtime::CheckState::PartiallyChecked { return; }
                    #writes
                }
            });
        }
        Ok(())
    }

    pub(super) fn range_position(
        &self,
        control: OperationRef<'a>,
        property: &str,
    ) -> Result<TokenStream, String> {
        let key = element_key(control)?;
        let handle = range_position_handle(key);
        if control.require_item_kind()? == ItemKind::ProgressIndicator {
            let receiver = quote!(self);
            let projection = TableProjection::new(ExpressionContext::new(&receiver));
            let number = |name, fallback| {
                let base = self.binding_value_or(control, name, fallback)?;
                self.row_state_value(control, name, base, &projection)
            };
            let minimum = number("minimum", quote!(0.0_f64))?;
            let maximum = number("maximum", quote!(1.0_f64))?;
            let value = number("progress", quote!(0.0_f64))?;
            let position =
                quote!(::xrack_runtime::ProgressRange::new(#minimum, #maximum, #value).position());
            return Ok(if property == "visual-position" {
                quote!(self.__state.#handle.visual_position(#position, ::xrack_runtime::Orientation::Horizontal))
            } else {
                position
            });
        }
        let interval = control.require_item_kind()? == ItemKind::RangeSlider;
        let min = self.binding_value_or(control, "minimum", quote!(0.0_f64))?;
        let max = self.binding_value_or(control, "maximum", quote!(100.0_f64))?;
        let live = if control.require_item_kind()? == ItemKind::Dial {
            quote!(true)
        } else {
            self.binding_value_or(control, "live", quote!(true))?
        };
        let step = self.binding_value_or(control, "step", quote!(1.0_f64))?;
        let snap = self.binding_value_or(
            control,
            "snap-mode",
            quote!(::xrack_runtime::ScrollSnapMode::None),
        )?;
        let committed = if interval {
            quote!(0.0_f64)
        } else {
            self.control_value(control, "value", Type::Float)?
        };
        let position = if interval {
            let low = self.control_value(control, "lower-value", Type::Float)?;
            let high = self.control_value(control, "upper-value", Type::Float)?;
            let index = usize::from(property.starts_with("upper"));
            quote! {
                __xr_handle.interval_position(
                    ::xrack_runtime::SliderInterval::from_range(__xr_axis, #low, #high), __xr_live, #index)
            }
        } else {
            quote!(__xr_handle.slider_position(__xr_axis, __xr_live))
        };
        let result = if property.contains("visual") {
            let orientation = self.binding_value_or(
                control,
                "orientation",
                quote!(::xrack_runtime::Orientation::Horizontal),
            )?;
            quote!(__xr_handle.visual_position(#position, #orientation))
        } else {
            position
        };
        Ok(quote! {
            let __xr_handle = &self.__state.#handle;
            let minimum = #min;
            let maximum = #max;
            let __xr_live = #live;
            let (step, snap) = if __xr_live {
                (1.0_f64, ::xrack_runtime::ScrollSnapMode::None)
            } else {
                (#step, #snap)
            };
            let __xr_axis = ::xrack_runtime::SliderRange::new(minimum, maximum, #committed, step, false, snap);
            #result
        })
    }

    pub(super) fn toggle_check_state(
        &self,
        control: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        if let Some(binding) = check_state_binding(control) {
            return self.visual_value(binding, &self.visuals);
        }
        if check_state_control(control) {
            return self.control_value(control, "check-state", Type::CheckState);
        }
        let checked = self.control_value(control, "checked", Type::Bool)?;
        Ok(quote!(::xrack_runtime::CheckState::from(#checked)))
    }

    pub(super) fn button_checked(&self, button: OperationRef<'a>) -> Result<TokenStream, String> {
        if let Some(action) = action_ref(button) {
            let checked = action_checked_method(action);
            return Ok(quote!(self.#checked(::core::option::Option::None)));
        }
        let Some(group_key) = radio_group_ref(button) else {
            return if controlled_property(button) == Some(("checked", Type::Bool)) {
                self.control_value(button, "checked", Type::Bool)
            } else {
                Ok(quote!(false))
            };
        };
        let group = self.elements[group_key];
        let root = self.elements[self.root_key];
        let groups = button_group_members(root);
        let members = &groups[group_key];
        let target = element_key(button)?;
        let (property, ty) = controlled_property(group).ok_or("missing ButtonGroup selection")?;
        let current = self.control_value(group, property, ty)?;
        if property == "current-index" {
            let index = members
                .iter()
                .position(|(_, member)| element_key(*member) == Ok(target))
                .ok_or("missing ButtonGroup option")? as i64;
            return Ok(quote!((#current) == #index));
        }

        let receiver = quote!(self);
        let projection = TableProjection::new(ExpressionContext::new(&receiver));
        let mut candidates = TokenStream::new();
        for (path, candidate) in members {
            let mounted = self.button_group_candidate_mounted(root, path, &projection)?;
            let property = if candidate
                .children_of(OperationKind::Bind)
                .any(|binding| binding.property_id() == Some(Prop::VALUE))
            {
                "value"
            } else {
                "text"
            };
            let value = self.row_binding_or(
                *candidate,
                property,
                quote!(::std::string::String::new()),
                &projection,
            )?;
            let matches_target = element_key(*candidate)? == target;
            candidates.extend(quote! {
                if (#mounted) && (#value) == __xr_current { return #matches_target; }
            });
            if matches_target {
                break;
            }
        }
        let selectors = self.input_selectors(&projection)?;
        Ok(quote! {
            let __xr_current = #current;
            if __xr_current.is_empty() { return false; }
            #selectors
            #candidates
            false
        })
    }

    fn button_group_candidate_mounted(
        &self,
        root: OperationRef<'a>,
        path: &[usize],
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        let ancestors = Self::row_path(root, path)?;
        let mut checks = Vec::new();
        for (depth, &element) in ancestors.iter().enumerate() {
            let kind = element.require_item_kind()?;
            let page = matches!(
                kind,
                ItemKind::Tab | ItemKind::StackPage | ItemKind::SwipePage | ItemKind::StackItem
            );
            checks.push(if page {
                self.element_allows_editing(element, projection)?
            } else {
                self.row_conditions_met(element, projection)?
            });
            let Some(&slot) = path.get(depth) else {
                continue;
            };
            if kind == ItemKind::StackView
                || kind == ItemKind::SwipeView
                || xrack_runtime::is_window_overlay(kind)
            {
                checks.push(self.row_binding_or(element, "visible", quote!(true), projection)?);
            }
            match kind {
                ItemKind::StackView => {
                    let snapshot = stack_snapshot_method(element_key(element)?);
                    let route = ancestors[depth + 1].attr("id")?;
                    checks.push(
                        quote!(self.#snapshot().current() == ::core::option::Option::Some(#route)),
                    );
                }
                ItemKind::StackLayout => {
                    let method = navigation_choice_method(element_key(element)?);
                    checks.push(quote!(self.#method() == ::core::option::Option::Some(#slot)));
                }
                ItemKind::TabWidget => {
                    let current = self.control_value(element, "current-index", Type::Int)?;
                    let slot = slot as i64;
                    checks.push(quote!((#current) == #slot));
                }
                ItemKind::SwipeView => {
                    let current = self.control_value(element, "current-index", Type::Int)?;
                    let pages = static_children(element)
                        .map(|(_, page)| self.element_allows_editing(page, projection))
                        .collect::<Result<Vec<_>, _>>()?;
                    let count = pages.len();
                    let indices = 0..count;
                    checks.push(quote! {
                        ::xrack_runtime::resolve_swipe_index(
                            ::core::option::Option::Some(#current),
                            (0..#count).map(|index| match index { #(#indices => #pages,)* _ => false }),
                        ) == ::core::option::Option::Some(#slot)
                    });
                }
                _ if xrack_runtime::is_window_overlay(kind) => {
                    checks.push(self.control_value(element, "open", Type::Bool)?);
                }
                _ => {}
            }
        }
        Ok(quote!(#((#checks) &&)* true))
    }

    pub(super) fn toggle_button(&self, button: OperationRef<'a>) -> Result<TokenStream, String> {
        if let Some(action) = action_ref(button) {
            let action = *self.actions.get(action).ok_or("unknown button Action")?;
            if let Some(member) = action.children_of(OperationKind::ActionGroupRef).next() {
                let group = *self
                    .elements
                    .get(member.attr("group")?)
                    .ok_or("unknown ActionGroup")?;
                if !non_exclusive_group(group) {
                    let value = member.attr("value")?;
                    return self
                        .toggle_group_value(group, &quote!(::std::string::String::from(#value)));
                }
            }
            let checked = self.control_value(action, "checked", Type::Bool)?;
            return self.set_control(action, &quote!(!(#checked)));
        }
        if let Some(key) = radio_group_ref(button) {
            let group = *self.elements.get(key).ok_or("unknown ButtonGroup")?;
            let (property, ty) =
                controlled_property(group).ok_or("missing ButtonGroup selection")?;
            if property == "current-value" {
                let value = self.live_radio_value(button, &self.visuals)?;
                return self.toggle_group_value(group, &value);
            }
            let root = *self
                .elements
                .get(self.root_key)
                .ok_or("missing component root")?;
            let groups = button_group_members(root);
            let button_key = element_key(button)?;
            let index = groups
                .get(key)
                .and_then(|members| {
                    members
                        .iter()
                        .position(|(_, member)| element_key(*member) == Ok(button_key))
                })
                .ok_or("missing ButtonGroup option")?;
            let current = self.control_value(group, property, ty)?;
            return self.set_control(
                group,
                &quote!(::xrack_runtime::toggled_button_group_index(#current, #index)),
            );
        }
        let key = element_key(button)?;
        if self.repeated_buttons.contains(key) {
            let toggle = row_button_binding(key, "toggle");
            return Ok(quote!(#toggle();));
        }
        let checked = self.control_value(button, "checked", Type::Bool)?;
        self.set_control(button, &quote!(!(#checked)))
    }

    fn toggle_group_value(
        &self,
        group: OperationRef<'a>,
        value: &TokenStream,
    ) -> Result<TokenStream, String> {
        let current = self.control_value(group, "current-value", Type::String)?;
        let set = self.set_control(group, &quote!(__xr_next))?;
        Ok(quote! {
            if let ::core::option::Option::Some(__xr_next) =
                ::xrack_runtime::toggled_button_group_value(&(#current), #value)
            {
                #set
            }
        })
    }

    pub(super) fn set_checked(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        let key = element_key(element)?;
        if scope.row_checks.contains_key(key)
            && control_link(element, "checked").is_none()
            && !has_read_only_binding(element, "checked")
        {
            let field = control_field(key, "checked");
            let storage = scope.receiver();
            Ok(quote!(#storage.#field.set_if_changed(__xr_checked);))
        } else {
            self.set_control(element, &quote!(__xr_checked))
        }
    }

    pub(super) fn activate_checkable_button(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        input: &TokenStream,
        available: &TokenStream,
    ) -> Result<TokenStream, String> {
        let (checkable, available) = if let Some(key) = check_group_ref(element) {
            let group = *self.elements.get(key).ok_or("unknown check ButtonGroup")?;
            let receiver = quote!(self);
            let projection = TableProjection::new(ExpressionContext::new(&receiver));
            let enabled = self.row_binding_or(group, "enabled", quote!(true), &projection)?;
            (
                quote!(true),
                quote!((#available) && match __xr_route {
                    ::core::option::Option::Some(input) => input.available(|| #enabled),
                    ::core::option::Option::None => #enabled,
                }),
            )
        } else {
            let checkable = element
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::CHECKABLE))
                .map(|binding| self.visual_value(binding, scope))
                .transpose()?
                .unwrap_or_else(|| quote!(false));
            (checkable, available.clone())
        };
        let current = self.control_value_in(element, "checked", Type::Bool, scope)?;
        let update = self.set_checked(element, scope)?;
        let receiver = quote!(self);
        let context = ExpressionContext {
            repeat_parameters: scope.row_index.is_some(),
            ..ExpressionContext::new(&receiver)
        };
        let toggled = self.typed_event_values_in(element, "toggled", &[], context)?;
        let clicked = self.typed_event_values_in(element, "clicked", &[], context)?;
        let has_clicked = element
            .children_of(OperationKind::Handler)
            .any(|handler| handler.attr("name") == Ok("clicked"));
        Ok(quote!((|| {
            let __xr_route: ::core::option::Option<::xrack_runtime::InputRoute<'_>> = #input;
            let ::core::option::Option::Some(__xr_next) = ::xrack_runtime::prepare_action_activation(
                || #available, || #checkable, || #current,
            ) else { return false; };
            if __xr_route.is_some_and(|input| !input.is_current()) { return false; }
            if let ::core::option::Option::Some(__xr_checked) = __xr_next {
                #update
                #toggled
            }
            #clicked
            __xr_next.is_some() || #has_clicked
        })()))
    }

    pub(super) fn group_box_toggle(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        input: &TokenStream,
    ) -> Result<TokenStream, String> {
        let checkable = element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.property_id() == Some(Prop::CHECKABLE))
            .map(|binding| self.visual_value(binding, scope))
            .transpose()?
            .unwrap_or_else(|| quote!(false));
        let current = self.control_value_in(element, "checked", Type::Bool, scope)?;
        let update = self.set_checked(element, scope)?;
        let toggled = self.typed_event(element, "toggled", &quote!(__xr_checked))?;
        Ok(quote!({
            if let Some(__xr_checked) = ::xrack_runtime::prepare_group_box_toggle(#input, || #checkable, || #current) {
                #update
                #toggled
                true
            } else {
                false
            }
        }))
    }

    pub(super) fn expander_change(
        &self,
        element: OperationRef<'a>,
        input: &TokenStream,
        requested: &TokenStream,
    ) -> Result<TokenStream, String> {
        let expanded = self.control_value(element, "expanded", Type::Bool)?;
        let update = self.set_control_property(element, "expanded", &quote!(__xr_expanded))?;
        let changed = self.typed_event(element, "expanded-changed", &quote!(__xr_expanded))?;
        Ok(quote!({
            if let Some(__xr_expanded) = ::xrack_runtime::prepare_expander_change(#input, #requested, || #expanded) {
                #update
                #changed
                true
            } else {
                false
            }
        }))
    }
}
