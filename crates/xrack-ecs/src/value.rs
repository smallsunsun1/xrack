//! Reflected values are independent from ECS membership. Only the root
//! type registered in a World needs to implement Component.
use crate::reflect::{EditError, FieldKind, Fields, Property, PropertyValue};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    pub key: &'static str,
    pub label: &'static str,
}

/// A logical reference. Only the application may resolve it to a host asset.
#[derive(Default, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetRef(String);
impl AssetRef {
    pub fn new(key: &str) -> Result<Self, EditError> {
        if !key.is_empty()
            && (key.len() > 256
                || key.trim().is_empty()
                || key.chars().any(char::is_control)
                || key.contains([':', '\\'])
                || key.split('/').any(|s| matches!(s, "" | "." | "..")))
        {
            return Err(EditError::InvalidValue);
        }
        Ok(Self(key.to_owned()))
    }
    pub fn key(&self) -> Option<&str> {
        (!self.0.is_empty()).then_some(&self.0)
    }
}
impl fmt::Display for AssetRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl PropertyValue for AssetRef {
    const KIND: FieldKind = FieldKind::Asset;
    fn parse_field(text: &str) -> Result<Self, EditError> {
        Self::new(text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListEdit {
    Insert(usize),
    Remove(usize),
    Move { from: usize, to: usize },
}
pub const MAX_LIST_ITEMS: usize = 64;
pub trait Reflect: Sized {
    // The derive explicitly opts into the standard ordered decoder. Handwritten
    // implementations may validate the entire record in from_fields.
    #[doc(hidden)]
    const USES_FIELD_DECODER: bool = false;
    const KIND: FieldKind = FieldKind::Group;
    const PROPERTIES: &'static [Property] = &[];
    fn read_field(&self, name: &str) -> Option<String>;
    fn write_field(&mut self, name: &str, value: &str) -> Result<(), EditError>;
    fn adjusted_field(&self, _name: &str, _direction: i32) -> Result<String, EditError> {
        Err(EditError::InvalidValue)
    }
    fn edit_list(&mut self, _name: &str, _edit: ListEdit) -> Result<(), EditError> {
        Err(EditError::UnknownField)
    }
    fn visit(
        &self,
        path: &str,
        property: Property,
        visitor: &mut dyn FnMut(&str, Property, String),
    ) {
        if Self::PROPERTIES.is_empty() {
            if let Some(text) = self.read_field("") {
                visitor(path, property, text);
            }
        } else {
            for &p in Self::PROPERTIES {
                if let Some(text) = self.read_field(p.name) {
                    let key = if path.is_empty() {
                        p.name.to_owned()
                    } else {
                        format!("{path}.{}", p.name)
                    };
                    visitor(
                        &key,
                        Property {
                            read_only: p.read_only || property.read_only,
                            ..p
                        },
                        text,
                    );
                }
            }
        }
    }
    /// Decode the fields of the current schema. Version handling is performed by Registry.
    fn from_fields(fields: &Fields) -> Result<Self, EditError>
    where
        Self: Default,
    {
        decode_properties(fields).map_err(|(_, error)| error)
    }
}

/// The stock field decoder preserves the path for editor diagnostics. Keep
/// the selector before enum payloads and the list length before its items.
pub(crate) fn decode_properties<T: Reflect + Default>(
    fields: &Fields,
) -> Result<T, (&str, EditError)> {
    let mut value = T::default();
    let selector = matches!(T::KIND, FieldKind::Choice(_));
    if selector && let Some(text) = fields.get("value") {
        value.write_field("", text).map_err(|e| ("value", e))?;
    }
    for (key, text) in fields {
        if selector && key == "value" {
            continue;
        }
        value
            .write_field(document_key::<T>(key), text)
            .map_err(|e| (key.as_str(), e))?;
    }
    Ok(value)
}
pub(crate) fn document_key<T: Reflect>(key: &str) -> &str {
    if key == "value" && T::KIND != FieldKind::Group {
        ""
    } else {
        key
    }
}
impl<T: PropertyValue> Reflect for T {
    const KIND: FieldKind = T::KIND;
    fn read_field(&self, name: &str) -> Option<String> {
        name.is_empty().then(|| self.to_string())
    }
    fn write_field(&mut self, name: &str, value: &str) -> Result<(), EditError> {
        if !name.is_empty() {
            return Err(EditError::UnknownField);
        }
        *self = T::parse_field(value)?;
        Ok(())
    }
    fn adjusted_field(&self, name: &str, direction: i32) -> Result<String, EditError> {
        if !name.is_empty() {
            return Err(EditError::UnknownField);
        }
        self.adjusted(direction).ok_or(EditError::InvalidValue)
    }
}

/// Split only canonical paths. No alternate spellings for a stored field.
#[doc(hidden)]
pub fn split_field(path: &str) -> Result<(&str, &str), EditError> {
    let n = path.find(['.', '[']).unwrap_or(path.len());
    if n == 0 {
        return Err(EditError::UnknownField);
    }
    let (key, suffix) = path.split_at(n);
    Ok((key, tail(suffix)?))
}
fn tail(s: &str) -> Result<&str, EditError> {
    if s.is_empty() || s.starts_with('[') {
        return Ok(s);
    }
    s.strip_prefix('.')
        .filter(|s| !s.is_empty() && !s.starts_with(['.', '[']))
        .ok_or(EditError::UnknownField)
}
fn index(path: &str) -> Result<(usize, &str), EditError> {
    let (key, rest) = path
        .strip_prefix('[')
        .and_then(|s| s.split_once(']'))
        .ok_or(EditError::UnknownField)?;
    if !key.bytes().all(|b| b.is_ascii_digit()) || (key.len() > 1 && key.starts_with('0')) {
        return Err(EditError::UnknownField);
    }
    let i = key.parse().map_err(|_| EditError::UnknownField)?;
    Ok((i, tail(rest)?))
}
#[doc(hidden)]
pub fn visit_child<T: Reflect>(
    value: &T,
    prefix: &str,
    mut field: Property,
    locked: bool,
    visitor: &mut dyn FnMut(&str, Property, String),
) {
    field.read_only |= locked;
    if prefix.is_empty() {
        value.visit(field.name, field, visitor);
    } else {
        value.visit(&format!("{prefix}.{}", field.name), field, visitor);
    }
}
fn visit_elements<T: Reflect>(
    items: &[T],
    name: &str,
    property: Property,
    visitor: &mut dyn FnMut(&str, Property, String),
) {
    let p = Property {
        kind: T::KIND,
        ty: std::any::type_name::<T>(),
        ..property
    };
    for (i, item) in items.iter().enumerate() {
        item.visit(&format!("{name}[{i}]"), p, visitor);
    }
}
fn element<'a, T>(items: &[T], name: &'a str) -> Result<(usize, &'a str), EditError> {
    let (i, key) = index(name)?;
    if i >= items.len() {
        return Err(EditError::IndexOutOfBounds);
    }
    Ok((i, key))
}
impl<T: Reflect, const N: usize> Reflect for [T; N] {
    const KIND: FieldKind = FieldKind::Array(N);
    fn read_field(&self, path: &str) -> Option<String> {
        let (i, key) = element(self, path).ok()?;
        self[i].read_field(key)
    }
    fn write_field(&mut self, path: &str, text: &str) -> Result<(), EditError> {
        let (i, key) = element(self, path)?;
        self[i].write_field(key, text)
    }
    fn adjusted_field(&self, path: &str, dir: i32) -> Result<String, EditError> {
        let (i, key) = element(self, path)?;
        self[i].adjusted_field(key, dir)
    }
    fn edit_list(&mut self, path: &str, op: ListEdit) -> Result<(), EditError> {
        let (i, key) = element(self, path)?;
        self[i].edit_list(key, op)
    }
    fn visit(&self, path: &str, p: Property, v: &mut dyn FnMut(&str, Property, String)) {
        visit_elements(self, path, p, v);
    }
}
/// Used by Reflect derives with a per-field `max_items` budget. The override
/// applies only to the outer vector, including during schema decoding.
#[doc(hidden)]
pub fn write_list_field<T: Reflect + Default>(
    items: &mut Vec<T>,
    path: &str,
    text: &str,
    limit: usize,
) -> Result<(), EditError> {
    if path == "len" {
        let n = text.parse::<usize>().map_err(|_| EditError::InvalidValue)?;
        if n > limit {
            return Err(EditError::CollectionLimit);
        }
        items.resize_with(n, T::default);
        return Ok(());
    }
    let (i, key) = element(items, path)?;
    items[i].write_field(key, text)
}

#[doc(hidden)]
pub fn edit_list<T: Reflect + Default>(
    items: &mut Vec<T>,
    path: &str,
    op: ListEdit,
    limit: usize,
) -> Result<(), EditError> {
    if !path.is_empty() {
        let (i, key) = element(items, path)?;
        return items[i].edit_list(key, op);
    }
    match op {
        ListEdit::Insert(_) if items.len() >= limit => {
            return Err(EditError::CollectionLimit);
        }
        ListEdit::Insert(i) if i <= items.len() => items.insert(i, T::default()),
        ListEdit::Remove(i) if i < items.len() => {
            items.remove(i);
        }
        ListEdit::Move { from, to } if from < items.len() && to < items.len() => {
            let item = items.remove(from);
            items.insert(to, item);
        }
        _ => return Err(EditError::IndexOutOfBounds),
    }
    Ok(())
}

impl<T: Reflect + Default> Reflect for Vec<T> {
    const KIND: FieldKind = FieldKind::List;
    fn read_field(&self, path: &str) -> Option<String> {
        if path == "len" {
            return Some(self.len().to_string());
        }
        let (i, key) = element(self, path).ok()?;
        self[i].read_field(key)
    }
    fn write_field(&mut self, path: &str, text: &str) -> Result<(), EditError> {
        write_list_field(self, path, text, MAX_LIST_ITEMS)
    }
    fn adjusted_field(&self, path: &str, dir: i32) -> Result<String, EditError> {
        if path == "len" {
            return self.len().adjusted(dir).ok_or(EditError::InvalidValue);
        }
        let (i, key) = element(self, path)?;
        self[i].adjusted_field(key, dir)
    }
    fn edit_list(&mut self, path: &str, op: ListEdit) -> Result<(), EditError> {
        edit_list(self, path, op, MAX_LIST_ITEMS)
    }
    fn visit(&self, path: &str, p: Property, v: &mut dyn FnMut(&str, Property, String)) {
        let count = Property {
            kind: FieldKind::Length,
            ty: "usize",
            step: 1,
            min: Some("0"),
            max: p.max.or(Some("64")),
            ..p
        };
        v(&format!("{path}.len"), count, self.len().to_string());
        visit_elements(self, path, Property { max: None, ..p }, v);
    }
}

/// Stable authored identity. A reference is resolved in a specific scene,
/// never interpreted as an allocator slot or a process-local Entity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityRef(u32);
impl EntityRef {
    pub const fn new(id: u32) -> Self {
        Self(id)
    }
    pub fn id(self) -> Option<u32> {
        (self.0 != 0).then_some(self.0)
    }
}
impl fmt::Display for EntityRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl PropertyValue for EntityRef {
    const KIND: FieldKind = FieldKind::Entity;
    fn parse_field(text: &str) -> Result<Self, EditError> {
        let id = text.parse::<u32>().map_err(|_| EditError::InvalidValue)?;
        if id.to_string() != text {
            return Err(EditError::InvalidValue);
        }
        Ok(Self(id))
    }
}

fn payload(path: &str) -> Result<&str, EditError> {
    let (key, tail) = split_field(path)?;
    if key != "value" {
        return Err(EditError::UnknownField);
    }
    Ok(tail)
}
impl<T: Reflect + Default> Reflect for Option<T> {
    const KIND: FieldKind = FieldKind::Optional;
    fn read_field(&self, path: &str) -> Option<String> {
        if path.is_empty() {
            return Some(self.is_some().to_string());
        }
        self.as_ref()?.read_field(payload(path).ok()?)
    }
    fn write_field(&mut self, path: &str, text: &str) -> Result<(), EditError> {
        if path.is_empty() {
            match text {
                "true" => {
                    self.get_or_insert_with(T::default);
                }
                "false" => *self = None,
                _ => return Err(EditError::InvalidValue),
            }
            Ok(())
        } else {
            self.as_mut()
                .ok_or(EditError::UnknownField)?
                .write_field(payload(path)?, text)
        }
    }
    fn adjusted_field(&self, path: &str, direction: i32) -> Result<String, EditError> {
        if path.is_empty() {
            return Ok(self.is_none().to_string());
        }
        self.as_ref()
            .ok_or(EditError::UnknownField)?
            .adjusted_field(payload(path)?, direction)
    }
    fn edit_list(&mut self, path: &str, edit: ListEdit) -> Result<(), EditError> {
        self.as_mut()
            .ok_or(EditError::UnknownField)?
            .edit_list(payload(path)?, edit)
    }
    fn visit(
        &self,
        path: &str,
        property: Property,
        visitor: &mut dyn FnMut(&str, Property, String),
    ) {
        visitor(path, property, self.is_some().to_string());
        if let Some(item) = self {
            let p = Property {
                name: "value",
                kind: T::KIND,
                ty: std::any::type_name::<T>(),
                ..property
            };
            visit_child(item, path, p, property.read_only, visitor);
        }
    }
}

#[doc(hidden)]
pub fn variant_tail<'a>(path: &'a str, variant: &str) -> Result<&'a str, EditError> {
    if variant.is_empty() {
        return Ok(path);
    }
    path.strip_prefix(variant)
        .and_then(|s| s.strip_prefix('.'))
        .ok_or(EditError::UnknownField)
}
#[doc(hidden)]
pub fn variant_path(prefix: &str, variant: &str) -> String {
    if prefix.is_empty() {
        variant.into()
    } else {
        format!("{prefix}.{variant}")
    }
}
