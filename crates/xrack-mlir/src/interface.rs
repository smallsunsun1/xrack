use crate::OperationKind;
use std::collections::{BTreeMap, BTreeSet};
use xrack_ir::host::{
    HostCallback, HostComponent, HostProperty, HostRecord, HostSchema, HostSignal,
};

use serde_json::{Value, json};

use crate::{Module, RecordDeclRef};

/// Public host-facing declarations shared by the native binding generators.
/// Include only record and enum declarations reachable from exported members.
pub fn host_interface(module: &Module) -> Result<HostSchema, String> {
    Ok(HostInterface::from_module(module)?.schema)
}

fn describe_module(module: &Module) -> Result<HostInterface, String> {
    let records = module
        .operations()
        .filter(|op| op.kind() == OperationKind::RecordDecl)
        .map(|op| {
            RecordDeclRef::from_operation(op).map(|record| {
                (
                    record.name.to_owned(),
                    HostRecord {
                        fields: record.fields,
                        variants: record.variants,
                    },
                )
            })
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let mut components = BTreeMap::new();
    let mut resets = BTreeMap::<String, BTreeSet<String>>::new();
    for component in module.operations().filter(|op| {
        op.kind() == OperationKind::Component && op.attribute("exported") == Some("true")
    }) {
        let name = component.attr("sym_name")?;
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
                    if child.host_writable() && child.attribute("mode") != Some("once") {
                        resets
                            .entry(name.to_owned())
                            .or_default()
                            .insert(child.attr("name")?.to_owned());
                    }
                    properties.insert(
                        child.attr("name")?.to_owned(),
                        HostProperty {
                            ty,
                            writable: child.host_writable(),
                        },
                    );
                }
                OperationKind::Callback if child.attribute("xr.private") != Some("true") => {
                    let arguments = child.parameters()?;
                    if child.attribute("xr.signal") == Some("true") {
                        signals.insert(
                            child.attr("name")?.to_owned(),
                            HostSignal {
                                parameters: arguments,
                            },
                        );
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
                    callbacks.insert(
                        child.attr("name")?.to_owned(),
                        HostCallback {
                            parameters: arguments,
                            result,
                            pure: child.attribute("pure") == Some("true"),
                            method: child.attribute("xr.method") == Some("true"),
                        },
                    );
                }
                _ => {}
            }
        }
        components.insert(
            name.to_owned(),
            HostComponent {
                global: component.attribute("global") == Some("true"),
                properties,
                callbacks,
                signals,
            },
        );
    }
    Ok(HostInterface {
        schema: HostSchema::from_exports(components, records, resets)?,
    })
}

/// Owned contract retained after the native MLIR context has been released.
#[derive(Debug, PartialEq)]
pub struct HostInterface {
    schema: HostSchema,
}

impl HostInterface {
    pub fn schema(&self) -> &HostSchema {
        &self.schema
    }
    pub fn from_module(module: &Module) -> Result<Self, String> {
        describe_module(module)
    }

    pub fn includes_record(&self, name: &str) -> bool {
        self.schema.records.contains_key(name)
    }

    pub fn includes_global(&self, name: &str) -> bool {
        self.schema.components.get(name).is_some_and(|c| c.global)
    }

    /// Native hosts address root members by name and exported globals as
    /// `Global.member`. A qualifier never grants access to a second window,
    /// an element ID, or a global that is private to an imported module.
    pub fn member_path<'a>(&self, key: &'a str) -> Result<(Option<&'a str>, &'a str), String> {
        match key.split_once('.') {
            Some((owner, member)) if !member.is_empty() && !member.contains('.') => {
                if !self.includes_global(owner) {
                    return Err(format!("unknown exported global {owner}"));
                }
                Ok((Some(owner), member))
            }
            None if !key.is_empty() => Ok((None, key)),
            _ => Err(format!("invalid XRack member path {key:?}")),
        }
    }

    /// The facade exposes every exported global, even if the UI never reads
    /// it. Other windows and their private payload types stay independent.
    pub fn live_component_json(&self, name: &str) -> Result<String, String> {
        let component = self
            .schema
            .components
            .get(name)
            .ok_or_else(|| format!("missing host component {name}"))?;
        let mut components = BTreeMap::from([(name, component)]);
        let mut records = self.schema.reachable_records(component.types());
        for (global, declaration) in self.globals() {
            components.insert(global, declaration);
            records.extend(self.schema.reachable_records(declaration.types()));
        }
        let resets: BTreeMap<_, _> = components
            .keys()
            .filter_map(|name| {
                self.schema
                    .resets
                    .get(*name)
                    .map(|properties| (*name, properties))
            })
            .collect();
        Ok(json!({
            "version": self.schema.version,
            "components": components,
            "records": records,
            "resets": resets,
        })
        .to_string())
    }

    fn globals(&self) -> impl Iterator<Item = (&str, &HostComponent)> {
        self.schema
            .components
            .iter()
            .filter(|(_, c)| c.global)
            .map(|(k, c)| (k.as_str(), c))
    }

    /// Check the generated root and its compiled global accessors before
    /// opening the first generation or publishing a replacement.
    pub fn check_live_tree(&self, other: &Self, name: &str) -> Result<(), String> {
        self.check_live_component(other, name)?;
        for (global, _) in self.globals() {
            self.check_live_component(other, global)?;
        }
        for (owner, properties) in &self.schema.resets {
            if let Some(property) = properties.iter().find(|property| {
                !other
                    .schema
                    .resets
                    .get(owner)
                    .is_some_and(|next| next.contains(*property))
            }) {
                return Err(format!(
                    "public interface of {owner} changed (property {property} no longer supports reset). Rebuild the application."
                ));
            }
        }
        Ok(())
    }

    /// Read the contract embedded in a generated Rust host once per instance.
    pub fn from_json(source: &str) -> Result<Self, String> {
        Ok(Self {
            schema: HostSchema::parse(source)?,
        })
    }

    pub fn check(&self, expected: &str) -> Result<(), String> {
        let expected = HostSchema::parse(expected).map_err(|e| {
            format!("public interface differs from the generated host interface: {e}")
        })?;
        if self.schema.components != expected.components || self.schema.records != expected.records
        {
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
            let (owner, member) = self.member_path(name)?;
            let property = self
                .schema
                .components
                .get(owner.unwrap_or(component))
                .and_then(|c| c.properties.get(member))
                .filter(|p| p.writable)
                .ok_or_else(|| format!("XRack property {name} is missing or read-only"))?;
            properties.insert(name, &property.ty);
        }
        let records = self.schema.reachable_records(properties.values().copied());
        Ok(json!({"properties": properties, "records": records}))
    }

    /// Only compare schemas reachable from this component. Independent UI
    /// exports in the same module can evolve during a live editing session.
    pub fn compatible_component(&self, other: &Self, name: &str) -> bool {
        self.schema.components.get(name) == other.schema.components.get(name)
            && self.check_live_component(other, name).is_ok()
    }

    /// A compiled Rust host can keep using its original accessors while the
    /// UI experiments with additional properties. Callbacks and signals are
    /// exact because the application may need to provide a handler or slot.
    pub fn check_live_component(&self, other: &Self, name: &str) -> Result<(), String> {
        let changed = |detail: String| {
            format!("public interface of {name} changed ({detail}). Rebuild the application.")
        };
        let (component, candidate) = self
            .schema
            .components
            .get(name)
            .zip(other.schema.components.get(name))
            .filter(|(a, b)| a.global == b.global)
            .ok_or_else(|| changed("missing component or different component kind".into()))?;
        for (key, field) in &component.properties {
            if Some(field) != candidate.properties.get(key) {
                return Err(changed(format!(
                    "property {key} was removed, retyped or changed access"
                )));
            }
        }
        fn difference<'a, T: PartialEq>(
            a: &'a BTreeMap<String, T>,
            b: &'a BTreeMap<String, T>,
        ) -> Option<&'a str> {
            a.keys()
                .chain(b.keys())
                .find(|key| a.get(*key) != b.get(*key))
                .map(String::as_str)
        }
        for (kind, key) in [
            (
                "callback",
                difference(&component.callbacks, &candidate.callbacks),
            ),
            ("signal", difference(&component.signals, &candidate.signals)),
        ] {
            if let Some(key) = key {
                return Err(changed(format!(
                    "{kind} {key} was added, removed or changed"
                )));
            }
        }
        for (record, schema) in self.schema.reachable_records(component.types()) {
            if Some(schema) != other.schema.records.get(record) {
                return Err(changed(format!("record or enum {record} changed")));
            }
        }
        Ok(())
    }

    /// Only writable properties with an unchanged transitive payload can be restored.
    pub fn compatible_property(&self, other: &Self, component: &str, name: &str) -> bool {
        let Some(property) = self
            .schema
            .components
            .get(component)
            .and_then(|c| c.properties.get(name))
        else {
            return false;
        };
        property.writable
            && Some(property)
                == other
                    .schema
                    .components
                    .get(component)
                    .and_then(|c| c.properties.get(name))
            && self
                .schema
                .reachable_records([&property.ty])
                .into_iter()
                .all(|(key, schema)| Some(schema) == other.schema.records.get(key))
    }
}

/// Verify that the host and the loaded module agree on their public contract.
pub fn check_host_interface(module: &Module, expected: &str) -> Result<(), String> {
    HostInterface::from_module(module)?.check(expected)
}
