//! Fixed-step host for ECS games. Host-only objects remain outside World.
use crate::transform::TransformGraph;
use std::{
    any::{TypeId, type_name},
    collections::HashSet,
    time::Duration,
};
use xrack_ecs::{Resource, Schedule, ScheduleError, Stage, World};

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedTime {
    pub tick: u64,
    pub delta: Duration,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Advance {
    pub steps: u32,
    pub dropped: Duration,
    pub alpha: f64,
}

#[derive(Debug)]
pub enum GameError {
    InvalidStep,
    DuplicatePlugin(&'static str),
    Schedule(ScheduleError),
    Host(String),
    /// Simulation succeeded but a read-only frame consumer could not present
    /// it. The committed world remains usable, including for a zero-step retry.
    Presentation(String),
}
impl std::fmt::Display for GameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidStep => f.write_str("a simulation step must be positive"),
            Self::DuplicatePlugin(name) => write!(f, "plugin already installed: {name}"),
            Self::Schedule(e) => e.fmt(f),
            Self::Host(msg) | Self::Presentation(msg) => f.write_str(msg),
        }
    }
}
impl std::error::Error for GameError {}
impl From<ScheduleError> for GameError {
    fn from(e: ScheduleError) -> Self {
        Self::Schedule(e)
    }
}

/// Installation is explicit. Systems can depend on systems registered later.
pub trait Plugin: 'static {
    fn build(self, world: &mut World, schedule: &mut Schedule);
}

/// A reusable native module. Register authoring data and callable ports once.
/// Each world gets a fresh plugin instance that installs its own systems.
pub trait GameModule: Plugin + Default {
    /// Stable project identifier. Never use a filesystem path or Rust type ID on disk.
    const ID: &'static str;
    const VERSION: u32 = 1;
    /// Inclusive range of supported native game host contracts. This is
    /// independent of the module's data version and Studio IPC protocol.
    const HOST_API: (u32, u32) = (1, 1);
    /// Required module identities and exact data schemas. These are
    /// resolved before this factory is installed, including direct hosts.
    const REQUIRES: &'static [(&'static str, u32)] = &[];
    fn components() -> Vec<crate::components::Declaration> {
        Vec::new()
    }
    /// Ports may refer to components declared above.
    fn register(_registry: &mut xrack_ecs::Registry) -> Result<(), xrack_ecs::EditError> {
        Ok(())
    }
    /// Opt in to persistent world resources. The module ID scopes stable
    /// on-disk names. Keep transient caches and device handles out of saves.
    fn save_resources(_resources: &mut crate::save::ModuleResources<'_>) -> std::io::Result<()> {
        Ok(())
    }
    /// Return the complete declaration for this scene, or None if unmanaged.
    fn generate(
        _scene: &str,
        _registry: &xrack_ecs::Registry,
    ) -> std::io::Result<Option<Vec<crate::map::GeneratedObject>>> {
        Ok(None)
    }
}

/// The last committed clock is independent of a failed attempt. Physics
/// leases and arbitrary ECS resources cannot in general be rolled back.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SimulationState {
    Running,
    Paused,
    Failed { attempted_tick: u64 },
}

impl SimulationState {
    pub fn ensure_committed(self) -> Result<(), GameError> {
        if let Self::Failed { attempted_tick } = self {
            return Err(GameError::Host(format!(
                "Tick {attempted_tick} failed. Restore a committed checkpoint or replace the world"
            )));
        }
        Ok(())
    }
}

#[derive(Resource)]
struct FailedTick;

pub(crate) fn check_committed_world(world: &World) -> std::io::Result<()> {
    if world.resource::<FailedTick>().is_some() {
        return Err(std::io::Error::other(
            "Cannot use an incomplete simulation tick. Restore a committed checkpoint or replace the world",
        ));
    }
    Ok(())
}

/// Hosts can own thread-local engine objects such as a physics world.
/// The default host is headless and Send + Sync.
pub trait GameHost {
    /// Drop host-owned resources after scene teardown. The default host has none.
    fn shutdown(&mut self) {}
    /// Reject invalid configuration before consuming events or running systems.
    fn validate_tick(&self, _world: &World, _next: FixedTime) -> Result<(), GameError> {
        Ok(())
    }
    fn physics(&mut self, world: &mut World, time: FixedTime) -> Result<(), GameError>;
}
impl GameHost for () {
    fn physics(&mut self, _: &mut World, _: FixedTime) -> Result<(), GameError> {
        Ok(())
    }
}

pub struct GameApp<H = ()> {
    pub(crate) lifecycle: crate::lifecycle::Lifecycle,
    pub world: World,
    // Inject owner-routed events after rotation so Input sees them on this tick.
    pub(crate) incoming: Vec<crate::worlds::Event>,
    pub schedule: Schedule,
    pub host: H,
    plugins: HashSet<TypeId>,
    graph: TransformGraph,
    time: FixedTime,
    lag: Duration,
    state: SimulationState,
    max_steps: u32,
}
impl GameApp {
    /// Finish a CPU-prepared world on its owner thread. Retain the fixed
    /// clock, schedule and transform cache, including interpolation history.
    pub fn attach_host<H: GameHost>(self, host: H) -> GameApp<H> {
        GameApp {
            lifecycle: self.lifecycle,
            world: self.world,
            incoming: self.incoming,
            schedule: self.schedule,
            host,
            plugins: self.plugins,
            graph: self.graph,
            time: self.time,
            lag: self.lag,
            state: self.state,
            max_steps: self.max_steps,
        }
    }
    pub fn new(step: Duration) -> Result<Self, GameError> {
        Self::with_host(step, ())
    }
}
impl<H: GameHost> GameApp<H> {
    pub fn with_host(step: Duration, host: H) -> Result<Self, GameError> {
        Self::from_world(step, host, World::new())
    }
    pub fn from_world(step: Duration, host: H, world: World) -> Result<Self, GameError> {
        Self::resume_world(
            FixedTime {
                tick: 0,
                delta: step,
            },
            host,
            world,
        )
    }
    pub fn scene_status(&self) -> crate::SceneStatus {
        self.lifecycle.status()
    }

    pub fn resume_world(time: FixedTime, host: H, world: World) -> Result<Self, GameError> {
        let app = Self::assembling(time, host, world, crate::lifecycle::Lifecycle::load())?;
        app.lifecycle.publish(false);
        Ok(app)
    }
    pub(crate) fn assembling(
        time: FixedTime,
        host: H,
        mut world: World,
        lifecycle: crate::lifecycle::Lifecycle,
    ) -> Result<Self, GameError> {
        check_committed_world(&world).map_err(|e| GameError::Host(e.to_string()))?;
        let step = time.delta;
        if step.is_zero() {
            return Err(GameError::InvalidStep);
        }
        world.insert_resource(time);
        lifecycle.transition(crate::ScenePhase::Instantiated);
        Ok(Self {
            lifecycle,
            world,
            incoming: Vec::new(),
            schedule: Schedule::new(),
            host,
            plugins: HashSet::new(),
            graph: TransformGraph::default(),
            time,
            lag: Duration::ZERO,
            state: SimulationState::Running,
            max_steps: 8,
        })
    }
    pub fn add_plugin<P: Plugin>(&mut self, plugin: P) -> Result<&mut Self, GameError> {
        if !self.plugins.insert(TypeId::of::<P>()) {
            return Err(GameError::DuplicatePlugin(type_name::<P>()));
        }
        plugin.build(&mut self.world, &mut self.schedule);
        Ok(self)
    }
    pub(crate) fn max_steps(&self) -> u32 {
        self.max_steps
    }
    pub fn set_max_steps(&mut self, max: u32) {
        self.max_steps = max.max(1);
    }
    pub fn pause(&mut self, paused: bool) {
        if self.failed() {
            return;
        }
        self.lifecycle.pause(paused);
        self.state = if paused {
            SimulationState::Paused
        } else {
            SimulationState::Running
        };
    }
    pub fn paused(&self) -> bool {
        self.state != SimulationState::Running
    }
    pub fn simulation_state(&self) -> SimulationState {
        self.state
    }
    pub fn failed(&self) -> bool {
        matches!(self.state, SimulationState::Failed { .. })
    }
    pub fn ensure_committed(&self) -> Result<(), GameError> {
        self.state.ensure_committed()
    }
    pub(crate) fn validate_tick(&mut self) -> Result<FixedTime, GameError> {
        self.ensure_committed()?;
        self.schedule.validate()?;
        let next = self.time.next_tick()?;
        self.host.validate_tick(&self.world, next)?;
        Ok(next)
    }
    /// An error after input delivery is terminal for this instance. Keep
    /// the world available for inspection, but never save it or run it again.
    #[doc(hidden)]
    #[cold]
    pub fn fail_tick(&mut self, committed: FixedTime) {
        if self.failed() {
            return;
        }
        self.time = committed;
        self.world.insert_resource(committed);
        self.world.insert_resource(FailedTick);
        self.incoming.clear();
        self.state = SimulationState::Failed {
            attempted_tick: committed.tick.saturating_add(1),
        };
        self.lifecycle.transition(crate::ScenePhase::Failed);
    }
    pub fn time(&self) -> FixedTime {
        self.time
    }
    pub fn alpha(&self) -> f64 {
        if self.paused() {
            1.
        } else {
            self.lag.as_secs_f64() / self.time.delta.as_secs_f64()
        }
    }
    pub fn propagate(&mut self) {
        self.graph.sync(&mut self.world, self.time.tick);
    }
    /// Single step is also available to a paused editor. Validate the whole
    /// schedule before advancing clock, history or event readers.
    pub fn step(&mut self) -> Result<(), GameError> {
        self.step_with(|_, _| Ok(()))
    }

    /// Run a fallible owner-thread boundary (e.g. cell admission) exactly
    /// once per fixed step, after validation and before ECS event rotation.
    pub fn step_with(
        &mut self,
        before: impl FnOnce(&mut World, FixedTime) -> Result<(), GameError>,
    ) -> Result<(), GameError> {
        let next = self.validate_tick()?;
        let committed = self.time;
        let result = (|| {
            before(&mut self.world, next)?;
            self.ecs_tick().before_physics(next)?;
            self.host.physics(&mut self.world, next)?;
            self.ecs_tick().after_physics()
        })();
        if result.is_err() {
            self.fail_tick(committed);
        }
        result
    }

    pub(crate) fn ecs_tick(&mut self) -> EcsTick<'_> {
        EcsTick {
            world: &mut self.world,
            schedule: &mut self.schedule,
            graph: &mut self.graph,
            time: &mut self.time,
            incoming: &mut self.incoming,
        }
    }

    pub fn advance(&mut self, elapsed: Duration) -> Result<Advance, GameError> {
        self.advance_with(elapsed, |_, _| Ok(()))
    }
    /// Uses precisely the same catch-up and pause policy as advance().
    pub fn advance_with(
        &mut self,
        elapsed: Duration,
        mut before: impl FnMut(&mut World, FixedTime) -> Result<(), GameError>,
    ) -> Result<Advance, GameError> {
        self.ensure_committed()?;
        if self.paused() {
            return Ok(Advance {
                steps: 0,
                dropped: Duration::ZERO,
                alpha: 1.,
            });
        }
        self.schedule.validate()?;
        let plan =
            crate::session::FramePlan::new(self.time.delta, self.lag, elapsed, self.max_steps)?;
        let (steps, dropped) = (plan.steps, plan.dropped);
        // Rejecting the first tick must leave the interpolation fraction
        // intact. A corrected host can then retry the same elapsed time.
        if steps > 0 {
            self.step_with(&mut before)?;
        }
        self.lag = plan.remainder;
        for _ in 1..steps {
            self.step_with(&mut before)?;
        }
        Ok(Advance {
            steps,
            dropped,
            alpha: self.alpha(),
        })
    }
}

/// Disjoint worker loan. Host objects, UI subscriptions and GPU resources
/// stay on their owner thread even when an ECS stage runs on a worker.
pub(crate) struct EcsTick<'a> {
    world: &'a mut World,
    schedule: &'a mut Schedule,
    graph: &'a mut TransformGraph,
    time: &'a mut FixedTime,
    incoming: &'a mut Vec<crate::worlds::Event>,
}
impl EcsTick<'_> {
    fn propagate(&mut self) {
        self.graph.sync(self.world, self.time.tick);
    }
    pub(crate) fn before_physics(&mut self, next: FixedTime) -> Result<(), GameError> {
        // A host may already have seeded the first interpolation endpoint.
        if self.time.tick == 0 && !self.graph.initialized() {
            self.propagate();
        }
        self.world.advance_events();
        for send in self.incoming.drain(..) {
            send(self.world);
        }
        *self.time = next;
        self.world.insert_resource(next);
        for stage in [Stage::Input, Stage::PreUpdate, Stage::Update] {
            self.schedule.run_stage(stage, self.world)?;
        }
        self.propagate();
        self.schedule.run_stage(Stage::Physics, self.world)?;
        self.propagate();
        Ok(())
    }
    pub(crate) fn after_physics(&mut self) -> Result<(), GameError> {
        self.propagate();
        self.schedule.run_stage(Stage::PostUpdate, self.world)?;
        self.propagate();
        self.schedule.run_stage(Stage::Extract, self.world)?;
        Ok(())
    }
}

/// Explicit playback component. Static objects remain untouched.
#[derive(xrack_ecs::Component, Clone, Copy, Debug)]
pub struct Playback {
    pub clip: &'static str,
    pub paused: bool,
}
pub struct AnimationPlugin;
impl Plugin for AnimationPlugin {
    fn build(self, _: &mut World, plan: &mut Schedule) {
        use xrack_ecs::{Read, System, Write};
        plan.system(
            "xrack.animation",
            &[],
            System::par_each::<(Write<crate::AnimationState>, Read<Playback>)>(
                |_, (mut state, player), _| {
                    if !player.paused {
                        state.advance(player.clip);
                    }
                },
            )
            .in_stage(Stage::PostUpdate),
        );
    }
}
