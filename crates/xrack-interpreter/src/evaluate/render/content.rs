use super::*;

impl Instance {
    pub(super) fn populate_special_content(
        &self,
        element: &Element,
        node: &mut Node,
        include_children: bool,
        picker: bool,
    ) -> Result<bool> {
        if element.is_list_view() {
            self.render_view(element, node)?;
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
            return Ok(true);
        }
        if picker {
            node.properties
                .entry(Prop::OPEN)
                .or_insert(Value::Bool(false));
            self.populate_picker(element, node)?;
            return Ok(true);
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::TimePicker)) {
            let time = node.time("time").unwrap_or_default();
            xrack_runtime::TimePickerOptions::from_node(node).populate(node, time);
            return Ok(true);
        }
        if xrack_runtime::is_window_overlay(node.kind) {
            node.properties
                .entry(Prop::OPEN)
                .or_insert(Value::Bool(false));
            if !node.is_visible() {
                return Ok(true);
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
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) fn populate_element_children(
        &self,
        element: &Element,
        node: &mut Node,
        include_children: bool,
    ) -> Result<()> {
        if matches!(element.visual, Visual::Builtin(ItemKind::StackPage)) {
            node.set_property("__stack-route", element.id.to_string().into());
        }
        if element.stack_routes.is_some() {
            self.stack_state(element)
                .attach(node, self.stack_snapshot_for(element)?);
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
            self.render_children(element, node)?;
        } else if matches!(element.visual, Visual::Builtin(ItemKind::RangeSlider)) {
            node.add_range_thumbs();
        }
        Ok(())
    }

    pub(super) fn connect_scene_events(&self, element: &Element, node: &mut Node) {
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
    }
    pub(super) fn finish_element_content(
        &self,
        element: &Element,
        node: &mut Node,
        include_children: bool,
        include_plan: bool,
        pending: DeferredBindings,
    ) -> Result<()> {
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
                pending.follow_authored_model,
                |key| assets.meshes.get(key).cloned(),
                (
                    |key| assets.environments.get(key).cloned(),
                    |key| assets.textures.get(key).cloned(),
                ),
            );
        }
        if let Some(split) = &element.split {
            self.populate_split(element, split, node)?;
        }
        if let Some(template) = &element.day_cell
            && node.is_visible()
        {
            self.populate_calendar_cells(element, template, node)?;
        }
        if include_children && let Some(commands) = pending.canvas_commands {
            xrack_runtime::append_canvas_commands(node, commands.model(), read_canvas_command);
        }
        if include_plan {
            if let Some(grid) = &element.grid_plan {
                node.set_shared_grid(grid.clone());
            }
            if let Some(order) = &element.paint_plan {
                node.set_shared_paint_order(order.clone());
            }
            if element.layout_dependencies.is_some() {
                node.set_layout_dependencies(element.layout_dependencies);
            }
        }
        Ok(())
    }
}
