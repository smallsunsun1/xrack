use super::*;
use xrack_syntax::item_schema::BindingPlan as Plan;
use xrack_syntax::property::PropertyId as Prop;

mod bindings;
mod content;
mod properties;
mod registrations;
use bindings::DeferredBindings;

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
        if include_children
            && let Some(index) = element.render_slot
            && let Some(slot) = self.0.render_slots.get(index)
        {
            return slot.try_get(|| {
                self.render_element_or_repeat(element, true)
                    .map(Node::into_shared)
            });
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

        self.install_node_inputs(element, &mut node)?;
        let action_enabled = element
            .action
            .as_deref()
            .map(|action| self.present_action(action, &mut node))
            .transpose()?;
        let reads = element
            .render_plan
            .filter(|plan| {
                plan.local() != 0 && plan.local() & xrack_runtime::RenderPlan::STRUCTURE == 0
            })
            .map(|_| xrack_runtime::RenderReadScope::begin());
        let mut pending = self.evaluate_bindings(element, &mut node, is_instance)?;
        self.apply_control_properties(element, &mut node, picker_value)?;
        self.apply_state_properties(element, &mut node, is_instance)?;
        if let Some(reads) = reads {
            reads.finish(&mut node);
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
        self.register_window_content(element, &mut node, &mut pending)?;
        if node.expander_collapsed()
            || self.populate_special_content(
                element,
                &mut node,
                include_children,
                picker_value.is_some(),
            )?
        {
            return Ok(node);
        }
        self.populate_element_children(element, &mut node, include_children)?;
        self.connect_scene_events(element, &mut node);
        self.finish_element_content(element, &mut node, include_children, include_plan, pending)?;
        if node.kind == ItemKind::CustomItem
            && (element.key == "root"
                || matches!(element.visual, Visual::Builtin(ItemKind::CustomItem)))
        {
            self.connect_widget(&element.key, &mut node)?;
        }
        Ok(node)
    }

    // Preserve the provider's type names across import aliases. Resolve each
    // field against its actual declaration, including nested records.
    fn widget_value(&self, ty: &ValueType, value: Value, exporting: bool) -> Option<Value> {
        if let ValueType::RecordList(name) = ty {
            let Value::RecordList(list) = value else {
                return None;
            };
            let schema = self.program().records.get(name.as_ref())?;
            let declared = schema.declaration_name.as_deref().unwrap_or(name);
            let (source, target) = if exporting {
                (name.as_ref(), declared)
            } else {
                (declared, name.as_ref())
            };
            if list.name() != source {
                return None;
            }
            let elem = ValueType::Record(name.clone());
            let rows = list
                .model()
                .snapshot_field()
                .into_iter()
                .map(|r| {
                    let Value::Record(v) = self.widget_value(&elem, Value::Record(r), exporting)?
                    else {
                        return None;
                    };
                    Some(v)
                })
                .collect::<Option<Vec<_>>>()?;
            return Some(Value::RecordList(xrack_runtime::RecordList::new(
                target, rows,
            )));
        }
        let ValueType::Record(name) = ty else {
            return Some(value);
        };
        let Value::Record(record) = value else {
            return None;
        };
        let schema = self.program().records.get(name.as_ref())?;
        let declared = schema.declaration_name.as_deref().unwrap_or(name);
        let (source, target) = if exporting {
            (name.as_ref(), declared)
        } else {
            (declared, name.as_ref())
        };
        if record.name() != source {
            return None;
        }
        let mut fields = BTreeMap::new();
        for (key, field) in record.fields() {
            let ty = schema.fields.iter().find(|f| f.name == key).or_else(|| {
                schema
                    .variants
                    .iter()
                    .flat_map(|v| v.fields.iter())
                    .find(|f| f.name == key)
            })?;
            fields.insert(
                key.to_owned(),
                self.widget_value(&ty.ty, field.clone(), exporting)?,
            );
        }
        Some(Value::Record(xrack_runtime::RecordValue::new(
            target, fields,
        )))
    }

    fn connect_widget(&self, key: &str, node: &mut Node) -> Result<()> {
        let Some(fields) = node.widget_fields() else {
            return Ok(());
        };
        let mut inputs = BTreeMap::new();
        for &name in fields {
            let member = Member::new(&key, name);
            if let Some(p) = self
                .definition()
                .properties
                .get(&member)
                .filter(|p| p.item_input)
            {
                let value = self
                    .widget_value(&p.ty, self.read(&member)?, true)
                    .ok_or_else(|| Error::Evaluation(format!("invalid widget field {name}")))?;
                inputs.insert(name.to_owned(), value);
            }
        }
        let key = key.to_owned();
        let owner = self.as_weak();
        node.bind_widget(inputs, move |request| {
            let Some(ui) = owner.upgrade() else {
                return false;
            };
            match request {
                xrack_runtime::WidgetRequest::Write(name, value) => ui
                    .definition()
                    .properties
                    .get(&Member::new(&key, name))
                    .filter(|p| p.item_writable)
                    .and_then(|p| ui.widget_value(&p.ty, value, false))
                    .is_some_and(|v| ui.write(&Member::new(&key, name), v).is_ok()),
                xrack_runtime::WidgetRequest::Emit(name, args) => {
                    let Some(callback) = ui.definition().callbacks.get(&Member::new(&key, name))
                    else {
                        return false;
                    };
                    if callback.private
                        || !callback.signal
                        || callback.parameters.len() != args.len()
                    {
                        return false;
                    }
                    callback
                        .parameters
                        .iter()
                        .zip(args)
                        .map(|(ty, value)| ui.widget_value(ty, value.clone(), false))
                        .collect::<Option<Vec<_>>>()
                        .is_some_and(|args| ui.call(&Member::new(&key, name), args).is_ok())
                }
            }
        });
        Ok(())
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
