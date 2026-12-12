//! Assemble the generated component, its state, and its runtime trait implementations.

use super::*;

impl<'a> Generator<'a> {
    pub(super) fn component(&self, component: OperationRef<'a>) -> Result<TokenStream, String> {
        if component.kind() != OperationKind::Component {
            return Err(format!(
                "unexpected top-level operation {}",
                component.name()
            ));
        }
        let allocate = if self.initialize_once {
            format_ident!("__allocate")
        } else {
            format_ident!("__new")
        };
        let component_name = component.attr("sym_name")?;
        let name = ident(component_name);
        let state = format_ident!("__State_{}", rust_name(component_name));
        let inputs = format_ident!("__Inputs_{}", rust_name(component_name));
        let visibility = if component.attr("exported")? == "true" {
            quote!(pub)
        } else {
            TokenStream::new()
        };
        let root = component
            .children_of(OperationKind::Element)
            .next()
            .ok_or("component has no root element")?;
        let root_key = self.root_key;
        let mut visual_declarations = TokenStream::new();
        let component_key = rust_name(component_name);
        self.visuals
            .declare(&component_key, &mut visual_declarations);
        let visuals = self.visuals.state_name(&component_key);
        let mut fields = quote! {
            __binding_lifetime: ::xrack_runtime::ComponentLifetime,
            __scene: ::xrack_runtime::Property<::std::rc::Rc<::xrack_runtime::Node>>,
            __visuals: #visuals,
        };
        let mut defaults = quote! {
            __binding_lifetime: ::core::default::Default::default(),
            __scene: ::core::default::Default::default(),
            __visuals: ::core::default::Default::default(),
        };
        for (&owner, element) in &self.elements {
            if element.item_kind() == Some(ItemKind::DynamicContainer) {
                let slot = dynamic_children(owner);
                fields.extend(quote!(#slot: ::xrack_runtime::DynamicChildren,));
                defaults.extend(quote!(#slot: ::core::default::Default::default(),));
            }
        }
        let mut methods = self.loader_item_accessor()?;
        let mut viewport_initializers = TokenStream::new();
        let mut once_initializers = TokenStream::new();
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
                    .any(|binding| binding.attribute("name") == Some("model"))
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
        for (&key, &element) in &self.elements {
            if element.require_item_kind() == Ok(ItemKind::SwipeView) {
                let handle = swipe_preview_handle(key);
                fields.extend(quote!(#handle: ::xrack_runtime::SwipePreviewHandle,));
                defaults.extend(quote!(#handle: ::core::default::Default::default(),));
            }
            if element.require_item_kind() == Ok(ItemKind::SearchField) {
                methods.extend(self.search_methods(element, key == root_key)?);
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
        let mut input_fields = TokenStream::new();
        if !self.globals.is_empty() {
            let context = if component.attribute("global") == Some("true") {
                quote!(::std::rc::Weak<__XrGlobals>)
            } else {
                quote!(::std::rc::Rc<__XrGlobals>)
            };
            let retain = if component.attribute("global") == Some("true") {
                quote!(::std::rc::Rc::downgrade(&__inputs.__globals))
            } else {
                quote!(__inputs.__globals.clone())
            };
            fields.extend(quote!(__globals: #context,));
            input_fields.extend(quote!(__globals: ::std::rc::Rc<__XrGlobals>,));
            defaults.extend(quote!(__globals: #retain,));
            for &global in self.globals {
                let name = global.attr("sym_name")?;
                let method = global_accessor(name);
                let ty = ident(name);
                let cell = format_ident!("__{}", rust_key(name));
                let inputs = format_ident!("__Inputs_{}", rust_name(name));
                let registry = if component.attribute("global") == Some("true") {
                    quote!(
                        self.__state
                            .__globals
                            .upgrade()
                            .expect("live UI global registry")
                    )
                } else {
                    quote!(self.__state.__globals.clone())
                };
                let locale = self
                    .with_locale
                    .then(|| quote!(__locale: self.__state.__locale.clone(),));
                let appearance = self
                    .with_appearance
                    .then(|| quote!(__appearance: self.__state.__appearance.clone(),));
                let public = if global.attribute("exported") == Some("true") {
                    quote!(pub)
                } else {
                    TokenStream::new()
                };
                let handle = quote!(#ty { __state: global.__state.clone(), __global_context: Some(registry) });
                let handle = if self.initialize_once {
                    quote!(let global = #handle; global.__finish_construction(); global)
                } else {
                    handle
                };
                methods.extend(quote! {
                    #[allow(non_snake_case)]
                    #public fn #method(&self) -> #ty {
                        let registry = #registry;
                        let global = registry.#cell.get_or_init(|| #ty::#allocate(#inputs {
                            __globals: registry.clone(),
                            #locale
                            #appearance
                            ..::core::default::Default::default()
                        }));
                        #handle
                    }
                });
            }
        }
        if self.with_appearance {
            fields.extend(quote!(__appearance: ::xrack_runtime::SystemAppearanceBinding,));
            defaults.extend(quote!(__appearance: __inputs.__appearance.clone(),));
            input_fields.extend(quote!(__appearance: ::xrack_runtime::SystemAppearanceBinding,));
        }
        if self.with_locale {
            fields.extend(quote!(__locale: ::xrack_runtime::LocaleBinding,));
            defaults.extend(quote!(__locale: __inputs.__locale.clone(),));
            input_fields.extend(quote!(__locale: ::xrack_runtime::LocaleBinding,));
            if component.attribute("global") != Some("true") {
                let construct = if self.initialize_once {
                    quote!(Self::__allocate(::core::default::Default::default()))
                } else {
                    quote!(Self::new())
                };
                let finish = self
                    .initialize_once
                    .then(|| quote!(component.__finish_construction();));
                methods.extend(quote! {
                    pub fn new_with_locale(context: ::xrack_runtime::LocaleContext) -> Self {
                        let component = #construct;
                        ::xrack_runtime::Component::set_locale_context(&component, context);
                        #finish
                        component
                    }
                });
            }
        }
        let properties = component
            .children_of(OperationKind::Property)
            .map(|p| ("root", p))
            .chain(self.element_properties.iter().copied());
        for (owner, property) in properties {
            let property_name = property.attr("name")?;
            let field = property_field(owner, property_name);
            let init = self.operand(property, 0)?;
            let value_type = value_type(init)?;
            let getter = getter(owner, property_name, &value_type);
            let visibility = property.attr("visibility")?;
            let getter_visibility = if owner == "root"
                && visibility != "private"
                && value_type.list_item().is_none()
                && !matches!(value_type, Type::Record(_))
            {
                quote!(pub)
            } else {
                TokenStream::new()
            };
            let rust_type = ty(&value_type);
            let host_type = host_ty(&value_type);
            let expression = self.expr(init)?;
            let protected = matches!(property.attribute("mode"), Some("formula" | "bound-input"));
            let once = property.attribute("mode") == Some("once");
            let writable = owner == "root" && property.host_writable();
            let write_method = property_method("write", owner, property_name);
            let reset_method = property_method("reset", owner, property_name);
            let mut shared_read = quote!(::std::rc::Rc::new(self.#getter()));
            let (read, write, clear) = if property.attribute("alias") == Some("true") {
                let (target, name) = self
                    .alias_graph
                    .resolve(self.alias_graphs, (owner, property_name))?;
                let (write, clear) = if self
                    .unlinked_controls
                    .iter()
                    .any(|&(key, prop, _)| (key, prop) == (target, name))
                {
                    let field = control_field(target, name);
                    (
                        self.set_control_property(self.elements[target], name, &quote!(value))?,
                        quote!(self.__state.#field.reset();),
                    )
                } else {
                    (
                        self.set_property(target, name, &quote!(value)),
                        self.property_call(
                            "reset",
                            &quote!(self),
                            target,
                            name,
                            &TokenStream::new(),
                        ),
                    )
                };
                (expression, write, clear)
            } else {
                let incoming = self.forwarded_input((owner, property_name));
                let has_input = writable || incoming.is_some();
                if has_input {
                    fields.extend(quote!(#field: ::xrack_runtime::InputProperty<#rust_type>,));
                    let incoming = match (writable, incoming) {
                        (true, Some(aliases)) => quote!(__inputs.#field.take().or(#aliases)),
                        (true, None) => quote!(__inputs.#field.take()),
                        (false, Some(aliases)) => aliases,
                        (false, None) => unreachable!(),
                    };
                    defaults
                        .extend(quote!(#field: (#incoming).unwrap_or_default().protect_binding(),));
                    if self.initialize_once {
                        once_initializers.extend(quote!(self.__state.#field.freeze_initial();));
                    }
                } else {
                    fields.extend(quote!(#field: ::xrack_runtime::Property<#rust_type>,));
                    defaults.extend(quote!(#field: ::core::default::Default::default(),));
                }
                let mut read = quote!(self.__state.#field.get(|| #expression));
                shared_read = quote!(self.__state.#field.get_shared(|| #expression));
                if once {
                    let seed = if has_input {
                        let seed = format_ident!("__once_{}", field);
                        fields.extend(quote!(#seed: ::xrack_runtime::Property<#rust_type>,));
                        defaults.extend(quote!(#seed: ::core::default::Default::default(),));
                        seed
                    } else {
                        field.clone()
                    };
                    let initial = quote!(self.__state.#seed.get_once(|| #expression));
                    once_initializers.extend(quote!(let _ = #initial;));
                    if has_input {
                        read = quote!(self.__state.#field.get(|| #initial));
                        shared_read = quote!(self.__state.#field.get_shared(|| #initial));
                    } else {
                        shared_read = quote!(::std::rc::Rc::new(#initial));
                        read = initial;
                    }
                }
                let write = if protected {
                    quote!(let _ = value;)
                } else {
                    write_cached_property(&field, &quote!(value), Some(&value_type))
                };
                let clear = (!protected && !once).then(|| quote!(self.__state.#field.reset();));
                (read, write, clear.unwrap_or_default())
            };
            if owner == "root" && value_type == Type::String {
                let read = property_method("get_shared", owner, property_name);
                methods.extend(quote! {
                    fn #read(&self) -> ::std::rc::Rc<::std::string::String> { #shared_read }
                });
            }
            methods.extend(quote! {
                #getter_visibility fn #getter(&self) -> #rust_type { #read }
                fn #write_method(&self, value: #rust_type) { #write }
                fn #reset_method(&self) { #clear }
            });
            if owner == "root" && visibility != "private" && matches!(value_type, Type::Record(_)) {
                let get = format_ident!("get_{}", rust_name(property_name));
                let value = if writable {
                    quote!(self.#getter())
                } else {
                    quote!({
                        let mut value = self.#getter();
                        ::xrack_runtime::ReadOnlyRecord::make_read_only(&mut value);
                        value
                    })
                };
                methods.extend(quote! {
                    pub fn #get(&self) -> #rust_type { #value }
                });
            }
            if owner == "root" && visibility != "private" && value_type.list_item().is_some() {
                let snapshot = format_ident!("get_{}", rust_name(property_name));
                let model = format_ident!("model_{}", rust_name(property_name));
                let restrict = match &value_type {
                    Type::RecordList(_) if !writable => quote!(.read_only_records()),
                    ty if !writable && *ty != Type::TouchPoints => quote!(.read_only()),
                    _ => TokenStream::new(),
                };
                methods.extend(quote! {
                    pub fn #model(&self) -> #rust_type { self.#getter()#restrict }
                    pub fn #snapshot(&self) -> #host_type { self.#model().snapshot() }
                });
            }
            if writable {
                let setter = format_ident!("set_{}", rust_name(property_name));
                let reset = format_ident!("reset_{}", rust_name(property_name));
                input_fields.extend(quote! {
                    #field: ::core::option::Option<::xrack_runtime::InputProperty<#rust_type>>,
                });
                let input = from_host(quote!(value), &value_type);
                methods.extend(quote! {
                    pub fn #setter(&mut self, value: #host_type) {
                        self.#write_method(#input);
                    }
                });
                if !once {
                    methods.extend(quote! {
                        pub fn #reset(&mut self) {
                            self.#reset_method();
                        }
                    });
                }
                if value_type.list_item().is_some() {
                    let bind_model = format_ident!("bind_model_{}", rust_name(property_name));
                    methods.extend(quote! {
                        pub fn #bind_model(&mut self, model: #rust_type) {
                            self.#write_method(model);
                        }
                    });
                }
            }
        }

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
                    labels.extend(quote!(node.properties.insert(#name, ::xrack_runtime::Value::from(#value));));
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
        let mut selection_reads = TokenStream::new();
        let mut selection_writes = TokenStream::new();
        let mut sort_reads = TokenStream::new();
        let mut sort_writes = TokenStream::new();
        for &table in &self.tables {
            let key = element_key(table)?;
            let field = table_sort_field(key);
            let sort_table = table_sort_method(key);
            let column_value = quote!(__xr_sort.column as ::core::primitive::i64);
            let ascending = self.typed_event(table, "sort-ascending", &column_value)?;
            let descending = self.typed_event(table, "sort-descending", &column_value)?;
            let sortable = table_columns(table)
                .enumerate()
                .map(|(index, column)| {
                    let allowed = self.binding_value_or(column, "sortable", quote!(true))?;
                    Ok(quote!(#index => #allowed,))
                })
                .collect::<Result<TokenStream, String>>()?;
            let id = xrack_mlir::host_element_id(key, table.attr("id")?);
            if let Some(id) = id {
                sort_reads.extend(quote!(#id => self.__state.#field.get(|| None),));
                sort_writes.extend(quote!(#id => self.#sort_table(sort, None),));
            }

            let widths = table_widths_field(key);
            let selection = table_selection_field(key);
            let order = table_order_field(key);
            let column_order = self.table_column_order_value(table)?;
            let managed_columns = table_has_managed_columns(table);
            let move_column = table_move_method(key);
            let row_order = table_row_order_field(key);
            let move_row = table_move_row_method(key);
            let heights = table_row_heights_field(key);
            let set_height = table_row_height_method(key);
            let rows = self.table_rows_model(table)?;
            let model = quote!(&#rows);
            let source = self.view_source_model(table)?;
            let current_row = self.control_value(table, "current-row", Type::Int)?;
            let set_current_row = self.set_control(table, &quote!(__xr_next))?;
            let current_row_changed =
                self.typed_event(table, "current-row-changed", &quote!(__xr_next))?;
            let selection_snapshot = table_selection_snapshot_method(key);
            let select_table = table_selection_method(key);
            let select_command = table_selection_command_method(key);
            let select_input = table_selection_input_method(key);
            let notify_selection = format_ident!("__table_notify_selection_{}", rust_key(key));
            let target = self.binding_value_or(
                table,
                "selection-target",
                quote!(::xrack_runtime::SelectionTarget::Rows),
            )?;
            let multiple = self.binding_value_or(table, "multi-select", quote!(false))?;
            let drag_select = self.binding_value_or(table, "drag-select", quote!(false))?;
            let receiver = quote!(self);
            let projection = TableProjection::for_input(&receiver);
            let available =
                self.element_allows_routed_input(table, key == root_key, &projection)?;
            let selected = self.typed_event(
                table,
                "selection-changed",
                &quote!(count as ::core::primitive::i64),
            )?;
            let cell_changed = self.typed_event_values(
                table,
                "current-cell-changed",
                &[current_row.clone(), quote!(__xr_column)],
            )?;
            let has_cell_handler = !cell_changed.is_empty();
            let cell_changed = has_cell_handler.then(|| {
                quote! {
                    let __xr_column = self.#selection_snapshot().current_column_index();
                    #cell_changed
                }
            });
            if let Some(id) = id {
                selection_reads.extend(quote!(#id => Some(self.#selection_snapshot()),));
                selection_writes.extend(quote!(#id => self.#select_table(action),));
            }
            let column_count = table_columns(table).count();
            methods.extend(quote! {
                fn #selection_snapshot(&self) -> ::xrack_runtime::TableSelectionSnapshot {
                    let model = #model;
                    self.__state.#selection.snapshot_with(
                        model, #column_count, || #current_row, || #target, || #multiple,
                        || #column_order,
                    )
                }
                fn #select_table(&self, action: ::xrack_runtime::TableSelectionAction) -> ::core::primitive::bool {
                    self.#select_command(::xrack_runtime::TableSelectionCommand::Visual(action))
                }
                fn #select_command(&self, command: ::xrack_runtime::TableSelectionCommand) -> ::core::primitive::bool {
                    let Some(change) = self.__state.#selection.apply_command(
                        command, #column_count, || #rows, || #current_row,
                        || ::xrack_runtime::TableSelectionOptions {
                            target: #target,
                            multiple: #multiple,
                            order: #column_order,
                            drag_select: false,
                        },
                    ) else { return false; };
                    self.#notify_selection(change, true)
                }
                fn #select_input(
                    &self, node: &::xrack_runtime::Node, action: ::xrack_runtime::ControlAction, input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    let ::core::option::Option::Some(change) = self.__state.#selection.apply_control(
                        node, input, || #available, || #rows,
                        || ::xrack_runtime::TableSelectionOptions {
                            target: #target,
                            multiple: #multiple,
                            order: #column_order,
                            drag_select: matches!(action, ::xrack_runtime::ControlAction::TableSelection(
                                ::xrack_runtime::TableSelectionAction::DragRange { .. },
                            )) && (#drag_select),
                        },
                        || #current_row,
                    ) else { return false; };
                    self.#notify_selection(change, node.table_selection.is_some())
                }
                fn #notify_selection(
                    &self, change: ::xrack_runtime::TableSelectionChange, notify_cell: ::core::primitive::bool,
                ) -> ::core::primitive::bool {
                    use ::xrack_runtime::TableSelectionEvent;
                    change.notify(notify_cell && #has_cell_handler, |event| match event {
                        TableSelectionEvent::CurrentRowChanged(index) => {
                            let __xr_next = index as ::core::primitive::i64;
                            #set_current_row
                            #current_row_changed
                        }
                        TableSelectionEvent::CurrentCellChanged => { #cell_changed }
                        TableSelectionEvent::SelectionChanged(count) => { #selected }
                    })
                }
            });

            if let Some(field) = self.record_field_binding(table, "row-key-field")? {
                let field = field_access(field.split('.'));
                let keys = format_ident!("__list_keys_{}", rust_key(key));
                fields.extend(quote!(#keys: ::std::rc::Rc<::xrack_runtime::ListSelectionKeys>,));
                defaults.extend(quote!(#keys: ::core::default::Default::default(),));
                let lookup = list_key_index_method(key);
                let select_key = list_select_key_method(key);
                let selected_keys = list_selection_keys_method(key);
                let replace_keys = list_replace_selection_method(key);
                methods.extend(quote! {
                    fn #lookup(&self, key: ::core::primitive::i64) -> ::core::primitive::i64 {
                        let rows = #rows;
                        self.__state.#keys.find(rows.source(), key, |row| row #field)
                            .and_then(|index| rows.positions().visual_index(index))
                            .map_or(-1, |index| index as ::core::primitive::i64)
                    }
                    fn #select_key(&self, key: ::core::primitive::i64) {
                        let change = self.__state.#selection.try_apply_command_for(
                            #column_count,
                            || ::core::result::Result::Ok::<_, ::core::convert::Infallible>(#rows),
                            || ::core::result::Result::Ok(#current_row),
                            || ::core::result::Result::Ok(::xrack_runtime::TableSelectionOptions {
                                target: #target,
                                multiple: #multiple,
                                order: #column_order,
                                drag_select: false,
                            }),
                            |rows| {
                                let row = self.__state.#keys.find(rows.source(), key, |row| row #field)?;
                                ::core::option::Option::Some(::xrack_runtime::TableSelectionCommand::Source {
                                    row, column: ::core::option::Option::None,
                                })
                            },
                        ).unwrap_or_else(|error| match error {});
                        if let ::core::option::Option::Some(change) = change {
                            self.#notify_selection(change, true);
                        }
                    }
                    fn #selected_keys(&self) -> ::xrack_runtime::VecModel<::core::primitive::i64> {
                        let rows = #rows;
                        let snapshot = self.__state.#selection.snapshot_with(
                            &rows, #column_count, || #current_row, || #target, || #multiple,
                            || #column_order,
                        );
                        self.__state.#keys.keys_for_rows(rows.source(), snapshot.keys(), |row| row #field).into()
                    }
                    fn #replace_keys(&self, keys: ::xrack_runtime::VecModel<::core::primitive::i64>) {
                        let keys = keys.into_snapshot();
                        let change = self.__state.#selection.try_replace_list_keys(
                            || ::core::result::Result::Ok::<_, ::core::convert::Infallible>(#rows),
                            || ::core::result::Result::Ok(#current_row),
                            || ::core::result::Result::Ok((#multiple) && (#target) == ::xrack_runtime::SelectionTarget::Rows),
                            |rows| self.__state.#keys.resolve_keys(rows.source(), &keys, |row| row #field),
                        ).unwrap_or_else(|error| match error {});
                        if let ::core::option::Option::Some(change) = change {
                            self.#notify_selection(change, false);
                        }
                    }
                });
                if self.key_scroll_targets.contains(key) {
                    let locator = list_key_locator_method(key);
                    methods.extend(quote! {
                        fn #locator(&self) -> ::xrack_runtime::ListRowLocator {
                            let rows = ::std::rc::Rc::new(#rows);
                            ::xrack_runtime::ListRowLocator::new(rows.clone()).with_business_keys(
                                self.__state.#keys.clone(),
                                rows.source_model().clone(),
                                ::core::option::Option::Some(rows.positions().clone()),
                                |row| row #field,
                            )
                        }
                    });
                }
            }

            let auto_sort = table.require_item_kind() == Ok(ItemKind::StandardTableView)
                && table
                    .children_of(OperationKind::Bind)
                    .any(|bind| bind.attr("name") == Ok("auto-sort"));
            let auto_sort_enabled = self.binding_value_or(table, "auto-sort", quote!(false))?;
            let filter_field = self.record_field_binding(table, "filter-field")?;
            let visible_field = self.record_field_binding(table, "row-visible-field")?;
            let projected = auto_sort || filter_field.is_some() || visible_field.is_some();
            let standard = table.require_item_kind() == Ok(ItemKind::StandardTableView);
            if standard {
                let cache = table_row_cache_field(key);
                fields.extend(quote!(#cache: ::xrack_runtime::StandardTableRowCache,));
                defaults.extend(quote!(#cache: ::core::default::Default::default(),));
            }
            if standard || visible_field.is_some() {
                let binding = if standard {
                    self.standard_table(table)?.model
                } else {
                    self.list_template(table)?.1
                };
                let Some(Type::RecordList(record)) = operand_type(binding) else {
                    return Err("table row projection requires a record list".into());
                };
                let row_type = ident(&record);
                let rows = table_rows_model_method(key);
                let body = if projected {
                    let compare = if auto_sort {
                        self.standard_table(table)?.columns.iter()
                            .enumerate()
                            .map(|(index, definition)| {
                                let field = field_access(definition.field.split('.'));
                                quote!(#index => ::xrack_runtime::TableField::compare_cells(&left #field, &right #field),)
                            })
                            .collect::<TokenStream>()
                    } else {
                        TokenStream::new()
                    };
                    let sort = quote!(|| if #auto_sort_enabled { self.__state.#field.get(|| None) } else { None });
                    let compare = quote!(|column, left, right| match column { #compare _ => ::core::cmp::Ordering::Equal });
                    if let Some(visible) = visible_field {
                        let visible = field_access(visible.split('.'));
                        let filter = filter_field
                            .as_ref()
                            .map(|filter| {
                                let filter = field_access(filter.split('.'));
                                quote!(Some(|item: &#row_type| (item #filter).as_str()))
                            })
                            .unwrap_or_else(|| quote!(None));
                        let query = self.binding_value_or(
                            table,
                            "filter-text",
                            quote!(::std::string::String::new()),
                        )?;
                        quote! {
                            self.__state.#row_order.projected_rows_with_visibility(
                                || #source, #sort, #compare, #filter, || #query, Some(|item: &#row_type| item #visible),
                            )
                        }
                    } else if let Some(filter) = filter_field {
                        let filter = field_access(filter.split('.'));
                        let query = self.binding_value_or(
                            table,
                            "filter-text",
                            quote!(::std::string::String::new()),
                        )?;
                        quote! {
                            self.__state.#row_order.projected_rows(
                                || #source, #sort, #compare, Some(|item| (item #filter).as_str()), || #query,
                            )
                        }
                    } else {
                        quote!(self.__state.#row_order.sorted_rows(|| #source, #sort, #compare))
                    }
                } else {
                    quote!(self.__state.#row_order.rows(#source))
                };
                methods.extend(quote! {
                    fn #rows(&self) -> ::xrack_runtime::TableRows<::xrack_runtime::VecModel<#row_type>> {
                        #body
                    }
                });
            }
            let move_guard = auto_sort.then(|| quote! {
                if #auto_sort_enabled && self.__state.#field.get(|| None).is_some() { return false; }
            });
            let row_moved = self.typed_event_values(
                table,
                "row-moved",
                &[
                    quote!(__xr_row as ::core::primitive::i64),
                    quote!(from),
                    quote!(to),
                ],
            )?;
            let count = table_columns(table).count();
            let moved = self.typed_event_values(
                table,
                "column-moved",
                &[
                    quote!(__xr_column as ::core::primitive::i64),
                    quote!(__xr_visual as ::core::primitive::i64),
                ],
            )?;
            fields.extend(quote!(#field: ::xrack_runtime::Property<::core::option::Option<::xrack_runtime::TableSort>>,));
            fields.extend(quote!(#widths: ::xrack_runtime::Property<::std::vec::Vec<::core::option::Option<::core::primitive::u32>>>,));
            fields.extend(quote!(#selection: ::xrack_runtime::TableSelection,));
            fields.extend(quote!(#heights: ::xrack_runtime::RowHeightOverrides,));
            fields.extend(quote!(#row_order: ::xrack_runtime::TableRowOrder,));
            fields.extend(
                quote!(#order: ::xrack_runtime::Property<::xrack_runtime::TableColumnOrder>,),
            );
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            defaults.extend(quote!(#widths: ::core::default::Default::default(),));
            defaults.extend(quote!(#selection: ::core::default::Default::default(),));
            defaults.extend(quote!(#order: ::core::default::Default::default(),));
            defaults.extend(quote!(#heights: ::core::default::Default::default(),));
            defaults.extend(quote!(#row_order: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #sort_table(&self, sort: ::core::option::Option<::xrack_runtime::TableSort>, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> ::core::primitive::bool {
                    let Some(__xr_cursor) = self.__state.#row_order.sort_rows(
                        &self.__state.#field, sort, input,
                        |column| match column { #sortable _ => false },
                        || #auto_sort_enabled, || #rows, || #current_row,
                    ) else { return false; };
                    if let Some(__xr_next) = __xr_cursor.map(|index| index as ::core::primitive::i64) {
                        #set_current_row
                        #current_row_changed
                    }
                    if let Some(__xr_sort) = sort {
                        if __xr_sort.descending { #descending } else { #ascending }
                    }
                    true
                }
                fn #set_height(&self, row: ::core::primitive::i64, height: ::xrack_runtime::Length) -> ::core::primitive::bool {
                    self.__state.#heights.set_row(row, height, || #rows)
                }
                fn #move_column(&self, from: ::core::primitive::i64, to: ::core::primitive::i64) -> ::core::primitive::bool {
                    if #managed_columns { return false; }
                    let (Ok(__xr_source), Ok(__xr_visual)) = (
                        <::core::primitive::usize as ::core::convert::TryFrom<_>>::try_from(from),
                        <::core::primitive::usize as ::core::convert::TryFrom<_>>::try_from(to),
                    ) else { return false; };
                    let __xr_current = self.__state.#order.get(::core::default::Default::default);
                    let Some((__xr_column, __xr_next)) = __xr_current.moved(#count, __xr_source, __xr_visual)
                    else { return false; };
                    self.__state.#order.set(__xr_next);
                    #moved
                    true
                }
                fn #move_row(&self, from: ::core::primitive::i64, to: ::core::primitive::i64, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> ::core::primitive::bool {
                    #move_guard
                    let Some((__xr_row, __xr_cursor)) = self.__state.#row_order.move_visible_row(
                        from, to, input, || #rows, || #current_row,
                    ) else { return false; };
                    if let Some(__xr_next) = __xr_cursor.map(|index| index as ::core::primitive::i64) {
                        #set_current_row
                        #current_row_changed
                    }
                    #row_moved
                    true
                }
            });
        }
        if !selection_reads.is_empty() {
            methods.extend(quote! {
                pub fn table_selection(&self, id: &::core::primitive::str) -> ::core::option::Option<::xrack_runtime::TableSelectionSnapshot> {
                    match id { #selection_reads _ => None }
                }
                pub fn select_table(&mut self, id: &::core::primitive::str, action: ::xrack_runtime::TableSelectionAction) -> ::core::primitive::bool {
                    match id { #selection_writes _ => false }
                }
            });
        }
        if !sort_reads.is_empty() {
            methods.extend(quote! {
                pub fn table_sort(&self, id: &::core::primitive::str) -> ::core::option::Option<::xrack_runtime::TableSort> {
                    match id { #sort_reads _ => None }
                }
                pub fn set_table_sort(&mut self, id: &::core::primitive::str, sort: ::core::option::Option<::xrack_runtime::TableSort>) -> ::core::primitive::bool {
                    match id { #sort_writes _ => false }
                }
            });
        }
        for (key, ty) in &self.picker_popups {
            let field = picker_field(key);
            let state = match ty {
                Type::Date => quote!(::xrack_runtime::DatePopupState),
                Type::Time => quote!(::xrack_runtime::TimePopupState),
                Type::Color => quote!(::xrack_runtime::ColorPopupState),
                Type::Font => quote!(::xrack_runtime::FontPopupState),
                _ => return Err("unsupported picker state".into()),
            };
            fields.extend(quote!(#field: #state,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
        }
        let mut split_saves = TokenStream::new();
        let mut split_restores = TokenStream::new();
        for key in &self.splits {
            let field = split_state_field(key);
            let element = self.elements[key];
            let save = split_save_method(key);
            let restore = split_restore_method(key);
            let panes = xrack_mlir::split_pane_names(element)?;
            let resized = self.typed_event_values(element, "resized", &[])?;
            let fixed_sizes = xrack_mlir::split_fill_slot(element)?.is_some();
            fields.extend(quote!(#field: ::xrack_runtime::SplitState,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #save(&self) -> ::std::string::String {
                    self.__state.#field.save(&[#(#panes),*], #fixed_sizes)
                }
                fn #restore(&self, state: &::core::primitive::str) -> ::core::primitive::bool {
                    let Some(changed) = self.__state.#field.restore(&[#(#panes),*], #fixed_sizes, state) else { return false; };
                    if changed { #resized }
                    true
                }
            });
            if let Some(id) = xrack_mlir::host_element_id(key, element.attr("id")?) {
                split_saves.extend(quote!(#id => Some(self.#save()),));
                split_restores.extend(quote!(#id => self.#restore(state),));
            }
        }
        if !split_saves.is_empty() {
            methods.extend(quote! {
                pub fn save_split_state(&self, id: &::core::primitive::str) -> ::core::option::Option<::std::string::String> {
                    match id { #split_saves _ => None }
                }
                pub fn restore_split_state(&mut self, id: &::core::primitive::str, state: &::core::primitive::str) -> ::core::primitive::bool {
                    match id { #split_restores _ => false }
                }
            });
        }
        let mut tree_reads = TokenStream::new();
        let mut tree_writes = TokenStream::new();
        for (&key, definition) in &self.trees {
            let field = tree_state_field(key);
            let element = self.elements[key];
            let repeater = repeat_field(self.visuals.repeats[element_key(definition.row)?].index());
            let model = self.expr(
                definition
                    .repeat
                    .model
                    .defining_operation()
                    .ok_or("missing tree model definition")?,
            )?;
            let tree = self.tree_projection(
                element,
                &quote!(self.__state.__visuals.#repeater.resolve_model(|| #model)),
            )?;
            let snapshot = tree_snapshot_method(key);
            let project = tree_projection_method(key);
            let record = ident(&definition.record);
            let command = tree_command_method(key);
            let select = tree_selection_method(key);
            let selection_info = tree_selection_info_method(key);
            let selection_keys = tree_selection_keys_method(key);
            let replace_selection = tree_replace_selection_method(key);
            let input = tree_input_method(key);
            let notify = format_ident!("__tree_notify_{}", rust_key(key));
            let current = self.control_value(element, "current-key", Type::Int)?;
            let receiver = quote!(self);
            let projection = TableProjection::for_input(&receiver);
            let available =
                self.element_allows_routed_input(element, key == root_key, &projection)?;
            let multiple = self.binding_value_or(element, "multi-select", quote!(false))?;
            let set = self.set_control(element, &quote!(key))?;
            let changed = self.typed_event(element, "changed", &quote!(key))?;
            let expanded = self.typed_event(element, "expanded", &quote!(__xr_event_key))?;
            let collapsed = self.typed_event(element, "collapsed", &quote!(__xr_event_key))?;
            let selected = self.typed_event(
                element,
                "selection-changed",
                &quote!(__xr_count as ::core::primitive::i64),
            )?;
            fields.extend(quote!(#field: ::xrack_runtime::TreeState,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #project(&self) -> (
                    ::std::sync::Arc<::xrack_runtime::TreeSnapshot>,
                    ::std::rc::Rc<::xrack_runtime::VecModel<#record>>,
                ) {
                    #tree
                }
                fn #snapshot(&self) -> ::std::sync::Arc<::xrack_runtime::TreeSnapshot> {
                    self.#project().0
                }
                fn #selection_info(&self, query: ::core::option::Option<::xrack_runtime::TreeSelectionLookup>)
                    -> (::core::primitive::i64, ::core::primitive::bool) {
                    let tree = self.#snapshot();
                    self.__state.#field.selection_info(&tree, #multiple, #current, query)
                }
                fn #selection_keys(&self) -> ::xrack_runtime::VecModel<::core::primitive::i64> {
                    let tree = self.#snapshot();
                    let current = (!#multiple).then(|| #current);
                    self.__state.#field.selected_keys(&tree, current).into()
                }
                fn #replace_selection(&self, keys: ::xrack_runtime::VecModel<::core::primitive::i64>) {
                    if let ::core::option::Option::Some(change) = self.__state.#field.replace_selection(
                        &keys.into_snapshot(), || self.#snapshot(), || #multiple,
                    ) {
                        self.#notify(::xrack_runtime::TreeControlChange::Selection(change));
                    }
                }
                fn #select(&self, command: ::xrack_runtime::TreeSelectionCommand) -> bool {
                    let ::core::option::Option::Some(change) = self.__state.#field.apply_selection(
                        command, || self.#snapshot(), || #multiple, || #current,
                    ) else { return false; };
                    self.#notify(::xrack_runtime::TreeControlChange::Selection(change))
                }
                fn #input(&self, node: &::xrack_runtime::Node, input: ::xrack_runtime::InputRoute<'_>) -> bool {
                    match self.__state.#field.apply_control(
                        node, input, || #available, || #multiple, || self.#snapshot(), || #current,
                    ) {
                        ::core::option::Option::Some(change) => self.#notify(change),
                        ::core::option::Option::None => false,
                    }
                }
                fn #notify(&self, change: ::xrack_runtime::TreeControlChange) -> bool {
                    change.notify(|event| match event {
                        ::xrack_runtime::TreeControlEvent::CurrentKeyChanged(key) => { #set #changed }
                        ::xrack_runtime::TreeControlEvent::SelectionChanged(__xr_count) => { #selected }
                        ::xrack_runtime::TreeControlEvent::Expanded(__xr_event_key) => { #expanded }
                        ::xrack_runtime::TreeControlEvent::Collapsed(__xr_event_key) => { #collapsed }
                    })
                }
                fn #command(&self, command: ::xrack_runtime::TreeCommand) -> bool {
                    let Some((change, current)) = self.__state.#field.apply_command(
                        command, || self.#snapshot(), || #current,
                    ) else { return false; };
                    self.#notify(::xrack_runtime::TreeControlChange::Expansion { change, current })
                }
            });
            if let Some(id) = xrack_mlir::host_element_id(key, element.attr("id")?) {
                tree_reads.extend(quote!(#id => Some(self.#snapshot()),));
                tree_writes.extend(quote!(#id => self.#command(command),));
            }
        }
        if !tree_reads.is_empty() {
            methods.extend(quote! {
                pub fn tree_snapshot(&self, id: &str) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::TreeSnapshot>> {
                    match id { #tree_reads _ => None }
                }
                pub fn command_tree(&mut self, id: &str, command: ::xrack_runtime::TreeCommand) -> bool {
                    match id { #tree_writes _ => false }
                }
            });
        }
        let mut stack_reads = TokenStream::new();
        let mut stack_writes = TokenStream::new();
        for (&key, &view) in &self.stacks {
            let field = stack_field(key);
            let snapshot = stack_snapshot_method(key);
            let navigate = stack_navigate_method(key);
            let mut routes = Vec::new();
            let mut guards = TokenStream::new();
            let mut activated = TokenStream::new();
            let mut deactivated = TokenStream::new();
            let mut removed = TokenStream::new();
            for page in scene_children(view) {
                let route = page.attr("id")?;
                routes.push(route);
                if let Some(handler) = page
                    .children_of(OperationKind::Handler)
                    .find(|handler| handler.attr("name") == Ok("leave-requested"))
                {
                    let body = self.typed_event_values(
                        page,
                        "leave-requested",
                        &[quote!(__xr_destination.to_owned()), quote!(__xr_removing)],
                    )?;
                    let result = handler
                        .children_of(OperationKind::Return)
                        .next()
                        .ok_or("missing leave-requested result")?;
                    let result = self.expr(self.operand(result, 0)?)?;
                    guards.extend(quote!(#route => { #body #result },));
                }
                for (event, arms) in [
                    ("activated", &mut activated),
                    ("deactivated", &mut deactivated),
                    ("removed", &mut removed),
                ] {
                    let body = self.typed_event_values(page, event, &[])?;
                    if !body.is_empty() {
                        arms.extend(quote!(#route => { #body },));
                    }
                }
            }
            let initial = view
                .children_of(OperationKind::Bind)
                .find(|binding| binding.attr("name") == Ok("initial-page"))
                .map(|binding| self.visual_value(binding, &self.visuals))
                .transpose()?
                .unwrap_or_else(|| quote!(::std::string::String::new()));
            let changed = self.typed_event_values(
                view,
                "changed",
                &[quote!(__xr_current.to_owned()), quote!(__xr_depth)],
            )?;
            fields.extend(quote!(#field: ::xrack_runtime::StackState,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #snapshot(&self) -> ::std::sync::Arc<::xrack_runtime::StackSnapshot> {
                    self.__state.#field.snapshot(&[#(#routes),*], || #initial)
                }
                fn #navigate(&self, expected: ::core::option::Option<::core::primitive::u64>, action: ::xrack_runtime::StackNavigation<'_>, input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> bool {
                    self.__state.#field.navigate_guarded(
                        &[#(#routes),*], || #initial, expected, action,
                        |__xr_route, __xr_destination, __xr_removing| {
                            if input.is_some_and(|input| !input.is_current()) { return false; }
                            let check = || match __xr_route { #guards _ => true };
                            let allowed = match input {
                                Some(input) => input.without_new_reads(check),
                                None => check(),
                            };
                            allowed && input.is_none_or(|input| input.is_current())
                        },
                        |__xr_change| __xr_change.notify(|event| match event {
                            ::xrack_runtime::StackEvent::Deactivated(__xr_route) => match __xr_route { #deactivated _ => {} },
                            ::xrack_runtime::StackEvent::Removed(__xr_route) => match __xr_route { #removed _ => {} },
                            ::xrack_runtime::StackEvent::Activated(__xr_route) => match __xr_route { #activated _ => {} },
                            ::xrack_runtime::StackEvent::Changed { current: __xr_current, depth: __xr_depth } => { #changed }
                        }),
                    )
                }
            });
            if let Some(id) = xrack_mlir::host_element_id(key, view.attr("id")?) {
                stack_reads.extend(quote!(#id => Some(self.#snapshot()),));
                stack_writes.extend(quote!(#id => self.#navigate(None, action, None),));
            }
        }
        if !stack_reads.is_empty() {
            methods.extend(quote! {
                pub fn stack_snapshot(&self, id: &str) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::StackSnapshot>> {
                    match id { #stack_reads _ => None }
                }
                pub fn navigate_stack(&mut self, id: &str, action: ::xrack_runtime::StackNavigation<'_>) -> bool {
                    match id { #stack_writes _ => false }
                }
            });
        }
        let globals =
            (!self.globals.is_empty()).then(|| quote!(__globals: __inputs.__globals.clone(),));
        let mut instance_routes = TokenStream::new();
        let locale = self
            .with_locale
            .then(|| quote!(__locale: __inputs.__locale.clone(),));
        let appearance = self
            .with_appearance
            .then(|| quote!(__appearance: __inputs.__appearance.clone(),));
        for (&key, &instance) in &self.instances {
            let field = instance_field(key);
            let component_name = instance.attr("component")?;
            let component = ident(component_name);
            let child_inputs = format_ident!("__Inputs_{}", rust_name(component_name));
            let bindings = self.instance_inputs(instance, None, None)?;
            fields.extend(quote!(#field: ::xrack_runtime::LoaderChild<#component>,));
            defaults.extend(quote! {
                #field: {
                    let __xr_child_inputs = #child_inputs {
                        #bindings
                        #locale
                        #appearance
                        #globals
                        ..::core::default::Default::default()
                    };
                    ::xrack_runtime::LoaderChild::new(move || #component::#allocate(__xr_child_inputs))
                },
            });
            if self.initialize_once {
                once_initializers.extend(quote!(self.__state.#field.__initialize_once();));
            }
            instance_routes.extend(quote!(#key => self.__state.#field.__dispatch(id, event),));
        }

        let finalize_construction = self.initialize_once.then(|| quote! {
            fn __new(__inputs: #inputs) -> Self {
                let component = Self::__allocate(__inputs);
                component.__finish_construction();
                component
            }

            fn __finish_construction(&self) {
                if let ::core::option::Option::Some(build) = ::xrack_runtime::LoaderBuild::current() {
                    let weak = self.as_weak();
                    build.complete(move || {
                        if let ::core::option::Option::Some(component) = weak.upgrade() {
                            component.__initialize_once();
                        }
                        Ok(())
                    });
                } else {
                    self.__initialize_once();
                }
            }

            fn __initialize_once(&self) {
                if self.__state.__once_initialized.replace(true) {
                    return;
                }
                #once_initializers
            }
        });

        for &(instance, repeat) in &self.instance_handlers {
            let owner = element_key(instance)?;
            for callback in instance.children_of(OperationKind::Callback) {
                methods.extend(self.callback_body(owner, callback, repeat)?);
            }
        }
        for (owner, callback) in self.declared_callbacks(component) {
            let name = callback.attr("name")?;
            let callback_name = rust_name(name);
            let input_field = callback_input_field(name);
            let field = callback_method("callback_slot", owner, name);
            let setter = callback_method("set_cb", owner, name);
            let on = format_ident!("on_{callback_name}");
            let invoke = format_ident!("invoke_{callback_name}");
            let invoke_internal = callback_method("invoke_cb", owner, name);
            let params = callback.parameters()?;
            let types: Vec<_> = params.iter().map(|p| host_ty(&p.ty)).collect();
            let args: Vec<_> = params.iter().map(|p| parameter_ident(&p.name)).collect();
            let returns = self.callback_returns(callback)?;
            let call_trait = Self::callback_trait(callback);
            let pure = callback.attribute("pure") == Some("true");
            let handle = quote!(::std::rc::Rc<dyn ::core::ops::Fn(#(#types),*) #returns>);
            if owner == "root" {
                let installed = if pure {
                    quote!(callback)
                } else {
                    let arguments: Vec<_> = (0..params.len())
                        .map(|index| format_ident!("__xr_arg_{index}"))
                        .collect();
                    quote!({
                        let callback = ::xrack_runtime::EffectfulCallback::new(callback);
                        move |#(#arguments),*| {
                            callback.try_call(|handler| handler(#(#arguments),*))
                                .unwrap_or_else(|error| ::core::panic!("{}", error))
                        }
                    })
                };
                input_fields.extend(quote!(#input_field: ::core::option::Option<#handle>,));
                methods.extend(quote! {
                    pub fn #on(&mut self, callback: impl #call_trait(#(#types),*) #returns + 'static) {
                        self.#setter(::std::rc::Rc::new(#installed));
                    }
                    pub fn #invoke(&mut self #(, #args: #types)*) #returns {
                        self.#invoke_internal(#(#args),*)
                    }
                });
            }
            let (invoke_body, install) = if callback.attribute("alias_owner").is_some() {
                if callback.attribute("implementation") == Some("true") {
                    methods.extend(self.callback_body(owner, callback, None)?);
                }
                let (target, name) = self
                    .callback_graph
                    .resolve(self.callback_graphs, (owner, name))?;
                (
                    self.callable_method(
                        "invoke_cb",
                        &quote!(self),
                        target,
                        name,
                        &quote!(#(#args),*),
                    ),
                    self.callable_method("set_cb", &quote!(self), target, name, &quote!(callback)),
                )
            } else {
                let forwarded = self
                    .analysis
                    .callback_forwards
                    .get(&[(owner, name)][..])
                    .map(|forward| self.forwarded_callback(forward))
                    .transpose()?
                    .flatten();
                let incoming = match (owner == "root", forwarded) {
                    (true, Some(forwarded)) => {
                        quote!(__inputs.#input_field.take().or_else(|| #forwarded))
                    }
                    (true, None) => quote!(__inputs.#input_field.take()),
                    (false, Some(forwarded)) => forwarded,
                    (false, None) => quote!(::core::option::Option::None),
                };
                fields.extend(quote!(#field: ::xrack_runtime::CallbackSlot<#handle>,));
                defaults.extend(quote!(#field: ::xrack_runtime::CallbackSlot::new(#incoming),));
                let track = pure.then(|| quote!(self.__state.#field.track();));
                let statements = self.statements(callback)?;
                let mut fallback = self.callback_fallback(callback)?;
                if pure
                    && params.is_empty()
                    && callback.cache_callback_default()
                    && let Some(result) = callback.children_of(OperationKind::Return).next()
                {
                    let cache = callback_method("default_cache", owner, name);
                    let ty = host_ty(&value_type(self.operand(result, 0)?)?);
                    fields.extend(quote!(#cache: ::xrack_runtime::Property<#ty>,));
                    defaults.extend(quote!(#cache: ::core::default::Default::default(),));
                    fallback = quote!(self.__state.#cache.get(|| { #fallback }));
                }
                (
                    quote! {
                        #track
                        #statements
                        if let ::core::option::Option::Some(__callback) = self.__state.#field.get() {
                            __callback(#(#args),*)
                        } else { #fallback }
                    },
                    quote!(self.__state.#field.set(callback);),
                )
            };
            let inline = callback
                .inline_callback_default()
                .then(|| quote!(#[inline(always)]));
            methods.extend(quote! {
                fn #setter(&self, callback: #handle) { #install }
                #inline
                fn #invoke_internal(&self #(, #args: #types)*) #returns { #invoke_body }
            });
        }

        let secondary_windows = if self.secondary_windows.is_empty() {
            TokenStream::new()
        } else {
            let mut registrations = TokenStream::new();
            for &window in &self.secondary_windows {
                let key = element_key(window)?;
                let child = window
                    .children_of(OperationKind::Instance)
                    .next()
                    .ok_or("missing secondary window component")?;
                let child = instance_field(element_key(child)?);
                let slot = secondary_window_member(key, "slot");
                let register = secondary_window_member(key, "register");
                let visibility = secondary_window_member(key, "visible");
                let command = secondary_window_member(key, "command");
                let visible = self.control_value(window, "visible", Type::Bool)?;
                let set = self.set_control_property(window, "visible", &quote!(visible))?;
                fields.extend(quote!(#slot: ::xrack_runtime::SecondaryWindowSlot,));
                defaults.extend(quote!(#slot: ::core::default::Default::default(),));
                methods.extend(quote! {
                    fn #visibility(&self, visible: ::core::primitive::bool) { #set }

                    fn #command(&self, command: ::xrack_runtime::SecondaryWindowCommand) {
                        command.apply(
                            || #visible,
                            |visible| self.#visibility(visible),
                            || self.__state.#child.__state.__window.request_close(),
                        );
                    }

                    fn #register(&self) -> ::core::option::Option<::xrack_runtime::SecondaryWindowRegistration> {
                        if !(#visible) { return None; }
                        let child = self.__state.#child.as_weak();
                        let owner = self.as_weak();
                        Some(self.__state.#slot.register(
                            move || child.upgrade().map(|child| ::std::boxed::Box::new(child) as ::std::boxed::Box<dyn ::xrack_runtime::Component>),
                            move || { if let Some(owner) = owner.upgrade() { owner.#visibility(false); } },
                        ))
                    }
                });
                registrations.extend(quote!(windows.extend(self.#register());));
            }
            fields.extend(quote!(__secondary_windows: ::xrack_runtime::Property<::std::rc::Rc<[::xrack_runtime::SecondaryWindowRegistration]>>,));
            defaults.extend(quote!(__secondary_windows: ::core::default::Default::default(),));
            quote! {
                fn secondary_windows(&self) -> ::core::option::Option<::std::rc::Rc<[::xrack_runtime::SecondaryWindowRegistration]>> {
                    Some(self.__state.__secondary_windows.get(|| {
                        let mut windows = ::std::vec::Vec::new();
                        #registrations
                        windows.into()
                    }))
                }
            }
        };

        let window_lifecycle = if root
            .require_item_kind()
            .is_ok_and(|kind| matches!(kind, ItemKind::Window | ItemKind::ApplicationWindow))
        {
            fields.extend(quote! {
                __window: ::xrack_runtime::WindowLifecycle,
            });
            defaults.extend(quote! {
                __window: ::core::default::Default::default(),
            });
            let close = if let Some(handler) = root
                .children_of(OperationKind::Handler)
                .find(|handler| handler.attr("name") == Ok("close-requested"))
            {
                let statements = self.statements(handler)?;
                let result = handler
                    .children_of(OperationKind::Return)
                    .next()
                    .ok_or("missing close-requested result")?;
                let value = self.expr(self.operand(result, 0)?)?;
                quote!(#statements #value)
            } else {
                quote!(true)
            };
            let application_state_event =
                self.typed_event(root, "application-state-changed", &quote!(__xr_state))?;
            let gamepad = if let Some(handler) = root
                .children_of(OperationKind::Handler)
                .find(|handler| handler.attr("name") == Ok(GAMEPAD_CHANGED))
            {
                let parameters: Vec<_> = handler
                    .parameters()?
                    .iter()
                    .map(|parameter| parameter_ident(&parameter.name))
                    .collect();
                let fields = [
                    quote!(device),
                    quote!(connected),
                    quote!(left_stick),
                    quote!(right_stick),
                    quote!(buttons),
                    quote!(left_trigger),
                    quote!(right_trigger),
                ];
                let statements = self.statements(handler)?;
                quote! {
                    fn accepts_gamepad(&self) -> ::core::primitive::bool { true }

                    #[allow(unused_parens, unused_variables)]
                    fn gamepad_changed(&mut self, __gamepad: ::xrack_runtime::GamepadEvent) {
                        #(let #parameters = __gamepad.#fields;)*
                        #statements
                    }
                }
            } else {
                TokenStream::new()
            };
            quote! {
                #gamepad

                #[allow(unused_parens)]
                fn close_requested(&mut self) -> ::core::primitive::bool {
                    #close
                }

                fn take_window_close_request(&mut self) -> ::core::primitive::bool {
                    self.__state.__window.take_close_request()
                }

                fn take_window_commands(&mut self) -> ::std::vec::Vec<::xrack_runtime::WindowCommand> {
                    self.__state.__window.take_commands()
                }

                fn has_window_commands(&self) -> ::core::primitive::bool {
                    self.__state.__window.has_commands()
                }

                fn publish_window_status(&self, status: ::xrack_runtime::WindowStatus) {
                    self.__state.__window.publish(status);
                }

                fn publish_application_state(&mut self, __xr_state: ::xrack_runtime::ApplicationState, notify: ::core::primitive::bool) {
                    if self.__state.__window.publish_application_state(__xr_state) && notify {
                        #application_state_event
                    }
                }

                fn publish_window_geometry(&self, geometry: ::xrack_runtime::WindowGeometry) {
                    self.__state.__window.publish_geometry(geometry);
                }
            }
        } else {
            TokenStream::new()
        };

        let groups = button_group_members(root);
        let exported_scene = component.children_of(OperationKind::Property)
            .find(|property| property.attribute("name") == Some("scene")
                && property.attribute("visibility") != Some("private"))
            .map(|property| self.operand(property, 0).and_then(value_type))
            .transpose()?
            .filter(|ty| *ty == Type::SceneModel3D)
            .map(|_| quote! {
                fn exported_scene3d(&self) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::SceneModel>> {
                    ::core::option::Option::Some(self.get_scene())
                }
            })
            .or_else(|| (root.item_kind() == Some(ItemKind::SceneView3D)).then(|| quote! {
                fn exported_scene3d(&self) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::SceneModel>> {
                    ::xrack_runtime::Component::render_shared(self).export_live_spatial_scene(self.as_weak())
                }
            }));
        let exclusive_button_paths: Vec<_> = groups
            .values()
            .flatten()
            .filter(|(_, member)| {
                member.item_kind().is_some_and(ItemKind::is_push_button)
                    && radio_group_ref(*member).is_some()
            })
            .map(|(path, _)| quote!([#(#path),*]))
            .collect();
        let exclusive_button_dispatch = if exclusive_button_paths.is_empty() {
            TokenStream::new()
        } else {
            quote! {
                RoutedEvent::Dispatch("clicked") if matches!(path, #(#exclusive_button_paths)|*) =>
                    scene.at_path(path).is_some_and(|node| {
                        self.__control_path(path, node, ::xrack_runtime::ControlAction::ActivateRadioOption, input)
                    }),
            }
        };
        self.declare_check_groups(&groups, &mut fields, &mut defaults, &mut methods)?;
        let mut render = TokenStream::new();
        for &loader in &self.mesh_loaders {
            let slot = mesh_loader_slot(element_key(loader)?);
            fields.extend(quote!(#slot: ::xrack_runtime::MeshLoader3D,));
            defaults.extend(quote!(#slot: ::core::default::Default::default(),));
            let declaration =
                xrack_resources::visual::runtime_asset_source_file(loader, self.entry_file);
            let declaration = declaration.as_ref();
            let source =
                self.binding_value_or(loader, "source", quote!(::std::string::String::new()))?;
            let active = self.binding_value_or(loader, "active", quote!(true))?;
            let revision = self.binding_value_or(loader, "revision", quote!(0))?;
            let lod = self.binding_value_or(loader, "auto-lod", quote!(false))?;
            let lightmap = self.binding_value_or(loader, "lightmap-uv", quote!(false))?;
            let instances = self.binding_value_or(
                loader,
                "instance-table",
                quote!(::core::default::Default::default()),
            )?;
            render.extend(quote! {
                self.__state.#slot.configure(
                    #declaration, &(#source), #active, #revision,
                    ::xrack_runtime::scene3d::MeshImportOptions { automatic_lod: #lod, lightmap_uv: #lightmap },
                );
                self.__state.#slot.set_instance_table(#instances);
            });
        }
        let (prepare_loaders, attach_loaders) = self.scene_loader_registrations(&mut methods)?;
        render.extend(prepare_loaders);
        let node = self.render(root, &self.visuals, &mut render, &mut 0)?;
        if !attach_loaders.is_empty() {
            render.extend(quote! {
                let mut __xr_root = #node;
                #attach_loaders
                let mut #node = __xr_root;
            });
        }
        self.bind_button_groups(&groups, &node, &mut render)?;
        self.append_area_2d_methods(&mut methods)?;
        self.append_scene_delegate_commits(&node, &mut render, &mut methods)?;
        if self.with_fonts {
            render.extend(quote! {
                let mut #node = #node;
                #node.set_embedded_fonts(&__XR_FONTS);
            });
        }
        let mut dispatch = TokenStream::new();
        let mut path_dispatch = TokenStream::new();
        let mut dispatch_handlers = TokenStream::new();
        self.dispatch_arms(
            root,
            &mut Vec::new(),
            &mut dispatch,
            &mut path_dispatch,
            &mut dispatch_handlers,
        )?;
        let mut edits = TokenStream::new();
        self.edit_arms(root, &mut Vec::new(), &mut edits)?;
        let mut ranges = TokenStream::new();
        self.range_arms(root, &mut Vec::new(), &mut ranges)?;
        let mut controls = TokenStream::new();
        self.control_arms(root, &mut Vec::new(), &mut controls)?;
        let mut focus = TokenStream::new();
        self.focus_arms(root, &mut Vec::new(), &mut focus)?;
        let mut keys = TokenStream::new();
        self.key_arms(root, &mut Vec::new(), &mut keys)?;
        let mut wheels = TokenStream::new();
        let mut pointers = TokenStream::new();
        let mut input_availability = TokenStream::new();
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        self.pointer_input_arms(
            root,
            &mut Vec::new(),
            &mut wheels,
            &mut pointers,
            &mut input_availability,
            &projection,
        )?;
        let mut drag = TokenStream::new();
        self.drag_arms(root, &mut Vec::new(), &mut drag)?;
        for (&key, &view) in &self.elements {
            if !has_virtual_rows(view) {
                continue;
            }
            if matches!(
                view.require_item_kind(),
                Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
            ) {
                methods.extend(self.list_selection_methods(view)?);
            }
            if self.view_count_targets.contains(key) {
                let count = view_count_method(key);
                let count_body = self.view_count_body(view)?;
                methods.extend(quote! {
                    fn #count(&self, source: ::core::primitive::bool) -> ::core::primitive::i64 {
                        #count_body
                    }
                });
            }
            if self.list_selection_targets.contains(key) {
                let method = list_selected_index_method(key);
                let index = self.list_selection_index(view)?;
                let count = view_count_method(key);
                let resolve = if xrack_resources::visual::keyed_list(view) {
                    index
                } else {
                    quote!({
                        let index = #index;
                        if index < 0 { return -1; }
                        ::xrack_runtime::ListMetrics::effective_index(index, self.#count(false) as ::core::primitive::usize)
                    })
                };
                methods.extend(quote! {
                    fn #method(&self) -> ::core::primitive::i64 { #resolve }
                });
            }
            let lookup = view_index_method(key);
            let index_body = self.view_index_body(view)?;
            if matches!(
                view.require_item_kind(),
                Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
            ) && let Some(field) = self.record_field_binding(view, "row-key-field")?
            {
                let field = field_access(field.split('.'));
                let keys = format_ident!("__list_keys_{}", rust_key(key));
                let current_key = self.control_value(view, "current-key", Type::Int)?;
                let (model, source, visible, original) = if has_list_visibility(view) {
                    let projection = visible_list_model(key);
                    (
                        quote!(self.#projection()),
                        quote!(model.source()),
                        quote!(model.positions().visual_index(index)),
                        quote!(model.positions().source_index(index)),
                    )
                } else {
                    (
                        self.view_source_model(view)?,
                        quote!(&*model),
                        quote!(::core::option::Option::Some(index)),
                        quote!(::core::option::Option::Some(index)),
                    )
                };
                let index = list_selection_index_method(key);
                let key_at = list_selection_key_method(key);
                fields.extend(quote!(#keys: ::std::rc::Rc<::xrack_runtime::ListSelectionKeys>,));
                defaults.extend(quote!(#keys: ::core::default::Default::default(),));
                let selected_keys = list_selection_keys_method(key);
                let replace_selection = list_replace_selection_method(key);
                let selection = list_selection_field(key);
                let selection_rows = self.list_selection_rows(view)?;
                let multiple = self.binding_value_or(view, "multi-select", quote!(false))?;
                let sample_rows = quote! {
                    let rows = ::std::cell::OnceCell::new();
                    let __xr_model = || rows.get_or_init(|| #selection_rows);
                    let read = || ::core::result::Result::Ok::<_, ::core::convert::Infallible>(__xr_model().clone());
                    let current = || {
                        let rows = __xr_model();
                        let key = #current_key;
                        ::core::result::Result::Ok(self.__state.#keys.find(rows.source(), key, |row| row #field)
                            .and_then(|index| rows.positions().visual_index(index))
                            .map_or(-1, |index| index as ::core::primitive::i64))
                    };
                };
                let (selection_ref, replace) = if list_multi_selection(view) {
                    let notify = self.list_selection_notifier(view)?;
                    (
                        quote!(::core::option::Option::Some(&self.__state.#selection)),
                        quote! {
                            #sample_rows
                            let keys = keys.into_snapshot();
                            let change = self.__state.#selection.try_replace_list_keys(
                                read, current, || ::core::result::Result::Ok(#multiple),
                                |rows| self.__state.#keys.resolve_keys(rows.source(), &keys, |row| row #field),
                            ).unwrap_or_else(|error| match error {});
                            if let ::core::option::Option::Some(change) = change {
                                change.notify(false, #notify);
                            }
                        },
                    )
                } else {
                    (quote!(::core::option::Option::None), quote!(let _ = keys;))
                };
                methods.extend(quote! {
                    fn #selected_keys(&self) -> ::xrack_runtime::VecModel<::core::primitive::i64> {
                        #sample_rows
                        ::xrack_runtime::TableSelection::try_list_selected_keys(
                            #selection_ref, read, current, || ::core::result::Result::Ok(#multiple),
                            |rows, selection| self.__state.#keys.keys_for_rows(rows.source(), selection, |row| row #field),
                        ).unwrap_or_else(|error| match error {}).into()
                    }
                    fn #replace_selection(&self, keys: ::xrack_runtime::VecModel<::core::primitive::i64>) {
                        #replace
                    }
                });
                let find = list_key_index_method(key);
                let select = list_select_key_method(key);
                let set = self.set_control_property(view, "current-key", &quote!(key))?;
                let changed = self.typed_event(view, "changed", &quote!(index))?;
                let select_body = if list_multi_selection(view) {
                    let method = list_selection_command_method(key);
                    quote!(self.#method(::xrack_runtime::ListSelectionCommand::Key(key));)
                } else {
                    quote! {
                        let index = self.#find(key);
                        if index >= 0 && key != (#current_key) {
                            #set
                            #changed
                        }
                    }
                };
                if self.key_scroll_targets.contains(key) {
                    let locator = list_key_locator_method(key);
                    let (model, source, order) = if has_list_visibility(view) {
                        let projection = visible_list_model(key);
                        (
                            quote!(::std::rc::Rc::new(self.#projection())),
                            quote!(model.source_model().clone()),
                            quote!(Some(model.positions().clone())),
                        )
                    } else {
                        (model.clone(), quote!(model.clone()), quote!(None))
                    };
                    methods.extend(quote! {
                        fn #locator(&self) -> ::xrack_runtime::ListRowLocator {
                            let model = #model;
                            ::xrack_runtime::ListRowLocator::new(model.clone()).with_business_keys(
                                self.__state.#keys.clone(), #source, #order, |row| row #field,
                            )
                        }
                    });
                }
                methods.extend(quote! {
                    fn #find(&self, key: ::core::primitive::i64) -> ::core::primitive::i64 {
                        if key < 0 { return -1; }
                        let model = #model;
                        self.__state.#keys.find(#source, key, |row| row #field)
                            .and_then(|index| #visible)
                            .map_or(-1, |index| index as ::core::primitive::i64)
                    }
                    fn #select(&self, key: ::core::primitive::i64) {
                        #select_body
                    }
                    fn #index(&self) -> ::core::primitive::i64 {
                        self.#find(#current_key)
                    }
                    fn #key_at(&self, index: ::core::primitive::usize) -> ::core::option::Option<::core::primitive::i64> {
                        let model = #model;
                        let index = (#original)?;
                        self.__state.#keys.key_at(#source, index, |row| row #field)
                    }
                });
            }
            let select = source_selection_method(key);
            let selection_body = self.source_selection_body(view)?;
            methods.extend(quote! {
                fn #lookup(
                    &self, index: ::core::primitive::usize, direction: ::xrack_runtime::ViewIndex,
                ) -> ::core::option::Option<::core::primitive::usize> {
                    #index_body
                }

                fn #select(&self, source: ::core::primitive::i64, column: ::core::option::Option<::core::primitive::i64>) {
                    let Ok(source) = <::core::primitive::usize as ::core::convert::TryFrom<_>>::try_from(source)
                    else { return; };
                    #selection_body
                }
            });
            if has_list_visibility(view) {
                let (binding, source) = if view.require_item_kind()
                    == Ok(ItemKind::StandardListView)
                {
                    let binding = model_binding(view).ok_or("list visibility requires a model")?;
                    let model = self.visual_value(binding, &self.visuals)?;
                    (binding, quote!(::std::rc::Rc::new(#model)))
                } else {
                    let (row, repeat) = self.list_template(view)?;
                    let field = repeat_field(self.visuals.repeats[element_key(row)?].index());
                    let model = self.expr(self.operand(repeat, 0)?)?;
                    (
                        repeat,
                        quote!(self.__state.__visuals.#field.resolve_model(|| #model)),
                    )
                };
                let Some(Type::RecordList(record)) = operand_type(binding) else {
                    return Err("list visibility requires a record list".into());
                };
                let record = ident(&record);
                let path = self
                    .record_field_binding(view, "row-visible-field")?
                    .ok_or("missing list visibility field")?;
                let visible = field_access(path.split('.'));
                let model = visible_list_model(key);
                let order = format_ident!("__list_visibility_order_{}", rust_key(key));
                fields.extend(quote!(#order: ::xrack_runtime::TableRowOrder,));
                defaults.extend(quote!(#order: ::core::default::Default::default(),));
                methods.extend(quote! {
                    fn #model(&self) -> ::xrack_runtime::TableRows<::xrack_runtime::VecModel<#record>> {
                        self.__state.#order.visible_rows(|| #source, |item: &#record| item #visible)
                    }
                });
            }
            let field = list_renderer_field(key);
            let method = list_rows_method(key);
            let body = self.list_row_body(view)?;
            fields.extend(quote!(#field: ::std::cell::OnceCell<::xrack_runtime::ListRowRenderer>,));
            defaults.extend(quote!(#field: ::core::default::Default::default(),));
            methods.extend(quote! {
                fn #method(
                    &self,
                    __range: ::core::ops::Range<::core::primitive::usize>,
                    __xr_columns: &::xrack_runtime::TableColumnWindow,
                    __xr_scene: ::core::option::Option<&::xrack_runtime::Node>,
                ) -> ::std::vec::Vec<::xrack_runtime::Node> {
                    #body
                }
            });
        }
        let mut edit_navigation = TokenStream::new();
        self.table_edit_navigation_arms(root, &mut Vec::new(), &mut edit_navigation)?;
        let mut clipboard = TableClipboardArms::default();
        self.table_clipboard_arms(root, &mut Vec::new(), &mut clipboard)?;
        let TableClipboardArms {
            copies,
            pastes,
            paste_stamps,
            replays,
            fields: history_fields,
            defaults: history_defaults,
            methods: history_methods,
        } = clipboard;
        fields.extend(history_fields);
        defaults.extend(history_defaults);
        methods.extend(history_methods);
        let record_editor_visibility = matches!(
            root.require_item_kind(),
            Ok(ItemKind::TableView | ItemKind::StandardTableView | ItemKind::TreeView)
        )
        .then(|| quote!(input.record_root_visibility_override(&self.__state.__binding_lifetime);));
        let mut delegate_events = TokenStream::new();
        let mut delegates = TokenStream::new();
        self.delegate_event_arms(root, &mut Vec::new(), &mut delegate_events, &mut delegates)?;
        let set_appearance_context = self.with_appearance.then(|| {
            quote! {
                fn set_system_appearance_context(&self, context: ::xrack_runtime::SystemAppearanceContext) {
                    self.__state.__appearance.set_context(context);
                }
            }
        });
        let set_locale_context = self.with_locale.then(|| {
            quote! {
                fn set_locale_context(&self, context: ::xrack_runtime::LocaleContext) {
                    self.__state.__locale.set_context(context);
                }
            }
        });
        let global_handle = (component.attribute("global") == Some("true")).then(|| {
            quote! {
                __global_context: ::core::option::Option<::std::rc::Rc<__XrGlobals>>,
            }
        });
        let init_handle = global_handle
            .as_ref()
            .map(|_| quote!(__global_context: None,));
        let weak_handle = global_handle
            .as_ref()
            .map(|_| quote!(__global_context: __state.__globals.upgrade(),));
        let constructor = (component.attribute("global") != Some("true")).then(|| {
            quote! {
                pub fn new() -> Self {
                    Self::__new(::core::default::Default::default())
                }
            }
        });
        let default = constructor.as_ref().map(|_| {
            quote! {
                impl ::core::default::Default for #name {
                    fn default() -> Self { Self::new() }
                }
            }
        });
        Ok(quote! {
            #visual_declarations

            #[allow(non_camel_case_types, dead_code)]
            #visibility struct #name {
                __state: ::std::rc::Rc<#state>,
                #global_handle
            }

            #[allow(non_camel_case_types, non_snake_case)]
            struct #state { #fields }

            #[allow(non_camel_case_types)]
            #[derive(::core::default::Default)]
            struct #inputs { #input_fields }

            #default

            // Expressions that can trap remain lazy even when a pass exposes
            // their constant operands to rustc.
            #[allow(arithmetic_overflow, unconditional_panic)]
            #[allow(dead_code, unused_mut, unused_variables, unused_parens, clippy::clone_on_copy)]
            impl #name {
                #constructor

                pub fn as_weak(&self) -> ::xrack_runtime::WeakComponent<Self> {
                    ::xrack_runtime::WeakComponent::new(
                        &self.__state, &self.__state.__binding_lifetime, |__state| Self { #weak_handle __state }
                    )
                }

                #finalize_construction

                fn #allocate(mut __inputs: #inputs) -> Self {
                    let __component = Self {
                        #init_handle
                        __state: ::std::rc::Rc::new_cyclic(
                            |__parent: &::std::rc::Weak<#state>| #state { #defaults },
                        ),
                    };
                    #viewport_initializers
                    __component
                }

                #methods

                pub fn render(&self) -> ::xrack_runtime::Node {
                    self.__render_shared().as_ref().clone()
                }

                fn __render_shared(&self) -> ::std::rc::Rc<::xrack_runtime::Node> {
                    self.__state.__scene.get(|| ::std::rc::Rc::new(self.__render_scene()))
                }

                fn __render_scene(&self) -> ::xrack_runtime::Node {
                    #render
                    #node
                }

                fn __copy_table_path(
                    &self,
                    path: &[::core::primitive::usize],
                    node: &::xrack_runtime::Node,
                    columns: &[::core::primitive::usize],
                    input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::option::Option<::std::string::String> {
                    match path { #copies _ => ::core::option::Option::None }
                }

                fn __next_table_edit_cell(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    navigation: ::xrack_runtime::TableEditNavigation<'_>, input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::option::Option<::xrack_runtime::TableEditPosition> {
                    let columns = navigation.columns;
                    match path { #edit_navigation _ => ::core::option::Option::None }
                }

                fn __table_paste_stamp(
                    &self, path: &[::core::primitive::usize],
                    node: &::xrack_runtime::Node,
                ) -> ::core::option::Option<(::core::primitive::u64, ::core::primitive::u64)> {
                    match path { #paste_stamps _ => ::core::option::Option::None }
                }

                fn __apply_table_paste(
                    &self, path: &[::core::primitive::usize], node: &::xrack_runtime::Node,
                    paste: ::xrack_runtime::TablePasteInput<'_>, route: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    match path { #pastes _ => false }
                }

                fn __replay_table_edit(
                    &self, path: &[::core::primitive::usize],
                    model: ::core::primitive::u64, redo: ::core::primitive::bool,
                    route: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    match path { #replays _ => false }
                }

                fn __with_delegate<R: ::core::default::Default>(
                    &self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    follow_row: ::core::primitive::bool,
                    input: ::core::option::Option<::xrack_runtime::InputRoute<'_>>,
                    visit: impl FnOnce(&mut dyn ::xrack_runtime::Component, &::xrack_runtime::Node, &[::core::primitive::usize], ::core::option::Option<::xrack_runtime::InputRoute<'_>>) -> R,
                ) -> ::core::option::Option<R> {
                    match path { #delegates _ => None }
                }

                fn __dispatch_delegate_event(
                    &self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    action: &::xrack_runtime::RoutedEvent<'_>,
                    input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::option::Option<::core::primitive::bool> {
                    match path {
                        #delegate_events
                        _ => None,
                    }
                }

                fn __input_path_available(
                    &self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::option::Option<::core::primitive::bool> {
                    let mut child_visibility_overridden = false;
                    if input.checks_availability() {
                        let mut node = scene;
                        for depth in 0..=path.len() {
                            let root_visibility_overridden = depth == 0 && input.root_visibility_overridden();
                            if !input.available(|| match &path[..depth] { #input_availability _ => true }) {
                                return ::core::option::Option::None;
                            }
                            if let ::core::option::Option::Some(&index) = path.get(depth) {
                                node = node.child_at(index)?;
                                if node.kind == ::xrack_runtime::ItemKind::ListRow {
                                    // The row route validates its own delegate and model.
                                    break;
                                }
                            }
                        }
                    }
                    ::core::option::Option::Some(child_visibility_overridden)
                }

                fn __route_input(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    let ::core::option::Option::Some(child_visibility_overridden) = self.__input_path_available(scene, path, input) else {
                        return false;
                    };
                    #record_editor_visibility
                    let event = input.event();
                    let follow_row = event.follows_row(scene, path);
                    let child_input = input.with_root_visibility_override(child_visibility_overridden);
                    if let ::core::option::Option::Some(result) = self.__with_delegate(scene, path, follow_row, Some(child_input), |ui, child, rest, input| {
                        input.is_some_and(|input| ui.route_input(child, rest, input))
                    }) {
                        return result;
                    }
                    if !input.is_current() { return false; }
                    use ::xrack_runtime::{EventResult, RoutedEvent};
                    match event {
                        #exclusive_button_dispatch
                        RoutedEvent::Dispatch(name) => self.__dispatch_delegate_event(scene, path, event, input)
                            .unwrap_or_else(|| self.__dispatch_path(path, name, input)),
                        RoutedEvent::Edit(text) => scene.at_path(path).is_some_and(|node| self.__edit_path(path, node, (*text).into(), input)),
                        RoutedEvent::PasteTable(paste) => scene.at_path(path).is_some_and(|node| {
                            self.__apply_table_paste(path, node, *paste, input)
                        }),
                        RoutedEvent::ReplayTable { redo } => scene.table_edit_history_model(path).is_some_and(|model| {
                            self.__replay_table_edit(path, model, *redo, input)
                        }),
                        RoutedEvent::Control(action) => self.__dispatch_delegate_event(scene, path, event, input)
                            .unwrap_or_else(|| scene.at_path(path).is_some_and(|node| self.__control_path(path, node, *action, input))),
                        RoutedEvent::Range(action) => self.__dispatch_delegate_event(scene, path, event, input)
                            .unwrap_or_else(|| scene.range_target(path).is_some_and(|node| self.__range_path(path, node, *action, input))),
                        RoutedEvent::ResizeSplit(_) | RoutedEvent::ResizeSplitSizes(_) | RoutedEvent::CommitCell { .. } => {
                            self.__dispatch_delegate_event(scene, path, event, input).unwrap_or(false)
                        }
                        RoutedEvent::Focus(event) => self.__focus_path(path, *event),
                        RoutedEvent::Key(phase, event) => self.__key_path(path, *phase, event) == EventResult::Accept,
                        RoutedEvent::Wheel(event) => self.__wheel_path(path, event) == EventResult::Accept,
                        RoutedEvent::Pointer(event) => self.__pointer_path(path, event),
                        RoutedEvent::Drag(event) => self.__drag_path(path, event),
                        RoutedEvent::QueryTable(_) => false,
                    }
                }

                pub fn dispatch(
                    &mut self,
                    element_id: &::core::primitive::str,
                    event: &::core::primitive::str,
                ) -> ::core::primitive::bool {
                    self.__dispatch(element_id, event)
                }

                fn __dispatch(
                    &self,
                    element_id: &::core::primitive::str,
                    event: &::core::primitive::str,
                ) -> ::core::primitive::bool {
                    if let ::core::option::Option::Some((key, id)) = element_id.split_once('/') {
                        match key {
                            #instance_routes
                            _ => false,
                        }
                    } else {
                        self.__dispatch_local(element_id, event)
                    }
                }

                fn __dispatch_path(
                    &self,
                    path: &[::core::primitive::usize],
                    event: &::core::primitive::str,
                    input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    match path {
                        #path_dispatch
                        _ => false,
                    }
                }

                fn __control_path(
                    &self,
                    path: &[::core::primitive::usize],
                    node: &::xrack_runtime::Node,
                    action: ::xrack_runtime::ControlAction,
                    input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::primitive::bool {
                    match path {
                        #controls
                        _ => false,
                    }
                }

                fn __focus_path(&self, path: &[::core::primitive::usize], event: ::xrack_runtime::FocusEvent) -> ::core::primitive::bool {
                    match path { #focus _ => false }
                }

                fn __key_path(&self, path: &[::core::primitive::usize], phase: ::xrack_runtime::KeyPhase, event: &::xrack_runtime::KeyEvent) -> ::xrack_runtime::EventResult {
                    match path { #keys _ => ::xrack_runtime::EventResult::Reject }
                }

                fn __wheel_path(&self, path: &[::core::primitive::usize], event: &::xrack_runtime::WheelEvent) -> ::xrack_runtime::EventResult {
                    match path { #wheels _ => ::xrack_runtime::EventResult::Reject }
                }

                fn __pointer_path(&self, path: &[::core::primitive::usize], event: &::xrack_runtime::PointerEvent) -> ::core::primitive::bool {
                    match path { #pointers _ => false }
                }

                fn __drag_path(&self, path: &[::core::primitive::usize], event: &::xrack_runtime::DragEvent) -> ::core::primitive::bool {
                    match path { #drag _ => false }
                }

                fn __range_path(&self, path: &[::core::primitive::usize], node: &::xrack_runtime::Node, action: ::xrack_runtime::RangeAction, input: ::xrack_runtime::InputRoute<'_>) -> ::core::primitive::bool {
                    match path {
                        #ranges
                        _ => false,
                    }
                }

                fn __edit_path(&self, path: &[::core::primitive::usize], node: &::xrack_runtime::Node, text: ::std::string::String, input: ::xrack_runtime::InputRoute<'_>) -> ::core::primitive::bool {
                    match path {
                        #edits
                        _ => false,
                    }
                }

                fn __dispatch_local(
                    &self,
                    element_id: &::core::primitive::str,
                    event: &::core::primitive::str,
                ) -> ::core::primitive::bool {
                    match (element_id, event) {
                        #dispatch
                        _ => false,
                    }
                }

                fn __dispatch_handler(
                    &self,
                    path: &[::core::primitive::usize],
                    event: &::core::primitive::str,
                ) -> ::core::primitive::bool {
                    match (path, event) {
                        #dispatch_handlers
                        _ => false,
                    }
                }
            }

            impl ::xrack_runtime::Component for #name {
                #exported_scene
                #set_locale_context
                #set_appearance_context
                #window_lifecycle
                #secondary_windows

                fn render(&self) -> ::xrack_runtime::Node {
                    #name::render(self)
                }

                fn render_shared(&self) -> ::std::rc::Rc<::xrack_runtime::Node> {
                    self.__render_shared()
                }

                fn scene_dirty(&self) -> ::core::primitive::bool {
                    self.__state.__scene.is_dirty()
                }

                fn list_rows(
                    &self,
                    path: &[::core::primitive::usize],
                    rows: ::core::ops::Range<::core::primitive::usize>,
                ) -> ::std::vec::Vec<::xrack_runtime::Node> {
                    self.__render_shared().list_rows_at(path, rows)
                }

                fn copy_table_at(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    columns: &[::core::primitive::usize],
                ) -> ::core::option::Option<::std::string::String> {
                    ::xrack_runtime::TableQuery::Copy(columns).run(self, scene, path)?.text()
                }

                fn route_table_query(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    input: ::xrack_runtime::InputRoute<'_>,
                ) -> ::core::option::Option<::xrack_runtime::TableQueryResult> {
                    use ::xrack_runtime::{RoutedEvent, TableQuery, TableQueryResult};
                    let RoutedEvent::QueryTable(query) = *input.event() else { return ::core::option::Option::None; };
                    let overridden = self.__input_path_available(scene, path, input)?;
                    let child_input = input.with_root_visibility_override(overridden);
                    if let ::core::option::Option::Some(result) = self.__with_delegate(scene, path, false, Some(child_input), |ui, child, rest, input| {
                        input.and_then(|input| ui.route_table_query(child, rest, input))
                    }) {
                        return result;
                    }
                    match query {
                        TableQuery::Copy(columns) => self.__copy_table_path(path, scene.at_path(path)?, columns, input)
                            .map(TableQueryResult::Text),
                        TableQuery::NextEdit(navigation) => self.__next_table_edit_cell(scene, path, navigation, input)
                            .map(TableQueryResult::Position),
                    }
                }

                fn next_table_edit_cell(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    origin: ::xrack_runtime::TableEditPosition, columns: &[::core::primitive::usize],
                    backward: ::core::primitive::bool,
                ) -> ::core::option::Option<::xrack_runtime::TableEditPosition> {
                    ::xrack_runtime::TableQuery::NextEdit(::xrack_runtime::TableEditNavigation { origin, columns, backward })
                        .run(self, scene, path)?.position()
                }

                fn prepare_table_paste(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    row: ::core::primitive::usize, columns: ::std::vec::Vec<::core::primitive::usize>,
                ) -> ::core::option::Option<::xrack_runtime::TablePaste> {
                    ::xrack_runtime::prepare_table_paste(self, || self.as_weak(), scene, path, row, columns)
                }

                fn table_paste_stamp(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                ) -> ::core::option::Option<(::core::primitive::u64, ::core::primitive::u64)> {
                    let node = scene.interactive_at_path(path)?;
                    if !node.boolean("pasteable", false) {
                        return ::core::option::Option::None;
                    }
                    self.__with_delegate(scene, path, false, None, |ui, child, rest, _| ui.table_paste_stamp(child, rest))
                        .unwrap_or_else(|| self.__table_paste_stamp(path, node))
                }

                fn replay_table_paste_at(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize], redo: ::core::primitive::bool,
                ) -> ::core::primitive::bool {
                    self.replay_table_edit_at(scene, path, redo)
                }

                fn replay_table_edit_at(
                    &self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize], redo: ::core::primitive::bool,
                ) -> ::core::primitive::bool {
                    let mut ui = Self { __state: self.__state.clone(), #init_handle };
                    ::xrack_runtime::RoutedEvent::ReplayTable { redo }.deliver_input(&mut ui, scene, path)
                }

                fn dispatch(
                    &mut self,
                    id: &::core::primitive::str,
                    event: &::core::primitive::str,
                ) -> ::core::primitive::bool {
                    #name::dispatch(self, id, event)
                }

                fn adjust_range_at(
                    &mut self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    action: ::xrack_runtime::RangeAction,
                ) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::Range(action).deliver_input(self, scene, path)
                }

                fn control_at(
                    &mut self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    action: ::xrack_runtime::ControlAction,
                ) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::Control(action).deliver_input(self, scene, path)
                }

                fn route_input(&mut self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize], input: ::xrack_runtime::InputRoute<'_>) -> ::core::primitive::bool {
                    self.__route_input(scene, path, input)
                }

                fn focus_event_at(&mut self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize], event: ::xrack_runtime::FocusEvent) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::Focus(event).deliver_input(self, scene, path)
                }

                fn key_event_at(
                    &mut self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    phase: ::xrack_runtime::KeyPhase,
                    event: &::xrack_runtime::KeyEvent,
                ) -> ::xrack_runtime::EventResult {
                    ::xrack_runtime::RoutedEvent::Key(phase, event).deliver_input(self, scene, path).into()
                }

                fn wheel_event_at(
                    &mut self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    event: &::xrack_runtime::WheelEvent,
                ) -> ::xrack_runtime::EventResult {
                    ::xrack_runtime::RoutedEvent::Wheel(event).deliver_input(self, scene, path).into()
                }

                fn pointer_event_at(
                    &mut self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize],
                    event: &::xrack_runtime::PointerEvent,
                ) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::Pointer(event).deliver_input(self, scene, path)
                }

                fn drag_event_at(&mut self, scene: &::xrack_runtime::Node, path: &[::core::primitive::usize], event: &::xrack_runtime::DragEvent) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::Drag(event).deliver_input(self, scene, path)
                }

                fn resize_split_at(
                    &mut self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    weights: &[(::core::primitive::usize, ::core::primitive::f32)],
                ) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::ResizeSplit(weights).deliver_input(self, scene, path)
                }

                fn resize_split_sizes_at(
                    &mut self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    sizes: &[(::core::primitive::usize, ::core::primitive::f32)],
                ) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::ResizeSplitSizes(sizes).deliver_input(self, scene, path)
                }

                fn edit_at(
                    &mut self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    text: ::std::string::String,
                ) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::Edit(&text).deliver_input(self, scene, path)
                }

                fn commit_table_cell(
                    &mut self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    original: &::core::primitive::str,
                    text: ::std::string::String,
                ) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::CommitCell { original, text: &text }.deliver_input(self, scene, path)
                }

                fn dispatch_at(
                    &mut self,
                    scene: &::xrack_runtime::Node,
                    path: &[::core::primitive::usize],
                    event: &::core::primitive::str,
                ) -> ::core::primitive::bool {
                    ::xrack_runtime::RoutedEvent::Dispatch(event).deliver_input(self, scene, path)
                }
            }
        })
    }
}
