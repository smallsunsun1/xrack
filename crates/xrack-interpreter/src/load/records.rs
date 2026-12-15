//! Decode records used in expressions.
use super::{Loader, Op, Parameter, RecordUpdateRef, Type, invalid, operand};
use crate::{BuiltinField, Expression, Result};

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
        Ok(Expression::Record {
            name: name.into(),
            layout: xrack_runtime::RecordLayout::new(names)
                .ok_or_else(|| invalid(op, "duplicate record field"))?
                .into(),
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
