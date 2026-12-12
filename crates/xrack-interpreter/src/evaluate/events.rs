use super::*;

impl Instance {
    pub(super) fn route_typed_input(
        &self,
        scene: &Node,
        path: &[usize],
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let Some((owner, element, input)) = self.input_route_target(scene, path, input)? else {
            return Ok(false);
        };
        if !input.is_current() {
            return Ok(false);
        }
        match input.event() {
            RoutedEvent::Focus(event) => owner.focus_input(element, *event),
            RoutedEvent::Key(phase, event) => owner.handle_input_result(
                element,
                phase.handler(),
                Value::KeyEvent((*event).clone()),
            ),
            RoutedEvent::Wheel(event) => {
                let name = if matches!(
                    element.visual,
                    Visual::Builtin(ItemKind::TouchArea | ItemKind::CustomItem)
                ) {
                    "scroll-event"
                } else {
                    "wheel"
                };
                owner.handle_input_result(element, name, Value::WheelEvent(**event))
            }
            RoutedEvent::Pointer(event) => {
                owner.handler(element, "pointer-event", &[Value::PointerEvent(**event)])
            }
            RoutedEvent::Drag(event) => owner.drag_input(element, event),
            _ => Ok(false),
        }
    }

    fn handle_input_result(&self, element: &Element, event: &str, value: Value) -> Result<bool> {
        let Some(handler) = element.handlers.get(event) else {
            return Ok(false);
        };
        Ok(self.execute(handler, &[value], None)? == Some(Value::EventResult(EventResult::Accept)))
    }

    fn focus_input(&self, element: &Element, event: FocusEvent) -> Result<bool> {
        if matches!(event, FocusEvent::Lost(_)) && element.handlers.contains_key("editing-finished")
        {
            let handle = self.focus_handle(&element.key)?;
            if !handle.has_editor_changes() {
                return Ok(false);
            }
            let value = if matches!(element.visual, Visual::Builtin(ItemKind::ComboBox)) {
                if !self.visual_flag(element, "editable", false)? {
                    handle.discard_editor_changes();
                    return Ok(false);
                }
                Some(self.read_combo_state(
                    &Member::new(&element.key, "edit-text"),
                    &Value::String(String::new()),
                )?)
            } else {
                self.control_value(element, "text")?
            };
            let Some(Value::String(text)) = value else {
                return Ok(false);
            };
            if !handle.take_editor_changes(&text) {
                return Ok(false);
            }
            let acceptable = self.check_text_submission(element, &text)?;
            return self.handler(
                element,
                "editing-finished",
                &[text.into(), acceptable.into()],
            );
        }
        event.try_deliver(|handler, focused, reason| {
            let reason = Value::FocusReason(reason);
            if matches!(handler, xrack_runtime::FocusHandler::Within) {
                self.handler(element, handler.name(), &[Value::Bool(focused), reason])
            } else {
                self.handler(element, handler.name(), &[reason])
            }
        })
    }

    fn drag_input(&self, element: &Element, event: &DragEvent) -> Result<bool> {
        // A repeated template has no drag route of its own. A component
        // mounted in the row receives events through its own static paths.
        if self.row_template().is_some()
            || !matches!(element.visual, Visual::Builtin(kind) if kind == event.target_kind())
        {
            return Ok(false);
        }
        let (name, arguments) = event.notification();
        if let Some(handler) = element.handlers.get(name) {
            let args = match arguments {
                xrack_runtime::DragArguments::None => vec![],
                xrack_runtime::DragArguments::Action(action) => vec![action.into()],
                xrack_runtime::DragArguments::Data(data, action) => {
                    vec![data.to_owned().into(), action.into()]
                }
                xrack_runtime::DragArguments::Files(paths) => {
                    vec![Value::StringModel(paths.to_vec().into())]
                }
                xrack_runtime::DragArguments::Message(message) => vec![message.to_owned().into()],
                xrack_runtime::DragArguments::Position(x, y) => vec![x.into(), y.into()],
            };
            self.execute(handler, &args, None)?;
        }
        Ok(true)
    }

    pub(crate) fn handler(&self, element: &Element, event: &str, args: &[Value]) -> Result<bool> {
        if let Some(function) = element.handlers.get(event) {
            self.execute(function, args, None)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) fn dispatch_routed(
        &self,
        scene: &Node,
        path: &[usize],
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let RoutedEvent::Dispatch(event) = input.event() else {
            return Ok(false);
        };
        let Some((instance, element, input)) = self.input_route_target(scene, path, input)? else {
            return Ok(false);
        };
        if !input.is_current() {
            return Ok(false);
        }
        instance.dispatch_element(element, event, scene.at_path(path), Some(input))
    }

    pub(super) fn dispatch_named(&self, id: &str, event: &str) -> Result<bool> {
        if let Some((key, id)) = id.split_once('/') {
            return match self.children().get(key) {
                Some(instance) => instance.dispatch_named(id, event),
                None => Ok(false),
            };
        }
        let Some(element) = self.definition().root.named_dispatch_target(id, event) else {
            return Ok(false);
        };
        if event == "clicked"
            && element.is_exclusive_push_option()
            && let Some(path) = self.group_member_path(element)
        {
            let scene = self.render_shared();
            return RoutedEvent::Dispatch(event)
                .with_input(&scene, path, |input| {
                    self.dispatch_element(element, event, scene.at_path(path), Some(input))
                })
                .unwrap_or(Ok(false));
        }
        self.dispatch_element(element, event, None, None)
    }

    pub(crate) fn item_delegate_available(&self, element: &Element) -> Result<bool> {
        let mut selection = None;
        let mut flag = |name| -> Result<bool> {
            if let Some(cases) = element.state_bindings.get(name) {
                let selector = cases[0].selector;
                let selected = match selection {
                    Some((previous, selected)) if previous == selector => selected,
                    _ => {
                        let selected = self.choose_state(selector)?;
                        selection = Some((selector, selected));
                        selected
                    }
                };
                if let Some(case) = cases.iter().find(|case| case.index == selected) {
                    return Ok(self.evaluate(&case.value, &[])? == Value::Bool(true));
                }
            }
            Ok(self.binding_value(element, name)? != Some(Value::Bool(false)))
        };
        if !flag("enabled")? {
            return Ok(false);
        }
        for condition in &element.conditions {
            if self.evaluate(condition, &[])? == Value::Bool(false) {
                return Ok(false);
            }
        }
        flag("visible")
    }

    pub(super) fn dispatch_element(
        &self,
        element: &Element,
        event: &str,
        node: Option<&Node>,
        input: Option<xrack_runtime::InputRoute<'_>>,
    ) -> Result<bool> {
        let Visual::Builtin(kind) = element.visual else {
            return Ok(false);
        };
        if event == "clicked" {
            if element.is_exclusive_push_option()
                && let (Some(node), Some(input)) = (node, input)
            {
                return self.activate_radio_option(element, node, input);
            }
            if matches!(
                kind,
                ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton
            ) && let Some(action) = &element.action
            {
                return self.activate_action(element, action, input);
            }
            match kind {
                ItemKind::GroupBox => return self.toggle_group_box(element, input),
                ItemKind::Expander => return self.change_expander(element, input, None),
                _ if matches!(
                    kind,
                    ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton
                ) && element.control("checked").is_some() =>
                {
                    return self.activate_checkable_button(element, input);
                }
                _ if xrack_runtime::is_toggle(kind) => {
                    if let Some(input) = input
                        && !input.try_available(|| self.check_group_member_enabled(element))?
                    {
                        return Ok(false);
                    }
                    return self.dispatch_toggle(element, node, input);
                }
                _ => {}
            }
        }
        if let Some(input) = input
            && event == "accepted"
            && matches!(kind, ItemKind::TextInput | ItemKind::LineEdit)
            && element.handlers.contains_key("editing-finished")
        {
            let Some(Value::String(text)) = self.control_value(element, "text")? else {
                return Ok(false);
            };
            if !input.try_available(|| self.check_text_submission(element, &text))? {
                return Ok(false);
            }
            let finished = self.focus_handle(&element.key)?.take_editor_changes(&text);
            let handled = self.handler(element, event, &[])?;
            if finished {
                self.handler(element, "editing-finished", &[text.into(), true.into()])?;
            }
            return Ok(handled || finished);
        }
        if xrack_runtime::supports_untyped_dispatch(kind, event) {
            if let Some(input) = input
                && event == "accepted"
                && matches!(kind, ItemKind::TextInput | ItemKind::LineEdit)
                && element.handlers.contains_key(event)
                && !input.try_available(|| self.text_acceptance(element))?
            {
                return Ok(false);
            }
            return self.handler(element, event, &[]);
        }
        Ok(false)
    }
}
