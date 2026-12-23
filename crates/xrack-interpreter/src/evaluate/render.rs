use super::*;
use xrack_syntax::item_schema::BindingPlan as Plan;
use xrack_syntax::property::PropertyId as Prop;

impl Instance {
    pub(crate) fn render_template(
        &self,
        template: &Element,
        columns: &xrack_runtime::TableColumnWindow,
    ) -> Result<Node> {
        if matches!(template.visual, Visual::Builtin(ItemKind::TableRow)) {
            self.0
                .table_columns
                .get_or_init(Default::default)
                .set_if_changed(columns.clone());
        }
        if template
            .repeat
            .as_ref()
            .is_some_and(|repeat| !repeat.uses_row_identity || repeat.scene_cache.is_some())
        {
            return self.render_element(template);
        }
        self.0
            .scene
            .try_get(|| self.render_element(template).map(Rc::new))
            .map(|node| node.as_ref().clone())
    }

    pub(crate) fn split_state(&self, key: &str) -> Rc<xrack_runtime::SplitState> {
        self.0
            .splits
            .borrow_mut()
            .entry(key.to_owned())
            .or_default()
            .clone()
    }

    pub(crate) fn render_split_handle(
        &self,
        template: &Element,
        input: xrack_runtime::SplitHandleInput,
    ) -> Result<Node> {
        let previous = self.0.split_input.replace(Some(input));
        let result = self.render_element(template);
        self.0.split_input.set(previous);
        result
    }

    pub(crate) fn render_section_header(
        &self,
        template: &Element,
        input: xrack_runtime::ListSectionInput,
    ) -> Result<Node> {
        let previous = self.0.section_input.replace(Some(input));
        let result = self.render_element(template);
        self.0.section_input.replace(previous);
        result
    }

    pub(crate) fn stack_state(&self, element: &Element) -> Rc<xrack_runtime::StackState> {
        self.0
            .stacks
            .borrow_mut()
            .entry(element.key.clone())
            .or_default()
            .clone()
    }

    pub(crate) fn calendar_state(&self, element: &Element) -> Rc<calendar::State> {
        self.0
            .calendars
            .borrow_mut()
            .entry(element.key.clone())
            .or_insert_with(|| {
                Rc::new(match element.visual {
                    Visual::Builtin(ItemKind::MonthGrid) => {
                        calendar::State::Cells(Default::default())
                    }
                    Visual::Builtin(ItemKind::Tumbler | ItemKind::PathView) => {
                        calendar::State::Tumbler(Default::default())
                    }
                    _ => unreachable!("calendar control"),
                })
            })
            .clone()
    }

    pub(crate) fn picker_state(&self, element: &Element) -> Rc<picker::State> {
        self.0
            .pickers
            .borrow_mut()
            .entry(element.key.clone())
            .or_insert_with(|| Rc::new(picker::State::new(element)))
            .clone()
    }

    pub(crate) fn render_calendar_cell(
        &self,
        template: &Element,
        cell: xrack_runtime::CalendarCell,
    ) -> Result<Node> {
        let previous = self.0.calendar_input.replace(Some(cell));
        let result = self.render_element(template);
        self.0.calendar_input.set(previous);
        result
    }

    fn register_timers(
        &self,
        element: &Element,
        node: &mut Node,
        timers: &mut Vec<xrack_runtime::TimerRegistration>,
    ) -> Result<()> {
        for timer in &element.timers {
            timers.extend(self.timer_registration(timer)?);
        }
        for object in &element.objects {
            if let Some(child) = self.children().get(&object.key) {
                child.observe_component(node)?;
                child.register_timers(&child.definition().root, node, timers)?;
            }
        }
        Ok(())
    }

    pub(crate) fn render_element(&self, element: &Element) -> Result<Node> {
        self.render_element_with_content(element, true)
    }

    fn render_element_with_content(
        &self,
        element: &Element,
        include_children: bool,
    ) -> Result<Node> {
        if include_children && let Some(cache) = &element.static_subtree {
            return cache
                .get_or_init(|| {
                    self.render_element_or_repeat(element, true)
                        .map(|mut node| {
                            node.clear_item_mounts();
                            node.into_shared()
                        })
                })
                .clone();
        }
        self.render_element_or_repeat(element, include_children)
    }

    fn render_element_or_repeat(&self, element: &Element, include_children: bool) -> Result<Node> {
        if let Some(repeat) = &element.repeat
            && !self.in_row(element)
        {
            if repeat.empty {
                return Ok(Node::hidden());
            }
            if let Some(count) = repeat.static_count {
                let mut template = self.render_element_body(element, include_children, None)?;
                template.clear_item_mounts();
                return Ok(xrack_runtime::static_repeat_scene(
                    template,
                    count,
                    repeat.positioned,
                ));
            }
            if let Some((owner, candidate)) = &repeat.loader {
                let slot = self.loader_slot(owner);
                let mode = self.int_argument(&repeat.model, &[])?;
                if mode <= 0 {
                    slot.clear(*candidate);
                    return Ok(Node::hidden());
                }
                return slot.try_render::<RepeatState, _>(
                    *candidate,
                    mode == 2,
                    |state| state.prepare_loader(self, element),
                    |state| {
                        Ok(xrack_runtime::loader_candidate_scene(state.render(
                            self,
                            element,
                            0..1,
                        )?))
                    },
                    evaluation,
                );
            }
            if !repeat.uses_row_identity {
                return self
                    .repeat_state(element)
                    .render_inline(self, element, repeat.positioned);
            }
            let children = self.repeat_state(element).render(self, element, 0..4096)?;
            return Ok(xrack_runtime::repeat_scene(children, repeat.positioned));
        }
        self.render_element_body(element, include_children, None)
    }

    fn render_element_body(
        &self,
        element: &Element,
        include_children: bool,
        deferred_selection: Option<&mut Option<i64>>,
    ) -> Result<Node> {
        let include_plan = include_children || deferred_selection.is_some();
        let is_instance = matches!(element.visual, Visual::Instance { .. });
        let picker_value = picker::property(element);
        let hidden = element.conditions.iter().try_fold(
            element.static_hidden,
            |hidden, guard| -> Result<bool> {
                Ok(hidden || self.evaluate(guard, &[])? == Value::Bool(false))
            },
        )?;
        if hidden {
            if picker_value.is_some()
                && let Some(state) = self.0.pickers.borrow().get(&element.key)
            {
                state.close();
            }
            return Ok(Node::hidden());
        }
        let mut placement_cache = None;
        let mut node = match element.visual {
            Visual::Builtin(kind) => {
                let (kind, application_window) = xrack_resources::visual::scene_element(kind);
                let mut node = Node::new(kind, None);
                node.application_window = application_window;
                node
            }
            Visual::Instance { .. } => {
                let child = &self.children()[&element.key];
                // Observe the child's scene even when its placement can be reused.
                let source = child.render_scene()?;
                if element.fixed_instance_placement
                    && include_children
                    && deferred_selection.is_none()
                    && self.0.row.is_none()
                {
                    let cache = &child.0.placed_scene;
                    if let Some(placed) = cache
                        .borrow()
                        .as_ref()
                        .filter(|placed| placed.source.as_ptr() == Rc::as_ptr(&source))
                    {
                        return Ok(placed.node.clone());
                    }
                    placement_cache = Some((cache, Rc::downgrade(&source)));
                }
                let mut node = source.as_ref().clone();
                if element
                    .repeat
                    .as_ref()
                    .is_some_and(|repeat| repeat.item == "_")
                {
                    node.set_loader_mount(child.0.binding_lifetime.loader_mount().clone());
                }
                node
            }
        };
        if !element.id.is_empty() || node.element_id().is_some() {
            node.set_owned_id((!element.id.is_empty()).then(|| element.id.clone()));
        }
        if let Some(source) = &element.action_source {
            node.set_action_source(source.clone());
        }
        if (node.kind.is_spatial() || node.kind == ItemKind::SceneView3D)
            && let Some((file, line, column)) = &element.spatial_editor_source
        {
            node.set_property("__xr-editor-file", Value::from(file.as_ref().to_owned()));
            node.set_property("__xr-editor-line", Value::Int(*line as i64));
            node.set_property("__xr-editor-column", Value::Int(*column as i64));
        }
        if self.0.row.as_ref().is_none_or(|row| row.mounted) {
            node.set_item_mount(self.0.binding_lifetime.item_mounts(), &element.key);
        }
        let selection = element
            .render_selector
            .map(|index| self.render_selection(index))
            .transpose()?;
        if let Some(deferred) = deferred_selection {
            *deferred = selection
                .as_ref()
                .and_then(|selection| selection.slot.get());
        }
        self.populate_layout_handles(element, &mut node)?;
        match element.visual {
            Visual::Builtin(ItemKind::TouchArea | ItemKind::CustomItem) => {
                node.set_pointer_handle(Some(self.pointer_handle(element)));
                if element.handlers.contains_key("hit-test") {
                    let weak = self.as_weak();
                    let key = element.key.clone();
                    node.set_pointer_hit_test(xrack_runtime::PointerHitTest::new(move |point| {
                        let Some(owner) = weak.upgrade() else {
                            return false;
                        };
                        let Some(handler) = owner
                            .definition()
                            .root
                            .find_key(&key)
                            .and_then(|element| element.handlers.get("hit-test"))
                        else {
                            return false;
                        };
                        matches!(
                            owner.execute(handler, &[Value::Point2D(point)]),
                            Ok(Some(Value::Bool(true)))
                        )
                    }));
                }
                node.scroll_event_handler = node.kind == ItemKind::CustomItem
                    || element.handlers.contains_key("scroll-event");
                if node.kind == ItemKind::CustomItem {
                    node.key_handlers = xrack_runtime::KeyPhase::Pressed.mask()
                        | xrack_runtime::KeyPhase::Released.mask();
                    node.observe_custom_item_updates();
                }
            }
            Visual::Builtin(ItemKind::HoverHandler) => {
                node.set_hover_handle(Some(self.hover_handle(element)))
            }
            Visual::Builtin(ItemKind::SwipeGestureHandler) => {
                node.set_swipe_handle(Some(self.0.gestures.swipe(&element.key)));
            }
            Visual::Builtin(ItemKind::ScaleRotateGestureHandler) => {
                node.set_scale_rotate_handle(Some(self.0.gestures.scale_rotate(&element.key)));
            }
            _ => {}
        }
        if matches!(element.visual, Visual::Builtin(_))
            && element.handlers.contains_key("press-and-hold")
        {
            node.press_and_hold_handler = true;
        }
        if let Some(handle) = self.0.focus.get(&element.key) {
            node.set_focus_handle(handle);
        }
        if let Some(handle) = self.0.button_presses.get(&element.key) {
            node.set_button_press_handle(Some(handle.clone()));
        }
        if let Some(handle) = self.0.combo_popups.get(&element.key) {
            node.set_combo_popup_handle(Some(handle.clone()));
        }
        if let Some(handle) = self.0.range_positions.get(&element.key) {
            node.set_range_position_handle(Some(handle.clone()));
        }
        if let Some(target) = &element.initial_focus {
            node.set_initial_focus(&self.focus_handle(target)?);
        }
        if matches!(
            element.visual,
            Visual::Builtin(ItemKind::FocusScope | ItemKind::CustomItem)
        ) {
            node.key_handlers |= xrack_runtime::KeyPhase::ALL
                .iter()
                .filter(|phase| element.handlers.contains_key(phase.handler()))
                .fold(0, |mask, phase| mask | phase.mask());
        }
        if element.delegate {
            node.set_property("__item-delegate", Value::Bool(true));
        }
        let action_enabled = element
            .action
            .as_deref()
            .map(|action| self.present_action(action, &mut node))
            .transpose()?;
        let mut follow_authored_model = false;
        let mut canvas_commands = None;
        let mut canvas_request_commands = None;
        let mut canvas_request_sources = None;
        let mut canvas_image_requests = None;
        node.apply_update_plan(element.update_plan);
        if let Some(literals) = &element.literal_properties {
            if node.properties.is_empty() {
                node.properties.clone_from(literals);
            } else {
                node.set_properties(literals.entries().map(|(key, value)| (key, value.clone())));
            }
        }
        for binding in &element.bindings {
            if binding.prepared_literal {
                continue;
            }
            let id = binding.id;
            let name = id.name();
            if xrack_syntax::builtins::item_text_submission_rule(node.kind, name)
                || element.state_bindings.contains_key(name)
                || element.control(name).is_some()
            {
                continue;
            }
            if binding.plan == Plan::Wheel {
                if let Some(items) = self.tumbler_items(element)? {
                    node.set_tumbler_items(items);
                }
                continue;
            }
            xrack_runtime::update_profile::visual_binding(&element.id, name);
            let value = self.evaluate(&binding.expression, &[])?;
            match binding.plan {
                Plan::Canvas => {
                    let Value::RecordList(commands) = value else {
                        return Err(evaluation("expected Canvas command model"));
                    };
                    match id {
                        Prop::CANVAS_COMMANDS => canvas_commands = Some(commands),
                        Prop::CANVAS_REQUEST_COMMANDS => canvas_request_commands = Some(commands),
                        Prop::CANVAS_REQUEST_SOURCES => canvas_request_sources = Some(commands),
                        _ => canvas_image_requests = Some(commands),
                    }
                }
                _ if is_instance => {
                    node.set_instance_layout_property(id, scene_value(value));
                }
                Plan::Combo => {
                    let Value::StringModel(model) = value else {
                        return Err(evaluation("expected a string ComboBox model"));
                    };
                    node.set_string_combo_model(model);
                }
                Plan::ModelList => {
                    let Value::RecordList(records) = value else {
                        return Err(evaluation("expected Model3D record list"));
                    };
                    let prepared =
                        xrack_runtime::scene3d::prepare_spatial_model_list(name, &records)
                            .ok_or_else(|| evaluation("unknown Model3D record-list property"))?;
                    node.set_property(id, prepared);
                }
                Plan::RandomInstances => {
                    let Value::Record(settings) = value else {
                        return Err(evaluation("expected Model3D random instance settings"));
                    };
                    let table = xrack_runtime::InstanceTable3D::from_random(
                        xrack_runtime::scene3d::SceneRandomInstances::from_record(&settings),
                    );
                    node.set_property(id, Value::InstanceTable3D(table));
                }
                Plan::Geometry => {
                    let Value::Record(record) = value else {
                        return Err(evaluation("expected Model3D geometry record"));
                    };
                    let fonts = self.program().fonts.as_ref().map_or(
                        xrack_runtime::scene3d::SceneTextFonts::System,
                        xrack_runtime::scene3d::SceneTextFonts::Loaded,
                    );
                    let geometry = xrack_runtime::scene3d::record_scene_geometry(
                        &record,
                        &xrack_runtime::scene3d::SceneMeshInputs::default(),
                        true,
                        fonts,
                    )
                    .and_then(xrack_runtime::scene3d::SceneGeometryInput::into_spatial);
                    node.set_property(id, Value::SpatialGeometry(geometry));
                }
                Plan::Material => {
                    let style = if id == Prop::MATERIAL {
                        Value::SpatialMaterial(self.program().material_style(&value).map(Arc::new))
                    } else {
                        let Value::Record(record) = value else {
                            return Err(evaluation("expected a material slots record"));
                        };
                        let assets = &self.program().scene_assets;
                        Value::SpatialMaterialSlots(
                            xrack_runtime::scene3d::SceneMaterialBinding::palette_from_record(
                                &record,
                                &|key| assets.textures.get(key).cloned(),
                                &|key| assets.material_shaders.get(key).cloned(),
                                &|key| assets.environments.get(key).cloned(),
                            )
                            .into(),
                        )
                    };
                    node.set_property(id, style);
                }
                Plan::SceneModel => {
                    let model = match value {
                        Value::RecordList(model) => {
                            follow_authored_model = true;
                            self.program().prepare_scene(&model, true)
                        }
                        Value::SceneObjects(scene) => scene,
                        _ => {
                            return Err(evaluation(
                                "expected scene object records or a prepared scene model",
                            ));
                        }
                    };
                    node.set_property(id, Value::SceneObjects(model));
                }
                Plan::Lights => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a scene light record list"));
                    };
                    node.set_property(
                        id,
                        Value::SceneLights(xrack_runtime::scene3d::record_lights(&model)),
                    );
                }
                Plan::Emitters => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a particle emitter record list"));
                    };
                    node.set_property(
                        id,
                        Value::SceneParticleEmitters(xrack_runtime::scene3d::record_particles(
                            &model,
                            &self.program().scene_projections,
                            |key| self.program().scene_assets.meshes.get(key).cloned(),
                            |key, scale| {
                                let program = self.program();
                                program
                                    .scene_projections
                                    .particle_surface(key, scale, |key| {
                                        program.scene_assets.meshes.get(key).cloned()
                                    })
                            },
                            |key, scale, shuffle| {
                                let program = self.program();
                                program.scene_projections.particle_points(
                                    key,
                                    scale,
                                    shuffle,
                                    |key| program.scene_assets.point_clouds.get(key).cloned(),
                                )
                            },
                            |key| {
                                let program = self.program();
                                program.scene_projections.particle_model(key, |key| {
                                    program.scene_assets.meshes.get(key).cloned()
                                })
                            },
                        )),
                    );
                }
                Plan::ParticleModels => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a particle instance model record list"));
                    };
                    node.set_property(
                        id,
                        Value::SceneParticleInstanceModels(
                            self.program()
                                .scene_projections
                                .record_particle_instance_models(&model),
                        ),
                    );
                }
                Plan::Affectors => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a particle affector record list"));
                    };
                    node.set_property(
                        id,
                        Value::SceneParticleAffectors(
                            xrack_runtime::scene3d::record_particle_affectors(
                                &model,
                                |key, scale| {
                                    let program = self.program();
                                    program
                                        .scene_projections
                                        .particle_surface(key, scale, |key| {
                                            program.scene_assets.meshes.get(key).cloned()
                                        })
                                },
                                |key, scale, shuffle| {
                                    let program = self.program();
                                    program.scene_projections.particle_points(
                                        key,
                                        scale,
                                        shuffle,
                                        |key| program.scene_assets.point_clouds.get(key).cloned(),
                                    )
                                },
                            ),
                        ),
                    );
                }
                Plan::PathPoints => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a path waypoint record list"));
                    };
                    node.set_property(
                        id,
                        Value::ScenePathPoints(
                            xrack_runtime::scene3d::ScenePathPoints::from_records(&model),
                        ),
                    );
                }
                Plan::SectionPlanes => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a section plane record list"));
                    };
                    node.set_property(
                        id,
                        Value::SceneSectionPlanes(Arc::new(
                            xrack_runtime::scene3d::SectionPlanes::from_records(&model),
                        )),
                    );
                }
                Plan::FogVolumes => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a fog volume record list"));
                    };
                    node.set_property(
                        id,
                        Value::SceneFogVolumes(xrack_runtime::scene3d::record_fog_volumes(&model)),
                    );
                }
                Plan::PreloadMeshes => {
                    let Value::StringModel(sources) = value else {
                        return Err(evaluation("expected a mesh source list"));
                    };
                    let program = self.program();
                    let meshes = program.scene_projections.preload_meshes(&sources, |key| {
                        program.scene_assets.meshes.get(key).cloned()
                    });
                    node.set_property(id, Value::ScenePreloadMeshes(meshes));
                }
                Plan::PreloadTextures => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a texture preload record list"));
                    };
                    node.set_property(
                        id,
                        Value::ScenePreloadTextures(
                            xrack_runtime::scene_effect::record_preload_textures(&model, &|key| {
                                self.program().scene_assets.textures.get(key).cloned()
                            }),
                        ),
                    );
                }
                Plan::RenderModels => {
                    let Value::Record(record) = value else {
                        return Err(evaluation("expected a viewport model selection record"));
                    };
                    node.set_property(
                        id,
                        Value::SceneRenderModels(
                            xrack_runtime::scene_effect::CaptureModels::from_view_record(&record),
                        ),
                    );
                }
                Plan::Captures => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a scene capture record list"));
                    };
                    node.set_property(
                        id,
                        Value::SceneCaptures(xrack_runtime::scene_effect::record_captures(
                            &model,
                            |key| self.program().scene_assets.textures.get(key).cloned(),
                            |key| {
                                self.program()
                                    .scene_assets
                                    .material_shaders
                                    .get(key)
                                    .cloned()
                            },
                            |key| self.program().scene_assets.environments.get(key).cloned(),
                        )),
                    );
                }
                Plan::Effects => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a 3D effect pass record list"));
                    };
                    node.set_property(
                        id,
                        Value::SceneEffects(xrack_runtime::scene_effect::record_passes(
                            &model,
                            |key| self.program().scene_assets.textures.get(key).cloned(),
                        )),
                    );
                }
                Plan::Reflections => {
                    let Value::RecordList(model) = value else {
                        return Err(evaluation("expected a reflection probe record list"));
                    };
                    let assets = &self.program().scene_assets;
                    let probes = xrack_runtime::scene3d::record_reflections(
                        &model,
                        |key| assets.environments.get(key).cloned(),
                        |key| assets.textures.get(key).cloned(),
                    );
                    node.set_property(id, Value::SceneReflections(probes));
                }
                Plan::Sky => {
                    let Value::Record(record) = value else {
                        return Err(evaluation("expected a sky record"));
                    };
                    let assets = &self.program().scene_assets;
                    let sky = xrack_runtime::scene3d::prepare_sky_record(
                        record,
                        |key| assets.sky_shaders.get(key).cloned(),
                        |record| match record.field("shader-textures") {
                            Some(Value::RecordList(inputs)) => {
                                xrack_runtime::scene_effect::record_buffer_inputs(
                                    inputs,
                                    xrack_runtime::material_shader::MAX_TEXTURES,
                                    &|key| assets.textures.get(key).cloned(),
                                )
                            }
                            _ => Vec::new(),
                        },
                    );
                    node.set_property(id, sky);
                }
                Plan::Environment => {
                    let Value::String(key) = value else {
                        return Err(evaluation("expected an environment key"));
                    };
                    let probe = self.program().scene_assets.environments.get(&key).cloned();
                    node.set_property(id, Value::SceneEnvironment(probe));
                }
                Plan::SkyboxTexture => {
                    let Value::String(key) = value else {
                        return Err(evaluation("expected a skybox texture key"));
                    };
                    let cube = self
                        .program()
                        .scene_assets
                        .textures
                        .get(&key)
                        .cloned()
                        .and_then(xrack_runtime::scene3d::TextureAsset3D::into_cubemap);
                    node.set_property(id, Value::SceneCubemap(cube));
                }
                Plan::Direct
                | Plan::Uniforms
                | Plan::Scissor
                | Plan::Settings
                | Plan::GameActions
                | Plan::PreloadModel => {
                    node.set_property(id, scene_value(value));
                }
                Plan::Wheel => unreachable!("wheel models are resolved before value evaluation"),
            }
            if let Some(path) = &binding.vector_path {
                node.set_loaded_vector_path(path.clone());
            }
        }
        for (&name, field) in &element.row_links {
            let value = self
                .read_row_field(field)?
                .ok_or_else(|| evaluation("row field no longer exists"))?;
            node.set_property(name, scene_value(value));
            if !element.delegate {
                let flag = if name == "text" {
                    "editable"
                } else {
                    "table-editor"
                };
                node.set_property(flag, true.into());
            }
        }
        for control in &element.controls {
            let name = control.name;
            if picker_value == Some(name) || node.properties.contains_key(name) {
                continue;
            }
            if let Some(value) = self.control_value(element, name)? {
                node.set_property(name, scene_value(value));
            }
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::StandardButton)) {
            node.properties
                .entry("kind")
                .or_insert(xrack_runtime::StandardButtonKind::Ok.into());
        }
        if let Some(combo) = &element.record_combo {
            self.render_combo(element, combo, &mut node)?;
        }
        if element.combo_option.is_some() {
            let renderer = self
                .0
                .combo_option_renderers
                .borrow_mut()
                .entry(element.key.clone())
                .or_insert_with(|| {
                    let owner = Rc::downgrade(&self.0);
                    let key = element.key.clone();
                    xrack_runtime::ComboOptionRenderer::new(move |input| {
                        let owner = owner.upgrade().map(Instance::from_state)?;
                        let combo = owner.definition().root.find_key(&key)?;
                        let template = combo.combo_option.as_deref()?;
                        let previous = owner.0.combo_option_input.replace(Some(input));
                        let result = owner.render_element(template);
                        owner.0.combo_option_input.replace(previous);
                        owner.capture_result(result)
                    })
                })
                .clone();
            node.set_combo_option_renderer(renderer);
        }
        for (&name, cases) in &element.state_bindings {
            let selected = self.rendered_state(cases[0].selector)?;
            let value = match node.action_state_override(name) {
                Some(value) => Some(value),
                None if self.caches_action_flag(element, name, cases) => {
                    self.cached_action_flag(element, name, cases)?
                }
                None => match cases.iter().find(|case| case.index == selected) {
                    Some(case) => Some(self.evaluate(&case.value, &[])?),
                    None => self.binding_value(element, name)?,
                },
            };
            if let Some(value) = value {
                if is_instance {
                    node.set_instance_layout_property(name, scene_value(value));
                } else {
                    node.set_property(name, scene_value(value));
                }
            }
        }
        for (&name, specs) in &element.state_timings {
            let case = self.rendered_state(specs[0].selector)?;
            let timing = |enter| {
                specs
                    .iter()
                    .find(|spec| spec.index == case && spec.enter == enter)
                    .map(|spec| self.animation(&spec.animation))
                    .transpose()
                    .map(Option::flatten)
            };
            node.set_state_timing(
                name,
                StateTiming {
                    case,
                    enter: timing(true)?,
                    exit: timing(false)?,
                },
            );
        }
        if is_instance {
            if let Some((cache, source)) = placement_cache {
                *cache.borrow_mut() = Some(PlacedScene {
                    source,
                    node: node.clone(),
                });
            }
            return Ok(node);
        }
        if let Some(enabled) = action_enabled {
            let enabled = enabled && node.boolean(Prop::ENABLED, true);
            node.set_property(Prop::ENABLED, enabled.into());
        }
        let canvas_notifications = element.handlers.contains_key("canvas-frame-result");
        let has_window_registrations = canvas_notifications
            || element.media_source_file.is_some()
            || matches!(element.visual, Visual::Builtin(ItemKind::AnimatedImage))
            || !element.sound_effects.is_empty()
            || !element.timers.is_empty()
            || !element.objects.is_empty()
            || !element.native_dialogs.is_empty();
        let mut registrations = xrack_runtime::WindowRegistrations::default();
        if canvas_notifications {
            let state = Rc::downgrade(&self.0);
            let key = element.key.clone();
            registrations.canvas =
                xrack_runtime::CanvasFrameRegistration::new(&node, move |result| {
                    let Some(state) = state.upgrade() else {
                        return false;
                    };
                    let owner = Instance(state, None);
                    let Some(handler) = owner
                        .definition()
                        .root
                        .find_key(&key)
                        .and_then(|element| element.handlers.get("canvas-frame-result"))
                    else {
                        return false;
                    };
                    let args = [
                        result.id.into(),
                        result.pixels.into(),
                        result.data_url.into(),
                        result.width.into(),
                        result.error.into(),
                        result.image.into(),
                    ];
                    owner.handle_result(owner.execute(handler, &args).map(|_| true))
                });
            if let Some(canvas) = &mut registrations.canvas
                && let Some(requests) = canvas_image_requests
            {
                for row in requests.model().snapshot() {
                    let (
                        Some(Value::Int(id)),
                        Some(Value::String(source)),
                        Some(Value::Int(width)),
                        Some(Value::Int(height)),
                    ) = (
                        row.field("id"),
                        row.field("source"),
                        row.field("width"),
                        row.field("height"),
                    )
                    else {
                        return Err(evaluation("invalid Canvas image request"));
                    };
                    canvas.add_image_request(xrack_runtime::CanvasImageRequest {
                        id: *id,
                        source: source.clone(),
                        size: [*width, *height],
                    });
                }
            }
            if xrack_runtime::CanvasFrameRegistration::needs_drawing(&node)
                && let Some(canvas) = &mut registrations.canvas
                && let Some(commands) = canvas_request_commands
            {
                canvas.set_drawing(&node, commands.model(), read_canvas_command);
            }
            if xrack_runtime::CanvasFrameRegistration::needs_drawing(&node)
                && let Some(canvas) = &mut registrations.canvas
                && let Some(sources) = canvas_request_sources
            {
                for row in sources.model().snapshot() {
                    let source = read_canvas_source(&row)
                        .ok_or_else(|| evaluation("invalid Canvas snapshot source"))?;
                    canvas.add_source(source, read_canvas_command);
                }
            }
        }
        if let Some(file) = &element.media_source_file {
            registrations.media = Some(self.media_slot(&element.key).populate(&mut node, file));
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::AnimatedImage)) {
            let state = Rc::downgrade(&self.0);
            let key = element.key.clone();
            registrations.image_playback =
                Some(self.playback_slot(&key).populate(&mut node, move || {
                    let Some(state) = state.upgrade() else {
                        return false;
                    };
                    let owner = Instance(state, None);
                    let Some(element) = owner.definition().root.find_key(&key) else {
                        return false;
                    };
                    element.handlers.get("finished").is_some_and(|handler| {
                        !handler.body.is_empty()
                            && owner.handle_result(owner.execute(handler, &[]).map(|_| true))
                    })
                }));
        }
        for &(name, ref spec) in &element.animations {
            if let Some(animation) = self.animation(spec)? {
                node.set_animation(name, animation);
            }
        }
        if node.expander_collapsed() {
            if has_window_registrations {
                node.set_window_registrations(registrations);
            }
            return Ok(node);
        }
        for effect in &element.sound_effects {
            let source = match self.binding_value(effect, "source")? {
                Some(Value::String(value)) => value,
                _ => String::new(),
            };
            let volume = match self.binding_value(effect, "volume")? {
                Some(Value::Float(value)) => value,
                _ => 1.0,
            };
            let muted = self.binding_value(effect, "muted")? == Some(Value::Bool(true));
            let loops = match self.binding_value(effect, "loops")? {
                Some(Value::Int(value)) => value,
                _ => 1,
            };
            let cutoff = match self.binding_value(effect, "low-pass-cutoff")? {
                Some(Value::Float(value)) => value,
                _ => 0.0,
            };
            let spatial = if self.binding_value(effect, "spatial")? == Some(Value::Bool(true)) {
                let mut settings = xrack_runtime::SoundSpatial::default();
                for (name, _) in xrack_syntax::builtins::SOUND_SPATIAL_FIELDS {
                    if let Some(value) = self.binding_value(effect, name)? {
                        settings.set_binding(name, value);
                    }
                }
                Some(settings.stereo_gains())
            } else {
                None
            };
            let file = effect.media_source_file.as_deref().unwrap_or_default();
            registrations.sound_effects.push(
                self.media_slot(&effect.key)
                    .sound_effect(file, &source, volume, muted)
                    .with_sound_loops(loops)
                    .with_sound_spatial(spatial)
                    .with_sound_low_pass(cutoff),
            );
        }
        self.register_timers(element, &mut node, &mut registrations.timers)?;
        for dialog in &element.native_dialogs {
            registrations
                .native_dialogs
                .extend(self.native_dialog_registration(dialog)?);
        }
        if has_window_registrations {
            node.set_window_registrations(registrations);
        }
        if element.is_list_view() {
            self.render_view(element, &mut node)?;
            if matches!(
                node.kind.behavior(),
                xrack_runtime::ControlBehavior::TableSelection
            ) && node.boolean("drag-select", false)
                && node.boolean(Prop::MULTI_SELECT, false)
            {
                for (index, kind) in xrack_syntax::builtins::TABLE_SELECTION_PARTS
                    .iter()
                    .enumerate()
                {
                    if let Some(part) = element.children.iter().find(
                        |child| matches!(child.visual, Visual::Builtin(name) if name == *kind),
                    ) {
                        node.set_table_selection_part(index, self.render_element(part)?);
                    }
                }
            }
            if include_children
                && node.list.is_some_and(|list| list.row_count == 0)
                && let Some(slot) = element.empty_state()
            {
                node.children.push(self.render_element(slot)?);
            }
            return Ok(node);
        }
        if picker_value.is_some() {
            node.properties
                .entry(Prop::OPEN)
                .or_insert(Value::Bool(false));
            self.populate_picker(element, &mut node)?;
            return Ok(node);
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::TimePicker)) {
            let time = node.time("time").unwrap_or_default();
            xrack_runtime::TimePickerOptions::from_node(&node).populate(&mut node, time);
            return Ok(node);
        }
        if xrack_runtime::is_window_overlay(node.kind) {
            node.properties
                .entry(Prop::OPEN)
                .or_insert(Value::Bool(false));
            if !node.is_visible() {
                return Ok(node);
            }
        }
        if node.kind == ItemKind::TableRow {
            let columns = self
                .0
                .table_columns
                .get_or_init(Default::default)
                .get(Default::default);
            node.children = columns
                .columns(element.children.len())
                .map(|index| {
                    let cell = &element.children[index];
                    let mut rendered = self.render_element(cell)?;
                    if cell.contains_delegate && rendered.is_visible() {
                        rendered
                            .properties
                            .insert("table-delegate-cell", true.into());
                    }
                    Ok(rendered)
                })
                .collect::<Result<_>>()?;
            node.table_column_window = columns;
            return Ok(node);
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::StackPage)) {
            node.set_property("__stack-route", element.id.to_string().into());
        }
        if element.stack_routes.is_some() {
            self.stack_state(element)
                .attach(&mut node, self.stack_snapshot_for(element)?);
        }
        let eligible_page = !matches!(
            node.kind,
            ItemKind::Tab | ItemKind::SwipePage | ItemKind::StackPage
        ) || node.boolean(Prop::VISIBLE, true)
            && node.boolean(Prop::ENABLED, true);
        if include_children
            && eligible_page
            && (!element.children.is_empty()
                || node.kind == ItemKind::DynamicContainer
                || node.kind == ItemKind::Loader && node.text(Prop::SOURCE_URL).is_some())
        {
            node.children.clear();
            self.render_children(element, &mut node)?;
        } else if matches!(element.visual, Visual::Builtin(ItemKind::RangeSlider)) {
            node.add_range_thumbs();
        }
        let events: Vec<_> = node
            .kind
            .declaration()
            .events
            .iter()
            .filter(|event| {
                event.route == xrack_syntax::item_schema::EventRoute::Spatial
                    && element.handlers.contains_key(event.name)
            })
            .map(|event| event.name)
            .collect();
        if !events.is_empty() {
            let owner = self.as_weak();
            let key = element.key.clone();
            use xrack_runtime::scene3d::PhysicsEventData;
            node.listen_for_physics_reports(&events, move |signal, body, data| {
                if let Some(owner) = owner.upgrade()
                    && let Some(element) = owner.definition().root.find_key(&key)
                {
                    let result = match data {
                        PhysicsEventData::BodyContacts(contacts) => owner.handler(
                            element,
                            signal,
                            &[
                                Value::Int(body),
                                Value::PhysicsContact3DList(contacts.into()),
                            ],
                        ),
                        PhysicsEventData::ShapeHit(hit) => owner.handler(
                            element,
                            signal,
                            &[
                                Value::Int(body),
                                Value::Point3D(hit.position),
                                Value::Vector3D(hit.impulse),
                                Value::Vector3D(hit.normal),
                            ],
                        ),
                        PhysicsEventData::None => {
                            owner.handler(element, signal, &[Value::Int(body)])
                        }
                    };
                    owner.capture_result(result);
                }
            });
        }
        if node.kind == ItemKind::Area2D {
            if self.definition().area_2d_targets.contains(&element.key) {
                node.observe_area_2d_occupancy();
            }
            let events: Vec<_> = ItemKind::Area2D
                .declaration()
                .events
                .iter()
                .filter(|event| event.route == xrack_syntax::item_schema::EventRoute::Area)
                .map(|event| event.name)
                .filter(|event| element.handlers.contains_key(*event))
                .collect();
            if !events.is_empty() {
                let owner = self.as_weak();
                let key = element.key.clone();
                node.listen_for_area_2d_events(&events, move |signal, tag, handle, fraction| {
                    if let Some(owner) = owner.upgrade()
                        && let Some(element) = owner.definition().root.find_key(&key)
                    {
                        let event = signal.name();
                        let mut args = vec![tag.to_owned().into(), Value::Int(handle)];
                        if event == "area-crossed"
                            && element
                                .handlers
                                .get(event)
                                .is_some_and(|handler| handler.parameters.len() == 3)
                        {
                            args.push(Value::Float(fraction));
                        }
                        let result = owner.handler(element, event, &args);
                        owner.capture_result(result);
                    }
                });
            }
        }
        if node.kind.is_particle_system_member() {
            let program = self.program();
            node.prepare_particle_item(
                &program.scene_projections,
                |key| program.scene_assets.meshes.get(key).cloned(),
                |key| program.scene_assets.point_clouds.get(key).cloned(),
            );
        }
        if node.kind == ItemKind::SceneView3D {
            let assets = &self.program().scene_assets;
            node.apply_scene_environment_settings(
                |key| assets.environments.get(key).cloned(),
                |key| assets.textures.get(key).cloned(),
            );
            node.prepare_spatial_view(
                follow_authored_model,
                |key| assets.meshes.get(key).cloned(),
                (
                    |key| assets.environments.get(key).cloned(),
                    |key| assets.textures.get(key).cloned(),
                ),
            );
        }
        if let Some(split) = &element.split {
            self.populate_split(element, split, &mut node)?;
        }
        if let Some(template) = &element.day_cell
            && node.is_visible()
        {
            self.populate_calendar_cells(element, template, &mut node)?;
        }
        if include_children && let Some(commands) = canvas_commands {
            xrack_runtime::append_canvas_commands(&mut node, commands.model(), read_canvas_command);
        }
        if include_plan {
            if let Some(grid) = &element.grid_plan {
                node.set_shared_grid(grid.clone());
            }
            if let Some(order) = &element.paint_plan {
                node.set_shared_paint_order(order.clone());
            }
        }
        Ok(node)
    }

    fn render_swipe_pages(&self, element: &Element, node: &mut Node) -> Result<()> {
        let mut selections = Vec::with_capacity(element.children.len());
        for page in &element.children {
            let mut selected = None;
            node.children
                .push(self.render_element_body(page, false, Some(&mut selected))?);
            selections.push(selected);
        }
        node.try_mount_swipe_pages(|index, node| {
            let page = &element.children[index];
            let _selection = page
                .render_selector
                .zip(selections[index])
                .map(|(selector, selected)| self.scoped_selection(selector, selected));
            self.render_children(page, node)
        })
    }

    fn render_children(&self, element: &Element, node: &mut Node) -> Result<()> {
        if node.kind == ItemKind::DynamicContainer {
            node.children
                .extend(self.dynamic_children(&element.key).render());
        }
        if node.kind == ItemKind::Loader
            && let Some(source) = node.text(Prop::SOURCE_URL)
        {
            let child = self.external_loader(&element.key).render(source);
            node.children.push(child);
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::RangeSlider)) {
            node.add_range_thumbs();
        }
        if node.kind == ItemKind::SwipeView {
            let handle = self
                .0
                .swipe_previews
                .borrow_mut()
                .entry(element.key.clone())
                .or_default()
                .clone();
            node.enable_swipe_preview(handle);
        }
        if matches!(
            node.kind,
            ItemKind::SwipeView | ItemKind::TabWidget | ItemKind::StackLayout
        ) && let Some(page) = element.children.first()
            && let Some(repeat) = &page.repeat
        {
            let state = self.repeat_state(page);
            return node.try_append_navigation_pages_with_preview(
                || state.row_model(self, repeat),
                |model, slot| self.describe_navigation_page(page, repeat, model, slot),
                |model, active| {
                    state.render_indices(
                        self,
                        page,
                        model,
                        active.into_iter().flatten(),
                        &Default::default(),
                    )
                },
            );
        }
        if matches!(node.kind, ItemKind::SwipeView | ItemKind::StackView) {
            return self.render_swipe_pages(element, node);
        }
        let options = matches!(node.kind, ItemKind::RadioGroup | ItemKind::TabBar);
        let radio_blocks = node.kind == ItemKind::RadioGroup
            && element.children.iter().any(|child| child.repeat.is_some());
        let active = match node.kind {
            ItemKind::TabWidget if node.text(Prop::CURRENT_VALUE).is_some() => {
                self.navigation_choice(element)?
            }
            ItemKind::TabWidget => usize::try_from(node.int(Prop::CURRENT_INDEX).unwrap_or(0)).ok(),
            _ => None,
        };
        for (index, child) in element.children.iter().enumerate() {
            if options && let Some(repeat) = child.live_option_repeat() {
                let state = self.repeat_state(child);
                node.try_append_group_options(
                    || state.row_model(self, repeat),
                    |model| {
                        state.render_indices(
                            self,
                            child,
                            model,
                            0..4096,
                            &xrack_runtime::TableColumnWindow::default(),
                        )
                    },
                )?;
                continue;
            }
            let page = node.kind == ItemKind::TabWidget;
            let child_node = if matches!(child.visual, Visual::Builtin(ItemKind::ComboPopup))
                && !child.children.is_empty()
            {
                let handle = &self.0.combo_popups[&element.key];
                let content = handle
                    .popup_open()
                    .then(|| self.render_element(child))
                    .transpose()?;
                handle.surface(content)
            } else if matches!(child.visual, Visual::Builtin(ItemKind::ComboContent))
                && xrack_runtime::combo_editable(node)
            {
                Node::hidden()
            } else {
                self.render_element_with_content(child, !page || Some(index) == active)?
            };
            if options && child.repeat.is_some() {
                node.children.extend(child_node.children.iter().cloned());
            } else {
                node.children.push(child_node);
            }
            if radio_blocks {
                node.record_radio_option_block();
            }
        }
        if node.kind == ItemKind::Loader && element.handlers.contains_key("unloaded") {
            self.loader_slot(&element.key).lifecycle.watch_loader(node);
        }
        if node.kind == ItemKind::RadioGroup {
            let selected = xrack_runtime::group_index(node);
            for (index, child) in node.children.iter_mut().enumerate() {
                child
                    .properties
                    .insert(Prop::CHECKED, (selected == Some(index)).into());
            }
        }
        Ok(())
    }
}
