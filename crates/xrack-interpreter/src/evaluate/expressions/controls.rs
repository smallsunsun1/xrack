use super::*;

impl Instance {
    pub(super) fn eval_text_validity(&self, target: &str) -> Result<Value> {
        let (owner, element) = self.element_owner(target)?;
        let Some(text) = owner.text_validation_draft(element)? else {
            return Ok(Value::InputValidity(xrack_runtime::InputValidity::Invalid));
        };
        owner
            .check_text_validity(element, &text)
            .map(Value::InputValidity)
    }

    pub(super) fn eval_image_playback_read(&self, member: &Member) -> Result<Value> {
        let slot = self.playback_slot(&member.owner);
        let metric = match member.name.as_str() {
            "current-frame" => slot.current_frame(),
            "frame-count" => slot.frame_count(),
            _ => return Err(evaluation("invalid image playback metric")),
        };
        Ok(Value::Int(metric))
    }

    pub(super) fn eval_pointer_buttons(&self, items: &[Expr], args: &[Value]) -> Result<Value> {
        let buttons = self
            .arguments(items, args)?
            .into_iter()
            .map(|value| match value {
                Value::PointerButton(button) => Ok(button),
                _ => Err(evaluation("expected a pointer button")),
            })
            .collect::<Result<xrack_runtime::PointerButtons>>()?;
        Ok(Value::PointerButtons(buttons))
    }

    pub(super) fn eval_text_selection_read(&self, member: &Member) -> Result<Value> {
        let handle = self.focus_handle(&member.owner)?;
        Ok(match member.name.as_str() {
            "cursor-offset" => Value::Int(handle.cursor_offset()),
            "selection-start-offset" => Value::Int(handle.selection_start_offset()),
            "selection-end-offset" => Value::Int(handle.selection_end_offset()),
            "selected-text" => Value::String(handle.selected_text()),
            _ => return Err(evaluation("invalid text selection property")),
        })
    }

    pub(super) fn eval_text_command_available(&self, member: &Member) -> Result<Value> {
        let handle = self.focus_handle(&member.owner)?;
        Ok(Value::Bool(match member.name.as_str() {
            "can-undo" => handle.can_undo(),
            "can-redo" => handle.can_redo(),
            "can-cut" => handle.can_cut(),
            "can-copy" => handle.can_copy(),
            _ => return Err(evaluation("invalid text command property")),
        }))
    }

    pub(super) fn eval_focus_read(&self, member: &Member) -> Result<Value> {
        let handle = self.focus_handle(&member.owner)?;
        Ok(Value::Bool(match member.name.as_str() {
            "has-focus" => handle.has_focus(),
            "focus-within" => handle.focus_within(),
            "visual-focus" => handle.visual_focus(),
            "input-method-composing" => handle.input_method_composing(),
            _ => return Err(evaluation("invalid focus property")),
        }))
    }

    pub(super) fn eval_combo_popup_read(&self, target: &str, open: bool) -> Result<Value> {
        let handle = self
            .0
            .combo_popups
            .get(target)
            .ok_or_else(|| evaluation("missing ComboBox popup target"))?;
        Ok(if open {
            Value::Bool(handle.popup_open())
        } else {
            Value::Int(handle.highlighted_index())
        })
    }

    pub(super) fn eval_navigation_count(&self, group: &str) -> Result<Value> {
        let (owner, group) = self.element_owner(group)?;
        let count = if let Some(page) = group.children.first()
            && let Some(repeat) = &page.repeat
        {
            if repeat.empty {
                0
            } else {
                owner
                    .repeat_state(page)
                    .row_model(&owner, repeat)?
                    .row_count()
                    .min(4096)
            }
        } else {
            group.children.len()
        };
        Ok(Value::Int(count as i64))
    }

    pub(super) fn eval_navigation_index(&self, group: &str) -> Result<Value> {
        let (owner, group) = self.element_owner(group)?;
        Ok(Value::Int(
            owner
                .navigation_choice(group)?
                .map_or(-1, |index| index as i64),
        ))
    }

    pub(super) fn eval_toggle_state_read(&self, member: &Member) -> Result<Value> {
        let (owner, control) = self.element_owner(&member.owner)?;
        let state = owner.toggle_check_state(control)?;
        Ok(if member.name == "checked" {
            Value::Bool(state == xrack_runtime::CheckState::Checked)
        } else {
            Value::CheckState(state)
        })
    }

    pub(super) fn eval_numeric_value_read(&self, member: &Member) -> Result<Value> {
        let (owner, control) = self.element_owner(&member.owner)?;
        Ok(owner
            .control_value(control, &member.name)?
            .unwrap_or_else(|| {
                if matches!(control.visual, Visual::Builtin(ItemKind::SpinBox)) {
                    Value::Int(0)
                } else {
                    Value::Float(0.0)
                }
            }))
    }

    pub(super) fn eval_button_pressed(&self, target: &str) -> Result<Value> {
        let (owner, element) = self.element_owner(target)?;
        let handle = owner
            .0
            .button_presses
            .get(&element.key)
            .ok_or_else(|| evaluation("missing button press state"))?;
        Ok(Value::Bool(handle.pressed()))
    }
}
