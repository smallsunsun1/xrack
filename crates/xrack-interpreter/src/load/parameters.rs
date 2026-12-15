//! Decode parameters used in expressions.
use super::{
    Loader, Op, OperationKind, Parameter, Type, attribute, invalid, operand, runtime, value_type,
};
use crate::{EnumCase, Expression, Rc, Result, Value, calendar, split};

impl<'m> Loader<'m> {
    pub(super) fn decode_local(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let name = if matches!(op.kind(), OperationKind::Local | OperationKind::Variable) {
            attribute(op, "name")?
        } else {
            spelling()?
        };
        Ok(Expression::Param(
            parameters
                .iter()
                .rposition(|parameter| parameter.name == name)
                .ok_or_else(|| invalid(op, format_args!("unknown loop binding {name}")))?,
        ))
    }
    pub(super) fn decode_param(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let name = spelling()?;
        Ok(
            if let Some(index) = parameters
                .iter()
                .position(|parameter| parameter.name == name)
            {
                Expression::Param(index)
            } else if self
                .row_parameters
                .iter()
                .any(|(item, index)| item == name || index.as_deref() == Some(name))
            {
                Expression::RowParam(name.to_owned())
            } else if self.in_split_handle
                && let Some(parameter) = split::Parameter::parse(name)
            {
                Expression::SplitHandleParam(parameter)
            } else if self.in_day_cell
                && let Some(parameter) = calendar::Parameter::parse(name)
            {
                Expression::CalendarCellParam(parameter)
            } else if self.in_section_header
                && let Some(parameter) = runtime::ListSectionParameter::parse(name)
            {
                Expression::ListSectionParam(parameter)
            } else if self.in_combo_option
                && let Some(parameter) = runtime::ComboOptionParameter::parse(name)
            {
                Expression::ComboOptionParam(parameter)
            } else {
                return Err(invalid(op, format_args!("unknown parameter {name}")));
            },
        )
    }
    pub(super) fn decode_concat(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);

        let parts = (0..op.operand_count())
            .map(|index| {
                let input = argument(self, index)?;
                Ok(match input.as_ref() {
                    Expression::Literal(Value::String(text)) => {
                        crate::TextPart::Static(Rc::from(text.as_str()))
                    }
                    _ => crate::TextPart::Dynamic(input),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Expression::Concat(parts))
    }
    pub(super) fn decode_enum_parameter(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let name = spelling()?;
        let index = self
            .enum_bindings
            .iter()
            .rposition(|binding| binding == name)
            .ok_or_else(|| invalid(op, format_args!("unknown enum binding {name}")))?;
        Ok(Expression::Param(parameters.len() + index))
    }
    pub(super) fn decode_enum_construct(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
        ty: Type,
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);

        let Type::Record(name) = ty else {
            return Err(invalid(op, "expected enum result"));
        };
        let tag = op
            .integer_attribute("tag")
            .ok_or_else(|| invalid(op, "missing enum tag"))?;
        let names = op
            .string_array_attribute("fields")
            .ok_or_else(|| invalid(op, "missing enum payload fields"))?;
        if names.len() != op.operand_count() {
            return Err(invalid(op, "enum field count mismatch"));
        }
        // A unit variant is a fully immutable value. Construct it once at load
        // time, just like other literals, including the common world/pool ops.
        if names.is_empty() {
            return Ok(Expression::Literal(Value::Record(
                xrack_runtime::RecordValue::new(
                    Rc::<str>::from(name),
                    [(xrack_syntax::ast::ENUM_TAG_FIELD.into(), Value::Int(tag))].into(),
                ),
            )));
        }
        let mut fields = vec![(
            xrack_syntax::ast::ENUM_TAG_FIELD.into(),
            Rc::new(Expression::Literal(Value::Int(tag))),
        )];
        for (index, field) in names.into_iter().enumerate() {
            fields.push((field.into(), argument(self, index)?));
        }
        let (keys, values): (Vec<String>, Vec<_>) = fields.into_iter().unzip();
        Ok(Expression::Record {
            name: name.into(),
            layout: xrack_runtime::RecordLayout::new(keys)
                .ok_or_else(|| invalid(op, "duplicate enum field"))?
                .into(),
            values,
        })
    }
    pub(super) fn decode_enum_match(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);

        let subject = operand(op, 0)?;
        let Type::Record(name) = value_type(op, subject)? else {
            return Err(invalid(op, "expected enum scrutinee"));
        };
        let schema = self
            .records
            .get(name.as_ref())
            .ok_or_else(|| invalid(op, "unknown enum schema"))?;
        let mut cases = Vec::new();
        for case in op
            .children()
            .filter(|op| op.kind() == OperationKind::EnumCase)
        {
            let ordinal = case
                .integer_attribute("ordinal")
                .and_then(|tag| usize::try_from(tag).ok())
                .ok_or_else(|| invalid(case, "invalid enum case ordinal"))?;
            let variant = schema
                .variants
                .get(ordinal)
                .ok_or_else(|| invalid(case, "unknown enum case variant"))?;
            let scope = attribute(case, "name")?;
            let names: Vec<_> = variant
                .fields
                .iter()
                .map(|field| field.name.clone())
                .collect();
            let result = case
                .children()
                .find(|child| child.kind() == OperationKind::EnumResult)
                .ok_or_else(|| invalid(case, "missing enum case result"))?;
            cases.push((names, result, scope));
        }
        let cases = cases
            .into_iter()
            .map(|(fields, op, scope)| {
                let input = operand(op, 0)?;
                let enclosing = self.enum_bindings.len();
                self.enum_bindings
                    .extend((0..fields.len()).map(|index| format!("{scope}_{index}")));
                let result = self.expression(input, parameters);
                self.enum_bindings.truncate(enclosing);
                Ok(EnumCase {
                    fields,
                    result: result?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Expression::EnumMatch {
            name: name.into(),
            subject: argument(self, 0)?,
            cases,
        })
    }
}
