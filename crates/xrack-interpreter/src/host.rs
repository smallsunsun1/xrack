use crate::{
    Error, Instance, Member, Program, RecordList, RecordRowValidator, RecordSchemas, RecordValue,
    Result, Value, ValueType,
};
use std::{fmt::Display, rc::Rc};

/// An edit of a component's live record list. Replacing and moving preserve row identities.
pub enum RecordRowEdit {
    Insert(usize, RecordValue),
    Replace(usize, RecordValue),
    Remove(usize),
    Move { from: usize, to: usize },
}

impl Instance {
    /// Find the identity of a row in the record list currently bound to a public property.
    pub fn record_model_row_key(&self, name: &str, index: usize) -> Result<xrack_runtime::RowKey> {
        self.record_model(name)?
            .model()
            .row_key(index)
            .ok_or_else(|| {
                Error::Evaluation(format!("property {name}: row {index} is out of bounds"))
            })
    }

    /// Resolve a row identity against the currently bound record list.
    pub fn record_model_row_index(
        &self,
        name: &str,
        key: xrack_runtime::RowKey,
    ) -> Result<Option<usize>> {
        let list = self.record_model(name)?;
        if key.has_view_scope() {
            return Ok(None);
        }
        Ok(list.model().row_index(key))
    }

    /// Edit the model currently bound to a public writable record-list property.
    pub fn edit_record_rows(&self, name: &str, edit: RecordRowEdit) -> Result<()> {
        self.require_public(&Member::root(name), true)?;
        let list = self.record_model(name)?;
        if let RecordRowEdit::Insert(_, row) | RecordRowEdit::Replace(_, row) = &edit {
            self.validate_record_row(name, row)?;
        }
        let model = list.model();
        let len = model.len();
        let valid = match edit {
            RecordRowEdit::Insert(index, row) => model.insert(index, row),
            RecordRowEdit::Replace(index, row) => match model.row(index) {
                Some(current) if current == row => true,
                Some(_) => model.set_row(index, row),
                None => false,
            },
            RecordRowEdit::Remove(index) if index < len => {
                model.remove(index);
                model.len() < len
            }
            RecordRowEdit::Remove(_) => false,
            RecordRowEdit::Move { from, to } if from == to => from < len,
            RecordRowEdit::Move { from, to } => model.move_row(from, to),
        };
        if valid {
            Ok(())
        } else {
            Err(Error::Evaluation(format!(
                "property {name}: invalid row edit for a model with {len} rows"
            )))
        }
    }
}

pub(super) fn record_validator(records: Rc<RecordSchemas>) -> Rc<RecordRowValidator> {
    Rc::new(move |name, row| {
        validate_record(&records, name, row, &"").map_err(|error| error.to_string())
    })
}

impl Program {
    pub(super) fn is_enum_record(&self, name: &str) -> bool {
        self.records
            .get(name)
            .is_some_and(|schema| !schema.variants.is_empty())
    }

    /// Observe the validity of a model returned to a reactive host reader.
    pub(super) fn observe_host_value(
        &self,
        ty: &ValueType,
        value: &Value,
        context: impl Display,
    ) -> Result<()> {
        if let (ValueType::RecordList(name), Value::RecordList(list)) = (ty, value)
            && name.as_ref() == list.name()
        {
            return list
                .validate_rows(&self.record_validator)
                .map_err(|error| Error::Evaluation(format!("{context}{error}")));
        }
        self.validate_host_value(ty, value, context)
    }

    pub(super) fn validate_host_value(
        &self,
        ty: &ValueType,
        value: &Value,
        context: impl Display,
    ) -> Result<()> {
        match (ty, value) {
            (ValueType::Record(name), Value::Record(record)) => {
                validate_record(&self.records, name, record, &context)
            }
            (ValueType::RecordList(name), Value::RecordList(list))
                if name.as_ref() == list.name() =>
            {
                list.validate_rows_untracked(&self.record_validator)
                    .map_err(|error| Error::Evaluation(format!("{context}{error}")))
            }
            _ if ty.matches(value) => Ok(()),
            _ => Err(Error::Evaluation(format!("{context}: expected {ty:?}"))),
        }
    }

    pub(super) fn validate_live_record_list(&self, list: &RecordList) -> Result<()> {
        list.validate_rows(&self.record_validator)
            .map_err(|error| Error::Evaluation(format!("model {}{error}", list.name())))
    }

    pub(super) fn validate_live_record_list_untracked(&self, list: &RecordList) -> Result<()> {
        list.validate_rows_untracked(&self.record_validator)
            .map_err(|error| Error::Evaluation(format!("model {}{error}", list.name())))
    }

    /// A model lookup depends on the selected row, including its shape.
    pub(super) fn record_at(&self, list: RecordList, index: i64) -> Result<Option<RecordValue>> {
        let (name, model) = list.into_model();
        let Some(row) = model.into_row_at(index) else {
            return Ok(None);
        };
        validate_record(
            &self.records,
            &name,
            &row,
            &format_args!("model {name}[{index}]"),
        )?;
        Ok(Some(row))
    }

    pub(super) fn validate_callback_arguments(
        &self,
        name: &str,
        parameters: &[ValueType],
        arguments: &[Value],
    ) -> Result<()> {
        if arguments.len() != parameters.len() {
            return Err(Error::Evaluation(format!(
                "callback {name}: expected {} arguments, found {}",
                parameters.len(),
                arguments.len()
            )));
        }
        for (index, (ty, value)) in parameters.iter().zip(arguments).enumerate() {
            let argument = index + 1;
            self.validate_host_value(
                ty,
                value,
                format_args!("callback {name} argument {argument}"),
            )?;
        }
        Ok(())
    }

    pub(super) fn validate_callback_result(
        &self,
        name: &str,
        ty: Option<&ValueType>,
        value: Option<&Value>,
    ) -> Result<()> {
        match (ty, value) {
            (Some(ty), Some(value)) => {
                self.validate_host_value(ty, value, format_args!("callback {name} return value"))
            }
            (None, None) => Ok(()),
            _ => Err(Error::Evaluation(format!(
                "callback {name}: return value does not match its declaration"
            ))),
        }
    }
}

pub(super) fn enum_index(record: &RecordValue) -> Option<usize> {
    match record.field(xrack_syntax::ast::ENUM_TAG_FIELD)? {
        Value::Int(index) => usize::try_from(*index).ok(),
        _ => None,
    }
}

fn validate_record(
    records: &RecordSchemas,
    name: &str,
    record: &RecordValue,
    path: &dyn Display,
) -> Result<()> {
    if record.name() != name {
        return Err(Error::Evaluation(format!(
            "{path}: expected record {name}, found {}",
            record.name()
        )));
    }
    let schema = records
        .get(name)
        .ok_or_else(|| Error::Evaluation(format!("{path}: unknown record {name}")))?;
    let payload = if schema.variants.is_empty() {
        &[][..]
    } else {
        let variant = enum_index(record)
            .and_then(|index| schema.variants.get(index))
            .ok_or_else(|| {
                Error::Evaluation(format!("{path}: invalid {name} variant discriminant"))
            })?;
        variant.fields.as_slice()
    };
    let fields = schema.fields.iter().chain(payload);
    for field in fields.clone() {
        let value = record
            .field(&field.name)
            .ok_or_else(|| Error::Evaluation(format!("{path}.{}: missing field", field.name)))?;
        match (&field.ty, value) {
            (ValueType::Record(name), Value::Record(record)) => {
                validate_record(
                    records,
                    name,
                    record,
                    &format_args!("{path}.{}", field.name),
                )?;
            }
            (ValueType::RecordList(name), Value::RecordList(list))
                if name.as_ref() == list.name() =>
            {
                for index in 0..list.model().len() {
                    let row = list.model().row(index).ok_or_else(|| {
                        Error::Evaluation(format!("{path}.{}[{index}]: missing row", field.name))
                    })?;
                    validate_record(
                        records,
                        name,
                        &row,
                        &format_args!("{path}.{}[{index}]", field.name),
                    )?;
                }
            }
            _ if !field.ty.matches(value) => {
                return Err(Error::Evaluation(format!(
                    "{path}.{}: expected {:?}",
                    field.name, field.ty
                )));
            }
            _ => {}
        }
    }
    if record.fields().len() != schema.fields.len() + payload.len()
        && let Some((extra, _)) = record
            .fields()
            .find(|(name, _)| fields.clone().all(|field| field.name != *name))
    {
        return Err(Error::Evaluation(format!("{path}.{extra}: unknown field")));
    }
    Ok(())
}
