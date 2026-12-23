use super::*;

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
        self.handle_result((|| {
            if node.kind == ItemKind::RangeSlider {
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
            match node.kind {
                ItemKind::Slider | ItemKind::Dial => {
                    instance.range_action(element, node, action, input)
                }
                ItemKind::ScrollBar
                    if node.scroll_target().is_none() && node.boolean("interactive", true) =>
                {
                    instance.scroll_bar_action(element, node, action, input)
                }
                _ => Ok(false),
            }
        })())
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
        if picker::property(element).is_some() {
            return self.handle_result(instance.picker_control(element, node, action, input));
        }
        if let ControlAction::Calendar(action) = action
            && xrack_runtime::is_calendar_control(node.kind)
        {
            return self.handle_result(instance.calendar_action(element, node, action, input));
        }
        if element.tree.is_some() {
            return self.handle_result(instance.tree_control(element, node, input));
        }
        if element.table.is_some() {
            return self.handle_result(instance.table_control(element, node, action, input));
        }
        if let Some(command) = &element.action {
            let expected = match node.kind {
                ItemKind::MenuItem => ControlAction::ActivateMenuItem,
                ItemKind::Shortcut => ControlAction::ActivateShortcut,
                _ => ControlAction::ActivateAction,
            };
            return action == expected
                && self.handle_result(instance.activate_action(element, command, Some(input)));
        }
        self.handle_result(match action {
            ControlAction::ValidateTextSubmission
                if matches!(
                    node.kind,
                    ItemKind::TextInput
                        | ItemKind::LineEdit
                        | ItemKind::TextEdit
                        | ItemKind::TextArea
                ) =>
            {
                input.try_available(|| {
                    let Some(Value::String(text)) = instance.control_value(element, "text")? else {
                        return Ok(false);
                    };
                    instance.check_text_submission(element, &text)
                })
            }
            ControlAction::StackBack { revision }
                if node.kind == ItemKind::StackView
                    && node
                        .stack
                        .as_ref()
                        .is_some_and(|stack| stack.revision() == revision) =>
            {
                instance.navigate_stack_view(
                    element,
                    Some(revision),
                    xrack_runtime::StackNavigation::Pop,
                    Some(input),
                )
            }
            ControlAction::SwipeDelegate(side) if node.kind == ItemKind::SwipeDelegate => (|| {
                if !xrack_runtime::try_prepare_swipe_side(
                    node,
                    side,
                    input,
                    || {
                        Ok(match instance.control_value(element, "open-side")? {
                            Some(Value::SwipeSide(side)) => side,
                            _ => xrack_runtime::SwipeSide::Closed,
                        })
                    },
                    |kind| {
                        let Some(panel) = element.children.iter().find(
                            |child| matches!(child.visual, Visual::Builtin(name) if name == kind),
                        ) else {
                            return Ok(false);
                        };
                        Ok(instance.input_flag_value(panel, "visible")?.unwrap_or(true))
                    },
                )? {
                    return Ok(false);
                }
                let next = Value::SwipeSide(side);
                if !instance.update_control(element, node, "open-side", next.clone())? {
                    return Ok(false);
                }
                instance.handler(element, "changed", &[next])?;
                Ok(true)
            })(
            ),
            ControlAction::FullSwipe { side, from } if node.kind == ItemKind::SwipeDelegate => {
                (|| {
                    if node.swipe_side() != from || !node.allows_full_swipe(side) {
                        return Ok(false);
                    }
                    let Some((kind, property)) = side.panel().zip(side.full_swipe_property())
                    else {
                        return Ok(false);
                    };
                    let available = input.try_available(|| {
                        let Some(panel) = element.children.iter().find(
                            |child| matches!(child.visual, Visual::Builtin(name) if name == kind),
                        ) else {
                            return Ok(false);
                        };
                        let current = instance
                            .control_value(element, "open-side")?
                            .unwrap_or(Value::SwipeSide(xrack_runtime::SwipeSide::Closed));
                        Ok(current == Value::SwipeSide(from)
                            && instance
                                .input_flag_value(element, property)?
                                .unwrap_or(false)
                            && instance.input_flag_value(panel, "visible")?.unwrap_or(true)
                            && instance.input_flag_value(panel, "enabled")?.unwrap_or(true))
                    })?;
                    if available {
                        instance.handler(element, "full-swiped", &[Value::SwipeSide(side)])?;
                    }
                    Ok(available)
                })()
            }
            ControlAction::CloseTab(request)
                if matches!(node.kind, ItemKind::TabBar | ItemKind::TabWidget) =>
            {
                instance.close_tab(element, node, request, input)
            }
            ControlAction::MoveTab(movement)
                if matches!(node.kind, ItemKind::TabBar | ItemKind::TabWidget) =>
            {
                instance.move_tab(element, node, movement, input)
            }
            ControlAction::ActivateRadioOption
                if node.kind == ItemKind::RadioButton
                    || xrack_runtime::is_exclusive_push_option(node) =>
            {
                instance.activate_radio_option(element, node, input)
            }
            ControlAction::ReselectTab(index)
                if matches!(node.kind, ItemKind::TabBar | ItemKind::TabWidget)
                    && element.handlers.contains_key("tab-reselected") =>
            {
                instance.select_group(element, node, index, input)
            }
            ControlAction::Select(index)
                if matches!(
                    node.kind,
                    ItemKind::RadioGroup
                        | ItemKind::TabWidget
                        | ItemKind::TabBar
                        | ItemKind::SwipeView
                ) =>
            {
                instance.select_group(element, node, index, input)
            }
            ControlAction::Select(index) if node.kind == ItemKind::PageIndicator => {
                instance.select_page_indicator(element, index, input)
            }
            ControlAction::ActivateMenuItem if node.kind == ItemKind::MenuItem => {
                instance.activate_menu_item(element, input)
            }
            ControlAction::Dialog(_) | ControlAction::DialogCommand(_)
                if node.kind == ItemKind::Dialog =>
            {
                instance.dialog_action(element, action, input)
            }
            ControlAction::ActivateShortcut | ControlAction::AmbiguousShortcut
                if node.kind == ItemKind::Shortcut =>
            {
                let event = if action == ControlAction::ActivateShortcut {
                    "activated"
                } else {
                    "activated-ambiguously"
                };
                instance.handler(element, event, &[]).map(|_| true)
            }
            ControlAction::Select(_) | ControlAction::TableSelection(_)
                if matches!(
                    node.kind,
                    ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView
                ) && (node.table_selection.is_some()
                    || matches!(action, ControlAction::TableSelection(_))) =>
            {
                instance.apply_list_selection(element, node, input)
            }
            ControlAction::Select(index) if element.is_list_view() => (|| {
                let model = std::cell::OnceCell::new();
                let get_model = || -> Result<&crate::repeat::ViewModel> {
                    if model.get().is_none() {
                        let _ = model.set(instance.view_model(element)?);
                    }
                    model
                        .get()
                        .ok_or_else(|| evaluation("list selection model is unavailable"))
                };
                let selected = xrack_runtime::try_prepare_index_selection(
                    index,
                    || instance.element_allows_routed_input(element, input),
                    |_| {
                        Ok(xrack_runtime::ListMetrics::has_row_in_model(
                            node,
                            index,
                            get_model()?.stamp(),
                        ))
                    },
                    || instance.list_selection_index(element, get_model()?),
                )?;
                let Some(index) = selected else {
                    return Ok(false);
                };
                let Some((property, value)) =
                    instance.list_selection_value(element, get_model()?, index)
                else {
                    return Ok(false);
                };
                if !input.is_current()
                    || !instance.update_control(element, node, property, value)?
                {
                    return Ok(false);
                }
                instance.handler(element, "changed", &[Value::Int(index)])?;
                Ok(true)
            })(),
            ControlAction::Select(_) | ControlAction::AcceptComboText
                if node.kind == ItemKind::ComboBox =>
            {
                instance.combo_action(element, node, action, input)
            }
            ControlAction::Expander(expanded) if node.kind == ItemKind::Expander => {
                instance.change_expander(element, Some(input), Some(expanded))
            }
            ControlAction::SetSwitch(_) if node.kind == ItemKind::Switch => {
                instance.dispatch_element(element, "clicked", Some(node), Some(input))
            }
            ControlAction::DelayButton(checked) if node.kind == ItemKind::DelayButton => (|| {
                let applicable = xrack_runtime::try_delay_button_transition_is_current(
                    node,
                    checked,
                    || instance.element_allows_routed_input(element, input),
                    || {
                        Ok(match instance.binding_value(element, "delay")? {
                            Some(Value::Int(delay)) => Some(delay),
                            _ => None,
                        })
                    },
                    || Ok(instance.control_value(element, "checked")? == Some(Value::Bool(true))),
                )?;
                if !input.is_current()
                    || !applicable
                    || !instance.update_control(element, node, "checked", checked.into())?
                {
                    return Ok(false);
                }
                if checked {
                    instance.handler(element, "activated", &[])?;
                }
                Ok(true)
            })(
            ),
            ControlAction::Popup(false)
                if matches!(element.visual, Visual::Builtin(ItemKind::ComboPopup)) =>
            {
                Ok(node.dismiss_combo_surface(input))
            }
            ControlAction::Popup(open) | ControlAction::Drawer(open)
                if matches!(
                    (node.kind, action),
                    (ItemKind::PopupWindow, ControlAction::Popup(_))
                        | (ItemKind::Drawer, ControlAction::Drawer(_))
                ) =>
            {
                instance.set_overlay(&element.key, open, Some(input))
            }
            ControlAction::SubmitSearch | ControlAction::Select(_) | ControlAction::ClearSearch
                if node.kind == ItemKind::SearchField =>
            {
                instance.search_control(element, node, action, input)
            }
            ControlAction::PickTumbler { .. }
                if matches!(node.kind, ItemKind::Tumbler | ItemKind::PathView) =>
            {
                instance.tumbler_action(element, node, action, input)
            }
            ControlAction::Spin(action) if xrack_runtime::is_spin_box(node.kind) => {
                instance.spin_action(element, node, action, input)
            }
            ControlAction::ActivateTextLink(index)
                if node.kind == ItemKind::StyledText
                    && element.handlers.contains_key("link-activated") =>
            {
                (|| {
                    let target = node.try_prepare_text_link(index, input, || {
                        if let Some(cases) = element.state_bindings.get("text")
                            && let Some(Value::StyledText(text)) =
                                instance.input_state_value(cases)?
                        {
                            return Ok(text);
                        }
                        Ok(match instance.binding_value(element, "text")? {
                            Some(Value::StyledText(text)) => text,
                            _ => xrack_runtime::StyledText::default(),
                        })
                    })?;
                    let Some(target) = target else {
                        return Ok(false);
                    };
                    instance.handler(element, "link-activated", &[target.to_owned().into()])
                })()
            }
            _ => Ok(false),
        })
    }

    pub(super) fn editor_input_type(&self, element: &Element) -> Result<xrack_runtime::InputType> {
        Ok(match self.binding_value(element, "input-type")? {
            Some(Value::InputType(mode)) => mode,
            _ => xrack_runtime::InputType::Text,
        })
    }
}
