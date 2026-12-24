//! Rust records cross a native item boundary using the regular XR record ABI.
use proc_macro::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, Result};

pub(super) fn derive(tokens: TokenStream, enumeration: bool) -> Result<TokenStream> {
    interface(syn::parse(tokens)?, enumeration).map(|(_, t)| t)
}

pub(super) fn interface(input: DeriveInput, enumeration: bool) -> Result<(String, TokenStream)> {
    if !input.generics.params.is_empty() {
        return Err(Error::new_spanned(
            input.generics,
            "export a concrete value type",
        ));
    }
    let name = input.ident;
    let label = name.to_string();
    let mut members = Vec::new();
    let (kind, header, encode, decode) = match input.data {
        Data::Struct(s) if !enumeration => {
            let Fields::Named(fields) = s.fields else {
                return Err(Error::new(name.span(), "XRackValue expects named fields"));
            };
            let mut encode = Vec::new();
            let mut decode = Vec::new();
            for field in fields.named {
                if field
                    .attrs
                    .iter()
                    .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
                {
                    return Err(Error::new_spanned(
                        field,
                        "conditional record fields are not supported",
                    ));
                }
                let key = field
                    .ident
                    .ok_or_else(|| Error::new(name.span(), "unnamed field"))?;
                let wire = key.to_string().trim_start_matches("r#").replace('_', "-");
                let ty = field.ty;
                members.push(format!("{wire}: {}", crate::item::spelling(&ty)?));
                encode.push(quote! { fields.insert(::std::string::String::from(#wire), <#ty as ::xrack::WidgetValue>::encode(&self.#key)); });
                decode.push(
                    quote! { #key: <#ty as ::xrack::WidgetValue>::decode(record.field(#wire)?)? },
                );
            }
            let count = members.len();
            (
                quote!(Record),
                "struct",
                quote!(#(#encode)*),
                quote! {
                    if record.fields().len()!=#count {return ::core::option::Option::None;}
                    ::core::option::Option::Some(Self {#(#decode),*})
                },
            )
        }
        Data::Enum(e) if enumeration => {
            let mut encode = Vec::new();
            let mut decode = Vec::new();
            for (index, v) in e.variants.into_iter().enumerate() {
                if !matches!(v.fields, Fields::Unit)
                    || v.discriminant.is_some()
                    || v.attrs
                        .iter()
                        .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
                {
                    return Err(Error::new_spanned(
                        v,
                        "XRackEnum expects unconditional unit variants with implicit tags",
                    ));
                }
                let id = v.ident;
                let tag = index as i64;
                members.push(id.to_string());
                encode.push(quote! { Self::#id => #tag });
                decode.push(quote! { #tag => Self::#id });
            }
            (
                quote!(Enum),
                "enum",
                quote! {
                    let tag=match self { #(#encode),* };
                    fields.insert("discriminant".into(),::xrack::Value::Int(tag));
                },
                quote! {
                    let ::xrack::Value::Int(tag)=record.field("discriminant")? else {return ::core::option::Option::None;};
                    ::core::option::Option::Some(match *tag {#(#decode,)* _=>return ::core::option::Option::None})
                },
            )
        }
        _ => {
            return Err(Error::new(
                name.span(),
                "use XRackValue for a struct or XRackEnum for an enum",
            ));
        }
    };
    if members.is_empty() {
        return Err(Error::new(
            name.span(),
            "an exported value needs at least one member",
        ));
    }
    let source = format!("export {header} {label} {{ {} }}\n", members.join(", "));
    Ok((source,quote!{
        impl ::xrack::WidgetRecord for #name { const NAME: &'static str=#label; }
        impl ::xrack::WidgetValue for #name {
            const TYPE: ::xrack::ItemValueType=::xrack::ItemValueType::#kind(#label);
            fn encode(&self)->::xrack::Value {
                let mut fields=::std::collections::BTreeMap::new();
                #encode
                ::xrack::Value::Record(::xrack::RecordValue::new(#label,fields))
            }
            fn decode(value:&::xrack::Value)->::core::option::Option<Self> {
                let ::xrack::Value::Record(record)=value else {return ::core::option::Option::None;};
                if record.name()!=#label {return ::core::option::Option::None;}
                #decode
            }
        }
    }.into()))
}
