//! Only the fixed-step pipeline chooses the order. Drivers supply optional
//! external inputs, window-aware stepping and the actor VM.
use super::*;
use crate::GameError;

pub struct SceneAccess<'a> {
    pub app: &'a mut GameApp<PhysicsBridge>,
    pub scene: &'a WorldMap,
    pub layer: &'a ObjectLayer,
    pub systems: &'a mut SceneSystems,
    pub registry: &'a Registry,
}
pub trait SceneHost {
    fn access(&mut self) -> SceneAccess<'_>;
    fn wants_seconds(&self) -> bool {
        true
    }
    fn inputs(&mut self) -> Result<(), GameError> {
        Ok(())
    }
    fn simulate(&mut self) -> Result<(), GameError> {
        self.access().app.step()
    }
    fn actor_events(&mut self) -> Result<(), GameError> {
        Ok(())
    }
    fn committed(&mut self) -> Result<(), GameError> {
        Ok(())
    }
}

pub fn step_scene(host: &mut impl SceneHost) -> Result<(), GameError> {
    let committed = host.access().app.time();
    host.access().app.validate_tick()?;
    let mut finished = false;
    let result = (|| {
        let (next, slides) = prepare_scene(host)?;
        crate::session::after_simulation(host.simulate(), || {
            finish_scene(host, next, slides)?;
            finished = true;
            Ok(())
        })
    })();
    if !finished {
        host.access().app.fail_tick(committed);
    }
    result
}

pub fn prepare_scene(
    host: &mut impl SceneHost,
) -> Result<(FixedTime, Vec<crate::navigation::SlideCollision>), GameError> {
    let app = host.access().app;
    app.ensure_committed()?;
    let next = app.time().next_tick()?;
    crate::physics::assign_spaces(&mut app.world)?;
    host.inputs()?;
    let frame = host.access();
    frame
        .systems
        .time
        .domains(&mut frame.app.world, next.tick, true);
    if let Some(film) = &frame.scene.scene.cinematic
        && film.autoplay
        && film.actors.values().any(|a| !a.fields.is_empty())
    {
        film.apply_at(
            frame.registry,
            &mut frame.app.world,
            |id| frame.layer.entity(id),
            |world, e| {
                let mut clock = next;
                let steps = LocalStep::count(world, e);
                clock.tick = match world.get::<LocalStep>(e) {
                    Some(local) if !local.advances => return None,
                    Some(local) => local.tick,
                    None => frame.systems.time.film_tick(next.tick),
                };
                film.frame_at(clock.elapsed_ms()).or_else(|| {
                    clock.tick = clock.tick.saturating_sub(steps.into());
                    film.frame_at(clock.elapsed_ms())
                        .map(|_| f64::from(film.end))
                })
            },
        )
        .map_err(|e| GameError::Host(e.to_string()))?;
    }
    let slides = frame
        .systems
        .prepare_movement(frame.scene, &mut frame.app.world)?;
    Ok((next, slides))
}

pub fn finish_scene(
    host: &mut impl SceneHost,
    next: FixedTime,
    slides: Vec<crate::navigation::SlideCollision>,
) -> Result<(), GameError> {
    let seconds = host.wants_seconds();
    let frame = host.access();
    if frame.app.time() != next {
        return Err(GameError::Host(
            "Scene driver did not advance one fixed step".into(),
        ));
    }
    frame
        .systems
        .dispatch(frame.app, frame.scene, frame.layer, seconds, slides)?;
    host.actor_events()?;
    SceneSystems::collect_stats(&mut host.access().app.world);
    host.committed()
}
