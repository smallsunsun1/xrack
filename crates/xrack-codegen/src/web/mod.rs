//! Generate the browser-facing half of an AOT application from the same
//! public contract as the native SDKs. Rust still type-checks every accessor.
use super::{ident, rust_name};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use xrack_ir::host::{CallableKind, HostComponent, HostRecord, HostScalar, HostSchema, HostTarget};
use xrack_syntax::ast::{EnumShape, Parameter, Type};

mod components;
mod records;

type Table = BTreeMap<String, HostComponent>;
type Result<T> = std::result::Result<T, String>;

fn declare(names: &mut BTreeSet<String>, name: &str) -> Result<()> {
    if !names.insert(name.to_owned()) {
        return Err(format!(
            "duplicate or reserved browser binding name '{name}'"
        ));
    }
    Ok(())
}

fn camel(raw: &str, upper: bool) -> Result<String> {
    let mut name = String::new();
    for part in raw.split(['-', '_']).filter(|s| !s.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            name.push(if upper || !name.is_empty() {
                first.to_ascii_uppercase()
            } else {
                first.to_ascii_lowercase()
            });
            name.push_str(chars.as_str());
        }
    }
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) || name == "__proto__" {
        return Err(format!("unsupported browser binding identifier '{raw}'"));
    }
    Ok(name)
}

struct Interface<'a> {
    records: &'a BTreeMap<String, HostRecord>,
}

impl Interface<'_> {
    fn ty(&self, raw: &Type) -> Result<String> {
        if let Some(element) = raw.list_item() {
            return Ok(format!("Array<{}>", self.ty(&element)?));
        }
        if let Some(scalar) = HostScalar::get(raw) {
            return Ok(scalar.typescript.to_owned());
        }
        if let Type::Record(name) = raw
            && self.records.contains_key(name.as_ref())
        {
            return camel(name, true);
        }
        Err(format!("unsupported public browser type '{}'", raw.name()))
    }
}

/// Generate Rust containing wasm-bindgen exports and TypeScript record declarations.
/// The caller passes the compiler's verified host interface, never the private IR.
pub fn generate_web_bindings(schema: &HostSchema) -> Result<String> {
    schema.validate_for(HostTarget::TypeScript)?;
    let interface = Interface {
        records: &schema.records,
    };
    let components = &schema.components;
    let mut generated = TokenStream::new();
    let mut typescript = String::new();
    let mut names = BTreeSet::from([
        "WebApp".into(),
        "WebSubscription".into(),
        "CanvasSession".into(),
    ]);
    for (name, def) in interface.records {
        declare(&mut names, &camel(name, true)?)?;
        let (definition, codec) = interface.record(name, def)?;
        typescript.push_str(&definition);
        typescript.push('\n');
        generated.extend(codec);
    }
    for (name, def) in components {
        if def.global {
            continue;
        }
        declare(&mut names, &camel(name, true)?)?;
        generated.extend(interface.component(name, def, components)?);
    }
    let source = quote! {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        #[allow(non_snake_case, unused_imports, unused_mut)]
        mod __xr_web {
            use ::wasm_bindgen::prelude::*;
            use ::xrack::web::bindings::{self as bridge, WebValue, WebSubscription, HtmlCanvasElement};
            #[wasm_bindgen(typescript_custom_section)]
            const TYPES: &str = #typescript;
            #generated
        }
    };
    Ok(source.to_string())
}
