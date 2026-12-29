//! One parser for the derive and for the Cargo build script. The generated
//! source contains only declarations. Previewing it never loads native code.
use proc_macro::TokenStream;
use quote::quote;
use syn::{
    Attribute, Data, DeriveInput, Error, Fields, GenericArgument, Ident, LitStr, PathArguments,
    Result, Type,
};

struct Input {
    reactive: bool,
    field: Ident,
    ty: Type,
    key: String,
    writable: bool,
}
struct Output {
    field: Ident,
    key: String,
    tuple: bool,
    types: Vec<Type>,
}
struct Interface {
    slots: Vec<String>,
    private_fields: Vec<(Ident, bool)>,
    accessible: Option<String>,
    name: Ident,
    key: String,
    source: String,
    inputs: Vec<Input>,
    signals: Vec<Output>,
}

fn last(ty: &Type) -> Result<&syn::PathSegment> {
    if let Type::Path(path) = ty
        && path.qself.is_none()
        && let Some(segment) = path.path.segments.last()
    {
        return Ok(segment);
    }
    Err(Error::new_spanned(ty, "expected a named XRack value type"))
}

pub(super) fn spelling(ty: &Type) -> Result<String> {
    let segment = last(ty)?;
    if segment.ident == "VecModel"
        && let PathArguments::AngleBracketed(args) = &segment.arguments
        && args.args.len() == 1
        && let Some(GenericArgument::Type(inner)) = args.args.first()
    {
        let name = spelling(inner)?;
        if matches!(name.as_str(), "int" | "string" | "Date")
            || name.starts_with(|c: char| c.is_ascii_uppercase())
        {
            return Ok(format!("[{name}]"));
        }
    }
    if !matches!(segment.arguments, PathArguments::None) {
        return Err(Error::new_spanned(
            ty,
            "generic item properties are not supported",
        ));
    }
    Ok(match segment.ident.to_string().as_str() {
        "String" => "string",
        "bool" => "bool",
        "i32" | "i64" => "int",
        "f64" => "float",
        "Color" => "color",
        "Length" => "length",
        "Point2D" => "point2d",
        "Point3D" => "point3d",
        "Time" => "Time",
        "Date" => "Date",
        "ColorScheme" => "ColorScheme",
        "StyledText" => "styled-text",
        name if name.starts_with(|c: char| c.is_ascii_uppercase()) => return Ok(name.to_owned()),
        _ => return Err(Error::new_spanned(ty, "unsupported XRack item value type")),
    }
    .to_owned())
}

fn property_type(ty: &Type) -> Result<(&Type, bool)> {
    let segment = last(ty)?;
    if segment.ident == "Property" || segment.ident == "ItemProperty" {
        if let PathArguments::AngleBracketed(args) = &segment.arguments
            && args.args.len() == 1
            && let Some(GenericArgument::Type(inner)) = args.args.first()
        {
            return Ok((inner, true));
        }
        return Err(Error::new_spanned(ty, "expected xrack::ui::Property<T>"));
    }
    Ok((ty, false))
}

fn payload(ty: &Type) -> Result<(bool, Vec<Type>)> {
    let segment = last(ty)?;
    if segment.ident == "Signal"
        && let PathArguments::AngleBracketed(args) = &segment.arguments
        && args.args.len() == 1
        && let Some(GenericArgument::Type(inner)) = args.args.first()
    {
        return Ok(match inner {
            Type::Tuple(tuple) => (true, tuple.elems.iter().cloned().collect()),
            _ => (false, vec![inner.clone()]),
        });
    }
    Err(Error::new_spanned(
        ty,
        "#[signal] expects Signal<T>, Signal<()> or Signal<(T, U, ...)>",
    ))
}

fn interface(input: DeriveInput) -> Result<Interface> {
    if !input.generics.params.is_empty() {
        return Err(Error::new_spanned(
            input.generics,
            "XRackItem requires a concrete type",
        ));
    }
    let name = input.ident;
    let Data::Struct(data) = input.data else {
        return Err(Error::new(name.span(), "XRackItem requires a struct"));
    };
    let Fields::Named(fields) = data.fields else {
        return Err(Error::new(name.span(), "XRackItem requires named fields"));
    };
    let package = std::env::var("CARGO_PKG_NAME").unwrap_or_else(|_| "local".to_string());
    let mut key = format!("{package}.{name}");
    let mut accessible_name = None;
    let mut slots = Vec::new();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("xrack")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("implementation") {
                key = meta.value()?.parse::<LitStr>()?.value();
                Ok(())
            } else if meta.path.is_ident("slots") {
                let names = meta.value()?.parse::<LitStr>()?;
                for name in names.value().split(',').map(str::trim) {
                    if !name.starts_with(|c: char| c.is_ascii_lowercase())
                        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                        || slots.iter().any(|s| s == name)
                    {
                        return Err(meta.error("expected unique comma-separated slot names"));
                    }
                    slots.push(name.to_owned());
                }
                Ok(())
            } else if meta.path.is_ident("accessible_name") {
                accessible_name = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            } else {
                Err(meta.error("expected implementation, slots or accessible_name"))
            }
        })?;
    }
    if key.is_empty()
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-_:".contains(&c))
    {
        return Err(Error::new(name.span(), "invalid XRack implementation name"));
    }
    let mut result = Interface {
        slots,
        private_fields: Vec::new(),
        accessible: accessible_name.clone(),
        source: format!(
            "export component {name} inherits CustomItem {{\n    implementation: \"{key}\";\n"
        ),
        key,
        name,
        inputs: vec![],
        signals: vec![],
    };
    let mut has_name = accessible_name.is_some();
    let mut has_description = false;
    if let Some(label) = accessible_name {
        if label.chars().any(char::is_control) {
            return Err(Error::new(result.name.span(), "invalid accessible name"));
        }
        result
            .source
            .push_str(&format!("    accessible-name: {label:?};\n"));
    }
    for item in fields.named {
        let field = item
            .ident
            .ok_or_else(|| Error::new(result.name.span(), "unnamed item field"))?;
        let mut ports = item
            .attrs
            .iter()
            .filter(|a| a.path().is_ident("property") || a.path().is_ident("signal"));
        let Some(attr) = ports.next() else { continue };
        if ports.next().is_some() {
            return Err(Error::new_spanned(
                attr,
                "expected one property or signal per field",
            ));
        }
        if item
            .attrs
            .iter()
            .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
        {
            return Err(Error::new_spanned(
                attr,
                "conditional item fields cannot have a stable interface",
            ));
        }
        let key = field.to_string().trim_start_matches("r#").replace('_', "-");
        if key.starts_with('-') || key.ends_with('-') || key.contains("--") {
            return Err(Error::new(
                field.span(),
                "expected a field name in snake_case",
            ));
        }
        if attr.path().is_ident("property") {
            let (inner, reactive) = property_type(&item.ty)?;
            let mut accessibility = None;
            let writable = if matches!(attr.meta, syn::Meta::Path(_)) {
                false
            } else {
                let modes = attr.parse_args_with(
                    syn::punctuated::Punctuated::<Ident, syn::Token![,]>::parse_terminated,
                )?;
                let names: Vec<_> = modes.iter().map(Ident::to_string).collect();
                let options: Vec<_> = names.iter().map(String::as_str).collect();
                match options.as_slice() {
                    ["in_out"] => true,
                    ["accessible_name"] | ["accessible_description"] => {
                        if spelling(inner)? != "string" {
                            return Err(Error::new_spanned(
                                attr,
                                "an accessible name or description requires a string input",
                            ));
                        }
                        let (defined, property) = if options[0] == "accessible_name" {
                            (&mut has_name, "accessible-name")
                        } else {
                            (&mut has_description, "accessible-description")
                        };
                        if std::mem::replace(defined, true) {
                            return Err(Error::new_spanned(
                                attr,
                                format!("duplicate {property} on this item"),
                            ));
                        }
                        if matches!(key.as_str(), "accessible-name" | "accessible-description") {
                            return Err(Error::new_spanned(
                                &field,
                                "choose a field name distinct from the built-in accessibility properties",
                            ));
                        }
                        accessibility = Some(property);
                        false
                    }
                    ["local"] | ["local", "paint"] => {
                        if !reactive {
                            return Err(Error::new_spanned(
                                attr,
                                "a local reactive field requires xrack::ui::Property<T>",
                            ));
                        }
                        result.private_fields.push((field, options.len() == 2));
                        continue;
                    }
                    _ => {
                        return Err(Error::new_spanned(
                            attr,
                            "expected #[property] or one of in_out, accessible_name, accessible_description, local or local, paint",
                        ));
                    }
                }
            };
            let mode = if writable { "in-out" } else { "in" };
            let ty = spelling(inner)?;
            result
                .source
                .push_str(&format!("    {mode} property <{ty}> {key};\n"));
            if let Some(property) = accessibility {
                result
                    .source
                    .push_str(&format!("    {property} <- root.{key};\n"));
            }
            result.inputs.push(Input {
                field,
                reactive,
                ty: inner.clone(),
                key,
                writable,
            });
        } else {
            if !matches!(attr.meta, syn::Meta::Path(_)) {
                return Err(Error::new_spanned(attr, "expected #[signal]"));
            }
            let (tuple, types) = payload(&item.ty)?;
            let parameters = types
                .iter()
                .enumerate()
                .map(|(i, t)| Ok(format!("arg{i}: {}", spelling(t)?)))
                .collect::<Result<Vec<_>>>()?;
            result
                .source
                .push_str(&format!("    signal {key}({});\n", parameters.join(", ")));
            result.signals.push(Output {
                field,
                key,
                tuple,
                types,
            });
        }
    }
    for slot in &result.slots {
        let outlet = if slot == "content" {
            "@children".to_owned()
        } else {
            format!("@slot({slot})")
        };
        result.source.push_str(&format!(
            "    Rectangle {{ content-slot: \"{slot}\"; {outlet}; }}\n"
        ));
    }
    result.source.push_str("}\n");
    Ok(result)
}

pub(super) fn derive(input: TokenStream) -> Result<TokenStream> {
    let Interface {
        slots,
        private_fields,
        accessible,
        name,
        key,
        source,
        inputs,
        signals,
    } = interface(syn::parse(input)?)?;
    let accessible = match accessible {
        Some(value) => quote!(::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    };
    let properties = inputs.iter().map(
        |Input {
             ty,
             key,
             writable,
             reactive,
             ..
         }| {
            quote! {
                ::xrack::ItemPropertyInfo {
                    name: #key, ty: <#ty as ::xrack::WidgetValue>::TYPE,
                    writable: #writable, reactive: #reactive,
                }
            }
        },
    );
    let events = signals.iter().map(|Output { key, types, .. }| {
        quote! {
            ::xrack::ItemSignalInfo {
                name: #key, arguments: &[#(<#types as ::xrack::WidgetValue>::TYPE),*],
            }
        }
    });
    let reactive = !private_fields.is_empty() || inputs.iter().any(|f| f.reactive);
    let local_bindings = private_fields.iter().map(|(field, paint)| {
        let effect = if *paint {
            quote!(Paint)
        } else {
            quote!(Layout)
        };
        quote!(self.#field.bind_local(__bindings, ::xrack::CustomItemUpdate::#effect);)
    });
    let bind = inputs.iter().filter(|f| f.reactive).map(
        |Input {
             field,
             key,
             writable,
             ..
         }| {
            quote! {
                self.#field.bind_item(__bindings, #key, #writable);
            }
        },
    );
    let fields: Vec<_> = inputs.iter().map(|input| &input.key).collect();
    // Decode every input before updating the instance. Generated locals keep
    // field names such as "value" and "fields" out of the binding scope.
    let locals: Vec<_> = (0..inputs.len())
        .map(|i| quote::format_ident!("__input_{i}"))
        .collect();
    let read = inputs.iter().zip(&locals).map(
        |(
            Input {
                field,
                ty,
                key,
                reactive,
                ..
            },
            local,
        )| {
            let decode = if *reactive {
                quote!(|v| self.#field.decode_item(v))
            } else {
                quote!(<#ty as ::xrack::WidgetValue>::decode)
            };
            quote! {
                let ::core::option::Option::Some(#local) =
                    __values.field(#key).and_then(#decode)
                else { return false; };
            }
        },
    );
    let assign = inputs.iter().zip(&locals).map(
        |(
            Input {
                field, reactive, ..
            },
            local,
        )| {
            if *reactive {
                quote!(self.#field.sync_item(#local);)
            } else {
                quote!(self.#field = #local;)
            }
        },
    );
    let write = inputs
        .iter()
        .filter(|input| input.writable && !input.reactive)
        .map(|Input { field, key, .. }| {
            quote! {
                __out.changed(#key, ::xrack::WidgetValue::encode(&self.#field),__values);
            }
        });
    let watch = signals.iter().map(
        |Output {
             field,
             key,
             types,
             tuple,
         }| {
            let values = types.iter().enumerate().map(|(i, _)| {
                let index = syn::Index::from(i);
                if *tuple {
                    quote!(::xrack::WidgetValue::encode(&__payload.#index))
                } else {
                    quote!(::xrack::WidgetValue::encode(__payload))
                }
            });
            quote!(__out.watch(#key,&self.#field,|__payload| ::std::vec![#(#values),*]);)
        },
    );
    Ok(quote! {
        impl ::xrack::XRackItem for #name {
            const IMPLEMENTATION: &'static str = #key;
            const DESCRIPTOR: ::xrack::ItemDescriptor = ::xrack::ItemDescriptor {
                slots: &[#(#slots),*],
                name: stringify!(#name), implementation: #key, accessible_name: #accessible,
                properties: &[#(#properties),*], signals: &[#(#events),*],
            };
            const HAS_PROPERTIES: bool = #reactive;
            fn bind_properties(&self, __bindings: &::xrack::ItemBindings) { #(#bind)* #(#local_bindings)* }
            const DECLARATION: &'static str = #source;
            const INPUTS: &'static [&'static str] = &[#(#fields),*];
            fn load_inputs(&mut self,__values:&::xrack::RecordValue)->bool {
                #(#read)*
                #(#assign)*
                true
            }
            fn write_inputs(&self,__values:&::xrack::RecordValue,__out:&mut ::xrack::WidgetOutput) {
                #(#write)*
            }
            fn listen(&self,__out:&mut ::xrack::WidgetOutput) { #(#watch)* }
        }
    }
    .into())
}

fn derives(attr: &Attribute, name: &str) -> bool {
    attr.path().is_ident("derive")
        && attr
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|items| {
                items
                    .iter()
                    .any(|path| path.segments.last().is_some_and(|s| s.ident == name))
            })
}

#[cfg(test)]
mod accessibility_tests {
    use super::interface;

    #[test]
    fn translated_inputs_bind_native_accessibility_properties() {
        let item = interface(syn::parse_quote! {
            pub struct Meter {
                #[property(accessible_name)]
                action_label: String,
                #[property(accessible_description)]
                details: Property<String>,
            }
        })
        .unwrap();
        assert!(
            item.source
                .contains("accessible-name <- root.action-label;")
        );
        assert!(
            item.source
                .contains("accessible-description <- root.details;")
        );
        assert!(item.inputs.iter().all(|field| !field.writable));
    }

    #[test]
    fn inaccessible_or_ambiguous_labels_are_diagnostics() {
        for input in [
            syn::parse_quote! { pub struct Wrong { #[property(accessible_name)] count: i64 } },
            syn::parse_quote! {
                #[xrack(accessible_name = "Static")]
                pub struct TwoNames { #[property(accessible_name)] caption: String }
            },
            syn::parse_quote! {
                pub struct Duplicate {
                    #[property(accessible_description)] a: String,
                    #[property(accessible_description)] b: String,
                }
            },
            syn::parse_quote! {
                pub struct SelfReference { #[property(accessible_name)] accessible_name: String }
            },
        ] {
            assert!(interface(input).is_err());
        }
    }
}

pub(super) fn source(input: TokenStream) -> Result<TokenStream> {
    let path: LitStr = syn::parse(input)?;
    let root = std::env::var_os("CARGO_MANIFEST_DIR")
        .ok_or_else(|| Error::new(path.span(), "expected a Cargo build script"))?;
    let file = std::path::PathBuf::from(root).join(path.value());
    let contents = std::fs::read_to_string(&file).map_err(|e| Error::new(path.span(), e))?;
    let parsed = syn::parse_file(&contents).map_err(|e| Error::new(path.span(), e))?;
    let mut declaration = String::new();
    let mut names = std::collections::BTreeSet::new();
    for item in &parsed.items {
        let (attrs, vis, enumeration) = match item {
            syn::Item::Struct(s) => (&s.attrs, &s.vis, false),
            syn::Item::Enum(s) => (&s.attrs, &s.vis, true),
            _ => continue,
        };
        let marker = if enumeration {
            "XRackEnum"
        } else {
            "XRackValue"
        };
        if !attrs.iter().any(|a| derives(a, marker)) {
            continue;
        }
        if !matches!(vis, syn::Visibility::Public(_))
            || attrs
                .iter()
                .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
        {
            return Err(Error::new(
                path.span(),
                "exported value types must be unconditional public declarations",
            ));
        }
        let (source, _) = super::value::interface(syn::parse2(quote!(#item))?, enumeration)?;
        declaration.push_str(&source);
    }
    for item in parsed.items {
        if let syn::Item::Struct(item) = item
            && item.attrs.iter().any(|a| derives(a, "XRackItem"))
        {
            if !matches!(item.vis, syn::Visibility::Public(_)) {
                return Err(Error::new(
                    path.span(),
                    "exported XRackItem structs must be public",
                ));
            }
            if item
                .attrs
                .iter()
                .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
            {
                return Err(Error::new(
                    path.span(),
                    "conditional exports cannot have a stable interface",
                ));
            }
            let spec =
                interface(syn::parse2(quote!(#item))?).map_err(|e| Error::new(path.span(), e))?;
            if !names.insert(spec.key) {
                return Err(Error::new(path.span(), "duplicate item implementation"));
            }
            declaration.push_str(&spec.source);
        }
    }
    if names.is_empty() {
        return Err(Error::new(
            path.span(),
            "no public #[derive(XRackItem)] struct in this file",
        ));
    }
    Ok(quote! {{
        const _: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", #path));
        #declaration
    }}
    .into())
}
