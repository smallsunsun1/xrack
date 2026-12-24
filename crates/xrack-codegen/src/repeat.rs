use super::*;

impl<'a> Generator<'a> {
    pub(super) fn static_subtree(&self, element: OperationRef<'a>) -> bool {
        self.use_visual_plan
            && element.kind() == OperationKind::Element
            && element.is_static_subtree()
    }

    pub(super) fn empty_repeat(&self, element: OperationRef<'a>) -> bool {
        self.use_visual_plan
            && element
                .children_of(OperationKind::Repeat)
                .next()
                .is_some_and(|repeat| repeat.is_empty_repeat())
    }

    pub(super) fn render(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        out: &mut TokenStream,
        next: &mut usize,
    ) -> Result<Ident, String> {
        if self.empty_repeat(element) {
            let name = format_ident!("__xr_empty_repeat_{}", *next);
            *next += 1;
            out.extend(quote!(let #name = ::xrack_runtime::Node::hidden();));
            return Ok(name);
        }
        if self.static_subtree(element) {
            let mut body = TokenStream::new();
            let name = self.render_element(
                element,
                &VisualScope {
                    static_scene: true,
                    ..VisualScope::default()
                },
                &mut body,
                next,
                RenderContent::Inline,
            )?;
            if let Some(rows) = element.static_repeat_count() {
                let positioned = repeat_is_positioned(element);
                body.extend(quote! {
                    let #name = ::xrack_runtime::static_repeat_scene(#name, #rows, #positioned);
                });
            }
            if let Some(group) = element.static_subtree_group() {
                let cache = format_ident!("__XR_STATIC_SCENE_{group}");
                out.extend(quote! {
                    let #name = #cache.with(|cache| {
                        cache.get_or_init(|| { #body #name.into_shared() }).clone()
                    });
                });
                return Ok(name);
            }
            out.extend(quote! {
                let #name = {
                    ::std::thread_local! {
                        static CACHE: ::std::cell::OnceCell<::xrack_runtime::Node> =
                            const { ::std::cell::OnceCell::new() };
                    }
                    CACHE.with(|cache| cache.get_or_init(|| { #body #name.into_shared() }).clone())
                };
            });
            return Ok(name);
        }
        // The enclosing scene observes this property. Only a cache miss
        // evaluates the branch and installs its actual read dependencies.
        if self.use_visual_plan
            && let Some(slot) = element.render_slot()
        {
            let mut body = TokenStream::new();
            let name =
                self.render_element(element, scope, &mut body, next, RenderContent::Inline)?;
            out.extend(quote! {
                let #name = self.__state.__render_slots[#slot].get(|| {
                    #body
                    #name.into_shared()
                });
            });
            return Ok(name);
        }
        if let Some(model) = element.children_of(OperationKind::Repeat).next() {
            let key = element_key(element)?;
            let repeat = &scope.repeats[key];
            let receiver = scope.receiver();
            let field = repeat_field(repeat.index());
            let expression = self.visual_expr(self.operand(model, 0)?, scope)?;
            let name = format_ident!("__xr_repeat_{}", *next);
            *next += 1;
            let row = self.repeat_row(element, repeat, model, next)?;
            let positioned = repeat_is_positioned(element);
            if repeat.uses_row_identity() {
                let factory = self.repeat_delegate_factory(repeat, model, None)?;
                let scene = if let Some((owner, candidate)) = repeat.loader {
                    let slot = loader_slot(owner);
                    let storage = repeat.storage_type(&rust_name(self.component_name));
                    quote!({
                        let __xr_slot = &#receiver.#slot;
                        let __xr_mode = #expression;
                        if __xr_mode > 0 {
                            __xr_slot.render::<#storage>(
                                #candidate,
                                __xr_mode == 2,
                                |__xr_repeater| {
                                    __xr_repeater.render_range(
                                        || 1,
                                        0..1,
                                        #factory,
                                        |_, _, _, _, _| ::xrack_runtime::Node::hidden(),
                                    );
                                },
                                |__xr_repeater| {
                                    ::xrack_runtime::loader_candidate_scene(
                                        __xr_repeater.render_range(|| 1, 0..1, #factory, #row)
                                    )
                                },
                            )
                        } else {
                            __xr_slot.clear(#candidate);
                            ::xrack_runtime::Node::hidden()
                        }
                    })
                } else {
                    let cache = self
                        .use_visual_plan
                        .then(|| xrack_mlir::RowSceneCache::from_operation(element))
                        .flatten();
                    let rows = if let Some(cache) = cache {
                        let reads_index = cache == xrack_mlir::RowSceneCache::Indexed;
                        quote!(#receiver.#field.render_cached_range(|| #expression, 0..4096, #reads_index, #factory, #row))
                    } else {
                        quote!(#receiver.#field.render_range(|| #expression, 0..4096, #factory, #row))
                    };
                    quote!(::xrack_runtime::repeat_scene(#rows, #positioned))
                };
                out.extend(quote!(let #name = #scene;));
                return Ok(name);
            }
            if repeat.projects_fields() {
                out.extend(quote! {
                    let #name = #receiver.#field.render_inline(|| #expression, #positioned, #row);
                });
                return Ok(name);
            }
            let render = if positioned {
                quote!(render_positioned)
            } else {
                quote!(render)
            };
            out.extend(quote! {
                let #name = #receiver.#field.#render(|| #expression, #row);
            });
            Ok(name)
        } else {
            self.render_element(element, scope, out, next, RenderContent::Inline)
        }
    }

    pub(super) fn repeat_delegate_factory(
        &self,
        repeat: &RepeatScope<'_>,
        model: OperationRef<'a>,
        table: Option<OperationRef<'a>>,
    ) -> Result<TokenStream, String> {
        self.repeat_delegate_factory_in(repeat, model, table, &quote!(self))
    }

    pub(super) fn repeat_delegate_factory_in(
        &self,
        repeat: &RepeatScope<'_>,
        model: OperationRef<'a>,
        table: Option<OperationRef<'a>>,
        receiver: &TokenStream,
    ) -> Result<TokenStream, String> {
        if repeat.delegates.is_empty() {
            return Ok(quote!(|_| ()));
        }
        let mut instances = TokenStream::new();
        let locale = self
            .with_locale
            .then(|| quote!(__locale: __locale.clone(),));
        let globals = (!self.globals.is_empty()).then(|| quote!(__globals: __globals.clone(),));
        let init_globals = (!self.globals.is_empty())
            .then(|| quote!(let __globals = #receiver.__state.__globals.clone();));
        let capture_globals =
            (!self.globals.is_empty()).then(|| quote!(let __globals = __globals.clone();));
        let init_locale = self
            .with_locale
            .then(|| quote!(let __locale = #receiver.__state.__locale.clone();));
        let capture_locale = self
            .with_locale
            .then(|| quote!(let __locale = __locale.clone();));
        let appearance = self
            .with_appearance
            .then(|| quote!(__appearance: __appearance.clone(),));
        let init_appearance = self
            .with_appearance
            .then(|| quote!(let __appearance = #receiver.__state.__appearance.clone();));
        let capture_appearance = self
            .with_appearance
            .then(|| quote!(let __appearance = __appearance.clone();));
        for (_, delegate) in &repeat.delegates {
            let component = delegate.attr("component")?;
            let name = ident(component);
            let inputs = format_ident!("__Inputs_{}", rust_name(component));
            let bindings = self.instance_inputs(*delegate, Some(model), table)?;
            let instance = quote!(#name::__new(#inputs { #bindings #locale #appearance #globals ..::core::default::Default::default() }));
            if repeat.table {
                instances.extend(quote!({
                    let __context = __context.clone();
                    let __parent = __parent.clone();
                    #capture_locale
                    #capture_appearance
                    #capture_globals
                    ::std::cell::LazyCell::new(
                        ::std::boxed::Box::new(move || #instance) as ::std::boxed::Box<dyn FnOnce() -> #name>
                    )
                },));
            } else {
                instances.extend(quote!(#instance,));
            }
        }
        Ok(quote!(|__context| {
            #init_locale
            #init_appearance
            #init_globals
            let __parent = ::std::rc::Rc::downgrade(&#receiver.__state);
            (#instances)
        }))
    }

    pub(super) fn repeat_row(
        &self,
        element: OperationRef<'a>,
        repeat: &RepeatScope<'_>,
        model: OperationRef<'a>,
        next: &mut usize,
    ) -> Result<TokenStream, String> {
        let parameters = RepeatRef::from_operation(model)?;
        let item = parameter_ident(parameters.item);
        let (source, whole_item) = if repeat.projects_fields() {
            let read = format_ident!("__xr_projection_{}", repeat.index());
            (quote!(#read), quote!(let #item=||#read.item();))
        } else {
            (quote!(#item), TokenStream::new())
        };
        let row_index = repeat.uses_row_identity().then(|| quote!(__xr_row_index,));
        let index_binding = parameters.index.map(|index| {
            let index = parameter_ident(index);
            if row_index.is_some() {
                quote!(let #index = __xr_row_index;)
            } else {
                quote!(let #index = || __xr_index as ::core::primitive::i64;)
            }
        });
        let row_local = row_local(repeat.index());
        let delegate = repeat.uses_row_identity().then(|| quote!(__xr_delegates,));
        let track_columns = (repeat.table && !repeat.uses_row_identity())
            .then(|| quote!(__xr_columns_changed.track();));
        // Only this renderer binds the projection. Event routing and live
        // availability checks share the indexed scope but bind an item getter.
        let projected;
        let scope = if repeat.projects_fields() {
            projected = VisualScope {
                projected_item: Some(parameters.item),
                ..repeat.row.clone()
            };
            &projected
        } else {
            &repeat.row
        };
        let checked = self.row_button_reads(scope)?;
        let mut body = TokenStream::new();
        let child = self.render_element(element, scope, &mut body, next, RenderContent::Inline)?;
        if parameters.item == xrack_ir::semantic::LOADER_REPEAT_ITEM {
            body.extend(quote! {
                #child.set_loader_mount(__xr_delegates.0.__state.__binding_lifetime.loader_mount().clone());
            });
        }
        if element.require_item_kind() == Ok(ItemKind::TableRow) {
            let cells: BTreeSet<_> = repeat
                .delegates
                .iter()
                .filter_map(|(path, _)| path.first())
                .copied()
                .collect();
            for column in cells {
                body.extend(quote! {
                    if let Some(__xr_cell) = #child.child_at_mut(#column)
                        && __xr_cell.is_visible()
                    {
                        __xr_cell.properties.insert("table-delegate-cell", true.into());
                    }
                });
            }
        }
        Ok(
            quote!(|#delegate __xr_index, #source, #row_index #row_local| { #whole_item #track_columns #index_binding #checked #body #child }),
        )
    }

    pub(super) fn row_button_reads(&self, scope: &VisualScope<'_>) -> Result<TokenStream, String> {
        let mut reads = TokenStream::new();
        for (&key, &button) in &scope.row_checks {
            if !self.button_checked_targets.contains(key) || action_ref(button).is_some() {
                continue;
            }
            let get = row_button_binding(key, "checked");
            let value = self.control_value_in(button, "checked", Type::Bool, scope)?;
            reads.extend(quote!(let #get = || #value;));
        }
        Ok(reads)
    }

    pub(super) fn row_button_toggles(
        &self,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        let mut toggles = TokenStream::new();
        for (&key, &button) in &scope.row_checks {
            if button.attribute("toggle_storage") != Some("true") || action_ref(button).is_some() {
                continue;
            }
            let toggle = row_button_binding(key, "toggle");
            let current = self.control_value_in(button, "checked", Type::Bool, scope)?;
            let update = self.set_checked(button, scope)?;
            toggles.extend(quote! {
                let #toggle = || {
                    let __xr_checked = !(#current);
                    #update
                };
            });
        }
        Ok(toggles)
    }

    pub(super) fn list_template<'b>(
        &self,
        list: OperationRef<'b>,
    ) -> Result<(OperationRef<'b>, OperationRef<'b>), String> {
        let row = scene_children(list)
            .find(|element| element.children_of(OperationKind::Repeat).next().is_some())
            .ok_or("virtual view needs a repeated template")?;
        let model = row
            .children_of(OperationKind::Repeat)
            .next()
            .ok_or("virtual view needs a model")?;
        Ok((row, model))
    }

    pub(super) fn record_path(&self, op: OperationRef<'a>) -> Result<Vec<&'a str>, String> {
        let value = op.result(0).ok_or("record field access missing a result")?;
        xrack_mlir::record_field_path(value).map(|(_, path)| path)
    }

    pub(super) fn tree_projection(
        &self,
        element: OperationRef<'a>,
        model: &TokenStream,
    ) -> Result<TokenStream, String> {
        let element_key = element_key(element)?;
        let definition = &self.trees[element_key];
        let key = field_access(definition.key.iter().copied());
        let parent = field_access(definition.parent.iter().copied());
        let state = tree_state_field(element_key);
        let root = self.binding_value_or(element, "root-key", quote!(-1i64))?;
        let record = ident(&definition.record);
        let visible = definition
            .visible_field
            .as_ref()
            .map(|field| {
                let field = field_access(field.split('.'));
                quote!(Some(|item: &#record| item #field))
            })
            .unwrap_or_else(|| quote!(None));
        let field = definition
            .filter_field
            .as_ref()
            .map(|field| {
                let field = field_access(field.split('.'));
                quote!(Some(|item: &#record| (item #field).as_str()))
            })
            .unwrap_or_else(|| quote!(None));
        let query =
            self.binding_value_or(element, "filter-text", quote!(::std::string::String::new()))?;
        Ok(quote! {
                self.__state.#state.project_model(
                    || #model,
                    |item| (item #key, item #parent),
                    || #root,
                    #visible,
                    #field,
                    || #query,
                )
        })
    }

    pub(super) fn list_row_body(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        if element.require_item_kind() == Ok(ItemKind::StandardTableView) {
            let model = self.table_rows_model(element)?;
            let cache = table_row_cache_field(element_key(element)?);
            let table = self.standard_table(element)?;
            let count = table.columns.len();
            let header = if let Some(name) = &table.row_header {
                let field = field_access(name.split('.'));
                quote!(::core::option::Option::Some(::xrack_runtime::TableField::cell_text(&item #field)))
            } else {
                quote!(::core::option::Option::None)
            };
            let editors = self.standard_table_editors(element)?;
            let mut column_editors = vec![quote!(None); count];
            for StandardTableEditor {
                column,
                enabled,
                ty: field_type,
                ..
            } in editors
            {
                let field_type = ty(&field_type);
                column_editors[column] = quote!((#enabled).then_some(<#field_type as ::xrack_runtime::TableField>::EDITOR));
            }
            let cells = table
                .columns
                .iter()
                .enumerate()
                .map(|(column, definition)| {
                    let field = field_access(definition.field.split('.'));
                    quote!(#column => ::xrack_runtime::TableField::cell_text(&item #field),)
                });
            let editors = column_editors
                .iter()
                .enumerate()
                .map(|(column, editor)| quote!(#column => #editor,));
            return Ok(quote! {
                self.__state.#cache.render(
                    || #model, __range, __xr_columns, __xr_scene.and_then(|node| node.standard_list_stamp), #count, |item| #header,
                    |item, column| match column { #(#cells)* _ => ::core::unreachable!() },
                    |column| match column { #(#editors)* _ => ::core::option::Option::None },
                )
            });
        } else if element.require_item_kind() == Ok(ItemKind::StandardListView) {
            if let Some(binding) = model_binding(element) {
                let (model, rows, stamp) = if has_list_visibility(element) {
                    let visible = visible_list_model(element_key(element)?);
                    (
                        quote!(self.#visible()),
                        quote!(standard_list_rows_in_view),
                        quote!(model.positions().stamp()),
                    )
                } else {
                    (
                        self.visual_value(binding, &self.visuals)?,
                        quote!(standard_list_rows),
                        quote!(::xrack_runtime::ListModel::structure_stamp(&model)),
                    )
                };
                let label = if matches!(value_type(self.operand(binding, 0)?)?, Type::RecordList(_))
                {
                    let field = self
                        .record_field_binding(element, "text-role")?
                        .unwrap_or_else(|| "text".into());
                    let field = field_access(field.split('.'));
                    quote!(|__xr_item| __xr_item #field)
                } else {
                    quote!(|__xr_item| __xr_item)
                };
                return Ok(quote! {
                    let model = #model;
                    if !::xrack_runtime::ListMetrics::matches_scene_order(__xr_scene, Some(#stamp)) {
                        return ::std::vec::Vec::new();
                    }
                    ::xrack_runtime::#rows(&model, __range, #label)
                });
            }
        } else if matches!(
            element.require_item_kind(),
            Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::TableView | ItemKind::TreeView)
        ) {
            let (row, model) = self.list_template(element)?;
            let repeat = &self.visuals.repeats[element_key(row)?];
            let field = repeat_field(repeat.index());
            let model_expr = self.expr(self.operand(model, 0)?)?;
            let row_expr = self.repeat_row(row, repeat, model, &mut 0)?;
            let create = if repeat.uses_row_identity() {
                let table =
                    (element.require_item_kind() == Ok(ItemKind::TableView)).then_some(element);
                let factory = self.repeat_delegate_factory(repeat, model, table)?;
                quote!(#factory,)
            } else {
                TokenStream::new()
            };
            let cache = self
                .use_visual_plan
                .then(|| RowSceneCache::from_operation(row))
                .flatten()
                .filter(|_| !repeat.delegates.is_empty());
            let reads_index = cache == Some(RowSceneCache::Indexed);
            let render_resolved = |model: TokenStream, indices: TokenStream| {
                if repeat.projects_fields() {
                    quote!(repeater.render_context_indices(#model,#indices,#row_expr))
                } else if !repeat.uses_row_identity() {
                    quote!(repeater.render_resolved_indices(#model, #indices, #row_expr))
                } else {
                    let cache = if cache.is_some() {
                        quote!(Some(#reads_index))
                    } else {
                        quote!(None)
                    };
                    quote!(repeater.render_resolved_indices(#model, #indices, #cache, #create #row_expr))
                }
            };
            if element.require_item_kind() == Ok(ItemKind::TreeView) {
                let tree =
                    self.tree_projection(element, &quote!(repeater.resolve_model(|| #model_expr)))?;
                let rows = render_resolved(
                    quote!(&__xr_model),
                    quote!(rows.iter().map(|row| row.model_index)),
                );
                return Ok(quote! {{
                        let repeater = &self.__state.__visuals.#field;
                        let (tree, __xr_model) = #tree;
                        if !tree.matches_scene_order(__xr_scene) { return ::std::vec::Vec::new(); }
                        let rows = tree.rows_in_range(__range);
                        #rows
                }});
            }
            if element.require_item_kind() == Ok(ItemKind::TableView)
                || has_list_visibility(element)
            {
                let rows = if element.require_item_kind() == Ok(ItemKind::TableView) {
                    self.table_model(element)?
                } else {
                    let visible = visible_list_model(element_key(element)?);
                    quote!(&self.#visible())
                };
                let track_columns = (repeat.table && !repeat.uses_row_identity()).then(
                    || quote!(let __xr_columns_changed = repeater.column_window(__xr_columns);),
                );
                let reordered = render_resolved(
                    quote!(rows.source_model()),
                    quote!(__range.filter_map(|row| positions.source_index(row))),
                );
                let range = render_resolved(quote!(rows.source_model()), quote!(__range));
                return Ok(quote! {{
                        let repeater = &self.__state.__visuals.#field;
                        #track_columns
                        let rows = #rows;
                        let positions = rows.positions();
                        if !::xrack_runtime::ListMetrics::matches_scene_order(__xr_scene, Some(positions.stamp())) {
                            return ::std::vec::Vec::new();
                        }
                        if positions.reordered() {
                            #reordered
                        } else {
                            #range
                        }
                }});
            }
            let render_range = render_resolved(quote!(&model), quote!(__range));
            return Ok(quote! {
                let repeater = &self.__state.__visuals.#field;
                let model = repeater.resolve_model(|| #model_expr);
                if !::xrack_runtime::ListMetrics::matches_scene_order(
                    __xr_scene, Some(::xrack_runtime::ListModel::structure_stamp(&*model)),
                ) {
                    return ::std::vec::Vec::new();
                }
                #render_range
            });
        }
        Ok(quote!(::std::vec::Vec::new()))
    }
}
