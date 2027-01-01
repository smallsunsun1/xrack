//! State and accessors required by the controls used in this component.

use super::ComponentParts;
use crate::{
    Generator, ItemKind, OperationKind, SpatialBoundsProperty, StateCaseRef, TokenStream, Type,
    VisualScope, action_activate_method, action_checked_method, action_group_method,
    action_key_field, action_render_method, button_checked_method, button_press_handle,
    calendar_cells_field, combo_items_field, combo_option_method, combo_popup_handle,
    combo_state_method, control_field, control_link, controlled_properties, day_cell_template,
    element_key, focus_handle, format_ident, geometry_handle, hover_handle, ident,
    list_multi_selection, list_selection_field, media_slot, native_dialog_member,
    navigation_choice_method, non_exclusive_group, numeric_value_method, parameter_ident,
    playback_slot, pointer_handle, popup_method, quote, radio_choice_method, range_position_handle,
    range_position_method, row_height_projection_field, rust_key, scale_rotate_handle,
    scroll_control_getter, section_header_inputs, section_header_method, section_renderer_field,
    state_selector_name, swipe_handle, swipe_preview_handle, timer_member, toggle_state_method, ty,
    viewport_bindings, viewport_handle,
};
use xrack_syntax::property::PropertyId as Prop;
impl<'a> Generator<'a> {
    pub(super) fn declare_templates(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        if self.initialize_once {
            fields.extend(quote!(__once_initialized: ::std::cell::Cell<bool>,));
            defaults.extend(quote!(__once_initialized: ::std::cell::Cell::new(false),));
        }
        for (&owner, &selector) in &self.analysis.persistent_state_selectors {
            let field = state_selector_name(owner);
            let value = self.state_choice(selector, |condition| self.expr(condition))?;
            fields.extend(quote!(#field: ::xrack_runtime::Property<::core::primitive::i64>,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #field(&self) -> ::core::primitive::i64 {
                    self.__state.#field.get(|| #value)
                }
            });
        }
        for &view in &self.row_height_views {
            let field = row_height_projection_field(view);
            fields.extend(quote!(#field: ::xrack_runtime::RowHeightProjection,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
        }
        for (&key, &element) in &self.elements {
            if list_multi_selection(element) {
                let field = list_selection_field(key);
                fields.extend(quote!(#field: ::xrack_runtime::TableSelection,));
                defaults.extend(quote!(#field: ::core::default::Default::default(),));
            }
        }
        for &view in &self.sectioned_lists {
            let field = format_ident!("__list_sections_{}", rust_key(view));
            fields.extend(quote!(#field: ::xrack_runtime::ListSectionProjection,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
        }
        for (&view, &template) in &self.section_headers {
            let field = section_renderer_field(view);
            let method = section_header_method(view);
            fields.extend(
                quote!(#field: ::std::cell::OnceCell<::xrack_runtime::ListSectionRenderer>,),
            );
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            let mut body = TokenStream::new();
            let header = self.render(template, &VisualScope::default(), &mut body, &mut 0)?;
            let inputs = section_header_inputs().map(|(name, _)| {
                let binding = parameter_ident(name);
                if name == "section-label" {
                    quote!(let #binding = __xr_section.label.to_string();)
                } else {
                    let field = ident(name.trim_start_matches("section-"));
                    quote!(let #binding = __xr_section.#field;)
                }
            });
            methods.extend(quote! {
                fn #method(&self, __xr_section: ::xrack_runtime::ListSectionInput) -> ::xrack_runtime::Node {
                    #(#inputs)*
                    #body
                    #header
                }
            });
        }
        for (&combo, &template) in &self.combo_options {
            let method = combo_option_method(combo);
            fields.extend(
                quote!(#method: ::std::cell::OnceCell<::xrack_runtime::ComboOptionRenderer>,),
            );
            defaults.extend(quote!(#method: ::core::default::Default::default(),));
            let mut body = TokenStream::new();
            let scope = VisualScope {
                combo_option: true,
                ..VisualScope::default()
            };
            let node = self.render(template, &scope, &mut body, &mut 0)?;
            let kind = template.require_item_kind()?;
            let inputs = xrack_ir::semantic::item_visual_template_inputs(kind)
                .ok_or("missing choice option inputs")?
                .into_iter()
                .map(|(name, _)| {
                    let binding = parameter_ident(name);
                    let field = ident(name.trim_start_matches("option-"));
                    if name == "option-text" {
                        quote!(let #binding = __xr_option.text.clone();)
                    } else {
                        quote!(let #binding = __xr_option.#field;)
                    }
                });
            let option_data = parameter_ident("option-data");
            let data = if let Some(combo) = self.record_combos.get(combo) {
                let record = ty(&Type::Record(combo.record.clone()));
                quote! {
                    let __xr_record = ::std::cell::OnceCell::<#record>::new();
                    let #option_data = || __xr_record
                        .get_or_init(|| __xr_option.record_data::<#record>().unwrap_or_default())
                        .clone();
                }
            } else if kind != ItemKind::ComboOption
                && !self.elements[combo]
                    .children_of(OperationKind::Bind)
                    .any(|binding| binding.property_id() == Some(Prop::MODEL))
            {
                quote!(let #option_data = || __xr_option.index;)
            } else {
                quote!(let #option_data = || __xr_option.text.clone();)
            };
            methods.extend(quote! {
                fn #method(&self, __xr_option: ::xrack_runtime::ComboOptionInput) -> ::xrack_runtime::Node {
                    #(#inputs)*
                    #data
                    #body
                    #node
                }
            });
        }

        Ok(())
    }
    pub(super) fn declare_control_reads(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;

        for &target in &self.button_press_targets {
            let handle = button_press_handle(target);
            fields.extend(quote!(#handle: ::xrack_runtime::ButtonPressHandle,));
            let initial = if self.button_animation_targets.contains(target) {
                quote!(::xrack_runtime::ButtonPressHandle::animated())
            } else {
                quote!(::core::default::Default::default())
            };
            defaults.extend(quote!(#handle: #initial,));
        }
        for &target in &self.button_checked_targets {
            if self.repeated_buttons.contains(target) {
                continue;
            }
            let method = button_checked_method(target);
            let checked = self.button_checked(self.elements[target])?;
            methods.extend(quote! {
                fn #method(&self) -> ::core::primitive::bool { #checked }
            });
        }
        for &target in &self.toggle_state_targets {
            let control = self.elements[target];
            if control.children_of(OperationKind::RowLink).next().is_some() {
                continue;
            }
            let method = toggle_state_method(target);
            let state = self.toggle_check_state(control)?;
            methods.extend(quote! {
                fn #method(&self) -> ::xrack_runtime::CheckState { #state }
            });
        }
        for &(target, property) in &self.numeric_read_targets {
            let control = self.elements[target];
            if control
                .children_of(OperationKind::RowLink)
                .any(|link| link.attr("name") == Ok(property))
            {
                continue;
            }
            let (_, value_type) = controlled_properties(control)
                .find(|(name, _)| *name == property)
                .ok_or("missing numeric control value")?;
            let method = numeric_value_method(target, property);
            let value = self.control_value(control, property, value_type.clone())?;
            let ty = ty(&value_type);
            methods.extend(quote! {
                fn #method(&self) -> #ty { #value }
            });
        }
        for &(target, property) in &self.combo_state_targets {
            let method = combo_state_method(target, property);
            let (value_type, value) = self.combo_state_value(self.elements[target], property)?;
            let ty = ty(&value_type);
            methods.extend(quote! {
                fn #method(&self) -> #ty { #value }
            });
        }
        for (&target, properties) in &self.range_position_targets {
            let handle = range_position_handle(target);
            fields.extend(quote!(#handle: ::xrack_runtime::RangePositionHandle,));
            defaults.extend(quote!(#handle: ::core::default::Default::default(),));
            for &property in properties {
                let method = range_position_method(target, property);
                let position = self.range_position(self.elements[target], property)?;
                methods.extend(quote! {
                    fn #method(&self) -> ::core::primitive::f64 { #position }
                });
            }
        }
        for &target in &self.combo_popup_targets {
            let handle = combo_popup_handle(target);
            fields.extend(quote!(#handle: ::xrack_runtime::ComboPopupHandle,));
            defaults.extend(quote!(#handle: ::core::default::Default::default(),));
        }
        for &key in &self.radio_read_groups {
            let group = self.elements[key];
            let method = radio_choice_method(key);
            if group.require_item_kind() == Ok(ItemKind::RadioGroup) {
                let selected = self.radio_choice(group)?;
                fields.extend(quote!(#method: ::xrack_runtime::Property<::core::option::Option<(usize, usize)>>,));
                defaults.extend(quote!(#method: ::core::default::Default::default(),));
                methods.extend(quote! {
                    fn #method(&self) -> ::core::option::Option<(usize, usize)> {
                        self.__state.#method.get(|| { #selected })
                    }
                });
            } else {
                let selected = self.virtual_radio_choice(group)?;
                methods.extend(quote! {
                    fn #method(&self) -> ::core::option::Option<usize> { #selected }
                });
            }
        }
        for &key in &self.navigation_read_groups {
            let method = navigation_choice_method(key);
            let selected = self.navigation_choice(self.elements[key])?;
            fields
                .extend(quote!(#method: ::xrack_runtime::Property<::core::option::Option<usize>>,));
            defaults.extend(quote!(#method: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #method(&self) -> ::core::option::Option<usize> {
                    self.__state.#method.get(|| { #selected })
                }
            });
        }
        for &target in &self.focus_targets {
            let handle = focus_handle(target);
            fields.extend(quote!(#handle: ::xrack_runtime::FocusHandle,));
            let selection = self.text_selection_targets.contains(target);
            let commands = self.text_command_targets.contains(target);
            let initial = if commands {
                quote!(::xrack_runtime::FocusHandle::with_text_state(#selection, true))
            } else if selection {
                quote!(::xrack_runtime::FocusHandle::with_text_selection())
            } else {
                quote!(::core::default::Default::default())
            };
            defaults.extend(quote!(#handle: #initial,));
        }

        Ok(())
    }
    pub(super) fn declare_geometry(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            viewport_initializers,
            ..
        } = parts;
        for (&key, &element) in &self.elements {
            if element.require_item_kind() == Ok(ItemKind::SwipeView) {
                let handle = swipe_preview_handle(key);
                fields.extend(quote!(#handle: ::xrack_runtime::SwipePreviewHandle,));
                defaults.extend(quote!(#handle: ::core::default::Default::default(),));
            }
            if element.require_item_kind() == Ok(ItemKind::SearchField) {
                methods.extend(self.search_methods(element, key == self.root_key)?);
            }
            if element.require_item_kind() == Ok(ItemKind::ScaleRotateGestureHandler) {
                let handle = scale_rotate_handle(key);
                fields.extend(quote!(#handle: ::xrack_runtime::ScaleRotateHandle,));
                defaults.extend(quote!(#handle: ::core::default::Default::default(),));
            }
            if element.require_item_kind() == Ok(ItemKind::SwipeGestureHandler) {
                let handle = swipe_handle(key);
                fields.extend(quote!(#handle: ::xrack_runtime::SwipeHandle,));
                defaults.extend(quote!(#handle: ::core::default::Default::default(),));
            }
            if element.require_item_kind() == Ok(ItemKind::HoverHandler) {
                let handle = hover_handle(key);
                fields.extend(quote!(#handle: ::xrack_runtime::HoverHandle,));
                defaults.extend(quote!(#handle: ::core::default::Default::default(),));
            }
        }
        for &key in &self.pointer_targets {
            let handle = pointer_handle(key);
            fields.extend(quote!(#handle: ::xrack_runtime::PointerHandle,));
            defaults.extend(quote!(#handle: ::core::default::Default::default(),));
        }
        for &target in &self.viewport_targets {
            let handle = viewport_handle(target);
            fields.extend(quote!(#handle: ::xrack_runtime::ViewportHandle,));
            let notify = self.scroll_observers.contains(target);
            if self.elements.get(target).is_some_and(|element| {
                matches!(
                    element.require_item_kind(),
                    Ok(ItemKind::Flickable | ItemKind::Tumbler | ItemKind::PathView)
                )
            }) {
                defaults.extend(
                    quote!(#handle: ::xrack_runtime::ViewportHandle::for_flickable(#notify),),
                );
            } else if notify {
                defaults.extend(
                    quote!(#handle: ::xrack_runtime::ViewportHandle::with_scroll_notifications(),),
                );
            } else {
                defaults.extend(quote!(#handle: ::core::default::Default::default(),));
            }
        }
        for &target in &self.geometry_targets {
            let handle = geometry_handle(target);
            fields.extend(quote!(#handle: ::xrack_runtime::GeometryHandle,));
            let mut initial = if self.scene_view_targets.contains(target) {
                let observe_items = self.scene_item_targets.contains(target);
                quote!(::xrack_runtime::GeometryHandle::for_scene_view(#observe_items))
            } else {
                quote!(::xrack_runtime::GeometryHandle::default())
            };
            if self.scene_texture_size_targets.contains(target) {
                initial.extend(quote!(.with_scene_texture_size()));
            }
            if let Some(needs) = self.text_view_targets.get(target) {
                initial.extend(quote!(.with_text_view(#needs)));
            }
            if self.render_stats_targets.contains(target) {
                initial.extend(quote!(.with_render_stats()));
            }
            if self.camera_2d_targets.contains(target) {
                initial.extend(quote!(.with_camera_2d()));
            }
            if self.spatial_pose_targets.contains(target) {
                initial.extend(quote!(.with_spatial_pose()));
            }
            if self.physics_body_targets.contains(target) {
                initial.extend(quote!(.with_physics_body_state()));
            }
            if let Some(bounds) = self.spatial_bounds_targets.get(target) {
                let local = bounds.contains(&SpatialBoundsProperty::Local);
                let world = bounds.contains(&SpatialBoundsProperty::World);
                initial.extend(quote!(.with_spatial_bounds(#local, #world)));
            }
            defaults.extend(quote!(#handle: #initial,));
        }
        for &element in &self.bound_viewports {
            let owner = element_key(element)?;
            let handle = viewport_handle(owner);
            for property in viewport_bindings(element) {
                let field = control_field(owner, property);
                let read = format_ident!("{}_read", field);
                let write = format_ident!("{}_write", field);
                let axis = if property == "content-x" {
                    quote!(Horizontal)
                } else {
                    quote!(Vertical)
                };
                let value = self.control_value(element, property, Type::Length)?;
                let update = self.set_control_property(element, property, &quote!(value))?;
                methods.extend(quote! {
                    fn #read(&self) -> ::xrack_runtime::Length { #value }
                    fn #write(&self, value: ::xrack_runtime::Length) { #update }
                });
                viewport_initializers.extend(quote! {
                    {
                        let reader = __component.as_weak();
                        let writer = reader.clone();
                        __component.__state.#handle.bind_offset(
                            ::xrack_runtime::Orientation::#axis,
                            move || reader.upgrade().map(|ui| ui.#read()).unwrap_or_default(),
                            move |value| {
                                if let Some(ui) = writer.upgrade() { ui.#write(value); }
                            },
                        );
                    }
                });
            }
        }

        for (&key, &element) in &self.elements {
            if !matches!(
                element.require_item_kind(),
                Ok(ItemKind::ScrollBar | ItemKind::ScrollIndicator)
            ) {
                continue;
            }
            let size_getter = scroll_control_getter(key, "size");
            let position_getter = scroll_control_getter(key, "position");
            if let Some(target) = element.children_of(OperationKind::ScrollTarget).next() {
                let viewport = viewport_handle(target.attr("target")?);
                let orientation = self.binding_value_or(
                    element,
                    "orientation",
                    quote!(::xrack_runtime::Orientation::Vertical),
                )?;
                methods.extend(quote! {
                    fn #size_getter(&self) -> ::core::primitive::f64 {
                        self.__state.#viewport.scroll_size(#orientation)
                    }
                    fn #position_getter(&self) -> ::core::primitive::f64 {
                        self.__state.#viewport.scroll_position(#orientation)
                    }
                });
                continue;
            }
            let size = self.binding_value_or(
                element,
                "size",
                quote!(::xrack_runtime::ScrollBarRange::DEFAULT_SIZE),
            )?;
            let position = if element.require_item_kind() == Ok(ItemKind::ScrollBar) {
                self.control_value(element, "position", Type::Float)?
            } else {
                self.binding_value_or(element, "position", quote!(0.0_f64))?
            };
            methods.extend(quote! {
                fn #size_getter(&self) -> ::core::primitive::f64 {
                    ::xrack_runtime::ScrollBarRange::new(0.0, #size, 0.0).size
                }
                fn #position_getter(&self) -> ::core::primitive::f64 {
                    ::xrack_runtime::ScrollBarRange::position_with(|| #position, || #size)
                }
            });
        }

        Ok(())
    }
    pub(super) fn declare_control_bindings(
        &self,
        parts: &mut ComponentParts,
    ) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            once_initializers,
            ..
        } = parts;

        for key in self.record_combos.keys() {
            let items = combo_items_field(key);
            fields.extend(quote! {
                #items: ::xrack_runtime::Property<::xrack_runtime::ComboItems>,
            });
            defaults.extend(quote! {
                #items: ::core::default::Default::default(),
            });
        }
        for (key, property, value_type) in &self.unlinked_controls {
            let field = control_field(key, property);
            let rust_type = ty(value_type);
            if let Some(input) = self.forwarded_input((key, property)) {
                fields.extend(quote!(#field: ::xrack_runtime::InputProperty<#rust_type>,));
                defaults.extend(quote!(#field: (#input).unwrap_or_default().protect_binding(),));
                if self.initialize_once {
                    once_initializers.extend(quote!(self.__state.#field.freeze_initial();));
                }
            } else {
                fields.extend(quote!(#field: ::xrack_runtime::Property<#rust_type>,));
                defaults.extend(quote!(#field: ::core::default::Default::default(),));
            }
        }
        for (&key, &group) in &self.elements {
            if day_cell_template(group).is_some() {
                let field = calendar_cells_field(key);
                fields.extend(quote!(#field: ::xrack_runtime::CalendarCells,));
                defaults.extend(quote!(#field: ::core::default::Default::default(),));
            }
            if group.require_item_kind() != Ok(ItemKind::ActionGroup) {
                continue;
            }
            if !non_exclusive_group(group) {
                let current = action_group_method(key, "current");
                let value = self.control_value(group, "current-value", Type::String)?;
                methods.extend(quote! {
                    fn #current(&self) -> ::std::string::String { #value }
                });
            }
            let trigger = action_group_method(key, "activated");
            let activated = self.typed_event_values(group, "activated", &[quote!(__xr_value)])?;
            methods.extend(quote! {
                fn #trigger(&self, __xr_value: ::std::string::String) { #activated }
            });
        }
        for (&key, &element) in &self.elements {
            for name in ["enabled", "visible"] {
                let Some(method) = self.action_state_flag(element, name)? else {
                    continue;
                };
                let slot = control_field(key, name);
                let cases: Vec<_> = element
                    .children_of(OperationKind::StateSet)
                    .filter(|case| case.attribute("name") == Some(name))
                    .collect();
                let selected = self.state_selector(cases[0])?;
                let mut choices = TokenStream::new();
                for case in cases {
                    let case = StateCaseRef::from_operation(case)?;
                    let index = case.index;
                    let value = case
                        .value
                        .defining_operation()
                        .ok_or("missing action state value")?;
                    let value = self.visual_expr(value, &self.visuals)?;
                    choices.extend(quote!(#index => ::core::option::Option::Some(#value),));
                }
                let base = element
                    .children_of(OperationKind::Bind)
                    .find(|binding| binding.attribute("name") == Some(name))
                    .map(|binding| {
                        self.visual_value(binding, &self.visuals)
                            .map(|value| quote!(::core::option::Option::Some(#value)))
                    })
                    .transpose()?
                    .unwrap_or_else(|| quote!(::core::option::Option::None));
                fields.extend(quote! {
                    #slot: ::xrack_runtime::Property<::core::option::Option<::core::primitive::bool>>,
                });
                defaults.extend(quote!(#slot: ::core::default::Default::default(),));
                methods.extend(quote! {
                    fn #method(&self) -> ::core::option::Option<::core::primitive::bool> {
                        self.__state.#slot.get(|| match self.#selected() { #choices _ => #base })
                    }
                });
            }
        }

        Ok(())
    }
    pub(super) fn declare_actions(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        for (&key, &action) in &self.actions {
            let identity = action_key_field(key);
            fields.extend(quote!(#identity: ::xrack_runtime::ActionKey,));
            defaults.extend(quote!(#identity: ::core::default::Default::default(),));
            let render = action_render_method(key);
            let read_checked = action_checked_method(key);
            let activate = action_activate_method(key);
            let binding = |name| -> Result<Option<TokenStream>, String> {
                action
                    .children_of(OperationKind::Bind)
                    .find(|binding| binding.attr("name") == Ok(name))
                    .map(|binding| self.visual_value(binding, &self.visuals))
                    .transpose()
            };
            let member = action.children_of(OperationKind::ActionGroupRef).next();
            let group = member
                .map(|member| -> Result<_, String> {
                    let name = member.attr("group")?;
                    let group = *self.elements.get(name).ok_or("unknown ActionGroup")?;
                    Ok((name, group, member.attr("value")?))
                })
                .transpose()?;
            let exclusive = group.filter(|(_, group, _)| !non_exclusive_group(*group));
            let enabled = binding("enabled")?.unwrap_or_else(|| quote!(true));
            let enabled = if let Some((_, group, _)) = group {
                let group_enabled = self.binding_value_or(group, "enabled", quote!(true))?;
                quote!((#group_enabled) && (#enabled))
            } else {
                enabled
            };
            let default_checkable = exclusive.is_some();
            let checkable = binding("checkable")?.unwrap_or_else(|| quote!(#default_checkable));
            let (checked, activation_checked, toggle) = if let Some((name, group, value)) =
                exclusive
            {
                let current = action_group_method(name, "current");
                let select =
                    self.set_control(group, &quote!(::std::string::String::from(#value)))?;
                (
                    quote!(__xr_checkable.unwrap_or_else(|| #checkable) && self.#current() == #value),
                    quote!(false),
                    select,
                )
            } else {
                if control_link(action, "checked").is_none() {
                    let field = control_field(key, "checked");
                    fields.extend(
                        quote!(#field: ::xrack_runtime::Property<::core::primitive::bool>,),
                    );
                    defaults.extend(quote!(#field: ::core::default::Default::default(),));
                }
                let checked = self.control_value(action, "checked", Type::Bool)?;
                let toggle = self.set_control(action, &quote!(__xr_next))?;
                (checked.clone(), checked, toggle)
            };
            let activated = self.typed_event_values(action, "activated", &[])?;
            let group_activated = group.map(|(name, _, value)| {
                let trigger = action_group_method(name, "activated");
                quote!(self.#trigger(::std::string::String::from(#value));)
            });
            let mut labels = TokenStream::new();
            for name in ["text", "shortcut", "icon"] {
                if let Some(value) = binding(name)? {
                    let key = crate::render::property_key(name);
                    labels.extend(quote!(node.write_input(#key, #value);));
                }
            }
            methods.extend(quote! {
                fn #read_checked(&self, __xr_checkable: ::core::option::Option<bool>) -> bool {
                    #checked
                }
                fn #render(&self, node: &mut ::xrack_runtime::Node) {
                    self.__state.#identity.present_with(
                        node, || #checkable, || #enabled, |checkable| self.#read_checked(::core::option::Option::Some(checkable)),
                    );
                    #labels
                }
                fn #activate(&self, available: impl FnOnce() -> bool, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> bool {
                    let ::core::option::Option::Some(next) = ::xrack_runtime::prepare_action_activation(
                        || (#enabled) && available(), || #checkable, || #activation_checked,
                    ) else { return false; };
                    if input.is_some_and(|input| !input.is_current()) { return false; }
                    if let ::core::option::Option::Some(__xr_next) = next { #toggle }
                    #activated
                    #group_activated
                    true
                }
            });
        }

        Ok(())
    }
    pub(super) fn declare_dialogs(&self, parts: &mut ComponentParts) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        for &dialog in &self.native_dialogs {
            let key = element_key(dialog)?;
            let slot = native_dialog_member(key, "slot");
            let register = native_dialog_member(key, "register");
            let open = native_dialog_member(key, "open");
            let finish = native_dialog_member(key, "finish");
            let enabled = self.binding_value_or(dialog, "enabled", quote!(true))?;
            let string =
                |name| self.binding_value_or(dialog, name, quote!(::std::string::String::new()));
            let title = string("title")?;
            let (options, selection, handlers) = if dialog.require_item_kind()
                == Ok(ItemKind::FileDialog)
            {
                let selection = native_dialog_member(key, "selection");
                fields.extend(quote!(#selection: ::xrack_runtime::FileDialogSelection,));
                defaults.extend(quote!(#selection: ::core::default::Default::default(),));
                let mode = self.binding_value_or(
                    dialog,
                    "mode",
                    quote!(::xrack_runtime::FileDialogMode::OpenFile),
                )?;
                let directory = string("directory")?;
                let file_name = string("file-name")?;
                let export_source = string("export-source")?;
                let name_filters = self.binding_value_or(
                    dialog,
                    "name-filters",
                    quote!(::xrack_runtime::VecModel::<::std::string::String>::default()),
                )?;
                let accepted =
                    self.typed_event(dialog, "accepted", &quote!(paths.into_snapshot()))?;
                let canceled = self.typed_event_values(dialog, "canceled", &[])?;
                let exported = self.typed_event_values(dialog, "exported", &[])?;
                (
                    quote!(::xrack_runtime::NativeDialogOptions::File(
                        ::xrack_runtime::FileDialogOptions::read_bindings(
                            || #mode, || #title, || #directory, || #file_name, || #export_source, || (#name_filters).snapshot(),
                        ),
                    )),
                    quote!(::core::option::Option::Some(&self.__state.#selection)),
                    quote! {
                        NativeDialogEvent::FilesSelected(paths) => { #accepted }
                        NativeDialogEvent::FileExported => { #exported }
                        NativeDialogEvent::FileCanceled => { #canceled }
                    },
                )
            } else {
                let level = self.binding_value_or(
                    dialog,
                    "level",
                    quote!(::xrack_runtime::MessageLevel::Info),
                )?;
                let buttons = self.binding_value_or(
                    dialog,
                    "buttons",
                    quote!(::xrack_runtime::MessageButtons::Ok),
                )?;
                let text = string("text")?;
                let informative_text = string("informative-text")?;
                let accepted = self.typed_event_values(dialog, "accepted", &[])?;
                let rejected = self.typed_event_values(dialog, "rejected", &[])?;
                let finished = self.typed_event(dialog, "finished", &quote!(__xr_button))?;
                (
                    quote!(::xrack_runtime::NativeDialogOptions::Message(
                        ::xrack_runtime::MessageDialogOptions::read_bindings(
                            || #level, || #buttons, || #title, || #text, || #informative_text,
                        ),
                    )),
                    quote!(::core::option::Option::None),
                    quote! {
                        NativeDialogEvent::MessageAccepted => { #accepted }
                        NativeDialogEvent::MessageRejected => { #rejected }
                        NativeDialogEvent::MessageFinished(__xr_button) => { #finished }
                    },
                )
            };
            let failed = self.typed_event(dialog, "failed", &quote!(message))?;
            fields.extend(quote!(#slot: ::xrack_runtime::NativeDialogSlot,));
            defaults.extend(quote!(#slot: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #open(&self) {
                    self.__state.#slot.open_if(|| #enabled, || #options);
                }
                fn #register(&self) -> ::core::option::Option<::xrack_runtime::NativeDialogRegistration> {
                    let weak = self.as_weak();
                    self.__state.#slot.register(move |id, result| weak.upgrade().is_some_and(|ui| ui.#finish(id, result)))
                }
                fn #finish(&self, id: u64, result: ::xrack_runtime::NativeDialogResult) -> bool {
                    use ::xrack_runtime::NativeDialogEvent;
                    self.__state.#slot.complete(id, result, #selection, |event| match event {
                        #handlers
                        NativeDialogEvent::Failed(message) => { #failed }
                        _ => {}
                    })
                }
            });
        }

        Ok(())
    }
    pub(super) fn declare_playback_and_timers(
        &self,
        parts: &mut ComponentParts,
    ) -> Result<(), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        for &(target, detailed) in &self.text_validation_targets {
            let (kind, ty) = if detailed {
                ("text_validity", quote!(::xrack_runtime::InputValidity))
            } else {
                ("text_accepts", quote!(::core::primitive::bool))
            };
            let getter = format_ident!("__xr_{}_{}", kind, rust_key(target));
            let element = self
                .elements
                .get(target)
                .ok_or("unknown text editor owner")?;
            let validation = self.text_validation_expression(*element, detailed)?;
            methods.extend(quote! {
                fn #getter(&self) -> #ty {
                    #validation
                }
            });
        }
        for &media in &self.media_players {
            let slot = media_slot(element_key(media)?);
            fields.extend(quote!(#slot: ::std::rc::Rc<::xrack_runtime::MediaSlot>,));
            defaults.extend(quote!(#slot: ::core::default::Default::default(),));
        }
        for &image in &self.animated_images {
            let slot = playback_slot(element_key(image)?);
            let finished = format_ident!("{}_finished", slot);
            let handler = self.typed_event_values(image, "finished", &[])?;
            let handled = !handler.is_empty();
            fields.extend(quote!(#slot: ::xrack_runtime::ImagePlaybackSlot,));
            defaults.extend(quote!(#slot: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #finished(&self) -> bool {
                    #handler
                    #handled
                }
            });
        }
        for &timer in &self.timers {
            let key = element_key(timer)?;
            let slot = timer_member(key, "slot");
            let configure = timer_member(key, "config");
            let register = timer_member(key, "register");
            let command = timer_member(key, "command");
            let trigger = timer_member(key, "trigger");
            let running = self.control_value(timer, "running", Type::Bool)?;
            let set_running = self.set_control(timer, &quote!(__xr_running))?;
            let stop = self.set_control(timer, &quote!(false))?;
            let kind = timer.require_item_kind()?;
            let frame_clock = kind.is_frame_clock();
            let (config, triggered) = if frame_clock {
                let (schedule, event) = if kind == ItemKind::GameClock {
                    let rate = self.binding_value_or(
                        timer,
                        "steps-per-second",
                        quote!(::xrack_runtime::TimerConfig::DEFAULT_GAME_RATE),
                    )?;
                    let limit = self.binding_value_or(
                        timer,
                        "max-steps-per-frame",
                        quote!(::xrack_runtime::TimerConfig::DEFAULT_GAME_MAX_STEPS),
                    )?;
                    let scale = self.binding_value_or(
                        timer,
                        "time-scale",
                        quote!(::xrack_runtime::TimerConfig::DEFAULT_GAME_TIME_SCALE),
                    )?;
                    let initial = self.binding_value_or(timer, "initial-tick", quote!(0_i64))?;
                    (
                        quote!(::xrack_runtime::TimerConfig::scaled_fixed_step(#rate, #limit, #scale).with_initial_tick(#initial)),
                        "step",
                    )
                } else {
                    let offscreen =
                        self.binding_value_or(timer, "canvas-offscreen", quote!(false))?;
                    (
                        quote!(if #offscreen {
                            ::xrack_runtime::TimerConfig::hidden_frame()
                        } else {
                            ::xrack_runtime::TimerConfig::frame()
                        }),
                        "triggered",
                    )
                };
                let trigger = self.typed_event_values(
                    timer,
                    event,
                    &[
                        quote!(__xr_frame.frame_time),
                        quote!(__xr_frame.elapsed_time),
                        quote!(__xr_frame.current_frame),
                    ],
                )?;
                (
                    quote!((#running).then(|| #schedule)),
                    quote!(if let Some(__xr_frame) = tick.frame { #trigger }),
                )
            } else {
                let interval = self.binding_value_or(timer, "interval", quote!(1000_i64))?;
                let repeat = self.binding_value_or(timer, "repeat", quote!(false))?;
                let immediate =
                    self.binding_value_or(timer, "triggered-on-start", quote!(false))?;
                (
                    quote!(::xrack_runtime::TimerConfig::read(|| #running, || #interval, || #repeat, || #immediate)),
                    self.typed_event_values(timer, "triggered", &[])?,
                )
            };
            fields.extend(quote!(#slot: ::xrack_runtime::TimerSlot,));
            if frame_clock {
                defaults.extend(quote!(#slot: ::xrack_runtime::TimerSlot::frame(),));
            } else {
                defaults.extend(quote!(#slot: ::core::default::Default::default(),));
            }
            methods.extend(quote! {
                fn #configure(&self) -> ::core::option::Option<::xrack_runtime::TimerConfig> {
                    #config
                }
                fn #register(&self) -> ::core::option::Option<::xrack_runtime::TimerRegistration> {
                    let config = self.#configure()?;
                    let weak = self.as_weak();
                    Some(self.__state.#slot.register(config, move |tick| weak.upgrade().is_some_and(|ui| ui.#trigger(tick))))
                }
                fn #trigger(&self, tick: ::xrack_runtime::TimerTick) -> bool {
                    self.__state.#slot.deliver(&tick, || self.#configure(), || { #stop }, || { #triggered })
                }
                fn #command(&self, command: ::xrack_runtime::TimerCommand) {
                    self.__state.#slot.command(command, || #running, |__xr_running| { #set_running });
                }
            });
        }
        for &popup in &self.popups {
            let method = popup_method(element_key(popup)?);
            let current = self.control_value(popup, "open", Type::Bool)?;
            let set = self.set_control(popup, &quote!(__xr_open))?;
            let opened = self.typed_event_values(popup, "opened", &[])?;
            let closed = self.typed_event_values(popup, "closed", &[])?;
            methods.extend(quote! {
                fn #method(&self, __xr_open: bool, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> bool {
                    ::xrack_runtime::set_overlay_open(
                        __xr_open, input, || #current, |__xr_open| { #set },
                        |__xr_open| { if __xr_open { #opened } else { #closed } },
                    )
                }
            });
        }

        Ok(())
    }
}
