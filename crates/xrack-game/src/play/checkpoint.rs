//! Checkpoint format and identity checks shared by authored hosts.
//! Campaign routing and script debugger state are supplied by the owner.
use super::*;
use crate::{
    GameModules,
    save::{ResourceSchema, RestoredScene, SceneSave},
};
use std::borrow::Cow;

pub fn restore_scene(
    source: &WorldMap,
    save: &SceneSave,
    modules: &GameModules<PhysicsBridge>,
) -> io::Result<RestoredScene> {
    let mut data = save.restore(source, &modules.checkpoint_registry()?)?;

    data.restore_resource::<Facts>("facts")?;
    data.restore_resource::<SessionStats>("session")?;
    if data.time.delta != STEP {
        return Err(invalid("Save uses another timestep"));
    }

    Ok(data)
}
pub fn validate_upgrade<'a>(
    layout: &WorldMap,
    previous: &'a WorldMap,
    next: &WorldMap,
    registry: &Registry,
    effective: impl FnOnce() -> io::Result<Cow<'a, WorldMap>>,
) -> io::Result<()> {
    // Saves keep the authored revision and the resolved roster separately.
    // A schema upgrade can change field names without spawning an actor.
    // Round-trip only the authored rows, never the mutable checkpoint.
    let normalized = if *layout != *previous {
        let effective = effective()?;
        let (world, layer) = effective.instantiate_world(registry)?;
        Some(effective.capture_world_components(registry, &world, &layer)?)
    } else {
        None
    };
    if *layout != *normalized.as_ref().unwrap_or(previous)
        || previous.tiles != next.tiles
        || previous.tile_size != next.tile_size
    {
        return Err(invalid(
            "Save upgrade requires the original roster and level dimensions",
        ));
    }
    let targets: BTreeMap<_, _> = next.objects.iter().map(|o| (o.id, &o.kind)).collect();
    for object in &previous.objects {
        if targets.get(&object.id).copied() != Some(&object.kind) {
            return Err(io::Error::other(format!(
                "Missing or repurposed saved object {}",
                object.id
            )));
        }
    }

    Ok(())
}
impl SceneSystems {
    pub fn restore_pending(&mut self, layer: &ObjectLayer, ids: &[u32]) {
        self.pending_ready = ids
            .iter()
            .filter_map(|&id| Some(Ready(layer.entity(id)?, id)))
            .collect();
    }
    /// Called after the live ownership index has been rebuilt. Restore never
    /// drains this queue or delivers its ready events ahead of the clock.
    pub fn restore_orders(
        &mut self,
        app: &mut GameApp<PhysicsBridge>,
        map: &WorldMap,
        layer: &ObjectLayer,
        save: &SceneSave,
    ) -> io::Result<()> {
        save.scene_time.validate(map)?;
        self.time = save.scene_time.clone();
        // Expose the restored local frames before the first draw. Do not
        // spend a fractional pulse or emit a tick while loading a save.
        if !self.time.clocks.is_empty() {
            let tick = app.time().tick;
            self.time.domains(&mut app.world, tick, false);
        }
        self.restore_pending(layer, save.pending_activation());
        for command in &save.pending_roster {
            command.validate()?;
            roster::queue_order(&mut app.world, map, layer, command)?;
        }
        Ok(())
    }
    pub fn checkpoint(
        &self,
        source: &WorldMap,
        scene: &WorldMap,
        layer: &ObjectLayer,
        app: &GameApp<PhysicsBridge>,
        checkpoint: &Registry,
        resources: &ResourceSchema,
    ) -> io::Result<SceneSave> {
        let mut save =
            SceneSave::capture_live(source, scene, layer, &app.world, checkpoint, app.time())?;
        save.pending_roster = roster::pending_orders(&app.world);
        save.scene_time = self.time.clone();
        save.capture_resource::<SessionStats>(&app.world, "session")?;
        save.capture_resource::<Facts>(&app.world, "facts")?;
        save.capture_registered(&app.world, resources)?;
        if !self.pending_ready.is_empty() {
            save.set_pending_activation(self.pending_ready.iter().map(|r| r.1).collect())?;
        }
        Ok(save)
    }
}
impl SceneWorld {
    pub fn checkpoint(
        &self,
        source: &WorldMap,
        modules: &GameModules<PhysicsBridge>,
    ) -> io::Result<SceneSave> {
        self.systems.checkpoint(
            source,
            &self.scene,
            &self.layer,
            &self.app,
            &modules.checkpoint_registry()?,
            modules.resources(),
        )
    }
    pub fn restore(
        source: &WorldMap,
        save: &SceneSave,
        modules: &GameModules<PhysicsBridge>,
    ) -> io::Result<Self> {
        let data = restore_scene(source, save, modules)?;
        let mut live = Self::assemble(
            &data.map,
            data.world,
            data.layer,
            modules,
            Some((data.time, &data.resources)),
            (),
        )?;
        if let Some(original) = save.captured_layout()? {
            original.validate_components(modules.registry())?;
            live.scene = original;
        }
        live.systems
            .restore_orders(&mut live.app, &live.scene, &live.layer, save)?;
        SceneSystems::prepare_pursuit(&live.scene, &mut live.app.world)?;
        Ok(live)
    }
}
