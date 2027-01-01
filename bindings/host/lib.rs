//! Value and state conversions shared by the native C and Android JNI hosts.

pub mod mobile;
pub mod state;

use xrack_interpreter::Instance;
use xrack_runtime::{ColorScheme, PropertyTracker, RecordList, Value, WeakComponent};

/// Stable tags shared by C, JNI and the saved-state format.
pub fn color_scheme_tag(scheme: ColorScheme) -> i32 {
    match scheme {
        ColorScheme::System => 0,
        ColorScheme::Light => 1,
        ColorScheme::Dark => 2,
    }
}

pub fn color_scheme(tag: i32) -> Result<ColorScheme, String> {
    match tag {
        0 => Ok(ColorScheme::System),
        1 => Ok(ColorScheme::Light),
        2 => Ok(ColorScheme::Dark),
        _ => Err(format!("invalid XRack color scheme {tag}")),
    }
}

/// Route native reads, writes and subscriptions through the same instance
/// tree as the rendered window. Keep the target alive during foreign calls.
pub fn member<'a>(root: &Instance, key: &'a str) -> Result<(Instance, &'a str), String> {
    root.host_member(key).map_err(|error| error.to_string())
}

/// A native subscription tracks the getter, including its current branch and
/// any model contents. The wake function only posts to the platform UI queue.
/// The platform reads on the next turn and compares its decoded value.
pub struct PropertyObservation {
    owner: WeakComponent<Instance>,
    property: String,
    tracker: PropertyTracker,
}

impl PropertyObservation {
    pub fn new(root: &Instance, key: &str, wake: impl Fn() + 'static) -> Result<Self, String> {
        let (target, name) = member(root, key)?;
        if !target.properties().any(|(property, _, _)| property == name) {
            return Err(format!("unknown public XRack property {key}"));
        }
        Ok(Self {
            owner: target.as_weak(),
            property: name.into(),
            tracker: PropertyTracker::new(wake),
        })
    }

    pub fn read(&self) -> Result<Value, String> {
        let owner = self
            .owner
            .upgrade()
            .ok_or("XRack property owner was released")?;
        self.tracker.evaluate(|| {
            let value = owner
                .get_snapshot(&self.property)
                .map_err(|error| error.to_string())?;
            value.track_nested_models();
            Ok(value)
        })
    }
}

/// Empty lists retain their declared element type, including the record name.
pub fn typed_list(ty: &str, items: Vec<Value>) -> Result<Value, String> {
    use xrack_syntax::ast::Type;
    Ok(match Type::parse(ty) {
        Some(Type::Date) => Value::DateList(
            items
                .into_iter()
                .map(|value| match value {
                    Value::Date(date) if date.valid() => Ok(date),
                    _ => Err("expected Date list item".into()),
                })
                .collect::<Result<_, String>>()?,
        ),
        Some(Type::Int) => Value::IntList(
            items
                .into_iter()
                .map(|value| match value {
                    Value::Int(value) => Ok(value),
                    _ => Err("expected int list item".into()),
                })
                .collect::<Result<_, String>>()?,
        ),
        Some(Type::String) => Value::StringList(
            items
                .into_iter()
                .map(|value| match value {
                    Value::String(value) => Ok(value),
                    _ => Err("expected string list item".into()),
                })
                .collect::<Result<_, String>>()?,
        ),
        Some(_) => return Err(format!("unsupported XRack list element type {ty:?}")),
        None if ty.is_empty() || ty.contains(['[', ']']) => {
            return Err("expected a record name".into());
        }
        None => Value::RecordList(RecordList::new(
            ty,
            items
                .into_iter()
                .map(|value| match value {
                    Value::Record(record) if record.name() == ty => Ok(record),
                    _ => Err(format!("expected {ty} list item")),
                })
                .collect::<Result<_, String>>()?,
        )),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::RecordValue;

    #[test]
    fn list_type_survives_empty_rows_and_rejects_mismatches() {
        assert!(
            matches!(typed_list("Date", vec![]), Ok(Value::DateList(items)) if items.is_empty())
        );
        assert!(typed_list("Date", vec![Value::Int(1)]).is_err());
        for invalid in ["", "bool", "Time", "ColorScheme", "float", "[int]"] {
            assert!(typed_list(invalid, vec![]).is_err(), "{invalid}");
        }
        assert!(matches!(typed_list("int", vec![]), Ok(Value::IntList(_))));
        assert!(matches!(
            typed_list("string", vec![]),
            Ok(Value::StringList(_))
        ));
        assert!(matches!(
            typed_list("Photo", vec![]),
            Ok(Value::RecordList(rows)) if rows.name() == "Photo"
        ));
        assert!(typed_list("int", vec![Value::Int(1), Value::Bool(false)]).is_err());
        let wrong_row = RecordValue::new("Place", Default::default());
        assert!(typed_list("Photo", vec![Value::Record(wrong_row)]).is_err());
    }
}
