use super::*;

impl Instance {
    pub(super) fn apply_control_properties(
        &self,
        element: &Element,
        node: &mut Node,
        picker_value: Option<&str>,
    ) -> Result<()> {
        for (&name, field) in &element.row_links {
            let value = self
                .read_row_field(field)?
                .ok_or_else(|| evaluation("row field no longer exists"))?;
            apply_input(node, name, value)?;
            if !element.delegate {
                let flag = if name == "text" {
                    "editable"
                } else {
                    "table-editor"
                };
                node.write_input(flag, true);
            }
        }
        for control in &element.controls {
            let name = control.name;
            if picker_value == Some(name) || node.properties.contains_key(name) {
                continue;
            }
            if let Some(value) = self.control_value(element, name)? {
                if name == "styled-content" {
                    let Value::StyledText(value) = value else {
                        return Err(evaluation("expected styled editor value"));
                    };
                    node.set_editable_styled_text(value);
                } else {
                    apply_input(node, name, value)?;
                }
            }
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::StandardButton)) {
            node.write_default_input("kind", || xrack_runtime::StandardButtonKind::Ok);
        }
        if let Some(combo) = &element.record_combo {
            self.render_combo(element, combo, node)?;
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
        Ok(())
    }

    pub(super) fn apply_state_properties(&self, element: &Element, node: &mut Node) -> Result<()> {
        for (&name, cases) in &element.state_bindings {
            let selected = self.rendered_state(cases[0].selector)?;
            let value = match Prop::parse(name) {
                Some(Prop::ENABLED) => node.action_enabled_override(),
                _ => None,
            };
            let value = match value {
                Some(value) => Some(Value::Bool(value)),
                None if self.caches_action_flag(element, name, cases) => {
                    self.cached_action_flag(element, name, cases)?
                }
                None => match cases.iter().find(|case| case.index == selected) {
                    Some(case) => Some(self.evaluate(&case.value, &[])?),
                    None => self.binding_value(element, name)?,
                },
            };
            if let Some(value) = value {
                apply_input(node, name, value)?;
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
        Ok(())
    }

    pub(super) fn install_node_inputs(&self, element: &Element, node: &mut Node) -> Result<()> {
        self.populate_layout_handles(element, node)?;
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
                node.set_scroll_event_handler(
                    node.kind == ItemKind::CustomItem
                        || element.handlers.contains_key("scroll-event"),
                );
                if node.kind == ItemKind::CustomItem {
                    node.set_key_handlers(
                        xrack_runtime::KeyPhase::Pressed.mask()
                            | xrack_runtime::KeyPhase::Released.mask(),
                    );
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
            node.set_press_and_hold_handler(true);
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
            node.add_key_handlers(
                xrack_runtime::KeyPhase::ALL
                    .iter()
                    .filter(|phase| element.handlers.contains_key(phase.handler()))
                    .fold(0, |mask, phase| mask | phase.mask()),
            );
        }
        if element.delegate {
            node.write_input("__item-delegate", true);
        }
        Ok(())
    }
}

fn apply_input(node: &mut Node, name: &'static str, value: Value) -> Result<()> {
    let id =
        Prop::parse(name).ok_or_else(|| evaluation(format!("unknown scene property {name}")))?;
    xrack_runtime::InputField::resolve(node.kind, id)
        .write(node, value)
        .map_err(|err| evaluation(err.to_string()))?;
    Ok(())
}
