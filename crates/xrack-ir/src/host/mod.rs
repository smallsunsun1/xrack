//! Owned public declarations shared by Rust generation, live reload and host SDKs.
//! Types retain their semantic identity. Only the JSON boundary spells lists as [T].
mod capabilities;
mod targets;

use crate::semantic::{dependency_cycle, rust_name};
pub use capabilities::HostScalar;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use targets::{Capability, HostTarget, PORTABLE_SCALARS};
use xrack_syntax::ast::{EnumShape, EnumVariantSchema, Parameter, Type};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostSchema {
    pub version: u32,
    pub components: BTreeMap<String, HostComponent>,
    pub records: BTreeMap<String, HostRecord>,
    /// Rust reset methods are checked when embedding a live component.
    /// Portable SDKs never publish them in ui.json.
    #[serde(default, skip_serializing)]
    pub resets: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostProperty {
    #[serde(rename = "type")]
    pub ty: Type,
    pub writable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostRecord {
    pub fields: Vec<Parameter>,
    pub variants: Vec<EnumVariantSchema>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostCallback {
    pub parameters: Vec<Parameter>,
    pub result: Option<Type>,
    pub pure: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub method: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostSignal {
    pub parameters: Vec<Parameter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostComponent {
    pub global: bool,
    pub properties: BTreeMap<String, HostProperty>,
    pub callbacks: BTreeMap<String, HostCallback>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signals: BTreeMap<String, HostSignal>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallableKind {
    Callback,
    Method,
    Signal,
}

pub struct Callable<'a> {
    pub kind: CallableKind,
    pub parameters: &'a [Parameter],
    pub result: Option<&'a Type>,
}
impl HostComponent {
    pub fn callables(&self) -> impl Iterator<Item = (&str, Callable<'_>)> {
        self.callbacks
            .iter()
            .map(|(key, action)| {
                (
                    key.as_str(),
                    Callable {
                        kind: if action.method {
                            CallableKind::Method
                        } else {
                            CallableKind::Callback
                        },
                        parameters: &action.parameters,
                        result: action.result.as_ref(),
                    },
                )
            })
            .chain(self.signals.iter().map(|(key, signal)| {
                (
                    key.as_str(),
                    Callable {
                        kind: CallableKind::Signal,
                        parameters: &signal.parameters,
                        result: None,
                    },
                )
            }))
    }
    pub fn types(&self) -> impl Iterator<Item = &Type> {
        self.properties.values().map(|field| &field.ty).chain(
            self.callables()
                .flat_map(|(_, call)| call.parameters.iter().map(|p| &p.ty).chain(call.result)),
        )
    }
}
impl HostRecord {
    pub fn types(&self) -> impl Iterator<Item = &Type> {
        self.fields
            .iter()
            .chain(self.variants.iter().flat_map(|variant| &variant.fields))
            .map(|p| &p.ty)
    }
}

impl HostSchema {
    pub const VERSION: u32 = targets::INTERFACE_VERSION;

    /// Move only reachable declarations into the exported interface. Use
    /// the same iterative walk as saved state and live component projection.
    pub fn from_exports(
        components: BTreeMap<String, HostComponent>,
        records: BTreeMap<String, HostRecord>,
        resets: BTreeMap<String, BTreeSet<String>>,
    ) -> Result<Self, String> {
        let mut schema = Self {
            version: Self::VERSION,
            components,
            records,
            resets,
        };
        let reachable =
            schema.reachable_records(schema.components.values().flat_map(HostComponent::types));
        if reachable.len() < schema.records.len() {
            let keep: BTreeSet<String> = reachable.into_keys().map(str::to_owned).collect();
            schema.records.retain(|name, _| keep.contains(name));
        }
        schema.validate()?;
        Ok(schema)
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
    pub fn parse(source: &str) -> Result<Self, String> {
        let schema: Self = serde_json::from_str(source)
            .map_err(|e| format!("invalid XRack host interface: {e}"))?;
        schema.validate()?;
        Ok(schema)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != Self::VERSION {
            return Err("unsupported XRack host interface".into());
        }
        for (name, component) in &self.components {
            if component
                .callbacks
                .keys()
                .any(|key| component.signals.contains_key(key))
            {
                return Err(format!("ambiguous callback and signal on {name}"));
            }
            for (member, call) in component.callables() {
                check_fields(member, call.parameters)?;
            }
            self.check_types(component.types())?;
        }
        let mut edges = BTreeMap::new();
        for (name, record) in &self.records {
            if record.fields.is_empty() {
                return Err(format!("empty host record {name}"));
            }
            check_fields(name, &record.fields)?;
            let mut tags = BTreeSet::new();
            // Enum payloads live on variants. The record itself carries
            // exactly the ordinal used by the runtime value representation.
            if !record.variants.is_empty()
                && !matches!(record.fields.as_slice(), [field]
                    if field.name == xrack_syntax::ast::ENUM_TAG_FIELD && field.ty==Type::Int)
            {
                return Err(format!("invalid discriminant for host enum {name}"));
            }
            for variant in &record.variants {
                check_fields(&variant.name, &variant.fields)?;
                if !tags.insert(rust_name(&variant.name))
                    || variant
                        .fields
                        .iter()
                        .any(|p| p.name == xrack_syntax::ast::ENUM_TAG_FIELD)
                    || (variant.shape == EnumShape::Unit && !variant.fields.is_empty())
                {
                    return Err(format!("invalid variant {name}.{}", variant.name));
                }
            }
            self.check_types(record.types())?;
            let nested = record
                .types()
                .filter_map(|ty| match ty {
                    Type::Record(name) | Type::RecordList(name) => Some(name.to_string()),
                    _ => None,
                })
                .collect();
            edges.insert(name.clone(), ((), nested));
        }
        if let Some(name) = dependency_cycle(&edges) {
            return Err(format!("cyclic host record layout involving {name}"));
        }
        for (name, members) in &self.resets {
            for member in members {
                if !self
                    .components
                    .get(name)
                    .and_then(|c| c.properties.get(member))
                    .is_some_and(|p| p.writable)
                {
                    return Err(format!("invalid reset for {name}.{member}"));
                }
            }
        }
        Ok(())
    }

    fn check_types<'a>(&self, types: impl Iterator<Item = &'a Type>) -> Result<(), String> {
        for ty in types {
            if let Type::Record(name) | Type::RecordList(name) = ty
                && !self.records.contains_key(name.as_ref())
            {
                return Err(format!("missing declaration for host type {name}"));
            }
        }
        Ok(())
    }
    /// Walk named payloads once, including enum fields and lists of records.
    pub fn reachable_records<'a>(
        &'a self,
        types: impl IntoIterator<Item = &'a Type>,
    ) -> BTreeMap<&'a str, &'a HostRecord> {
        let mut pending: Vec<_> = types.into_iter().collect();
        let mut reached = BTreeMap::new();
        while let Some(ty) = pending.pop() {
            let (Type::Record(name) | Type::RecordList(name)) = ty else {
                continue;
            };
            if let Some(record) = self.records.get(name.as_ref())
                && reached.insert(name.as_ref(), record).is_none()
            {
                pending.extend(record.types());
            }
        }
        reached
    }
}

fn check_fields(owner: &str, fields: &[Parameter]) -> Result<(), String> {
    let mut names = BTreeSet::new();
    for field in fields {
        if !names.insert(rust_name(&field.name)) {
            return Err(format!(
                "duplicate field or parameter {owner}.{}",
                field.name
            ));
        }
    }
    Ok(())
}
