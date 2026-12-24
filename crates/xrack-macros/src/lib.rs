//! Optional native control interfaces and ECS derives for components and resources.
#![forbid(unsafe_code)]

mod item;
mod material;

#[proc_macro_derive(XRackMaterial, attributes(material, uniform, texture))]
pub fn xrack_material(input: TokenStream) -> TokenStream {
    material::derive(input).unwrap_or_else(|e| e.into_compile_error().into())
}
mod value;

#[proc_macro_derive(XRackValue)]
pub fn xrack_value(input: TokenStream) -> TokenStream {
    value::derive(input, false).unwrap_or_else(|e| e.into_compile_error().into())
}

#[proc_macro_derive(XRackEnum)]
pub fn xrack_enum(input: TokenStream) -> TokenStream {
    value::derive(input, true).unwrap_or_else(|e| e.into_compile_error().into())
}

#[proc_macro_derive(XRackItem, attributes(property, signal, xrack))]
pub fn xrack_item(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    item::derive(input).unwrap_or_else(|error| error.into_compile_error().into())
}

/// Read Rust declarations at build time without executing the widget's code.
#[proc_macro]
pub fn item_source(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    item::source(input).unwrap_or_else(|error| error.into_compile_error().into())
}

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

/// Generate safe, typed property access. Only visible fields require a codec.
#[proc_macro_derive(Reflect, attributes(ecs, inspect))]
pub fn reflect(input: TokenStream) -> TokenStream {
    derive_reflect(parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(|e| e.into_compile_error().into())
}
fn derive_reflect(mut input: DeriveInput) -> syn::Result<TokenStream> {
    let mut path: Path = parse_quote!(::xrack_ecs);
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("ecs")) {
        attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident("crate") {
                return Err(meta.error("expected crate path"));
            }
            path = meta.value()?.parse()?;
            Ok(())
        })?;
    }
    let cases: Vec<_> = match &input.data {
        Data::Struct(data) => vec![(None, &data.fields)],
        Data::Enum(data) if !data.variants.is_empty() => {
            data.variants.iter().map(|v| (Some(v), &v.fields)).collect()
        }
        _ => {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "expected a struct or nonempty enum",
            ));
        }
    };
    let is_enum = matches!(input.data, Data::Enum(_));
    let mut variant_keys = std::collections::BTreeSet::new();
    let mut choices = Vec::new();
    let mut selector_read = Vec::new();
    let mut selector_write = Vec::new();
    let mut indices = Vec::new();
    let mut read_arms = Vec::new();
    let mut write_arms = Vec::new();
    let mut adjust_arms = Vec::new();
    let mut list_arms = Vec::new();
    let mut visit_arms = Vec::new();
    let mut schema = Vec::new();
    for (i, (variant, fields)) in cases.into_iter().enumerate() {
        let mut initial = Vec::new();
        let mut bindings = Vec::new();
        let mut keys = std::collections::BTreeSet::new();
        let mut visits = Vec::new();
        let mut lists = Vec::new();
        let mut properties = Vec::new();
        let mut reads = Vec::new();
        let mut adjusts = Vec::new();
        let mut writes = Vec::new();
        for (i, field) in fields.iter().enumerate() {
            let binding = quote::format_ident!("__xr_f{}", i);
            let mut skip = false;
            let mut read_only = false;
            let mut stable_name: Option<syn::LitStr> = None;
            let mut label: Option<syn::LitStr> = None;
            let mut step: i32 = 1;
            let mut min: Option<syn::Expr> = None;
            let mut max: Option<syn::Expr> = None;
            let mut max_items: Option<u16> = None;
            for attr in field
                .attrs
                .iter()
                .filter(|a| a.path().is_ident("inspect") || a.path().is_ident("ecs"))
            {
                attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("skip") {
                        skip = true;
                    } else if meta.path.is_ident("read_only") {
                        read_only = true;
                    } else if meta.path.is_ident("name") {
                        stable_name = Some(meta.value()?.parse()?);
                    } else if meta.path.is_ident("label") {
                        label = Some(meta.value()?.parse()?);
                    } else if meta.path.is_ident("step") {
                        let amount: syn::LitInt = meta.value()?.parse()?;
                        step = amount.base10_parse()?;
                        if step < 1 {
                            return Err(meta.error("step must be positive"));
                        }
                    } else if meta.path.is_ident("min") {
                        min = Some(meta.value()?.parse()?);
                    } else if meta.path.is_ident("max") {
                        max = Some(meta.value()?.parse()?);
                    } else if meta.path.is_ident("max_items") {
                        let size: syn::LitInt = meta.value()?.parse()?;
                        let limit = size.base10_parse()?;
                        if limit == 0 || max_items.replace(limit).is_some() {
                            return Err(meta.error("expected a single positive list limit"));
                        }
                    } else {
                        return Err(meta.error(
                            "expected skip, read_only, name, label, step, min, max or max_items",
                        ));
                    }
                    Ok(())
                })?;
            }
            let member = field
                .ident
                .clone()
                .map(syn::Member::Named)
                .unwrap_or_else(|| syn::Member::Unnamed(i.into()));
            let ty = &field.ty;
            if variant.is_some() {
                input
                    .generics
                    .make_where_clause()
                    .predicates
                    .push(parse_quote!(#ty: ::core::default::Default));
                initial.push(quote!(#member: ::core::default::Default::default()));
            }
            if skip {
                continue;
            }
            bindings.push(quote!(#member:#binding));
            let key = field
                .ident
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_else(|| i.to_string());
            let key = stable_name.map_or(key, |s| s.value());
            if key.trim().is_empty()
                || key.starts_with('$')
                || key.contains(['.', '[', ']'])
                || !keys.insert(key.clone())
            {
                return Err(syn::Error::new_spanned(
                    field,
                    "expected a unique, nonempty field name without path delimiters",
                ));
            }
            let desc = |bound: &Option<syn::Expr>| match bound {
                Some(value) => quote!(::core::option::Option::Some(::core::stringify!(#value))),
                None => quote!(::core::option::Option::None),
            };
            let (lower, mut upper) = (desc(&min), desc(&max));
            if let Some(size) = max_items {
                if min.is_some() || max.is_some() {
                    return Err(syn::Error::new_spanned(
                        field,
                        "list length uses max_items, not scalar bounds",
                    ));
                }
                let size = size.to_string();
                upper = quote!(::core::option::Option::Some(#size));
            }
            let label = label.map_or_else(|| key.clone(), |v| v.value());

            let metadata = quote!(#path::Property{
                name:#key,label:#label,step:#step,kind:<#ty as #path::Reflect>::KIND,
                ty: ::core::stringify!(#ty),read_only:#read_only,min:#lower,max:#upper
            });
            properties.push(metadata.clone());
            input
                .generics
                .make_where_clause()
                .predicates
                .push(parse_quote!(#ty:#path::Reflect));
            visits.push(quote!(#path::value::visit_child(#binding,prefix,
            #metadata,parent.read_only,visitor);));
            reads.push(quote!(#key=><#ty as #path::Reflect>::read_field(#binding,tail)));
            if read_only {
                let denied = quote!(#key=>::core::result::Result::Err(#path::EditError::ReadOnly));
                adjusts.push(denied.clone());
                writes.push(denied.clone());
                lists.push(denied);
                continue;
            }
            adjusts.push(quote!(#key=>{
                let delta=direction.checked_mul(#step).ok_or(#path::EditError::InvalidValue)?;
                <#ty as #path::Reflect>::adjusted_field(#binding,tail,delta)
            }));
            if let Some(limit) = max_items {
                let limit = usize::from(limit);
                lists.push(quote!(#key=>#path::value::edit_list(#binding,tail,edit,#limit)));
                writes
                    .push(quote!(#key=>#path::value::write_list_field(#binding,tail,text,#limit)));
                continue;
            }
            lists.push(quote!(#key=><#ty as #path::Reflect>::edit_list(#binding,tail,edit)));
            if min.is_none() && max.is_none() {
                writes.push(quote!(#key=><#ty as #path::Reflect>::write_field(#binding,tail,text)));
            } else {
                let low=min.map(|v|quote!(if value < #v {return ::core::result::Result::Err(#path::EditError::InvalidValue);}));
                let high=max.map(|v|quote!(if value > #v {return ::core::result::Result::Err(#path::EditError::InvalidValue);}));
                writes.push(quote!(#key=>{
                if !tail.is_empty(){return ::core::result::Result::Err(#path::EditError::UnknownField);}
                let value=<#ty as #path::PropertyValue>::parse_field(text)?;
                #low #high
                *#binding=value;
                ::core::result::Result::Ok(())
            }));
            }
        }

        let (pattern, key) = if let Some(variant) = variant {
            let ident = &variant.ident;
            let mut key = ident.to_string();
            let mut label = None;
            for attr in variant
                .attrs
                .iter()
                .filter(|a| a.path().is_ident("inspect"))
            {
                attr.parse_nested_meta(|m| {
                    if m.path.is_ident("name") {
                        key = m.value()?.parse::<syn::LitStr>()?.value();
                    } else if m.path.is_ident("label") {
                        label = Some(m.value()?.parse::<syn::LitStr>()?.value());
                    } else {
                        return Err(m.error("expected name or label"));
                    }
                    Ok(())
                })?;
            }
            if key.trim().is_empty()
                || key == "value"
                || key.starts_with('$')
                || key.contains(['.', '[', ']'])
                || !variant_keys.insert(key.clone())
            {
                return Err(syn::Error::new_spanned(
                    ident,
                    "expected unique, nonempty variant names",
                ));
            }
            let label = label.unwrap_or_else(|| key.clone());
            choices.push(quote!(#path::Variant{key:#key,label:#label}));

            let pattern = quote!(Self::#ident{..});
            selector_read.push(quote!(#pattern=>#key));
            indices.push(quote!(#pattern=>#i));
            selector_write.push(quote!(#key=>{
                if !matches!(self,#pattern){*self=Self::#ident{#(#initial),*};}
            }));
            (quote!(Self::#ident{#(#bindings,)* ..}), key)
        } else {
            schema = properties;
            (quote!(Self{#(#bindings,)* ..}), String::new())
        };
        let split =
            quote!(#path::value::variant_tail(name,#key).and_then(#path::value::split_field));
        read_arms.push(quote!(#pattern=>{
            let (key,tail)=#split.ok()?;
            match key{#(#reads,)* _=>::core::option::Option::None}
        }));
        let checked = |arms: Vec<_>| {
            quote!(#pattern=>{
                let (key,tail)=#split?;
                match key{#(#arms,)* _=>::core::result::Result::Err(#path::EditError::UnknownField)}
            })
        };
        write_arms.push(checked(writes));
        adjust_arms.push(checked(adjusts));
        list_arms.push(checked(lists));
        let prefix = variant.map(|_| {
            quote! {
                visitor(prefix,parent,::std::string::String::from(#key));
                let __xr_scope=#path::value::variant_path(prefix,#key);
                let prefix=__xr_scope.as_str();
            }
        });
        visit_arms.push(quote!(#pattern=>{#prefix #(#visits)*}));
    }
    let kind = is_enum
        .then(|| quote!(const KIND:#path::FieldKind=#path::FieldKind::Choice(&[#(#choices),*]);));
    let select_read=is_enum.then(||quote!{
        if name.is_empty(){return ::core::option::Option::Some(::std::string::String::from(match self{#(#selector_read),*}));}
    });
    let select_write=is_enum.then(||quote!{
        if name.is_empty(){
            match text{#(#selector_write,)* _=>return ::core::result::Result::Err(#path::EditError::InvalidValue)}
            return ::core::result::Result::Ok(());
        }
    });
    let select_adjust=is_enum.then(||quote!{
        if name.is_empty(){
            let current=match self{#(#indices),*};
            let #path::FieldKind::Choice(items)=<Self as #path::Reflect>::KIND else{return ::core::result::Result::Err(#path::EditError::InvalidValue)};
            let next=(current as i64+direction as i64).rem_euclid(items.len() as i64);
            return ::core::result::Result::Ok(::std::string::String::from(items[next as usize].key));
        }
    });
    let name = &input.ident;
    let (params, args, bounds) = input.generics.split_for_impl();
    Ok(quote!{
        impl #params #path::Reflect for #name #args #bounds{
            const USES_FIELD_DECODER: ::core::primitive::bool = true;
            #kind
            const PROPERTIES:&'static [#path::Property]=&[#(#schema),*];
            fn visit(&self,prefix:&str,parent:#path::Property,visitor:&mut dyn FnMut(&str,#path::Property,::std::string::String)){
                match self{#(#visit_arms),*}
            }
            fn read_field(&self,name:&str)->::core::option::Option<::std::string::String>{
                #select_read match self{#(#read_arms),*}
            }
            fn adjusted_field(&self,name:&str,direction:i32)->::core::result::Result<::std::string::String,#path::EditError>{
                #select_adjust match self{#(#adjust_arms),*}
            }
            fn write_field(&mut self,name:&str,text:&str)->::core::result::Result<(),#path::EditError>{
                #select_write match self{#(#write_arms),*}
            }
            fn edit_list(&mut self,name:&str,edit:#path::ListEdit)->::core::result::Result<(),#path::EditError>{
                match self{#(#list_arms),*}
            }
        }
    }.into())
}
