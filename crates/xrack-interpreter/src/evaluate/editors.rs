use super::*;

impl Instance {
    fn editor_decimal_separator(&self, element: &Element) -> Result<char> {
        Ok(match self.binding_value(element, "decimal-separator")? {
            Some(Value::String(separator)) if separator == "," => ',',
            _ => '.',
        })
    }

    fn editor_maximum_length(&self, element: &Element) -> Result<Option<i64>> {
        Ok(match self.binding_value(element, "maximum-length")? {
            Some(Value::Int(limit)) => Some(limit),
            _ => None,
        })
    }

    pub(super) fn text_acceptance(&self, element: &Element) -> Result<bool> {
        let Some(text) = self.text_validation_draft(element)? else {
            return Ok(false);
        };
        self.check_text_submission(element, &text)
    }

    pub(super) fn text_validation_draft(&self, element: &Element) -> Result<Option<String>> {
        let value = if matches!(element.visual, Visual::Builtin(ItemKind::ComboBox)) {
            if !self.visual_flag(element, "editable", false)? {
                return Ok(None);
            }
            Some(self.read_combo_state(
                &Member::new(&element.key, "edit-text"),
                &Value::String(String::new()),
            )?)
        } else {
            self.control_value(element, "text")?
        };
        Ok(Some(match value {
            Some(Value::String(text)) => text,
            _ => String::new(),
        }))
    }

    fn editor_minimum_length(&self, element: &Element) -> Result<i64> {
        Ok(match self.binding_value(element, "minimum-length")? {
            Some(Value::Int(limit)) => limit,
            _ => 0,
        })
    }

    fn editor_numeric_limits(
        &self,
        element: &Element,
        mode: xrack_runtime::InputType,
    ) -> Result<xrack_runtime::NumericTextLimits> {
        let bound = |name| -> Result<Option<f64>> {
            Ok(match self.binding_value(element, name)? {
                Some(Value::Float(value)) => Some(value),
                _ => None,
            })
        };
        Ok(xrack_runtime::NumericTextLimits {
            minimum: bound("minimum-value")?,
            maximum: bound("maximum-value")?,
            decimals: if mode == xrack_runtime::InputType::Decimal {
                match self.binding_value(element, "decimals")? {
                    Some(Value::Int(limit)) => Some(limit),
                    _ => None,
                }
            } else {
                None
            },
        })
    }

    pub(super) fn check_text_validity(
        &self,
        element: &Element,
        text: &str,
    ) -> Result<xrack_runtime::InputValidity> {
        xrack_runtime::try_text_input_validity(
            text,
            self.editor_input_type(element)?,
            || self.editor_decimal_separator(element),
            || self.editor_maximum_length(element),
            || self.editor_minimum_length(element),
            |mode| self.editor_numeric_limits(element, mode),
            || self.editor_format(element, "input-mask"),
            || self.editor_format(element, "input-pattern"),
            || self.visual_flag(element, "submit-when", true),
        )
    }

    pub(super) fn check_text_submission(&self, element: &Element, text: &str) -> Result<bool> {
        xrack_runtime::try_text_submission_with_mask(
            text,
            self.editor_input_type(element)?,
            || self.editor_decimal_separator(element),
            || self.editor_maximum_length(element),
            || self.editor_minimum_length(element),
            |mode| self.editor_numeric_limits(element, mode),
            || self.editor_format(element, "input-mask"),
            || {
                Ok(xrack_runtime::input_pattern_accepts(
                    &self.editor_format(element, "input-pattern")?,
                    text,
                ) && self.visual_flag(element, "submit-when", true)?)
            },
        )
    }

    fn editor_format(&self, element: &Element, name: &str) -> Result<String> {
        Ok(match self.binding_value(element, name)? {
            Some(Value::String(value)) => value,
            _ => String::new(),
        })
    }

    pub(super) fn live_editor_allows(
        &self,
        element: &Element,
        node: &Node,
        text: &str,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        if node.kind == ItemKind::ComboBox {
            return node.try_prepare_combo_edit(
                input,
                || self.visual_flag(element, "editable", false),
                || {
                    if !self.combo_draft_current(element, node, || {
                        self.combo_model_current(element, node)
                    })? || self.editor_format(element, "input-mask")?
                        != node.text("input-mask").unwrap_or_default()
                        || self.editor_format(element, "input-pattern")?
                            != node.text("input-pattern").unwrap_or_default()
                    {
                        return Ok(false);
                    }
                    node.try_allows_text_edit_with(
                        text,
                        self.editor_input_type(element)?,
                        || self.editor_decimal_separator(element),
                        || self.editor_maximum_length(element),
                    )
                },
            );
        }
        if !xrack_runtime::is_text_input(node.kind) {
            return Ok(false);
        }
        node.try_prepare_text_edit(
            input,
            || Ok(!self.visual_flag(element, "read-only", false)?),
            || match self.control_value(element, "text")? {
                Some(Value::String(text)) => Ok(text),
                _ => Err(evaluation("expected text editor value")),
            },
            || {
                if self.editor_format(element, "input-mask")?
                    != node.text("input-mask").unwrap_or_default()
                    || self.editor_format(element, "input-pattern")?
                        != node.text("input-pattern").unwrap_or_default()
                {
                    return Ok(false);
                }
                let mode = if matches!(
                    node.kind.behavior(),
                    xrack_runtime::ControlBehavior::TextEntry
                ) {
                    self.editor_input_type(element)?
                } else {
                    xrack_runtime::InputType::Text
                };
                node.try_allows_text_edit_with(
                    text,
                    mode,
                    || self.editor_decimal_separator(element),
                    || self.editor_maximum_length(element),
                )
            },
        )
    }

    pub(super) fn search_control(
        &self,
        element: &Element,
        node: &Node,
        action: ControlAction,
        route: xrack_runtime::InputRoute<'_>,
    ) -> Result<bool> {
        let input = xrack_runtime::SearchInput::try_from_control(
            node,
            action,
            || self.element_allows_routed_input(element, route),
            || Ok(!self.table_flag(element, "read-only", false)?),
            || match self.control_value(element, "text")? {
                Some(Value::String(text)) => Ok(text),
                None => Ok(String::new()),
                _ => Err(evaluation("expected search text")),
            },
            || match self.binding_value(element, "suggestions-for")? {
                Some(Value::String(query)) => Ok(Some(query)),
                None => Ok(None),
                _ => Err(evaluation("expected a search suggestion query")),
            },
            |index| match self.binding_value(element, "suggestions")? {
                Some(Value::StringModel(model)) => Ok(model.row(index)),
                Some(Value::StringList(items)) => Ok(items.get(index).cloned()),
                None => Ok(None),
                _ => Err(evaluation("expected a search suggestion list")),
            },
        )?;
        if !route.is_current() {
            return Ok(false);
        }
        match input {
            Some(input) => self.apply_search_input(element, node, input),
            None => Ok(false),
        }
    }

    fn apply_search_input(
        &self,
        element: &Element,
        node: &Node,
        input: xrack_runtime::SearchInput,
    ) -> Result<bool> {
        use xrack_runtime::SearchUpdate;

        input.try_apply(
            || self.table_flag(element, "live", false),
            |update| {
                let (event, text) = match update {
                    SearchUpdate::SetText(text) => {
                        return self.update_control(
                            element,
                            node,
                            "text",
                            Value::String(text.into()),
                        );
                    }
                    SearchUpdate::Edited(text) => ("edited", text),
                    SearchUpdate::Accepted(text) => ("accepted", text),
                    SearchUpdate::Selected(text) => ("selected", text),
                    SearchUpdate::Triggered(text) => ("search-triggered", text),
                };
                self.handler(element, event, &[Value::String(text.into())])?;
                Ok(true)
            },
        )
    }

    pub(super) fn editor_revision(&self, element: &Element) -> Result<i64> {
        let key = "document-revision";
        if let Some(states) = element.state_bindings.get(key)
            && let Some(Value::Int(value)) = self.input_state_value(states)?
        {
            return Ok(value);
        }
        Ok(match self.binding_value(element, key)? {
            Some(Value::Int(value)) => value,
            _ => 0,
        })
    }

    pub(super) fn edit_control(
        &self,
        element: &Element,
        node: &Node,
        text: String,
        input: InputRoute<'_>,
    ) -> Result<bool> {
        if node.kind == ItemKind::SearchField {
            return self.apply_search_input(element, node, xrack_runtime::SearchInput::Edit(text));
        }
        let combo = node.kind == ItemKind::ComboBox;
        let value = Value::String(text);
        if element.links.contains_key("styled-content") {
            let Some(Value::StyledText(current)) = self.control_value(element, "styled-content")?
            else {
                return Ok(false);
            };
            let Some(updated) =
                input
                    .event()
                    .styled_update(node, &current, self.editor_revision(element)?)
            else {
                return Ok(false);
            };
            let text_changed = current.text() != updated.text();
            let formatted = Value::StyledText(updated);
            if !input.is_current()
                || !self.update_control(element, node, "styled-content", formatted.clone())?
            {
                return Ok(false);
            }
            self.handler(element, "styled-edited", std::slice::from_ref(&formatted))?;
            if !text_changed {
                return Ok(true);
            }
        } else {
            let name = if combo { "edit-text" } else { "text" };
            if !self.update_control(element, node, name, value.clone())? {
                return Ok(false);
            }
        }
        if element.handlers.contains_key("editing-finished")
            && let Value::String(text) = &value
        {
            self.focus_handle(&element.key)?
                .record_editor_edit(xrack_runtime::text_input_value(node), text);
        }
        let typed = combo || xrack_runtime::is_multiline_text_input(node.kind);
        let args = std::slice::from_ref(&value);
        self.handler(element, "edited", if typed { args } else { &[] })?;
        Ok(true)
    }
}
