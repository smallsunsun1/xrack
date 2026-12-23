use super::*;

impl Instance {
    pub(super) fn eval_model_lambda(
        &self,
        model: &Expr,
        method: &str,
        body: &Expr,
        fallback: &Option<Expr>,
        args: &[Value],
    ) -> Result<Value> {
        let mut locals = args.to_vec();
        let mut apply = |row| {
            locals.truncate(args.len());
            locals.push(row);
            self.evaluate(body, &locals)
        };
        let model = model_value(self.evaluate(model, args)?);
        if method == "filter" {
            let mut include = |row| apply(row).map(|result| result == Value::Bool(true));
            return Ok(match model {
                Value::IntModel(rows) => {
                    Value::IntModel(rows.try_filter_rows(|row| include(Value::Int(row)))?)
                }
                Value::DateModel(rows) => {
                    Value::DateModel(rows.try_filter_rows(|row| include(Value::Date(row)))?)
                }
                Value::StringModel(rows) => {
                    Value::StringModel(rows.try_filter_rows(|row| include(Value::String(row)))?)
                }
                Value::RecordList(list) => {
                    let (name, rows) = list.into_model();
                    Value::RecordList(xrack_runtime::RecordList::from_model(
                        name,
                        rows.try_filter_rows(|row| include(Value::Record(row)))?,
                    ))
                }
                Value::Hit3DList(rows) => {
                    Value::Hit3DList(rows.try_filter_rows(|row| include(Value::Hit3D(row)))?)
                }
                Value::PhysicsHit3DList(rows) => Value::PhysicsHit3DList(
                    rows.try_filter_rows(|row| include(Value::PhysicsHit3D(row)))?,
                ),
                Value::PhysicsContact3DList(rows) => Value::PhysicsContact3DList(
                    rows.try_filter_rows(|row| include(Value::PhysicsContact3D(row)))?,
                ),
                _ => return Err(evaluation("filter requires a model")),
            });
        }
        let mut result = match method {
            "any" => Value::Bool(false),
            "all" => Value::Bool(true),
            "find-index" => Value::Int(-1),
            _ => self.evaluate(
                fallback
                    .as_ref()
                    .ok_or_else(|| evaluation("missing lambda default"))?,
                args,
            )?,
        };
        for (index, row) in Self::model_items(model)?.enumerate() {
            let value = apply(row.clone())?;
            match method {
                "any" if value == Value::Bool(true) => return Ok(value),
                "all" if value == Value::Bool(false) => return Ok(value),
                "find-index" if value == Value::Bool(true) => {
                    return Ok(Value::Int(index as i64));
                }
                "find" if value == Value::Bool(true) => return Ok(row),
                "sum" => result = binary(self.program(), BinaryOperator::Add, result, value)?,
                _ => {}
            }
        }
        Ok(result)
    }

    pub(super) fn eval_model_projection(
        &self,
        model: &Expr,
        field: &[String],
        option: &Expr,
        filter: bool,
        exact: bool,
        args: &[Value],
    ) -> Result<Value> {
        let Value::RecordList(rows) = self.evaluate(model, args)? else {
            return Err(evaluation("model projection requires a record model"));
        };
        fn read_field<'a>(
            row: &'a xrack_runtime::RecordValue,
            field: &[String],
        ) -> Option<&'a str> {
            match row.field_path(field) {
                Some(Value::String(text)) => Some(text.as_str()),
                _ => None,
            }
        }
        let projected = match self.evaluate(option, args)? {
            Value::String(query) if filter => {
                if exact {
                    let path = field.to_vec();
                    rows.model()
                        .lookup_text(&field.join("."), &query, move |row| read_field(row, &path))
                } else {
                    let path = field.to_vec();
                    rows.model()
                        .filter_text_indexed(&field.join("."), &query, move |row| {
                            read_field(row, &path)
                        })
                }
            }
            Value::Bool(descending) if !filter => {
                let model = rows.model();
                if model
                    .inspect_rows(0, 1, |row| read_field(row, field).is_some())
                    .1
                    == [true]
                {
                    let path = field.to_vec();
                    return Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
                        rows.name(),
                        model.sorted_text_indexed(&field.join("."), descending, move |row| {
                            read_field(row, &path)
                        }),
                    )));
                }
                model.sorted(descending, |a, b| {
                    match (a.field_path(field), b.field_path(field)) {
                        (Some(Value::String(a)), Some(Value::String(b))) => a.cmp(b),
                        (Some(Value::Int(a)), Some(Value::Int(b))) => a.cmp(b),
                        _ => std::cmp::Ordering::Equal,
                    }
                })
            }
            _ => return Err(evaluation("invalid model projection argument")),
        };
        Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
            rows.name(),
            projected,
        )))
    }

    pub(super) fn eval_model_length(
        &self,
        input: &Expr,
        empty: bool,
        args: &[Value],
    ) -> Result<Value> {
        let count = match self.evaluate(input, args)? {
            Value::StringList(rows) => rows.len(),
            Value::StringModel(rows) => rows.into_len(),
            Value::IntList(rows) => rows.len(),
            Value::IntModel(rows) => rows.into_len(),
            Value::InstanceTable3D(table) => table.len(),
            Value::Hit3DList(rows) => rows.into_len(),
            Value::PhysicsContact3DList(rows) => rows.into_len(),
            Value::PhysicsHit3DList(rows) => rows.into_len(),
            Value::DateList(rows) => rows.len(),
            Value::DateModel(rows) => rows.into_len(),
            Value::RecordList(rows) => rows.into_model().1.into_len(),
            _ => return Err(evaluation("model count requires a model")),
        };
        Ok(if empty {
            Value::Bool(count == 0)
        } else {
            Value::Int(count as i64)
        })
    }

    pub(super) fn eval_model_sum_prefix(
        &self,
        model: &Expr,
        field: &ModelNumberField,
        end: &Expr,
        sign: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let (Value::RecordList(rows), Value::Int(end), Value::Int(sign)) = (
            self.evaluate(model, args)?,
            self.evaluate(end, args)?,
            self.evaluate(sign, args)?,
        ) else {
            return Err(evaluation("invalid model sum arguments"));
        };
        Ok(Value::Float(rows.model().sum_prefix(end, sign, |row| {
            field.read(row, |rows, path| {
                rows.model()
                    .sum_prefix(i64::MAX, sign, |item| model_number(item, path))
            })
        })))
    }

    pub(super) fn eval_model_numeric_bound(
        &self,
        model: &Expr,
        field: &ModelNumberField,
        fallback: &Expr,
        upper: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let (Value::RecordList(rows), Value::Float(fallback), Value::Bool(upper)) = (
            self.evaluate(model, args)?,
            self.evaluate(fallback, args)?,
            self.evaluate(upper, args)?,
        ) else {
            return Err(evaluation("invalid model bound arguments"));
        };
        let bound = rows.model().numeric_bound(upper, |row| {
            field.read(row, |rows, path| {
                rows.model()
                    .numeric_bound(upper, |item| model_number(item, path))
            })
        });
        Ok(Value::Float(if bound.is_finite() {
            bound
        } else {
            fallback
        }))
    }

    pub(super) fn eval_model_nearest_index(
        &self,
        model: &Expr,
        field: &ModelNumberField,
        target: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let (Value::RecordList(rows), Value::Float(target)) =
            (self.evaluate(model, args)?, self.evaluate(target, args)?)
        else {
            return Err(evaluation("invalid model nearest index arguments"));
        };
        Ok(Value::Int(rows.model().nearest_index(target, |row| {
            field.read(row, |_, _| f64::NAN)
        })))
    }

    pub(super) fn eval_model_index_of(
        &self,
        model: &Expr,
        field: &Rc<[String]>,
        indexed_path: &Option<String>,
        key: &Expr,
        fallback: &Option<Expr>,
        args: &[Value],
    ) -> Result<Value> {
        let (Value::RecordList(rows), Value::String(key)) =
            (self.evaluate(model, args)?, self.evaluate(key, args)?)
        else {
            return Err(evaluation("invalid model index arguments"));
        };
        let index = if let Some(path) = indexed_path {
            let field = Rc::clone(field);
            rows.model()
                .first_text_index(path, &key, move |row| match row.field_path(&field) {
                    Some(Value::String(text)) => Some(text.as_str()),
                    _ => None,
                })
        } else {
            rows.model().first_index(
                |row| matches!(row.field_path(field), Some(Value::String(text)) if text == &key),
            )
        };
        if let Some(fallback) = fallback {
            match self.program().record_at(rows, index)? {
                Some(row) => Ok(Value::Record(row)),
                None => self.evaluate(fallback, args),
            }
        } else {
            Ok(Value::Int(index))
        }
    }

    pub(super) fn eval_model_at(
        &self,
        model: &Expr,
        index: &Expr,
        fallback: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let model = self.evaluate(model, args)?;
        let Value::Int(index) = self.evaluate(index, args)? else {
            return Err(evaluation("model row index requires an int"));
        };
        let row = match model {
            Value::StringList(rows) => usize::try_from(index)
                .ok()
                .and_then(|index| rows.get(index))
                .cloned()
                .map(Value::String),
            Value::StringModel(rows) => rows.into_row_at(index).map(Value::String),
            Value::IntList(rows) => usize::try_from(index)
                .ok()
                .and_then(|index| rows.get(index))
                .copied()
                .map(Value::Int),
            Value::IntModel(rows) => rows.into_row_at(index).map(Value::Int),
            Value::DateList(rows) => usize::try_from(index)
                .ok()
                .and_then(|index| rows.get(index))
                .copied()
                .map(Value::Date),
            Value::DateModel(rows) => rows.into_row_at(index).map(Value::Date),
            Value::InstanceTable3D(table) => table.row_at(index).map(Value::Instance3D),
            Value::Hit3DList(rows) => rows.into_row_at(index).map(Value::Hit3D),
            Value::PhysicsContact3DList(rows) => {
                rows.into_row_at(index).map(Value::PhysicsContact3D)
            }
            Value::PhysicsHit3DList(rows) => rows.into_row_at(index).map(Value::PhysicsHit3D),
            Value::RecordList(rows) => self.program().record_at(rows, index)?.map(Value::Record),
            _ => return Err(evaluation("model row requires a model")),
        };
        row.map_or_else(|| self.evaluate(fallback, args), Ok)
    }
}
