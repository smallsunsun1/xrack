//! Typed interfaces for Rust implementations of .xr components derived from
//! CustomItem. Both sides are derived from the same verified declarations.
use super::{
    Ident, ItemKind, Module, OperationKind, OperationRef, TokenStream, Type, format_ident, getter,
    ident, quote, rust_name, ty,
};

struct Field<'a> {
    name: &'a str,
    kind: Type,
    writable: bool,
}
struct Signal<'a> {
    name: &'a str,
    arguments: Vec<Type>,
}

struct Ports<'a> {
    fields: Vec<Field<'a>>,
    signals: Vec<Signal<'a>>,
}

fn scalar(kind: &Type) -> Option<Ident> {
    macro_rules! scalar_types {
        ($($name:ident),+) => {
            match kind {
                $(Type::$name => Some(format_ident!("{}", stringify!($name))),)+
                _ => None,
            }
        };
    }
    scalar_types!(
        Bool,
        Int,
        Float,
        String,
        Length,
        Color,
        Date,
        Time,
        ColorScheme,
        Point2D,
        Point3D,
        StyledText
    )
}

fn ports(component: OperationRef<'_>, strict: bool) -> Result<Ports<'_>, String> {
    let mut fields = Vec::new();
    let mut signals = Vec::new();
    let unsupported = |name: &str, kind: &Type| {
        format!("unsupported native item type {} for {name}", kind.name())
    };
    for op in component.children() {
        match op.kind() {
            OperationKind::Property
                if matches!(op.attribute("visibility"), Some("in" | "in-out")) =>
            {
                let name = op.attr("name")?;
                let kind = op.operand(0).ok_or("missing item input")?.xr_type()?;
                if scalar(&kind).is_some() {
                    fields.push(Field {
                        name,
                        kind,
                        writable: op.attr("visibility")? == "in-out" && op.host_writable(),
                    });
                } else if strict {
                    return Err(unsupported(name, &kind));
                }
            }
            OperationKind::Callback
                if op.attribute("xr.signal") == Some("true")
                    && op.attribute("xr.private") != Some("true") =>
            {
                let name = op.attr("name")?;
                let arguments: Vec<_> =
                    op.parameters()?.into_iter().map(|param| param.ty).collect();
                if let Some(kind) = arguments.iter().find(|kind| scalar(kind).is_none()) {
                    if strict {
                        return Err(unsupported(name, kind));
                    }
                } else {
                    signals.push(Signal { name, arguments });
                }
            }
            _ => {}
        }
    }
    Ok(Ports { fields, signals })
}

pub(crate) fn connect(component: OperationRef<'_>, node: &Ident) -> Result<TokenStream, String> {
    let ports = ports(component, false)?;
    let mut reads = TokenStream::new();
    let mut writes = TokenStream::new();
    for field in ports.fields {
        let name = field.name;
        let read = getter("root", name, &field.kind);
        reads.extend(quote!(#name => ::xrack_runtime::Value::from(self.#read()),));
        if field.writable {
            let set = format_ident!("set_{}", rust_name(name));
            let variant = scalar(&field.kind);
            writes.extend(quote! {
                ::xrack_runtime::WidgetRequest::Write(#name, ::xrack_runtime::Value::#variant(value)) => ui.#set(value),
            });
        }
    }
    for event in ports.signals {
        let name = event.name;
        let emit = crate::types::signal_emitter(component, name);
        let args: Vec<_> = (0..event.arguments.len())
            .map(|i| format_ident!("p{i}"))
            .collect();
        let variants = event.arguments.iter().map(scalar);
        writes.extend(quote! {
            ::xrack_runtime::WidgetRequest::Emit(#name, [#(::xrack_runtime::Value::#variants(#args)),*]) =>
                ui.#emit(#(#args.clone()),*),
        });
    }
    let collect = (!reads.is_empty()).then(|| {
        quote! {
            for &__field in __fields {
                let value = match __field {
                    #reads
                    _ => continue,
                };
                __values.insert(::std::string::String::from(__field), value);
            }
        }
    });
    let bind = if writes.is_empty() {
        quote!(#node.bind_widget(__values, |_| false);)
    } else {
        quote! {
            let __weak = self.as_weak();
            #node.bind_widget(__values, move |request| {
                let ::core::option::Option::Some(mut ui) = __weak.upgrade() else {return false;};
                match request {
                    #writes
                    _ => return false,
                }
                true
            });
        }
    };
    Ok(quote! {
        let mut #node = #node;
        if let ::core::option::Option::Some(__fields) = #node.widget_fields() {
            let mut __values = ::std::collections::BTreeMap::new();
            #collect
            #bind
        }
    })
}

/// Emit the small Rust API used by the item crate. It deliberately has no
/// dependency on an application's generated component type or its MLIR library.
pub fn generate_item_api(module: &Module) -> Result<TokenStream, String> {
    let mut output = TokenStream::new();
    for component in module.operations().filter(|op| {
        op.kind() == OperationKind::Component && op.attribute("exported") == Some("true")
    }) {
        let Some(root) = component
            .children_of(OperationKind::Element)
            .next()
            .filter(|root| root.item_kind() == Some(ItemKind::CustomItem))
        else {
            continue;
        };
        let name = component.attr("sym_name")?;
        let literal = root
            .children_of(OperationKind::Bind)
            .find(|op| op.attribute("name") == Some("implementation"))
            .and_then(|op| op.operand(0))
            .and_then(|value| value.defining_operation())
            .filter(|op| op.kind() == OperationKind::Literal)
            .and_then(|op| op.attribute("value"))
            .ok_or_else(|| format!("{name} needs a literal CustomItem implementation name"))?;
        let key: String = serde_json::from_str(literal).map_err(|e| e.to_string())?;
        if key.trim().is_empty() {
            return Err(format!("{name} has an empty implementation"));
        }
        let ports = ports(component, true)?;
        let api = format_ident!("{}Api", ident(name));
        let mut methods = TokenStream::new();
        let mut names = Vec::new();
        for field in ports.fields {
            let label = field.name;
            names.push(label);
            let variant = scalar(&field.kind);
            let get = format_ident!("get_{}", rust_name(label));
            let kind = ty(&field.kind);
            let (ret, result) = if field.kind == Type::String {
                (quote!(&'a str), quote!(value.as_str()))
            } else {
                (kind.clone(), quote!(value.clone()))
            };
            methods.extend(quote! {
                pub fn #get<'a>(item: impl ::xrack_runtime::WidgetInputs<'a>) -> ::core::option::Option<#ret> {
                    match item.widget_value(#label)? {
                        ::xrack_runtime::Value::#variant(value) => ::core::option::Option::Some(#result),
                        _ => ::core::option::Option::None,
                    }
                }
            });
            if field.writable {
                let set = format_ident!("set_{}", rust_name(label));
                methods.extend(quote! {
                    pub fn #set(context: ::xrack_runtime::CustomItemContext<'_>, value:#kind) -> bool {
                        context.send(::xrack_runtime::WidgetRequest::Write(#label, value.into()))
                    }
                });
            }
        }
        for event in ports.signals {
            let label = event.name;
            let emit = format_ident!("emit_{}", rust_name(label));
            let types = event.arguments.iter().map(ty);
            let args: Vec<_> = (0..event.arguments.len())
                .map(|i| format_ident!("p{i}"))
                .collect();
            methods.extend(quote! {
                pub fn #emit(context: ::xrack_runtime::CustomItemContext<'_> #(,#args:#types)*) -> bool {
                    context.send(::xrack_runtime::WidgetRequest::Emit(#label, &[#(#args.into()),*]))
                }
            });
        }
        output.extend(quote! {
            pub struct #api;
            impl #api {
                pub const IMPLEMENTATION: &'static str = #key;
                pub fn register<T: ::xrack_runtime::CustomItem + 'static>(factory: impl Fn() -> T + 'static) -> ::core::result::Result<::xrack_runtime::CustomItemRegistration, ::std::string::String> {
                    ::xrack_runtime::register_typed_item(Self::IMPLEMENTATION, &[#(#names),*], factory)
                }
                #methods
            }
        });
    }
    if output.is_empty() {
        return Err("expected an exported component inheriting CustomItem".into());
    }
    Ok(output)
}
