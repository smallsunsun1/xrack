//! One authored tick for Studio, mobile, browser, headless and replay.
//! A stopped debugger still permits one explicit step. A failed tick stops
//! catch-up before another input can be consumed.
use super::*;
use xrack_game::{GameError, GameSession};

impl xrack_game::WorldSession for Session {
    type Host = PhysicsBridge;
    fn app(&self) -> &xrack_game::GameApp<PhysicsBridge> {
        &self.runtime.app
    }
    fn app_mut(&mut self) -> &mut xrack_game::GameApp<PhysicsBridge> {
        &mut self.runtime.app
    }
    fn issue_world_command(&mut self, command: &GameplayCommand) -> io::Result<()> {
        self.issue(command.clone())
    }
    #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
    fn shutdown_world(&mut self) -> Result<(), GameError> {
        self.runtime.shutdown()
    }
}

impl xrack_game::worlds::ParallelSession for Session {
    #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
    type Boundary = Vec<xrack_game::navigation::SlideCollision>;
    #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
    type Boundary = (
        Vec<xrack_game::navigation::SlideCollision>,
        xrack::engine::RuntimeTick,
    );

    fn begin_tick(&mut self, _: FixedTime) -> Result<Self::Boundary, GameError> {
        let (_next, slides) = scene_play::prepare_scene(self)?;
        #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
        return Ok(slides);
        #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
        Ok((slides, self.runtime.begin_world_tick(_next)?))
    }
    fn end_tick(&mut self, next: FixedTime, state: Self::Boundary) -> Result<(), GameError> {
        #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
        let (slides, result) = (
            state.0,
            self.runtime.end_world_tick(state.1).map(|sample| {
                self.sample = Some(sample);
            }),
        );
        #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
        let (slides, result) = (state, Ok(()));
        xrack_game::session::after_simulation(result, || {
            scene_play::finish_scene(self, next, slides)
        })
    }
    fn abort_tick(&mut self) {
        self.cancel_recording();
        self.take_control();
    }
}
impl xrack_game::GameSession for Session {
    fn clock(&self) -> FixedTime {
        self.runtime.app.time()
    }
    fn simulation_state(&self) -> xrack_game::SimulationState {
        self.runtime.app.simulation_state()
    }
    fn set_paused(&mut self, paused: bool) {
        self.pause(paused);
    }
    fn fixed_step(&mut self) -> Result<(), xrack_game::GameError> {
        if let Err(e) = scene_play::step_scene(self) {
            if self.runtime.app.failed() {
                self.cancel_recording();
                self.take_control();
            }
            self.pause(true);
            return Err(e);
        }
        Ok(())
    }
}

impl Session {
    pub fn step(&mut self) -> Result<(), GameError> {
        self.step_checked().map(drop)
    }
}
impl scene_play::SceneHost for Session {
    fn access(&mut self) -> scene_play::SceneAccess<'_> {
        scene_play::SceneAccess {
            app: &mut self.runtime.app,
            scene: &self.scene,
            layer: &self.layer,
            systems: &mut self.systems,
            registry: &self.runtime_registry,
        }
    }
    fn wants_seconds(&self) -> bool {
        self.actors.listens("second")
    }
    fn inputs(&mut self) -> Result<(), GameError> {
        self.display_alpha = 1.;
        self.before_actions().map_err(host)
    }
    fn committed(&mut self) -> Result<(), GameError> {
        self.observe_events();
        self.sample_boom();
        self.after_actions().map_err(host)?;
        #[cfg(not(target_arch = "wasm32"))]
        if self.actors.monitor.hit.is_some() {
            self.pause_after_step();
        }
        Ok(())
    }
    fn simulate(&mut self) -> Result<(), GameError> {
        #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
        self.runtime.app.step()?;
        #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
        {
            self.sample = Some(self.runtime.step()?);
        }
        Ok(())
    }
    fn actor_events(&mut self) -> Result<(), GameError> {
        let frame = self.runtime.app.time().tick;
        self.audio
            .step(&mut self.runtime.app.world, frame)
            .map_err(host)?;
        self.actors
            .update(
                &mut self.runtime.app.world,
                frame,
                &self.runtime_registry,
                true,
                &self.layer,
            )
            .map_err(host)?;
        self.flush_tree_commands().map_err(host)?;
        Ok(())
    }
}
impl Session {
    fn observe_events(&mut self) {
        use xrack_game::{animation::AnimationEvent, brain::RuleChanged, combat::CombatEvent};

        let world = &self.runtime.app.world;
        let key = |id| world.get::<Placement>(id).map_or(0, |p| p.id);
        let tick = self.runtime.app.time().tick;
        let mut record = |text: String| {
            self.log.push_front(format!("{tick}  {text}"));
            self.log.truncate(12);
        };
        for e in world.current_events::<Started>() {
            record(format!(
                "#{} Timeline {}  {:?}",
                key(e.actor),
                e.beat + 1,
                e.cue
            ));
        }
        for e in world.current_events::<RuleChanged>() {
            record(format!(
                "#{}  Rule {}",
                key(e.entity),
                e.to.map_or("—".into(), |i| (i + 1).to_string())
            ));
        }
        for event in world.current_events::<AnimationEvent>() {
            match *event {
                AnimationEvent::Changed { entity, to, .. } => {
                    record(format!("#{}  → {to:?}", key(entity)))
                }
                AnimationEvent::Cue { entity, state } => {
                    record(format!("#{}  {state:?} Marker", key(entity)))
                }
                AnimationEvent::Step(entity) => record(format!("#{}  Footstep", key(entity))),
            }
        }
        for event in world.current_events::<CombatEvent>() {
            match *event {
                CombatEvent::Cast {
                    source,
                    target,
                    kind,
                    amount,
                    absorbed,
                } => record(format!(
                    "#{} → #{}  {kind:?} {amount}  Absorb {absorbed}",
                    key(source),
                    key(target)
                )),
                CombatEvent::Launched {
                    source,
                    target,
                    slot,
                } => record(format!(
                    "#{} → #{}  Projectile {slot}",
                    key(source),
                    key(target)
                )),
                CombatEvent::Defeated { target, .. } => record(format!("#{}  Fallen", key(target))),
                CombatEvent::Rejected { source, reason } => {
                    record(format!("#{}  {reason:?}", key(source)))
                }
            }
        }
    }
}
fn host(e: impl std::fmt::Display) -> GameError {
    GameError::Host(e.to_string())
}

impl scene_play::Realtime for Session {
    fn interlude(&mut self, command: GameplayCommand) -> io::Result<()> {
        self.issue(command)
    }
    fn replaying(&self) -> bool {
        self.is_replaying()
    }
}
