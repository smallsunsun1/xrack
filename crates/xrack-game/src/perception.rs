//! Optional targeting for Brain. Positions are planar world coordinates.
//! A target must enter sight to be acquired. An encounter ends at the home
//! leash, not at the much smaller attack radius.
use crate::spatial::SpatialGrid;
use crate::{
    brain::Brain,
    combat::{Attributes, Vitals},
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

type Actors = BTreeMap<u32, Entity>;
#[derive(Default)]
pub(crate) struct SearchPass {
    grid: Option<TargetIndex>,
    nearest: BTreeMap<Entity, u32>,
}
struct TargetIndex {
    grid: SpatialGrid<usize>,
    rows: Vec<(u32, Entity, [f64; 2], u32)>,
}
fn index(world: &World, keys: &Actors) -> TargetIndex {
    let mut grid = SpatialGrid::new(12.);
    let mut rows = Vec::with_capacity(keys.len());
    for (&key, &actor) in keys {
        if key != 0
            && world.has::<Attributes>(actor)
            && let Some(at) = position(world, actor)
            && grid.set(rows.len(), at)
        {
            rows.push((key, actor, at, team(world, actor)));
        }
    }
    TargetIndex { grid, rows }
}

impl SearchPass {
    // Geometry and teams remain stable during the ordered combat loop. A
    // previous attacker may have changed health, so defer the final life check.
    pub(crate) fn prepare(world: &World, keys: &Actors, actors: &[Entity]) -> Self {
        let mut pass = Self::default();
        let budget = xrack_ecs::ComputeBudget::current();
        if actors.len() < 32
            || !crate::worlds::ai_enabled(world)
            || budget.participants() <= budget.busy_helpers() + 1
        {
            return pass;
        }
        let mut jobs = Vec::new();
        for &id in actors {
            let Some(&eyes) = world.get::<Perception>(id) else {
                continue;
            };
            if !crate::play::LocalStep::active(world, id)
                || world
                    .get::<Engagement>(id)
                    .is_some_and(|e| e.target != 0 || e.returning)
                || !world.get::<Brain>(id).is_some_and(|brain| brain.enabled)
                || !world.get::<Vitals>(id).is_some_and(Vitals::alive)
            {
                continue;
            }
            let Some(p) = position(world, id) else {
                continue;
            };
            let home = world.get::<Engagement>(id).copied().unwrap_or(Engagement {
                home_x: p[0],
                home_z: p[1],
                ..Default::default()
            });
            if eyes.valid() && distance(home, p) <= f64::from(eyes.leash) {
                jobs.push((id, p, eyes, home, 0));
            }
        }
        if jobs.len() < 32 {
            return pass;
        }
        let grid = index(world, keys);
        budget.for_each_adaptive(&mut jobs, |(id, p, eyes, home, result)| {
            *result = nearest(world, &grid, *id, *p, (*home, *eyes), false);
        });
        pass.nearest = jobs.into_iter().map(|(id, _, _, _, v)| (id, v)).collect();
        pass.grid = Some(grid);
        pass
    }
}
/// Use the same range and stable tie-breaks regardless of visit order.
fn nearest(
    world: &World,
    index: &TargetIndex,
    id: Entity,
    p: [f64; 2],
    (home, eyes): (Engagement, Perception),
    require_alive: bool,
) -> u32 {
    let sight = f64::from(eyes.sight);
    let mut best = sight;
    let mut selected = 0;
    let faction = team(world, id);
    index
        .grid
        .visit_cells(p.map(|v| v - sight), p.map(|v| v + sight), |slot| {
            let (key, target, at, side) = index.rows[slot];
            let dx = p[0] - at[0];
            let dz = p[1] - at[1];
            if faction == side || dx.abs() > best || dz.abs() > best {
                return;
            }
            let range = dx.hypot(dz);
            if range > best
                || (range == best && selected != 0 && key >= selected)
                || distance(home, at) > f64::from(eyes.leash)
                || (require_alive && !world.get::<Vitals>(target).is_some_and(Vitals::alive))
            {
                return;
            }
            best = range;
            selected = key;
        });
    selected
}

pub(crate) fn acquire(
    world: &mut World,
    id: Entity,
    keys: &BTreeMap<u32, Entity>,
    candidates: &mut SearchPass,
    remaining: &[Entity],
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
        // No second scan, allocation or worker wakeup while everyone keeps
        // their target. Only actors yet to act can benefit from this batch.
        if candidates.grid.is_none() {
            *candidates = SearchPass::prepare(world, keys, remaining);
        }
        state.target = match candidates.nearest.get(&id).copied() {
            Some(0) => 0,
            Some(key)
                if keys
                    .get(&key)
                    .is_some_and(|&target| hostile(world, id, target, state, eyes)) =>
            {
                key
            }
            _ => {
                let grid = candidates.grid.get_or_insert_with(|| index(world, keys));
                nearest(world, grid, id, p, (state, eyes), true)
            }
        };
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

#[test]
fn batched_search_rechecks_a_kill_before_committing_the_next_target() {
    use crate::{GameApp, map::Placement};
    use std::{num::NonZeroUsize, time::Duration};
    let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
    let mut ids = Vec::new();
    let mut keys = Actors::new();
    for n in 1..=66 {
        let x = if n <= 64 {
            0.
        } else if n == 65 {
            -1.
        } else {
            1.
        };
        let attrs = Attributes::default();
        let actor = app.world.spawn((
            Placement {
                id: n,
                kind: "unit".into(),
                at: [0, 0],
            },
            LocalTransform::at(x, 0., 0.),
            attrs,
            Vitals::full(attrs),
            Faction {
                team: u32::from(n > 64),
            },
        ));
        if n <= 64 {
            app.world.insert(actor, Perception::default()).unwrap();
            app.world
                .insert(actor, Brain::default())
                .map_err(|_| ())
                .unwrap();
            ids.push(actor);
        }
        keys.insert(n, actor);
    }
    app.propagate();
    let budget = xrack_ecs::ComputeBudget::new(NonZeroUsize::new(4).unwrap());
    let mut pass = budget.run(|| SearchPass::prepare(&app.world, &keys, &ids));
    if budget.participants() > 1 {
        assert_eq!(pass.nearest.len(), 64);
    }
    assert_eq!(
        acquire(&mut app.world, ids[0], &keys, &mut pass, &ids, 0.02),
        Some(EntityRef::new(65))
    );
    let mut retained = SearchPass::default();
    assert_eq!(
        acquire(&mut app.world, ids[0], &keys, &mut retained, &ids, 0.02),
        Some(EntityRef::new(65))
    );
    assert!(retained.grid.is_none() && retained.nearest.is_empty());
    app.world.get_mut::<Vitals>(keys[&65]).unwrap().health = 0;
    assert_eq!(
        acquire(&mut app.world, ids[1], &keys, &mut pass, &ids, 0.02),
        Some(EntityRef::new(66))
    );
    app.world.get_mut::<Vitals>(keys[&66]).unwrap().health = 0;
    assert_eq!(
        acquire(&mut app.world, ids[2], &keys, &mut pass, &ids, 0.02),
        None
    );
    assert_eq!(
        app.world
            .current_events::<TargetChanged>()
            .iter()
            .map(|e| e.target)
            .collect::<Vec<_>>(),
        [65, 66]
    );
}
