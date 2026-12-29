use super::*;

pub(super) fn binary(
    program: &Program,
    operator: BinaryOperator,
    lhs: Value,
    rhs: Value,
) -> Result<Value> {
    use BinaryOperator::*;
    use Value::*;
    if matches!(operator, Equal | NotEqual) {
        let equal = match (lhs, rhs) {
            (StringModel(a), StringModel(b)) => a.values_eq_owned(b),
            (IntModel(a), IntModel(b)) => a.values_eq_owned(b),
            (DateModel(a), DateModel(b)) => a.values_eq_owned(b),
            (Hit3DList(a), Hit3DList(b)) => a.values_eq_owned(b),
            (PhysicsContact3DList(a), PhysicsContact3DList(b)) => a.values_eq_owned(b),
            (PhysicsHit3DList(a), PhysicsHit3DList(b)) => a.values_eq_owned(b),
            (DateModel(model), DateList(items)) | (DateList(items), DateModel(model)) => {
                model.into_snapshot() == items
            }
            (IntModel(model), IntList(items)) | (IntList(items), IntModel(model)) => {
                model.into_snapshot() == items
            }
            (TouchPoints(a), TouchPoints(b)) => a.values_eq_owned(b),
            (StringModel(model), StringList(items)) | (StringList(items), StringModel(model)) => {
                model.into_snapshot() == items
            }
            (RecordList(a), RecordList(b)) => a
                .values_eq_owned(b, &program.record_validator)
                .map_err(evaluation)?,
            (lhs, rhs) => lhs.eq_with_image_assets(&rhs),
        };
        return Ok(Bool(equal == (operator == Equal)));
    }

    let ordered = |ordering: std::cmp::Ordering| match operator {
        Less => Ok(Bool(ordering.is_lt())),
        LessEqual => Ok(Bool(!ordering.is_gt())),
        Greater => Ok(Bool(ordering.is_gt())),
        GreaterEqual => Ok(Bool(!ordering.is_lt())),
        _ => Err(evaluation("invalid ordered operation")),
    };
    macro_rules! numeric {
        ($lhs:expr, $rhs:expr, $wrap:expr) => {
            match operator {
                Add => Ok($wrap($lhs + $rhs)),
                Subtract => Ok($wrap($lhs - $rhs)),
                Multiply => Ok($wrap($lhs * $rhs)),
                Divide => Ok($wrap($lhs / $rhs)),
                Remainder => Ok($wrap($lhs % $rhs)),
                Less => Ok(Bool($lhs < $rhs)),
                LessEqual => Ok(Bool($lhs <= $rhs)),
                Greater => Ok(Bool($lhs > $rhs)),
                GreaterEqual => Ok(Bool($lhs >= $rhs)),
                _ => Err(evaluation("invalid numeric operation")),
            }
        };
    }

    match (lhs, rhs) {
        (Int(a), Int(b)) => match operator {
            Add => Ok(Int(a.wrapping_add(b))),
            Subtract => Ok(Int(a.wrapping_sub(b))),
            Multiply => Ok(Int(a.wrapping_mul(b))),
            Divide => xrack_runtime::try_int_divide(a, b)
                .map(Int)
                .map_err(evaluation),
            Remainder => xrack_runtime::try_int_remainder(a, b)
                .map(Int)
                .map_err(evaluation),
            _ => numeric!(a, b, Int),
        },
        (Float(a), Float(b)) => numeric!(a, b, Float),
        (Length(a), Length(b)) if operator == Divide => Ok(Float(a.0 / b.0)),
        (Length(xr_length), Length(yr_length)) => numeric!(xr_length.0, yr_length.0, |v| Length(
            xrack_runtime::Length(v)
        )),
        (Length(length), Float(factor)) => {
            numeric!(length.0, factor, |v| Length(xrack_runtime::Length(v)))
        }
        (Float(factor), Length(length)) => {
            numeric!(factor, length.0, |v| Length(xrack_runtime::Length(v)))
        }
        (Date(a), Date(b)) => ordered(a.cmp(&b)),
        (Time(a), Time(b)) => ordered(a.cmp(&b)),
        (Bool(a), Bool(b)) if operator == And => Ok(Bool(a && b)),
        (Bool(a), Bool(b)) if operator == Or => Ok(Bool(a || b)),
        (String(mut a), String(b)) if operator == Add => {
            a.push_str(&b);
            Ok(String(a))
        }
        _ => Err(evaluation("invalid binary operands")),
    }
}

pub(super) fn math_function(
    kind: xrack_syntax::builtins::MathFunction,
    inputs: &[Value],
) -> Result<Value> {
    use xrack_syntax::builtins::MathFunction::*;

    let invalid = || evaluation("invalid math function operands");
    if let [Value::Int(a), rest @ ..] = inputs {
        return Ok(Value::Int(match (kind, rest) {
            (Min, [Value::Int(b)]) => (*a).min(*b),
            (Max, [Value::Int(b)]) => (*a).max(*b),
            (Clamp, [Value::Int(b), Value::Int(c)]) => xrack_runtime::clamp_int(*a, *b, *c),
            (Abs, []) => a.saturating_abs(),
            (Mod, [Value::Int(b)]) => xrack_runtime::modulo_int(*a, *b),
            (BitAnd, [Value::Int(b)]) => a & b,
            (BitOr, [Value::Int(b)]) => a | b,
            _ => return Err(invalid()),
        }));
    }
    let float = |value: &Value| match value {
        Value::Float(value) => Ok(*value),
        Value::Length(value) => Ok(value.0),
        Value::Percent(value) => Ok(value.0),
        _ => Err(invalid()),
    };
    let [first, rest @ ..] = inputs else {
        return Err(invalid());
    };
    let a = float(first)?;
    let value = match (kind, rest) {
        (Min, [b]) => xrack_runtime::min_float(a, float(b)?),
        (Max, [b]) => xrack_runtime::max_float(a, float(b)?),
        (Clamp, [b, c]) => xrack_runtime::clamp_float(a, float(b)?, float(c)?),
        (Abs, []) => a.abs(),
        (Mod, [b]) => a.rem_euclid(float(b)?),
        (Sign, []) => xrack_runtime::number_sign(a),
        (Sqrt, []) => a.sqrt(),
        (Pow, [b]) => a.powf(float(b)?),
        (Exp, []) => a.exp(),
        (Ln, []) => a.ln(),
        (Log, [b]) => a.log(float(b)?),
        (Sin, []) => a.sin(),
        (Cos, []) => a.cos(),
        (Tan, []) => a.tan(),
        (Asin, []) => a.asin(),
        (Acos, []) => a.acos(),
        (Atan, []) => a.atan(),
        (Atan2, [b]) => a.atan2(float(b)?),
        (Hypot, [b]) => a.hypot(float(b)?),
        (ToRadians, []) => a.to_radians(),
        (ToDegrees, []) => a.to_degrees(),
        (IsFinite, []) => return Ok(Value::Bool(a.is_finite())),

        (Floor, []) => return Ok(Value::Int(xrack_runtime::floor_to_int(a))),
        (Ceil, []) => return Ok(Value::Int(xrack_runtime::ceil_to_int(a))),
        _ => return Err(invalid()),
    };
    Ok(match first {
        Value::Length(_) => Value::Length(Length(value)),
        Value::Percent(_) => Value::Percent(xrack_runtime::Percent(value)),
        _ => Value::Float(value),
    })
}

pub(super) fn string_function(
    kind: xrack_syntax::builtins::StringFunction,
    inputs: &[&Value],
) -> Result<Value> {
    use xrack_syntax::builtins::StringFunction::*;
    match (kind, inputs) {
        (Table, [Value::Int(rows), Value::Int(columns)]) => Ok(Value::StyledText(
            xrack_runtime::StyledText::table(*rows, *columns).unwrap_or_default(),
        )),
        (
            InlineImage,
            [
                source,
                Value::String(alt),
                Value::Length(width),
                Value::Length(height),
            ],
        ) => {
            let source = source
                .host_image()
                .ok_or_else(|| evaluation("expected an inline image source"))?;
            Ok(Value::StyledText(xrack_runtime::StyledText::image_or_alt(
                source, alt, *width, *height,
            )))
        }
        (TextWithAlternatives, [Value::StyledText(value)]) => {
            Ok(Value::String(value.plain_text_with_alternatives()))
        }
        (FromMarkdown, [Value::String(text)]) => Ok(Value::StyledText(
            xrack_runtime::StyledText::markdown_or_plain(text),
        )),
        (FromHtml, [Value::String(text)]) => Ok(Value::StyledText(
            xrack_runtime::StyledText::html_or_plain(text),
        )),
        (FromMarkdownWithLists, [Value::String(text)]) => Ok(Value::StyledText(
            xrack_runtime::StyledText::markdown_lists_or_plain(text),
        )),
        (FromHtmlWithLists, [Value::String(text)]) => Ok(Value::StyledText(
            xrack_runtime::StyledText::html_lists_or_plain(text),
        )),
        (PlainText, [Value::StyledText(value)]) => Ok(Value::String(value.text().to_owned())),
        (ToHtml, [Value::StyledText(value)]) => Ok(Value::String(value.to_html())),
        (Trim, [Value::String(text)]) => Ok(Value::String(text.trim().to_owned())),
        (IsEmpty, [Value::String(text)]) => Ok(Value::Bool(text.is_empty())),
        (Contains, [Value::String(text), Value::String(part)]) => {
            Ok(Value::Bool(text.contains(part.as_str())))
        }
        (StartsWith, [Value::String(text), Value::String(prefix)]) => {
            Ok(Value::Bool(text.starts_with(prefix.as_str())))
        }
        (EndsWith, [Value::String(text), Value::String(suffix)]) => {
            Ok(Value::Bool(text.ends_with(suffix.as_str())))
        }
        (ReplaceAll, [Value::String(text), Value::String(from), Value::String(to)]) => {
            Ok(Value::String(text.replace(from.as_str(), to)))
        }
        (Lowercase, [Value::String(text)]) => Ok(Value::String(text.to_lowercase())),
        (Uppercase, [Value::String(text)]) => Ok(Value::String(text.to_uppercase())),
        (IsInt, [Value::String(text)]) => Ok(Value::Bool(xrack_runtime::parse_int(text).is_some())),
        (IsFloat, [Value::String(text)]) => {
            Ok(Value::Bool(xrack_runtime::parse_float(text).is_some()))
        }
        (ToInt, [Value::String(text), Value::Int(fallback)]) => Ok(Value::Int(
            xrack_runtime::parse_int(text).unwrap_or(*fallback),
        )),
        (ToFloat, [Value::String(text), Value::Float(fallback)]) => Ok(Value::Float(
            xrack_runtime::parse_float(text).unwrap_or(*fallback),
        )),
        (CharacterCount, [Value::String(text)]) => {
            Ok(Value::Int(xrack_runtime::character_count(text)))
        }
        (Split, [Value::String(text), Value::String(separator)]) => Ok(Value::StringModel(
            xrack_runtime::split_string(text, separator),
        )),
        (Join, [Value::StringModel(fields), Value::String(separator)]) => {
            Ok(Value::String(fields.join(separator)))
        }
        (Join, [Value::StringList(fields), Value::String(separator)]) => {
            Ok(Value::String(fields.join(separator)))
        }
        _ => Err(evaluation("invalid string function operands")),
    }
}

pub(super) fn color_function(
    kind: xrack_syntax::builtins::ColorFunction,
    inputs: &[Value],
) -> Result<Value> {
    use xrack_runtime::Color;
    use xrack_syntax::builtins::ColorFunction::*;
    Ok(Value::Color(match (kind, inputs) {
        (Rgb, [Value::Int(r), Value::Int(g), Value::Int(b)]) => Color::from_rgba(*r, *g, *b, 1.0),
        (Rgba, [Value::Int(r), Value::Int(g), Value::Int(b), Value::Float(a)]) => {
            Color::from_rgba(*r, *g, *b, *a)
        }
        (WithAlpha, [Value::Color(color), Value::Float(alpha)]) => color.with_alpha(*alpha),
        (
            Mix,
            [
                Value::Color(first),
                Value::Color(second),
                Value::Float(amount),
            ],
        ) => first.mix(*second, *amount),
        _ => return Err(evaluation("invalid color function operands")),
    }))
}
