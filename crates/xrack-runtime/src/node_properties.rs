//! Scene properties are keyed by the same intrinsic IDs used by lowering.
//! A custom item's own keys keep their names and never enter a global interner.
use super::{PropertyId, Value};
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
    fn as_name(&self) -> &&'a str {
        match &self.0 {
            Key::Builtin(id) => id.name_ref(),
            Key::Custom(name) => name,
        }
    }
}

type StoredKey = PropertyKey<'static>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeProperties(BTreeMap<StoredKey, Value>);

impl NodeProperties {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
    pub fn get<'a>(&self, key: impl Into<PropertyKey<'a>>) -> Option<&Value> {
        match key.into().0 {
            Key::Builtin(id) => self.0.get(&PropertyKey::from(id)),
            // The custom tail is small and the caller may borrow a dynamic string.
            Key::Custom(name) => self
                .0
                .range(PropertyKey(Key::Custom(""))..)
                .find_map(|(key, value)| (key.name() == name).then_some(value)),
        }
    }
    #[inline]
    pub fn contains_key<'a>(&self, key: impl Into<PropertyKey<'a>>) -> bool {
        self.get(key).is_some()
    }
    pub fn insert(&mut self, key: impl Into<StoredKey>, value: Value) -> Option<Value> {
        self.0.insert(key.into(), value)
    }
    pub fn entry(&mut self, key: impl Into<StoredKey>) -> btree_map::Entry<'_, StoredKey, Value> {
        self.0.entry(key.into())
    }
    pub fn remove(&mut self, key: impl Into<StoredKey>) -> Option<Value> {
        self.0.remove(&key.into())
    }
    pub fn get_mut(&mut self, key: impl Into<StoredKey>) -> Option<&mut Value> {
        self.0.get_mut(&key.into())
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&&'static str, &mut Value) -> bool) {
        self.0.retain(|k, v| keep(k.as_name(), v))
    }
    pub fn keys(&self) -> impl Iterator<Item = &&'static str> {
        self.0.keys().map(PropertyKey::as_name)
    }
    pub fn iter(&self) -> Properties<'_> {
        Properties(self.0.iter())
    }
    pub fn entries(&self) -> impl Iterator<Item = (StoredKey, &Value)> {
        self.0.iter().map(|(&k, v)| (k, v))
    }
    pub fn has_anchors(&self) -> bool {
        self.0
            .range(
                PropertyKey::from(PropertyId::ANCHOR_FILL)
                    ..=PropertyKey::from(PropertyId::ANCHOR_VERTICAL_CENTER),
            )
            .next()
            .is_some()
    }
    pub fn has_transform(&self) -> bool {
        self.0
            .range(
                PropertyKey::from(PropertyId::TRANSFORM)
                    ..=PropertyKey::from(PropertyId::TRANSFORM_SCALE_Y),
            )
            .next()
            .is_some()
    }
}
impl<K: Into<StoredKey>> FromIterator<(K, Value)> for NodeProperties {
    fn from_iter<T: IntoIterator<Item = (K, Value)>>(values: T) -> Self {
        Self(
            values
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
        )
    }
}
impl<K: Into<StoredKey>> Extend<(K, Value)> for NodeProperties {
    fn extend<T: IntoIterator<Item = (K, Value)>>(&mut self, values: T) {
        self.0
            .extend(values.into_iter().map(|(key, v)| (key.into(), v)));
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
        &self.0[&PropertyKey::from(key)]
    }
}
pub struct Properties<'a>(btree_map::Iter<'a, StoredKey, Value>);
impl<'a> Iterator for Properties<'a> {
    type Item = (&'a &'static str, &'a Value);
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(key, value)| (key.as_name(), value))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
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
