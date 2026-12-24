//! Checked conversion of typed live host records, including enum payloads.
use super::*;
use crate::types::{enum_variant_tokens, from_host, to_host};
use xrack_syntax::ast::{ENUM_TAG_FIELD, Parameter};

pub(super) fn unpack(ty: &Type, value: TokenStream) -> TokenStream {
    match ty {
        Type::Record(name) => {
            let record = ident(name);
            quote!(#record::__xr_from_record(&(#value)))
        }
        Type::RecordList(name) => {
            let record = ident(name);
            quote!({
                let (kind, rows) = (#value).into_model();
                if &*kind == #name {
                    rows.snapshot_field().iter().map(#record::__xr_from_record).collect::<::core::option::Option<::std::vec::Vec<_>>>()
                } else { ::core::option::Option::None }
            })
        }
        _ => quote!(::core::option::Option::Some(#value)),
    }
}

fn decode(field: &Parameter) -> Result<TokenStream, String> {
    let name = &field.name;
    let ty = &field.ty;
    if *ty == Type::Image {
        return Ok(quote!(record.field(#name)?.host_image()?));
    }
    let variant = value_variant(ty)?;
    let value = if matches!(ty, Type::Record(_) | Type::RecordList(_)) {
        let inner = unpack(ty, quote!(value.clone()));
        quote!((#inner)?)
    } else {
        unpack_value(ty, quote!(value.clone()))
    };
    let alternate = match ty {
        Type::IntList => Some(quote!(IntModel)),
        Type::StringList => Some(quote!(StringModel)),
        Type::DateList => Some(quote!(DateModel)),
        _ => None,
    }
    .map(|model| quote!(::xrack_runtime::Value::#model(model) => model.snapshot_untracked(),));
    Ok(from_host(
        quote!(match record.field(#name)? {
            ::xrack_runtime::Value::#variant(value) => #value,
            #alternate
            _ => return ::core::option::Option::None,
        }),
        ty,
    ))
}

fn encode(field: &Parameter, source: TokenStream) -> Result<TokenStream, String> {
    let key = &field.name;
    let variant = value_variant(&field.ty)?;
    let value = pack_value(&field.ty, &variant, to_host(source, &field.ty));
    Ok(quote!(fields.insert(::std::string::String::from(#key), #value);))
}

pub(crate) fn codec(record: &xrack_mlir::RecordDeclRef<'_>) -> Result<TokenStream, String> {
    named_codec(record, record.name)
}

pub(crate) fn named_codec(
    record: &xrack_mlir::RecordDeclRef<'_>,
    name: &str,
) -> Result<TokenStream, String> {
    let rust = ident(record.name);
    let mut encode_body = TokenStream::new();
    let decoded = if record.variants.is_empty() {
        let mut fields = Vec::new();
        for field in &record.fields {
            let key = ident(&field.name);
            encode_body.extend(encode(field, quote!(self.#key))?);
            let value = decode(field)?;
            fields.push(quote!(#key: #value));
        }
        quote!(Self { #(#fields),* })
    } else {
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        for (index, variant) in record.variants.iter().enumerate() {
            let tag = index as i64;
            let mut names = Vec::new();
            let mut values = Vec::new();
            let mut store = TokenStream::new();
            for (i, field) in variant.fields.iter().enumerate() {
                let key = ident(&field.name);
                let bind = format_ident!("field_{i}");
                store.extend(encode(field, quote!(#bind))?);
                names.push((key.clone(), quote!(#bind)));
                values.push((key, decode(field)?));
            }
            let pattern = enum_variant_tokens(&rust, variant, &names)?;
            let create = enum_variant_tokens(&rust, variant, &values)?;
            reads.push(quote!(#tag => #create,));
            writes.push(quote!(#pattern => {
                fields.insert(::std::string::String::from(#ENUM_TAG_FIELD), ::xrack_runtime::Value::Int(#tag));
                #store
            }));
        }
        encode_body.extend(quote!(match self { #(#writes)* }));
        quote!({
            let ::xrack_runtime::Value::Int(tag) = record.field(#ENUM_TAG_FIELD)? else { return ::core::option::Option::None; };
            match *tag { #(#reads)* _ => return ::core::option::Option::None }
        })
    };
    Ok(quote! {
        #[allow(dead_code, non_snake_case)]
        impl #rust {
            pub(crate) fn __xr_from_record(record: &::xrack_runtime::RecordValue) -> ::core::option::Option<Self> {
                if record.name() != #name { return ::core::option::Option::None; }
                ::core::option::Option::Some(#decoded)
            }
            pub(crate) fn __xr_into_record(self) -> ::xrack_runtime::RecordValue {
                let mut fields = ::std::collections::BTreeMap::new();
                #encode_body
                ::xrack_runtime::RecordValue::new(#name, fields)
            }
        }
    })
}
