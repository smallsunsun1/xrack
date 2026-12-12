//! Generate Rust expressions for operators.

use crate::{
    BinaryOperator, ColorFunction, ExpressionContext, Generator, GradientRef, OperationRef,
    TokenStream, Type, UnaryOperator, ValueRef, binary_operator, format_ident, quote, ty,
    value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn emit_color_function(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let a = arg(0)?;
        let b = arg(1)?;
        Ok(
            match ColorFunction::parse(value).ok_or("unknown color function")? {
                ColorFunction::Rgb | ColorFunction::Rgba => {
                    let c = arg(2)?;
                    let alpha = if value == "rgb" { quote!(1.0) } else { arg(3)? };
                    quote!(::xrack_runtime::Color::from_rgba(#a, #b, #c, #alpha))
                }
                ColorFunction::WithAlpha => quote!((#a).with_alpha(#b)),
                ColorFunction::Mix => {
                    let amount = arg(2)?;
                    quote!((#a).mix(#b, #amount))
                }
            },
        )
    }

    pub(super) fn emit_format_fixed(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let number = arg(0)?;
        let precision = value
            .parse::<usize>()
            .map_err(|_| "invalid fixed precision")?;
        Ok(if value_type(self.operand(op, 0)?)? == Type::Int {
            quote!(::xrack_runtime::format_fixed_int(#number, #precision))
        } else {
            quote!(::xrack_runtime::format_fixed_float(#number, #precision))
        })
    }

    pub(super) fn emit_linear_gradient(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let GradientRef { angle, stops } = GradientRef::from_operation(op)?;
        let operand = |value: ValueRef<'a>| {
            let expression = value
                .defining_operation()
                .ok_or("gradient operand has no definition")?;
            self.expr_in(expression, context)
        };
        let stops = stops
            .into_iter()
            .map(|(color, offset)| {
                let (color, offset) = (operand(color)?, operand(offset)?);
                Ok(quote!(::xrack_runtime::GradientStop { color: #color, offset: #offset }))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let brush = if let Some(angle) = angle {
            let angle = operand(angle)?;
            quote!(::xrack_runtime::Brush::Linear {
                angle_degrees: #angle,
                stops: ::std::sync::Arc::from([#(#stops),*]),
            })
        } else {
            quote!(::xrack_runtime::Brush::Radial {
                stops: ::std::sync::Arc::from([#(#stops),*]),
            })
        };
        Ok(
            if self.use_visual_plan
                && let Some(group) = GradientRef::static_group(op)
            {
                let cache = format_ident!("__XR_GRADIENT_{group}");
                quote!(#cache.get_or_init(|| #brush).clone())
            } else {
                brush
            },
        )
    }

    pub(super) fn emit_unary(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let arg = arg(0)?;
        Ok(match UnaryOperator::from_operation(op)? {
            UnaryOperator::Positive => arg,
            UnaryOperator::Negate if value_type(op)? == Type::Int => {
                quote!(::core::primitive::i64::wrapping_neg(#arg))
            }
            UnaryOperator::Negate if value_type(op)? == Type::Length => {
                quote!(::xrack_runtime::Length(-(#arg).0))
            }
            UnaryOperator::Negate => quote!((-#arg)),
            UnaryOperator::Not => quote!((!#arg)),
        })
    }

    pub(super) fn emit_binary(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let scalar = |index| {
            let definition = self.operand(op, index)?;
            let expression = self.expr_in(definition, context)?;
            Ok::<_, String>(if value_type(definition)? == Type::Length {
                quote!((#expression).0)
            } else {
                expression
            })
        };
        let (left, right) = (scalar(0)?, scalar(1)?);
        let operator = binary_operator(BinaryOperator::from_operation(op)?);
        let expression = quote!((#left #operator #right));
        Ok(if value_type(op)? == Type::Length {
            quote!(::xrack_runtime::Length(#expression))
        } else {
            expression
        })
    }

    pub(super) fn emit_scene_measure_path(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let Type::RecordList(record) = value_type(op)? else {
            return Err("scene measurement requires a record model".into());
        };
        let row_ty = ty(&Type::Record(record));
        let scene = arg(0)?;
        let points = arg(1)?;
        Ok(quote!(::xrack_runtime::scene3d::measure_path(
            &(#scene),
            &(#points),
            |row: &#row_ty| if row.follow {
                ::xrack_runtime::scene3d::MeasurePoint3D::Surface(row.anchor.clone())
            } else {
                ::xrack_runtime::scene3d::MeasurePoint3D::Fixed(row.position)
            },
            |mut row, measured| {
                row.position = measured.position;
                row.valid = measured.valid;
                row.segment = measured.segment;
                row.distance = measured.distance;
                row
            },
        )))
    }
}
