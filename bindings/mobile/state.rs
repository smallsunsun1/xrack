//! Snapshots of explicitly selected mobile host properties.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Color, Length, LocaleContext, RecordList, RecordValue, Value};

type Result<T> = std::result::Result<T, String>;
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    component: String,
    properties: BTreeMap<String, SavedValue>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum SavedValue {
    Bool(bool),
    Int(i64),
    FloatBits(u64),
    LengthBits(u64),
    Color(u32),
    String(String),
    IntList(Vec<i64>),
    StringList(Vec<String>),
    Record(SavedRecord),
    RecordList {
        name: String,
        rows: Vec<SavedRecord>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedRecord {
    name: String,
    fields: BTreeMap<String, SavedValue>,
}

impl SavedRecord {
    fn capture(value: &RecordValue) -> Result<Self> {
        Ok(Self {
            name: value.name().into(),
            fields: value
                .fields()
                .map(|(name, value)| Ok((name.into(), SavedValue::capture(value)?)))
                .collect::<Result<_>>()?,
        })
    }

    fn into_value(self) -> RecordValue {
        RecordValue::new(
            self.name,
            self.fields
                .into_iter()
                .map(|(name, value)| (name, value.into_value()))
                .collect(),
        )
    }
}

impl SavedValue {
    fn capture(value: &Value) -> Result<Self> {
        Ok(match value {
            Value::Bool(value) => Self::Bool(*value),
            Value::Int(value) => Self::Int(*value),
            Value::Float(value) => Self::FloatBits(value.to_bits()),
            Value::Length(Length(pixels)) => Self::LengthBits(pixels.to_bits()),
            Value::Color(Color(rgba)) => Self::Color(*rgba),
            Value::String(value) => Self::String(value.clone()),
            Value::IntList(values) => Self::IntList(values.clone()),
            Value::IntModel(values) => Self::IntList(values.snapshot()),
            Value::StringList(values) => Self::StringList(values.clone()),
            Value::StringModel(values) => Self::StringList(values.snapshot()),
            Value::Record(record) => Self::Record(SavedRecord::capture(record)?),
            Value::RecordList(list) => Self::RecordList {
                name: list.name().into(),
                rows: list
                    .model()
                    .snapshot()
                    .iter()
                    .map(SavedRecord::capture)
                    .collect::<Result<_>>()?,
            },
            _ => return Err("this XRack value cannot be saved as mobile state".into()),
        })
    }

    fn into_value(self) -> Value {
        match self {
            Self::Bool(value) => Value::Bool(value),
            Self::Int(value) => Value::Int(value),
            Self::FloatBits(value) => Value::Float(f64::from_bits(value)),
            Self::LengthBits(value) => Value::Length(Length(f64::from_bits(value))),
            Self::Color(rgba) => Value::Color(Color(rgba)),
            Self::String(value) => Value::String(value),
            Self::IntList(values) => Value::IntList(values),
            Self::StringList(values) => Value::StringList(values),
            Self::Record(record) => Value::Record(record.into_value()),
            Self::RecordList { name, rows } => Value::RecordList(RecordList::new(
                name,
                rows.into_iter().map(SavedRecord::into_value).collect(),
            )),
        }
    }
}

/// Save only the named public writable properties. Lists are captured by value.
pub fn save(component: &Instance, properties: &[&str]) -> Result<String> {
    let mut values = BTreeMap::new();
    for &name in properties {
        if !component
            .properties()
            .any(|(property, _, writable)| property == name && writable)
        {
            return Err(format!("XRack property {name} is missing or read-only"));
        }
        if values.contains_key(name) {
            return Err(format!("XRack property {name} was selected twice"));
        }
        let value = component
            .get_snapshot(name)
            .map_err(|error| error.to_string())?;
        values.insert(
            name.to_string(),
            SavedValue::capture(&value)
                .map_err(|error| format!("XRack property {name}: {error}"))?,
        );
    }
    serde_json::to_string(&Snapshot {
        version: VERSION,
        component: component.component_name().into(),
        properties: values,
    })
    .map_err(|error| error.to_string())
}

/// Decode saved properties for a component of the expected type.
pub fn decode(component: &str, saved: &[u8]) -> Result<BTreeMap<String, Value>> {
    let state: Snapshot = serde_json::from_slice(saved)
        .map_err(|error| format!("invalid XRack saved state: {error}"))?;
    if state.version != VERSION {
        return Err(format!(
            "unsupported XRack saved state version {}",
            state.version
        ));
    }
    if state.component != component {
        return Err(format!(
            "XRack saved state for {} cannot restore {component}",
            state.component
        ));
    }
    Ok(state
        .properties
        .into_iter()
        .map(|(name, value)| (name, value.into_value()))
        .collect())
}

/// Restore before the instance is attached or made available to the native host.
pub fn open(program: &Program, component: &str, saved: Option<&[u8]>) -> Result<Instance> {
    open_with_locale(program, component, saved, LocaleContext::default())
}

/// Restore a component that starts with the native host's language preferences.
pub fn open_with_locale(
    program: &Program,
    component: &str,
    saved: Option<&[u8]>,
    locale: LocaleContext,
) -> Result<Instance> {
    let saved = saved.map(|bytes| decode(component, bytes)).transpose()?;
    let instance = program
        .create_with_locale(component, locale)
        .map_err(|error| error.to_string())?;
    if let Some(values) = saved {
        for (name, value) in values {
            instance
                .set(&name, value)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(instance)
}
