//! Generate Rust expressions for values.

use crate::{
    ExpressionContext, Generator, OperationKind, OperationRef, RecordUpdateRef, TokenStream,
    TranslationRef, Type, format_ident, ident, quote, ty, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn emit_source_directory(
        &self,
        op: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let (source, absolute, web) =
            xrack_resources::visual::canvas_source_paths(op, self.entry_file);
        Ok(quote!({
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            let directory = #web.to_owned();
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            let directory = ::xrack_runtime::canvas_source_directory(#source, #absolute);
            directory
        }))
    }

    pub(super) fn emit_system_color_scheme(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let property =
            xrack_syntax::builtins::SystemAppearanceProperty::from_operation_kind(op.kind())
                .ok_or("unknown system appearance operation")?;
        let method = ident(property.name());
        Ok(quote!(#receiver.__state.__appearance.#method()))
    }

    pub(super) fn emit_locale_function(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let catalog = if self.has_translation_catalog {
            quote!(::core::option::Option::Some(__xr_catalog))
        } else {
            quote!(::core::option::Option::None)
        };
        let binding = quote!(#receiver.__state.__locale);
        let call = match op.kind() {
            OperationKind::Locale => quote!(#binding.locale(#catalog)),
            OperationKind::FormatNumber => {
                let (value, decimals) = (arg(0)?, arg(1)?);
                let method = if value_type(self.operand(op, 0)?)? == Type::Int {
                    format_ident!("format_number_int")
                } else {
                    format_ident!("format_number_float")
                };
                quote!(#binding.#method(#catalog, #value, #decimals))
            }
            _ => {
                let (text, fallback) = (arg(0)?, arg(1)?);
                quote!(#binding.parse_number(#catalog, &(#text), #fallback))
            }
        };
        Ok(if self.has_translation_catalog {
            quote!(__XR_TRANSLATIONS.with(|__xr_catalog| #call))
        } else {
            call
        })
    }

    pub(super) fn emit_translate(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let translation = TranslationRef::from_operation(op)?;
        let id = translation.id;
        let (names, values): (Vec<_>, Vec<_>) = translation
            .arguments
            .into_iter()
            .map(|(name, value)| {
                let value = value
                    .defining_operation()
                    .ok_or("translation argument has no definition")?;
                Ok((name, self.expr_in(value, context)?))
            })
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .unzip();
        Ok(quote!(__XR_TRANSLATIONS.with(|catalog| catalog.translate(
            &#receiver.__state.__locale, #id,
            &[#((#names, ::xrack_runtime::TranslationValue::from(#values))),*],
        ))))
    }

    pub(super) fn emit_array(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let items = (0..op.operand_count())
            .map(arg)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(quote!(::xrack_runtime::VecModel::from(
            ::std::vec![#(#items),*]
        )))
    }

    pub(super) fn emit_make_record(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let Type::Record(name) = value_type(op)? else {
            return Err("expected a record type".into());
        };
        let fields = self
            .records
            .get(name.as_ref())
            .ok_or_else(|| format!("unknown record `{name}`"))?;
        if let Some(variants) = self.enums.get(name.as_ref()) {
            let tag = self.operand(op, 0)?;
            let variant = tag
                .attribute("value")
                .filter(|_| tag.kind() == OperationKind::Literal)
                .and_then(|value| value.parse::<usize>().ok())
                .and_then(|index| variants.get(index))
                .ok_or("enum constructor requires a valid constant discriminant")?;
            let name = ident(&name);
            if !variant.fields.is_empty() {
                return Err("legacy enum construction requires a unit variant".into());
            }
            let variant = ident(&variant.name);
            return Ok(quote!(#name::#variant));
        }
        let name = ident(&name);
        let values = (0..op.operand_count())
            .map(arg)
            .collect::<Result<Vec<_>, _>>()?;
        let names = fields.iter().map(|field| ident(&field.name));
        Ok(quote!(#name { #(#names: #values),* }))
    }

    pub(super) fn emit_update_record(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let record = ty(&value_type(op)?);
        let update = RecordUpdateRef::from_operation(op)?;
        let fields = update
            .fields
            .into_iter()
            .map(|(name, value)| {
                let name = ident(name);
                let value = value
                    .defining_operation()
                    .ok_or("record field has no definition")?;
                let value = self.expr_in(value, context)?;
                Ok(quote!(#name: #value))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let base = update
            .base
            .defining_operation()
            .ok_or("record update base has no definition")?;
        let base = self.expr_in(base, context)?;
        Ok(quote!(#record { #(#fields,)* ..#base }))
    }

    pub(super) fn emit_date_months(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let from = arg(0)?;
        let to = arg(1)?;
        Ok(if op.kind() == OperationKind::DateMonths {
            quote!((#from).months_through(#to))
        } else {
            let date = arg(2)?;
            quote!((#from).month_index(#to, #date))
        })
    }

    pub(super) fn emit_date_add_days(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let (date, offset, fallback) = (arg(0)?, arg(1)?, arg(2)?);
        let method = if op.kind() == OperationKind::DateAddDays {
            quote!(add_days)
        } else {
            quote!(add_months_clamped)
        };
        Ok(quote!((#date).#method(#offset).unwrap_or_else(|| #fallback)))
    }

    pub(super) fn emit_image_dimension(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let image = arg(0)?;
        let axis = match value {
            "width" => 0usize,
            "height" => 1usize,
            _ => return Err("invalid image dimension".into()),
        };
        Ok(quote!(::core::primitive::i64::from((#image).size()[#axis])))
    }

    pub(super) fn emit_get_field(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let record = arg(0)?;
        if value == xrack_syntax::ast::ENUM_TAG_FIELD
            && matches!(value_type(self.operand(op, 0)?)?, Type::Record(name) if self.enums.contains_key(name.as_ref()))
        {
            return Ok(quote!((#record).__xr_discriminant()));
        }
        let field = ident(value);
        if let Some((item, index)) = context.projected_row
            && let source = self.operand(op, 0)?
            && source.kind() == OperationKind::Param
            && source.attr("value")? == item
            && matches!(
                value_type(op)?,
                Type::Int
                    | Type::Float
                    | Type::Bool
                    | Type::String
                    | Type::Color
                    | Type::Length
                    | Type::MeshAsset3D
                    | Type::MeshMaterial3D
            )
        {
            let row = format_ident!("__xr_projection_{index}");
            // Immutable mesh handles can use their own signal. Updating a
            // pose should not reread the complete record or its material.
            let read = if matches!(
                value_type(op)?,
                Type::String | Type::MeshAsset3D | Type::MeshMaterial3D
            ) {
                quote!(v.#field.clone())
            } else {
                quote!(v.#field)
            };
            let compare = match value_type(op)? {
                Type::Float => quote!(a.#field.to_bits()!=b.#field.to_bits()),
                Type::Length => quote!(a.#field.0.to_bits()!=b.#field.0.to_bits()),
                _ => quote!(a.#field!=b.#field),
            };
            return Ok(quote!(#row.project_field(#value, |v|#read,|a,b,_|#compare)));
        }
        Ok(quote!((#record).#field))
    }
}
