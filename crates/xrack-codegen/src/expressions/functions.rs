//! Generate Rust expressions for functions.

use crate::{
    ExpressionContext, Generator, MathFunction, OperationRef, StringFunction, TokenStream, Type,
    quote, ty, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn emit_spatial_query(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let axes = xrack_syntax::operation::spatial_axes(value).ok_or("invalid spatial axes")?;
        let left = self.expr_in(self.operand(op, 0)?, context)?;
        if op.kind() == crate::OperationKind::SpatialFinite {
            let field = |axis: usize| crate::ident(["x", "y", "z"][axis]);
            let first = field(axes[0]);
            let rest = axes[1..].iter().copied().map(field);
            return Ok(quote!({
                let __xr_point = #left;
                __xr_point.#first.is_finite() #(&& __xr_point.#rest.is_finite())*
            }));
        }
        let distance = op.operand_count() == 2;
        let origin = if distance {
            let right = self.expr_in(self.operand(op, 1)?, context)?;
            quote!(let __xr_origin = #right;)
        } else {
            quote!()
        };
        let field = |index: usize| {
            let axis = crate::ident(["x", "y", "z"][index]);
            if distance {
                quote!((__xr_point.#axis - __xr_origin.#axis))
            } else {
                quote!(__xr_point.#axis)
            }
        };
        let mut norm = field(axes[0]);
        for &axis in &axes[1..] {
            let next = field(axis);
            norm = quote!((#norm).hypot(#next));
        }
        Ok(quote!({
            let __xr_point = #left;
            #origin
            #norm
        }))
    }

    pub(super) fn emit_math_function(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let kind = MathFunction::parse(value).ok_or("unknown math function")?;
        let input_type = value_type(self.operand(op, 0)?)?;
        let unwrap = matches!(input_type, Type::Length | Type::Percent);
        let operand = |index| -> Result<TokenStream, String> {
            let operand = arg(index)?;
            Ok(if unwrap {
                quote!((#operand).0)
            } else {
                operand
            })
        };
        let a = operand(0)?;
        let expression = match kind {
            MathFunction::Min => {
                let b = operand(1)?;
                if input_type == Type::Int {
                    quote!((#a).min(#b))
                } else {
                    quote!(::xrack_runtime::min_float(#a, #b))
                }
            }
            MathFunction::Max => {
                let b = operand(1)?;
                if input_type == Type::Int {
                    quote!((#a).max(#b))
                } else {
                    quote!(::xrack_runtime::max_float(#a, #b))
                }
            }
            MathFunction::Clamp => {
                let (b, c) = (operand(1)?, operand(2)?);
                if input_type == Type::Int {
                    quote!(::xrack_runtime::clamp_int(#a, #b, #c))
                } else {
                    quote!(::xrack_runtime::clamp_float(#a, #b, #c))
                }
            }
            MathFunction::Mod => {
                let b = operand(1)?;
                if input_type == Type::Int {
                    quote!(::xrack_runtime::modulo_int(#a, #b))
                } else {
                    quote!((#a).rem_euclid(#b))
                }
            }
            MathFunction::BitAnd => {
                let b = operand(1)?;
                quote!((#a) & (#b))
            }
            MathFunction::BitOr => {
                let b = operand(1)?;
                quote!((#a) | (#b))
            }
            MathFunction::Sign => quote!(::xrack_runtime::number_sign(#a)),
            MathFunction::Sqrt => quote!((#a).sqrt()),
            MathFunction::Pow => {
                let b = operand(1)?;
                quote!((#a).powf(#b))
            }
            MathFunction::Exp => quote!((#a).exp()),
            MathFunction::Ln => quote!((#a).ln()),
            MathFunction::Log => {
                let b = operand(1)?;
                quote!((#a).log(#b))
            }
            MathFunction::Sin => quote!((#a).sin()),
            MathFunction::Cos => quote!((#a).cos()),
            MathFunction::Tan => quote!((#a).tan()),
            MathFunction::Asin => quote!((#a).asin()),
            MathFunction::Acos => quote!((#a).acos()),
            MathFunction::Atan => quote!((#a).atan()),
            MathFunction::Atan2 => {
                let b = operand(1)?;
                quote!((#a).atan2(#b))
            }
            MathFunction::Hypot => {
                let b = operand(1)?;
                quote!((#a).hypot(#b))
            }
            MathFunction::ToRadians => quote!((#a).to_radians()),
            MathFunction::ToDegrees => quote!((#a).to_degrees()),
            MathFunction::IsFinite => quote!((#a).is_finite()),
            MathFunction::Abs if input_type == Type::Int => quote!((#a).saturating_abs()),
            MathFunction::Abs => quote!((#a).abs()),
            MathFunction::Floor => quote!(::xrack_runtime::floor_to_int(#a)),
            MathFunction::Ceil => quote!(::xrack_runtime::ceil_to_int(#a)),
        };
        Ok(if unwrap {
            let wrapper = ty(&input_type);
            quote!(#wrapper(#expression))
        } else {
            expression
        })
    }

    pub(super) fn emit_string_function(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let text = |index| self.text_fragment(self.operand(op, index)?, context);
        let kind = StringFunction::parse(value).ok_or("unknown string function")?;
        let a = if matches!(
            kind,
            StringFunction::PlainText
                | StringFunction::ToHtml
                | StringFunction::InlineImage
                | StringFunction::Table
                | StringFunction::TextWithAlternatives
        ) {
            arg(0)?
        } else {
            text(0)?
        };
        Ok(match kind {
            StringFunction::InlineImage => {
                let (description, width, height) = (text(1)?, arg(2)?, arg(3)?);
                quote!(::xrack_runtime::StyledText::image_or_alt(#a,(#description).as_ref(),#width,#height))
            }
            StringFunction::Table => {
                let columns = arg(1)?;
                quote!(::xrack_runtime::StyledText::table(#a,#columns).unwrap_or_default())
            }
            StringFunction::TextWithAlternatives => quote!((#a).plain_text_with_alternatives()),
            StringFunction::FromMarkdown => {
                quote!(::xrack_runtime::StyledText::markdown_or_plain((#a).as_ref()))
            }
            StringFunction::FromHtml => {
                quote!(::xrack_runtime::StyledText::html_or_plain((#a).as_ref()))
            }
            StringFunction::FromMarkdownWithLists => {
                quote!(::xrack_runtime::StyledText::markdown_lists_or_plain((#a).as_ref()))
            }
            StringFunction::FromHtmlWithLists => {
                quote!(::xrack_runtime::StyledText::html_lists_or_plain((#a).as_ref()))
            }
            StringFunction::PlainText => quote!((#a).text().to_owned()),
            StringFunction::ToHtml => quote!((#a).to_html()),
            StringFunction::Trim => quote!((#a).as_ref().trim().to_owned()),
            StringFunction::IsEmpty => quote!((#a).as_ref().is_empty()),
            StringFunction::Contains => {
                let b = text(1)?;
                quote!((#a).as_ref().contains((#b).as_ref()))
            }
            StringFunction::StartsWith => {
                let b = text(1)?;
                quote!((#a).as_ref().starts_with((#b).as_ref()))
            }
            StringFunction::EndsWith => {
                let b = text(1)?;
                quote!((#a).as_ref().ends_with((#b).as_ref()))
            }
            StringFunction::ReplaceAll => {
                let (from, to) = (text(1)?, text(2)?);
                quote!((#a).as_ref().replace((#from).as_ref(), (#to).as_ref()))
            }
            StringFunction::Lowercase => quote!((#a).as_ref().to_lowercase()),
            StringFunction::Uppercase => quote!((#a).as_ref().to_uppercase()),
            StringFunction::IsInt => {
                quote!(::xrack_runtime::parse_int((#a).as_ref()).is_some())
            }
            StringFunction::IsFloat => {
                quote!(::xrack_runtime::parse_float((#a).as_ref()).is_some())
            }
            StringFunction::ToInt | StringFunction::ToFloat => {
                let fallback = arg(1)?;
                let parse = if value == "to-int" {
                    quote!(::xrack_runtime::parse_int)
                } else {
                    quote!(::xrack_runtime::parse_float)
                };
                quote!(#parse((#a).as_ref()).unwrap_or(#fallback))
            }
            StringFunction::CharacterCount => {
                quote!(::xrack_runtime::character_count((#a).as_ref()))
            }
            StringFunction::Split | StringFunction::Join => {
                return Err("invalid scalar string function".into());
            }
        })
    }
}
