use super::*;

impl Instance {
    pub(crate) fn row_template(&self) -> Option<&str> {
        self.0.row.as_ref().map(|row| row.root_key.as_str())
    }

    pub(super) fn in_row(&self, element: &Element) -> bool {
        self.0
            .row
            .as_ref()
            .is_some_and(|row| row.root_key == element.key)
    }

    pub(super) fn row_parameter(&self, name: &str) -> Result<Value> {
        if let Some(row) = &self.0.row {
            if row.item == name {
                return Ok(row.context.item());
            }
            if row.index.as_deref() == Some(name) {
                return Ok(Value::Int(row.context.index()));
            }
        }
        self.row_owner()
            .ok_or_else(|| evaluation(format!("unknown row parameter {name}")))?
            .row_parameter(name)
    }

    #[expect(
        clippy::expect_used,
        reason = "allocate_scope initializes children before publishing the instance"
    )]
    pub(crate) fn children(&self) -> &BTreeMap<String, Instance> {
        self.0
            .children
            .get()
            .expect("initialized instance children")
    }

    fn with_row_model<R>(
        &self,
        field: &RowField,
        identity_read: bool,
        action: impl FnOnce(&Self, &RowScope, &Model, bool) -> Result<R>,
    ) -> Result<R> {
        let row = self
            .0
            .row
            .as_ref()
            .ok_or_else(|| evaluation("row binding has no row scope"))?;
        let owner = self
            .row_owner()
            .ok_or_else(|| evaluation("row binding has no live model owner"))?;
        if row.item != field.item {
            return owner.with_row_model(field, identity_read, action);
        }
        let template = owner
            .definition()
            .root
            .find_key(&row.root_key)
            .ok_or_else(|| evaluation("row template is missing"))?;
        let repeat = template
            .repeat
            .as_ref()
            .ok_or_else(|| evaluation("row model is missing"))?;
        let scene = repeat.scene_repeater.is_some();
        let state = owner.repeat_state(template);
        let model = if scene && identity_read {
            state.scene_row_model(&owner, repeat)?
        } else {
            state.row_model(&owner, repeat)?
        };
        action(&owner, row, &model, scene)
    }

    fn read_row_field_from(
        field: &RowField,
        row: &RowScope,
        model: &Model,
    ) -> Result<Option<Value>> {
        Ok(match model {
            Model::Records(records) => row
                .context
                .read_from(records.model(), |record| {
                    if field.path.is_empty() {
                        Some(Value::Record(record.clone()))
                    } else {
                        record.field_path(&field.path).cloned()
                    }
                })
                .flatten(),
            Model::Strings(strings) if field.path.is_empty() => row
                .context
                .read_from(strings, |text| Value::String(text.clone())),
            _ => return Err(evaluation("invalid row link")),
        })
    }

    pub(super) fn scene_model_write_allowed(&self, owner: &str) -> Result<bool> {
        use xrack_syntax::builtins::{SCENE_REPEATER_MODEL_ACCESS, SCENE_REPEATER_READ_WRITE};
        let access = Member::new(owner, SCENE_REPEATER_MODEL_ACCESS);
        if !self.definition().properties.contains_key(&access) {
            return Ok(true);
        }
        Ok(
            matches!(self.read(&access)?, Value::String(value) if value == SCENE_REPEATER_READ_WRITE),
        )
    }

    pub(super) fn read_row_field(&self, field: &RowField) -> Result<Option<Value>> {
        self.with_row_model(field, true, |_, row, model, scene| {
            if let Some(snapshot) = row.context.detached_item() {
                return Ok(if field.path.is_empty() {
                    Some(snapshot)
                } else if let Value::Record(record) = snapshot {
                    record.field_path(&field.path).cloned()
                } else {
                    None
                });
            }
            if !scene {
                return Self::read_row_field_from(field, row, model);
            }
            Ok(match model {
                Model::Records(records) => row
                    .context
                    .read_live_scene_row(records.model(), |record| {
                        if field.path.is_empty() {
                            Some(Value::Record(record.clone()))
                        } else {
                            record.field_path(&field.path).cloned()
                        }
                    })
                    .flatten(),
                Model::Strings(strings) if field.path.is_empty() => row
                    .context
                    .read_live_scene_row(strings, |text| Value::String(text.clone())),
                _ => return Err(evaluation("invalid Repeater3D row link")),
            })
        })
    }

    fn edit_field_matches(
        field: &RowField,
        model: &Model,
        index: usize,
        key: xrack_runtime::RowKey,
        expected: xrack_runtime::PropertyRef<'_>,
    ) -> bool {
        match model {
            Model::Records(records) => records.model().row_matches(index, key, |record| {
                record.field_path(&field.path).map(Value::property_ref) == Some(expected)
            }),
            Model::Strings(strings) if field.path.is_empty() => strings.row_matches(
                index,
                key,
                |text| matches!(expected, xrack_runtime::PropertyRef::String(value) if value == text),
            ),
            _ => false,
        }
    }

    pub(super) fn write_row_field(
        &self,
        field: &RowField,
        expected: Option<xrack_runtime::PropertyRef<'_>>,
        value: Value,
    ) -> Result<bool> {
        self.prepare_row_field_write(
            field,
            expected,
            value,
            || Ok(true),
            |_, _, _, _, history| history().map(Some),
        )
    }

    pub(crate) fn prepare_row_field_write(
        &self,
        field: &RowField,
        expected: Option<xrack_runtime::PropertyRef<'_>>,
        value: Value,
        available: impl FnOnce() -> Result<bool>,
        prepare: impl FnOnce(
            &Self,
            Option<&Element>,
            &Model,
            &dyn Fn() -> bool,
            &dyn Fn() -> Result<bool>,
        ) -> Result<Option<bool>>,
    ) -> Result<bool> {
        self.with_row_model(field, false, |owner, row, model, _| {
            if let Some(scene) = owner
                .definition()
                .root
                .find_key(&row.root_key)
                .and_then(|template| template.repeat.as_ref())
                .and_then(|repeat| repeat.scene_repeater.as_deref())
                && !owner.scene_model_write_allowed(scene)?
            {
                return Ok(false);
            }
            let field_current = || {
                expected.is_none_or(|expected| {
                    model
                        .index_of_source_key(row.context.key(), row.context.index() as usize)
                        .is_some_and(|index| {
                            Self::edit_field_matches(
                                field,
                                model,
                                index,
                                row.context.key(),
                                expected,
                            )
                        })
                })
            };
            let view = owner
                .definition()
                .root
                .editor_view_for_template(&row.root_key);
            let table = view.filter(|view| view.table.is_some());
            let target;
            let (model, state, history) = if let Some(table) = table {
                let record_history = table.table_history_configured();
                let rows = || {
                    owner
                        .editable_table_view_model(table)?
                        .map(|model| model.table_rows())
                        .transpose()
                };
                let prepare = || {
                    prepare(owner, view, model, &field_current, &|| {
                        Ok(record_history && owner.table_history_enabled(table)?)
                    })
                };
                let edit = if let Some(expected) = expected {
                    row.context.try_table_edit_target_matching(
                        rows,
                        |target| {
                            Self::edit_field_matches(
                                field,
                                target.rows.source(),
                                target.index,
                                target.key,
                                expected,
                            )
                        },
                        available,
                        prepare,
                    )?
                } else {
                    row.context.try_table_edit_target_for_field(
                        rows,
                        |target| Self::read_row_field_from(field, row, target.rows.source()),
                        || if available()? { prepare() } else { Ok(None) },
                    )?
                };
                let Some((resolved, history)) = edit else {
                    return Ok(false);
                };
                target = resolved;
                (
                    target.rows.source(),
                    record_history.then(|| owner.repeat_state(table)),
                    history,
                )
            } else {
                if !field_current()
                    || !available()?
                    || !field_current()
                    || prepare(owner, view, model, &field_current, &|| Ok(false))?.is_none()
                {
                    return Ok(false);
                }
                (model, None, false)
            };
            match (model, value) {
                (Model::Strings(model), Value::String(value)) if field.path.is_empty() => {
                    let update = |text: &String| {
                        if expected.is_none_or(
                            |expected| matches!(expected, xrack_runtime::PropertyRef::String(value) if value == text),
                        ) {
                            Some(value)
                        } else {
                            None
                        }
                    };
                    let project = |text: &String| Value::String(text.clone());
                    if let Some(state) = state {
                        Ok(row.context.update_projected_in_with_history(
                            model,
                            &state.table_state().string_history,
                            history,
                            update,
                            table_edit::capture_string,
                            project,
                        ))
                    } else {
                        Ok(row.context.update_projected_in(model, update, project))
                    }
                }
                (Model::Records(records), value) => {
                    let update = |record: &xrack_runtime::RecordValue| {
                        if expected.is_some() && record.field_path(&field.path).map(Value::property_ref) != expected {
                            return None;
                        }
                        if field.path.is_empty() {
                            match value {
                                Value::Record(replacement)
                                    if replacement.name() == record.name() =>
                                {
                                    Some(replacement)
                                }
                                _ => None,
                            }
                        } else {
                            record.with_field(&field.path, value)
                        }
                    };
                    let project =
                        |record: &xrack_runtime::RecordValue| Value::Record(record.clone());
                    if let Some(state) = state {
                        Ok(row.context.update_projected_in_with_history(
                            records.model(),
                            &state.table_state().history,
                            history,
                            update,
                            |before, after, patch| {
                                patch.record_changes_with(before, after, |name| {
                                    self.program().is_enum_record(name)
                                })
                            },
                            project,
                        ))
                    } else {
                        Ok(row
                            .context
                            .update_projected_in(records.model(), update, project))
                    }
                }
                _ => Err(evaluation("invalid row link value")),
            }
        })
    }
}
