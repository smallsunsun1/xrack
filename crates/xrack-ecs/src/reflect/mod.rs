//! Opt-in, checked component editing for tools, scene documents and plugins.
mod calls;
use super::{Commands, Component, Entity, ListEdit, Reflect, Variant, World};
use crate::value::document_key;
pub use calls::{ArgumentList, CallResult, Callable, Parameter, Receiver, Scalar, ScalarType};
use std::{any::TypeId, borrow::Cow, collections::BTreeMap, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Number,
    Toggle,
    Optional,
    Entity,
    Text,
    Choice(&'static [Variant]),
    Asset,
    Group,
    Array(usize),
    List,
    Length,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Property {
    pub name: &'static str,
    pub ty: &'static str,
    pub label: &'static str,
    pub kind: FieldKind,
    pub step: i32,
    pub read_only: bool,
    pub min: Option<&'static str>,
    pub max: Option<&'static str>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditError {
    UnknownComponent,
    DuplicateComponent,
    UnknownField,
    ReadOnly,
    InvalidValue,
    MissingComponent,
    InvalidEntity,
    IndexOutOfBounds,
    CollectionLimit,
    InvalidVersion,
    FutureVersion,
    DependencyCycle,
    RequiredComponent,
    MissingDependency,
}
impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "component edit failed: {self:?}")
    }
}
impl std::error::Error for EditError {}

/// The authored location of a rejected component. Do not include the raw
/// property value in diagnostics because fields can contain scripts or data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentValidationError {
    pub component: String,
    pub field: Option<String>,
    pub reason: EditError,
}
impl fmt::Display for ComponentValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.component)?;
        if let Some(field) = &self.field {
            write!(f, ".{field}")?;
        }
        write!(f, " ({:?})", self.reason)
    }
}
impl std::error::Error for ComponentValidationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.reason)
    }
}

/// String is the stable boundary used by text fields and authored scenes.
/// Implementations choose parsing and validation for domain-specific types.
pub trait PropertyValue: Sized + fmt::Display {
    const KIND: FieldKind = FieldKind::Text;
    fn adjusted(&self, _amount: i32) -> Option<String> {
        None
    }
    fn parse_field(text: &str) -> Result<Self, EditError>;
}
macro_rules! scalar {
    ($($t:ty),*) => {$(
        impl PropertyValue for $t {
            const KIND:FieldKind=FieldKind::Number;
            fn adjusted(&self,amount:i32)->Option<String>{
                let n=(*self as i128).checked_add(i128::from(amount))?;
                Some(Self::try_from(n).ok()?.to_string())
            }
            fn parse_field(text:&str)->Result<Self,EditError>{
                text.parse().map_err(|_|EditError::InvalidValue)
            }
        }
    )*}
}
scalar!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);
impl PropertyValue for bool {
    const KIND: FieldKind = FieldKind::Toggle;
    fn parse_field(text: &str) -> Result<Self, EditError> {
        text.parse().map_err(|_| EditError::InvalidValue)
    }
    fn adjusted(&self, _: i32) -> Option<String> {
        Some((!*self).to_string())
    }
}
impl PropertyValue for String {
    fn parse_field(text: &str) -> Result<Self, EditError> {
        Ok(text.into())
    }
}
macro_rules! float {
    ($t:ty) => {
        impl PropertyValue for $t {
            const KIND: FieldKind = FieldKind::Number;
            fn adjusted(&self, amount: i32) -> Option<String> {
                Some((*self + amount as Self).to_string())
            }
            fn parse_field(text: &str) -> Result<Self, EditError> {
                text.parse::<Self>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or(EditError::InvalidValue)
            }
        }
    };
}
float!(f32);
float!(f64);

pub type Fields = BTreeMap<String, String>;
pub type ComponentData = BTreeMap<String, Fields>;
#[derive(Debug, Clone, Copy)]
pub enum FieldEdit<'a> {
    Set(&'a str, &'a str),
    Adjust(&'a str, i32),
    List(&'a str, ListEdit),
}
/// The values shown in an inspector and the subset persisted to a document.
pub struct Inspection {
    paths: Vec<String>,
    pub values: Vec<(Property, String)>,
    pub stored: Fields,
}
impl Inspection {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Property, &str)> {
        self.paths
            .iter()
            .zip(&self.values)
            .map(|(path, (p, v))| (path.as_str(), p, v.as_str()))
    }
    pub fn path(&self, index: usize) -> Option<&str> {
        self.paths.get(index).map(String::as_str)
    }
    pub fn collect<T: Reflect>(value: &T) -> Self {
        let mut fields = Self {
            values: Vec::new(),
            paths: Vec::new(),
            stored: Fields::new(),
        };
        let root = Property {
            name: "value",
            label: "value",
            ty: std::any::type_name::<T>(),
            kind: T::KIND,
            read_only: false,
            min: None,
            max: None,
            step: 1,
        };
        value.visit("", root, &mut |path, property, text| {
            let path = if path.is_empty() { "value" } else { path };
            if !property.read_only {
                fields.stored.insert(path.into(), text.clone());
            }
            fields.paths.push(path.into());
            fields.values.push((property, text));
        });
        fields
    }
}
const VERSION: &str = "$version";
fn edit_value<T: Reflect>(value: &mut T, edits: &[FieldEdit<'_>]) -> Result<(), EditError> {
    for &edit in edits {
        match edit {
            FieldEdit::Set(key, text) => value.write_field(document_key::<T>(key), text)?,
            FieldEdit::Adjust(key, direction) => {
                let key = document_key::<T>(key);
                let text = value.adjusted_field(key, direction)?;
                value.write_field(key, &text)?;
            }
            FieldEdit::List(key, op) => value.edit_list(key, op)?,
        }
    }
    Ok(())
}
/// Convert the fields of an older component directly to the registered version.
/// The registry handles the version tag. Migration must be deterministic and pure.
pub type ComponentMigration = fn(usize, &Fields) -> Result<Fields, EditError>;
type Validate = fn(&Fields) -> Result<(), (Option<String>, EditError)>;
type Inspect = fn(Option<&Fields>, &[FieldEdit<'_>]) -> Result<Inspection, EditError>;
type Patch = fn(&World, Entity, &[FieldEdit<'_>], &mut Commands) -> Result<(), EditError>;
#[derive(Clone)]
struct Entry {
    requires: Vec<String>,
    live: fn(&World, Entity) -> Option<Inspection>,
    version: usize,
    migration: Option<ComponentMigration>,
    capture: fn(&World, Entity) -> Option<Fields>,
    inspect: Inspect,
    validate: Validate,
    ty: TypeId,
    present: fn(&World, Entity) -> bool,
    revision: fn(&World, Entity) -> Option<crate::Revision>,
    receiver: calls::Make,
    properties: &'static [Property],
    read: fn(&World, Entity, &str) -> Option<String>,
    patch: Patch,
    stage: fn(Entity, &Fields, &mut Commands) -> Result<(), EditError>,
    remove: fn(&mut World, Entity) -> bool,
}
impl Entry {
    // Version one can omit its tag. Never call a migration on a future version.
    fn prepare<'a>(&self, input: &'a Fields) -> Result<Cow<'a, Fields>, EditError> {
        let version = match input.get(VERSION) {
            None => 1,
            Some(tag) => tag
                .parse::<usize>()
                .ok()
                .filter(|v| *v > 0 && v.to_string() == *tag)
                .ok_or(EditError::InvalidVersion)?,
        };
        if version > self.version {
            return Err(EditError::FutureVersion);
        }
        let data = if input.contains_key(VERSION) {
            let mut fields = input.clone();
            fields.remove(VERSION);
            Cow::Owned(fields)
        } else {
            Cow::Borrowed(input)
        };
        if version == self.version {
            return Ok(data);
        }
        let upgrade = self.migration.ok_or(EditError::InvalidVersion)?;
        let next = upgrade(version, &data)?;
        if next.contains_key(VERSION) {
            return Err(EditError::InvalidVersion);
        }
        Ok(Cow::Owned(next))
    }
    fn stamp(&self, fields: &mut Fields) {
        if self.version > 1 {
            fields.insert(VERSION.into(), self.version.to_string());
        }
    }
}
/// Explicit stable names, with per-component opt-in and no pointer offsets.
#[derive(Default, Clone)]
pub struct Registry(BTreeMap<String, Entry>, BTreeMap<String, Callable>);
impl Registry {
    pub fn register<T: Component + Reflect + Default + Clone>(
        &mut self,
        name: impl Into<String>,
    ) -> Result<(), EditError> {
        self.register_versioned::<T>(name, 1)
    }
    pub fn register_versioned<T: Component + Reflect + Default + Clone>(
        &mut self,
        name: impl Into<String>,
        version: usize,
    ) -> Result<(), EditError> {
        self.register_schema::<T>(name.into(), version, None)
    }
    pub fn register_migrating<T: Component + Reflect + Default + Clone>(
        &mut self,
        name: impl Into<String>,
        version: usize,
        migrate: ComponentMigration,
    ) -> Result<(), EditError> {
        self.register_schema::<T>(name.into(), version, Some(migrate))
    }
    pub fn accepts_version(&self, name: &str, version: usize) -> bool {
        self.0.get(name).is_some_and(|entry| {
            version == entry.version
                || (version > 0 && version < entry.version && entry.migration.is_some())
        })
    }
    fn register_schema<T: Component + Reflect + Default + Clone>(
        &mut self,
        name: String,
        version: usize,
        migration: Option<ComponentMigration>,
    ) -> Result<(), EditError> {
        if version == 0 || version > u32::MAX as usize {
            return Err(EditError::InvalidVersion);
        }
        if name.trim().is_empty() {
            return Err(EditError::InvalidValue);
        }
        if self.0.contains_key(&name) || self.0.values().any(|e| e.ty == TypeId::of::<T>()) {
            return Err(EditError::DuplicateComponent);
        }
        self.0.insert(
            name,
            Entry {
                requires: Vec::new(),
                live: |world, id| Some(Inspection::collect(world.get::<T>(id)?)),
                version,
                migration,
                capture: |world, id| Some(Inspection::collect(world.get::<T>(id)?).stored),
                ty: TypeId::of::<T>(),
                present: World::has::<T>,
                revision: World::row_revision::<T>,
                receiver: calls::receiver::<T>,
                // Validate once without constructing inspector rows. A custom
                // decoder owns the whole record, so never replay its setters
                // after failure in an attempt to identify a single key.
                validate: |fields| {
                    if T::USES_FIELD_DECODER {
                        crate::value::decode_properties::<T>(fields)
                            .map(drop)
                            .map_err(|(key, reason)| (Some(key.to_owned()), reason))
                    } else {
                        T::from_fields(fields).map(drop).map_err(|e| (None, e))
                    }
                },
                inspect: |fields, edit| {
                    let mut value = fields.map(T::from_fields).transpose()?.unwrap_or_default();
                    edit_value(&mut value, edit)?;
                    Ok(Inspection::collect(&value))
                },
                properties: T::PROPERTIES,
                read: |w, id, field| w.get::<T>(id)?.read_field(document_key::<T>(field)),
                patch: |w, id, edits, out| {
                    let mut item = w.get::<T>(id).ok_or(EditError::MissingComponent)?.clone();
                    if edits.is_empty() {
                        return Ok(());
                    }
                    edit_value(&mut item, edits)?;
                    out.insert(id, item);
                    Ok(())
                },
                stage: |id, fields, out| {
                    let item = T::from_fields(fields)?;
                    out.insert(id, item);
                    Ok(())
                },
                remove: |w, id| w.remove::<T>(id).is_some(),
            },
        );
        Ok(())
    }
    /// Decode a single component without creating a temporary World. An edit
    /// returns a replacement record only after type and range checks succeed.
    pub fn inspect_fields(
        &self,
        name: &str,
        fields: Option<&Fields>,
        edit: Option<FieldEdit<'_>>,
    ) -> Result<Inspection, EditError> {
        self.edit_fields(name, fields, edit.as_slice())
    }
    /// Apply ordered edits to one temporary value, publishing only the final document.
    pub fn edit_fields(
        &self,
        name: &str,
        fields: Option<&Fields>,
        edits: &[FieldEdit<'_>],
    ) -> Result<Inspection, EditError> {
        let entry = self.0.get(name).ok_or(EditError::UnknownComponent)?;
        let prepared = fields.map(|f| entry.prepare(f)).transpose()?;
        let mut inspected = (entry.inspect)(prepared.as_deref(), edits)?;
        entry.stamp(&mut inspected.stored);
        Ok(inspected)
    }
    pub fn version(&self, name: &str) -> Option<usize> {
        self.0.get(name).map(|e| e.version)
    }
    /// Validate the registered portion of a snapshot without rewriting it.
    /// Hosts can carry opaque records owned by other modules.
    pub fn validate_data(&self, data: &ComponentData) -> Result<(), EditError> {
        self.validate_data_detailed(data).map_err(|e| e.reason)
    }

    /// Validate without materializing an inspector. Unknown components remain
    /// opaque. The first error follows the document's deterministic key order.
    pub fn validate_data_detailed(
        &self,
        data: &ComponentData,
    ) -> Result<(), ComponentValidationError> {
        for (name, fields) in data {
            let Some(entry) = self.0.get(name) else {
                continue;
            };
            let prepared = entry
                .prepare(fields)
                .map_err(|reason| ComponentValidationError {
                    component: name.clone(),
                    field: Some(VERSION.into()),
                    reason,
                })?;
            (entry.validate)(&prepared).map_err(|(field, reason)| ComponentValidationError {
                component: name.clone(),
                field,
                reason,
            })?;
        }
        Ok(())
    }
    /// Register requirements after both component types have been registered.
    pub fn require(&mut self, component: &str, dependency: &str) -> Result<(), EditError> {
        if !self.0.contains_key(component) || !self.0.contains_key(dependency) {
            return Err(EditError::UnknownComponent);
        }
        let mut todo = vec![dependency];
        let mut visited = std::collections::BTreeSet::new();
        while let Some(key) = todo.pop() {
            if key == component {
                return Err(EditError::DependencyCycle);
            }
            if visited.insert(key) {
                todo.extend(self.0[key].requires.iter().map(String::as_str));
            }
        }
        let dependencies = &mut self
            .0
            .get_mut(component)
            .ok_or(EditError::UnknownComponent)?
            .requires;
        if !dependencies.iter().any(|d| d == dependency) {
            dependencies.push(dependency.to_owned());
        }
        Ok(())
    }
    pub fn dependencies(&self, component: &str) -> Option<&[String]> {
        Some(&self.0.get(component)?.requires)
    }
    pub fn search(&self, query: &str) -> Vec<&str> {
        let query = query.trim().to_lowercase();
        self.0
            .iter()
            .filter(|(name, e)| {
                name.to_lowercase().contains(&query)
                    || e.properties.iter().any(|p| {
                        [p.label, p.name, p.ty]
                            .iter()
                            .any(|s| s.to_lowercase().contains(&query))
                    })
            })
            .map(|(name, _)| name.as_str())
            .collect()
    }
    /// Add missing requirements without resetting existing overrides.
    pub fn attach_data(&self, data: &mut ComponentData, component: &str) -> Result<(), EditError> {
        let mut pending = vec![component];
        let mut visited = std::collections::BTreeSet::new();
        let mut added = ComponentData::new();
        while let Some(key) = pending.pop() {
            if !visited.insert(key) {
                continue;
            }
            let entry = self.0.get(key).ok_or(EditError::UnknownComponent)?;
            pending.extend(entry.requires.iter().map(String::as_str));
            if !data.contains_key(key) {
                let defaults = self.inspect_fields(key, None, None)?.stored;
                self.inspect_fields(key, Some(&defaults), None)?;
                added.insert(key.to_owned(), defaults);
            }
        }
        data.extend(added);
        Ok(())
    }
    pub fn detach_data(
        &self,
        data: &mut ComponentData,
        component: &str,
    ) -> Result<bool, EditError> {
        if !self.0.contains_key(component) {
            return Err(EditError::UnknownComponent);
        }
        if self
            .0
            .iter()
            .any(|(n, e)| data.contains_key(n) && e.requires.iter().any(|key| key == component))
        {
            return Err(EditError::RequiredComponent);
        }
        Ok(data.remove(component).is_some())
    }
    pub fn attach(&self, w: &mut World, id: Entity, component: &str) -> Result<(), EditError> {
        if !w.contains(id) {
            return Err(EditError::InvalidEntity);
        }
        let present = w.inspect(id);
        let mut data = ComponentData::new();
        self.attach_data(&mut data, component)?;
        data.retain(|key, _| !present.iter().any(|p| p.id == self.0[key].ty));
        self.apply(w, id, &data)
    }
    /// Read the current ECS value, including runtime-only read-only fields.
    pub fn inspect_live(&self, w: &World, id: Entity, name: &str) -> Result<Inspection, EditError> {
        if !w.contains(id) {
            return Err(EditError::InvalidEntity);
        }
        let entry = self.0.get(name).ok_or(EditError::UnknownComponent)?;
        let mut result = (entry.live)(w, id).ok_or(EditError::MissingComponent)?;
        entry.stamp(&mut result.stored);
        Ok(result)
    }
    /// Clone one live component for validation before publishing through Commands.
    pub fn receiver(&self, w: &World, id: Entity, name: &str) -> Result<Receiver, EditError> {
        let entry = self.0.get(name).ok_or(EditError::UnknownComponent)?;
        (entry.receiver)(name, w, id)
    }
    /// Stable registered names of components present on this exact entity.
    /// Does not serialize field values or expose process-local TypeIds.
    pub fn attached_names(&self, world: &World, id: Entity) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(move |(_, entry)| (entry.present)(world, id))
            .map(|(name, _)| name.as_str())
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
    pub fn properties(&self, component: &str) -> Option<&'static [Property]> {
        Some(self.0.get(component)?.properties)
    }
    pub fn row_revision(&self, w: &World, id: Entity, component: &str) -> Option<crate::Revision> {
        (self.0.get(component)?.revision)(w, id)
    }
    pub fn read(&self, w: &World, id: Entity, component: &str, field: &str) -> Option<String> {
        (self.0.get(component)?.read)(w, id, field)
    }
    pub fn write(
        &self,
        w: &mut World,
        id: Entity,
        component: &str,
        field: &str,
        value: &str,
    ) -> Result<(), EditError> {
        self.patch(w, id, component, &[FieldEdit::Set(field, value)])
    }
    /// One checked component replacement. A failed edit leaves the live value,
    /// including private runtime state and its change cursor, untouched.
    pub fn patch(
        &self,
        w: &mut World,
        id: Entity,
        component: &str,
        edits: &[FieldEdit<'_>],
    ) -> Result<(), EditError> {
        let mut pending = Commands::default();
        self.stage_patch(w, id, component, edits, &mut pending)?;
        pending.apply(w);
        Ok(())
    }

    fn stage_patch(
        &self,
        w: &World,
        id: Entity,
        component: &str,
        edits: &[FieldEdit<'_>],
        pending: &mut Commands,
    ) -> Result<(), EditError> {
        if !w.contains(id) {
            return Err(EditError::InvalidEntity);
        }
        let entry = self.0.get(component).ok_or(EditError::UnknownComponent)?;
        (entry.patch)(w, id, edits, pending)
    }

    /// Apply ordered edits to existing components, across entities, as one batch.
    /// Each live value is cloned once so private and runtime-only state survives.
    /// No component or change revision is published if any edit is invalid.
    pub fn patch_batch<'a>(
        &self,
        w: &mut World,
        edits: impl IntoIterator<Item = (Entity, &'a str, FieldEdit<'a>)>,
    ) -> Result<(), EditError> {
        let mut groups = BTreeMap::new();
        for (id, component, edit) in edits {
            groups
                .entry((id, component))
                .or_insert_with(Vec::new)
                .push(edit);
        }
        let mut pending = Commands::default();
        for ((id, component), edits) in groups {
            self.stage_patch(w, id, component, &edits, &mut pending)?;
        }
        pending.apply(w);
        Ok(())
    }
    pub fn remove(&self, w: &mut World, id: Entity, component: &str) -> Result<bool, EditError> {
        if !w.contains(id) {
            return Err(EditError::InvalidEntity);
        }
        let present = w.inspect(id);
        if self.0.values().any(|e| {
            e.requires.iter().any(|k| k == component) && present.iter().any(|p| p.id == e.ty)
        }) {
            return Err(EditError::RequiredComponent);
        }
        Ok((self
            .0
            .get(component)
            .ok_or(EditError::UnknownComponent)?
            .remove)(w, id))
    }
    /// Decode all listed components from defaults. No partial edits on a bad field.
    pub fn apply(&self, w: &mut World, id: Entity, data: &ComponentData) -> Result<(), EditError> {
        self.apply_batch(w, [(id, data)])
    }
    /// Validate every replacement before publishing any column writes.
    pub fn apply_batch<'a>(
        &self,
        w: &mut World,
        changes: impl IntoIterator<Item = (Entity, &'a ComponentData)>,
    ) -> Result<(), EditError> {
        let mut out = Commands::default();
        let mut seen = std::collections::BTreeSet::new();
        for (id, data) in changes {
            if !seen.insert(id) {
                return Err(EditError::InvalidEntity);
            }
            if !w.contains(id) {
                return Err(EditError::InvalidEntity);
            }
            let present = w.inspect(id);
            for (name, fields) in data {
                let entry = self.0.get(name).ok_or(EditError::UnknownComponent)?;
                if entry.requires.iter().any(|key| {
                    !data.contains_key(key) && !present.iter().any(|p| p.id == self.0[key].ty)
                }) {
                    return Err(EditError::MissingDependency);
                }
                let prepared = entry.prepare(fields)?;
                (entry.stage)(id, &prepared, &mut out)?;
            }
        }
        out.apply(w);
        Ok(())
    }
    /// Validate the snapshot through the current decoders. Useful for save
    /// files after gameplay code has written values directly through Rust.
    pub fn capture_checked(&self, w: &World, id: Entity) -> Result<ComponentData, EditError> {
        if !w.contains(id) {
            return Err(EditError::InvalidEntity);
        }
        let snapshot = self.capture(w, id);
        self.validate_data(&snapshot)?;
        Ok(snapshot)
    }
    pub fn capture(&self, w: &World, id: Entity) -> ComponentData {
        self.0
            .iter()
            .filter_map(|(name, e)| {
                let mut fields = (e.capture)(w, id)?;
                e.stamp(&mut fields);
                Some((name.clone(), fields))
            })
            .collect()
    }
}
