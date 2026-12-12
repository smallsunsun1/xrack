use super::*;
use xrack_syntax::property::PropertyId as Prop;

/// Known keys compile to constants. Other declarations resolve their
/// canonical ID at the Node boundary, without an extra codegen registry.
pub(super) fn property_key(key: &str) -> TokenStream {
    if let Some(symbol) = Prop::parse(key).and_then(Prop::symbol) {
        let id = format_ident!("{}", symbol);
        quote!(::xrack_runtime::PropertyId::#id)
    } else {
        quote!(#key)
    }
}

impl<'a> Generator<'a> {
    pub(super) fn render_element(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        out: &mut TokenStream,
        next: &mut usize,
        render_content: RenderContent,
    ) -> Result<Ident, String> {
        let mut guards = element.children_of(OperationKind::ShowIf).peekable();
        if guards.peek().is_none() {
            return self.render_element_body(element, scope, out, next, render_content);
        }
        let close = element
            .item_kind()
            .and_then(picker_value)
            .map(|_| {
                let popup = picker_field(element_key(element)?);
                Ok::<_, String>(quote!(self.__state.#popup.close();))
            })
            .transpose()?;
        if self.use_visual_plan
            && guards
                .peek()
                .is_some_and(|guard| guard.is_statically_hidden())
        {
            let name = format_ident!("__xr_hidden_{}", *next);
            *next += 1;
            out.extend(quote!(let #name = { #close ::xrack_runtime::Node::hidden() };));
            return Ok(name);
        }
        let guards = guards
            .map(|guard| self.visual_value(guard, scope))
            .collect::<Result<Vec<_>, _>>()?;
        let mut body = TokenStream::new();
        let name = self.render_element_body(element, scope, &mut body, next, render_content)?;
        out.extend(quote! {
            let #name = if #((#guards) &&)* true {
                #body
                #name
            } else {
                #close
                ::xrack_runtime::Node::hidden()
            };
        });
        Ok(name)
    }

    pub(super) fn canvas_pixel_readers(
        &self,
        op: OperationRef<'a>,
    ) -> Result<(TokenStream, TokenStream, TokenStream), String> {
        let (Type::Record(drawing), Type::RecordList(sources)) = (
            value_type(self.operand(op, 0)?)?,
            value_type(self.operand(op, 1)?)?,
        ) else {
            return Err("invalid Canvas pixel operation sources".into());
        };
        let (convert, read) = self.canvas_snapshot_readers(drawing.clone())?;
        let convert_sources = if drawing == sources {
            convert.clone()
        } else {
            if self.record_field_type(drawing, "commands")?
                != self.record_field_type(sources.clone(), "commands")?
            {
                return Err(
                    "Canvas pixel operation sources require the same command model type".into(),
                );
            }
            self.canvas_snapshot_readers(sources)?.0
        };
        Ok((convert, convert_sources, read))
    }

    pub(super) fn canvas_snapshot_readers(
        &self,
        record: Box<str>,
    ) -> Result<(TokenStream, TokenStream), String> {
        let Type::RecordList(commands) = self.record_field_type(record.clone(), "commands")? else {
            return Err("invalid command model in Canvas snapshot source".into());
        };
        let resource_directory =
            if self.record_field_type(record.clone(), "resource-directory") == Ok(Type::String) {
                quote!(source.resource_directory)
            } else {
                quote!(::std::string::String::new())
            };
        let viewport_id =
            if self.record_field_type(record.clone(), "viewport-id") == Ok(Type::String) {
                quote!(source.viewport_id)
            } else {
                quote!(::std::string::String::new())
            };
        let item_bounds = if [
            ("item-bounds.valid", Type::Bool),
            ("item-bounds.width", Type::Length),
            ("item-bounds.height", Type::Length),
            ("item-bounds.clip", Type::Bool),
        ]
        .into_iter()
        .all(|(field, ty)| self.record_field_type(record.clone(), field) == Ok(ty))
        {
            quote!(source.item_bounds.valid.then_some((
                [source.item_bounds.width, source.item_bounds.height],
                source.item_bounds.clip,
            )))
        } else {
            quote!(::core::option::Option::None)
        };
        let [view_width, view_height, content_width, content_height] = [
            "viewport-width",
            "viewport-height",
            "content-width",
            "content-height",
        ]
        .map(|axis| {
            if self.record_field_type(record.clone(), &format!("layout-axes.{axis}"))
                == Ok(Type::Bool)
            {
                let axis = ident(axis);
                quote!(source.layout_axes.#axis)
            } else {
                quote!(false)
            }
        });
        let record = ty(&Type::Record(record));
        let fields = xrack_syntax::builtins::CANVAS_SNAPSHOT_SOURCE_FIELDS
            .iter()
            .map(|(name, _)| ident(name));
        let convert = quote!(|source: #record| ::xrack_runtime::CanvasSnapshotSource {
            #(#fields: source.#fields,)*
            resource_directory: #resource_directory,
            viewport_id: #viewport_id,
            item_bounds: #item_bounds,
            viewport_follows_layout: [#view_width, #view_height],
            content_follows_layout: [#content_width, #content_height],
            commands: source.commands,
        });
        Ok((convert, self.canvas_record_reader(commands)?))
    }

    fn canvas_command_reader(&self, binding: OperationRef<'a>) -> Result<TokenStream, String> {
        let Some(Type::RecordList(record)) = operand_type(binding) else {
            return Err("invalid canvas command model".into());
        };
        self.canvas_record_reader(record)
    }

    fn canvas_record_reader(&self, record: Box<str>) -> Result<TokenStream, String> {
        let read = xrack_syntax::builtins::CANVAS_COMMAND_FIELDS
            .iter()
            .map(|(name, _)| {
                let field = ident(name);
                if *name == "source" {
                    quote!(source: row.source.clone().into(),)
                } else {
                    quote!(#field: row.#field.clone(),)
                }
            });
        let enums = xrack_syntax::builtins::CANVAS_ENUM_FIELDS
            .iter()
            .map(|(name, variants)| {
                let field = ident(name);
                let ty = ty(&self.record_field_type(record.clone(), name)?);
                let names = variants.iter().map(|name| ident(name));
                let indices = (0..variants.len()).map(Literal::usize_unsuffixed);
                Ok(quote!(#field: match &row.#field { #(#ty::#names => #indices,)* },))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let paints = xrack_syntax::builtins::CANVAS_PAINT_PROPERTIES.iter().map(|name| {
            let paint = ident(name);
            let mode_ty = ty(&self.record_field_type(record.clone(), &format!("{name}.mode"))?);
            let modes = xrack_syntax::builtins::CANVAS_PAINT_MODES.iter().map(|name| ident(name));
            let indices = (0..xrack_syntax::builtins::CANVAS_PAINT_MODES.len()).map(Literal::usize_unsuffixed);
            let hatch_ty = ty(&self.record_field_type(record.clone(), &format!("{name}.hatch"))?);
            let hatches = xrack_syntax::builtins::CANVAS_HATCH_MODES.iter().map(|name| ident(name));
            let hatch_indices = (0..xrack_syntax::builtins::CANVAS_HATCH_MODES.len()).map(Literal::usize_unsuffixed);
            let fields = xrack_syntax::builtins::CANVAS_PAINT_FIELDS.iter().map(|(name, _)| ident(name));
            Ok(quote! {
                #paint: {
                    let mode = match &row.#paint.mode { #(#mode_ty::#modes => #indices,)* };
                    (mode != 0).then(|| ::std::boxed::Box::new(::xrack_runtime::CanvasPaintData {
                        mode, hatch: match &row.#paint.hatch { #(#hatch_ty::#hatches => #hatch_indices,)* },
                        #(#fields: row.#paint.#fields.clone(),)*
                    }))
                },
            })
        }).collect::<Result<Vec<_>, String>>()?;
        let small_caps =
            if self.record_field_type(record.clone(), "font-small-caps") == Ok(Type::Bool) {
                quote!(row.font_small_caps)
            } else {
                quote!(false)
            };
        let oblique = if self.record_field_type(record.clone(), "font-oblique") == Ok(Type::Bool) {
            quote!(row.font_oblique)
        } else {
            quote!(false)
        };
        let path_in_canvas_space =
            if self.record_field_type(record.clone(), "path-in-canvas-space") == Ok(Type::Bool) {
                quote!(row.path_in_canvas_space)
            } else {
                quote!(false)
            };
        let row_ty = ty(&Type::Record(record));
        Ok(quote!(|row: &#row_ty| {
            let mut inputs = ::xrack_runtime::CanvasCommandInputs::default();
            inputs.track(&row.dashes);
            inputs.track(&row.dash_lengths);
            inputs.track(&row.clip_paths);
            ::core::option::Option::Some(::xrack_runtime::CanvasCommandData {
                inputs,
                #(#read)*
                #(#enums)*
                #(#paints)*
                font_small_caps: #small_caps,
                font_oblique: #oblique,
                path_in_canvas_space: #path_in_canvas_space,
                dash_lengths: row.dash_lengths.snapshot().iter().map(|dash| dash.length.0).collect(),
                source_region: [row.source_region.x, row.source_region.y, row.source_region.width, row.source_region.height],
                source_sample: row.source_sample.enabled.then_some([
                    row.source_sample.x, row.source_sample.y, row.source_sample.width, row.source_sample.height,
                ]),
                clip: row.clip.enabled.then_some([row.clip.x, row.clip.y, row.clip.width, row.clip.height]),
            })
        }))
    }

    fn render_element_body(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
        out: &mut TokenStream,
        next: &mut usize,
        render_content: RenderContent,
    ) -> Result<Ident, String> {
        let name = format_ident!("__xr_node_{}", *next);
        *next += 1;
        let id = element.attr("id")?;
        let id = if id.is_empty() {
            quote!(::core::option::Option::None)
        } else {
            quote!(::core::option::Option::Some(#id))
        };
        let binding_op = if element.kind() == OperationKind::Instance {
            let key = element_key(element)?;
            let ui = if let Some(&slot) = scope.row_delegates.get(key) {
                let slot = Literal::usize_unsuffixed(slot);
                quote!(__xr_delegates.#slot)
            } else {
                let instance = instance_field(key);
                quote!(self.__state.#instance)
            };
            out.extend(quote! {
                let mut #name = #ui.render();
                #name.set_static_id(#id);
            });
            OperationKind::LayoutBind
        } else {
            let (kind, application_window) = scene_element(element.require_item_kind()?);
            let variant = format_ident!("{}", kind.name());
            out.extend(quote! {
                let mut #name = ::xrack_runtime::Node::new(::xrack_runtime::ItemKind::#variant, #id);
            });
            if application_window {
                out.extend(quote!(#name.application_window = true;));
            }
            let handler = element
                .children_of(OperationKind::Handler)
                .find(|child| child.attribute("name") == Some("clicked"));
            if (kind == ItemKind::Button || handler.is_some())
                && let Some(location) = element.source_location()
            {
                let component = self.component_name;
                let location = trace_location(location);
                let handler = handler
                    .and_then(OperationRef::source_location)
                    .map(trace_location)
                    .map_or_else(
                        || quote!(::core::option::Option::None),
                        |location| quote!(::core::option::Option::Some(#location)),
                    );
                out.extend(quote! {
                    {
                        static __XRACK_TRACE_SOURCE: ::xrack_runtime::action_trace::ActionSource =
                            ::xrack_runtime::action_trace::ActionSource {
                                component: ::std::borrow::Cow::Borrowed(#component),
                                element: #location,
                                handler: #handler,
                            };
                        #name.set_action_source(::xrack_runtime::action_trace::ActionSourceRef::Compiled(
                            &__XRACK_TRACE_SOURCE,
                        ));
                    }
                });
            }
            if kind == ItemKind::StackPage {
                let route = element.attr("id")?;
                out.extend(quote!(#name.set_property("__stack-route", #route.to_owned().into());));
            }
            if element.attribute("delegate").is_some() {
                out.extend(quote!(#name.set_property("__item-delegate", ::xrack_runtime::Value::Bool(true));));
            }
            OperationKind::Bind
        };
        self.render_state_selection(element, scope, out)?;
        if matches!(
            element.item_kind(),
            Some(ItemKind::FocusScope | ItemKind::CustomItem)
        ) {
            for handler in element.children_of(OperationKind::Handler) {
                if let Some(phase) = key_phase(handler.attr("name")?) {
                    out.extend(
                        quote!(#name.key_handlers |= ::xrack_runtime::KeyPhase::#phase.mask();),
                    );
                }
            }
        }
        let key = element_key(element)?;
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
                    ::xrack_runtime::ListRowRenderer::with_columns_in_scene(move |__range, __xr_columns, __xr_scene| {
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
                quote!(#name.key_handlers |= ::xrack_runtime::KeyPhase::Pressed.mask()
                | ::xrack_runtime::KeyPhase::Released.mask();),
            );
            out.extend(quote!(#name.scroll_event_handler = true;));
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
                out.extend(quote!(#name.scroll_event_handler = true;));
            }
        }
        if element
            .children_of(OperationKind::Handler)
            .any(|handler| handler.attr("name") == Ok("press-and-hold"))
        {
            out.extend(quote!(#name.press_and_hold_handler = true;));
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
        if let Some(target) = element.children_of(OperationKind::FocusTarget).next() {
            let handle = focus_handle(target.attr("target")?);
            out.extend(quote!(#name.set_initial_focus(&self.__state.#handle);));
        }
        let mut state_overrides = BTreeMap::<_, Vec<_>>::new();
        for binding in element.children_of(OperationKind::StateSet) {
            state_overrides
                .entry(binding.attr("name")?)
                .or_default()
                .push(binding);
        }
        let action = action_ref(element);
        let action_enabled = format_ident!("{name}_action_enabled");
        if let Some(action) = action {
            let render = action_render_method(action);
            out.extend(quote! {
                self.#render(&mut #name);
                let #action_enabled = #name.boolean("enabled", true);
            });
        }
        let record_combo = self.record_combos.get(key);
        for binding in element.children_of(binding_op) {
            let id = binding.require_property_id()?;
            let key = id.name();
            if binding_op == OperationKind::Bind
                && matches!(
                    id,
                    Prop::CONTENT_X
                        | Prop::CONTENT_Y
                        | Prop::ROW_HEIGHT_FIELD
                        | Prop::SECTION_FIELD
                        | Prop::TYPEAHEAD_FIELD
                        | Prop::ROW_KEY_FIELD
                        | Prop::ROW_VISIBLE_FIELD
                        | Prop::ROW_HEADER_FIELD
                        | Prop::CLIPBOARD_TEXT
                        | Prop::CANVAS_COMMANDS
                        | Prop::CANVAS_REQUEST_COMMANDS
                        | Prop::CANVAS_REQUEST_SOURCES
                        | Prop::CANVAS_IMAGE_REQUESTS
                )
            {
                continue;
            }
            if element
                .item_kind()
                .is_some_and(|kind| xrack_syntax::builtins::item_text_submission_rule(kind, key))
            {
                continue;
            }
            if state_overrides.contains_key(key) {
                continue;
            }
            if record_combo.is_some()
                && matches!(
                    id,
                    Prop::MODEL | Prop::TEXT_ROLE | Prop::VALUE_ROLE | Prop::ENABLED_ROLE
                )
            {
                continue;
            }
            if element.require_item_kind() == Ok(ItemKind::StandardListView)
                && matches!(id, Prop::MODEL | Prop::TEXT_ROLE)
            {
                continue;
            }
            if (element.require_item_kind() == Ok(ItemKind::StandardTableView) && id == Prop::MODEL)
                || (element.require_item_kind() == Ok(ItemKind::TableColumn) && id == Prop::FIELD)
            {
                continue;
            }
            if controlled_properties(element).any(|(property, _)| key == property) {
                continue;
            }
            let value = self.visual_value(binding, scope)?;
            if id == Prop::MODEL
                && matches!(
                    element.require_item_kind(),
                    Ok(ItemKind::Tumbler | ItemKind::PathView)
                )
            {
                out.extend(quote! {
                    #name.set_tumbler_items(::xrack_runtime::TumblerItems::new(#value));
                });
                continue;
            }
            if id == Prop::MODEL && element.require_item_kind() == Ok(ItemKind::ComboBox) {
                out.extend(quote!(#name.set_string_combo_model(#value);));
                continue;
            }
            let value = match (element.require_item_kind(), id) {
                (Ok(ItemKind::FocusScope), Prop::GAME_ACTIONS) => {
                    let handle = focus_handle(element_key(element)?);
                    quote!(::xrack_runtime::Value::RecordList(
                        self.__state.#handle.project_game_actions(&(#value), |row| (&row.action, &row.key))
                    ))
                }
                (Ok(ItemKind::Model3D), Prop::GEOMETRY) => {
                    let Some(Type::Record(record)) = operand_type(binding) else {
                        return Err("missing Model3D geometry record".into());
                    };
                    let schema = self
                        .records
                        .get(record.as_ref())
                        .ok_or("unknown Model3D geometry record")?;
                    let geometry =
                        project_scene_geometry(schema, self.records, true, quote!(__geometry));
                    quote!({
                        let __geometry = #value;
                        let mesh_inputs = &::xrack_runtime::scene3d::SceneMeshInputs::default();
                        ::xrack_runtime::Value::SpatialGeometry(
                            (#geometry).and_then(::xrack_runtime::scene3d::SceneGeometryInput::into_spatial)
                        )
                    })
                }
                (
                    Ok(ItemKind::Model3D),
                    Prop::ANIMATION_LAYERS
                    | Prop::ANIMATION_NODE_OVERRIDES
                    | Prop::SKIN_JOINTS
                    | Prop::IMPORTED_CAMERA_OVERRIDES
                    | Prop::IMPORTED_LIGHT_OVERRIDES,
                ) => {
                    let ty = operand_type(binding)
                        .ok_or_else(|| format!("missing {key} record list"))?;
                    let schema = self.scene_record_fields(&ty);
                    let (variant, prepared) = match id {
                        Prop::ANIMATION_LAYERS => (
                            quote!(SpatialAnimationLayers),
                            project_animation_layers(&value, schema),
                        ),
                        Prop::ANIMATION_NODE_OVERRIDES => (
                            quote!(SpatialAnimationOverrides),
                            project_animation_node_overrides(&value, schema),
                        ),
                        Prop::IMPORTED_CAMERA_OVERRIDES => {
                            let rows = project_imported_camera_overrides(&value, schema);
                            (quote!(SpatialImportedCameras), quote!((#rows).into()))
                        }
                        Prop::IMPORTED_LIGHT_OVERRIDES => {
                            let rows = project_imported_light_overrides(&value, schema);
                            (quote!(SpatialImportedLights), quote!((#rows).into()))
                        }
                        _ => (
                            quote!(SpatialSkinJoints),
                            project_skin_joints(&value, schema),
                        ),
                    };
                    quote!({
                        let mesh_inputs = &::xrack_runtime::scene3d::SceneMeshInputs::default();
                        ::xrack_runtime::Value::#variant(#prepared)
                    })
                }
                (Ok(ItemKind::Model3D), Prop::RANDOM_INSTANCES) => {
                    let Some(Type::Record(record)) = operand_type(binding) else {
                        return Err("missing Model3D random instance settings".into());
                    };
                    let schema = self
                        .records
                        .get(record.as_ref())
                        .ok_or("unknown Model3D random instance settings")?;
                    let random = project_random_instances(value, schema, self.records);
                    quote!(::xrack_runtime::Value::InstanceTable3D(
                        ::xrack_runtime::InstanceTable3D::from_random(#random)
                    ))
                }
                (Ok(ItemKind::Model3D), Prop::MORPH_WEIGHTS | Prop::INSTANCE_DATA)
                | (Ok(ItemKind::SceneView3D), Prop::ENVIRONMENT_SETTINGS)
                | (Ok(ItemKind::Camera3D), Prop::CAMERA_PROJECTION)
                | (Ok(ItemKind::RigidBody3D), Prop::INERTIA_MATRIX)
                | (
                    Ok(ItemKind::RigidBody3D | ItemKind::CharacterController3D),
                    Prop::PHYSICS_MATERIAL,
                ) => {
                    let Some(Type::Record(record)) = operand_type(binding) else {
                        return Err(format!("missing {key} record"));
                    };
                    let schema = self
                        .records
                        .get(record.as_ref())
                        .ok_or_else(|| format!("unknown {key} record"))?;
                    let included_fields: Option<&[&str]> = match id {
                        Prop::CAMERA_PROJECTION => {
                            Some(xrack_runtime::scene3d::CAMERA_MATRIX_FIELDS.as_flattened())
                        }
                        Prop::INERTIA_MATRIX => Some(&["column-x", "column-y", "column-z"]),
                        Prop::PHYSICS_MATERIAL => {
                            Some(&["static-friction", "dynamic-friction", "restitution"])
                        }
                        Prop::INSTANCE_DATA => {
                            Some(&xrack_syntax::builtins::SCENE_INSTANCE_DATA_FIELDS)
                        }
                        _ => None,
                    };
                    let fields = schema.iter().filter(|field| {
                        included_fields.is_none_or(|names| names.contains(&field.name.as_str()))
                    }).map(|field| {
                        let name = field.name.as_str();
                        let member = ident(name);
                        quote!((::std::string::String::from(#name), ::xrack_runtime::Value::from(__record.#member)))
                    });
                    let record = record.as_ref();
                    quote!({
                        let __record = #value;
                        ::xrack_runtime::Value::Record(::xrack_runtime::RecordValue::new(
                            #record, ::std::collections::BTreeMap::from([#(#fields),*])
                        ))
                    })
                }
                (Ok(ItemKind::Model3D), Prop::MATERIAL | Prop::MATERIAL_SLOTS)
                | (Ok(ItemKind::Path3D | ItemKind::Decal3D), Prop::MATERIAL) => {
                    let ty = operand_type(binding).ok_or("missing 3D material binding type")?;
                    if id == Prop::MATERIAL {
                        let style =
                            project_scene_material_value(quote!(&(#value)), &ty, self.records)
                                .ok_or("invalid 3D material binding type")?;
                        quote!(::xrack_runtime::Value::SpatialMaterial((#style).map(::std::sync::Arc::new)))
                    } else {
                        let Type::Record(record) = ty else {
                            return Err("missing Model3D material slots record".into());
                        };
                        let fields = self
                            .records
                            .get(record.as_ref())
                            .ok_or("unknown Model3D material slots record")?;
                        let slots =
                            project_scene_material_slots(fields, self.records, quote!(__palette));
                        quote!({
                            let __palette = #value;
                            let __slots: ::std::vec::Vec<::xrack_runtime::scene3d::SceneMaterialBinding> = #slots;
                            ::xrack_runtime::Value::SpatialMaterialSlots(__slots.into())
                        })
                    }
                }
                (Ok(ItemKind::SceneView3D), Prop::MODEL) => {
                    let ty = operand_type(binding).ok_or("missing 3D model type")?;
                    if ty == Type::SceneModel3D {
                        quote!(::xrack_runtime::Value::SceneObjects(#value))
                    } else {
                        let objects = project_scene_objects(
                            &value,
                            &ty,
                            self.scene_record_fields(&ty),
                            self.records,
                            false,
                            false,
                            false,
                        );
                        quote!(::xrack_runtime::Value::SceneObjects(#objects))
                    }
                }
                (
                    Ok(ItemKind::SceneView3D | ItemKind::Window | ItemKind::ApplicationWindow),
                    Prop::PRELOAD_MODEL,
                ) => {
                    quote!(::xrack_runtime::Value::SceneObjects(#value))
                }
                (
                    Ok(ItemKind::SceneView3D | ItemKind::Window | ItemKind::ApplicationWindow),
                    Prop::PRELOAD_MESHES,
                ) => quote!(::xrack_runtime::Value::ScenePreloadMeshes(
                    __XR_SCENE_PROJECTIONS.with(|cache| cache.preload_meshes(&(#value), __xr_scene_mesh))
                )),
                (
                    Ok(ItemKind::SceneView3D | ItemKind::Window | ItemKind::ApplicationWindow),
                    Prop::PRELOAD_TEXTURES,
                ) => {
                    let ty = operand_type(binding).ok_or("missing texture preload record type")?;
                    let inputs = project_texture_inputs(
                        &value,
                        self.scene_record_fields(&ty),
                        false,
                        quote!(::core::primitive::usize::MAX),
                        true,
                    );
                    quote!(::xrack_runtime::Value::ScenePreloadTextures(
                        ::xrack_runtime::scene_effect::PreloadTextures::new(#inputs)
                    ))
                }
                (Ok(ItemKind::SceneView3D), Prop::ENVIRONMENT | Prop::SKYBOX_SOURCE) => {
                    quote!(::xrack_runtime::Value::SceneEnvironment(__xr_environment(&(#value))))
                }
                (Ok(ItemKind::SceneView3D), Prop::SKYBOX_TEXTURE) => {
                    quote!(::xrack_runtime::Value::SceneCubemap(
                        __xr_texture(&(#value)).and_then(::xrack_runtime::scene3d::TextureAsset3D::into_cubemap)
                    ))
                }
                (
                    Ok(ItemKind::SceneView3D),
                    Prop::ENVIRONMENT_SKY | Prop::SKYBOX_SKY | Prop::SCISSOR_RECT,
                ) => {
                    let Some(Type::Record(record)) = operand_type(binding) else {
                        return Err(format!("missing SceneView3D {key} record type"));
                    };
                    let schema = self
                        .records
                        .get(record.as_ref())
                        .ok_or_else(|| format!("unknown SceneView3D {key} record type"))?;
                    let mut fields: Vec<_> = if id == Prop::SCISSOR_RECT {
                        xrack_syntax::builtins::SCENE_SCISSOR_FIELDS
                    } else {
                        xrack_syntax::builtins::SCENE_SKY_FIELDS
                    }
                    .iter()
                        .filter(|(name, _)| schema.iter().any(|field| field.name == *name))
                        .map(|(name, _)| {
                            let member = ident(name);
                            quote!((::std::string::String::from(#name), ::xrack_runtime::Value::from(__settings.#member)))
                        }).collect();
                    if id != Prop::SCISSOR_RECT
                        && let Some(uniforms) =
                            schema.iter().find(|field| field.name == "shader-uniforms")
                        && let Type::Record(uniform) = &uniforms.ty
                    {
                        let members = self
                            .records
                            .get(uniform.as_ref())
                            .ok_or("unknown sky uniform record")?;
                        let uniforms = members.iter().map(|field| {
                            let name = &field.name;
                            let member = ident(name);
                            quote!((::std::string::String::from(#name), ::xrack_runtime::Value::from(__settings.shader_uniforms.#member)))
                        });
                        let uniform = uniform.as_ref();
                        fields.push(quote!((
                            ::std::string::String::from("shader-uniforms"),
                            ::xrack_runtime::Value::Record(::xrack_runtime::RecordValue::new(
                                #uniform, ::std::collections::BTreeMap::from([#(#uniforms),*])
                            ))
                        )));
                    }
                    let record = record.as_ref();
                    let prepare = if id == Prop::SCISSOR_RECT {
                        quote!(::xrack_runtime::Value::Record(__record))
                    } else {
                        let textures = schema
                            .iter()
                            .find(|field| field.name == "shader-textures")
                            .and_then(|field| match &field.ty {
                                Type::RecordList(texture) => self.records.get(texture.as_ref()),
                                _ => None,
                            })
                            .map_or_else(
                                || quote!(::std::vec::Vec::new()),
                                |fields| {
                                    project_buffer_inputs(
                                        &quote!(__settings.shader_textures.clone()),
                                        fields,
                                        false,
                                    )
                                },
                            );
                        quote!(::xrack_runtime::scene3d::prepare_sky_record(
                            __record, __xr_sky_shader, |_| #textures
                        ))
                    };
                    quote!({
                        let __settings = #value;
                        let __record = ::xrack_runtime::RecordValue::new(
                            #record, ::std::collections::BTreeMap::from([#(#fields),*]),
                        );
                        #prepare
                    })
                }
                (Ok(ItemKind::SceneView3D), Prop::LIGHTS) => {
                    let ty = operand_type(binding).ok_or("missing 3D light type")?;
                    let lights = project_scene_lights(&value, self.scene_record_fields(&ty));
                    quote!(::xrack_runtime::Value::SceneLights(#lights))
                }
                (
                    Ok(ItemKind::SceneView3D | ItemKind::ParticleSystem3D),
                    Prop::PARTICLE_EMITTERS,
                ) => {
                    let ty = operand_type(binding).ok_or("missing particle emitter model type")?;
                    let emitters =
                        project_particles(&value, self.scene_record_fields(&ty), self.records);
                    quote!(::xrack_runtime::Value::SceneParticleEmitters(#emitters))
                }
                (Ok(ItemKind::SceneView3D), Prop::PARTICLE_INSTANCE_MODELS) => quote!({
                    ::xrack_runtime::Value::SceneParticleInstanceModels(
                        __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_instance_models(
                            &(#value),
                            |link| ::core::option::Option::Some((link.emitter.clone(), link.model.clone())),
                        )),
                    )
                }),
                (
                    Ok(ItemKind::SceneView3D | ItemKind::ParticleSystem3D),
                    Prop::PARTICLE_AFFECTORS,
                ) => {
                    let ty = operand_type(binding).ok_or("missing particle affector model type")?;
                    let affectors =
                        project_particle_affectors(&value, self.scene_record_fields(&ty));
                    quote!(::xrack_runtime::Value::SceneParticleAffectors(#affectors))
                }
                (Ok(ItemKind::Path3D), Prop::PATH_POINTS) => quote!(
                    ::xrack_runtime::Value::ScenePathPoints(
                        ::xrack_runtime::scene3d::ScenePathPoints::from_model(
                            &(#value), |row| ::core::option::Option::Some(row.position),
                        ),
                    )
                ),
                (Ok(ItemKind::SceneView3D), Prop::SECTION_PLANES) => {
                    let ty = operand_type(binding).ok_or("missing section plane list type")?;
                    let color = if self
                        .scene_record_fields(&ty)
                        .iter()
                        .any(|field| field.name == "cap-color")
                    {
                        quote!(::core::option::Option::Some(plane.cap_color))
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    quote!({
                        ::xrack_runtime::Value::SceneSectionPlanes(
                            ::std::sync::Arc::new(::xrack_runtime::scene3d::SectionPlanes::from_model(
                                &(#value),
                                |plane| ::core::option::Option::Some((plane.point, plane.normal, #color)),
                            )),
                        )
                    })
                }
                (Ok(ItemKind::SceneView3D), Prop::FOG_VOLUMES) => {
                    let ty = operand_type(binding).ok_or("missing fog volume model type")?;
                    let volumes = project_fog_volumes(&value, self.scene_record_fields(&ty));
                    quote!(::xrack_runtime::Value::SceneFogVolumes(#volumes))
                }
                (Ok(ItemKind::SceneView3D), Prop::SCENE_CAPTURES) => {
                    let ty = operand_type(binding).ok_or("missing scene capture list type")?;
                    let captures =
                        project_scene_captures(&value, self.scene_record_fields(&ty), self.records);
                    quote!(::xrack_runtime::Value::SceneCaptures(#captures))
                }
                (Ok(ItemKind::CustomRender), Prop::SHADER_UNIFORMS)
                | (Ok(ItemKind::SceneView3D), Prop::SCENE_EFFECT_UNIFORMS) => {
                    let Some(Type::Record(record)) = operand_type(binding) else {
                        return Err("missing shader uniform record type".into());
                    };
                    let fields = self
                        .records
                        .get(record.as_ref())
                        .ok_or("unknown shader uniform record")?;
                    let uniforms = project_shader_uniform_record(&record, fields, &value);
                    quote!(::xrack_runtime::Value::Record(#uniforms))
                }
                (Ok(ItemKind::SceneView3D), Prop::RENDER_MODELS) => {
                    let Some(Type::Record(record)) = operand_type(binding) else {
                        return Err("missing viewport model selection record type".to_owned());
                    };
                    let fields = self
                        .records
                        .get(record.as_ref())
                        .ok_or("missing viewport model selection record")?;
                    let selection = project_model_selection(fields, &value, quote!(1.0));
                    quote!(::xrack_runtime::Value::SceneRenderModels(#selection))
                }
                (Ok(ItemKind::SceneView3D), Prop::SCENE_EFFECTS) => {
                    let ty = operand_type(binding).ok_or("missing 3D effect pass list type")?;
                    let effects =
                        project_scene_effects(&value, self.scene_record_fields(&ty), self.records);
                    quote!(::xrack_runtime::Value::SceneEffects(#effects))
                }
                (Ok(ItemKind::SceneView3D), Prop::REFLECTION_PROBES) => {
                    let ty = operand_type(binding).ok_or("missing reflection probe model type")?;
                    let probes = project_reflections(&value, self.scene_record_fields(&ty));
                    quote!(::xrack_runtime::Value::SceneReflections(#probes))
                }
                _ => quote!(::xrack_runtime::Value::from(#value)),
            };
            let storage_key = property_key(key);
            if binding_op == OperationKind::LayoutBind {
                out.extend(quote!(#name.set_instance_layout_property(#storage_key, #value);));
            } else {
                out.extend(quote!(#name.set_property(#storage_key, #value);));
            }
            if self.use_visual_plan && binding.update_effect().can_reuse_layout() {
                out.extend(quote!(#name.mark_paint_only(#storage_key);));
            }
            if self.use_visual_plan && binding.has_precompiled_path() {
                let commands: String =
                    serde_json::from_str(self.operand(binding, 0)?.attr("value")?)
                        .map_err(|error| error.to_string())?;
                if let Some(path) = self.paths.get(commands.as_str()) {
                    out.extend(quote!(#name.set_precompiled_path(&#path);));
                }
            }
        }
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
        if let Some(link) = element.children_of(OperationKind::RowLink).next() {
            let property = link.attr("name")?;
            let flag = if property == "text" {
                "editable"
            } else {
                "table-editor"
            };
            let value = self.visual_value(link, scope)?;
            out.extend(
                quote!(#name.set_property(#property, ::xrack_runtime::Value::from(#value));),
            );
            if element.attribute("delegate").is_none() {
                out.extend(quote!(#name.set_property(#flag, ::xrack_runtime::Value::Bool(true));));
            }
        }
        let popup_value = element.item_kind().and_then(picker_value);
        for (property, ty) in controlled_properties(element) {
            if popup_value
                .as_ref()
                .is_some_and(|(name, _)| property == *name)
            {
                continue;
            }
            if property == "edit-text" && default_combo_edit_text(element) {
                let field = control_field(element_key(element)?, property);
                out.extend(quote! {
                    if let Some(value) = self.__state.#field.explicit_value() {
                        #name.set_property("edit-text", ::xrack_runtime::Value::String(value));
                    }
                });
                continue;
            }
            let value = self.control_value_in(element, property, ty, scope)?;
            out.extend(quote! {
                #name.set_property(#property, ::xrack_runtime::Value::from(#value));
            });
        }
        if let Some(combo) = record_combo {
            self.render_combo_model(element, combo, scope, &name, out)?;
        }
        self.render_state_overrides(element, scope, &name, &state_overrides, out)?;
        if action.is_some() {
            out.extend(quote! {
                let #action_enabled = #action_enabled && #name.boolean("enabled", true);
                #name.set_property("enabled", ::xrack_runtime::Value::Bool(#action_enabled));
            });
        }
        let registrations = format_ident!("{name}_window_registrations");
        let canvas_notifications = element
            .children_of(OperationKind::Handler)
            .any(|handler| handler.attribute("name") == Some("canvas-frame-result"));
        let has_window_registrations = matches!(
            element.item_kind(),
            Some(ItemKind::MediaPlayer | ItemKind::AnimatedImage)
        ) || canvas_notifications
            || element_children(element).any(|child| child.attribute("xr.object") == Some("true"))
            || element_children(element).any(|child| {
                matches!(
                    child.item_kind(),
                    Some(
                        ItemKind::Timer
                            | ItemKind::FrameAnimation
                            | ItemKind::GameClock
                            | ItemKind::SoundEffect
                            | ItemKind::FileDialog
                            | ItemKind::MessageDialog
                    )
                )
            });
        if has_window_registrations {
            out.extend(
                quote!(let mut #registrations = ::xrack_runtime::WindowRegistrations::default();),
            );
        }
        if canvas_notifications {
            let handler = self.typed_event_values_in(
                element,
                "canvas-frame-result",
                &[
                    quote!(result.id),
                    quote!(result.pixels),
                    quote!(result.data_url),
                    quote!(result.width),
                    quote!(result.error),
                    quote!(result.image),
                ],
                ExpressionContext::new(&quote!(ui)),
            )?;
            out.extend(quote! {
                let canvas_owner = self.as_weak();
                #registrations.canvas = ::xrack_runtime::CanvasFrameRegistration::new(&#name, move |result| {
                    canvas_owner.upgrade().is_some_and(|ui| { #handler true })
                });
            });
            if let Some(binding) = element
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::CANVAS_IMAGE_REQUESTS))
            {
                let requests = self.visual_value(binding, scope)?;
                out.extend(quote! {
                    if let Some(canvas) = &mut #registrations.canvas {
                        for request in (#requests).snapshot() {
                            canvas.add_image_request(::xrack_runtime::CanvasImageRequest {
                                id: request.id, source: request.source, size: [request.width, request.height],
                            });
                        }
                    }
                });
            }
            if let Some(binding) = element
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::CANVAS_REQUEST_COMMANDS))
            {
                let commands = self.visual_value(binding, scope)?;
                let read = self.canvas_command_reader(binding)?;
                out.extend(quote! {
                    if ::xrack_runtime::CanvasFrameRegistration::needs_drawing(&#name)
                        && let Some(canvas) = &mut #registrations.canvas
                    {
                        canvas.set_drawing(&#name, &(#commands), #read);
                    }
                });
            }
            if let Some(binding) = element
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::CANVAS_REQUEST_SOURCES))
            {
                let Some(Type::RecordList(sources)) = operand_type(binding) else {
                    return Err("invalid Canvas snapshot sources".into());
                };
                let (convert, read) = self.canvas_snapshot_readers(sources)?;
                let sources = self.visual_value(binding, scope)?;
                out.extend(quote! {
                    if ::xrack_runtime::CanvasFrameRegistration::needs_drawing(&#name)
                        && let Some(canvas) = &mut #registrations.canvas
                    {
                        for source in (#sources).snapshot() {
                            canvas.add_source((#convert)(source), #read);
                        }
                    }
                });
            }
        }
        if element.item_kind() == Some(ItemKind::MediaPlayer) {
            let slot = media_slot(key);
            let source =
                xrack_resources::visual::runtime_asset_source_file(element, self.entry_file);
            let source = source.as_ref();
            out.extend(quote!(#registrations.media = Some(self.__state.#slot.populate(&mut #name, #source));));
        }
        if element.item_kind() == Some(ItemKind::AnimatedImage) {
            let slot = playback_slot(key);
            let finished = format_ident!("{}_finished", slot);
            out.extend(quote! {
                let weak = self.as_weak();
                #registrations.image_playback = Some(
                    self.__state.#slot.populate(&mut #name, move || weak.upgrade().is_some_and(|ui| ui.#finished()))
                );
            });
        }
        for animation in element.children_of(OperationKind::Animate) {
            let key = animation.attr("name")?;
            let timing = self.animation_timing(animation, scope)?;
            out.extend(quote! {
                if let Some(timing) = #timing {
                    #name.set_animation(#key, timing);
                }
            });
        }
        let kind = element.item_kind();
        let source_scroll = self.source_scroll_targets.contains(key);
        let mut effects = TokenStream::new();
        for object in
            element_children(element).filter(|child| child.attribute("xr.object") == Some("true"))
        {
            let field = crate::instance_field(element_key(object)?);
            effects.extend(quote! {
                self.__state.#field.__object_timers(&mut #registrations.timers);
                self.__state.#field.__observe_component(&mut #name);
            });
        }
        for timer in element_children(element).filter(|child| {
            matches!(
                child.require_item_kind(),
                Ok(ItemKind::Timer | ItemKind::FrameAnimation | ItemKind::GameClock)
            )
        }) {
            let register = timer_member(element_key(timer)?, "register");
            effects.extend(quote! { #registrations.timers.extend(self.#register()); });
        }
        for effect in element_children(element)
            .filter(|child| child.require_item_kind() == Ok(ItemKind::SoundEffect))
        {
            let slot = media_slot(element_key(effect)?);
            let file = xrack_resources::visual::runtime_asset_source_file(effect, self.entry_file);
            let file = file.as_ref();
            let source =
                self.binding_value_or(effect, "source", quote!(::std::string::String::new()))?;
            let volume = self.binding_value_or(effect, "volume", quote!(1.0_f64))?;
            let muted = self.binding_value_or(effect, "muted", quote!(false))?;
            let cutoff = effect
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::LOW_PASS_CUTOFF))
                .map(|binding| {
                    let value = self.visual_value(binding, &self.visuals)?;
                    Ok::<_, String>(quote!(.with_sound_low_pass(#value)))
                })
                .transpose()?;
            let loops = effect
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::LOOPS))
                .map(|binding| {
                    let value = self.visual_value(binding, &self.visuals)?;
                    Ok::<_, String>(quote!(.with_sound_loops(#value)))
                })
                .transpose()?;
            let spatial = effect
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::SPATIAL))
                .map(|binding| {
                    let enabled = self.visual_value(binding, &self.visuals)?;
                    let mut fields = Vec::new();
                    for (name, _) in xrack_syntax::builtins::SOUND_SPATIAL_FIELDS {
                        if let Some(binding) = effect
                            .children_of(OperationKind::Bind)
                            .find(|binding| binding.attribute("name") == Some(*name))
                        {
                            let field = ident(name);
                            let value = self.visual_value(binding, &self.visuals)?;
                            let value = match *name {
                                "distance-model" => {
                                    quote!(::xrack_runtime::SoundDistanceModel::named(&(#value)))
                                }
                                "spatial-mode" => {
                                    quote!(::xrack_runtime::SoundSpatialMode::named(&(#value)))
                                }
                                _ => value,
                            };
                            fields.push(quote!(#field: #value,));
                        }
                    }
                    Ok::<_, String>(quote!(.with_sound_spatial((#enabled).then(|| {
                        ::xrack_runtime::SoundSpatial {
                            #(#fields)*
                            ..::core::default::Default::default()
                        }.stereo_gains()
                    }))))
                })
                .transpose()?;
            effects.extend(quote! {
                #registrations.sound_effects.push(
                    self.__state.#slot.sound_effect(#file, &#source, #volume, #muted)#loops #spatial #cutoff
                );
            });
        }
        for dialog in element_children(element).filter(|child| native_dialog(*child)) {
            let register = native_dialog_member(element_key(dialog)?, "register");
            effects.extend(quote!(#registrations.native_dialogs.extend(self.#register());));
        }
        if kind == Some(ItemKind::Expander) {
            out.extend(quote! { if !#name.expander_collapsed() { #effects } });
        } else {
            out.extend(effects);
        }
        if has_window_registrations {
            out.extend(quote!(#name.set_window_registrations(#registrations);));
        }
        if kind == Some(ItemKind::StandardButton) {
            out.extend(quote! {
                #name.properties.entry("kind").or_insert(::xrack_runtime::StandardButtonKind::Ok.into());
            });
        }
        if let Some((property, ty)) = popup_value {
            let popup = picker_field(element_key(element)?);
            let value = self.control_value(element, property, ty)?;
            let populate = if element.require_item_kind() == Ok(ItemKind::ColorPickerPopup) {
                format_ident!("populate_editor")
            } else {
                format_ident!("populate")
            };
            out.extend(quote! { self.__state.#popup.#populate(&mut #name, || #value); });
            return Ok(name);
        }
        if kind == Some(ItemKind::TimePicker) {
            out.extend(quote! {
                let time = #name.time("time").unwrap_or_default();
                ::xrack_runtime::TimePickerOptions::from_node(&#name).populate(&mut #name, time);
            });
            return Ok(name);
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
        if has_list_visibility(element) {
            let model = visible_list_model(element_key(element)?);
            let projected = self
                .project_row_heights(element, &name, &quote!(&*__xr_view_model), None)?
                .map(|value| quote!(#name.row_heights = #value;));
            let sections =
                self.project_list_sections(element, &name, &quote!(&*__xr_view_model))?;
            let search = self.list_text_search(element, &name, &quote!(&*__xr_view_model))?;
            out.extend(quote! {
                let __xr_view_model = ::std::rc::Rc::new(self.#model());
                #name.list = Some(::xrack_runtime::ListMetrics {
                    row_count: ::xrack_runtime::ListModel::row_count(&*__xr_view_model), first_row: 0,
                });
                #name.standard_list_stamp = Some(__xr_view_model.positions().stamp());
                if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("drag-auto-scroll", false) {
                    #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(__xr_view_model.clone())));
                }
                #projected
                #sections
                #search
            });
            return self.render_view_empty_state(
                element,
                scope,
                out,
                next,
                name,
                Some(&quote!(&*__xr_view_model)),
            );
        }
        if kind == Some(ItemKind::StandardListView) {
            let model = if let Some(binding) = model_binding(element) {
                let model = self.visual_value(binding, scope)?;
                let projected = self
                    .project_row_heights(element, &name, &quote!(&__xr_model), None)?
                    .map(|value| quote!(#name.row_heights = #value;));
                let sections = self.project_list_sections(element, &name, &quote!(&__xr_model))?;
                let search = self.list_text_search(element, &name, &quote!(&__xr_model))?;
                out.extend(quote! {
                    let __xr_model = #model;
                    #name.list = Some(::xrack_runtime::ListMetrics {
                        row_count: ::xrack_runtime::ListModel::row_count(&__xr_model), first_row: 0,
                    });
                    #name.standard_list_stamp = Some(::xrack_runtime::ListModel::structure_stamp(&__xr_model));
                    #projected
                    #sections
                    #search
                    if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("drag-auto-scroll", false) {
                        #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(::std::rc::Rc::new(__xr_model.clone()))));
                    }
                });
                Some(quote!(&__xr_model))
            } else {
                out.extend(quote! { #name.list = Some(::xrack_runtime::ListMetrics::default()); });
                None
            };
            return self.render_view_empty_state(element, scope, out, next, name, model.as_ref());
        }
        if kind == Some(ItemKind::StandardTableView) {
            let key = element_key(element)?;
            let rows = table_rows_model_method(key);
            out.extend(quote! {
                let __xr_table_model = ::std::rc::Rc::new(self.#rows());
                if __xr_table_model.positions().projected() {
                    #name.set_property("movable-rows", ::xrack_runtime::Value::Bool(false));
                }
                #name.list = Some(::xrack_runtime::ListMetrics {
                    row_count: ::xrack_runtime::ListModel::row_count(&*__xr_table_model), first_row: 0,
                });
                #name.standard_list_stamp = Some(__xr_table_model.positions().stamp());
                if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("movable-rows", false) {
                    #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(__xr_table_model.clone())));
                }
                #name.set_property("__standard-table", ::xrack_runtime::Value::Bool(true));
                #name.properties.entry("follow-current").or_insert(::xrack_runtime::Value::Bool(true));
            });
            self.render_table_header(
                element,
                scope,
                out,
                next,
                &name,
                &quote!(&*__xr_table_model),
            )?;
            return self.render_view_empty_state(element, scope, out, next, name, None);
        }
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
                    .project_row_heights(element, &name, &tree_model, Some(&quote!(&tree)))?
                    .map(|value| quote!(#name.row_heights = #value;));
                out.extend(quote! {
                    let (tree, __xr_tree_model) = #tree;
                    #projected
                    self.__state.#state.populate_scene(&mut #name, tree);
                });
                return self.render_view_empty_state(element, scope, out, next, name, None);
            }
            if kind == Some(ItemKind::TableView) {
                let rows = self.table_rows_model(element)?;
                out.extend(quote! {
                    let __xr_view_model = ::std::rc::Rc::new(#rows);
                    if __xr_view_model.positions().projected() {
                        #name.set_property("movable-rows", ::xrack_runtime::Value::Bool(false));
                    }
                    #name.list = Some(::xrack_runtime::ListMetrics {
                        row_count: ::xrack_runtime::ListModel::row_count(&*__xr_view_model), first_row: 0,
                    });
                    #name.standard_list_stamp = Some(__xr_view_model.positions().stamp());
                    if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("movable-rows", false) {
                        #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(__xr_view_model.clone())));
                    }
                });
                self.render_table_header(
                    element,
                    scope,
                    out,
                    next,
                    &name,
                    &quote!(&*__xr_view_model),
                )?;
                return self.render_view_empty_state(element, scope, out, next, name, None);
            }
            out.extend(quote! {
                let __xr_view_model = #receiver.#field.resolve_model(|| #model);
                #name.list = Some(::xrack_runtime::ListMetrics {
                    row_count: ::xrack_runtime::ListModel::row_count(&*__xr_view_model), first_row: 0,
                });
                #name.standard_list_stamp = Some(::xrack_runtime::ListModel::structure_stamp(&*__xr_view_model));
                if #source_scroll || #name.boolean("preserve-scroll-anchor", false) || #name.boolean("drag-auto-scroll", false) {
                    #name.set_row_locator(Some(::xrack_runtime::ListRowLocator::new(__xr_view_model.clone())));
                }
            });
            if let Some(projected) =
                self.project_row_heights(element, &name, &quote!(&*__xr_view_model), None)?
            {
                out.extend(quote!(#name.row_heights = #projected;));
            }
            out.extend(self.project_list_sections(element, &name, &quote!(&*__xr_view_model))?);
            out.extend(self.list_text_search(element, &name, &quote!(&*__xr_view_model))?);
            return self.render_view_empty_state(
                element,
                scope,
                out,
                next,
                name,
                Some(&quote!(&*__xr_view_model)),
            );
        }
        let mut content = TokenStream::new();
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
                        child,
                        repeat,
                        scope,
                        &name,
                        &mut content,
                        next,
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
                self.render_element(
                    child,
                    scope,
                    &mut content,
                    next,
                    RenderContent::Active(active),
                )?
            } else if matches!(kind, Some(ItemKind::SwipeView | ItemKind::StackView)) {
                let mount = format_ident!("{name}_mount_{index}");
                swipe_mounts.extend(quote!(#index => #mount(page),));
                self.render_element(
                    child,
                    scope,
                    &mut content,
                    next,
                    RenderContent::Deferred(mount),
                )?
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
                self.render(child, scope, &mut content, next)?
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
            let key = element_key(element)?;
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
                out.extend(scene_plan::grid_declaration(&name, grid));
            }
            if let Some(order) = plan.paint_order {
                if order.is_empty() {
                    out.extend(quote!(#name.set_natural_paint_order();));
                } else {
                    out.extend(quote!(#name.set_static_paint_order(&[#(#order),*]);));
                }
            }
        }
        Ok(name)
    }
}
