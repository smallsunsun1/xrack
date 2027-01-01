//! Scene properties are keyed by the same intrinsic IDs used by lowering.
//! A custom item's own keys keep their names and never enter a global interner.
mod blocks;
mod families;
mod field;
mod iter;
mod slots;
#[cfg(test)]
mod tests;
mod write;

use crate::{ItemKind, PropertyId, PropertyRef, PropertyValue};
// The generator controls the complete list of public property blocks.
pub use blocks::*;
use families::ItemProperties;
pub use field::{BrushRef, ChoicesRef, FieldValue, ImageRef, IntoField, ModelRef, SceneField};
pub use slots::{Dimension, Geometry, SurfacePaint, TextContent};
use std::rc::Rc;
pub use write::{InputField, ItemMismatch, ItemSchema, PropertyError, PropertyWriter};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key<Name> {
    Builtin(PropertyId),
    Custom(Name),
}

/// Converting an ID never performs a string lookup. At textual boundaries
/// always canonicalize, so a name and its ID cannot create two entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PropertyKey<'a>(Key<&'a str>);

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

// Code generated from less frequent property names uses one static
// resolution per call site. This preserves process-local ID assignment.
#[doc(hidden)]
#[macro_export]
macro_rules! scene_key {
    ($name:literal) => {{
        static KEY: ::std::sync::OnceLock<$crate::PropertyKey<'static>> =
            ::std::sync::OnceLock::new();
        $crate::PropertyKey::resolve(&KEY, $name)
    }};
}

impl PropertyKey<'static> {
    #[doc(hidden)]
    pub fn resolve(cell: &'static std::sync::OnceLock<Self>, name: &'static str) -> Self {
        *cell.get_or_init(|| Self::from(name))
    }
}

// Generated keys are always static. Dynamic names borrow the caller's
// buffer for lookup and take ownership only when a write actually commits.
type StaticKey = PropertyKey<'static>;

/// The key retained by a pending edit or an asynchronous paint worker.
/// Built-in keys contain just an ID. Extension names are never interned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedPropertyKey(Key<std::sync::Arc<str>>);

impl OwnedPropertyKey {
    pub fn borrowed(&self) -> PropertyKey<'_> {
        match &self.0 {
            Key::Builtin(id) => PropertyKey::from(*id),
            Key::Custom(name) => PropertyKey(Key::Custom(name)),
        }
    }
    pub fn name(&self) -> &str {
        self.borrowed().name()
    }
}

impl PropertyKey<'_> {
    pub fn owned(self) -> OwnedPropertyKey {
        OwnedPropertyKey(match self.0 {
            Key::Builtin(id) => Key::Builtin(id),
            Key::Custom(name) => Key::Custom(std::sync::Arc::from(name)),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Presence {
    anchors: u16,
    transforms: u16,
    // The sparse list may contain several IDs for a bit. Only a miss is
    // authoritative. Fits in the header's padding on 64-bit hosts.
    intrinsic: u32,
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
        self.intrinsic |= id.presence_bit();
        if let Some(n) = self.counter(id) {
            *n += 1;
        }
    }
    fn remove(&mut self, id: PropertyId, remaining: &[Entry]) {
        if let Some(n) = self.counter(id) {
            *n -= 1;
        }
        // Removing a colliding ID must not hide the surviving field.
        let bit = id.presence_bit();
        if !remaining
            .iter()
            .any(|e| e.key().id().is_some_and(|id| id.presence_bit() == bit))
        {
            self.intrinsic &= !bit;
        }
    }
}

/// Each input has one physical location. Intrinsic fields common to most
/// nodes and the active descriptor detach independently. Less common inputs
/// and extension names share a compact sorted array allocated on demand.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeProperties {
    common: Option<Rc<CommonProperties>>,
    item: ItemProperties,
    sparse: Option<Rc<Sparse>>,
}

/// A reusable literal group is prepared for one concrete scene receiver.
/// Keeping that tag here avoids adding another kind field to every node.
#[derive(Clone, Debug)]
#[doc(hidden)]
pub struct PreparedInputs {
    pub(in crate::node) kind: ItemKind,
    pub(in crate::node) properties: NodeProperties,
}
impl std::ops::Deref for PreparedInputs {
    type Target = NodeProperties;
    fn deref(&self) -> &NodeProperties {
        &self.properties
    }
}

use crate::value::StoredInput as Entry;

/// Short-lived location in one snapshot. It is valid through its COW
/// detachment and expires on the next write. Never store it in a plan.
#[derive(Clone, Copy)]
pub(in crate::node) enum Location<S = Result<usize, usize>> {
    Common(u32),
    Item(u32),
    Sparse(S),
}

/// The first extension uses the same allocation as the COW header. More
/// keys upgrade that slot to a sorted vector, without an inline Vec per node.
#[derive(Clone, Debug, PartialEq)]
struct Sparse {
    presence: Presence,
    entries: SparseEntries,
}

#[derive(Clone, Debug, PartialEq)]
enum SparseEntries {
    One(Entry),
    Many(Vec<Entry>),
}

impl Sparse {
    fn first(key: &OwnedPropertyKey, value: PropertyValue) -> Self {
        let mut presence = Presence::default();
        if let Some(id) = key.borrowed().id() {
            presence.add(id)
        }
        Self {
            presence,
            entries: SparseEntries::One(Entry::new(key, value)),
        }
    }

    fn entries(&self) -> &[Entry] {
        match &self.entries {
            SparseEntries::One(entry) => std::slice::from_ref(entry),
            SparseEntries::Many(entries) => entries,
        }
    }

    #[inline]
    fn lookup(&self, key: PropertyKey<'_>) -> Option<&Entry> {
        let entries = self.entries();
        if let Some(id) = key.id() {
            if self.presence.intrinsic & id.presence_bit() == 0 {
                return None;
            }
        } else if !matches!(entries.last(), Some(Entry::Extension(_))) {
            // Built-in keys sort before user names.
            return None;
        }
        if entries.len() <= 4 {
            return entries.iter().find(|entry| entry.key() == key);
        }
        entries.get(self.find(key).ok()?)
    }

    fn find(&self, key: PropertyKey<'_>) -> Result<usize, usize> {
        self.entries()
            .binary_search_by(|entry| entry.key().cmp(&key))
    }

    fn insert(
        &mut self,
        key: &OwnedPropertyKey,
        position: Result<usize, usize>,
        value: PropertyValue,
    ) -> Option<PropertyValue> {
        let at = match position {
            Ok(i) => {
                let entry = match &mut self.entries {
                    SparseEntries::One(entry) => entry,
                    SparseEntries::Many(entries) => &mut entries[i],
                };
                if let Entry::Extension(pair) = entry {
                    return Some(std::mem::replace(&mut Rc::make_mut(pair).1, value));
                }
                return Some(std::mem::replace(entry, Entry::new(key, value)).into_input());
            }
            Err(at) => at,
        };
        if let Some(id) = key.borrowed().id() {
            self.presence.add(id)
        }
        let next = Entry::new(key, value);
        match &mut self.entries {
            SparseEntries::One(first) => {
                let mut many = Vec::with_capacity(4);
                // The payload is already shared. Moving the entry releases
                // the temporary handle to its previous storage immediately.
                many.push(first.clone());
                many.insert(at, next);
                self.entries = SparseEntries::Many(many);
            }
            SparseEntries::Many(entries) => entries.insert(at, next),
        }
        None
    }

    fn remove(
        slot: &mut Option<Rc<Self>>,
        key: &OwnedPropertyKey,
        at: usize,
    ) -> Option<PropertyValue> {
        let old = slot.as_ref()?;
        if matches!(old.entries, SparseEntries::One(_)) {
            let data = Rc::unwrap_or_clone(slot.take()?);
            let SparseEntries::One(value) = data.entries else {
                return None;
            };
            return Some(value.into_input());
        }
        let owner = Rc::make_mut(slot.as_mut()?);
        let SparseEntries::Many(entries) = &mut owner.entries else {
            return None;
        };
        let old = entries.remove(at).into_input();
        if let Some(id) = key.borrowed().id() {
            owner.presence.remove(id, entries);
        }
        if entries.len() == 1
            && let Some(last) = entries.pop()
        {
            owner.entries = SparseEntries::One(last)
        }
        Some(old)
    }
}

impl NodeProperties {
    pub(in crate::node) fn for_kind(kind: ItemKind) -> Self {
        Self {
            item: ItemProperties::new(kind),
            common: None,
            sparse: None,
        }
    }

    pub(in crate::node) fn change_kind(&mut self, old: ItemKind, new: ItemKind) {
        let mut target = Self::for_kind(new);
        for (key, value) in self.entries() {
            let Some(id) = key.id() else { continue };
            let (Some(source), Some(dest)) = (
                old.declaration().property_by_id(id),
                new.declaration().property_by_id(id),
            ) else {
                continue;
            };
            if source.ty() == dest.ty()
                && source.rule == dest.rule
                && source.plan == dest.plan
                && source.is_visual_binding()
                && dest.is_visual_binding()
            {
                if target.exchange(key, Some(value.to_input())).is_err() {
                    PropertyError::invalid(new, key).report();
                }
            }
        }
        *self = target;
    }

    #[inline]
    pub fn common(&self) -> &CommonProperties {
        self.common.as_deref().unwrap_or(CommonProperties::DEFAULT)
    }
    /// The fill is the only item-specific input. Unknown extensions and
    /// decorations always require full paint eligibility checks.
    #[inline]
    pub fn simple_fill(&self) -> Option<&SurfacePaint> {
        let rect = self.rectangle()?;
        if self.sparse.is_some() || rect.style().mask() != 0 {
            return None;
        }
        rect.background.as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.common.is_none() && self.item.mask() == 0 && self.sparse.is_none()
    }

    pub fn len(&self) -> usize {
        (self.common().mask().count_ones() + self.item.mask().count_ones()) as usize
            + self.sparse_entries().len()
    }

    fn sparse_entries(&self) -> &[Entry] {
        self.sparse.as_ref().map_or(&[], |s| s.entries())
    }

    // Reads need just a matching entry. Only writes need the sorted
    // insertion point when a sparse field is absent. Keep the selector
    // inline so constant keys can skip impossible blocks in layout loops.
    #[inline(always)]
    fn select<S>(&self, key: PropertyKey<'_>, sparse: impl FnOnce() -> S) -> Location<S> {
        if let Some(id) = key.id() {
            if let Some(slot) = CommonProperties::slot(id) {
                return Location::Common(slot);
            }
            if let Some(slot) = self.item.slot(id) {
                return Location::Item(slot);
            }
        }
        Location::Sparse(sparse())
    }

    #[inline]
    pub(in crate::node) fn locate(&self, key: PropertyKey<'_>) -> Location {
        self.select(key, || {
            self.sparse.as_deref().map_or(Err(0), |s| s.find(key))
        })
    }

    #[inline(always)]
    fn lookup(&self, key: PropertyKey<'_>) -> Location<Option<&Entry>> {
        self.select(key, || self.sparse.as_deref()?.lookup(key))
    }

    #[inline]
    pub(in crate::node) fn at(&self, location: Location) -> Option<PropertyRef<'_>> {
        match location {
            Location::Common(slot) => self.common.as_deref()?.get(slot),
            Location::Item(slot) => self.item.get(slot),
            Location::Sparse(position) => Some(self.sparse_entries().get(position.ok()?)?.read()),
        }
    }

    #[inline]
    pub(in crate::node) fn write_name(
        &self,
        location: Location,
        key: PropertyKey<'_>,
    ) -> OwnedPropertyKey {
        if let Some(id) = key.id() {
            return OwnedPropertyKey(Key::Builtin(id));
        }
        if let Location::Sparse(Ok(at)) = location
            && let Some(Entry::Extension(pair)) = self.sparse_entries().get(at)
        {
            return pair.0.clone();
        }
        key.owned()
    }

    pub(in crate::node) fn owned_at(
        &self,
        location: Location,
        key: PropertyKey<'_>,
    ) -> Option<PropertyValue> {
        if let Location::Sparse(index) = location {
            return self
                .sparse_entries()
                .get(index.ok()?)
                .map(|entry| entry.clone().into_input());
        }
        if key.id() == Some(PropertyId::MODEL)
            && let Some(choice) = self.combo_box()
        {
            return choice.model.clone().map(PropertyValue::Choice);
        }
        self.at(location).map(PropertyRef::to_input)
    }

    #[inline]
    pub fn get<'a>(&self, key: impl Into<PropertyKey<'a>>) -> Option<PropertyRef<'_>> {
        match self.lookup(key.into()) {
            Location::Common(slot) => self.common.as_deref()?.get(slot),
            Location::Item(slot) => self.item.get(slot),
            Location::Sparse(entry) => Some(entry?.read()),
        }
    }

    /// Check first, before detaching either the node or its field group.
    #[inline]
    pub(in crate::node) fn accepts(&self, location: Location, value: &PropertyValue) -> bool {
        match location {
            Location::Common(slot) => CommonProperties::accepts(slot, value),
            Location::Item(slot) => self.item.accepts(slot, value),
            Location::Sparse(_) => !matches!(value, PropertyValue::Choice(_)),
        }
    }

    #[inline]
    pub fn contains_key<'a>(&self, key: impl Into<PropertyKey<'a>>) -> bool {
        match self.lookup(key.into()) {
            Location::Common(slot) => self.common().mask() & (1 << slot) != 0,
            Location::Item(slot) => self.item.mask() & (1 << slot) != 0,
            Location::Sparse(entry) => entry.is_some(),
        }
    }

    #[inline]
    pub(in crate::node) fn exchange(
        &mut self,
        key: PropertyKey<'_>,
        next: Option<PropertyValue>,
    ) -> Result<Option<PropertyValue>, PropertyValue> {
        self.exchange_at(self.locate(key), &key.owned(), next)
    }

    pub(in crate::node) fn exchange_at(
        &mut self,
        location: Location,
        key: &OwnedPropertyKey,
        next: Option<PropertyValue>,
    ) -> Result<Option<PropertyValue>, PropertyValue> {
        let position = match location {
            Location::Common(slot) => return blocks::swap(&mut self.common, slot, next),
            Location::Item(slot) => {
                let Some(id) = key.borrowed().id() else {
                    return Ok(None);
                };
                return self.item.replace(id, slot, next);
            }
            Location::Sparse(position) => position,
        };
        let Some(value) = next else {
            return Ok(position
                .ok()
                .and_then(|i| Sparse::remove(&mut self.sparse, key, i)));
        };
        if let Some(fields) = &mut self.sparse {
            return Ok(Rc::make_mut(fields).insert(key, position, value));
        }
        self.sparse = Some(Rc::new(Sparse::first(key, value)));
        Ok(None)
    }

    pub(crate) fn has_named(&self, name: &str) -> bool {
        self.sparse
            .as_deref()
            .is_some_and(|s| s.lookup(PropertyKey(Key::Custom(name))).is_some())
    }
    pub fn has_anchors(&self) -> bool {
        self.sparse
            .as_ref()
            .is_some_and(|s| s.presence.anchors != 0)
    }
    pub fn has_transform(&self) -> bool {
        self.sparse
            .as_ref()
            .is_some_and(|s| s.presence.transforms != 0)
    }

    #[doc(hidden)]
    pub fn has_transform_inputs(&self) -> bool {
        self.has_transform()
            || self
                .sparse_entries()
                .iter()
                .rev()
                .map(Entry::key)
                .take_while(|k| k.id().is_none())
                .any(|k| k.name().starts_with("transform-"))
    }
}
