use crate::{Element, Error, Instance, Member, Result};
use xrack_runtime::{ControlAction, DialogEvent, InputRoute, Node, Value};

pub(crate) struct Membership {
    pub(crate) group: String,
    pub(crate) value: String,
}

impl Instance {
    pub(crate) fn read_button_checked(&self, target: &str) -> Result<bool> {
        let (owner, button) = self.element_owner(target)?;
        if let Some(action) = &button.action {
            let (owner, action) = owner.element_owner(action)?;
            let group = owner.action_group(action)?;
            if let Some((group_owner, group, value)) =
                group.filter(|(_, group, _)| !group.non_exclusive)
            {
                return Ok(owner.action_flag(action, "checkable", true)?
                    && group_owner.action_group_value(&group.key)? == Value::String(value.into()));
            }
            return Ok(owner.control_value(action, "checked")? == Some(Value::Bool(true)));
        }
        if button
            .button_group
            .as_ref()
            .is_some_and(|group| group.check_property.is_none())
        {
            return owner.group_option_checked(button);
        }
        Ok(owner.control_value(button, "checked")? == Some(Value::Bool(true)))
    }

    pub(crate) fn toggle_button(&self, target: &str) -> Result<()> {
        let (owner, button) = self.element_owner(target)?;
        if let Some(action) = &button.action {
            let (owner, action) = owner.element_owner(action)?;
            if let Some((owner, group, value)) = owner.action_group(action)?
                && !group.non_exclusive
            {
                let Value::String(current) = owner.action_group_value(&group.key)? else {
                    return Err(Error::Evaluation("invalid ActionGroup selection".into()));
                };
                if let Some(next) =
                    xrack_runtime::toggled_button_group_value(&current, value.into())
                {
                    owner.set_control_value(group, "current-value", next.into())?;
                }
                return Ok(());
            }
            let checked = owner.control_value(action, "checked")? == Some(Value::Bool(true));
            owner.set_control_value(action, "checked", (!checked).into())?;
        } else if button.is_exclusive_push_option() {
            owner.toggle_group_option(button)?;
        } else {
            let checked = owner.control_value(button, "checked")? == Some(Value::Bool(true));
            owner.set_control_value(button, "checked", (!checked).into())?;
        }
        Ok(())
    }

    pub(crate) fn action_group_value(&self, key: &str) -> Result<Value> {
        self.read(&Member::new(key, "current-value"))
    }

    fn action_group<'a>(
        &'a self,
        element: &'a Element,
    ) -> Result<Option<(Self, &'a Element, &'a str)>> {
        element
            .action_group
            .as_ref()
            .map(|membership| {
                let (owner, group) = self.element_owner(&membership.group)?;
                Ok((owner, group, membership.value.as_str()))
            })
            .transpose()
    }

    fn action_flag(&self, element: &Element, property: &str, default: bool) -> Result<bool> {
        Ok(match self.binding_value(element, property)? {
            Some(Value::Bool(value)) => value,
            _ => default,
        })
    }

    fn action_enabled(
        &self,
        element: &Element,
        group: Option<&(Self, &Element, &str)>,
    ) -> Result<bool> {
        if let Some((owner, group, _)) = group
            && !owner.action_flag(group, "enabled", true)?
        {
            return Ok(false);
        }
        self.action_flag(element, "enabled", true)
    }

    pub(crate) fn present_action(&self, target: &str, node: &mut Node) -> Result<bool> {
        let (owner, element) = self.element_owner(target)?;
        let identity = owner
            .0
            .actions
            .get(target)
            .ok_or_else(|| Error::Evaluation(format!("unmounted action {target}")))?;
        let group = owner.action_group(element)?;
        let exclusive = group.as_ref().filter(|(_, group, _)| !group.non_exclusive);
        let enabled = identity.try_present_with(
            node,
            || owner.action_flag(element, "checkable", exclusive.is_some()),
            || owner.action_enabled(element, group.as_ref()),
            |checkable| {
                Ok(if let Some((owner, group, value)) = exclusive {
                    checkable
                        && owner.action_group_value(&group.key)? == Value::String((*value).into())
                } else {
                    owner.control_value(element, "checked")? == Some(Value::Bool(true))
                })
            },
        )?;
        for name in ["text", "shortcut", "icon"] {
            if let Some(value) = owner.binding_value(element, name)? {
                // Presentation copies the action's fields onto controls whose
                // own public declarations may not expose a shortcut or icon.
                let source = xrack_runtime::ItemKind::Action;
                let id = xrack_runtime::PropertyId::parse(name)
                    .ok_or_else(|| Error::Evaluation(format!("unknown action input {name}")))?;
                let input = xrack_runtime::InputField::resolve(source, id)
                    .convert(source, value)
                    .map_err(|err| Error::Evaluation(err.to_string()))?;
                node.write_input(id, input);
            }
        }
        Ok(enabled)
    }

    pub(crate) fn activate_action(
        &self,
        presentation: &Element,
        target: &str,
        input: Option<InputRoute<'_>>,
    ) -> Result<bool> {
        let (owner, element) = self.element_owner(target)?;
        let group = owner.action_group(element)?;
        let exclusive = group.as_ref().filter(|(_, group, _)| !group.non_exclusive);
        let Some(next) = xrack_runtime::try_prepare_action_activation(
            || {
                Ok(owner.action_enabled(element, group.as_ref())?
                    && (input.is_some()
                        || self.row_template().is_some()
                        || self.element_allows_editing(presentation)?))
            },
            || owner.action_flag(element, "checkable", exclusive.is_some()),
            || {
                Ok(exclusive.is_none()
                    && owner.control_value(element, "checked")? == Some(Value::Bool(true)))
            },
        )?
        else {
            return Ok(false);
        };
        if input.is_some_and(|input| !input.is_current()) {
            return Ok(false);
        }
        if let Some(next) = next {
            if let Some((owner, group, value)) = exclusive {
                owner.set_control_value(group, "current-value", Value::String((*value).into()))?;
            } else {
                owner.set_control_value(element, "checked", next.into())?;
            }
        }
        owner.handler(element, "activated", &[])?;
        if let Some((owner, group, value)) = group {
            owner.handler(group, "activated", &[Value::String(value.into())])?;
        }
        Ok(true)
    }

    pub(crate) fn activate_menu_item(
        &self,
        element: &Element,
        input: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        let Some(next) = xrack_runtime::try_prepare_action_activation(
            || self.element_allows_routed_input(element, input),
            || self.action_flag(element, "checkable", false),
            || Ok(self.control_value(element, "checked")? == Some(Value::Bool(true))),
        )?
        else {
            return Ok(false);
        };
        if !input.is_current() {
            return Ok(false);
        }
        if let Some(next) = next {
            self.set_control_value(element, "checked", next.into())?;
        }
        self.handler(element, "activated", &[])?;
        Ok(true)
    }

    pub(crate) fn activate_checkable_button(
        &self,
        element: &Element,
        input: Option<InputRoute<'_>>,
    ) -> Result<bool> {
        let Some(next) = xrack_runtime::try_prepare_action_activation(
            || {
                Ok(match input {
                    Some(input) => Ok(input.is_current()),
                    None => self.item_delegate_available(element),
                }? && self.check_group_member_enabled(element)?)
            },
            || Ok(element.button_group.is_some() || self.action_flag(element, "checkable", false)?),
            || Ok(self.control_value(element, "checked")? == Some(Value::Bool(true))),
        )?
        else {
            return Ok(false);
        };
        if input.is_some_and(|input| !input.is_current()) {
            return Ok(false);
        }
        if let Some(checked) = next {
            if !self.set_control_value(element, "checked", checked.into())? {
                return Ok(false);
            }
            self.handler(element, "toggled", &[])?;
        }
        Ok(self.handler(element, "clicked", &[])? || next.is_some())
    }

    pub(crate) fn change_expander(
        &self,
        element: &Element,
        input: Option<InputRoute<'_>>,
        requested: Option<bool>,
    ) -> Result<bool> {
        let Some(expanded) = xrack_runtime::try_prepare_expander_change(input, requested, || {
            Ok::<_, Error>(self.control_value(element, "expanded")? == Some(Value::Bool(true)))
        })?
        else {
            return Ok(false);
        };
        self.set_control_value(element, "expanded", expanded.into())?;
        self.handler(element, "expanded-changed", &[expanded.into()])?;
        Ok(true)
    }

    pub(crate) fn toggle_group_box(
        &self,
        element: &Element,
        input: Option<InputRoute<'_>>,
    ) -> Result<bool> {
        let Some(checked) = xrack_runtime::try_prepare_group_box_toggle(
            input,
            || self.action_flag(element, "checkable", false),
            || Ok(self.control_value(element, "checked")? != Some(Value::Bool(false))),
        )?
        else {
            return Ok(false);
        };
        self.set_control_value(element, "checked", checked.into())?;
        self.handler(element, "toggled", &[checked.into()])?;
        Ok(true)
    }

    pub(crate) fn dialog_action(
        &self,
        element: &Element,
        action: ControlAction,
        input: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        DialogEvent::try_deliver(
            action,
            input,
            || Ok(self.control_value(element, "open")? == Some(Value::Bool(true))),
            || {
                self.set_control_value(element, "open", false.into())
                    .map(|_| ())
            },
            |event| self.handler(element, event.handler(), &[]).map(|_| ()),
        )
    }
}
