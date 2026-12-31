//! Scene properties are keyed by the same intrinsic IDs used by lowering.
//! A custom item's own keys keep their names and never enter a global interner.
use crate::{PropertyId, Value};
use std::{
    collections::{BTreeMap, btree_map},
    ops::Index,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    Builtin(PropertyId),
    Custom(&'a str),
}

/// Converting an ID never performs a string lookup. At textual boundaries
/// always canonicalize, so a name and its ID cannot create two entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PropertyKey<'a>(Key<'a>);

impl<'a> From<&'a str> for PropertyKey<'a> {
    fn from(name: &'a str) -> Self {
        Self(PropertyId::parse(name).map_or(Key::Custom(name), Key::Builtin))
    }
}
impl<'a> From<&'a String> for PropertyKey<'a> {
    fn from(name: &'a String) -> Self {
        Self::from(name.as_str())
    }
}
impl<'a> From<&&'a str> for PropertyKey<'a> {
    fn from(name: &&'a str) -> Self {
        Self::from(*name)
    }
}
impl From<PropertyId> for PropertyKey<'_> {
    fn from(id: PropertyId) -> Self {
        Self(Key::Builtin(id))
    }
}
impl<'a> PropertyKey<'a> {
    pub fn name(&self) -> &'a str {
        match self.0 {
            Key::Builtin(id) => id.name(),
            Key::Custom(name) => name,
        }
    }
    pub fn id(self) -> Option<PropertyId> {
        match self.0 {
            Key::Builtin(id) => Some(id),
            Key::Custom(_) => None,
        }
    }
}

type StoredKey = PropertyKey<'static>;

/// Built-in keys are compact and ordered by ID. Only nodes with custom
/// attributes allocate a separate name index, which supports borrowed names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeProperties {
    builtin: BTreeMap<PropertyId, Value>,
    named: Option<Box<BTreeMap<&'static str, Value>>>,
    presence: Presence,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Presence {
    anchors: u16,
    transforms: u16,
}

impl Presence {
    fn counter(&mut self, id: PropertyId) -> Option<&mut u16> {
        use xrack_syntax::property::LayoutClass;
        match id.layout_class()? {
            LayoutClass::Anchor => Some(&mut self.anchors),
            LayoutClass::Transform => Some(&mut self.transforms),
        }
    }
    fn add(&mut self, id: PropertyId) {
        if let Some(n) = self.counter(id) {
            *n += 1;
        }
    }
    fn remove(&mut self, id: PropertyId) {
        if let Some(n) = self.counter(id) {
            *n -= 1;
        }
    }
}

impl NodeProperties {
    pub fn is_empty(&self) -> bool {
        self.builtin.is_empty() && self.named.is_none()
    }
    pub fn len(&self) -> usize {
        self.builtin.len() + self.named.as_ref().map_or(0, |map| map.len())
    }
    #[inline]
    pub fn get<'a>(&self, key: impl Into<PropertyKey<'a>>) -> Option<&Value> {
        match key.into().0 {
            Key::Builtin(id) => self.builtin.get(&id),
            Key::Custom(name) => self.named.as_ref()?.get(name),
        }
    }
    pub fn contains_key<'a>(&self, key: impl Into<PropertyKey<'a>>) -> bool {
        self.get(key).is_some()
    }
    pub fn insert(&mut self, key: impl Into<StoredKey>, value: Value) -> Option<Value> {
        match key.into().0 {
            Key::Builtin(id) => {
                let previous = self.builtin.insert(id, value);
                if previous.is_none() {
                    self.presence.add(id);
                }
                previous
            }
            Key::Custom(name) => self
                .named
                .get_or_insert_with(Default::default)
                .insert(name, value),
        }
    }
    pub fn entry(&mut self, key: impl Into<StoredKey>) -> PropertyEntry<'_> {
        PropertyEntry {
            properties: self,
            key: key.into(),
        }
    }
    pub fn remove(&mut self, key: impl Into<StoredKey>) -> Option<Value> {
        match key.into().0 {
            Key::Builtin(id) => {
                let old = self.builtin.remove(&id)?;
                self.presence.remove(id);
                Some(old)
            }
            Key::Custom(name) => {
                let map = self.named.as_mut()?;
                let old = map.remove(name);
                if map.is_empty() {
                    self.named = None;
                }
                old
            }
        }
    }
    pub fn get_mut(&mut self, key: impl Into<StoredKey>) -> Option<&mut Value> {
        match key.into().0 {
            Key::Builtin(id) => self.builtin.get_mut(&id),
            Key::Custom(name) => self.named.as_mut()?.get_mut(name),
        }
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&&'static str, &mut Value) -> bool) {
        self.builtin.retain(|id, value| {
            let save = keep(id.name_ref(), value);
            if !save {
                self.presence.remove(*id);
            }
            save
        });
        if let Some(map) = &mut self.named {
            map.retain(keep);
            if map.is_empty() {
                self.named = None;
            }
        }
    }
    pub fn keys(&self) -> impl Iterator<Item = &&'static str> {
        self.iter().map(|(k, _)| k)
    }
    pub fn iter(&self) -> Properties<'_> {
        Properties {
            builtin: self.builtin.iter(),
            named: self.named.as_ref().map(|map| map.iter()),
        }
    }
    pub fn entries(&self) -> impl Iterator<Item = (StoredKey, &Value)> {
        self.builtin
            .iter()
            .map(|(&id, v)| (PropertyKey(Key::Builtin(id)), v))
            .chain(
                self.named
                    .iter()
                    .flat_map(|m| m.iter().map(|(&k, v)| (PropertyKey(Key::Custom(k)), v))),
            )
    }
    /// Both iterators use PropertyKey ordering (built-ins by ID, then custom
    /// names). Visit inserts, removals and matched keys without allocating.
    pub(crate) fn all_pairs(
        &self,
        other: &Self,
        mut visit: impl FnMut(StoredKey, Option<&Value>, Option<&Value>) -> bool,
    ) -> bool {
        fn compare<K: Ord + Copy>(
            mut a: btree_map::Iter<'_, K, Value>,
            mut b: btree_map::Iter<'_, K, Value>,
            key: impl Fn(K) -> Key<'static>,
            visit: &mut impl FnMut(StoredKey, Option<&Value>, Option<&Value>) -> bool,
        ) -> bool {
            let (mut left, mut right) = (a.next(), b.next());
            loop {
                let keep_going = match (left, right) {
                    (Some((k, x)), Some((j, y))) if k == j => {
                        left = a.next();
                        right = b.next();
                        visit(PropertyKey(key(*k)), Some(x), Some(y))
                    }
                    (Some((k, x)), _) if right.is_none_or(|(j, _)| k < j) => {
                        left = a.next();
                        visit(PropertyKey(key(*k)), Some(x), None)
                    }
                    (_, Some((k, y))) => {
                        right = b.next();
                        visit(PropertyKey(key(*k)), None, Some(y))
                    }
                    _ => return true,
                };
                if !keep_going {
                    return false;
                }
            }
        }

        // The common path compares compact IDs only. Both domains are
        // already sorted, and every intrinsic ID precedes every custom key.
        if !compare(
            self.builtin.iter(),
            other.builtin.iter(),
            Key::Builtin,
            &mut visit,
        ) {
            return false;
        }
        if self.named.is_none() && other.named.is_none() {
            return true;
        }
        compare(
            self.named
                .as_deref()
                .map(BTreeMap::iter)
                .unwrap_or_default(),
            other
                .named
                .as_deref()
                .map(BTreeMap::iter)
                .unwrap_or_default(),
            Key::Custom,
            &mut visit,
        )
    }

    pub(crate) fn has_named(&self, name: &str) -> bool {
        self.named
            .as_ref()
            .is_some_and(|map| map.contains_key(name))
    }

    pub fn has_anchors(&self) -> bool {
        self.presence.anchors != 0
    }
    pub fn has_transform(&self) -> bool {
        self.presence.transforms != 0
    }

    /// Local layout also excludes host-supplied transform extensions. Only
    /// those names require a scan. Intrinsic transforms have a presence bit.
    #[doc(hidden)]
    pub fn has_transform_inputs(&self) -> bool {
        self.has_transform()
            || self
                .named
                .as_ref()
                .is_some_and(|custom| custom.keys().any(|name| name.starts_with("transform-")))
    }
}

/// Delay insertion and accounting until the caller supplies a value.
pub struct PropertyEntry<'a> {
    properties: &'a mut NodeProperties,
    key: StoredKey,
}
impl<'a> PropertyEntry<'a> {
    pub fn or_insert(self, value: Value) -> &'a mut Value {
        self.or_insert_with(|| value)
    }
    pub fn or_insert_with(self, make: impl FnOnce() -> Value) -> &'a mut Value {
        let properties = self.properties;
        match self.key.0 {
            Key::Builtin(id) => properties.builtin.entry(id).or_insert_with(|| {
                let value = make();
                properties.presence.add(id);
                value
            }),
            Key::Custom(name) => {
                if properties.named.is_none() {
                    let value = make();
                    return properties
                        .named
                        .get_or_insert_with(Default::default)
                        .entry(name)
                        .or_insert(value);
                }
                let named = properties.named.get_or_insert_with(Default::default);
                named.entry(name).or_insert_with(make)
            }
        }
    }
}
impl<K: Into<StoredKey>> FromIterator<(K, Value)> for NodeProperties {
    fn from_iter<T: IntoIterator<Item = (K, Value)>>(values: T) -> Self {
        let mut props = Self::default();
        props.extend(values);
        props
    }
}
impl<K: Into<StoredKey>> Extend<(K, Value)> for NodeProperties {
    fn extend<T: IntoIterator<Item = (K, Value)>>(&mut self, values: T) {
        for (key, value) in values {
            self.insert(key, value);
        }
    }
}
impl<'a> Index<&'a str> for NodeProperties {
    type Output = Value;
    fn index(&self, key: &'a str) -> &Value {
        self.get(key)
            .unwrap_or_else(|| panic!("missing property {key}"))
    }
}
impl Index<PropertyId> for NodeProperties {
    type Output = Value;
    fn index(&self, key: PropertyId) -> &Value {
        &self.builtin[&key]
    }
}
pub struct Properties<'a> {
    builtin: btree_map::Iter<'a, PropertyId, Value>,
    named: Option<btree_map::Iter<'a, &'static str, Value>>,
}
impl<'a> Iterator for Properties<'a> {
    type Item = (&'a &'static str, &'a Value);
    fn next(&mut self) -> Option<Self::Item> {
        self.builtin
            .next()
            .map(|(k, v)| (k.name_ref(), v))
            .or_else(|| self.named.as_mut()?.next())
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.builtin.len() + self.named.as_ref().map_or(0, ExactSizeIterator::len);
        (n, Some(n))
    }
}
impl<'a> IntoIterator for &'a NodeProperties {
    type Item = (&'a &'static str, &'a Value);
    type IntoIter = Properties<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ItemKind, Length, Node};

    #[test]
    fn typed_and_named_lookups_share_a_single_copy_on_write_value() {
        let mut node = Node::new(ItemKind::Rectangle, None);
        node.properties
            .insert(PropertyId::WIDTH, Value::Length(Length(42.)));
        node.properties.insert("user-width", Value::Int(3));
        let snapshot = node.clone();
        let previous = node.properties.insert("width", Value::Length(Length(84.)));
        assert_eq!(previous, Some(Value::Length(Length(42.))));
        assert_eq!(node.properties.len(), 2);
        assert_eq!(node.length(PropertyId::WIDTH), Some(84.));
        assert_eq!(snapshot.length("width"), Some(42.));
        assert_eq!(node.int(&String::from("user-width")), Some(3));
        assert!(PropertyId::parse("user-width").is_none());
        assert_eq!(
            node.properties.remove(PropertyId::WIDTH),
            Some(Value::Length(Length(84.)))
        );
        assert!(node.properties.get("width").is_none());
        assert_eq!(
            snapshot.properties[PropertyId::WIDTH],
            Value::Length(Length(42.))
        );
    }

    #[test]
    fn all_mutation_paths_update_presence_and_custom_keys() {
        let mut properties: NodeProperties = [
            ("anchor-left", Value::Int(1)),
            ("transform", Value::Int(2)),
            ("anchor-right", Value::Int(3)),
        ]
        .into_iter()
        .collect();
        properties
            .entry("anchor-right")
            .or_insert_with(|| panic!("replaced existing value"));
        properties
            .entry(PropertyId::TRANSFORM_SCALE)
            .or_insert(Value::Float(1.));
        properties.insert("anchor-right", Value::Int(5));
        properties.extend([("custom-b", Value::Int(6)), ("custom-a", Value::Int(7))]);
        assert_eq!(properties.len(), 6);
        assert_eq!(
            properties.get(String::from("custom-b").as_str()),
            Some(&Value::Int(6))
        );
        let saved = properties.clone();
        properties.remove("anchor-left");
        properties.remove(PropertyId::TRANSFORM);
        assert!(properties.has_anchors() && properties.has_transform());
        properties.retain(|name, _| name.starts_with("custom"));
        assert!(!properties.has_anchors() && !properties.has_transform());
        assert!(saved.has_anchors() && saved.has_transform());
        assert_eq!(properties.iter().count(), 2);
        assert_eq!(
            saved
                .entries()
                .map(|(k, v)| (k, v.clone()))
                .collect::<NodeProperties>(),
            saved
        );
        properties.remove("custom-a");
        properties.remove("custom-b");
        assert_eq!(properties, NodeProperties::default());
    }

    #[test]
    fn pair_comparisons_preserve_key_order_and_stop_at_the_first_miss() {
        let mut a = NodeProperties::default();
        let mut b = NodeProperties::default();
        a.insert("x", Value::Int(1));
        a.insert("other-b", Value::Int(3));
        a.insert("other-a", Value::Int(4));
        b.insert(PropertyId::X, Value::Int(2));
        b.insert(PropertyId::Y, Value::Int(3));
        b.insert("other-b", Value::Int(5));
        b.insert("other-c", Value::Int(6));
        let mut keys = Vec::new();
        assert!(a.all_pairs(&b, |k, x, y| {
            keys.push((k.name(), x.is_some(), y.is_some()));
            true
        }));
        assert_eq!(
            keys,
            [
                ("x", true, true),
                ("y", false, true),
                ("other-a", true, false),
                ("other-b", true, true),
                ("other-c", false, true)
            ]
        );
        for (left, right) in [(&a, &b), (&b, &a)] {
            let mut calls = 0;
            assert!(!left.all_pairs(right, |key, _, _| {
                calls += 1;
                key.id().is_some()
            }));
            assert_eq!(calls, 3);
            let mut calls = 0;
            assert!(!left.all_pairs(right, |_, _, _| {
                calls += 1;
                false
            }));
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn local_layout_recognizes_both_intrinsic_and_host_transform_keys() {
        let mut properties = NodeProperties::default();
        properties.insert("application-label", true.into());
        assert!(!properties.has_transform_inputs());
        properties.insert("transform-local-pivot", false.into());
        assert!(properties.has_transform_inputs());
        assert!(!properties.has_transform());
        properties.insert(PropertyId::TRANSFORM_SCALE, 1.25.into());
        properties.remove("transform-local-pivot");
        assert!(properties.has_transform_inputs());
        properties.remove(PropertyId::TRANSFORM_SCALE);
        assert!(!properties.has_transform_inputs());
    }

    #[test]
    fn fast_presence_checks_cover_only_anchor_targets_and_transforms() {
        for id in PropertyId::public() {
            let name = id.name();
            let mut properties = NodeProperties::default();
            properties.insert(id, Value::Bool(false));
            assert_eq!(
                properties.has_anchors(),
                matches!(
                    name,
                    "anchor-fill"
                        | "anchor-center-in"
                        | "anchor-left"
                        | "anchor-right"
                        | "anchor-top"
                        | "anchor-bottom"
                        | "anchor-baseline"
                        | "anchor-horizontal-center"
                        | "anchor-vertical-center"
                ),
                "{name}"
            );
            assert_eq!(
                properties.has_transform(),
                name == "transform" || name.starts_with("transform-"),
                "{name}"
            );
            assert_eq!(properties.get(id), properties.get(name));
        }
    }
}
