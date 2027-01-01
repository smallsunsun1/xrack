//! Movement and event delivery around the ECS fixed step. One owner per world.
use super::*;
use crate::{GameError, GameSession, combat::CombatEvent, navigation::SlideCollision};

#[derive(Default)]
pub struct SceneSystems {
    pub time: SceneTime,
    pub pacing: Pacing,
    pub(super) groups: crate::groups::GroupIndex,
    pub(super) navigation: Option<SquadNavigation>,
    pub pending_ready: Vec<Ready>,
    pub(super) arrivals: Vec<crate::navigation::traversal::Arrived>,
}
impl SceneSystems {
    fn bake_navigation(map: &WorldMap, pursuit: bool) -> Result<SquadNavigation, &'static str> {
        let (w, h, scale) = dimensions(map);
        let bounds = [w / scale, h / scale];
        let terrain = map.scene.terrain.as_ref();
        let passable = |[x, z]: [f64; 2]| {
            terrain.is_none_or(|t| {
                let [nx, nz] = t.size().map(|a| a as f64 * t.spacing());
                t.surface([x * scale * nx / w, z * scale * nz / h])
                    .passable()
            })
        };
        // Formation slots retain their own grid and obstacle membership.
        // Only the pursuing controller needs exact terrain cell boundaries.
        match terrain.map(|t| t.size()) {
            Some(size) if pursuit && size[0].saturating_mul(size[1]) <= 10_000 => {
                SquadNavigation::bake_cells(bounds, size, passable)
            }
            _ => SquadNavigation::bake(bounds, passable),
        }
    }
    fn navigation(&mut self, map: &WorldMap) -> Result<(), &'static str> {
        if self.navigation.is_none() {
            self.navigation = Some(Self::bake_navigation(map, false)?);
        }
        Ok(())
    }
    pub fn prepare_pursuit(map: &WorldMap, world: &mut World) -> io::Result<()> {
        if world.resource::<PursuitMesh>().is_none()
            && world.query::<Pursuit>().any(|(_, p)| p.enabled)
        {
            let nav = Self::bake_navigation(map, true).map_err(invalid)?;
            world.insert_resource(PursuitMesh::new(nav));
            crate::pursuit::refresh(world);
        }
        Ok(())
    }
    pub fn apply_ground(
        &mut self,
        map: &WorldMap,
        world: &mut World,
        e: xrack_ecs::Entity,
        target: [f64; 2],
    ) -> io::Result<()> {
        if world.has::<crate::navigation::traversal::TraversalAgent>(e) {
            return Err(invalid("Select a traversal landing for this actor"));
        }
        if world.has::<crate::physics::Rider>(e) {
            return Err(invalid("Dismount before issuing a movement command"));
        }
        if world.get::<Vitals>(e).is_some_and(|v| !v.alive()) {
            return Err(invalid("Actor is down"));
        }
        let prototype = world
            .get::<Placement>(e)
            .ok_or_else(|| invalid("Missing scene ID"))?
            .id;
        if world.has::<crate::platform::PlatformController2D>(e) {
            crate::platform::PlatformStage::order(world, e, target)?;
            return Ok(());
        }
        let mut members = vec![e];
        members.extend(world.ordered::<Spawned>().filter_map(|(id, spawn)| {
            (spawn.prototype == prototype && world.get::<Vitals>(id).is_none_or(Vitals::alive))
                .then_some(id)
        }));
        if members.len() > 1 {
            self.navigation(map).map_err(invalid)?;
            self.navigation
                .as_mut()
                .ok_or_else(|| invalid("Navigation initialization failed"))?
                .order(world, &members, target)
                .map_err(invalid)?;
        } else {
            let route = Destination::plan(map, world, e, target)?;
            world.remove::<SquadGoal>(e);
            world
                .insert(e, route)
                .map_err(|_| invalid("Cannot set destination"))?;
        }
        for &id in &members {
            if members.len() > 1 {
                world.remove::<Destination>(id);
            }
            if let Some(m) = world.get_mut::<Motion>(id) {
                m.speed = 0;
            }
            world.remove::<Cursor>(id);
            world.remove::<Behavior>(id);
            world.remove::<crate::graph::DecisionGraph>(id);
            world.remove::<Brain>(id);
        }
        Ok(())
    }
    pub fn prepare_movement(
        &mut self,
        map: &WorldMap,
        world: &mut World,
    ) -> Result<Vec<SlideCollision>, GameError> {
        self.arrivals = crate::navigation::traversal::step(world)
            .map_err(|e| GameError::Host(e.to_string()))?;
        Destination::advance(map, world);
        let slides = controls::walk(map, world);
        Self::prepare_pursuit(map, world).map_err(|e| GameError::Host(e.to_string()))?;
        if world.query::<SquadGoal>().next().is_some() {
            self.navigation(map)
                .map_err(|s| crate::GameError::Host(s.into()))?;
            if let Some(nav) = &mut self.navigation {
                nav.step(world, STEP.as_secs_f64())
                    .map_err(|s| crate::GameError::Host(s.into()))?;
            }
        }
        Ok(slides)
    }
    pub fn dispatch(
        &mut self,
        app: &mut GameApp<PhysicsBridge>,
        map: &WorldMap,
        layer: &ObjectLayer,
        second: bool,
        slides: Vec<SlideCollision>,
    ) -> Result<(), GameError> {
        let time = app.time();
        let frame = time.tick;
        let world = &mut app.world;
        self.groups
            .dispatch(world, map, layer)
            .map_err(|e| GameError::Host(e.to_string()))?;
        for arrival in self.arrivals.drain(..) {
            world.send(arrival);
        }
        for slide in slides {
            world.send(slide);
        }
        match_poses(world, time).map_err(|e| crate::GameError::Host(e.into()))?;
        self.time.deliver(world, layer);
        scene_cues(world, map, layer, self.time.film_tick(frame), false)
            .map_err(|e| GameError::Host(e.to_string()))?;
        for event in self.pending_ready.drain(..) {
            if world.contains(event.0) {
                world.send(event);
            }
        }
        let per_second = 1000 / STEP.as_millis() as u64;
        if second && (frame.is_multiple_of(per_second) || !self.time.clocks.is_empty()) {
            let ids: Vec<_> = world
                .query::<Appearance>()
                .filter_map(|(e, _)| {
                    let at = LocalStep::frame(world, e, frame);
                    (at / per_second
                        > at.saturating_sub(u64::from(LocalStep::count(world, e))) / per_second)
                        .then_some((e, at))
                })
                .collect();
            for (id, at) in ids {
                world.send(Second(id, (at / per_second) as i64));
            }
        }
        Ok(())
    }
    pub fn collect_stats(world: &mut World) {
        let events = world.current_events::<CombatEvent>();
        let casts = world
            .current_events::<crate::combat::SkillActivation>()
            .len() as u64;
        let deaths = events
            .iter()
            .filter(|e| matches!(e, CombatEvent::Defeated { .. }))
            .count() as u64;
        if let Some(stats) = world.resource_mut::<SessionStats>() {
            stats.casts = stats.casts.saturating_add(casts);
            stats.defeats = stats.defeats.saturating_add(deaths);
        }
    }
}

impl GameSession for SceneWorld {
    fn clock(&self) -> FixedTime {
        self.app.time()
    }
    fn simulation_state(&self) -> crate::SimulationState {
        self.app.simulation_state()
    }
    fn set_paused(&mut self, paused: bool) {
        if paused {
            replay::release_inputs(&mut self.app.world);
        }
        self.app.pause(paused);
    }
    fn fixed_step(&mut self) -> Result<(), GameError> {
        if let Err(error) = step_scene(self) {
            self.cancel_recording();
            self.take_control();
            self.app.pause(true);
            return Err(error);
        }
        Ok(())
    }
}
impl SceneHost for SceneWorld {
    fn inputs(&mut self) -> Result<(), GameError> {
        self.trial
            .apply_inputs(
                &mut self.app,
                &self.scene,
                &self.layer,
                &mut self.systems,
                None,
            )
            .map_err(|e| GameError::Host(e.to_string()))
    }
    fn actor_events(&mut self) -> Result<(), GameError> {
        if self.app.world.query::<TreeSpawner>().next().is_some() {
            let modules = self.modules.clone();
            self.roster(&modules)
                .flush_tree_commands()
                .map_err(|e| GameError::Host(e.to_string()))?;
        }
        Ok(())
    }
    fn committed(&mut self) -> Result<(), GameError> {
        let Some(mode) = self.trial.mode() else {
            return Ok(());
        };
        let tick = self.app.time().tick;
        let sum = replay::fingerprint(
            &self.app.world,
            tick,
            self.modules.components(),
            &self.systems.time,
            mode,
            || self.checkpoint(&self.scene, &self.modules),
        )
        .map_err(|e| GameError::Host(e.to_string()))?;
        if self
            .trial
            .after_actions(
                &mut self.app.world,
                &self.layer,
                tick,
                sum,
                self.modules.components(),
            )
            .map_err(|e| GameError::Host(e.to_string()))?
        {
            self.app.pause(true);
        }
        Ok(())
    }
    fn access(&mut self) -> SceneAccess<'_> {
        SceneAccess {
            app: &mut self.app,
            scene: &self.scene,
            layer: &self.layer,
            systems: &mut self.systems,
            registry: self.modules.registry(),
        }
    }
}
