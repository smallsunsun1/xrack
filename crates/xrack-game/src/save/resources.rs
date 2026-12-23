//! Explicit, typed module resources shared by play, save, reload and fork.
//! Persistent names are independent of Rust type names and module build versions.
use super::{SceneSave, invalid};
use crate::GameModule;
use std::{
    any::TypeId,
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::{ComponentData, Fields, Inspection, Reflect, Resource, World};

const PREFIX: &str = "module/";
type Apply = Box<dyn FnOnce(&mut World)>;
/// Convert a previous on-disk schema to the current reflected fields.
/// Reject versions or values that cannot be migrated without loss.
pub type ResourceMigration = fn(u32, &Fields) -> io::Result<Fields>;

#[derive(Clone)]
struct Binding {
    ty: TypeId,
    version: u32,
    capture: fn(&World) -> io::Result<Fields>,
    decode: fn(&Fields) -> io::Result<Apply>,
    migrate: Option<ResourceMigration>,
}

pub(super) fn record<T: Resource + Reflect + Default>(world: &World) -> io::Result<Fields> {
    let value = world
        .resource::<T>()
        .ok_or_else(|| invalid("resource absent"))?;
    let fields = Inspection::collect(value).stored;
    T::from_fields(&fields).map_err(io::Error::other)?;
    Ok(fields)
}

fn decode<T: Resource + Reflect + Default>(fields: &Fields) -> io::Result<Apply> {
    let value = T::from_fields(fields).map_err(io::Error::other)?;
    Ok(Box::new(move |world| {
        world.insert_resource(value);
    }))
}

/// Registration scope passed to a trusted game module.
pub struct ModuleResources<'a> {
    module: &'static str,
    schema: &'a mut ResourceSchema,
}
impl ModuleResources<'_> {
    /// A missing key in an older checkpoint retains the plugin's initial value.
    pub fn register<T: Resource + Reflect + Default>(
        &mut self,
        name: &str,
        version: u32,
    ) -> io::Result<()> {
        self.add::<T>(name, version, None)
    }
    pub fn register_migrating<T: Resource + Reflect + Default>(
        &mut self,
        name: &str,
        version: u32,
        migrate: ResourceMigration,
    ) -> io::Result<()> {
        self.add::<T>(name, version, Some(migrate))
    }
    fn add<T: Resource + Reflect + Default>(
        &mut self,
        name: &str,
        version: u32,
        migrate: Option<ResourceMigration>,
    ) -> io::Result<()> {
        if !valid(name) || version == 0 {
            return Err(invalid("invalid module resource name or version"));
        }
        let key = format!("{PREFIX}{}/{name}", self.module);
        let ty = TypeId::of::<T>();
        if self.schema.entries.contains_key(&key)
            || self.schema.entries.values().any(|r| r.ty == ty)
        {
            return Err(io::Error::other(format!(
                "Duplicate persistent resource: {key}"
            )));
        }
        self.schema.entries.insert(
            key,
            Binding {
                ty,
                version,
                capture: record::<T>,
                decode: decode::<T>,
                migrate,
            },
        );
        Ok(())
    }
}
fn valid(name: &str) -> bool {
    (1..=96).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Compiled-in resource declarations. No manifest or save can select a Rust type.
#[derive(Clone, Default)]
pub struct ResourceSchema {
    entries: BTreeMap<String, Binding>,
}
impl ResourceSchema {
    pub fn register<M: GameModule>(&mut self) -> io::Result<()> {
        if !valid(M::ID) {
            return Err(invalid("invalid module ID"));
        }
        let mut next = self.clone();
        M::save_resources(&mut ModuleResources {
            module: M::ID,
            schema: &mut next,
        })?;
        *self = next;
        Ok(())
    }
    pub fn declarations(&self) -> impl Iterator<Item = (&str, u32)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.version))
    }
    pub fn migrations(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter_map(|(key, entry)| entry.migrate.map(|_| key.as_str()))
    }
    pub fn contains<T: Resource>(&self) -> bool {
        self.entries.values().any(|r| r.ty == TypeId::of::<T>())
    }

    pub fn capture(&self, world: &World) -> io::Result<ComponentData> {
        self.entries
            .iter()
            .map(|(key, binding)| {
                let fields = (binding.capture)(world)
                    .map_err(|e| io::Error::other(format!("{key}: {e}")))?;
                Ok((format!("{key}@{}", binding.version), fields))
            })
            .collect()
    }
    /// Decode the complete batch before writing any resource. Only the module
    /// namespace belongs to this schema. Other records belong to the host.
    pub fn restore(&self, world: &mut World, records: &ComponentData) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        let mut staged = Vec::new();
        for (wire, fields) in records.iter().filter(|(k, _)| k.starts_with(PREFIX)) {
            let (key, suffix) = wire
                .rsplit_once('@')
                .ok_or_else(|| invalid("missing resource version"))?;
            let Some(version) = suffix
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0 && n.to_string() == suffix)
            else {
                return Err(invalid("invalid resource version"));
            };
            let binding = self
                .entries
                .get(key)
                .ok_or_else(|| io::Error::other(format!("Unknown persistent resource: {wire}")))?;
            if !seen.insert(key) {
                return Err(io::Error::other(format!("Duplicate saved resource: {key}")));
            }
            let migrated;
            let fields = if version == binding.version {
                fields
            } else if version < binding.version
                && let Some(convert) = binding.migrate
            {
                migrated = convert(version, fields)
                    .map_err(|e| io::Error::other(format!("Cannot migrate {wire}: {e}")))?;
                &migrated
            } else {
                return Err(io::Error::other(format!(
                    "Unsupported resource {wire}, expected version {}",
                    binding.version
                )));
            };
            staged.push(
                (binding.decode)(fields)
                    .map_err(|e| io::Error::other(format!("Cannot restore {wire}: {e}")))?,
            );
        }
        for apply in staged {
            apply(world);
        }
        Ok(())
    }
}
impl SceneSave {
    pub fn capture_registered(&mut self, world: &World, schema: &ResourceSchema) -> io::Result<()> {
        let records = schema.capture(world)?;
        if records.keys().any(|key| self.resources.contains_key(key)) {
            return Err(invalid("duplicate saved resource"));
        }
        self.resources.extend(records);
        Ok(())
    }
}
