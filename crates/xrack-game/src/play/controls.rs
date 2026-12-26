//! The player, Studio and native hosts deliver the same local inputs.
//! A script only observes its actor's named actions during a simulation step.
use super::{EditError, Registry};
use crate::activity::{ActionChanged, InputActions};

pub(super) fn expose(r: &mut Registry) -> Result<(), EditError> {
    for (name, query) in [
        (
            "has-action",
            InputActions::has_action as fn(&InputActions, &str) -> bool,
        ),
        ("action-held", InputActions::held),
        ("action-pressed", InputActions::just_pressed),
        ("action-released", InputActions::just_released),
    ] {
        r.register_query::<InputActions, (String,), bool>(
            "InputActions",
            name,
            &["name"],
            move |input, (name,)| Ok(query(input, &name)),
        )?;
    }
    r.register_query::<InputActions, (String,), f64>(
        "InputActions",
        "action-strength",
        &["name"],
        |a, (name,)| Ok(a.strength(&name)),
    )?;
    r.register_query::<InputActions, (String, String), f64>(
        "InputActions",
        "action-axis",
        &["negative", "positive"],
        |a, (negative, positive)| Ok(a.axis(&negative, &positive)),
    )?;
    r.register_query::<InputActions, (String, String, String, String), [f64; 3]>(
        "InputActions",
        "action-vector",
        &["left", "right", "up", "down"],
        |a, (left, right, up, down)| {
            let [x, z] = a.vector(&left, &right, &up, &down);
            Ok([x, 0., z])
        },
    )?;
    for (name, movement) in [("input-movement", true), ("input-look", false)] {
        r.register_query::<InputActions, (), [f64; 3]>(
            "InputActions",
            name,
            &[],
            move |input, ()| {
                let frame = input.frame();
                let axis = if movement { frame.movement } else { frame.look };
                Ok([axis.x, axis.y, axis.z])
            },
        )?;
    }
    r.register_event::<InputActions, ActionChanged, (String, bool)>(
        "InputActions",
        "action-changed",
        &["name", "down"],
        |event| Some((event.actor, (event.name.clone(), event.down))),
    )
}

pub(super) fn clearance(world: &super::World, actor: xrack_ecs::Entity) -> f64 {
    let collider = world
        .get::<super::Collider>(actor)
        .copied()
        .map_or(0., super::Collider::extent);
    collider.max(
        world
            .get::<super::TopDownController>(actor)
            .map_or(0., super::TopDownController::clearance),
    )
}

/// Direct movement replaces the actor's current destination even when a
/// wall prevents motion. Releasing a control must not revive an old order.
pub(super) fn walk(
    map: &super::WorldMap,
    world: &mut super::World,
) -> Vec<crate::navigation::SlideCollision> {
    use super::{
        Destination, LocalTransform, Placement, STEP, SquadGoal, TopDownController, Vitals,
    };
    use crate::{
        navigation::{GroundAgent, SlideCollision, StepMotion},
        physics::Space2D,
    };
    let mut actors = Vec::new();
    let take_over = world
        .query::<crate::activity::CharacterController3D>()
        .filter_map(|(e, _)| {
            if !super::LocalStep::active(world, e) {
                return None;
            }
            (world.get::<InputActions>(e)?.pending_movement() != [0.; 2]).then_some(e)
        })
        .collect::<Vec<_>>();
    for actor in take_over {
        world.remove::<Destination>(actor);
        world.remove::<SquadGoal>(actor);
    }
    for (actor, drive) in world.query_mut::<TopDownController>() {
        drive.motion = StepMotion::default();
        actors.push(actor);
    }
    actors.extend(
        world
            .without::<Destination, TopDownController>()
            .filter_map(|(e, d)| d.guarded.then_some(e)),
    );
    actors.sort_unstable_by_key(|&e| (world.get::<Placement>(e).map(|p| p.id), e));
    let mut slides = Vec::new();
    if actors.is_empty() {
        return slides;
    }
    Space2D::with_current(world, |world, space| {
        for actor in actors {
            if !super::LocalStep::active(world, actor) {
                continue;
            }
            if world.has::<crate::physics::Rider>(actor)
                || world
                    .get::<Vitals>(actor)
                    .is_some_and(|v| !v.alive() || v.casting > 0 || v.hurt > 0)
            {
                continue;
            }
            let controller = world.get::<TopDownController>(actor).copied();
            let direct = controller
                .zip(world.get::<InputActions>(actor))
                .and_then(|(c, input)| {
                    c.movement(
                        input,
                        STEP * u32::from(super::LocalStep::count(world, actor)),
                    )
                });
            if direct.is_some() {
                world.remove::<Destination>(actor);
                world.remove::<SquadGoal>(actor);
            } else if !world.get::<Destination>(actor).is_some_and(|d| d.guarded) {
                continue;
            }
            let Some(origin) = world.get::<LocalTransform>(actor).map(|t| t.0.origin()) else {
                continue;
            };
            let start = [origin.x, origin.z];
            let Some(agent) = GroundAgent::for_actor(world, actor, clearance(world, actor)) else {
                continue;
            };
            let delta = if let Some(delta) = direct {
                delta
            } else {
                let Some(dest) = world.get_mut::<Destination>(actor) else {
                    continue;
                };
                if dest.retry != 0 {
                    dest.retry -= 1;
                    continue;
                }
                if dest.next() == start {
                    continue;
                }
                if agent.obstacle(space, dest.next()).is_some() {
                    let Some(path) = agent.route(map, space, dest.goal) else {
                        // Retain the order behind a temporarily closed gate.
                        dest.retry = 9;
                        continue;
                    };
                    *dest = Destination::from_path(dest.goal, path, true);
                }
                let next = controller.map_or_else(
                    || super::walk_step(start, dest.next()),
                    |c| c.approach(start, dest.next(), STEP),
                );
                [next[0] - start[0], next[1] - start[1]]
            };
            let Some(result) = agent.move_and_slide(map, space, delta) else {
                continue;
            };
            let [x, z] = result.position;
            if let Some(pose) = world.get_mut::<LocalTransform>(actor) {
                pose.set_position(x, origin.y, z);
            }
            space.moved(world, actor);
            if let Some(drive) = world.get_mut::<TopDownController>(actor) {
                drive.motion = StepMotion {
                    velocity: [
                        (x - origin.x) / STEP.as_secs_f64(),
                        (z - origin.z) / STEP.as_secs_f64(),
                    ],
                    first_hit: result.hits.first().copied(),
                    collisions: result.hits.len(),
                };
            }
            slides.extend(
                result
                    .hits
                    .into_iter()
                    .map(|hit| SlideCollision { actor, hit }),
            );
        }
    });
    slides
}
