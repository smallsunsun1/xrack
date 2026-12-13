//! Snapshots of explicitly selected mobile host properties.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Color, Date, Length, LocaleContext, RecordList, RecordValue, Time, Value};

type Result<T> = std::result::Result<T, String>;
const VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    component: String,
    properties: BTreeMap<String, SavedValue>,
    schema: serde_json::Value,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum SavedValue {
    Bool(bool),
    Int(i64),
    FloatBits(u64),
    LengthBits(u64),
    Color(u32),
    ColorScheme(i32),
    String(String),
    Date([i64; 3]),
    DateList(Vec<[i64; 3]>),
    Time([i64; 3]),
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

    fn into_value(self) -> Result<RecordValue> {
        let fields = self
            .fields
            .into_iter()
            .map(|(name, value)| Ok((name, value.into_value()?)))
            .collect::<Result<_>>()?;
        Ok(RecordValue::new(self.name, fields))
    }
}

impl SavedValue {
    fn dates(values: impl IntoIterator<Item = Date>) -> Result<Self> {
        values
            .into_iter()
            .map(|date| {
                if !date.valid() {
                    return Err("invalid XRack saved date".into());
                }
                Ok([date.year, date.month, date.day])
            })
            .collect::<Result<_>>()
            .map(Self::DateList)
    }

    fn capture(value: &Value) -> Result<Self> {
        Ok(match value {
            Value::Bool(value) => Self::Bool(*value),
            Value::Int(value) => Self::Int(*value),
            Value::Float(value) => Self::FloatBits(value.to_bits()),
            Value::Length(Length(pixels)) => Self::LengthBits(pixels.to_bits()),
            Value::Color(Color(rgba)) => Self::Color(*rgba),
            Value::ColorScheme(scheme) => Self::ColorScheme(crate::color_scheme_tag(*scheme)),
            Value::String(value) => Self::String(value.clone()),
            Value::Date(value) if value.valid() => Self::Date([value.year, value.month, value.day]),
            Value::DateList(values) => Self::dates(values.iter().copied())?,
            Value::DateModel(values) => Self::dates(values.snapshot())?,
            Value::Time(value) if value.normalized() == *value => {
                Self::Time([value.hour, value.minute, value.second])
            }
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

    fn into_value(self) -> Result<Value> {
        Ok(match self {
            Self::Bool(value) => Value::Bool(value),
            Self::Int(value) => Value::Int(value),
            Self::FloatBits(value) => Value::Float(f64::from_bits(value)),
            Self::LengthBits(value) => Value::Length(Length(f64::from_bits(value))),
            Self::Color(rgba) => Value::Color(Color(rgba)),
            Self::ColorScheme(tag) => Value::ColorScheme(crate::color_scheme(tag)?),
            Self::String(value) => Value::String(value),
            Self::Date([year, month, day]) => {
                Value::Date(Date::new(year, month, day).ok_or("invalid XRack saved date")?)
            }
            Self::DateList(dates) => Value::DateList(
                dates
                    .into_iter()
                    .map(|[year, month, day]| {
                        Date::new(year, month, day).ok_or("invalid XRack saved date")
                    })
                    .collect::<std::result::Result<_, _>>()?,
            ),
            Self::Time([hour, minute, second]) => {
                Value::Time(Time::new(hour, minute, second).ok_or("invalid XRack saved time")?)
            }
            Self::IntList(values) => Value::IntList(values),
            Self::StringList(values) => Value::StringList(values),
            Self::Record(record) => Value::Record(record.into_value()?),
            Self::RecordList { name, rows } => Value::RecordList(RecordList::new(
                name,
                rows.into_iter()
                    .map(SavedRecord::into_value)
                    .collect::<Result<_>>()?,
            )),
        })
    }
}

/// Save only the named public writable properties. Lists are captured by value.
pub fn save(component: &Instance, properties: &[&str]) -> Result<String> {
    let schema = component
        .host_interface()
        .state_schema(component.component_name(), properties.iter().copied())?;
    let mut values = BTreeMap::new();
    for &name in properties {
        if values.contains_key(name) {
            return Err(format!("XRack property {name} was selected twice"));
        }
        let (target, member) = crate::member(component, name)?;
        let value = target
            .get_snapshot(member)
            .map_err(|error| error.to_string())?;
        values.insert(
            name.to_string(),
            SavedValue::capture(&value)
                .map_err(|error| format!("XRack property {name}: {error}"))?,
        );
    }
    serde_json::to_string(&Snapshot {
        schema,
        version: VERSION,
        component: component.component_name().into(),
        properties: values,
    })
    .map_err(|error| error.to_string())
}

fn parse_snapshot(component: &str, saved: &[u8]) -> Result<Snapshot> {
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
    Ok(state)
}

fn decode_for(component: &str, saved: &[u8], target: &Program) -> Result<BTreeMap<String, Value>> {
    let mut state = parse_snapshot(component, saved)?;
    let schema = target
        .host_interface()
        .state_schema(component, state.properties.keys().map(String::as_str))?;
    let remap = enum_remap(&mut state.schema, &schema)?;
    for (name, property) in &mut state.properties {
        property
            .remap(&remap)
            .map_err(|err| format!("XRack property {name}: {err}"))?;
    }
    decode_values(state)
}

fn decode_values(state: Snapshot) -> Result<BTreeMap<String, Value>> {
    state
        .properties
        .into_iter()
        .map(|(name, value)| Ok((name, value.into_value()?)))
        .collect()
}

type EnumMap = BTreeMap<String, Vec<i64>>;

// Only a permutation of enum variants is compatible. Check all reachable
// payload schemas even when a saved list is empty or a variant is inactive.
fn enum_remap(saved: &mut serde_json::Value, current: &serde_json::Value) -> Result<EnumMap> {
    let mut mapping = EnumMap::new();
    let Some(records) = current["records"].as_object() else {
        return Err("missing XRack record schemas".into());
    };
    for (record, schema) in records {
        let Some(variants) = schema["variants"].as_array().filter(|a| !a.is_empty()) else {
            continue;
        };
        let old = saved
            .get_mut("records")
            .and_then(|r| r.get_mut(record))
            .and_then(|r| r.get_mut("variants"))
            .and_then(serde_json::Value::as_array_mut)
            .ok_or_else(|| format!("missing saved enum {record}"))?;
        if variants.len() != old.len() {
            return Err(format!("incompatible saved enum {record}"));
        }
        let mut by_name: BTreeMap<_, _> = variants
            .iter()
            .enumerate()
            .filter_map(|(index, value)| Some((value["name"].as_str()?, (index, value))))
            .collect();
        let mut by_ordinal = Vec::with_capacity(old.len());
        for variant in old.iter() {
            let (index, _) = variant["name"]
                .as_str()
                .and_then(|name| by_name.remove(name))
                .filter(|(_, current)| *current == variant)
                .ok_or_else(|| format!("incompatible or duplicate saved variant of {record}"))?;
            by_ordinal.push(index as i64);
        }
        old.clone_from(variants);
        mapping.insert(record.clone(), by_ordinal);
    }
    if saved != current {
        return Err("XRack saved property or record schema changed".into());
    }
    Ok(mapping)
}

impl SavedRecord {
    fn remap(&mut self, mapping: &EnumMap) -> Result<()> {
        if let Some(indices) = mapping.get(&self.name) {
            let Some(SavedValue::Int(tag)) = self.fields.get_mut(xrack_syntax::ast::ENUM_TAG_FIELD)
            else {
                return Err(format!("missing saved enum tag for {}", self.name));
            };
            *tag = usize::try_from(*tag)
                .ok()
                .and_then(|i| indices.get(i))
                .copied()
                .ok_or_else(|| format!("invalid saved enum tag for {}", self.name))?;
        }
        for field in self.fields.values_mut() {
            field.remap(mapping)?;
        }
        Ok(())
    }
}

impl SavedValue {
    fn remap(&mut self, mapping: &EnumMap) -> Result<()> {
        match self {
            Self::Record(record) => record.remap(mapping),
            Self::RecordList { rows, .. } => rows.iter_mut().try_for_each(|row| row.remap(mapping)),
            _ => Ok(()),
        }
    }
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
    let values = saved
        .map(|bytes| decode_for(component, bytes, program))
        .transpose()?;
    let instance = program
        .create_with_locale(component, locale)
        .map_err(|error| error.to_string())?;
    if let Some(values) = values {
        for (name, value) in values {
            let (target, member) = crate::member(&instance, &name)?;
            target
                .set(member, value)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(instance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_scheme_tags_are_stable_and_unknown_tags_are_rejected() {
        use xrack_runtime::ColorScheme;
        for (tag, scheme) in [
            (0, ColorScheme::System),
            (1, ColorScheme::Light),
            (2, ColorScheme::Dark),
        ] {
            let value = Value::ColorScheme(scheme);
            assert!(
                matches!(SavedValue::capture(&value), Ok(SavedValue::ColorScheme(code)) if code == tag)
            );
            assert_eq!(SavedValue::ColorScheme(tag).into_value().unwrap(), value);
        }
        assert!(SavedValue::ColorScheme(3).into_value().is_err());
    }

    #[test]
    fn saved_state_preserves_civil_date_and_time() {
        let date = Date::new(2028, 2, 29).unwrap();
        let time = Time::new(14, 38, 28).unwrap();
        let snapshot = Snapshot {
            version: VERSION,
            component: "Schedule".into(),
            schema: serde_json::json!({"properties":{"day":"date","time":"time"},"records":{}}),
            properties: BTreeMap::from([
                (
                    "day".into(),
                    SavedValue::capture(&Value::Date(date)).unwrap(),
                ),
                (
                    "time".into(),
                    SavedValue::capture(&Value::Time(time)).unwrap(),
                ),
            ]),
        };
        let bytes = serde_json::to_vec(&snapshot).unwrap();
        let restored = parse_snapshot("Schedule", &bytes)
            .and_then(decode_values)
            .unwrap();
        assert!(matches!(restored["day"], Value::Date(value) if value == date));
        assert!(matches!(restored["time"], Value::Time(value) if value == time));
    }

    #[test]
    fn invalid_calendar_fields_are_rejected_when_decoding() {
        assert!(
            SavedValue::DateList(vec![[2028, 2, 29], [2027, 2, 29]])
                .into_value()
                .is_err()
        );
        let date=br#"{"version":2,"component":"Schedule","schema":{"properties":{"day":"date"},"records":{}},"properties":{"day":{"date":[2027,2,29]}}}"#;
        let time=br#"{"version":2,"component":"Schedule","schema":{"properties":{"time":"time"},"records":{}},"properties":{"time":{"time":[24,0,0]}}}"#;
        assert_eq!(
            parse_snapshot("Schedule", date)
                .and_then(decode_values)
                .unwrap_err(),
            "invalid XRack saved date"
        );
        assert_eq!(
            parse_snapshot("Schedule", time)
                .and_then(decode_values)
                .unwrap_err(),
            "invalid XRack saved time"
        );
    }
}
