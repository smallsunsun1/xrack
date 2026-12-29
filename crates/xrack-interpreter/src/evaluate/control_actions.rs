use super::*;
use xrack_runtime::{ControlBehavior as Behavior, SwipeSide};

impl Instance {
    pub(super) fn route_cell_commit(
        &self,
        scene: &Node,
        path: &[usize],
        text: &str,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let Some(node) = scene.at_path(path) else {
            return Ok(false);
        };
        if let [table_path @ .., slot, 0, column] = path
            && let Some(table) = scene.at_path(table_path)
            && table.boolean("__standard-table", false)
        {
            let Some((owner, view, input)) = self.input_route_target(scene, table_path, input)?
            else {
                return Ok(false);
            };
            return owner.commit_projected_cell(view, table, *slot, *column, input);
        }
        let Some((owner, element, input)) = self.input_route_target(scene, path, input)? else {
            return Ok(false);
        };
        let Some(field) = element.row_links.get("text") else {
            return Ok(false);
        };
        owner.prepare_row_field_write(
            field,
            node.properties.get("text"),
            Value::String(text.into()),
            || {
                input.try_available(|| {
                    Ok(!owner.visual_flag(element, "read-only", false)?
                        && owner.visual_flag(element, "editable", true)?)
                })
            },
            |_, _, _, _, history| input.try_prepare(|| Ok(true), || history().map(Some)),
        )
    }

    pub(super) fn route_range(
        &self,
        scene: &Node,
        path: &[usize],
        action: RangeAction,
        input: InputRoute<'_>,
    ) -> bool {
        let Some(node) = scene.range_target(path) else {
            return false;
        };
        self.handle_result(self.route_range_input(scene, path, node, action, input))
    }

    fn route_range_input(
        &self,
        scene: &Node,
        path: &[usize],
        node: &Node,
        action: RangeAction,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        if node.kind.behavior() == Behavior::RangeSlider {
            let Some((&handle, parent)) = path.split_last() else {
                return Ok(false);
            };
            let Some(target) = self.locate_input(scene, parent, input)? else {
                return Ok(false);
            };
            let input = input.with_root_visibility_override(target.visibility_overridden);
            let Some((instance, element)) = target.exact() else {
                return Ok(false);
            };
            return instance.interval_action(element, node, handle, action, input);
        }
        let Some(target) = self.locate_input(scene, path, input)? else {
            return Ok(false);
        };
        let LocatedTarget {
            owner: instance,
            element,
            remaining,
            visibility_overridden,
        } = target;
        let input = input.with_root_visibility_override(visibility_overridden);
        if !remaining.is_empty() {
            return instance.picker_child_input(
                element,
                remaining,
                node,
                picker::Input::Range(action, input),
            );
        }
        match node.kind.behavior() {
            Behavior::Slider | Behavior::Dial => {
                instance.range_action(element, node, action, input)
            }
            Behavior::ScrollBar
                if node.scroll_target().is_none() && node.boolean("interactive", true) =>
            {
                instance.scroll_bar_action(element, node, action, input)
            }
            _ => Ok(false),
        }
    }

    pub(super) fn route_control(
        &self,
        scene: &Node,
        path: &[usize],
        action: ControlAction,
        input: InputRoute<'_>,
    ) -> bool {
        let Some(node) = scene.at_path(path) else {
            return false;
        };
        let Some(target) = self
            .capture_result(self.locate_input(scene, path, input))
            .flatten()
        else {
            return false;
        };
        let LocatedTarget {
            owner: instance,
            element,
            remaining,
            visibility_overridden,
        } = target;
        let input = input.with_root_visibility_override(visibility_overridden);
        if !input.is_current() {
            return false;
        }
        if !remaining.is_empty() {
            return self.handle_result(instance.picker_child_input(
                element,
                remaining,
                node,
                picker::Input::Control(action, input),
            ));
        }
        self.handle_result(instance.dispatch_control(element, node, action, input))
    }

    // Resolve storage and ownership before routing by the rendered kind.
    // A picker, for example, is rendered as a dialog but commits its own draft.
    fn dispatch_control(
        &self,
        element: &Element,
        node: &Node,
        action: ControlAction,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let behavior = node.kind.behavior();
        if picker::property(element).is_some() {
            return self.picker_control(element, node, action, input);
        }
        if let ControlAction::Calendar(action) = action
            && behavior == Behavior::CalendarSelection
        {
            return self.calendar_action(element, node, action, input);
        }
        if element.tree.is_some() {
            return self.tree_control(element, node, input);
        }
        if element.table.is_some() {
            return self.table_control(element, node, action, input);
        }
        if let Some(command) = &element.action {
            let expected = match behavior {
                Behavior::MenuItem => ControlAction::ActivateMenuItem,
                Behavior::Shortcut => ControlAction::ActivateShortcut,
                _ => ControlAction::ActivateAction,
            };
            return if action == expected {
                self.activate_action(element, command, Some(input))
            } else {
                Ok(false)
            };
        }
        self.apply_control_action(element, node, action, input)
    }

    fn apply_control_action(
        &self,
        element: &Element,
        node: &Node,
        action: ControlAction,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        use ControlAction as Action;

        match (node.kind.behavior(), action) {
            (Behavior::TextEntry | Behavior::MultilineEntry, Action::ValidateTextSubmission) => {
                input.try_available(|| {
                    let Some(Value::String(text)) = self.control_value(element, "text")? else {
                        return Ok(false);
                    };
                    self.check_text_submission(element, &text)
                })
            }
            (Behavior::StackView, Action::StackBack { revision })
                if node
                    .stack
                    .as_ref()
                    .is_some_and(|stack| stack.revision() == revision) =>
            {
                self.navigate_stack_view(
                    element,
                    Some(revision),
                    xrack_runtime::StackNavigation::Pop,
                    Some(input),
                )
            }
            (Behavior::SwipeDelegate, Action::SwipeDelegate(side)) => {
                self.change_swipe_side(element, node, side, input)
            }
            (Behavior::SwipeDelegate, Action::FullSwipe { side, from }) => {
                self.complete_swipe(element, node, side, from, input)
            }
            (Behavior::TabGroup, Action::CloseTab(request)) => {
                self.close_tab(element, node, request, input)
            }
            (Behavior::TabGroup, Action::MoveTab(movement)) => {
                self.move_tab(element, node, movement, input)
            }
            (behavior, Action::ActivateRadioOption)
                if behavior == Behavior::RadioButton
                    || xrack_runtime::is_exclusive_push_option(node) =>
            {
                self.activate_radio_option(element, node, input)
            }
            (Behavior::TabGroup, Action::ReselectTab(index))
                if element.handlers.contains_key("tab-reselected") =>
            {
                self.select_group(element, node, index, input)
            }
            (
                Behavior::RadioGroup | Behavior::TabGroup | Behavior::SwipeView,
                Action::Select(index),
            ) => self.select_group(element, node, index, input),
            (Behavior::IndexedSelection, Action::Select(index)) => {
                self.select_index(element, index, input)
            }
            (Behavior::MenuItem, Action::ActivateMenuItem) => {
                self.activate_menu_item(element, input)
            }
            (Behavior::Dialog, Action::Dialog(_) | Action::DialogCommand(_)) => {
                self.dialog_action(element, action, input)
            }
            (Behavior::Shortcut, Action::ActivateShortcut | Action::AmbiguousShortcut) => {
                let event = if action == Action::ActivateShortcut {
                    "activated"
                } else {
                    "activated-ambiguously"
                };
                self.handler(element, event, &[]).map(|_| true)
            }
            (Behavior::ListSelection, Action::TableSelection(_)) => {
                self.apply_list_selection(element, node, input)
            }
            (Behavior::ListSelection, Action::Select(_)) if node.table_selection.is_some() => {
                self.apply_list_selection(element, node, input)
            }
            (_, Action::Select(index)) if element.is_list_view() => {
                self.select_list_row(element, node, index, input)
            }
            (Behavior::ComboBox, Action::Select(_) | Action::AcceptComboText) => {
                self.combo_action(element, node, action, input)
            }
            (Behavior::Expander, Action::Expander(expanded)) => {
                self.change_expander(element, Some(input), Some(expanded))
            }
            (Behavior::Switch, Action::SetSwitch(_)) => {
                self.dispatch_element(element, "clicked", Some(node), Some(input))
            }
            (Behavior::DelayButton, Action::DelayButton(checked)) => {
                self.change_delay_button(element, node, checked, input)
            }
            (_, Action::Popup(false)) if matches!(element.visual,Visual::Builtin(k) if k.behavior()==Behavior::ComboPopup) => {
                Ok(node.dismiss_combo_surface(input))
            }
            (Behavior::Popup, Action::Popup(open)) | (Behavior::Drawer, Action::Drawer(open)) => {
                self.set_overlay(&element.key, open, Some(input))
            }
            (
                Behavior::SearchField,
                Action::SubmitSearch | Action::Select(_) | Action::ClearSearch,
            ) => self.search_control(element, node, action, input),
            (Behavior::WheelSelection, Action::PickTumbler { .. }) => {
                self.tumbler_action(element, node, action, input)
            }
            (Behavior::SpinBox | Behavior::DoubleSpinBox, Action::Spin(action)) => {
                self.spin_action(element, node, action, input)
            }
            (Behavior::StyledText | Behavior::MultilineEntry, Action::ActivateTextLink(index))
                if element.handlers.contains_key("link-activated") =>
            {
                self.text_link_event(element, node, Some(index), "link-activated", input)
            }
            (Behavior::StyledText | Behavior::MultilineEntry, Action::HoverTextLink(index))
                if element.handlers.contains_key("link-hovered") =>
            {
                self.text_link_event(element, node, index, "link-hovered", input)
            }
            _ => Ok(false),
        }
    }

    fn change_swipe_side(
        &self,
        element: &Element,
        node: &Node,
        side: SwipeSide,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        if !xrack_runtime::try_prepare_swipe_side(
            node,
            side,
            input,
            || {
                Ok(match self.control_value(element, "open-side")? {
                    Some(Value::SwipeSide(side)) => side,
                    _ => xrack_runtime::SwipeSide::Closed,
                })
            },
            |kind| {
                let Some(panel) = element
                    .children
                    .iter()
                    .find(|child| matches!(child.visual, Visual::Builtin(name) if name == kind))
                else {
                    return Ok(false);
                };
                Ok(self.input_flag_value(panel, "visible")?.unwrap_or(true))
            },
        )? {
            return Ok(false);
        }
        let next = Value::SwipeSide(side);
        if !self.update_control(element, node, "open-side", next.clone())? {
            return Ok(false);
        }
        self.handler(element, "changed", &[next])?;
        Ok(true)
    }

    fn complete_swipe(
        &self,
        element: &Element,
        node: &Node,
        side: SwipeSide,
        from: SwipeSide,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        if node.swipe_side() != from || !node.allows_full_swipe(side) {
            return Ok(false);
        }
        let Some((kind, property)) = side.panel().zip(side.full_swipe_property()) else {
            return Ok(false);
        };
        let available = input.try_available(|| {
            let Some(panel) = element
                .children
                .iter()
                .find(|child| matches!(child.visual, Visual::Builtin(name) if name == kind))
            else {
                return Ok(false);
            };
            let current = self
                .control_value(element, "open-side")?
                .unwrap_or(Value::SwipeSide(xrack_runtime::SwipeSide::Closed));
            Ok(current == Value::SwipeSide(from)
                && self.input_flag_value(element, property)?.unwrap_or(false)
                && self.input_flag_value(panel, "visible")?.unwrap_or(true)
                && self.input_flag_value(panel, "enabled")?.unwrap_or(true))
        })?;
        if available {
            self.handler(element, "full-swiped", &[Value::SwipeSide(side)])?;
        }
        Ok(available)
    }

    fn select_list_row(
        &self,
        element: &Element,
        node: &Node,
        index: usize,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let model = std::cell::OnceCell::new();
        let get_model = || -> Result<&crate::repeat::ViewModel> {
            if model.get().is_none() {
                let _ = model.set(self.view_model(element)?);
            }
            model
                .get()
                .ok_or_else(|| evaluation("list selection model is unavailable"))
        };
        let selected = xrack_runtime::try_prepare_index_selection(
            index,
            || self.element_allows_routed_input(element, input),
            |_| {
                Ok(xrack_runtime::ListMetrics::has_row_in_model(
                    node,
                    index,
                    get_model()?.stamp(),
                ))
            },
            || self.list_selection_index(element, get_model()?),
        )?;
        let Some(index) = selected else {
            return Ok(false);
        };
        let Some((property, value)) = self.list_selection_value(element, get_model()?, index)
        else {
            return Ok(false);
        };
        if !input.is_current() || !self.update_control(element, node, property, value)? {
            return Ok(false);
        }
        self.handler(element, "changed", &[Value::Int(index)])?;
        Ok(true)
    }

    fn change_delay_button(
        &self,
        element: &Element,
        node: &Node,
        checked: bool,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let applicable = xrack_runtime::try_delay_button_transition_is_current(
            node,
            checked,
            || self.element_allows_routed_input(element, input),
            || {
                Ok(match self.binding_value(element, "delay")? {
                    Some(Value::Int(delay)) => Some(delay),
                    _ => None,
                })
            },
            || Ok(self.control_value(element, "checked")? == Some(Value::Bool(true))),
        )?;
        if !input.is_current()
            || !applicable
            || !self.update_control(element, node, "checked", checked.into())?
        {
            return Ok(false);
        }
        if checked {
            self.handler(element, "activated", &[])?;
        }
        Ok(true)
    }

    fn text_link_event(
        &self,
        element: &Element,
        node: &Node,
        index: Option<usize>,
        event: &str,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        let property = if node.kind.behavior() == Behavior::MultilineEntry {
            let Some(Value::String(value)) = self.control_value(element, "text")? else {
                return Ok(false);
            };
            let key = "document-revision";
            let revision = match element.state_bindings.get(key) {
                Some(states) => self.input_state_value(states)?,
                None => None,
            };
            let revision = match revision {
                Some(v) => Some(v),
                None => self.binding_value(element, key)?,
            };
            let revision = match revision {
                Some(Value::Int(i)) => i,
                _ => 0,
            };
            if !node.matches_editor_link_source(&value, revision) {
                return Ok(false);
            }
            "styled-content"
        } else {
            "text"
        };
        let target = node.try_prepare_text_link(index, input, || {
            if let Some(cases) = element.state_bindings.get(property)
                && let Some(Value::StyledText(text)) = self.input_state_value(cases)?
            {
                return Ok(text);
            }
            Ok(match self.binding_value(element, property)? {
                Some(Value::StyledText(text)) => text,
                _ => xrack_runtime::StyledText::default(),
            })
        })?;
        let Some(target) = target else {
            return Ok(false);
        };
        self.handler(element, event, &[target.to_owned().into()])
    }

    pub(super) fn editor_input_type(&self, element: &Element) -> Result<xrack_runtime::InputType> {
        Ok(match self.binding_value(element, "input-type")? {
            Some(Value::InputType(mode)) => mode,
            _ => xrack_runtime::InputType::Text,
        })
    }
}
