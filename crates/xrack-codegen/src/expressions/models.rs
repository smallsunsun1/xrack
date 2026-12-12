//! Generate Rust expressions for models.

use crate::{
    ExpressionContext, Generator, OperationKind, OperationRef, TokenStream, Type, field_access,
    ident, quote, ty, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn emit_model_query(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let Type::RecordList(record) = value_type(self.operand(op, 0)?)? else {
            return Err("model query requires a record model".into());
        };
        let row_ty = ty(&Type::Record(record.clone()));
        let read = |path: &str| {
            let path = field_access(path.split('.'));
            quote!(row #path)
        };
        let model = arg(0)?;
        let operation = op.kind();
        Ok(if operation == OperationKind::ModelIndexOf {
            let field = read(value);
            let key = arg(1)?;
            quote!({
                let __xr_model = #model;
                let __xr_key = #key;
                __xr_model.first_index(|row: &#row_ty| {
                    ::core::convert::AsRef::<str>::as_ref(&#field)
                        == ::core::convert::AsRef::<str>::as_ref(&__xr_key)
                })
            })
        } else {
            let projection = if let Some(count) = value.strip_suffix("[]") {
                let field = read(count);
                quote!(#field.len() as ::core::primitive::f64)
            } else if let Some((list, path)) = value.split_once("[].") {
                let field = read(list);
                let Type::RecordList(inner) = self.record_field_type(record, list)? else {
                    return Err("invalid numeric model projection".into());
                };
                let inner = ty(&Type::Record(inner));
                let path = field_access(path.split('.'));
                let number = quote!(|item: &#inner| item #path as ::core::primitive::f64);
                if operation == OperationKind::ModelSumPrefix {
                    quote!(#field.sum_prefix(::core::primitive::i64::MAX, __xr_option, #number))
                } else {
                    quote!(#field.numeric_bound(__xr_option, #number))
                }
            } else {
                let field = read(value);
                quote!(#field as ::core::primitive::f64)
            };
            let project = quote!(|row: &#row_ty| #projection);
            let parameter = arg(1)?;
            match operation {
                OperationKind::ModelSumPrefix => {
                    let sign = arg(2)?;
                    quote!({
                        let __xr_model = #model;
                        let __xr_end = #parameter;
                        let __xr_option = #sign;
                        __xr_model.sum_prefix(__xr_end, __xr_option, #project)
                    })
                }
                OperationKind::ModelNumericBound => {
                    let upper = arg(2)?;
                    quote!({
                        let __xr_model = #model;
                        let __xr_fallback = #parameter;
                        let __xr_option = #upper;
                        let __xr_bound = __xr_model.numeric_bound(__xr_option, #project);
                        if __xr_bound.is_finite() { __xr_bound } else { __xr_fallback }
                    })
                }
                _ => quote!((#model).nearest_index(#parameter, #project)),
            }
        })
    }

    pub(super) fn emit_model_filter(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let Type::RecordList(record) = value_type(op)? else {
            return Err("model projection requires a record model".into());
        };
        let field_ty = self.record_field_type(record.clone(), value)?;
        let row_ty = ty(&Type::Record(record));
        let path: Vec<_> = value.split('.').map(ident).collect();
        let model = arg(0)?;
        let option = arg(1)?;
        Ok(if op.kind() != OperationKind::ModelSortBy {
            if field_ty != Type::String {
                return Err("model filter requires a string field".into());
            }
            if op.kind() == OperationKind::ModelLookup {
                quote!((#model).lookup_text(#value, &(#option), |row: &#row_ty| Some(row.#(#path).*.as_str())))
            } else {
                quote!((#model).filter_text_indexed(#value, &(#option), |row: &#row_ty| Some(row.#(#path).*.as_str())))
            }
        } else {
            if !matches!(field_ty, Type::Int | Type::String) {
                return Err("model sort requires an int or string field".into());
            }
            if field_ty == Type::String {
                quote!((#model).sorted_text_indexed(#value, #option, |row: &#row_ty| Some(row.#(#path).*.as_str())))
            } else {
                quote!((#model).sorted(#option, |a: &#row_ty, b: &#row_ty| a.#(#path).*.cmp(&b.#(#path).*)))
            }
        })
    }
}
