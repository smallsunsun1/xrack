use super::*;

impl<'a> Generator<'a> {
    pub(super) fn emit_special_content(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
        next: &mut usize,
    ) -> Result<bool, String> {
        let ElementSite {
            element,
            name,
            kind,
            key,
            scope,
            ..
        } = site;
        if kind == Some(ItemKind::StandardButton) {
            out.extend(quote! {
                #name.properties.entry("kind").or_insert(::xrack_runtime::StandardButtonKind::Ok.into());
            });
        }
        let popup_value = kind.and_then(picker_value);
        if let Some((property, ty)) = popup_value {
            let popup = picker_field(element_key(element)?);
            let value = self.control_value(element, property, ty)?;
            let populate = if element.require_item_kind() == Ok(ItemKind::ColorPickerPopup) {
                format_ident!("populate_editor")
            } else {
                format_ident!("populate")
            };
            out.extend(quote! { self.__state.#popup.#populate(&mut #name, || #value); });
            return Ok(true);
        }
        if kind == Some(ItemKind::TimePicker) {
            out.extend(quote! {
                let time = #name.time("time").unwrap_or_default();
                ::xrack_runtime::TimePickerOptions::from_node(&#name).populate(&mut #name, time);
            });
            return Ok(true);
        }
        if kind == Some(ItemKind::RangeSlider) {
            out.extend(quote! {
                #name.add_range_thumbs();
            });
        }
        if matches!(
            kind,
            Some(ItemKind::TableView | ItemKind::StandardTableView)
        ) {
            let mut parts = TokenStream::new();
            for (index, kind) in xrack_syntax::builtins::TABLE_SELECTION_PARTS
                .iter()
                .enumerate()
            {
                if let Some(part) =
                    element_children(element).find(|child| child.require_item_kind() == Ok(*kind))
                {
                    let child = self.render(part, scope, &mut parts, next)?;
                    parts.extend(quote!(#name.set_table_selection_part(#index, #child);));
                }
            }
            if !parts.is_empty() {
                out.extend(quote! {
                    if #name.boolean("drag-select", false) && #name.boolean("multi-select", false) {
                        #parts
                    }
                });
            }
        }
        let source_scroll = self.source_scroll_targets.contains(key);
        if self.emit_standard_views(site, out, next, source_scroll)? {
            return Ok(true);
        }
        self.emit_repeated_view(site, out, next, source_scroll)
    }

    fn emit_standard_views(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
        next: &mut usize,
        source_scroll: bool,
    ) -> Result<bool, String> {
        let ElementSite {
            element,
            scope,
            name,
            kind,
            ..
        } = site;
        if has_list_visibility(element) {
            let model = visible_list_model(element_key(element)?);
            let projected = self
                .project_row_heights(element, name, &quote!(&*__xr_view_model), None)?
                .map(|value| quote!(#name.list_view_mut().row_heights = #value;));
            let sections = self.project_list_sections(element, name, &quote!(&*__xr_view_model))?;
            let search = self.list_text_search(element, name, &quote!(&*__xr_view_model))?;
            out.extend(quote! {
                let __xr_view_model = ::std::rc::Rc::new(self.#model());
                #name.list_view_mut().metrics = Some(::xrack_runtime::ListMetrics {
                    row_count: ::xrack_runtime::ListModel::row_count(&*__xr_view_model), first_row: 0,
                });
                #name.set_model_stamp(Some(__xr_view_model.positions().stamp()));
                if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("drag-auto-scroll", false) {
                    #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(__xr_view_model.clone())));
                }
                #projected
                #sections
                #search
            });
            self.render_view_empty_state(
                element,
                scope,
                out,
                next,
                name,
                Some(&quote!(&*__xr_view_model)),
            )?;
            return Ok(true);
        }
        if kind == Some(ItemKind::StandardListView) {
            let model = if let Some(binding) = model_binding(element) {
                let model = self.visual_value(binding, scope)?;
                let projected = self
                    .project_row_heights(element, name, &quote!(&__xr_model), None)?
                    .map(|value| quote!(#name.list_view_mut().row_heights = #value;));
                let sections = self.project_list_sections(element, name, &quote!(&__xr_model))?;
                let search = self.list_text_search(element, name, &quote!(&__xr_model))?;
                out.extend(quote! {
                    let __xr_model = #model;
                    #name.list_view_mut().metrics = Some(::xrack_runtime::ListMetrics {
                        row_count: ::xrack_runtime::ListModel::row_count(&__xr_model), first_row: 0,
                    });
                    #name.set_model_stamp(Some(::xrack_runtime::ListModel::structure_stamp(&__xr_model)));
                    #projected
                    #sections
                    #search
                    if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("drag-auto-scroll", false) {
                        #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(::std::rc::Rc::new(__xr_model.clone()))));
                    }
                });
                Some(quote!(&__xr_model))
            } else {
                out.extend(quote! { #name.list_view_mut().metrics = Some(::xrack_runtime::ListMetrics::default()); });
                None
            };
            self.render_view_empty_state(element, scope, out, next, name, model.as_ref())?;
            return Ok(true);
        }
        if kind == Some(ItemKind::StandardTableView) {
            let key = element_key(element)?;
            let rows = table_rows_model_method(key);
            out.extend(quote! {
                let __xr_table_model = ::std::rc::Rc::new(self.#rows());
                if __xr_table_model.positions().projected() {
                    #name.set_property("movable-rows", ::xrack_runtime::Value::Bool(false));
                }
                #name.list_view_mut().metrics = Some(::xrack_runtime::ListMetrics {
                    row_count: ::xrack_runtime::ListModel::row_count(&*__xr_table_model), first_row: 0,
                });
                #name.set_model_stamp(Some(__xr_table_model.positions().stamp()));
                if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("movable-rows", false) || #name.boolean("pasteable", false) {
                    #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(__xr_table_model.clone())));
                }
                #name.set_property("__standard-table", ::xrack_runtime::Value::Bool(true));
                #name.properties.entry("follow-current").or_insert(::xrack_runtime::Value::Bool(true));
            });
            self.render_table_header(element, scope, out, next, name, &quote!(&*__xr_table_model))?;
            self.render_view_empty_state(element, scope, out, next, name, None)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn emit_repeated_view(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
        next: &mut usize,
        source_scroll: bool,
    ) -> Result<bool, String> {
        let ElementSite {
            element,
            scope,
            name,
            kind,
            ..
        } = site;
        if matches!(
            kind,
            Some(
                ItemKind::ListView | ItemKind::GridView | ItemKind::TableView | ItemKind::TreeView
            )
        ) {
            let (row, model) = self.list_template(element)?;
            let repeat = &scope.repeats[element_key(row)?];
            let receiver = scope.receiver();
            let field = repeat_field(repeat.index());
            let model = self.visual_expr(self.operand(model, 0)?, scope)?;
            if kind == Some(ItemKind::TreeView) {
                let tree = self
                    .tree_projection(element, &quote!(#receiver.#field.resolve_model(|| #model)))?;
                let state = tree_state_field(element_key(element)?);
                let tree_model = quote!(&*__xr_tree_model);
                let projected = self
                    .project_row_heights(element, name, &tree_model, Some(&quote!(&tree)))?
                    .map(|value| quote!(#name.list_view_mut().row_heights = #value;));
                out.extend(quote! {
                    let (tree, __xr_tree_model) = #tree;
                    #projected
                    self.__state.#state.populate_scene(&mut #name, tree);
                });
                self.render_view_empty_state(element, scope, out, next, name, None)?;
                return Ok(true);
            }
            if kind == Some(ItemKind::TableView) {
                let rows = self.table_rows_model(element)?;
                out.extend(quote! {
                    let __xr_view_model = ::std::rc::Rc::new(#rows);
                    if __xr_view_model.positions().projected() {
                        #name.set_property("movable-rows", ::xrack_runtime::Value::Bool(false));
                    }
                    #name.list_view_mut().metrics = Some(::xrack_runtime::ListMetrics {
                        row_count: ::xrack_runtime::ListModel::row_count(&*__xr_view_model), first_row: 0,
                    });
                    #name.set_model_stamp(Some(__xr_view_model.positions().stamp()));
                    if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("movable-rows", false) || #name.boolean("pasteable", false) {
                        #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(__xr_view_model.clone())));
                    }
                });
                self.render_table_header(
                    element,
                    scope,
                    out,
                    next,
                    name,
                    &quote!(&*__xr_view_model),
                )?;
                self.render_view_empty_state(element, scope, out, next, name, None)?;
                return Ok(true);
            }
            out.extend(quote! {
                let __xr_view_model = #receiver.#field.resolve_model(|| #model);
                #name.list_view_mut().metrics = Some(::xrack_runtime::ListMetrics {
                    row_count: ::xrack_runtime::ListModel::row_count(&*__xr_view_model), first_row: 0,
                });
                #name.set_model_stamp(Some(::xrack_runtime::ListModel::structure_stamp(&*__xr_view_model)));
                if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("drag-auto-scroll", false) {
                    #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(__xr_view_model.clone())));
                }
            });
            if let Some(projected) =
                self.project_row_heights(element, name, &quote!(&*__xr_view_model), None)?
            {
                out.extend(quote!(#name.list_view_mut().row_heights = #projected;));
            }
            out.extend(self.project_list_sections(element, name, &quote!(&*__xr_view_model))?);
            out.extend(self.list_text_search(element, name, &quote!(&*__xr_view_model))?);
            self.render_view_empty_state(
                element,
                scope,
                out,
                next,
                name,
                Some(&quote!(&*__xr_view_model)),
            )?;
            return Ok(true);
        }
        Ok(false)
    }
}
