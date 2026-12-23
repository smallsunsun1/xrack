//! Typed registration shared by native games and authoring hosts.
//! Only Rust code selects factories. A scene can request a stable module ID.
use crate::{
    GameApp, GameHost, GameModule, Plugin,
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
    resources: ResourceSchema,
    requirements: Vec<ModuleRequirement>,
    install: Vec<Install<H>>,
    generate: Vec<Generate>,
}

impl<H> Clone for GameModules<H> {
    fn clone(&self) -> Self {
        Self {
            registry: self.registry.clone(),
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
            resources: Default::default(),
            requirements: Vec::new(),
            install: Vec::new(),
            generate: Vec::new(),
        }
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
        self.requirements.push(ModuleRequirement {
            id: M::ID.to_owned(),
            version: M::VERSION,
        });
        SceneCatalog::default().set_modules(&self.requirements)?;
        M::register(&mut self.registry).map_err(io::Error::other)?;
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
impl Systems {
    pub fn install<H: GameHost>(self, app: &mut GameApp<H>) -> io::Result<()> {
        if self == Self::Minimal {
            return Ok(());
        }
        app.add_plugin(crate::activity::ActivityPlugin)
            .map_err(io::Error::other)?;
        if self == Self::Gameplay {
            crate::combat::bind_skills(&mut app.world)
                .map_err(|e| io::Error::other(format!("Invalid skill binding: {e:?}")))?;
            app.add_plugin(crate::combat::CombatPlugin)
                .map_err(io::Error::other)?
                .add_plugin(crate::effects::FeedbackPlugin)
                .map_err(io::Error::other)?
                .add_plugin(crate::brain::BrainPlugin)
                .map_err(io::Error::other)?;
        }
        app.add_plugin(crate::animation::AnimatorPlugin)
            .map_err(io::Error::other)?
            .add_plugin(crate::physics::AreaPlugin)
            .map_err(io::Error::other)?;
        Ok(())
    }
}

/// Application declaration used by standalone, headless and connected games.
#[derive(Clone)]
pub struct Game {
    id: String,
    step: Duration,
    systems: Systems,
    modules: GameModules,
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
            modules: GameModules::new(Registry::default()),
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
        Ok(self)
    }
    pub fn plugin<P: Plugin>(mut self, make: impl Fn() -> P + Send + Sync + 'static) -> Self {
        self.modules = self.modules.plugin(make);
        self
    }
    pub fn start(&self, map: WorldMap) -> io::Result<RunningGame> {
        map.validate_components(self.modules.registry())?;
        let (world, layer) = map.instantiate_world(self.modules.registry())?;
        self.prepare(
            map,
            layer,
            GameApp::from_world(self.step, (), world).map_err(io::Error::other)?,
            None,
        )
    }
    fn prepare(
        &self,
        map: WorldMap,
        layer: ObjectLayer,
        mut app: GameApp,
        saved: Option<&xrack_ecs::ComponentData>,
    ) -> io::Result<RunningGame> {
        self.systems.install(&mut app)?;
        self.modules.install(&mut app)?;
        if let Some(records) = saved {
            self.modules.resources.restore(&mut app.world, records)?;
        }
        app.schedule.validate().map_err(io::Error::other)?;
        app.propagate();
        Ok(RunningGame { app, layer, map })
    }
    pub fn checkpoint(&self, live: &RunningGame) -> io::Result<SceneSave> {
        let mut snapshot = SceneSave::capture(
            &live.map,
            &live.layer,
            &live.app.world,
            self.modules.registry(),
            live.app.time(),
        )?;
        snapshot.capture_registered(&live.app.world, self.modules.resources())?;
        Ok(snapshot)
    }
    pub fn restore(&self, map: &WorldMap, save: &SceneSave) -> io::Result<RunningGame> {
        let data = save.restore(map, self.modules.registry())?;
        if data.time.delta != self.step {
            return Err(io::Error::other("Checkpoint clock mismatch"));
        }
        self.prepare(
            map.clone(),
            data.layer,
            GameApp::resume_world(data.time, (), data.world).map_err(io::Error::other)?,
            Some(&data.resources),
        )
    }
    pub fn headless(&self, map: WorldMap, ticks: u64) -> io::Result<RunningGame> {
        let mut live = self.start(map)?;
        for _ in 0..ticks {
            live.app.step().map_err(io::Error::other)?;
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
    /// Install the standalone fixed clock. Studio advances the same world explicitly.
    fn on_step(&mut self, step: impl Fn() + 'static);
}

impl RunningGame {
    pub fn bind_screen<C: GameScreen>(self, mut ui: C) -> C {
        let live = RefCell::new(self);

        ui.present(&live.borrow());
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
            if let Err(e) = live.app.step() {
                live.app.pause(true);
                eprintln!("Game paused: {e}");
                return;
            }
            screen.present(&live);
        });

        ui
    }
}
