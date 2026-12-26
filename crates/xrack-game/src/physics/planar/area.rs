use super::{AreaPhase, CollisionObject, Footprint, Query2D, Space2D, sub};
use crate::{FixedTime, Plugin};
use xrack_ecs::{Component, Entity, Reflect, Schedule, Stage, System, World};

/// Non-solid detector. The observed set belongs to the latest completed
/// simulation step. It never depends on camera visibility or UI layout.
#[derive(Component, Reflect, Clone, Debug, PartialEq, Eq)]
pub struct Area2D {
    pub footprint: Footprint,
    pub monitoring: bool,
    pub monitorable: bool,
    pub bodies: bool,
    pub areas: bool,
    #[ecs(skip)]
    pub(crate) members: Vec<CollisionObject>,
}
impl Default for Area2D {
    fn default() -> Self {
        Self::new(Footprint {
            width: 300,
            depth: 300,
            ..Default::default()
        })
    }
}
impl Area2D {
    pub fn new(footprint: Footprint) -> Self {
        Self {
            footprint,
            monitoring: true,
            monitorable: true,
            bodies: true,
            areas: true,
            members: Vec::new(),
        }
    }
    pub fn members(&self) -> &[CollisionObject] {
        &self.members
    }
    pub fn contains(&self, entity: Entity, area: bool) -> bool {
        self.members
            .iter()
            .any(|m| m.entity == entity && m.area == area)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaEvent2D {
    pub observer: Entity,
    pub target: CollisionObject,
    pub phase: AreaPhase,
}

/// Install after constructing the level. Retain sampled observations on
/// checkpoint resume. Prime manually reconstructed levels from their poses.
pub struct AreaPlugin;
impl Plugin for AreaPlugin {
    fn build(self, world: &mut World, schedule: &mut Schedule) {
        if observing(world) {
            let mut space = Space2D::capture(world);
            if world
                .remove_resource::<crate::physics::checkpoint::Restored>()
                .is_none()
                && world.resource::<FixedTime>().is_some_and(|t| t.tick > 0)
            {
                update(world, &space, false);
                space.changes.commit(world);
            }
            world.insert_resource(space);
        }
        schedule.system(
            "physics.areas",
            &[],
            System::write(|world, _| {
                if world.resource::<Space2D>().is_none() && !observing(world) {
                    return;
                }
                Space2D::with_current(world, |w, space| {
                    if space.changes.needs_query() {
                        update(w, space, true);
                    }
                    space.changes.commit(w);
                });
            })
            .in_stage(Stage::Extract),
        );
    }
}

fn observing(world: &World) -> bool {
    world.query::<Area2D>().next().is_some() || world.query::<super::RayCast2D>().next().is_some()
}

fn update(world: &mut World, next: &Space2D, emit: bool) {
    super::ray::update(world, next, emit);
    if world.query::<Area2D>().next().is_none() {
        return;
    }
    let travel = next.travel();
    let mut observers: Vec<_> = world
        .query::<Area2D>()
        .map(|(e, _)| Space2D::key(world, e, true))
        .collect();
    observers.sort_unstable();
    let mut events = Vec::new();
    for key in observers {
        let observer = key.entity;
        let Some(area) = world.get::<Area2D>(observer) else {
            continue;
        };
        let mut members = Vec::new();
        let mut crossed = Vec::new();
        if area.monitoring
            && let Some(current) = next.entries.get(&key)
        {
            let query = Query2D {
                mask: current.layers.mask,
                exclude: Some(observer),
                areas: area.areas,
                bodies: area.bodies,
                moving_layer: None,
            };
            let last = next.previous(key, current);
            let back = last.map_or([0.; 2], |a| sub(a.center(), current.shape.center()));
            next.visit(current.shape, back, travel, |target, item| {
                if crate::physics::spaces::owner(world, observer)
                    != crate::physics::spaces::owner(world, target.entity)
                    || !query.accepts(target, item)
                {
                    return;
                }
                if current.shape.overlaps(item.shape) {
                    members.push(target);
                } else if let Some(before) = last
                    && let Some(old) = next.previous(target, item)
                    && area.members.binary_search(&target).is_err()
                    && !old.overlaps(before)
                {
                    let travel = sub(item.shape.center(), old.center());
                    let observer_travel = sub(current.shape.center(), before.center());
                    if travel != observer_travel
                        && old.cast_moving(travel, before, observer_travel).is_some()
                    {
                        crossed.push(target);
                    }
                }
            });
        }
        members.sort_unstable();
        if emit {
            crate::physics::layers::area_transitions(
                &area.members,
                &members,
                crossed,
                |target, phase| {
                    events.push(AreaEvent2D {
                        observer,
                        target,
                        phase,
                    })
                },
            );
        }
        if members != area.members
            && let Some(area) = world.get_mut::<Area2D>(observer)
        {
            area.members = members;
        }
    }
    for event in events {
        world.send(event);
    }
}
