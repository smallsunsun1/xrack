//! Typed registration shared by native games and authoring hosts.
//! Only Rust code selects factories. A scene can request a stable module ID.
use crate::{
    GameApp, GameHost, GameModule, GameSession, Plugin,
    map::{GeneratedObject, ObjectLayer, WorldMap},
    save::{ResourceSchema, SceneSave},
    scenes::{ModuleRequirement, SceneCatalog},
};
use std::{io, sync::Arc, time::Duration};
use xrack_ecs::Registry;

type Install<H> = Arc<dyn Fn(&mut GameApp<H>) -> io::Result<()> + Send + Sync>;
type Generate = fn(&str, &Registry) -> io::Result<Option<Vec<GeneratedObject>>>;

/// The registry, save bindings and factories are one installation plan.
/// A new world calls the factories again, never sharing mutable plugin instances.
pub struct GameModules<H = ()> {
    registry: Registry,
    components: crate::components::ComponentPlan,
    resources: ResourceSchema,
    requirements: Vec<ModuleRequirement>,
    install: Vec<Install<H>>,
    generate: Vec<Generate>,
}

impl<H> Clone for GameModules<H> {
    fn clone(&self) -> Self {
        Self {
            registry: self.registry.clone(),
            components: self.components.clone(),
            resources: self.resources.clone(),
            requirements: self.requirements.clone(),
            install: self.install.clone(),
            generate: self.generate.clone(),
        }
    }
}
impl<H: GameHost> GameModules<H> {
    pub fn new(registry: Registry) -> Self {
        Self {
            registry,
            components: Default::default(),
            resources: Default::default(),
            requirements: Vec::new(),
            install: Vec::new(),
            generate: Vec::new(),
        }
    }
    pub fn components(&self) -> &crate::components::ComponentPlan {
        &self.components
    }
    pub fn declare(&mut self, definitions: Vec<crate::components::Declaration>) -> io::Result<()> {
        self.components.extend(&mut self.registry, definitions)
    }
    pub fn checkpoint_registry(&self) -> io::Result<Registry> {
        self.components.checkpoint_registry(&self.registry)
    }
    pub fn registry(&self) -> &Registry {
        &self.registry
    }
    pub fn registry_mut(&mut self) -> &mut Registry {
        &mut self.registry
    }
    pub fn resources(&self) -> &ResourceSchema {
        &self.resources
    }
    pub fn requirements(&self) -> &[ModuleRequirement] {
        &self.requirements
    }
    pub fn with<M: GameModule>(self) -> io::Result<Self> {
        self.configured(M::default)
    }
    pub fn configured<M: GameModule>(
        mut self,
        make: impl Fn() -> M + Send + Sync + 'static,
    ) -> io::Result<Self> {
        crate::plugins::check_host::<M>()?;
        for &(id, version) in M::REQUIRES {
            if !self
                .requirements
                .iter()
                .any(|m| m.id == id && m.version == version)
            {
                return Err(io::Error::other(format!(
                    "Module {} needs {id} version {version} before installation",
                    M::ID
                )));
            }
        }
        self.requirements.push(ModuleRequirement {
            id: M::ID.to_owned(),
            version: M::VERSION,
        });
        SceneCatalog::default().set_modules(&self.requirements)?;
        self.declare(M::components())?;
        M::register(&mut self.registry).map_err(io::Error::other)?;
        self.checkpoint_registry()?;
        self.resources.register::<M>()?;
        self.generate.push(M::generate);
        Ok(self.plugin(make))
    }
    /// Runtime-only systems can take configuration without persisting a module ID.
    pub fn plugin<P: Plugin>(mut self, make: impl Fn() -> P + Send + Sync + 'static) -> Self {
        self.install.push(Arc::new(move |app| {
            app.add_plugin(make()).map_err(io::Error::other)?;
            Ok(())
        }));
        self
    }
    pub fn install(&self, app: &mut GameApp<H>) -> io::Result<()> {
        for install in &self.install {
            install(app)?;
        }
        Ok(())
    }
    pub fn declarations(&self, scene: &str) -> io::Result<Option<Vec<GeneratedObject>>> {
        let mut objects = None;
        for generate in &self.generate {
            if let Some(rows) = generate(scene, &self.registry)? {
                objects.get_or_insert_with(Vec::new).extend(rows);
            }
        }
        Ok(objects)
    }
}

/// Explicit engine systems. Minimal leaves scheduling entirely to the game.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Systems {
    #[default]
    Minimal,
    Planar,
    Gameplay,
}
/// All hosts install the same ordered gameplay systems. World-specific
/// controls run before combat and movement, native plugins before detection.
pub trait SystemHooks<H: GameHost> {
    fn controls(&mut self, _: &mut GameApp<H>) -> io::Result<()> {
        Ok(())
    }
    fn movement(&mut self, _: &mut GameApp<H>) -> io::Result<()> {
        Ok(())
    }
    fn before_detection(&mut self, _: &mut GameApp<H>) -> io::Result<()> {
        Ok(())
    }
}
impl<H: GameHost> SystemHooks<H> for () {}

impl Systems {
    pub fn install<H: GameHost>(self, app: &mut GameApp<H>) -> io::Result<()> {
        self.install_with(app, ())
    }
    pub fn install_with<H: GameHost>(
        self,
        app: &mut GameApp<H>,
        mut hooks: impl SystemHooks<H>,
    ) -> io::Result<()> {
        if self == Self::Minimal {
            return Ok(());
        }
        app.add_plugin(crate::activity::ActivityPlugin)
            .map_err(io::Error::other)?;
        hooks.controls(app)?;
        if self == Self::Gameplay {
            crate::combat::bind_skills(&mut app.world).map_err(|e| {
                io::Error::other(format!(
                    "SkillLink requires a unique placement with an independent Skill: {e:?}"
                ))
            })?;
            app.add_plugin(crate::combat::CombatPlugin)
                .map_err(io::Error::other)?;
            hooks.movement(app)?;
            app.add_plugin(crate::effects::FeedbackPlugin)
                .map_err(io::Error::other)?
                .add_plugin(crate::brain::BrainPlugin)
                .map_err(io::Error::other)?;
        }
        app.add_plugin(crate::animation::AnimatorPlugin)
            .map_err(io::Error::other)?;
        hooks.before_detection(app)?;
        app.add_plugin(crate::physics::AreaPlugin)
            .map_err(io::Error::other)?;
        Ok(())
    }
}

/// Application declaration used by standalone, headless and connected games.
#[derive(Clone)]
pub struct Game {
    standard: bool,
    domains: std::collections::BTreeMap<String, ComponentDomain>,
    id: String,
    step: Duration,
    systems: Systems,
    modules: GameModules,
    palette: std::collections::BTreeMap<String, Vec<String>>,
}
/// Explicit authoring metadata. A module can expose its own components in
/// the same inspector families without depending on an editor crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentDomain {
    Animation,
    Physics,
    Input,
}
pub struct RunningGame {
    pub app: GameApp,
    pub layer: ObjectLayer,
    pub map: WorldMap,
}
impl Game {
    pub fn new(id: impl Into<String>) -> io::Result<Self> {
        let id = id.into();
        if !crate::project::valid_id(&id) {
            return Err(io::Error::other("Expected a portable game ID"));
        }
        Ok(Self {
            id,
            step: Duration::from_micros(50_000),
            systems: Systems::Minimal,
            domains: Default::default(),
            standard: false,
            modules: GameModules::new(Registry::default()),
            palette: [("actor".into(), vec![])].into(),
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn modules(&self) -> &GameModules {
        &self.modules
    }
    pub fn registry_mut(&mut self) -> &mut Registry {
        self.modules.registry_mut()
    }
    pub fn domains(&self) -> &std::collections::BTreeMap<String, ComponentDomain> {
        &self.domains
    }
    pub fn component_domain(
        mut self,
        domain: ComponentDomain,
        components: &[&str],
    ) -> io::Result<Self> {
        for &name in components {
            if self.modules.registry().version(name).is_none()
                || self.domains.insert(name.into(), domain).is_some()
            {
                return Err(io::Error::other(format!(
                    "Unknown or duplicate component domain: {name}"
                )));
            }
        }
        Ok(self)
    }
    /// Opt into the built-in authoring set. The application chooses its
    /// scheduler preset independently of the types it wants to serialize.
    pub fn standard_components(mut self) -> io::Result<Self> {
        self.standard = true;
        self.modules.declare(crate::components::standard())?;
        self.collect_domains()?;
        Ok(self)
    }
    fn collect_domains(&mut self) -> io::Result<()> {
        for d in self.modules.components().definitions() {
            if let Some(domain) = d.domain {
                if self
                    .domains
                    .insert(d.name.into(), domain)
                    .is_some_and(|old| old != domain)
                {
                    return Err(io::Error::other("Conflicting component domain"));
                }
            }
        }
        Ok(())
    }
    pub fn has_standard_components(&self) -> bool {
        self.standard
    }
    pub fn fixed_step(&self) -> Duration {
        self.step
    }
    /// Define a creation tool in Rust. Component dependencies are expanded
    /// by the same registry used to edit existing objects.
    pub fn archetype(mut self, kind: &str, components: &[&str]) -> io::Result<Self> {
        if !crate::project::valid_id(kind)
            || self.palette.contains_key(kind)
            || self.palette.len() >= 256
        {
            return Err(io::Error::other("Invalid or duplicate object kind"));
        }
        let mut data = xrack_ecs::ComponentData::new();
        for key in components {
            self.modules
                .registry()
                .attach_data(&mut data, key)
                .map_err(io::Error::other)?;
        }
        self.palette.insert(
            kind.into(),
            components.iter().map(|k| k.to_string()).collect(),
        );
        Ok(self)
    }
    pub fn palette(&self) -> impl Iterator<Item = &str> {
        self.palette.keys().map(String::as_str)
    }
    pub fn defaults(&self, kind: &str) -> io::Result<xrack_ecs::ComponentData> {
        let mut data = xrack_ecs::ComponentData::new();
        for key in self
            .palette
            .get(kind)
            .ok_or_else(|| io::Error::other("Unknown object kind"))?
        {
            self.modules
                .registry()
                .attach_data(&mut data, key)
                .map_err(io::Error::other)?;
        }
        Ok(data)
    }
    /// Reconcile generator-owned objects by stable key. Incompatible edits
    /// leave the input untouched. Callers can explicitly resolve conflicts
    /// through WorldMap::regenerate before retrying.
    pub fn reconcile_scene(&self, level: &str, map: WorldMap) -> io::Result<WorldMap> {
        if !crate::project::valid_id(level) {
            return Err(io::Error::other("Invalid scene ID"));
        }
        let Some(objects) = self.modules.declarations(level)? else {
            return Ok(map);
        };
        let revision = map.regenerate(objects, self.modules.registry(), |c| {
            Err(io::Error::other(format!(
                "Generator conflict on object {} at {}: scene {}, Rust {}",
                c.actor, c.path, c.local, c.remote
            )))
        })?;
        Ok(revision.preview().clone())
    }
    pub fn with_step(mut self, step: Duration) -> io::Result<Self> {
        if step.is_zero() || step.as_nanos() > u128::from(u64::MAX) {
            return Err(io::Error::other("Invalid fixed step"));
        }
        self.step = step;
        Ok(self)
    }
    pub fn systems(mut self, systems: Systems) -> Self {
        self.systems = systems;
        self
    }
    pub fn module<M: GameModule>(self) -> io::Result<Self> {
        self.configured(M::default)
    }
    pub fn configured<M: GameModule>(
        mut self,
        make: impl Fn() -> M + Send + Sync + 'static,
    ) -> io::Result<Self> {
        self.modules = self.modules.configured(make)?;
        self.collect_domains()?;
        Ok(self)
    }
    pub fn plugin<P: Plugin>(mut self, make: impl Fn() -> P + Send + Sync + 'static) -> Self {
        self.modules = self.modules.plugin(make);
        self
    }
    pub fn request_scene(&self) -> crate::lifecycle::SceneRequest<'_> {
        crate::lifecycle::SceneRequest {
            game: self,
            lifecycle: crate::lifecycle::Lifecycle::requested(),
        }
    }
    pub fn start(&self, map: WorldMap) -> io::Result<RunningGame> {
        Ok(self.request_scene().prepare(|| Ok(map))?.activate())
    }
    pub(crate) fn prepare_requested(
        &self,
        map: WorldMap,
        loading: crate::lifecycle::Lifecycle,
    ) -> io::Result<crate::lifecycle::PreparedGame> {
        map.validate_components(self.modules.registry())?;
        let (world, layer) = map.instantiate_world(self.modules.registry())?;
        self.prepare(
            map,
            layer,
            GameApp::assembling(
                crate::FixedTime {
                    tick: 0,
                    delta: self.step,
                },
                (),
                world,
                loading,
            )
            .map_err(io::Error::other)?,
            None,
        )
    }
    fn prepare(
        &self,
        map: WorldMap,
        layer: ObjectLayer,
        mut app: GameApp,
        saved: Option<&xrack_ecs::ComponentData>,
    ) -> io::Result<crate::lifecycle::PreparedGame> {
        let phase = if saved.is_some() {
            crate::components::Activation::Restore
        } else {
            crate::components::Activation::Start
        };
        for p in &map.objects {
            let e = layer
                .entity(p.id)
                .ok_or_else(|| io::Error::other("Missing scene actor"))?;
            self.modules
                .components()
                .activate(&mut app.world, e, phase)?;
        }
        for (_, area) in app.world.query::<crate::physics::Area2D>() {
            if !area.footprint.valid() {
                return Err(io::Error::other("Invalid detector footprint"));
            }
        }
        for (_, layers) in app.world.query::<crate::animation::AnimationLayers>() {
            layers.validate().map_err(io::Error::other)?;
        }
        for (_, actions) in app.world.query::<crate::activity::InputActions>() {
            actions.validate().map_err(io::Error::other)?;
        }
        self.systems.install(&mut app)?;
        self.modules.install(&mut app)?;
        if let Some(records) = saved {
            self.modules.resources.restore(&mut app.world, records)?;
        }
        app.schedule.validate().map_err(io::Error::other)?;
        app.propagate();
        app.lifecycle.transition(crate::ScenePhase::Ready);
        Ok(crate::lifecycle::PreparedGame(RunningGame {
            app,
            layer,
            map,
        }))
    }
    pub fn checkpoint(&self, live: &RunningGame) -> io::Result<SceneSave> {
        let mut snapshot = SceneSave::capture(
            &live.map,
            &live.layer,
            &live.app.world,
            &self.modules.checkpoint_registry()?,
            live.app.time(),
        )?;
        snapshot.capture_registered(&live.app.world, self.modules.resources())?;
        Ok(snapshot)
    }
    pub fn restore(&self, map: &WorldMap, save: &SceneSave) -> io::Result<RunningGame> {
        let data = save.restore(map, &self.modules.checkpoint_registry()?)?;
        if data.time.delta != self.step {
            return Err(io::Error::other("Checkpoint clock mismatch"));
        }
        self.prepare(
            map.clone(),
            data.layer,
            GameApp::assembling(
                data.time,
                (),
                data.world,
                crate::lifecycle::Lifecycle::load(),
            )
            .map_err(io::Error::other)?,
            Some(&data.resources),
        )
        .map(crate::lifecycle::PreparedGame::activate)
    }
    pub fn headless(&self, map: WorldMap, ticks: u64) -> io::Result<RunningGame> {
        let mut live = self.start(map)?;
        let mut remaining = ticks;
        while remaining != 0 {
            let count = remaining.min(u64::from(u32::MAX)) as u32;
            let done = live.run_steps(count, |_, _| {}).map_err(io::Error::other)?;
            if done < count {
                break;
            }
            remaining -= u64::from(done);
        }
        Ok(live)
    }
}

use std::cell::RefCell;
use xrack_runtime::{Component, WeakComponent};

/// Projection of a game into a component. The standalone window drives the
/// clock, while the connected viewport receives explicit fixed steps.
pub trait GameScreen: Component + Sized + 'static {
    fn weak(&self) -> WeakComponent<Self>;
    fn present(&mut self, game: &RunningGame);
    /// Optional typed field updates, installed once per screen.
    fn bind_fields(_fields: &mut crate::FieldBindings<Self>) {}
    /// Install the standalone fixed clock. Studio advances the same world explicitly.
    fn on_step(&mut self, step: impl Fn() + 'static);
}

impl RunningGame {
    pub fn bind_screen<C: GameScreen>(self, mut ui: C) -> C {
        let live = RefCell::new(self);

        let mut fields = crate::FieldBindings::default();
        C::bind_fields(&mut fields);
        ui.present(&live.borrow());
        fields.update(&live.borrow(), &mut ui);
        let fields = RefCell::new(fields);
        let weak = ui.weak();
        ui.on_step(move || {
            let Some(mut screen) = weak.upgrade() else {
                return;
            };
            let Ok(mut live) = live.try_borrow_mut() else {
                return;
            };
            if live.app.paused() {
                return;
            }
            if let Err(e) = live.step_checked() {
                live.set_paused(true);
                eprintln!("Game paused: {e}");
                return;
            }
            screen.present(&live);
            fields.borrow_mut().update(&live, &mut screen);
        });

        ui
    }
}
