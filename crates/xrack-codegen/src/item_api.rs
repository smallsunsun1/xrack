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
    if matches!(kind, Type::RecordList(_)) {
        return Some(format_ident!("RecordList"));
    }
    if matches!(kind, Type::Record(_)) {
        return Some(format_ident!("Record"));
    }
    macro_rules! scalar_types {
        ($($name:ident),+) => {
            match kind {
                $(Type::$name => Some(format_ident!("{}", stringify!($name))),)+
                _ => None,
            }
        };
    }
    scalar_types!(
        IntList,
        StringList,
        DateList,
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

// Only materialize codecs reachable through a native interface. Ordinary
// components keep their existing typed representation and compile cost.
pub(crate) fn record_codecs(module: &Module, declare: bool) -> Result<TokenStream, String> {
    let mut declarations = std::collections::BTreeMap::new();
    let mut pending = Vec::new();
    for op in module.operations() {
        match op.kind() {
            OperationKind::RecordDecl => {
                let record = xrack_mlir::RecordDeclRef::from_operation(op)?;
                declarations.insert(record.name, (record, op.attribute("xr.declaration_name")));
            }
            OperationKind::Component
                if op
                    .children_of(OperationKind::Element)
                    .next()
                    .is_some_and(|e| e.item_kind() == Some(ItemKind::CustomItem)) =>
            {
                let ports = ports(op, false)?;
                pending.extend(ports.fields.into_iter().map(|f| f.kind));
                pending.extend(ports.signals.into_iter().flat_map(|s| s.arguments));
            }
            _ => {}
        }
    }
    let mut tokens = TokenStream::new();
    while let Some(kind) = pending.pop() {
        let (Type::Record(name) | Type::RecordList(name)) = kind else {
            continue;
        };
        let Some((record, original)) = declarations.remove(name.as_ref()) else {
            continue;
        };
        for field in record
            .fields
            .iter()
            .chain(record.variants.iter().flat_map(|v| v.fields.iter()))
        {
            match &field.ty {
                Type::RecordList(n) => pending.push(Type::Record(n.clone())),
                ty => pending.push(ty.clone()),
            }
        }
        if declare {
            crate::emit_record_type(&mut tokens, record.name, &record.fields, &record.variants)?;
        }
        tokens.extend(crate::live::records::named_codec(
            &record,
            original.unwrap_or(record.name),
        )?);
        let label = original.unwrap_or(record.name);
        let record = ident(record.name);
        tokens.extend(quote!{
            impl ::xrack_runtime::WidgetRecord for #record { const NAME: &'static str = #label; }
            impl ::xrack_runtime::WidgetValue for #record {
                const TYPE: ::xrack_runtime::ItemValueType=::xrack_runtime::ItemValueType::Record(#label);
                fn encode(&self)->::xrack_runtime::Value{::xrack_runtime::Value::Record(self.clone().__xr_into_record())}
                fn decode(v:&::xrack_runtime::Value)->::core::option::Option<Self>{
                    let ::xrack_runtime::Value::Record(record)=v else{return ::core::option::Option::None;};
                    Self::__xr_from_record(record)
                }
            }
        });
    }
    Ok(tokens)
}

fn encode(kind: &Type, expr: TokenStream) -> TokenStream {
    if kind.list_item().is_some() {
        return quote!(::xrack_runtime::WidgetValue::encode(&(#expr)));
    }
    if matches!(kind, Type::Record(_)) {
        quote!(::xrack_runtime::Value::Record((#expr).__xr_into_record()))
    } else {
        quote!(::xrack_runtime::Value::from(#expr))
    }
}

fn decode(kind: &Type, expr: TokenStream) -> TokenStream {
    if kind.list_item().is_some() {
        let list = ty(kind);
        let variant = scalar(kind);
        return quote!(match <#list as ::xrack_runtime::WidgetValue>::decode(&::xrack_runtime::Value::#variant((#expr).clone())){
            ::core::option::Option::Some(rows)=>rows,
            ::core::option::Option::None=>return false,
        });
    }
    if let Type::Record(name) = kind {
        let rust = ident(name);
        quote!(match #rust::__xr_from_record(#expr) {
            ::core::option::Option::Some(value)=>value,
            ::core::option::Option::None=>return false,
        })
    } else {
        quote!((#expr).clone())
    }
}

pub(crate) fn connect(component: OperationRef<'_>, node: &Ident) -> Result<TokenStream, String> {
    let root = component.kind() == OperationKind::Component;
    let owner = if root { "root" } else { component.attr("key")? };
    let ports = ports(component, false)?;
    if !root && ports.fields.is_empty() && ports.signals.is_empty() {
        return Ok(TokenStream::new());
    }
    let mut reads = TokenStream::new();
    let mut writes = TokenStream::new();
    for field in ports.fields {
        let name = field.name;
        let read = getter(owner, name, &field.kind);
        let encoded = encode(&field.kind, quote!(self.#read()));
        reads.extend(quote!(#name => #encoded,));
        if field.writable {
            let set = if root {
                format_ident!("set_{}", rust_name(name))
            } else {
                crate::names::property_method("write", owner, name)
            };
            let variant = scalar(&field.kind);
            let decoded =
                if matches!(field.kind, Type::Record(_)) || field.kind.list_item().is_some() {
                    decode(&field.kind, quote!(&value))
                } else {
                    quote!(value)
                };
            let decoded = if root {
                crate::types::to_host(decoded, &field.kind)
            } else {
                decoded
            };
            writes.extend(quote! {
                ::xrack_runtime::WidgetRequest::Write(#name, ::xrack_runtime::Value::#variant(value)) => ui.#set(#decoded),
            });
        }
    }
    for event in ports.signals {
        let name = event.name;
        let emit = if root {
            crate::types::signal_emitter(component, name)
        } else {
            crate::names::callback_method("invoke_cb", owner, name)
        };
        let args: Vec<_> = (0..event.arguments.len())
            .map(|i| format_ident!("p{i}"))
            .collect();
        let variants = event.arguments.iter().map(scalar);
        let decoded = event.arguments.iter().zip(&args).map(|(ty, arg)| {
            let expr = decode(ty, quote!(#arg));
            if root {
                crate::types::to_host(expr, ty)
            } else {
                expr
            }
        });
        writes.extend(quote! {
            ::xrack_runtime::WidgetRequest::Emit(#name, [#(::xrack_runtime::Value::#variants(#args)),*]) =>
                ui.#emit(#(#decoded),*),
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
            let get = format_ident!("get_{}", rust_name(label));
            let kind = ty(&field.kind);
            let (ret, read) = if field.kind == Type::String {
                (
                    quote!(&'a str),
                    quote! {
                        match item.widget_value(#label)? {
                            ::xrack_runtime::Value::String(value) => ::core::option::Option::Some(value.as_str()),
                            _ => ::core::option::Option::None,
                        }
                    },
                )
            } else {
                (
                    kind.clone(),
                    quote!(<#kind as ::xrack_runtime::WidgetValue>::decode(item.widget_value(#label)?)),
                )
            };
            methods.extend(quote! {
                pub fn #get<'a>(item: impl ::xrack_runtime::WidgetInputs<'a>) -> ::core::option::Option<#ret> {
                    #read
                }
            });
            if field.writable {
                let set = format_ident!("set_{}", rust_name(label));
                let value = encode(&field.kind, quote!(value));
                methods.extend(quote! {
                    pub fn #set(context: ::xrack_runtime::CustomItemContext<'_>, value:#kind) -> bool {
                        context.send(::xrack_runtime::WidgetRequest::Write(#label, #value))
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
            let encoded = event
                .arguments
                .iter()
                .zip(&args)
                .map(|(ty, arg)| encode(ty, quote!(#arg)));
            methods.extend(quote! {
                pub fn #emit(context: ::xrack_runtime::CustomItemContext<'_> #(,#args:#types)*) -> bool {
                    context.send(::xrack_runtime::WidgetRequest::Emit(#label, &[#(#encoded),*]))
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
    let records = record_codecs(module, true)?;
    Ok(quote!(#records #output))
}
