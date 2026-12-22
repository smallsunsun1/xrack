//! Generate the browser-facing half of an AOT application from the same
//! public contract as the native SDKs. Rust still type-checks every accessor.
use super::{ident, rust_name};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

mod components;
mod records;

type Table = Map<String, Value>;
type Result<T> = std::result::Result<T, String>;

fn object(value: &Value) -> Result<&Table> {
    value
        .as_object()
        .ok_or_else(|| "expected an object in the web host interface".into())
}

fn array(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "expected a list in the web host interface".into())
}

fn text(value: &Value) -> Result<&str> {
    value
        .as_str()
        .ok_or_else(|| "expected text in the web host interface".into())
}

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
    records: &'a Table,
}

impl Interface<'_> {
    fn ty(&self, raw: &str) -> Result<String> {
        if let Some(element) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            return Ok(format!("Array<{}>", self.ty(element)?));
        }
        let ts = match raw {
            // Begin generated host types from bindings/host/types.json
            "point2d" => "{ x: number; y: number }",
            "point3d" => "{ x: number; y: number; z: number }",
            "bool" => "boolean",
            "int" => "bigint",
            "float" => "number",
            "string" => "string",
            "Date" => "{ year: number; month: number; day: number }",
            "Time" => "{ hour: number; minute: number; second: number }",
            "ColorScheme" => "'system' | 'light' | 'dark'",
            "length" => "number",
            "color" => "number",
            // End generated host types
            name if self.records.contains_key(name) => return camel(name, true),
            name => return Err(format!("unsupported public browser type '{name}'")),
        };
        Ok(ts.to_owned())
    }
}

/// Generate Rust containing wasm-bindgen exports and TypeScript record declarations.
/// The caller passes the compiler's verified host interface, never the private IR.
pub fn generate_web_bindings(schema: &Value) -> Result<String> {
    if schema["version"] != 1 {
        return Err("unsupported XRack host interface version".into());
    }
    let interface = Interface {
        records: object(&schema["records"])?,
    };
    let components = object(&schema["components"])?;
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
        if def["global"] == true {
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
