//! Navigation for AI intents. Terrain and obstacle data use the same mesh
//! as squad orders. Steer agents as a batch before writing their motors.
use crate::{
    FixedTime,
    combat::Vitals,
    navigation::{Agent, steer},
    physics::CharacterMotor,
    squad::SquadNavigation,
    transform::LocalTransform,
};
use xrack_ecs::{Component, Entity, Reflect, Resource, World};
use xrack_runtime::{Point3D, Vector3D};

#[derive(Component, Reflect, Debug, Clone, Copy)]
pub struct Pursuit {
    pub enabled: bool,
}
impl Default for Pursuit {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Component, Reflect, Default, Clone)]
pub struct Corridor {
    revision: i64,
    goal: [f64; 2],
    path: Vec<[f64; 2]>,
    next: usize,
    retry: u64,
}

#[derive(Resource)]
pub struct PursuitMesh {
    navigation: SquadNavigation,
    ready: bool,
    intents: Vec<(Entity, Agent)>,
}
impl PursuitMesh {
    pub fn new(navigation: SquadNavigation) -> Self {
        Self {
            navigation,
            ready: false,
            intents: Vec::new(),
        }
    }
    fn clear(&self, from: [f64; 2], delta: [f64; 2]) -> bool {
        if !self.ready {
            return false;
        }
        let mesh = &self.navigation.mesh;
        let point = |p: [f64; 2]| Point3D::new(p[0], 0., p[1]);
        let origin = mesh.ground_location(point(from), 0.04);
        if !origin.valid {
            return false;
        }
        if mesh.allows_ground_step(&origin, Vector3D::new(delta[0], 0., delta[1])) {
            return true;
        }
        // At a grid vertex the deterministic first face can have a blocked
        // neighbor on the outgoing edge. Traverse the same segment from the
        // other end before rejecting a legal tangent. Neither pass may skip
        // a blocked triangle.
        let to = mesh.ground_location(point([from[0] + delta[0], from[1] + delta[1]]), 0.04);
        to.valid && mesh.allows_ground_step(&to, Vector3D::new(-delta[0], 0., -delta[1]))
    }
}

/// Prepare obstacle data before the first manual command or a fixed step.
pub fn refresh(w: &mut World) {
    if let Some(mut space) = w.remove_resource::<PursuitMesh>() {
        // Combatants are moving peers. Baking a target's own collider would
        // hide its destination triangle and make the route unsolvable.
        let mobile: Vec<_> = w.query::<Vitals>().map(|(e, _)| e).collect();
        space.ready = space.navigation.refresh(w, &mobile).is_ok();
        space.intents.clear();
        w.insert_resource(space);
    }
}
fn at(w: &World, id: Entity) -> Option<[f64; 2]> {
    let p = w.get::<LocalTransform>(id)?.0.origin();
    Some([p.x, p.z])
}
fn enabled(w: &World, id: Entity) -> bool {
    w.get::<Pursuit>(id).is_some_and(|a| a.enabled)
}
pub(crate) fn clear_shot(w: &World, id: Entity, target: Entity) -> bool {
    if !enabled(w, id) {
        return true;
    }
    let Some(space) = w.resource::<PursuitMesh>() else {
        return false;
    };
    let (Some(p), Some(q)) = (
        at(w, id),
        w.get::<crate::transform::GlobalTransform>(target)
            .map(|v| v.current.origin()),
    ) else {
        return false;
    };
    space.clear(p, [q.x - p[0], q.z - p[1]])
}
pub(crate) fn allows_flight(w: &World, id: Entity, from: [f64; 2], delta: [f64; 2]) -> bool {
    !enabled(w, id)
        || w.resource::<PursuitMesh>()
            .is_some_and(|s| s.clear(from, delta))
}

pub(crate) fn clip_displacement(w: &World, p: [f64; 2], delta: [f64; 2]) -> [f64; 2] {
    let Some(space) = w.resource::<PursuitMesh>() else {
        return delta;
    };
    if space.clear(p, delta) {
        return delta;
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..12 {
        let mid = (lo + hi) * 0.5;
        if space.clear(p, delta.map(|v| v * mid)) {
            lo = mid
        } else {
            hi = mid
        }
    }
    delta.map(|v| v * lo)
}

fn waypoint(w: &mut World, id: Entity, p: [f64; 2], to: [f64; 2]) -> Option<[f64; 2]> {
    let space = w.resource::<PursuitMesh>()?;
    if !space.ready {
        return None;
    }
    let tick = w.resource::<FixedTime>()?.tick;
    let revision = space.navigation.mesh.revision();
    let replan = w.get::<Corridor>(id).is_none_or(|r| {
        r.revision != revision
            || (r.goal[0] - to[0]).hypot(r.goal[1] - to[1]) > 0.5
            || (r.next >= r.path.len() && tick >= r.retry)
    });
    if replan {
        let path = space
            .navigation
            .route(w, id, to)
            .map(|goal| goal.path)
            .unwrap_or_default();
        let _ = w.insert(
            id,
            Corridor {
                revision,
                goal: to,
                path,
                next: 0,
                retry: tick.saturating_add(12),
            },
        );
    }
    let route = w.get_mut::<Corridor>(id)?;
    while let Some(&pt) = route.path.get(route.next) {
        // Do not skip a portal corner just because it is less than one
        // step away. The following segment can start behind a blocked cell.
        if (pt[0] - p[0]).hypot(pt[1] - p[1]) > 1e-7 {
            return Some(pt);
        }
        route.next += 1;
    }
    None
}

/// Return true when navigation owns this actor, even if no route exists.
pub(crate) fn request(
    w: &mut World,
    id: Entity,
    to: [f64; 2],
    speed: u32,
    withdraw: bool,
    stop: f64,
) -> bool {
    if !enabled(w, id) {
        return false;
    }
    let Some(p) = at(w, id) else { return true };
    let Some(dt) = w
        .resource::<FixedTime>()
        .map(|t| t.delta.as_secs_f64())
        .filter(|dt| *dt > 0.)
    else {
        return true;
    };
    let Some(space) = w.resource::<PursuitMesh>() else {
        return true;
    };
    let direct = space.clear(p, [to[0] - p[0], to[1] - p[1]]);
    let (goal, stop) = if direct || withdraw {
        if w.has::<Corridor>(id) {
            w.remove::<Corridor>(id);
        }
        (to, stop)
    } else {
        let Some(next) = waypoint(w, id, p, to) else {
            return true;
        };
        (next, 0.)
    };
    let (x, z) = (goal[0] - p[0], goal[1] - p[1]);
    let distance = x.hypot(z);
    if distance <= 1e-8 {
        return true;
    }
    let speed = f64::from(speed).min((distance - stop).max(0.) / dt);
    let factor = if withdraw {
        -speed / distance
    } else {
        speed / distance
    };
    let radius = w.get::<CharacterMotor>(id).map_or(0.35, |m| m.radius);
    let agent = Agent {
        position: [p[0], 0., p[1]],
        velocity: [x * factor, 0., z * factor],
        speed,
        radius,
    };
    if let Some(space) = w.resource_mut::<PursuitMesh>() {
        space.intents.push((id, agent));
    }
    true
}
pub(crate) fn integrate(w: &mut World) {
    let Some(time) = w.resource::<FixedTime>().copied() else {
        return;
    };
    let Some(space) = w.resource_mut::<PursuitMesh>() else {
        return;
    };
    if space.intents.is_empty() {
        return;
    }
    let mut intents = std::mem::take(&mut space.intents);
    let dt = time.delta.as_secs_f64();
    let agents: Vec<_> = intents.iter().map(|v| v.1).collect();
    if let Some(moves) = steer(&agents, 0.35) {
        for ((id, agent), velocity) in intents.drain(..).zip(moves) {
            if w.get::<Vitals>(id).is_some_and(|v| !v.alive()) {
                continue;
            }
            let p = [agent.position[0], agent.position[2]];
            let delta = clip_displacement(w, p, [velocity[0] * dt, velocity[2] * dt]);
            if let Some(motor) = w.get_mut::<CharacterMotor>(id) {
                motor.velocity[0] = delta[0] / dt;
                motor.velocity[2] = delta[1] / dt;
            } else if let Some(t) = w.get_mut::<LocalTransform>(id) {
                t.set_position(p[0] + delta[0], t.0.origin().y, p[1] + delta[1]);
            }
        }
    }
    intents.clear();
    if let Some(space) = w.resource_mut::<PursuitMesh>() {
        space.intents = intents;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        GameApp, GameError,
        brain::{Brain, BrainPlugin},
        combat::{Attributes, CombatPlugin, Skill},
        map::Placement,
        perception::{Faction, Perception},
        physics::{Body, BodyMode, Shape},
    };
    use std::time::Duration;
    fn arena(open: impl Fn([f64; 2]) -> bool) -> Result<(GameApp, Entity, Entity), GameError> {
        let mut app = GameApp::new(Duration::from_millis(20))?;
        let guard = app.world.spawn((
            Placement {
                id: 1,
                kind: "guard".into(),
                at: [0, 0],
            },
            LocalTransform::at(-5., 0., 0.),
            Attributes::default(),
            Skill {
                range: 2,
                ..Default::default()
            },
            Brain {
                speed: 5,
                ..Default::default()
            },
        ));
        app.world.insert(guard, Faction { team: 1 }).unwrap();
        app.world
            .insert(
                guard,
                Perception {
                    sight: 14,
                    leash: 16,
                },
            )
            .unwrap();
        app.world.insert(guard, Pursuit::default()).unwrap();
        let hero = app.world.spawn((
            Placement {
                id: 2,
                kind: "hero".into(),
                at: [0, 0],
            },
            LocalTransform::at(5., 0., 0.),
            Attributes::default(),
        ));
        app.world.insert_resource(PursuitMesh::new(
            SquadNavigation::bake([16., 12.], open).unwrap(),
        ));
        app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
        Ok((app, guard, hero))
    }
    #[test]
    fn guard_routes_around_wall_before_attacking() -> Result<(), GameError> {
        let (mut game, guard, hero) = arena(|[x, z]| x.abs() > 1. || z.abs() > 1.8)?;
        // 0.75-unit cells with centers inside the blocked region put the
        // walkable edge at z = +/-1.5. Require a real crossing on that edge
        // or outside it, including the case of a tangent route.
        let mut crossing = None;
        for _ in 0..220 {
            game.step()?;
            let [x, z] = at(&game.world, guard).unwrap();
            assert!(x.abs() >= 0.7 || z.abs() >= 1.5, "{x},{z}");
            if x.abs() < 0.25 {
                crossing = Some([x, z]);
            }
            if game.world.get::<Vitals>(hero).unwrap().health < 100 {
                assert!(
                    crossing.is_some_and(|[_, z]| z.abs() >= 1.5) && x > 2.5,
                    "crossing={crossing:?}, hit at {x},{z}"
                );
                eprintln!("guard crossed at {crossing:?}, first hit at {x:.3},{z:.3}");
                return Ok(());
            }
        }
        panic!("guard stuck at {:?}", at(&game.world, guard));
    }
    #[test]
    fn moving_wall_invalidates_the_corridor_and_blocks_hits_and_pushes() -> Result<(), GameError> {
        let (mut game, guard, hero) = arena(|_| true)?;
        game.world.get_mut::<Skill>(guard).unwrap().range = 15;
        let block = game.world.spawn((
            Placement {
                id: 3,
                kind: "wall".into(),
                at: [0, 0],
            },
            LocalTransform::at(0., 0., 0.),
            Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(2., 2., 14.))),
        ));
        game.propagate();
        for _ in 0..6 {
            game.step()?;
        }
        assert_eq!(game.world.get::<Vitals>(hero).unwrap().health, 100);
        assert!(at(&game.world, guard).unwrap()[0] < -1.);
        assert!(clip_displacement(&game.world, [-5., 0.], [10., 0.])[0] < 5.);
        game.world
            .get_mut::<LocalTransform>(block)
            .unwrap()
            .set_position(0., 0., 20.);
        game.propagate();
        game.step()?;
        assert!(game.world.get::<Vitals>(hero).unwrap().health < 100);
        Ok(())
    }
}
