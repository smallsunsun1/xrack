//! Optional targeting for Brain. Positions are planar world coordinates.
//! A target must enter sight to be acquired. An encounter ends at the home
//! leash, not at the much smaller attack radius.
use crate::spatial::SpatialGrid;
use crate::{
    brain::Brain,
    combat::{self, Attributes, Vitals},
    transform::{GlobalTransform, LocalTransform},
};
use std::collections::BTreeMap;
use xrack_ecs::{Component, Entity, EntityRef, Reflect, World};

/// Unmarked actors are on team zero.
#[derive(Clone, Copy, Default, Debug, Component, Reflect)]
pub struct Faction {
    pub team: u32,
}

#[derive(Clone, Copy, Debug, Component, Reflect)]
pub struct Perception {
    #[inspect(min = 1, max = 10000)]
    pub sight: u32,
    #[inspect(min = 1, max = 10000)]
    pub leash: u32,
}
impl Default for Perception {
    fn default() -> Self {
        Self {
            sight: 12,
            leash: 18,
        }
    }
}
impl Perception {
    pub fn valid(self) -> bool {
        self.sight > 0 && self.leash >= self.sight && self.leash <= 10_000
    }
}

/// Written once on acquisition or a target change. A lost placement is a
/// normal event, so the soft target ID never owns the target's lifetime.
#[derive(Clone, Copy, Debug, Default, Component, Reflect)]
pub struct Engagement {
    pub home_x: f64,
    pub home_z: f64,
    pub target: u32,
    pub returning: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct TargetChanged {
    pub actor: Entity,
    pub previous: u32,
    pub target: u32,
}

fn position(world: &World, id: Entity) -> Option<[f64; 2]> {
    let p = world.get::<GlobalTransform>(id)?.current.origin();
    Some([p.x, p.z])
}
fn distance(home: Engagement, p: [f64; 2]) -> f64 {
    (home.home_x - p[0]).hypot(home.home_z - p[1])
}
fn team(world: &World, id: Entity) -> u32 {
    world.get::<Faction>(id).map_or(0, |f| f.team)
}

fn hostile(world: &World, id: Entity, target: Entity, home: Engagement, eyes: Perception) -> bool {
    id != target
        && world.has::<Attributes>(target)
        && world.get::<Vitals>(target).is_some_and(Vitals::alive)
        && team(world, id) != team(world, target)
        && position(world, target).is_some_and(|p| distance(home, p) <= f64::from(eyes.leash))
}
pub(crate) fn retains(world: &World, id: Entity, other: Entity) -> bool {
    let (Some(eyes), Some(home)) = (world.get::<Perception>(id), world.get::<Engagement>(id))
    else {
        return false;
    };
    world.get::<Brain>(id).is_some_and(|b| b.enabled)
        && position(world, id).is_some_and(|p| distance(*home, p) <= f64::from(eyes.leash))
        && hostile(world, id, other, *home, *eyes)
}

/// Stable placement order breaks ties regardless of archetype iteration order.
pub(crate) fn acquire(
    world: &mut World,
    id: Entity,
    keys: &BTreeMap<u32, Entity>,
    candidates: &mut Option<SpatialGrid<u32>>,
    dt: f64,
) -> Option<EntityRef> {
    let eyes = *world.get::<Perception>(id)?;
    let brain = world.get::<Brain>(id)?;
    let speed = brain.speed;
    let enabled =
        brain.enabled && eyes.valid() && world.get::<Vitals>(id).is_some_and(Vitals::alive);
    let p = position(world, id)?;
    let mut state = world.get::<Engagement>(id).copied().unwrap_or(Engagement {
        home_x: p[0],
        home_z: p[1],
        ..Default::default()
    });
    let before = state.target;
    let away = distance(state, p);
    if state.returning && away < 0.05 {
        state.returning = false;
    }
    if !enabled
        || away > f64::from(eyes.leash)
        || state.target != 0
            && !keys
                .get(&state.target)
                .is_some_and(|&target| hostile(world, id, target, state, eyes))
    {
        state.target = 0;
        state.returning = away >= 0.05;
    }
    if enabled && !state.returning && state.target == 0 {
        // Build once per decision pass, and only when a guard needs a new
        // target. A target may have died since another guard queried the grid.
        let grid = candidates.get_or_insert_with(|| {
            let mut grid = SpatialGrid::new(12.);
            for (&key, &actor) in keys {
                if key != 0
                    && world.has::<Attributes>(actor)
                    && let Some(at) = position(world, actor)
                {
                    grid.set(key, at);
                }
            }
            grid
        });
        let sight = f64::from(eyes.sight);
        let mut best = f64::INFINITY;
        grid.visit(p.map(|v| v - sight), p.map(|v| v + sight), |key| {
            let Some(&target) = keys.get(&key) else {
                return;
            };
            if hostile(world, id, target, state, eyes)
                && let Some(range) = combat::distance(world, id, target)
                && range <= sight
                && (range < best || range == best && key < state.target)
            {
                best = range;
                state.target = key;
            }
        });
    }
    if enabled && state.returning {
        move_towards(
            world,
            id,
            [state.home_x, state.home_z],
            speed,
            dt,
            false,
            0.,
        );
    }
    if before != state.target {
        world.send(TargetChanged {
            actor: id,
            previous: before,
            target: state.target,
        });
    }
    if world
        .get::<Engagement>(id)
        .is_none_or(|s| s.target != state.target || s.returning != state.returning)
    {
        let _ = world.insert(id, state);
    }
    (state.target != 0).then(|| EntityRef::new(state.target))
}

pub(crate) fn move_towards(
    world: &mut World,
    id: Entity,
    to: [f64; 2],
    speed: u32,
    dt: f64,
    withdraw: bool,
    stop: f64,
) {
    if world.parent(id).is_some() || dt <= 0. {
        return;
    }
    if crate::pursuit::request(world, id, to, speed, withdraw, stop) {
        return;
    }
    let Some(at) = world.get::<LocalTransform>(id) else {
        return;
    };
    let p = at.0.origin();
    let (dx, dz) = (to[0] - p.x, to[1] - p.z);
    let distance = dx.hypot(dz);
    if !distance.is_finite() || distance <= 1e-8 {
        return;
    }
    let step = f64::from(speed) * dt;
    let amount = if withdraw {
        -step
    } else {
        step.min((distance - stop).max(0.))
    };
    let (x, z) = (amount * dx / distance, amount * dz / distance);
    if let Some(motor) = world.get_mut::<crate::physics::CharacterMotor>(id) {
        motor.velocity[0] = x / dt;
        motor.velocity[2] = z / dt;
    } else if let Some(at) = world.get_mut::<LocalTransform>(id) {
        let mut matrix = at.0.coefficients();
        matrix[9] += x;
        matrix[11] += z;
        at.0 = xrack_runtime::scene3d::Transform3D::from_coefficients(matrix);
    }
}
