use super::*;

impl Instance {
    pub(super) fn read_range_position(&self, member: &Member) -> Result<f64> {
        use xrack_runtime::{Orientation, ScrollSnapMode, SliderInterval, SliderRange};
        let (owner, element) = self.element_owner(&member.owner)?;
        let handle = &owner.0.range_positions[&element.key];
        if matches!(element.visual, Visual::Builtin(ItemKind::ProgressIndicator)) {
            let number = |name, fallback| -> Result<f64> {
                let case = if let Some(cases) = element.state_bindings.get(name) {
                    let selected = owner.rendered_state(cases[0].selector)?;
                    cases.iter().find(|case| case.index == selected)
                } else {
                    None
                };
                let value = match case {
                    Some(case) => Some(owner.evaluate(&case.value, &[])?),
                    None => owner.binding_value(element, name)?,
                };
                Ok(match value {
                    Some(Value::Float(number)) => number,
                    _ => fallback,
                })
            };
            let position = xrack_runtime::ProgressRange::new(
                number("minimum", 0.0)?,
                number("maximum", 1.0)?,
                number("progress", 0.0)?,
            )
            .position();
            return Ok(if member.name == "visual-position" {
                handle.visual_position(position, Orientation::Horizontal)
            } else {
                position
            });
        }
        let number = |property, fallback| -> Result<f64> {
            Ok(match owner.binding_value(element, property)? {
                Some(Value::Float(value)) => value,
                _ => fallback,
            })
        };
        let value = |property, fallback| -> Result<f64> {
            Ok(match owner.control_value(element, property)? {
                Some(Value::Float(value)) => value,
                _ => fallback,
            })
        };
        let interval = matches!(element.visual, Visual::Builtin(ItemKind::RangeSlider));
        let dial = matches!(element.visual, Visual::Builtin(ItemKind::Dial));
        let min = number("minimum", 0.0)?;
        let max = number("maximum", 100.0)?;
        let live = dial || owner.binding_value(element, "live")? != Some(false.into());
        let (step, snap) = if live {
            (1.0, ScrollSnapMode::None)
        } else {
            let step = number("step", 1.0)?;
            let snap = match owner.binding_value(element, "snap-mode")? {
                Some(Value::ScrollSnapMode(mode)) => mode,
                _ => ScrollSnapMode::None,
            };
            (step, snap)
        };
        let committed = if interval { 0.0 } else { value("value", 0.0)? };
        let axis = SliderRange::new(min, max, committed, step, false, snap);
        let position = if interval {
            let interval = SliderInterval::from_range(
                axis,
                value("lower-value", min)?,
                value("upper-value", max)?,
            );
            handle.interval_position(
                interval,
                live,
                usize::from(member.name.starts_with("upper")),
            )
        } else {
            handle.slider_position(axis, live)
        };
        if member.name.contains("visual") {
            let orientation = match owner.binding_value(element, "orientation")? {
                Some(Value::Orientation(orientation)) => orientation,
                _ => Orientation::Horizontal,
            };
            Ok(handle.visual_position(position, orientation))
        } else {
            Ok(position)
        }
    }

    pub(super) fn navigation_active(&self, target: &str, group: &str) -> Result<bool> {
        let (item_owner, item) = self.element_owner(target)?;
        let (owner, group) = self.element_owner(group)?;
        let index = if item.repeat.is_some() {
            item_owner
                .0
                .row
                .as_ref()
                .map(|row| row.context.index() as usize)
        } else {
            group
                .children
                .iter()
                .position(|option| option.key == item.key)
        };
        Ok(index.is_some() && owner.navigation_choice(group)? == index)
    }

    pub(super) fn radio_checked(&self, target: &str, group: &str) -> Result<bool> {
        let (option_owner, option) = self.element_owner(target)?;
        let (owner, group) = self.element_owner(group)?;
        if matches!(group.visual, Visual::Builtin(ItemKind::RadioGroup)) {
            let declaration = group
                .children
                .iter()
                .position(|child| child.key == option.key);
            let row = option_owner
                .0
                .row
                .as_ref()
                .map_or(0, |row| row.context.index() as usize);
            return Ok(
                owner.radio_choice(group)? == declaration.map(|index| (index, row))
                    && declaration.is_some(),
            );
        }
        let Some(row) = &option_owner.0.row else {
            return Ok(false);
        };
        let model = owner.view_model(group)?;
        let index = usize::try_from(owner.list_selection_index(group, &model)?).ok();
        let selected = index
            .and_then(|index| model.source_index(index))
            .and_then(|index| model.source.as_deref()?.key_at(index));
        Ok(selected == Some(row.context.key()))
    }

    pub(super) fn toggle_check_state(
        &self,
        element: &Element,
    ) -> Result<xrack_runtime::CheckState> {
        use xrack_runtime::CheckState;
        let property = if element.has_check_state() {
            "check-state"
        } else {
            "checked"
        };
        Ok(match self.control_value(element, property)? {
            Some(Value::CheckState(state)) => state,
            Some(Value::Bool(checked)) => checked.into(),
            _ => CheckState::Unchecked,
        })
    }

    pub(super) fn dispatch_toggle(
        &self,
        element: &Element,
        node: Option<&Node>,
        input: Option<xrack_runtime::InputRoute<'_>>,
    ) -> Result<bool> {
        use xrack_runtime::CheckState;

        if input.is_some_and(|input| !input.is_current()) {
            return Ok(false);
        }
        let check_state = element.has_check_state();
        let name = if check_state {
            "check-state"
        } else {
            "checked"
        };
        let row = node.filter(|_| element.row_links.contains_key(name));
        let state = if let Some(node) = row {
            if let Some(RoutedEvent::Control(ControlAction::SetSwitch(_))) =
                input.map(InputRoute::event)
            {
                let Some(next) = input
                    .and_then(|route| route.event().checked_after(node.boolean("checked", false)))
                else {
                    return Ok(false);
                };
                CheckState::from(next)
            } else {
                node.check_state()
                    .next(check_state && node.boolean("tristate", false))
            }
        } else {
            let current = || self.toggle_check_state(element);
            let tristate = || {
                Ok(check_state
                    && self.binding_value(element, "tristate")? == Some(Value::Bool(true)))
            };
            let Some(state) = CheckState::try_prepare_toggle(input, current, tristate)? else {
                return Ok(false);
            };
            state
        };
        let value = if check_state {
            Value::CheckState(state)
        } else {
            Value::Bool(state == CheckState::Checked)
        };
        let projected = check_state
            && element
                .bindings
                .iter()
                .any(|binding| binding.input.id().name() == name);
        if !projected {
            let updated = match (row, element.row_links.get(name), input) {
                (Some(node), Some(field), Some(input)) => self.prepare_row_field_write(
                    field,
                    node.properties.get(name),
                    value,
                    || Ok(true),
                    |owner, view, _, field_current, history| {
                        if let Some(tree) = view.filter(|view| view.tree.is_some()) {
                            owner.tree_projection(tree)?;
                        }
                        xrack_runtime::try_prepare_row_toggle_matching(
                            node,
                            input,
                            check_state.then_some(|| {
                                Ok(self.binding_value(element, "tristate")? == Some(true.into()))
                            }),
                            field_current,
                            history,
                        )
                    },
                )?,
                _ => self.set_control_value(element, name, value)?,
            };
            if !updated {
                return Ok(false);
            }
        }
        self.handler(element, "toggled", &[])?;
        self.handler(element, "check-state-changed", &[Value::CheckState(state)])?;
        Ok(true)
    }

    fn overlay_owner(&self, key: &str) -> Result<(Self, &Element)> {
        let element = self
            .definition()
            .root
            .find_key(key)
            .ok_or_else(|| evaluation("unknown overlay"))?;
        let member = Member::new(key, "open");
        let mut owner = self.clone();
        while !owner.0.controls.contains_key(&member) {
            owner = owner
                .row_owner()
                .ok_or_else(|| evaluation("unmounted overlay target"))?;
        }
        Ok((owner, element))
    }

    pub(super) fn set_overlay(
        &self,
        key: &str,
        open: bool,
        input: Option<xrack_runtime::InputRoute<'_>>,
    ) -> Result<bool> {
        let (owner, element) = self.overlay_owner(key)?;
        xrack_runtime::try_set_overlay_open(
            open,
            input,
            || Ok(owner.control_value(element, "open")? == Some(Value::Bool(true))),
            |open| {
                owner
                    .set_control_value(element, "open", open.into())
                    .map(|_| ())
            },
            |open| {
                owner
                    .handler(element, if open { "opened" } else { "closed" }, &[])
                    .map(|_| ())
            },
        )
    }

    pub(super) fn scroll_control_read(&self, member: &Member) -> Result<Value> {
        use xrack_runtime::{Orientation, ScrollBarRange};
        if matches!(
            member.name.as_str(),
            "visual-position" | "visual-size" | "active" | "pressed" | "hovered"
        ) {
            return self.observed_scroll_metric(&member.owner, &member.name);
        }
        let element = self
            .definition()
            .root
            .find_key(&member.owner)
            .ok_or_else(|| evaluation("unknown scroll control"))?;
        let size = member.name == "size";
        if let Some(target) = &element.scroll_target {
            let handle = self.viewport(target)?;
            let axis = match self.binding_value(element, "orientation")? {
                Some(Value::Orientation(axis)) => axis,
                _ => Orientation::Vertical,
            };
            return Ok(Value::Float(if size {
                handle.scroll_size(axis)
            } else {
                handle.scroll_position(axis)
            }));
        }
        let read_size = || -> Result<f64> {
            Ok(match self.binding_value(element, "size")? {
                Some(Value::Float(size)) => size,
                _ => ScrollBarRange::DEFAULT_SIZE,
            })
        };
        let value = if size {
            ScrollBarRange::new(0.0, read_size()?, 0.0).size
        } else {
            ScrollBarRange::try_position_with(
                || {
                    Ok(match self.control_value(element, "position")? {
                        Some(Value::Float(position)) => position,
                        _ => 0.0,
                    })
                },
                read_size,
            )?
        };
        Ok(Value::Float(value))
    }

    pub(crate) fn binding_value(&self, element: &Element, name: &str) -> Result<Option<Value>> {
        element
            .bindings
            .iter()
            .find(|binding| binding.input.id().name() == name)
            .map(|binding| {
                xrack_runtime::update_profile::visual_binding(
                    &element.id,
                    binding.input.id().name(),
                );
                self.evaluate(&binding.expression, &[])
            })
            .transpose()
    }

    pub(crate) fn control_value(&self, element: &Element, name: &str) -> Result<Option<Value>> {
        if let Some(target) = element.links.get(name) {
            return self.read(target).map(Some);
        }
        if name == "text"
            && let Some(target) = element.links.get("styled-content")
        {
            let Value::StyledText(value) = self.read(target)? else {
                return Err(evaluation("expected styled editor value"));
            };
            return Ok(Some(Value::String(value.text().into())));
        }
        if let Some(field) = element.row_links.get(name) {
            return self.read_row_field(field);
        }
        let member = Member::new(&element.key, name);
        if let Some(input) = self.0.incoming.get(&member) {
            return input
                .get_result(|| {
                    self.binding_value(element, name)?
                        .map_or_else(|| self.default_control_value(element, name), Ok)
                })
                .map(Some);
        }
        match self.0.controls.get(&member) {
            Some(slot) => slot.try_get(|| {
                let value = self.binding_value(element, name)?;
                if value.is_some()
                    || element
                        .control(name)
                        .is_some_and(|control| control.omit_default)
                {
                    return Ok(value);
                }
                self.default_control_value(element, name).map(Some)
            }),
            None => self.binding_value(element, name),
        }
    }

    pub(crate) fn current_index(&self, element: &Element) -> Result<i64> {
        let name = "current-index";
        let value = self
            .control_value(element, name)?
            .map_or_else(|| self.default_control_value(element, name), Ok)?;
        match value {
            Value::Int(index) => Ok(index),
            _ => Err(evaluation("expected an integer current index")),
        }
    }

    pub(crate) fn default_control_value(&self, element: &Element, name: &str) -> Result<Value> {
        use xrack_resources::visual::ControlDefault;

        let control = element.control(name).ok_or_else(|| {
            evaluation(format!(
                "unsupported control storage {}.{name}",
                element.key
            ))
        })?;
        match &control.default {
            ControlDefault::Value(value) => Ok(value.clone()),
            ControlDefault::Binding(property, fallback) => Ok(self
                .binding_value(element, property)?
                .unwrap_or_else(|| fallback.clone())),
            ControlDefault::Control(property) => self
                .control_value(element, property)?
                .map_or_else(|| self.default_control_value(element, property), Ok),
        }
    }

    pub(crate) fn update_control(
        &self,
        element: &Element,
        node: &Node,
        name: &str,
        value: Value,
    ) -> Result<bool> {
        if let Some(field) = element.row_links.get(name) {
            return self.write_row_field(field, node.properties.get(name), value);
        }
        self.set_control_value(element, name, value)
    }

    pub(crate) fn set_control_value(
        &self,
        element: &Element,
        name: &str,
        value: Value,
    ) -> Result<bool> {
        if let Some(target) = element.links.get(name) {
            self.write(target, value)?;
            return Ok(true);
        }
        if element.read_only_bindings.contains(name) {
            return Ok(true);
        }
        let member = Member::new(&element.key, name);
        if let Some(input) = self.0.incoming.get(&member) {
            input.set_if_changed_by(Ok(model_value(value)), |left, right| {
                matches!((left, right), (Ok(left), Ok(right)) if left.same_property_value(right))
            });
            return Ok(true);
        }
        let Some(slot) = self.0.controls.get(&member) else {
            return Ok(false);
        };
        slot.set_if_changed_by(Some(value), |left, right| {
            matches!((left, right), (Some(left), Some(right)) if left.same_property_value(right))
        });
        Ok(true)
    }
}
