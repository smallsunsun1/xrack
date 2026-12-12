//! Generate Rust expressions for records.

use crate::{
    ExpressionContext, Generator, Literal, OperationKind, OperationRef, TokenStream, Type,
    enum_binding_ident, enum_variant_tokens, ident, quote, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn emit_enum_construct(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let Type::Record(name) = value_type(op)? else {
            return Err("expected an enum type".into());
        };
        let variant = op
            .integer_attribute("tag")
            .and_then(|tag| usize::try_from(tag).ok())
            .and_then(|tag| self.enums.get(name.as_ref())?.get(tag))
            .ok_or("unknown enum variant")?;
        let fields = op
            .string_array_attribute("fields")
            .ok_or("missing enum payload fields")?;
        let values = fields
            .into_iter()
            .enumerate()
            .map(|(index, field)| Ok((ident(field), arg(index)?)))
            .collect::<Result<Vec<_>, String>>()?;
        enum_variant_tokens(&ident(&name), variant, &values)
    }

    pub(super) fn emit_enum_match(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let operand = self.operand(op, 0)?;
        let Type::Record(name) = value_type(operand)? else {
            return Err("expected an enum scrutinee".into());
        };
        let variants = self.enums.get(name.as_ref()).ok_or("unknown enum schema")?;
        let subject = arg(0)?;
        let name = ident(&name);
        let arms = op
            .children_of(OperationKind::EnumCase)
            .map(|case| {
                let ordinal = case
                    .integer_attribute("ordinal")
                    .and_then(|index| usize::try_from(index).ok())
                    .ok_or("invalid enum case ordinal")?;
                let variant = variants.get(ordinal).ok_or("unknown enum case variant")?;
                let scope = case.attr("name")?;
                let fields = variant
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(index, field)| {
                        let binding = enum_binding_ident(&format!("{scope}_{index}"));
                        (ident(&field.name), quote!(#binding))
                    })
                    .collect::<Vec<_>>();
                let pattern = enum_variant_tokens(&name, variant, &fields)?;
                let result = case
                    .children_of(OperationKind::EnumResult)
                    .next()
                    .ok_or("missing enum case result")?;
                let body = self.expr_in(self.operand(result, 0)?, context)?;
                Ok(quote!(#pattern => #body,))
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(quote!(match #subject { #(#arms)* }))
    }

    pub(super) fn emit_match_enum(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let discriminant = arg(0)?;
        let branches = (1..op.operand_count())
            .map(arg)
            .collect::<Result<Vec<_>, _>>()?;
        let mut cases = branches.iter().enumerate();
        let (_, fallback) = cases.next().ok_or("enum match has no arms")?;
        let cases = cases.map(|(index, code)| {
            let index = Literal::i64_unsuffixed(index as i64);
            quote!(#index => #code,)
        });
        Ok(quote!(match #discriminant { #(#cases)* _ => #fallback }))
    }
}
