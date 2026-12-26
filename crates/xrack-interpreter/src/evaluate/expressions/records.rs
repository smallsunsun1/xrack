use super::*;

impl Instance {
    pub(super) fn eval_enum_match(
        &self,
        name: &Rc<str>,
        subject: &Expr,
        cases: &[EnumCase],
        args: &[Value],
    ) -> Result<Value> {
        let value = self.evaluate(subject, args)?;
        self.program().validate_host_value(
            &ValueType::Record(name.clone()),
            &value,
            "match scrutinee",
        )?;
        let Value::Record(record) = value else {
            return Err(evaluation("enum match requires a record value"));
        };
        let case = crate::host::enum_index(&record)
            .and_then(|index| cases.get(index))
            .ok_or_else(|| evaluation("invalid enum variant discriminant"))?;
        if case.fields.is_empty() {
            return self.evaluate(&case.result, args);
        }
        let mut locals = Vec::with_capacity(args.len() + case.fields.len());
        locals.extend_from_slice(args);
        for field in &case.fields {
            let value = record
                .field(field)
                .ok_or_else(|| evaluation("missing enum payload value"))?;
            locals.push(value.clone());
        }
        self.evaluate(&case.result, &locals)
    }

    pub(super) fn eval_match_enum(
        &self,
        discriminant: &Expr,
        arms: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let Value::Int(discriminant) = self.evaluate(discriminant, args)? else {
            return Err(evaluation("enum discriminant must be an int"));
        };
        let arm = usize::try_from(discriminant)
            .ok()
            .and_then(|index| arms.get(index))
            .ok_or_else(|| evaluation("invalid enum variant discriminant"))?;
        self.evaluate(arm, args)
    }

    pub(super) fn eval_record(
        &self,
        name: &Rc<str>,
        layout: &Rc<xrack_runtime::RecordLayout>,
        values: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let fields = self.arguments(values, args)?;
        layout
            .build(name.clone(), fields)
            .map(Value::Record)
            .ok_or_else(|| evaluation("record field count mismatch"))
    }

    pub(super) fn eval_record_update(
        &self,
        fields: &[(String, Expr)],
        base: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let values = fields
            .iter()
            .map(|(field, expr)| Ok((field.as_str(), self.evaluate(expr, args)?)))
            .collect::<Result<Vec<_>>>()?;
        let Value::Record(base) = self.evaluate(base, args)? else {
            return Err(evaluation("record update requires a record base"));
        };
        Ok(Value::Record(base.with_overrides(values)))
    }

    pub(super) fn eval_record_array(
        &self,
        name: &Rc<str>,
        items: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let mut rows = Vec::with_capacity(items.len());
        let mut invalid_row = false;
        for item in items {
            match self.evaluate(item, args)? {
                Value::Record(row) if row.name() == name.as_ref() => rows.push(row),
                _ => invalid_row = true,
            }
        }
        // Evaluate later operands even if an earlier item has the wrong type.
        if invalid_row {
            return Err(evaluation("invalid record list item"));
        }
        Ok(Value::RecordList(xrack_runtime::RecordList::new(
            name.clone(),
            rows,
        )))
    }

    pub(super) fn eval_record_field(
        &self,
        input: &Expr,
        name: &str,
        args: &[Value],
    ) -> Result<Value> {
        // Ordinary visual repeats have no mounted delegate or event
        // inputs to re-resolve. Keep whole-record reads for nested or
        // mutable values, just as the generated host does.
        if let Expression::RowParam(parameter) = input.as_ref()
            && let Some(row) = self.0.row.as_ref()
            && !row.mounted
            && !row.sampled
            && row.item == *parameter
        {
            fn field<'a>(item: &'a Value, name: &str) -> Option<&'a Value> {
                let Value::Record(record) = item else {
                    return None;
                };
                record.field(name)
            }
            let projected = row.context.project_field(
                name,
                |item| match field(item, name) {
                    Some(
                        v @ (Value::Int(_)
                        | Value::Float(_)
                        | Value::Bool(_)
                        | Value::Color(_)
                        | Value::Length(_)
                        | Value::String(_)
                        | Value::MeshAsset3D(_)
                        | Value::MeshMaterial3D(_)),
                    ) => Some(v.clone()),
                    _ => None,
                },
                |a, b, name| match (field(a, name), field(b, name)) {
                    (Some(Value::Float(a)), Some(Value::Float(b))) => a.to_bits() != b.to_bits(),
                    (Some(Value::Length(a)), Some(Value::Length(b))) => {
                        a.0.to_bits() != b.0.to_bits()
                    }
                    (Some(Value::Int(a)), Some(Value::Int(b))) => a != b,
                    (Some(Value::String(a)), Some(Value::String(b))) => a != b,
                    (Some(Value::Bool(a)), Some(Value::Bool(b))) => a != b,
                    (Some(Value::Color(a)), Some(Value::Color(b))) => a != b,
                    (Some(Value::MeshAsset3D(a)), Some(Value::MeshAsset3D(b))) => a != b,
                    (Some(Value::MeshMaterial3D(a)), Some(Value::MeshMaterial3D(b))) => a != b,
                    _ => true,
                },
            );
            if let Some(value) = projected {
                return Ok(value);
            }
        }
        let value = match self.evaluate(input, args)? {
            Value::Record(record) => record.field(name).cloned(),
            _ => None,
        };
        value.ok_or_else(|| evaluation(format!("unknown record field {name}")))
    }
}
