use crate::OperationKind;
use std::collections::BTreeMap;

use serde_json::{Value, json};
use xrack_syntax::ast::Type;

use crate::{Module, RecordDeclRef};

/// Public host-facing declarations shared by the native binding generators.
/// Include only record and enum declarations reachable from exported members.
pub fn host_interface(module: &Module) -> Result<Value, String> {
    let declarations = module
        .operations()
        .filter(|op| op.kind() == OperationKind::RecordDecl)
        .map(|op| RecordDeclRef::from_operation(op).map(|record| (record.name, record)))
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let mut records = BTreeMap::new();
    let mut components = BTreeMap::new();
    for component in module.operations().filter(|op| {
        op.kind() == OperationKind::Component && op.attribute("exported") == Some("true")
    }) {
        let mut properties = BTreeMap::new();
        let mut callbacks = BTreeMap::new();
        let mut signals = BTreeMap::new();
        for child in component.children() {
            match child.kind() {
                OperationKind::Property if child.attribute("visibility") != Some("private") => {
                    let ty = child
                        .operand(0)
                        .ok_or("property value is missing")?
                        .xr_type()?;
                    add_type(&ty, &declarations, &mut records)?;
                    properties.insert(
                        child.attr("name")?,
                        json!({
                            "type": ty,
                            "writable": child.host_writable(),
                        }),
                    );
                }
                OperationKind::Callback if child.attribute("xr.private") != Some("true") => {
                    let arguments = child.parameters()?;
                    for argument in &arguments {
                        add_type(&argument.ty, &declarations, &mut records)?;
                    }
                    if child.attribute("xr.signal") == Some("true") {
                        signals.insert(child.attr("name")?, json!({"parameters": arguments}));
                        continue;
                    }
                    let result = child
                        .children()
                        .find(|op| op.kind() == OperationKind::Return)
                        .map(|op| {
                            op.operand(0)
                                .ok_or_else(|| "callback return operand is missing".to_owned())?
                                .xr_type()
                        })
                        .transpose()?;
                    if let Some(ty) = &result {
                        add_type(ty, &declarations, &mut records)?;
                    }
                    let mut signature = json!({
                        "parameters": arguments,
                        "result": result,
                        "pure": child.attribute("pure") == Some("true"),
                    });
                    if child.attribute("xr.method") == Some("true") {
                        signature["method"] = json!(true);
                    }
                    callbacks.insert(child.attr("name")?, signature);
                }
                _ => {}
            }
        }
        let mut entry = json!({
            "global": component.attribute("global") == Some("true"),
            "properties": properties,
            "callbacks": callbacks,
        });
        if !signals.is_empty() {
            entry["signals"] = json!(signals);
        }
        components.insert(component.attr("sym_name")?, entry);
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

/// Owned contract retained after the native MLIR context has been released.
#[derive(Debug, PartialEq)]
pub struct HostInterface(Value);

impl HostInterface {
    pub fn from_module(module: &Module) -> Result<Self, String> {
        host_interface(module).map(Self)
    }

    pub fn check(&self, expected: &str) -> Result<(), String> {
        let expected: Value = serde_json::from_str(expected).map_err(|error| error.to_string())?;
        if self.0 != expected {
            return Err("public interface differs from the generated host interface".into());
        }
        Ok(())
    }

    /// Persist only declarations reachable from selected properties. Variant
    /// order is preserved so an old ordinal can be translated via its name.
    pub fn state_schema<'a>(
        &self,
        component: &str,
        names: impl IntoIterator<Item = &'a str>,
    ) -> Result<Value, String> {
        let mut properties = BTreeMap::new();
        for name in names {
            let property = &self.0["components"][component]["properties"][name];
            if property["writable"] != true {
                return Err(format!("XRack property {name} is missing or read-only"));
            }
            properties.insert(name, &property["type"]);
        }
        let records = self.reachable_records(properties.values().copied().collect());
        Ok(json!({"properties": properties, "records": records}))
    }

    /// Only compare schemas reachable from this component. Independent UI
    /// exports in the same module can evolve during a live editing session.
    pub fn compatible_component(&self, other: &Self, name: &str) -> bool {
        let component = &self.0["components"][name];
        if component.is_null() || component != &other.0["components"][name] {
            return false;
        }
        let mut pending = Vec::new();
        if let Some(properties) = component["properties"].as_object() {
            pending.extend(properties.values().map(|field| &field["type"]));
        }
        for callbacks in ["callbacks", "signals"]
            .into_iter()
            .filter_map(|key| component[key].as_object())
        {
            for callback in callbacks.values() {
                pending.push(&callback["result"]);
                pending.extend(
                    callback["parameters"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|field| &field["ty"]),
                );
            }
        }
        self.reachable_records(pending)
            .into_iter()
            .all(|(name, schema)| schema == &other.0["records"][name])
    }

    fn reachable_records<'a>(
        &'a self,
        mut pending: Vec<&'a Value>,
    ) -> BTreeMap<&'a str, &'a Value> {
        let mut records = BTreeMap::new();
        while let Some(ty) = pending.pop() {
            let Some(ty) = ty.as_str() else { continue };
            let record = ty.trim_start_matches('[').trim_end_matches(']');
            let schema = &self.0["records"][record];
            if schema.is_null() || records.insert(record, schema).is_some() {
                continue;
            }
            for item in
                std::iter::once(schema).chain(schema["variants"].as_array().into_iter().flatten())
            {
                pending.extend(
                    item["fields"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|field| &field["ty"]),
                );
            }
        }
        records
    }
}

/// Verify that the host and the loaded module agree on their public contract.
pub fn check_host_interface(module: &Module, expected: &str) -> Result<(), String> {
    HostInterface::from_module(module)?.check(expected)
}
