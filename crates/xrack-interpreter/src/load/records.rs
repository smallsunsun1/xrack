//! Decode records used in expressions.
use super::{Loader, Op, Parameter, RecordUpdateRef, Type, invalid, operand};
use crate::{BuiltinField, Expression, Result, Value};

// Hints in a parsed module must never turn a mutable handle or a callback
// into a value shared across invocations.
fn immutable(value: &Value) -> bool {
    match value {
        Value::Int(_)
        | Value::Float(_)
        | Value::Bool(_)
        | Value::String(_)
        | Value::Length(_)
        | Value::Percent(_)
        | Value::Color(_) => true,
        Value::Record(record) => record.fields().all(|(_, field)| immutable(field)),
        _ => false,
    }
}

impl<'m> Loader<'m> {
    pub(super) fn decode_make_record(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
        ty: Type,
    ) -> Result<Expression> {
        let Type::Record(name) = ty else {
            return Err(invalid(op, "expected record result"));
        };
        let names: Vec<_> = self
            .record_fields(op, &name)?
            .iter()
            .map(|field| field.name.clone())
            .collect();
        let values: Vec<_> = self.expression_arguments(op, parameters)?;
        if names.len() != values.len() {
            return Err(invalid(op, "record field count mismatch"));
        }
        let layout = xrack_runtime::RecordLayout::new(names)
            .ok_or_else(|| invalid(op, "duplicate record field"))?;
        if op.attribute("xr.constant_decision") == Some("true")
            && let Some(fields) = values
                .iter()
                .map(|expr| match expr.as_ref() {
                    Expression::Literal(value) if immutable(value) => Some(value.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
        {
            let record = layout
                .build(name.into(), fields)
                .ok_or_else(|| invalid(op, "record field count mismatch"))?;
            return Ok(Expression::Literal(Value::Record(record)));
        }
        Ok(Expression::Record {
            name: name.into(),
            layout: layout.into(),
            values,
        })
    }
    pub(super) fn decode_update_record(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
        ty: Type,
    ) -> Result<Expression> {
        let Type::Record(_) = ty else {
            return Err(invalid(op, "expected record result"));
        };
        let update = RecordUpdateRef::from_operation(op).map_err(|error| invalid(op, error))?;
        Ok(Expression::RecordUpdate {
            fields: update
                .fields
                .into_iter()
                .map(|(name, value)| Ok((name.to_owned(), self.expression(value, parameters)?)))
                .collect::<Result<_>>()?,
            base: self.expression(update.base, parameters)?,
        })
    }
    pub(super) fn decode_builtin_field(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);
        Ok(Expression::BuiltinField(
            argument(self, 0)?,
            BuiltinField::from_operation(op).map_err(|error| invalid(op, error))?,
        ))
    }
}
