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

    pub fn includes_record(&self, name: &str) -> bool {
        self.0["records"].get(name).is_some()
    }

    /// Embed only the selected component and the types it exposes. Otherwise
    /// each generated facade repeats the schema of every sibling export.
    pub fn live_component_json(&self, name: &str) -> Result<String, String> {
        let component = self.0["components"]
            .get(name)
            .ok_or_else(|| format!("missing host component {name}"))?;
        let records = self.component_records(component);
        Ok(json!({
            "version": self.0["version"],
            "components": { (name): component },
            "records": records,
        })
        .to_string())
    }

    /// Read the contract embedded in a generated Rust host once per instance.
    pub fn from_json(source: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(source).map_err(|error| error.to_string())?;
        if value["version"] != 1
            || !value["components"].is_object()
            || !value["records"].is_object()
        {
            return Err("unsupported XRack host interface".into());
        }
        Ok(Self(value))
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
        component == &other.0["components"][name] && self.check_live_component(other, name).is_ok()
    }

    /// A compiled Rust host can keep using its original accessors while the
    /// UI experiments with additional properties. Callbacks and signals are
    /// exact because the application may need to provide a handler or slot.
    pub fn check_live_component(&self, other: &Self, name: &str) -> Result<(), String> {
        let component = &self.0["components"][name];
        let candidate = &other.0["components"][name];
        let changed = |detail: String| {
            format!("public interface of {name} changed ({detail}). Rebuild the application.")
        };
        if component.is_null() || candidate.is_null() || component["global"] != candidate["global"]
        {
            return Err(changed(
                "missing component or different component kind".into(),
            ));
        }
        let properties = component["properties"]
            .as_object()
            .ok_or_else(|| changed("missing property declarations".into()))?;
        for (key, field) in properties {
            if field != &candidate["properties"][key] {
                return Err(changed(format!(
                    "property {key} was removed, retyped or changed access"
                )));
            }
        }
        for (section, kind) in [("callbacks", "callback"), ("signals", "signal")] {
            let old = &component[section];
            let new = &candidate[section];
            if old != new {
                let key = [old, new]
                    .into_iter()
                    .filter_map(Value::as_object)
                    .flat_map(|members| members.keys())
                    .find(|key| old[*key] != new[*key])
                    .map_or("", String::as_str);
                return Err(changed(format!(
                    "{kind} {key} was added, removed or changed"
                )));
            }
        }
        for (record, schema) in self.component_records(component) {
            if schema != &other.0["records"][record] {
                return Err(changed(format!("record or enum {record} changed")));
            }
        }
        Ok(())
    }

    fn component_records<'a>(&'a self, component: &'a Value) -> BTreeMap<&'a str, &'a Value> {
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
    }

    /// Check values carried between two runtime generations. A temporary
    /// property can outlive a change only if its whole payload still matches.
    pub fn compatible_property(&self, other: &Self, component: &str, name: &str) -> bool {
        let property = &self.0["components"][component]["properties"][name];
        property["writable"] == true
            && property == &other.0["components"][component]["properties"][name]
            && self
                .reachable_records(vec![&property["type"]])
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
