//! A single typed declaration drives both scene and checkpoint registration.
//! The name is persisted. Rust types and callbacks never cross the file boundary.
use crate::modules::ComponentDomain;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};
use xrack_ecs::{Component, ComponentData, EditError, Entity, Reflect, Registry, World};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    Start,
    Restore,
    Upgrade,
    Spawn,
}

pub struct MigrationContext<'a> {
    pub registry: &'a Registry,
    pub original: Option<&'a ComponentData>,
    pub current: Option<&'a ComponentData>,
    pub previous: &'a World,
    pub actor: Entity,
    pub same_ground: bool,
}
impl MigrationContext<'_> {
    pub fn unchanged(&self, name: &str) -> bool {
        let old = self.original.and_then(|d| d.get(name));
        let new = self.current.and_then(|d| d.get(name));
        if old == new {
            return true;
        }
        if old.is_none() || new.is_none() || self.registry.version(name).is_none_or(|v| v <= 1) {
            return false;
        }
        // Compare through the same decoder when a field was renamed.
        match (
            self.registry.inspect_fields(name, old, None),
            self.registry.inspect_fields(name, new, None),
        ) {
            (Ok(a), Ok(b)) => a.stored == b.stored,
            _ => false,
        }
    }
    pub fn present(&self, name: &str) -> bool {
        self.current.is_some_and(|d| d.contains_key(name))
    }
}

type Attach = Arc<dyn Fn(&mut World, Entity, Activation) -> io::Result<()> + Send + Sync>;
type Retire = Arc<dyn Fn(&World, Entity) + Send + Sync>;
#[derive(Clone)]
struct Probe {
    name: String,
    value: Arc<dyn Fn(&World, Entity) -> Option<i64> + Send + Sync>,
}
type Observe = Arc<dyn Fn(&World, Entity, &mut dyn FnMut(u64)) + Send + Sync>;
type Register =
    fn(&mut Registry, &str, usize, Option<xrack_ecs::ComponentMigration>) -> Result<(), EditError>;

#[derive(Clone)]
pub struct Declaration {
    pub name: &'static str,
    pub version: usize,
    pub domain: Option<ComponentDomain>,
    pub requires: &'static [&'static str],
    pub checkpoint_only: bool,
    depends: &'static [&'static str],
    condition: fn(&MigrationContext<'_>) -> bool,
    register: Register,
    migrate: Option<xrack_ecs::ComponentMigration>,
    activate: Option<Attach>,
    observe: Option<Observe>,
    probes: Vec<Probe>,
    retire: Option<Retire>,
}

pub struct Definition<T>(Declaration, std::marker::PhantomData<T>);
pub fn authored<T: Component + Reflect + Default + Clone>(name: &'static str) -> Definition<T> {
    Definition(
        Declaration {
            name,
            version: 1,
            domain: None,
            requires: &[],
            checkpoint_only: false,
            depends: &[],
            condition: |_| true,
            migrate: None,
            register: |r, n, v, migration| match migration {
                Some(migrate) => r.register_migrating::<T>(n, v, migrate),
                None => r.register_versioned::<T>(n, v),
            },
            activate: None,
            observe: None,
            probes: vec![],
            retire: None,
        },
        std::marker::PhantomData,
    )
}
/// A derived component travels with checkpoints, never with a prototype.
/// Explicitly choose the authored inputs that must survive a migration.
pub fn state<T: Component + Reflect + Default + Clone>(
    name: &'static str,
    depends: &'static [&'static str],
) -> Definition<T> {
    let mut spec = authored(name);
    spec.0.checkpoint_only = true;
    spec.0.depends = depends;
    spec
}
impl<T: Component> Definition<T> {
    pub fn version(mut self, v: usize) -> Self {
        self.0.version = v;
        self
    }
    pub fn migrate(mut self, migrate: xrack_ecs::ComponentMigration) -> Self {
        self.0.migrate = Some(migrate);
        self
    }
    pub fn domain(mut self, d: ComponentDomain) -> Self {
        self.0.domain = Some(d);
        self
    }
    pub fn requires(mut self, names: &'static [&'static str]) -> Self {
        self.0.requires = names;
        self
    }
    pub fn retains_if_unchanged(mut self, names: &'static [&'static str]) -> Self {
        self.0.depends = names;
        self
    }
    pub fn retain_when(mut self, check: fn(&MigrationContext<'_>) -> bool) -> Self {
        self.0.condition = check;
        self
    }
    /// Validate a staged value without touching its ECS change revision.
    pub fn check(mut self, f: fn(&T) -> io::Result<()>) -> Self {
        let previous = self.0.activate.take();
        self.0.activate = Some(Arc::new(move |w, e, phase| {
            if let Some(prev) = &previous {
                prev(w, e, phase)?;
            }
            if let Some(value) = w.get::<T>(e) {
                f(value)?;
            }
            Ok(())
        }));
        self
    }
    /// Seed derived state once. A restored value always wins.
    pub fn initialize_from<S: Component>(mut self, make: fn(&S) -> T) -> Self {
        let previous = self.0.activate.take();
        self.0.activate = Some(Arc::new(move |w, e, phase| {
            if !w.has::<T>(e)
                && let Some(source) = w.get::<S>(e)
            {
                let state = make(source);
                w.insert(e, state)
                    .map_err(|_| io::Error::other("Could not initialize component state"))?;
            }
            if let Some(prev) = &previous {
                prev(w, e, phase)?;
            }
            Ok(())
        }));
        self
    }
    /// Observe a committed pool retirement, after link checks and before drop.
    pub fn on_retire(mut self, f: fn(&T)) -> Self {
        self.0.retire = Some(Arc::new(move |w, e| {
            if let Some(value) = w.get::<T>(e) {
                f(value);
            }
        }));
        self
    }
    /// Called on the staged actor before it becomes visible to scripts.
    pub fn on_activate(mut self, f: fn(&mut T, Activation) -> io::Result<()>) -> Self {
        let previous = self.0.activate.take();
        self.0.activate = Some(Arc::new(move |w, e, phase| {
            if let Some(prev) = &previous {
                prev(w, e, phase)?;
            }
            if let Some(value) = w.get_mut::<T>(e) {
                f(value, phase)?;
            }
            Ok(())
        }));
        self
    }
    /// Observe only simulation values. Entity handles are process-local.
    pub fn observe(mut self, f: fn(&T, &mut dyn FnMut(u64))) -> Self {
        self.0.observe = Some(Arc::new(move |w, e, emit| {
            if let Some(value) = w.get::<T>(e) {
                f(value, emit);
            }
        }));
        self
    }
    /// Include a stable integer in the gameplay fingerprint and name it in
    /// first-difference reports. Use deterministic values, never ECS handles.
    pub fn replay_field(mut self, field: &'static str, read: fn(&T) -> i64) -> Self {
        self.0.probes.push(Probe {
            name: format!("{}.{field}", self.0.name),
            value: Arc::new(move |w, e| w.get::<T>(e).map(read)),
        });
        self
    }
    pub fn build(self) -> Declaration {
        self.0
    }
}

#[derive(Default, Clone)]
pub struct ComponentPlan {
    definitions: BTreeMap<&'static str, Declaration>,
    activations: Vec<Attach>,
    observers: Vec<Observe>,
    probes: Vec<Probe>,
    retirement: Vec<Retire>,
}
impl ComponentPlan {
    pub fn definitions(&self) -> impl Iterator<Item = &Declaration> {
        self.definitions.values()
    }
    pub(crate) fn extend(
        &mut self,
        registry: &mut Registry,
        definitions: Vec<Declaration>,
    ) -> io::Result<()> {
        if definitions.is_empty() {
            return Ok(());
        }
        let mut names = BTreeSet::new();
        let mut staged = registry.clone();
        for d in &definitions {
            let mut keys = BTreeSet::new();
            for probe in &d.probes {
                if !valid_probe(&probe.name) || !keys.insert(&probe.name) {
                    return Err(io::Error::other(format!(
                        "Invalid or duplicate replay field {}",
                        probe.name
                    )));
                }
            }
            if !names.insert(d.name)
                || self.definitions.contains_key(d.name)
                || staged.version(d.name).is_some()
            {
                return Err(io::Error::other(format!(
                    "Duplicate game component {}",
                    d.name
                )));
            }
            if !d.checkpoint_only {
                (d.register)(&mut staged, d.name, d.version, d.migrate)
                    .map_err(io::Error::other)?;
            }
        }
        let mut checkpoint = self.checkpoint_registry(&staged)?;
        for d in &definitions {
            for key in d.depends {
                if staged.version(key).is_none() {
                    return Err(io::Error::other(format!(
                        "Unknown migration dependency {} for {}",
                        key, d.name
                    )));
                }
            }
            if d.checkpoint_only {
                if !d.requires.is_empty() || d.domain.is_some() {
                    return Err(io::Error::other("Checkpoint state cannot be authored"));
                }
                (d.register)(&mut checkpoint, d.name, d.version, d.migrate)
                    .map_err(io::Error::other)?;
            } else {
                for dep in d.requires {
                    staged.require(d.name, dep).map_err(io::Error::other)?;
                }
            }
        }
        for d in definitions {
            self.activations.extend(d.activate.iter().cloned());
            self.retirement.extend(d.retire.iter().cloned());
            self.probes.extend(d.probes.iter().cloned());
            self.observers.extend(d.observe.iter().cloned());
            self.definitions.insert(d.name, d);
        }
        *registry = staged;
        Ok(())
    }

    pub fn checkpoint_registry(&self, scene: &Registry) -> io::Result<Registry> {
        let mut r = scene.clone();
        for d in self.definitions().filter(|d| d.checkpoint_only) {
            (d.register)(&mut r, d.name, d.version, d.migrate).map_err(io::Error::other)?;
        }
        Ok(r)
    }
    pub fn retain(&self, key: &str, ctx: &MigrationContext<'_>) -> bool {
        let Some(d) = self.definitions.get(key) else {
            return ctx.present(key) && ctx.unchanged(key);
        };
        (d.checkpoint_only || ctx.present(key) && ctx.unchanged(key))
            && d.depends.iter().all(|n| ctx.unchanged(n))
            && (d.condition)(ctx)
    }
    pub fn activate(&self, world: &mut World, actor: Entity, phase: Activation) -> io::Result<()> {
        for attach in &self.activations {
            attach(world, actor, phase)?;
        }
        Ok(())
    }
    pub fn retire(&self, world: &World, e: Entity) {
        for detach in self.retirement.iter().rev() {
            detach(world, e);
        }
    }
    pub fn observe(&self, world: &World, actor: Entity, emit: &mut dyn FnMut(u64)) {
        for sample in &self.observers {
            sample(world, actor, emit);
        }
        self.replay_fields(world, actor, &mut |name, v| {
            for byte in name.bytes() {
                emit(u64::from(byte));
            }
            emit(v as u64);
        });
    }
    pub(crate) fn replay_fields(
        &self,
        world: &World,
        actor: Entity,
        emit: &mut dyn FnMut(&str, i64),
    ) {
        for probe in &self.probes {
            if let Some(value) = (probe.value)(world, actor) {
                emit(&probe.name, value);
            }
        }
    }
}

pub(crate) fn valid_probe(name: &str) -> bool {
    name.len() <= 128
        && name.contains('.')
        && name.split('.').all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|v| v.is_ascii_alphanumeric() || v == b'_' || v == b'-')
        })
}

pub fn standard() -> Vec<Declaration> {
    use crate::{
        activity::InputActions,
        animation::{AnimationLayers, Animator, BlendSpace},
        physics::{Area2D, RayCast2D},
    };
    use ComponentDomain::*;
    vec![
        authored::<Animator>("Animator").domain(Animation).build(),
        authored::<AnimationLayers>("AnimationLayers")
            .domain(Animation)
            .requires(&["Animator"])
            .build(),
        authored::<BlendSpace>("BlendSpace")
            .domain(Animation)
            .requires(&["Animator"])
            .build(),
        authored::<Area2D>("Area2D").domain(Physics).build(),
        authored::<RayCast2D>("RayCast2D").domain(Physics).build(),
        authored::<InputActions>("InputActions")
            .domain(Input)
            .build(),
    ]
}
