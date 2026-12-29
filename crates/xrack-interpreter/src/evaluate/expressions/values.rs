use super::*;

impl Instance {
    pub(super) fn eval_unary(
        &self,
        operator: UnaryOperator,
        operand: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let value = self.evaluate(operand, args)?;
        match (operator, value) {
            (UnaryOperator::Not, Value::Bool(v)) => Ok(Value::Bool(!v)),
            (UnaryOperator::Negate, Value::Int(v)) => Ok(Value::Int(v.wrapping_neg())),
            (UnaryOperator::Negate, Value::Float(v)) => Ok(Value::Float(-v)),
            (UnaryOperator::Negate, Value::Length(Length(v))) => Ok(Value::Length(Length(-v))),
            _ => Err(evaluation("invalid unary operand")),
        }
    }

    pub(super) fn eval_concat(&self, parts: &[TextPart], args: &[Value]) -> Result<Value> {
        enum Fragment<'a> {
            Static(&'a str),
            Owned(String),
            Shared(Rc<Value>),
        }
        impl AsRef<str> for Fragment<'_> {
            fn as_ref(&self) -> &str {
                match self {
                    Self::Static(text) => text,
                    Self::Owned(text) => text,
                    Self::Shared(value) => match value.as_ref() {
                        Value::String(text) => text,
                        _ => {
                            unreachable!("string type checked when preparing the fragment")
                        }
                    },
                }
            }
        }

        let parts = parts
            .iter()
            .map(|part| match part {
                crate::TextPart::Static(text) => Ok(Fragment::Static(text.as_ref())),
                crate::TextPart::Dynamic(expression) => {
                    let Some(value) = self.borrow_text_argument(expression)? else {
                        return match self.evaluate(expression, args)? {
                            Value::String(text) => Ok(Fragment::Owned(text)),
                            _ => Err(evaluation("string concatenation requires strings")),
                        };
                    };
                    if !matches!(value.as_ref(), Value::String(_)) {
                        return Err(evaluation("string concatenation requires strings"));
                    }
                    Ok(Fragment::Shared(value))
                }
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Value::String(xrack_runtime::concat_text(parts)))
    }

    pub(super) fn eval_binary(
        &self,
        operator: BinaryOperator,
        lhs: &Expr,
        rhs: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let left = self.evaluate(lhs, args)?;
        if (operator == BinaryOperator::And && left == Value::Bool(false))
            || (operator == BinaryOperator::Or && left == Value::Bool(true))
        {
            return Ok(left);
        }
        binary(self.program(), operator, left, self.evaluate(rhs, args)?)
    }

    pub(super) fn eval_string_function(
        &self,
        kind: xrack_syntax::builtins::StringFunction,
        inputs: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        const N: usize = xrack_syntax::builtins::StringFunction::MAX_PARAMETERS;
        let mut owned = [const { None }; N];
        let mut shared = [const { None }; N];
        let mut refs = [&Value::Bool(false); N];
        if inputs.len() > refs.len() {
            return Err(evaluation("invalid string function arity"));
        }
        for (index, input) in inputs.iter().enumerate() {
            if let Some(value) = self.borrow_text_argument(input)? {
                shared[index] = Some(value);
            } else {
                owned[index] = Some(self.evaluate(input, args)?);
            }
        }
        for index in 0..inputs.len() {
            refs[index] = shared[index]
                .as_deref()
                .or(owned[index].as_ref())
                .unwrap_or(&Value::Bool(false));
        }
        string_function(kind, &refs[..inputs.len()])
    }

    pub(super) fn eval_system_appearance(
        &self,
        property: xrack_syntax::builtins::SystemAppearanceProperty,
    ) -> Result<Value> {
        use xrack_syntax::builtins::SystemAppearanceProperty::*;
        let appearance = &self.0.system_appearance;
        Ok(match property {
            ColorScheme => Value::ColorScheme(appearance.color_scheme()),
            LayoutDirection => Value::LayoutDirection(appearance.layout_direction()),
            IncreasedContrast => Value::Bool(appearance.increased_contrast()),
            ReduceMotion => Value::Bool(appearance.reduce_motion()),
        })
    }

    pub(super) fn eval_format_number(
        &self,
        input: &Expr,
        decimals: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let input = self.evaluate(input, args)?;
        let Value::Int(decimals) = self.evaluate(decimals, args)? else {
            return Err(evaluation("number format precision requires an int"));
        };
        let locale = &self.0.locale;
        let catalog = self.0.program.translations.as_deref();
        let text = match input {
            Value::Int(value) => locale.format_number_int(catalog, value, decimals),
            Value::Float(value) => locale.format_number_float(catalog, value, decimals),
            _ => return Err(evaluation("number format requires an int or float")),
        };
        Ok(Value::String(text))
    }

    pub(super) fn eval_parse_number(
        &self,
        input: &Expr,
        fallback: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let Value::String(input) = self.evaluate(input, args)? else {
            return Err(evaluation("number parsing requires a string"));
        };
        let Value::Float(fallback) = self.evaluate(fallback, args)? else {
            return Err(evaluation("number parsing fallback requires a float"));
        };
        Ok(Value::Float(self.0.locale.parse_number(
            self.0.program.translations.as_deref(),
            &input,
            fallback,
        )))
    }

    pub(super) fn eval_stringify(&self, input: &Expr, args: &[Value]) -> Result<Value> {
        Ok(Value::String(match self.evaluate(input, args)? {
            Value::Int(v) => v.to_string(),
            Value::Float(v) => v.to_string(),
            Value::Bool(v) => v.to_string(),
            Value::Date(v) => v.to_string(),
            Value::Time(v) => v.to_string(),
            _ => return Err(evaluation("invalid stringify operand")),
        }))
    }

    pub(super) fn eval_gradient(
        &self,
        angle: &Option<Expr>,
        stops: &[(Expr, Expr)],
        cache: &Option<StaticCache<Value>>,
        args: &[Value],
    ) -> Result<Value> {
        let build = || {
            let angle_degrees = angle
                .as_ref()
                .map(|angle| match self.evaluate(angle, args)? {
                    Value::Float(degrees) => Ok(degrees),
                    _ => Err(evaluation("invalid gradient angle")),
                })
                .transpose()?;
            let stops = stops
                .iter()
                .map(|(color, offset)| {
                    let Value::Color(color) = self.evaluate(color, args)? else {
                        return Err(evaluation("invalid gradient stop color"));
                    };
                    let Value::Float(offset) = self.evaluate(offset, args)? else {
                        return Err(evaluation("invalid gradient stop offset"));
                    };
                    Ok(GradientStop { color, offset })
                })
                .collect::<Result<Vec<_>>>()?
                .into();
            let brush = if let Some(angle_degrees) = angle_degrees {
                Brush::Linear {
                    angle_degrees,
                    stops,
                }
            } else {
                Brush::Radial { stops }
            };
            Ok(Value::Brush(brush))
        };
        if let Some(cache) = cache {
            cache.get_or_init(build).clone()
        } else {
            build()
        }
    }

    pub(super) fn eval_translate(
        &self,
        id: &str,
        arguments: &[(String, Expr)],
        args: &[Value],
    ) -> Result<Value> {
        use xrack_runtime::TranslationValue;
        let catalog = self
            .0
            .program
            .translations
            .as_ref()
            .ok_or_else(|| evaluation("missing translation catalog"))?;
        let args = arguments
            .iter()
            .map(|(name, expr)| {
                let value = match self.evaluate(expr, args)? {
                    Value::Int(value) => TranslationValue::from(value),
                    Value::Float(value) => TranslationValue::from(value),
                    Value::String(value) => TranslationValue::from(value),
                    _ => return Err(evaluation("invalid translation argument")),
                };
                Ok((name.as_str(), value))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Value::String(catalog.translate(&self.0.locale, id, &args)))
    }

    pub(super) fn eval_make_font(&self, fields: &[Expr; 4], args: &[Value]) -> Result<Value> {
        let values = self.arguments(fields, args)?;
        let [
            Value::String(family),
            Value::Length(size),
            Value::Int(weight),
            Value::Bool(italic),
        ] = values.as_slice()
        else {
            return Err(evaluation("invalid font constructor arguments"));
        };
        Ok(Value::Font(xrack_runtime::Font {
            family: family.clone(),
            size: *size,
            weight: *weight,
            italic: *italic,
        }))
    }
}
