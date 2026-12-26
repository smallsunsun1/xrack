use super::*;

impl<'a> Generator<'a> {
    pub(super) fn emit_child_content(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
        next: &mut usize,
        render_content: RenderContent,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            kind,
            name,
            scope,
            ..
        } = site;
        let mut content = TokenStream::new();
        self.emit_static_children(site, &mut content, next)?;
        if let Some(template) = day_cell_template(element) {
            let field = calendar_cells_field(element_key(element)?);
            let mut cell = TokenStream::new();
            let template = self.render(template, &VisualScope::default(), &mut cell, next)?;
            let inputs = day_cell_inputs().map(|(name, _)| {
                let binding = parameter_ident(name);
                let field = ident(name.trim_start_matches("cell-"));
                quote!(let #binding = __xr_cell.#field;)
            });
            content.extend(quote! {
                if #name.is_visible() {
                    let __xr_cells = self.__state.#field.render(&#name, |__xr_cell| {
                        #(#inputs)*
                        #cell
                        #template
                    });
                    #name.children.push(__xr_cells);
                }
            });
        }
        if kind == Some(ItemKind::Loader)
            && let Some(source) = element
                .children_of(OperationKind::Bind)
                .find(|bind| bind.property_id() == Some(Prop::SOURCE_URL))
        {
            let source = self.visual_value(source, scope)?;
            let slot = external_loader_slot(element_key(element)?);
            let receiver = scope.receiver();
            content.extend(quote! {
                #receiver.#slot.inherit_system_appearance(&self.__state.__appearance);
                #name.children.push(#receiver.#slot.render(&#source));
            });
        }
        if kind == Some(ItemKind::Loader)
            && element
                .children_of(OperationKind::Handler)
                .any(|handler| handler.attribute("name") == Some("unloaded"))
        {
            let slot = loader_slot(element_key(element)?);
            let receiver = scope.receiver();
            content.extend(quote! {
                #receiver.#slot.lifecycle.watch_loader(&mut #name);
            });
        }
        if kind == Some(ItemKind::DynamicContainer) {
            let slot = dynamic_children(element_key(element)?);
            content.extend(quote!(#name.children.extend(self.__state.#slot.render());));
        }
        match render_content {
            RenderContent::Inline if kind.is_some_and(xrack_runtime::is_window_overlay) => {
                out.extend(quote! { if #name.is_visible() { #content } });
            }
            RenderContent::Inline if kind == Some(ItemKind::Expander) => out.extend(quote! {
                if !#name.expander_collapsed() { #content }
            }),
            RenderContent::Inline => out.extend(content),
            RenderContent::Active(active) => out.extend(quote! {
                if #active && #name.boolean("visible", true) && #name.boolean("enabled", true) {
                    #content
                }
            }),
            RenderContent::Deferred(mount) => out.extend(quote! {
                let mut #mount = |#name: &mut ::xrack_runtime::Node| { #content };
            }),
        }
        Ok(())
    }

    fn emit_static_children(
        &self,
        site: ElementSite<'a, '_>,
        content: &mut TokenStream,
        next: &mut usize,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            kind,
            name,
            key,
            scope,
            ..
        } = site;
        if kind == Some(ItemKind::SwipeView) {
            let handle = swipe_preview_handle(key);
            content.extend(quote! { #name.enable_swipe_preview(self.__state.#handle.clone()); });
        }
        if kind == Some(ItemKind::StackView) {
            let snapshot = stack_snapshot_method(element_key(element)?);
            let state = stack_field(element_key(element)?);
            content.extend(quote! {
                self.__state.#state.attach(&mut #name, self.#snapshot());
            });
        }
        let radio_blocks = kind == Some(ItemKind::RadioGroup)
            && scene_children(element)
                .any(|child| child.children_of(OperationKind::Repeat).next().is_some());
        let mut swipe_mounts = TokenStream::new();
        let mut table_cells = TokenStream::new();
        let mut table_columns = 0usize;
        for (index, child) in scene_children(element).enumerate() {
            if matches!(
                kind,
                Some(ItemKind::SwipeView | ItemKind::TabWidget | ItemKind::StackLayout)
            ) && let Some(repeat) = child.children_of(OperationKind::Repeat).next()
            {
                if !self.empty_repeat(child) {
                    self.append_repeated_navigation_pages(
                        child, repeat, scope, name, content, next,
                    )?;
                }
                continue;
            }
            if kind == Some(ItemKind::TableRow) {
                let mut cell = TokenStream::new();
                let child = self.render(child, scope, &mut cell, next)?;
                table_cells.extend(quote! {
                    #index => {
                        #cell
                        #name.children.push(#child);
                    },
                });
                table_columns = index + 1;
                continue;
            }
            let repeat_op = child
                .children_of(OperationKind::Repeat)
                .next()
                .filter(|_| matches!(kind, Some(ItemKind::RadioGroup | ItemKind::TabBar)));
            if let Some(repeat_op) = repeat_op
                && let Some(model) = self.group_template_model(child, scope)?
            {
                let repeat = &scope.repeats[element_key(child)?];
                let field = repeat_field(repeat.index());
                let receiver = scope.receiver();
                let row = self.repeat_row(child, repeat, repeat_op, next)?;
                let rows = if repeat.uses_row_identity() {
                    let factory = self.repeat_delegate_factory(repeat, repeat_op, None)?;
                    quote!(#receiver.#field.render_resolved_indices(&**__xr_group_model, 0..4096, None, #factory, #row))
                } else if repeat.projects_fields() {
                    quote!(#receiver.#field.render_context_indices(__xr_group_model,0..4096,#row))
                } else {
                    quote!(#receiver.#field.render_resolved_indices(__xr_group_model, 0..4096, #row))
                };
                content.extend(quote! {
                    #name.append_group_options(|| #model, |__xr_group_model| #rows);
                });
                continue;
            }
            let child = if kind == Some(ItemKind::TabWidget) {
                let index = index as i64;
                let active = if navigation_selects_by_value(element) {
                    let method = navigation_choice_method(element_key(element)?);
                    let index = index as usize;
                    quote!(self.#method() == ::core::option::Option::Some(#index))
                } else {
                    quote!(#name.int("current-index").unwrap_or(0) == #index)
                };
                self.render_element(child, scope, content, next, RenderContent::Active(active))?
            } else if matches!(kind, Some(ItemKind::SwipeView | ItemKind::StackView)) {
                let mount = format_ident!("{name}_mount_{index}");
                swipe_mounts.extend(quote!(#index => #mount(page),));
                self.render_element(child, scope, content, next, RenderContent::Deferred(mount))?
            } else if child.item_kind() == Some(ItemKind::ComboPopup)
                && scene_children(child).next().is_some()
            {
                let handle = combo_popup_handle(element_key(element)?);
                let mut display = TokenStream::new();
                let child = self.render(child, scope, &mut display, next)?;
                content.extend(quote! {
                    let #child = self.__state.#handle.surface(if self.__state.#handle.popup_open() {
                        #display
                        ::core::option::Option::Some(#child)
                    } else {
                        ::core::option::Option::None
                    });
                });
                child
            } else if child.item_kind() == Some(ItemKind::ComboContent) {
                let mut display = TokenStream::new();
                let child = self.render(child, scope, &mut display, next)?;
                content.extend(quote! {
                    let #child = if ::xrack_runtime::combo_editable(&#name) {
                        ::xrack_runtime::Node::hidden()
                    } else {
                        #display
                        #child
                    };
                });
                child
            } else {
                self.render(child, scope, content, next)?
            };
            if repeat_op.is_some() {
                content.extend(quote!(#name.children.extend(#child.children.iter().cloned());));
            } else {
                content.extend(quote!(#name.children.push(#child);));
            }
            if radio_blocks {
                content.extend(quote!(#name.record_radio_option_block();));
            }
        }
        if !swipe_mounts.is_empty() {
            content.extend(quote! {
                #name.mount_swipe_pages(|index, page| match index {
                    #swipe_mounts
                    _ => ::core::unreachable!(),
                });
            });
        }
        if kind == Some(ItemKind::TableRow) {
            content.extend(quote! {
                #name.table_column_window = __xr_columns.clone();
                for __xr_column in __xr_columns.columns(#table_columns) {
                    match __xr_column {
                        #table_cells
                        _ => ::core::unreachable!(),
                    }
                }
            });
        }
        Ok(())
    }

    pub(super) fn emit_scene_events(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            kind,
            name,
            scope,
            ..
        } = site;
        if kind == Some(ItemKind::Rectangle)
            && let Some(binding) = element
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::CANVAS_COMMANDS))
        {
            let source = self.visual_value(binding, scope)?;
            let read = self.canvas_command_reader(binding)?;
            out.extend(quote! {
                ::xrack_runtime::append_canvas_commands(&mut #name, &(#source), #read);
            });
        }
        let mut physics_handlers = TokenStream::new();
        let mut physics_events = Vec::new();
        let physics_receiver = quote!(__xr_listener);
        for handler in element.children_of(OperationKind::Handler) {
            let event = handler.attr("name")?;
            if !kind.is_some_and(|kind| xrack_syntax::builtins::spatial_physics_event(kind, event))
            {
                continue;
            }
            let parameters = handler.parameters()?;
            let arguments = match parameters.as_slice() {
                [body, contacts] if event == "body-contact" => {
                    let body = parameter_ident(&body.name);
                    let contacts = parameter_ident(&contacts.name);
                    quote!(
                        let ::xrack_runtime::scene3d::PhysicsEventData::BodyContacts(__xr_contacts) = __xr_data else { return; };
                        let #body = __xr_other;
                        let #contacts = ::xrack_runtime::VecModel::from(__xr_contacts);
                    )
                }
                [body, position, impulse, normal] if event == "shape-hit" => {
                    let body = parameter_ident(&body.name);
                    let position = parameter_ident(&position.name);
                    let impulse = parameter_ident(&impulse.name);
                    let normal = parameter_ident(&normal.name);
                    quote!(
                        let ::xrack_runtime::scene3d::PhysicsEventData::ShapeHit(__xr_hit) = __xr_data else { return; };
                        let #body = __xr_other;
                        let #position = __xr_hit.position;
                        let #impulse = __xr_hit.impulse;
                        let #normal = __xr_hit.normal;
                    )
                }
                [body] if !matches!(event, "body-contact" | "shape-hit") => {
                    let body = parameter_ident(&body.name);
                    quote!(let #body = __xr_other;)
                }
                _ => return Err("invalid physics report handler parameters".into()),
            };
            let statements =
                self.statements_in(handler, ExpressionContext::new(&physics_receiver))?;
            physics_events.push(event);
            physics_handlers.extend(quote!(#event => { #arguments #statements },));
        }
        if !physics_events.is_empty() {
            out.extend(quote! {
                let __xr_physics_owner = self.as_weak();
                #name.listen_for_physics_reports(&[#(#physics_events),*], move |__xr_signal, __xr_other, __xr_data| {
                    if let Some(__xr_listener) = __xr_physics_owner.upgrade() {
                        match __xr_signal { #physics_handlers _ => {} }
                    }
                });
            });
        }
        Ok(())
    }

    pub(super) fn finish_element_node(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
        next: &mut usize,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            name,
            kind,
            key,
            ..
        } = site;
        let follow_authored_model = element.require_item_kind() == Ok(ItemKind::SceneView3D)
            && element.children_of(OperationKind::Bind).any(|binding| {
                matches!(
                    binding.property_id(),
                    Some(
                        Prop::PHYSICS_WORLD
                            | Prop::PARTICLE_EMITTERS
                            | Prop::PARTICLE_INSTANCE_MODELS
                            | Prop::PARTICLE_AFFECTORS
                    )
                )
            })
            && element
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::MODEL))
                .and_then(operand_type)
                .is_some_and(|ty| matches!(ty, Type::RecordList(_)));
        if kind == Some(ItemKind::Area2D) {
            if self.area_2d_targets.contains(element_key(element)?) {
                out.extend(quote!(#name.observe_area_2d_occupancy();));
            }
            let events: Vec<_> = element
                .children_of(OperationKind::Handler)
                .filter_map(|handler| handler.attribute("name"))
                .filter(|event| xrack_syntax::builtins::area_2d_event(ItemKind::Area2D, event))
                .collect();
            if !events.is_empty() {
                let method = area_2d_method(element_key(element)?);
                out.extend(quote! {
                    let __xr_area_owner = self.as_weak();
                    #name.listen_for_area_2d_events(&[#(#events),*], move |signal, tag, handle, fraction| {
                        if let Some(owner) = __xr_area_owner.upgrade() {
                            owner.#method(signal, tag, handle, fraction);
                        }
                    });
                });
            }
        }
        if kind.is_some_and(ItemKind::is_particle_system_member) {
            out.extend(quote! {
                __XR_SCENE_PROJECTIONS.with(|cache| {
                    #name.prepare_particle_item(cache, __xr_scene_mesh, __xr_particle_points);
                });
            });
        }
        if kind == Some(ItemKind::SceneView3D) {
            out.extend(quote! {
                #name.apply_scene_environment_settings(__xr_environment, __xr_texture);
                #name.prepare_spatial_view(#follow_authored_model, __xr_scene_mesh, (__xr_environment, __xr_texture));
            });
        }
        if kind == Some(ItemKind::RadioGroup) {
            out.extend(quote! {
                let __xr_selected = ::xrack_runtime::group_index(&#name);
                for (__xr_index, __xr_child) in #name.children.iter_mut().enumerate() {
                    __xr_child.set_property("checked", ::xrack_runtime::Value::Bool(__xr_selected == Some(__xr_index)));
                }
            });
        }
        if kind == Some(ItemKind::SplitView) {
            let field = split_state_field(key);
            let fill = xrack_mlir::split_fill_slot(element)?
                .map_or_else(|| quote!(None), |slot| quote!(Some(#slot)));
            out.extend(quote!(self.__state.#field.populate(&mut #name, #fill);));
            if let Some(template) = element
                .children_of(OperationKind::Element)
                .find(|child| child.require_item_kind() == Ok(ItemKind::SplitHandle))
            {
                let mut decoration = TokenStream::new();
                let template =
                    self.render(template, &VisualScope::default(), &mut decoration, next)?;
                let inputs = split_handle_inputs().map(|(name, _)| {
                    let binding = parameter_ident(name);
                    let field = ident(name.trim_start_matches("handle-"));
                    quote!(let #binding = __xr_handle.#field;)
                });
                out.extend(quote! {
                    self.__state.#field.handle().decorate(&mut #name, |__xr_handle| {
                        #(#inputs)*
                        #decoration
                        #template
                    });
                });
            }
        }
        if self.use_visual_plan {
            let plan = xrack_resources::ScenePlan::from_operation(element)?;
            if let Some(grid) = plan.grid {
                out.extend(scene_plan::grid_declaration(name, grid));
            }
            if let Some(order) = plan.paint_order {
                if order.is_empty() {
                    out.extend(quote!(#name.set_natural_paint_order();));
                } else {
                    out.extend(quote!(#name.set_static_paint_order(&[#(#order),*]);));
                }
            }
            if let Some(deps) = plan.dependencies {
                let local = deps.local();
                let subtree = deps.subtree();
                out.extend(quote!(#name.set_layout_dependencies(::xrack_runtime::LayoutDependencies::new(#local,#subtree));));
            }
        }
        Ok(())
    }
}
