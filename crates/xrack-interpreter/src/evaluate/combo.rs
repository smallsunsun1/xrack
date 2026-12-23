use super::*;

impl Instance {
    fn record_combo_model(&self, combo: &RecordCombo) -> Result<xrack_runtime::RecordList> {
        let Value::RecordList(model) = self.evaluate(&combo.model, &[])? else {
            return Err(evaluation("expected a record ComboBox model"));
        };
        self.program().validate_live_record_list(&model)?;
        Ok(model)
    }

    pub(crate) fn combo_items(
        &self,
        element: &Element,
        combo: &RecordCombo,
    ) -> Result<xrack_runtime::ComboItems> {
        let cache = self
            .0
            .combo_items
            .borrow_mut()
            .entry(element.key.clone())
            .or_default()
            .clone();
        cache.try_get(|| {
            let model = self.record_combo_model(combo)?.model().clone();
            let label = combo.label.clone();
            let value = combo.value.clone();
            let enabled = combo.enabled.clone();
            Ok(xrack_runtime::ComboItems::with_enabled(
                model,
                move |record| match record.field_path(&label) {
                    Some(Value::String(text)) => text.as_str(),
                    _ => "",
                },
                move |record| {
                    record
                        .field_path(&value)
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::new()))
                },
                move |record| {
                    enabled
                        .as_ref()
                        .is_none_or(|path| record.field_path(path) == Some(&Value::Bool(true)))
                },
            ))
        })
    }

    pub(super) fn render_combo(
        &self,
        element: &Element,
        combo: &RecordCombo,
        node: &mut Node,
    ) -> Result<()> {
        let items = self.combo_items(element, combo)?;
        if matches!(
            node.kind.behavior(),
            xrack_runtime::ControlBehavior::WheelSelection
        ) {
            items.populate_tumbler(node);
        } else {
            items.populate_scene(node);
        }
        Ok(())
    }

    fn combo_state_model(&self, element: &Element) -> Result<xrack_runtime::ComboStateModel> {
        use xrack_runtime::{ComboStateModel, VecModel};
        let model = if let Some(combo) = &element.record_combo {
            let items = self.combo_items(element, combo)?;
            if matches!(
                element.visual,
                Visual::Builtin(ItemKind::Tumbler | ItemKind::PathView)
            ) {
                ComboStateModel::Tumbler(items)
            } else {
                ComboStateModel::Records(items)
            }
        } else {
            ComboStateModel::Strings(match self.binding_value(element, "model")? {
                Some(Value::StringModel(model)) => model,
                Some(Value::StringList(items)) => VecModel::from(items),
                None => VecModel::default(),
                _ => return Err(evaluation("expected a string ComboBox model")),
            })
        };
        Ok(model)
    }

    pub(super) fn read_combo_state(&self, member: &Member, fallback: &Value) -> Result<Value> {
        let (owner, element) = self.element_owner(&member.owner)?;
        let property = member.name.as_str();
        if property == "edit-text"
            && let Some(draft) = owner.control_value(element, "edit-text")?
        {
            return Ok(draft);
        }
        let stored = element.selection_property();
        if property == "current-value" && stored == "current-value" {
            return Ok(owner
                .control_value(element, stored)?
                .unwrap_or_else(|| fallback.clone()));
        }
        let model = owner.combo_state_model(element)?;
        if property == "count" {
            return Ok(Value::Int(model.count() as i64));
        }
        let selection = owner.control_value(element, stored)?;
        let index = if stored == "current-value" {
            model.selected_index(0, selection.as_ref())
        } else {
            let raw = match selection {
                Some(Value::Int(index)) => index,
                _ => 0,
            };
            model.selected_index(raw, None)
        };
        Ok(match property {
            "current-index" => Value::Int(index.map_or(-1, |index| index as i64)),
            "current-value" => index
                .and_then(|index| model.value_at(index))
                .unwrap_or_else(|| fallback.clone()),
            _ => Value::String(
                index
                    .and_then(|index| model.text_at(index))
                    .unwrap_or_default(),
            ),
        })
    }

    pub(super) fn combo_action(
        &self,
        element: &Element,
        node: &Node,
        action: ControlAction,
        route: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        use xrack_runtime::{ComboEditor, ComboUpdate, try_prepare_combo_input_with_live_draft};

        let property = element.selection_property();
        let input = try_prepare_combo_input_with_live_draft(
            node,
            action,
            || self.element_allows_routed_input(element, route),
            || self.table_flag(element, "editable", false),
            || self.combo_model_current(element, node),
            || {
                if !self.combo_draft_current(element, node, || Ok(true))? {
                    return Ok(false);
                }
                self.check_text_submission(element, xrack_runtime::text_input_value(node))
            },
        )?;
        if !route.is_current() {
            return Ok(false);
        }
        let Some(input) = input else {
            return Ok(false);
        };
        let can_adopt = input.accepts_unmatched_text()
            && element.handlers.contains_key("accepted")
            && (property != "current-value" || element.record_combo.is_some());
        let by_value = property == "current-value";
        let editor = match element.control("edit-text") {
            None => ComboEditor::None,
            Some(control) if control.omit_default => ComboEditor::Default,
            Some(_) => ComboEditor::Explicit,
        };
        let finish_handle = element
            .handlers
            .contains_key("editing-finished")
            .then(|| self.focus_handle(&element.key))
            .transpose()?;
        let before = if finish_handle
            .as_ref()
            .is_some_and(|handle| handle.has_editor_changes())
        {
            match self.read_combo_state(
                &Member::new(&element.key, "edit-text"),
                &Value::String(String::new()),
            )? {
                Value::String(text) => Some(text),
                _ => None,
            }
        } else {
            None
        };
        if !route.is_current() {
            return Ok(false);
        }
        let mut finished = None;
        let applied =
            input.try_apply(editor, by_value, element.record_combo.is_some(), |update| {
                match update {
                    ComboUpdate::Select(selection) => {
                        let value = if by_value {
                            selection.value.clone()
                        } else {
                            Value::Int(selection.index as i64)
                        };
                        return self.update_control(element, node, property, value);
                    }
                    ComboUpdate::ClearIndex => {
                        self.update_control(element, node, property, Value::Int(-1))?;
                    }
                    ComboUpdate::SetFreeText(text) => {
                        self.update_control(
                            element,
                            node,
                            property,
                            Value::String(text.to_owned()),
                        )?;
                    }
                    ComboUpdate::SetEditText(text) => {
                        self.update_control(
                            element,
                            node,
                            "edit-text",
                            Value::String(text.to_owned()),
                        )?;
                    }
                    ComboUpdate::ResetEditText => {
                        self.0.controls[&Member::new(&element.key, "edit-text")].reset();
                    }
                    ComboUpdate::FinishEdit { text, accepted } => {
                        if let Some((handle, before)) =
                            finish_handle.as_ref().zip(before.as_deref())
                            && handle.take_editor_changes(before)
                        {
                            finished = Some((
                                text.to_owned(),
                                accepted || self.check_text_submission(element, text)?,
                            ));
                        }
                    }
                    ComboUpdate::Selected(label) => {
                        self.handler(element, "selected", &[Value::String(label.to_owned())])?;
                    }
                    ComboUpdate::ValueSelected(value) => {
                        self.handler(element, "value-selected", std::slice::from_ref(value))?;
                    }
                    ComboUpdate::Accepted(text) => {
                        if can_adopt {
                            let selection = xrack_runtime::try_resolve_combo_after_accept(
                                text,
                                || {
                                    if !matches!(self.control_value(element, "edit-text")?, Some(Value::String(draft)) if draft == text) {
                                        return Ok(None);
                                    }
                                    self.control_value(element, property)
                                },
                                || {
                                    self.handler(element, "accepted", &[Value::String(text.to_owned())])?;
                                    Ok(())
                                },
                                || Ok(self.element_allows_routed_input(element, route)?
                                    && self.table_flag(element, "editable", false)?),
                                || self.combo_state_model(element),
                            )?;
                            if let Some(selection) = selection {
                                let value = if by_value {
                                    selection.value
                                } else {
                                    Value::Int(selection.index as i64)
                                };
                                self.update_control(element, node, property, value)?;
                            }
                        } else {
                            self.handler(element, "accepted", &[Value::String(text.to_owned())])?;
                        }
                    }
                }
                Ok(true)
            })?;
        if applied && let Some((text, acceptable)) = finished {
            self.handler(
                element,
                "editing-finished",
                &[text.into(), acceptable.into()],
            )?;
        }
        Ok(applied)
    }

    pub(super) fn combo_model_current(&self, element: &Element, node: &Node) -> Result<bool> {
        use xrack_runtime::combo_model_is_current;
        if let Some(combo) = &element.record_combo {
            let model = self.record_combo_model(combo)?;
            return Ok(combo_model_is_current(node, model.model()));
        }
        match self.binding_value(element, "model")? {
            Some(Value::StringModel(model)) => Ok(combo_model_is_current(node, &model)),
            None => Ok(true),
            _ => Err(evaluation("expected a string ComboBox model")),
        }
    }

    pub(super) fn combo_draft_current(
        &self,
        element: &Element,
        node: &Node,
        model_current: impl FnOnce() -> Result<bool>,
    ) -> Result<bool> {
        if element.control("edit-text").is_none() {
            return Ok(false);
        }
        let draft = match self.control_value(element, "edit-text")? {
            Some(Value::String(text)) => Some(text),
            None => None,
            _ => return Err(evaluation("expected ComboBox draft text")),
        };
        node.try_combo_draft_is_current(draft, || {
            if !model_current()? {
                return Ok(false);
            }
            let name = element.selection_property();
            Ok(self
                .control_value(element, name)?
                .is_some_and(|value| node.combo_selection_is_current(name, &value)))
        })
    }
}
