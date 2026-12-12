//! Value and state conversions shared by the native C and Android JNI hosts.

pub mod state;

use xrack_runtime::{RecordList, Value};

/// Empty lists retain their declared element type, including the record name.
pub fn typed_list(ty: &str, items: Vec<Value>) -> Result<Value, String> {
    Ok(match ty {
        "int" => Value::IntList(
            items
                .into_iter()
                .map(|value| match value {
                    Value::Int(value) => Ok(value),
                    _ => Err("expected int list item".into()),
                })
                .collect::<Result<_, String>>()?,
        ),
        "string" => Value::StringList(
            items
                .into_iter()
                .map(|value| match value {
                    Value::String(value) => Ok(value),
                    _ => Err("expected string list item".into()),
                })
                .collect::<Result<_, String>>()?,
        ),
        name => Value::RecordList(RecordList::new(
            name,
            items
                .into_iter()
                .map(|value| match value {
                    Value::Record(record) if record.name() == name => Ok(record),
                    _ => Err(format!("expected {name} list item")),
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
