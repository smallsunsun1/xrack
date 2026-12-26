//! Assemble a Play world. Component registration, body setup and migration
//! have separate owners. Install systems only after every entity is ready.
use super::*;
impl Session {
    pub(super) fn build(
        map: &WorldMap,
        world: World,
        layer: ObjectLayer,
        reg: &GameProfile,
        restore: Option<(FixedTime, &xrack_ecs::ComponentData)>,
        plan: Plan,
        migration: Option<(&Self, &WorldMap)>,
    ) -> io::Result<Self> {
        #[cfg(target_arch = "wasm32")]
        let _ = plan;
        let adapter = ScriptSetup(migration.map(|(prior, source)| {
            (
                scene_play::Migration::new(
                    &prior.runtime.app.world,
                    &prior.layer,
                    &prior.profile.native,
                    &prior.runtime_registry,
                    source,
                    map,
                ),
                prior.systems.pending_ready.as_slice(),
                source,
                map,
            )
        }));
        let mut prepared =
            scene_play::SceneWorld::assemble(map, world, layer, &reg.native, restore, adapter)?;
        sync::validate_fields(&prepared.app.world, reg)?;
        let mut actors = logic::host::Actors::load(&prepared.scene, reg)?;
        #[cfg(not(target_arch = "wasm32"))]
        actors.monitor.configure(plan, &prepared.scene, reg)?;
        if restore.is_none() {
            prepared.start_events(actors.listens("ready"))?;
        }
        let scene_play::SceneWorld {
            mut app,
            pool,
            scene,
            layer,
            pivots,
            systems,
            ..
        } = prepared;
        let frame = app.time().tick;
        actors.update(&mut app.world, frame, reg, restore.is_none(), &layer)?;
        #[cfg(not(target_arch = "wasm32"))]
        if actors.monitor.hit.is_some() {
            app.pause(true);
        }
        let mut session = Self {
            campaign: None,
            display_alpha: 1.,
            trial: recording::Trial::default(),
            audio: audio::Playback::new(reg.sounds.clone()),
            profile: reg.clone(),
            systems,
            boom: None,
            previous_boom: None,
            seat_cameras: BTreeMap::new(),
            transitions: Default::default(),
            transient_marks: Default::default(),
            actors,
            #[cfg(not(target_arch = "wasm32"))]
            preview_dir: None,
            pool,

            #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
            runtime: FixedRuntime { app },
            #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
            runtime: xrack::engine::GameRuntime::new(app),
            #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
            sample: None,
            layer,
            pivots,
            scene,
            runtime_registry: reg.native.checkpoint_registry()?,
            live: false,
            log: Default::default(),
        };
        session.flush_tree_commands()?;
        scene_play::SceneSystems::prepare_pursuit(&session.scene, &mut session.runtime.app.world)?;
        session.sample_boom();
        Ok(session)
    }
}

struct ScriptSetup<'a>(
    Option<(
        scene_play::Migration<'a>,
        &'a [Ready],
        &'a WorldMap,
        &'a WorldMap,
    )>,
);
impl scene_play::ActorSetup for ScriptSetup<'_> {
    fn scripted(&self, world: &World, e: xrack_ecs::Entity) -> bool {
        world.has::<logic::ActorSource>(e)
    }
    fn upgrading(&self) -> bool {
        self.0.is_some()
    }
    fn transfer(
        &self,
        world: &mut World,
        layer: &ObjectLayer,
        e: xrack_ecs::Entity,
        key: u32,
    ) -> io::Result<bool> {
        let Some((migration, pending, source, map)) = &self.0 else {
            return Ok(false);
        };
        let found = migration.transfer(world, layer, e, key)?;
        let scripted = |map: &WorldMap| {
            map.scene
                .components(key)
                .is_some_and(|data| data.contains_key(logic::NAME))
        };
        Ok(scripted(map)
            && (!found || !scripted(source) || pending.iter().any(|event| event.1 == key)))
    }
}
