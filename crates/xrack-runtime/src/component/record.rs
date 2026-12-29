use crate::{
    ChangeSignal, RowKey, TableHistoryPayload, TableRowPatch, Value, VecModel, model::RowObserver,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    fmt,
    rc::{Rc, Weak},
};

impl Value {
    /// A top-level host snapshot has already copied the list. Its records
    /// can still hold shared model handles. Observe edits recursively without
    /// treating the release of a temporary snapshot as a new edit.
    #[doc(hidden)]
    pub fn track_nested_models(&self) {
        fn fields(row: &RecordValue) {
            for (_, value) in row.fields() {
                match value {
                    Value::IntModel(model) => {
                        model.snapshot_stamp();
                    }
                    Value::DateModel(model) => {
                        model.snapshot_stamp();
                    }
                    Value::StringModel(model) => {
                        model.snapshot_stamp();
                    }
                    Value::RecordList(rows) => {
                        rows.model().snapshot_stamp();
                        value.track_nested_models();
                    }
                    Value::Record(_) => value.track_nested_models(),
                    _ => {}
                }
            }
        }
        match self {
            Value::Record(row) => fields(row),
            Value::RecordList(rows) => rows
                .model()
                .visit_rows_untracked(usize::MAX, |_, _, row| fields(row)),
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
pub struct RecordValue {
    name: Rc<str>,
    fields: Rc<RecordFields>,
}

#[derive(Clone, Debug)]
struct RecordFields {
    // Spread updates usually replace values within the same schema. Share
    // the sorted names so a write to a shared record only copies its values.
    names: Rc<Vec<FieldName>>,
    values: Vec<Value>,
}

#[derive(Clone, Debug)]
struct FieldName {
    text: String,
    prefix: u64,
}

impl FieldName {
    fn new(text: String) -> Self {
        let prefix = field_prefix(&text);
        Self { text, prefix }
    }
}

/// A record's fields are evaluated in declaration order but stored in lexical
/// order. Compute the permutation once, never by reordering the expressions.
/// The nominal name belongs to the call site and can differ across imports.
#[doc(hidden)]
#[derive(Debug)]
pub struct RecordLayout {
    names: Rc<Vec<FieldName>>,
    slots: Box<[usize]>,
    swaps: Box<[(usize, usize)]>,
}

impl RecordLayout {
    pub fn new(fields: impl IntoIterator<Item = String>) -> Option<Self> {
        let mut entries: Vec<_> = fields.into_iter().enumerate().collect();
        entries.sort_unstable_by(|a, b| a.1.cmp(&b.1));
        if entries.windows(2).any(|w| w[0].1 == w[1].1) {
            return None;
        }
        let mut slots = vec![0; entries.len()];
        let names = entries
            .into_iter()
            .enumerate()
            .map(|(slot, (i, key))| {
                slots[i] = slot;
                FieldName::new(key)
            })
            .collect();
        let mut order = slots.clone();
        let mut swaps = Vec::new();
        for i in 0..order.len() {
            while order[i] != i {
                let j = order[i];
                order.swap(i, j);
                swaps.push((i, j));
            }
        }
        Some(Self {
            names: Rc::new(names),
            slots: slots.into_boxed_slice(),
            swaps: swaps.into_boxed_slice(),
        })
    }

    pub fn build(&self, name: Rc<str>, mut values: Vec<Value>) -> Option<RecordValue> {
        if values.len() != self.names.len() {
            return None;
        }
        for &(i, j) in &self.swaps {
            values.swap(i, j);
        }
        Some(RecordValue {
            name,
            fields: Rc::new(RecordFields {
                names: self.names.clone(),
                values,
            }),
        })
    }

    pub(crate) fn columns<'a>(
        &'a self,
        row: &'a RecordValue,
    ) -> impl Iterator<Item = Option<&'a Value>> {
        let exact = Rc::ptr_eq(&self.names, &row.fields.names);
        self.slots.iter().map(move |&slot| {
            let expected = &self.names[slot];
            if exact
                || row
                    .fields
                    .names
                    .get(slot)
                    .is_some_and(|f| f.text == expected.text)
            {
                row.fields.values.get(slot)
            } else {
                // Host rows can have a different layout. Never interpret an
                // unchecked position as if it belonged to a known schema.
                row.field(&expected.text)
            }
        })
    }
}

// Zero-pad the first eight bytes in lexical order. Resolve equal prefixes
// using the full name, including names with shared prefixes or zero bytes.
#[inline]
fn field_prefix(name: &str) -> u64 {
    let bytes = name.as_bytes();
    let size = bytes.len().min(8);
    let mut prefix = [0; 8];
    prefix[..size].copy_from_slice(&bytes[..size]);
    u64::from_be_bytes(prefix)
}

impl RecordFields {
    fn locate(&self, name: &str, prefix: u64) -> Result<usize, usize> {
        self.names.binary_search_by(|field| {
            field
                .prefix
                .cmp(&prefix)
                .then_with(|| field.text.as_str().cmp(name))
        })
    }
}

// Ordered column positions for repeated projections of a record. The weak
// schema identity does not keep the record alive and prevents pointer reuse.
struct RecordColumnSlots<const N: usize> {
    schema: Weak<Vec<FieldName>>,
    slots: Rc<[usize; N]>,
}

pub(crate) struct RecordColumns<const N: usize> {
    names: [&'static str; N],
    entries: RefCell<VecDeque<RecordColumnSlots<N>>>,
}

impl<const N: usize> RecordColumns<N> {
    pub(crate) const fn new(names: [&'static str; N]) -> Self {
        Self {
            names,
            entries: RefCell::new(VecDeque::new()),
        }
    }

    pub(crate) fn select(&self, record: &RecordValue) -> Rc<[usize; N]> {
        let schema = &record.fields.names;
        if let Some(entry) = self
            .entries
            .borrow()
            .iter()
            .find(|entry| std::ptr::eq(entry.schema.as_ptr(), Rc::as_ptr(schema)))
        {
            return entry.slots.clone();
        }
        debug_assert!(self.names.windows(2).all(|pair| pair[0] < pair[1]));
        let mut slots = [usize::MAX; N];
        let mut fields = schema.iter().enumerate().peekable();
        for (name, slot) in self.names.iter().zip(&mut slots) {
            if fields.peek().is_none() {
                break;
            }
            while let Some((index, field)) =
                fields.next_if(|(_, field)| field.text.as_str() <= *name)
            {
                if field.text.as_str() == *name {
                    *slot = index;
                    break;
                }
            }
        }
        let slots = Rc::new(slots);
        let mut entries = self.entries.borrow_mut();
        entries.retain(|entry| entry.schema.strong_count() != 0);
        entries.truncate(7);
        entries.push_front(RecordColumnSlots {
            schema: Rc::downgrade(schema),
            slots: slots.clone(),
        });
        slots
    }
}

impl PartialEq for RecordValue {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.fields.values.len() == other.fields.values.len()
            && self
                .fields()
                .zip(other.fields())
                .all(|((left_name, left), (right_name, right))| {
                    left_name == right_name && left.eq_with_image_assets(right)
                })
    }
}

impl crate::ReadOnlyRecord for RecordValue {
    fn make_read_only(&mut self) {
        if !self.fields.values.iter().any(|value| {
            matches!(
                value,
                Value::Record(_)
                    | Value::RecordList(_)
                    | Value::StringModel(_)
                    | Value::IntModel(_)
                    | Value::DateModel(_)
                    | Value::Hit3DList(_)
                    | Value::PhysicsHit3DList(_)
                    | Value::PhysicsContact3DList(_)
            )
        }) {
            return;
        }
        for value in &mut Rc::make_mut(&mut self.fields).values {
            value.make_read_only();
        }
    }
}

impl Value {
    #[doc(hidden)]
    pub fn make_read_only(&mut self) {
        match self {
            Self::Record(record) => crate::ReadOnlyRecord::make_read_only(record),
            Self::RecordList(model) => *model = model.read_only(),
            Self::StringModel(model) => *model = model.read_only(),
            Self::IntModel(model) => *model = model.read_only(),
            Self::DateModel(model) => *model = model.read_only(),
            Self::Hit3DList(model) => *model = model.read_only(),
            Self::PhysicsHit3DList(model) => *model = model.read_only(),
            Self::PhysicsContact3DList(model) => *model = model.read_only(),
            _ => {}
        }
    }
}

impl RecordValue {
    pub(crate) fn shares_fields(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.fields, &other.fields)
    }

    pub(crate) fn shared_name(&self) -> &Rc<str> {
        &self.name
    }

    pub fn new(name: impl Into<Rc<str>>, fields: BTreeMap<String, Value>) -> Self {
        let (names, values) = fields
            .into_iter()
            .map(|(text, value)| (FieldName::new(text), value))
            .unzip();
        Self {
            name: name.into(),
            fields: Rc::new(RecordFields {
                names: Rc::new(names),
                values,
            }),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    #[inline]
    pub fn field(&self, name: &str) -> Option<&Value> {
        let index = self.fields.locate(name, field_prefix(name)).ok()?;
        self.fields.values.get(index)
    }

    pub(crate) fn field_at(&self, index: usize) -> Option<&Value> {
        self.fields.values.get(index)
    }

    pub fn fields(&self) -> impl ExactSizeIterator<Item = (&str, &Value)> {
        self.fields
            .names
            .iter()
            .map(|name| name.text.as_str())
            .zip(&self.fields.values)
    }

    fn contains_record_list(&self) -> bool {
        self.fields.values.iter().any(|field| match field {
            Value::RecordList(_) => true,
            Value::Record(record) => record.contains_record_list(),
            _ => false,
        })
    }

    pub fn field_path(&self, path: &[String]) -> Option<&Value> {
        let (name, rest) = path.split_first()?;
        let field = self.field(name)?;
        if rest.is_empty() {
            Some(field)
        } else if let Value::Record(record) = field {
            record.field_path(rest)
        } else {
            None
        }
    }

    /// Apply top-level DSL record overrides without reinserting unchanged fields.
    #[doc(hidden)]
    pub fn with_overrides<'a>(mut self, overrides: Vec<(&'a str, Value)>) -> Self {
        if !overrides.is_empty() {
            let fields = Rc::make_mut(&mut self.fields);
            for (name, value) in overrides {
                let prefix = field_prefix(name);
                match fields.locate(name, prefix) {
                    Ok(index) => fields.values[index] = value,
                    Err(index) => {
                        Rc::make_mut(&mut fields.names).insert(
                            index,
                            FieldName {
                                text: name.to_owned(),
                                prefix,
                            },
                        );
                        fields.values.insert(index, value);
                    }
                }
            }
        }
        self
    }

    pub fn with_field(&self, path: &[String], value: Value) -> Option<Self> {
        let (name, rest) = path.split_first()?;
        let index = self.fields.locate(name, field_prefix(name)).ok()?;
        let mut record = self.clone();
        let target = Rc::make_mut(&mut record.fields).values.get_mut(index)?;
        if rest.is_empty() {
            *target = value;
        } else if let Value::Record(nested) = target {
            *nested = nested.with_field(rest, value)?;
        } else {
            return None;
        }
        Some(record)
    }
}

impl TableRowPatch<RecordValue> {
    /// Save changed leaf fields so replay preserves independent changes to the same record.
    pub fn record_changes(&mut self, before: &RecordValue, after: &RecordValue) {
        self.record_changes_with(before, after, |_| false);
    }

    /// Values with a variant tag and its payload must be recorded together.
    #[doc(hidden)]
    pub fn record_changes_with(
        &mut self,
        before: &RecordValue,
        after: &RecordValue,
        atomic: impl Fn(&str) -> bool,
    ) {
        if atomic(before.name()) {
            self.record(
                before,
                after,
                |record| record,
                PartialEq::eq,
                TableHistoryPayload::history_payload_bytes,
            );
        } else {
            self.record_record(before, after, &mut Vec::new(), &atomic);
        }
    }

    fn record_record(
        &mut self,
        before: &RecordValue,
        after: &RecordValue,
        path: &mut Vec<String>,
        atomic: &impl Fn(&str) -> bool,
    ) {
        if Rc::ptr_eq(&before.fields, &after.fields) {
            return;
        }
        for (name, before) in before.fields() {
            let Some(after) = after.field(name) else {
                continue;
            };
            path.push(name.to_owned());
            if let (Value::Record(before), Value::Record(after)) = (before, after)
                && !atomic(before.name())
            {
                self.record_record(before, after, path, atomic);
            } else if !same_field(before, after) {
                let field = path.clone();
                self.record_with(
                    before,
                    after,
                    same_field,
                    field_bytes,
                    path,
                    move |row, expected, value| {
                        if !row
                            .field_path(&field)
                            .is_some_and(|current| same_field(current, expected))
                        {
                            return false;
                        }
                        let Some(next) = row.with_field(&field, value.clone()) else {
                            return false;
                        };
                        *row = next;
                        true
                    },
                );
            }
            path.pop();
        }
    }
}

fn same_field(before: &Value, after: &Value) -> bool {
    before.eq_with_image_assets(after)
        || match (before, after) {
            (Value::Float(before), Value::Float(after)) => before.to_bits() == after.to_bits(),
            (Value::Length(before), Value::Length(after)) => {
                before.0.to_bits() == after.0.to_bits()
            }
            _ => false,
        }
}

impl TableHistoryPayload for RecordValue {
    fn history_payload_bytes(&self) -> usize {
        self.fields().fold(0, |size, (_, value)| {
            size.saturating_add(field_bytes(value))
        })
    }
}

fn field_bytes(value: &Value) -> usize {
    match value {
        Value::String(value) => value.history_payload_bytes(),
        Value::Font(value) => value.history_payload_bytes(),
        Value::KeyEvent(value) => value.history_payload_bytes(),
        Value::StyledText(value) => value.history_payload_bytes(),
        Value::Brush(value) => value.history_payload_bytes(),
        Value::Record(record) => record.history_payload_bytes(),
        _ => 0,
    }
}

#[doc(hidden)]
pub type RecordRowValidator = dyn Fn(&str, &RecordValue) -> Result<(), String>;

#[derive(Default)]
struct ValidationState {
    failures: RefCell<BTreeMap<RowKey, String>>,
    changed: ChangeSignal,
    // Nested model edits do not replace the containing row. Cache their
    // validation as a reactive computation, separate from flat-row edits.
    nested: RefCell<BTreeMap<RowKey, RecordValue>>,
    nested_revision: ChangeSignal,
    nested_error: crate::Property<Option<(RowKey, String)>>,
}

impl ValidationState {
    fn update(
        &self,
        name: &str,
        key: RowKey,
        row: Option<&RecordValue>,
        validator: &RecordRowValidator,
    ) {
        let nested = row.filter(|row| row.contains_record_list());
        let previous = if let Some(value) = nested {
            self.nested.borrow_mut().insert(key, value.clone())
        } else {
            self.nested.borrow_mut().remove(&key)
        };
        if previous.is_some() || nested.is_some() {
            self.nested_revision.notify();
            self.changed.notify();
        }
        let error = row
            .filter(|_| nested.is_none())
            .and_then(|row| validator(name, row).err());
        let mut failures = self.failures.borrow_mut();
        if failures.get(&key) != error.as_ref() {
            if let Some(error) = error {
                failures.insert(key, error);
            } else {
                failures.remove(&key);
            }
            self.changed.notify();
        }
    }
}

struct RecordValidation {
    validator: Weak<RecordRowValidator>,
    state: Rc<ValidationState>,
    _observer: Rc<RowObserver<RecordValue>>,
}

impl RecordValidation {
    fn new(list: &RecordList, validator: &Rc<RecordRowValidator>) -> Self {
        let state = Rc::new(ValidationState::default());
        list.model.visit_rows_untracked(usize::MAX, |_, key, row| {
            state.update(&list.name, key, Some(row), validator.as_ref());
        });

        let validator = Rc::downgrade(validator);
        let observer: Rc<RowObserver<RecordValue>> = Rc::new({
            let state = state.clone();
            let validator = validator.clone();
            let name = list.name.clone();
            move |key, row| {
                let Some(validator) = validator.upgrade() else {
                    return;
                };
                state.update(&name, key, row, validator.as_ref());
            }
        });
        list.model.observe_rows(&observer);
        Self {
            validator,
            state,
            _observer: observer,
        }
    }
}

#[derive(Clone)]
pub struct RecordList {
    name: Rc<str>,
    model: VecModel<RecordValue>,
    validations: Rc<RefCell<Vec<RecordValidation>>>,
}

impl PartialEq for RecordList {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.model == other.model
    }
}

impl RecordList {
    pub fn new(name: impl Into<Rc<str>>, rows: Vec<RecordValue>) -> Self {
        Self::from_model(name, VecModel::from(rows))
    }

    /// Use an existing model, preserving the row identities of the supplied handle.
    pub fn from_model(name: impl Into<Rc<str>>, model: VecModel<RecordValue>) -> Self {
        Self {
            name: name.into(),
            model,
            validations: Rc::default(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Keep the validation cache and model identity shared with the owner.
    pub fn read_only(&self) -> Self {
        Self {
            name: self.name.clone(),
            model: self.model.read_only_records(),
            validations: self.validations.clone(),
        }
    }

    pub fn model(&self) -> &VecModel<RecordValue> {
        &self.model
    }

    /// Transfer the model into a consuming DSL query without cloning its handle.
    #[doc(hidden)]
    pub fn into_model(self) -> (Rc<str>, VecModel<RecordValue>) {
        (self.name, self.model)
    }

    #[doc(hidden)]
    pub fn into_snapshot(self) -> (Rc<str>, Vec<RecordValue>) {
        (self.name, self.model.into_snapshot())
    }

    #[doc(hidden)]
    pub fn values_eq_owned(
        self,
        other: Self,
        validator: &Rc<RecordRowValidator>,
    ) -> Result<bool, String> {
        for list in [&self, &other] {
            list.check_rows(validator, list.model.is_shared())
                .map_err(|error| format!("model {}{error}", list.name))?;
        }
        Ok(self.name == other.name && self.model.values_eq_owned(other.model))
    }

    /// Check the current row shapes and track changes to their validity.
    #[doc(hidden)]
    pub fn validate_rows(&self, validator: &Rc<RecordRowValidator>) -> Result<(), String> {
        self.check_rows(validator, true)
    }

    #[doc(hidden)]
    pub fn validate_rows_untracked(
        &self,
        validator: &Rc<RecordRowValidator>,
    ) -> Result<(), String> {
        self.check_rows(validator, false)
    }

    fn check_rows(&self, validator: &Rc<RecordRowValidator>, tracked: bool) -> Result<(), String> {
        let mut validations = self.validations.borrow_mut();
        validations.retain(|entry| entry.validator.strong_count() != 0);
        let key = Rc::downgrade(validator);
        let index = validations
            .iter()
            .position(|entry| entry.validator.ptr_eq(&key))
            .unwrap_or_else(|| {
                validations.push(RecordValidation::new(self, validator));
                validations.len() - 1
            });
        let state = &validations[index].state;
        if tracked {
            state.changed.track();
        }
        let failure = state
            .failures
            .borrow()
            .first_key_value()
            .map(|(&key, error)| (key, error.clone()));
        let nested_error = || {
            let validate = || {
                state.nested_revision.track();
                state.nested.borrow().iter().find_map(|(&key, row)| {
                    validator(&self.name, row).err().map(|error| (key, error))
                })
            };
            // A callback result can be a temporary list. Its validator is
            // destroyed before the consuming binding finishes evaluating.
            if tracked {
                state.nested_error.get(validate)
            } else {
                state.nested_error.get_untracked(validate)
            }
        };
        let Some((row, error)) = failure.or_else(|| {
            if state.nested.borrow().is_empty() {
                None
            } else {
                nested_error()
            }
        }) else {
            return Ok(());
        };
        let index = if tracked {
            self.model.row_index(row)
        } else {
            self.model.row_index_untracked(row)
        };
        Err(index.map_or_else(|| error.clone(), |index| format!("[{index}]{error}")))
    }
}

impl fmt::Debug for RecordList {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("RecordList")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_nested_validation_does_not_invalidate_the_reader() {
        let children = RecordList::new("Leaf", vec![]);
        let parent = RecordValue::new(
            "Parent",
            [("children".into(), Value::RecordList(children.clone()))].into(),
        );
        let validator: Rc<RecordRowValidator> = Rc::new(|_, row| {
            let Some(Value::RecordList(list)) = row.field("children") else {
                return Err("children".into());
            };
            if list.model().is_empty() {
                Ok(())
            } else {
                Err("not empty".into())
            }
        });
        let reader = crate::PropertyTracker::new(|| {});
        reader.evaluate(|| {
            let temp = RecordList::new("Parent", vec![parent.clone()]);
            assert!(temp.validate_rows_untracked(&validator).is_ok());
        });
        assert!(!reader.is_dirty());
        let live = RecordList::new("Parent", vec![parent]);
        reader.evaluate(|| live.validate_rows(&validator).unwrap());
        children
            .model()
            .push(RecordValue::new("Leaf", Default::default()));
        assert!(reader.is_dirty());
        assert!(live.validate_rows_untracked(&validator).is_err());
        children.model().clear();
        assert!(live.validate_rows_untracked(&validator).is_ok());
    }

    #[test]
    fn compiled_layout_keeps_declaration_order_aliases_and_checks_untrusted_columns() {
        let keys = ["zz", "prefix__tail", "a", "prefix__head", "beta"];
        let layout = RecordLayout::new(keys.map(str::to_owned)).unwrap();
        let row = layout
            .build(Rc::from("Alias"), (0..5).map(Value::Int).collect())
            .unwrap();
        assert_eq!(row.name(), "Alias");
        let ordered: Vec<_> = row.fields().map(|(k, _)| k).collect();
        assert_eq!(ordered, ["a", "beta", "prefix__head", "prefix__tail", "zz"]);
        for (i, value) in layout.columns(&row).enumerate() {
            assert_eq!(value, Some(&Value::Int(i as i64)));
        }
        let with_extra = row
            .clone()
            .with_overrides(vec![("alpha", Value::Bool(true))]);
        assert!(layout.columns(&with_extra).eq(layout.columns(&row)));
        let malformed = RecordValue::new("Alias", [("alien".into(), Value::Int(12))].into());
        assert!(layout.columns(&malformed).all(|v| v.is_none()));
        assert!(
            layout
                .build(Rc::from("Short"), vec![Value::Int(0)])
                .is_none()
        );
        assert!(RecordLayout::new(["x".into(), "x".into()]).is_none());
    }

    #[test]
    fn indexed_columns_follow_the_field_names_even_when_a_record_shape_changes() {
        let columns = RecordColumns::new(["color", "x", "z"]);
        let original = RecordValue::new(
            "Object",
            BTreeMap::from([("x".into(), Value::Int(1)), ("z".into(), Value::Int(3))]),
        );
        let indexed = columns.select(&original);
        assert_eq!(original.field_at(indexed[0]), None);
        assert_eq!(original.field_at(indexed[1]), Some(&Value::Int(1)));
        assert_eq!(original.field_at(indexed[2]), Some(&Value::Int(3)));
        let changed = original.with_overrides(vec![("color", Value::Int(5))]);
        let indexed = columns.select(&changed);
        assert_eq!(changed.field_at(indexed[0]), Some(&Value::Int(5)));
        assert_eq!(changed.field_at(indexed[1]), Some(&Value::Int(1)));
        assert_eq!(changed.field_at(indexed[2]), Some(&Value::Int(3)));

        let updated = changed.with_overrides(vec![("x", Value::Int(2))]);
        let reused = columns.select(&updated);
        assert!(Rc::ptr_eq(&indexed, &reused));
        assert_eq!(updated.field_at(reused[1]), Some(&Value::Int(2)));

        let narrower = RecordValue::new("Object", BTreeMap::from([("z".into(), Value::Int(4))]));
        let distinct = columns.select(&narrower);
        assert_eq!(narrower.field_at(distinct[0]), None);
        assert_eq!(narrower.field_at(distinct[1]), None);
        assert_eq!(narrower.field_at(distinct[2]), Some(&Value::Int(4)));
    }

    #[test]
    fn record_lookup_and_updates_keep_lexical_names_and_shared_snapshots() {
        let names = ["vehicle-style", "a\0", "vehicle-speed", "a", "方向"];
        let record = RecordValue::new(
            "Vehicle",
            names
                .into_iter()
                .zip(0..5)
                .map(|(name, value)| (name.into(), Value::Int(value)))
                .collect(),
        );
        for (name, value) in names.into_iter().zip(0..5) {
            assert_eq!(record.field(name), Some(&Value::Int(value)));
        }
        let changed = record.clone().with_overrides(vec![
            ("vehicle-speed", Value::Int(80)),
            ("vehicle-state", Value::Int(6)),
        ]);
        assert_eq!(record.field("vehicle-speed"), Some(&Value::Int(2)));
        assert_eq!(record.field("vehicle-state"), None);
        assert_eq!(changed.field("vehicle-speed"), Some(&Value::Int(80)));
        assert_eq!(changed.field("vehicle-state"), Some(&Value::Int(6)));
        assert_eq!(
            changed.fields().map(|(name, _)| name).collect::<Vec<_>>(),
            [
                "a",
                "a\0",
                "vehicle-speed",
                "vehicle-state",
                "vehicle-style",
                "方向"
            ],
        );
        let wrote = changed.with_field(&["a\0".into()], Value::Int(9)).unwrap();
        assert_eq!(wrote.field("a\0"), Some(&Value::Int(9)));
        assert_eq!(changed.field("a\0"), Some(&Value::Int(1)));
    }
}
