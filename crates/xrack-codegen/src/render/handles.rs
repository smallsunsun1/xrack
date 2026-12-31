use super::*;

impl<'a> Generator<'a> {
    pub(super) fn emit_node_handles(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let ElementSite {
            name,
            element,
            scope,
            key,
            ..
        } = site;
        if matches!(
            element.item_kind(),
            Some(ItemKind::FocusScope | ItemKind::CustomItem)
        ) {
            for handler in element.children_of(OperationKind::Handler) {
                if let Some(phase) = key_phase(handler.attr("name")?) {
                    out.extend(
                        quote!(#name.add_key_handlers(::xrack_runtime::KeyPhase::#phase.mask());),
                    );
                }
            }
        }
        if !scope.static_scene && (scope.row_index.is_none() || scope.mounted_row) {
            let mounts = if scope.mounted_row {
                let receiver = scope.receiver();
                quote!(&#receiver.__item_mounts)
            } else {
                quote!(self.__state.__binding_lifetime.item_mounts())
            };
            out.extend(quote!(#name.set_item_mount(#mounts, #key);));
        }
        if has_virtual_rows(element) {
            let field = list_renderer_field(key);
            let method = list_rows_method(key);
            out.extend(quote! {
                #name.set_list_row_renderer(self.__state.#field.get_or_init(|| {
                    let __xr_weak = ::std::rc::Rc::downgrade(&self.__state);
                    ::xrack_runtime::ListRowRenderer::with_window_in_scene(move |__range, __xr_columns, __xr_scene| {
                        __xr_weak.upgrade().map_or_else(::std::vec::Vec::new, |__state| {
                            Self { __state }.#method(__range, __xr_columns, __xr_scene)
                        })
                    })
                }).clone());
            });
        }
        if self.section_headers.contains_key(key) {
            let field = section_renderer_field(key);
            let method = section_header_method(key);
            out.extend(quote! {
                #name.set_list_section_renderer(self.__state.#field.get_or_init(|| {
                    let __xr_weak = ::std::rc::Rc::downgrade(&self.__state);
                    ::xrack_runtime::ListSectionRenderer::new(move |__xr_section| {
                        let __state = __xr_weak.upgrade()?;
                        Some(Self { __state }.#method(__xr_section))
                    })
                }).clone());
            });
        }
        if self.combo_options.contains_key(key) {
            let method = combo_option_method(key);
            out.extend(quote! {
                #name.set_combo_option_renderer(self.__state.#method.get_or_init(|| {
                    let __xr_weak = ::std::rc::Rc::downgrade(&self.__state);
                    ::xrack_runtime::ComboOptionRenderer::new(move |__xr_option| {
                        let __state = __xr_weak.upgrade()?;
                        ::core::option::Option::Some(Self { __state }.#method(__xr_option))
                    })
                }).clone());
            });
        }
        self.emit_interaction_handles(site, out)?;
        Ok(())
    }

    fn emit_interaction_handles(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let ElementSite {
            name,
            element,
            scope,
            key,
            ..
        } = site;
        if self.focus_targets.contains(key) {
            let handle = focus_handle(key);
            out.extend(quote!(#name.set_focus_handle(&self.__state.#handle);));
        }
        if self.combo_popup_targets.contains(key) {
            let handle = combo_popup_handle(key);
            out.extend(quote!(#name.set_combo_popup_handle(Some(self.__state.#handle.clone()));));
        }
        if self.range_position_targets.contains_key(key) {
            let handle = range_position_handle(key);
            out.extend(
                quote!(#name.set_range_position_handle(Some(self.__state.#handle.clone()));),
            );
        }
        if self.button_press_targets.contains(key) {
            let handle = button_press_handle(key);
            out.extend(quote!(#name.set_button_press_handle(Some(self.__state.#handle.clone()));));
        }
        if element.require_item_kind() == Ok(ItemKind::ScaleRotateGestureHandler) {
            let handle = scale_rotate_handle(key);
            out.extend(quote!(#name.set_scale_rotate_handle(Some(self.__state.#handle.clone()));));
        }
        if element.require_item_kind() == Ok(ItemKind::SwipeGestureHandler) {
            let handle = swipe_handle(key);
            out.extend(quote!(#name.set_swipe_handle(Some(self.__state.#handle.clone()));));
        }
        if element.require_item_kind() == Ok(ItemKind::HoverHandler) {
            let handle = hover_handle(key);
            out.extend(quote!(#name.set_hover_handle(Some(self.__state.#handle.clone()));));
        }
        if element.require_item_kind() == Ok(ItemKind::CustomItem) {
            out.extend(
                quote!(#name.add_key_handlers(::xrack_runtime::KeyPhase::Pressed.mask()
        | ::xrack_runtime::KeyPhase::Released.mask());),
            );
            out.extend(quote!(#name.set_scroll_event_handler(true);));
        }
        if self.pointer_targets.contains(key) {
            let handle = pointer_handle(key);
            out.extend(quote!(#name.set_pointer_handle(Some(self.__state.#handle.clone()));));
            if let Some(handler) = element
                .children_of(OperationKind::Handler)
                .find(|handler| handler.attribute("name") == Some("hit-test"))
            {
                let hit_test = self.render_pointer_hit_test(handler, scope)?;
                out.extend(quote!(#name.set_pointer_hit_test(#hit_test);));
            }
            if element
                .children_of(OperationKind::Handler)
                .any(|handler| handler.attr("name") == Ok("scroll-event"))
            {
                out.extend(quote!(#name.set_scroll_event_handler(true);));
            }
        }
        if element
            .children_of(OperationKind::Handler)
            .any(|handler| handler.attr("name") == Ok("press-and-hold"))
        {
            out.extend(quote!(#name.set_press_and_hold_handler(true);));
        }
        if self.viewport_targets.contains(key) {
            let handle = viewport_handle(key);
            out.extend(quote!(#name.set_viewport_handle(&self.__state.#handle);));
        }
        if let Some(target) = element.children_of(OperationKind::ScrollTarget).next() {
            let handle = viewport_handle(target.attr("target")?);
            out.extend(quote!(#name.set_scroll_target(&self.__state.#handle);));
        }
        if self.geometry_targets.contains(key) {
            let handle = geometry_handle(key);
            if element.kind() == OperationKind::Instance {
                out.extend(quote!(#name.set_instance_geometry_handle(&self.__state.#handle);));
            } else {
                out.extend(quote!(#name.set_geometry_handle(&self.__state.#handle);));
            }
        }
        if element.require_item_kind() == Ok(ItemKind::CustomItem) {
            out.extend(quote!(#name.observe_custom_item_updates();));
        }
        if let Some(target) = element.children_of(OperationKind::AccessibleLabel).next() {
            let handle = geometry_handle(target.attr("target")?);
            out.extend(quote!(#name.set_accessible_label(&self.__state.#handle);));
        }
        if let Some(target) = element.children_of(OperationKind::FocusTarget).next() {
            let handle = focus_handle(target.attr("target")?);
            out.extend(quote!(#name.set_initial_focus(&self.__state.#handle);));
        }
        Ok(())
    }
}
