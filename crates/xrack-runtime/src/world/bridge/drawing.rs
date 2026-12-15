//! Canvas snapshots can share immutable scalar fields and resource handles.
//! Rebuilding a complete field map twice per command is costly on this path.
use super::{Lookup, NativeOp, RecordList, RecordValue, Value, Wire};
use crate::native::canvas::{prefix_len, prefix_matches};

fn commands(value: &RecordValue) -> Option<&RecordList> {
    match value.field("commands")? {
        Value::RecordList(rows) => Some(rows),
        _ => None,
    }
}
fn detach(row: RecordValue) -> Option<RecordValue> {
    let dashes = Vec::<i64>::read(row.field("dashes")?)?;
    let paths = Vec::<String>::read(row.field("clip-paths")?)?;
    let Value::RecordList(dash_lengths) = row.field("dash-lengths")? else {
        return None;
    };
    // CanvasDash contains a length only. A fresh list can reuse the rows.
    let lengths = RecordList::new(dash_lengths.name(), dash_lengths.model().snapshot_field());
    Some(row.with_overrides(vec![
        ("dashes", Value::IntModel(dashes.into())),
        ("dash-lengths", Value::RecordList(lengths)),
        ("clip-paths", Value::StringModel(paths.into())),
    ]))
}

fn equal(a: &RecordValue, b: &RecordValue) -> bool {
    if a.name() != b.name() || a.fields().len() != b.fields().len() {
        return false;
    }
    a.fields().zip(b.fields()).all(|((k, x), (key, y))| {
        if k != key {
            return false;
        }
        match (k, x, y) {
            ("dashes", _, _) => Vec::<i64>::read(x).is_some_and(|v| Some(v) == Vec::<i64>::read(y)),
            ("clip-paths", _, _) => {
                Vec::<String>::read(x).is_some_and(|v| Some(v) == Vec::<String>::read(y))
            }
            ("dash-lengths", Value::RecordList(x), Value::RecordList(y)) => {
                x.model().snapshot_field() == y.model().snapshot_field()
            }
            _ => x.eq_with_image_assets(y),
        }
    })
}

pub(super) fn project(op: NativeOp, args: &[Value], lookup: &Lookup<'_>) -> Option<Value> {
    match (op, args) {
        (
            NativeOp::CanvasFreeze,
            [
                Value::Record(input),
                Value::Int(limit),
                Value::Record(layout),
            ],
        ) => {
            let rows = commands(input)?;
            // Different nominal names need the checked field-by-field adapter.
            if lookup(layout.name(), "commands")?.as_ref() != rows.name() {
                return None;
            }
            let count = prefix_len(rows.model().len(), *limit);
            let frozen = (0..count)
                .map(|i| detach(rows.model().row(i)?))
                .collect::<Option<Vec<_>>>()?;
            Some(Value::Record(layout.clone().with_overrides(vec![(
                "commands",
                Value::RecordList(RecordList::new(rows.name(), frozen)),
            )])))
        }
        (NativeOp::CanvasPrefix, [Value::Record(a), Value::Record(b)]) => {
            let (a, b) = (commands(a)?, commands(b)?);
            if a.name() != b.name() {
                return None;
            }
            Some(Value::Bool(prefix_matches(
                a.model().len(),
                b.model().len(),
                |i| {
                    a.model()
                        .row(i)
                        .zip(b.model().row(i))
                        .is_some_and(|(l, r)| equal(&l, &r))
                },
            )))
        }
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn captured_lists_are_detached_and_later_edits_reject_compaction() {
    let dashes: crate::VecModel<i64> = vec![1, 2].into();
    let clips: crate::VecModel<String> = vec!["a".to_owned()].into();
    let dash = |n| {
        RecordValue::new(
            "Dash",
            [("length".into(), Value::Length(crate::Length(n)))].into(),
        )
    };
    let lengths = RecordList::new("Dash", vec![dash(3.)]);
    let row = RecordValue::new(
        "Command",
        [
            ("clip-paths".into(), Value::StringModel(clips.clone())),
            ("dash-lengths".into(), Value::RecordList(lengths.clone())),
            ("dashes".into(), Value::IntModel(dashes.clone())),
            ("opacity".into(), Value::Float(0.5)),
        ]
        .into(),
    );
    let saved = detach(row.clone()).unwrap();
    assert!(equal(&row, &saved));
    dashes.set_row(0, 9);
    assert!(!equal(&row, &saved));
    dashes.set_row(0, 1);
    lengths.model().set_row(0, dash(7.));
    assert!(!equal(&row, &saved));
    lengths.model().set_row(0, dash(3.));
    assert!(equal(&row, &saved));
    clips.push("b".into());
    assert!(!equal(&row, &saved));
}
