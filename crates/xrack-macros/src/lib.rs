//! Optional derives. The simulation runtime itself only needs std.
#![forbid(unsafe_code)]

use proc_macro::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Path, parse_macro_input, parse_quote};

#[proc_macro_derive(Component, attributes(ecs))]
pub fn component(input: TokenStream) -> TokenStream {
    derive(parse_macro_input!(input as DeriveInput), true)
        .unwrap_or_else(|err| err.into_compile_error().into())
}

#[proc_macro_derive(Resource, attributes(ecs))]
pub fn resource(input: TokenStream) -> TokenStream {
    derive(parse_macro_input!(input as DeriveInput), false)
        .unwrap_or_else(|err| err.into_compile_error().into())
}

fn derive(mut input: DeriveInput, component: bool) -> syn::Result<TokenStream> {
    let mut path: Path = parse_quote!(::xrack_ecs);
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("ecs")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("crate") {
                path = meta.value()?.parse()?;
                Ok(())
            } else {
                Err(meta.error("expected #[ecs(crate = path)]"))
            }
        })?;
    }
    let mut fields = Vec::new();
    if let Data::Struct(data) = &input.data {
        for (i, field) in data.fields.iter().enumerate() {
            let mut skip = false;
            for attr in field.attrs.iter().filter(|a| a.path().is_ident("ecs")) {
                attr.parse_nested_meta(|meta| {
                    if component && meta.path.is_ident("skip") {
                        skip = true;
                        Ok(())
                    } else {
                        Err(meta.error("only component fields support #[ecs(skip)]"))
                    }
                })?;
            }
            if !skip {
                let name = field
                    .ident
                    .as_ref()
                    .map_or_else(|| i.to_string(), ToString::to_string);
                let ty = &field.ty;
                fields.push(quote!(#path::Field { name: #name, ty: ::core::stringify!(#ty) }));
            }
        }
    }
    let ident = &input.ident;
    input
        .generics
        .make_where_clause()
        .predicates
        .push(parse_quote!(
            Self: ::core::marker::Send + ::core::marker::Sync + 'static
        ));
    let (params, args, bounds) = input.generics.split_for_impl();
    Ok(if component {
        quote! {
            impl #params #path::Component for #ident #args #bounds {
                const FIELDS: &'static [#path::Field] = &[#(#fields),*];
            }
        }
    } else {
        quote!(impl #params #path::Resource for #ident #args #bounds {})
    }
    .into())
}
