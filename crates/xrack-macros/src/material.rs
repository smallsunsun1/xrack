use proc_macro::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, LitStr, Result};

pub(super) fn derive(input: TokenStream) -> Result<TokenStream> {
    let input: DeriveInput = syn::parse(input)?;
    let name = input.ident;
    let mut label = None;
    for a in input.attrs.iter().filter(|a| a.path().is_ident("material")) {
        if label.is_some() {
            return Err(Error::new_spanned(a, "duplicate material name"));
        }
        label = Some(a.parse_args::<LitStr>()?);
    }
    let label =
        label.ok_or_else(|| Error::new(name.span(), "supply #[material(\"my.shader\")]"))?;
    if label.value().trim().is_empty() || !input.generics.params.is_empty() {
        return Err(Error::new(
            name.span(),
            "expected a named, concrete material",
        ));
    }
    let Data::Struct(s) = input.data else {
        return Err(Error::new(name.span(), "expected a material struct"));
    };
    let Fields::Named(fields) = s.fields else {
        return Err(Error::new(name.span(), "expected named fields"));
    };
    let mut uniforms = Vec::new();
    let mut image = None;
    for f in fields.named {
        let field = f
            .ident
            .ok_or_else(|| Error::new(name.span(), "expected a named field"))?;
        let mut annotations = f
            .attrs
            .iter()
            .filter(|a| a.path().is_ident("uniform") || a.path().is_ident("texture"));
        let Some(attr) = annotations.next() else {
            return Err(Error::new(
                field.span(),
                "mark the field #[uniform] or #[texture]",
            ));
        };
        if annotations.next().is_some() {
            return Err(Error::new(field.span(), "expected one material annotation"));
        }
        if attr.path().is_ident("uniform") {
            if uniforms.len() == 4 {
                return Err(Error::new(
                    field.span(),
                    "mesh materials accept at most four f32 uniforms",
                ));
            }
            uniforms.push(quote!(input.#field));
        } else {
            if image.is_some() {
                return Err(Error::new(
                    field.span(),
                    "mesh materials accept one optional texture",
                ));
            }
            image = Some(quote!(::core::convert::Into::into(input.#field)));
        }
    }
    uniforms.resize_with(4, || quote!(0.0_f32));
    let image = image.unwrap_or_else(|| quote!(::core::option::Option::None));
    Ok(quote! {
        impl ::core::convert::From<#name> for ::xrack::PaintMaterial {
            fn from(input:#name)->Self{ Self::Shader{name:#label.into(), uniforms:[#(#uniforms),*],image:#image} }
        }
    }.into())
}
