use std::collections::BTreeMap;

use serde_json::{Value, json};
use xrack_syntax::ast::Type;

use crate::{Module, RecordDeclRef};

/// Public host-facing declarations shared by the native binding generators.
/// Include only record and enum declarations reachable from exported members.
pub fn host_interface(module: &Module) -> Result<Value, String> {
    let declarations = module
        .operations()
        .filter(|op| op.name() == "xr.record_decl")
        .map(|op| RecordDeclRef::from_operation(op).map(|record| (record.name, record)))
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let mut records = BTreeMap::new();
    let mut components = BTreeMap::new();
    for component in module
        .operations()
        .filter(|op| op.name() == "xr.component" && op.attribute("exported") == Some("true"))
    {
        let mut properties = BTreeMap::new();
        let mut callbacks = BTreeMap::new();
        for child in component.children() {
            match child.name() {
                "xr.property" if child.attribute("visibility") != Some("private") => {
                    let ty = child
                        .operand(0)
                        .ok_or("property value is missing")?
                        .xr_type()?;
                    add_type(&ty, &declarations, &mut records)?;
                    properties.insert(
                        child.attr("name")?,
                        json!({
                            "type": ty,
                            "writable": matches!(child.attr("visibility")?, "in" | "in-out"),
                        }),
                    );
                }
                "xr.callback" => {
                    let arguments = child.parameters()?;
                    let result = child
                        .children()
                        .find(|op| op.name() == "xr.return")
                        .map(|op| {
                            op.operand(0)
                                .ok_or_else(|| "callback return operand is missing".to_owned())?
                                .xr_type()
                        })
                        .transpose()?;
                    for ty in arguments
                        .iter()
                        .map(|parameter| &parameter.ty)
                        .chain(&result)
                    {
                        add_type(ty, &declarations, &mut records)?;
                    }
                    callbacks.insert(
                        child.attr("name")?,
                        json!({
                            "parameters": arguments,
                            "result": result,
                            "pure": child.attribute("pure") == Some("true"),
                        }),
                    );
                }
                _ => {}
            }
        }
        components.insert(
            component.attr("sym_name")?,
            json!({
                "global": component.attribute("global") == Some("true"),
                "properties": properties,
                "callbacks": callbacks,
            }),
        );
    }
    Ok(json!({"version": 1, "components": components, "records": records}))
}

fn add_type<'a>(
    ty: &Type,
    declarations: &BTreeMap<&'a str, RecordDeclRef<'a>>,
    records: &mut BTreeMap<&'a str, Value>,
) -> Result<(), String> {
    let (Type::Record(name) | Type::RecordList(name)) = ty else {
        return Ok(());
    };
    let record = declarations
        .get(name.as_ref())
        .ok_or_else(|| format!("missing declaration for host type {name}"))?;
    if records.contains_key(record.name) {
        return Ok(());
    }
    records.insert(
        record.name,
        json!({"fields": record.fields, "variants": record.variants}),
    );
    for field in record
        .fields
        .iter()
        .chain(record.variants.iter().flat_map(|variant| &variant.fields))
    {
        add_type(&field.ty, declarations, records)?;
    }
    Ok(())
}

/// Verify that the host and the loaded module agree on their public contract.
pub fn check_host_interface(module: &Module, expected: &str) -> Result<(), String> {
    let expected: Value = serde_json::from_str(expected).map_err(|error| error.to_string())?;
    if host_interface(module)? != expected {
        return Err("public interface differs from the generated host interface".into());
    }
    Ok(())
}
