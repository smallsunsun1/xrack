//! Shared masks for ground navigation, area detection and Rapier bodies.
use xrack_ecs::{Component, Entity, EntityRef, Reflect, World};

/// Shared by all scene probes. Hierarchy membership follows the live
/// world. Explicit exclusions use remappable placement references.
#[derive(Reflect, Clone, Debug, PartialEq, Eq)]
pub struct RayFilter {
    #[inspect(label = "Exclude parent")]
    pub exclude_parent: bool,
    #[inspect(label = "Excluded objects")]
    pub exceptions: Vec<EntityRef>,
}
impl Default for RayFilter {
    fn default() -> Self {
        Self {
            exclude_parent: true,
            exceptions: Vec::new(),
        }
    }
}
impl RayFilter {
    pub fn valid(&self) -> bool {
        self.exceptions.len() <= xrack_ecs::MAX_LIST_ITEMS
            && self
                .exceptions
                .iter()
                .enumerate()
                .all(|(i, target)| target.id().is_some() && !self.exceptions[..i].contains(target))
    }
    pub fn contains(&self, id: u32) -> bool {
        id != 0 && self.exceptions.contains(&EntityRef::new(id))
    }
    /// The same exclusion applies to a placement's area and solid. Adding
    /// or removing it twice is idempotent. The generated ground has no ID.
    pub fn set_exception(&mut self, id: u32, excluded: bool) -> Result<(), &'static str> {
        if id == 0 {
            return Err("Choose a positive placement ID");
        }
        let target = EntityRef::new(id);
        if !excluded {
            self.exceptions.retain(|&v| v != target);
        } else if !self.contains(id) {
            if self.exceptions.len() >= xrack_ecs::MAX_LIST_ITEMS {
                return Err("Too many ray exceptions");
            }
            self.exceptions.push(target);
        }
        Ok(())
    }
    pub(super) fn accepts(&self, parent: Option<Entity>, target: CollisionObject) -> bool {
        (!self.exclude_parent || parent != Some(target.entity)) && !self.contains(target.id)
    }
}

/// Each bit is one of 32 layers. A zero layer is invisible to all masks.
/// A zero mask stops this object from detecting anything.
#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollisionLayers {
    #[inspect(label = "Collision layers")]
    pub layer: u32,
    #[inspect(label = "Collision mask")]
    pub mask: u32,
}

impl Default for CollisionLayers {
    fn default() -> Self {
        Self {
            layer: 1,
            mask: u32::MAX,
        }
    }
}

impl CollisionLayers {
    pub fn of(world: &World, actor: Entity) -> Self {
        world.get::<Self>(actor).copied().unwrap_or_default()
    }

    /// Areas and queries only test the observer's mask.
    pub fn detects(self, other: Self) -> bool {
        self.mask & other.layer != 0
    }

    pub fn collides(self, other: Self) -> bool {
        self.detects(other) && other.detects(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CollisionObject {
    /// Stable scene placement, or zero for a host-only entity.
    pub id: u32,
    pub entity: Entity,
    pub area: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaPhase {
    Exited,
    Entered,
    /// An object traversed the entire trigger between two samples. It
    /// remains outside and produces a single event, with no phantom stay.
    Crossed,
}

pub(super) fn area_transitions(
    before: &[CollisionObject],
    now: &[CollisionObject],
    mut crossed: Vec<CollisionObject>,
    mut send: impl FnMut(CollisionObject, AreaPhase),
) {
    for &target in before {
        if now.binary_search(&target).is_err() {
            send(target, AreaPhase::Exited);
        }
    }
    for &target in now {
        if before.binary_search(&target).is_err() {
            send(target, AreaPhase::Entered);
        }
    }
    crossed.sort_unstable();
    crossed.dedup();
    for target in crossed {
        if before.binary_search(&target).is_err() && now.binary_search(&target).is_err() {
            send(target, AreaPhase::Crossed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        GameApp, GameError,
        physics::{Body, BodyMode, CharacterMotor, Grounding, PhysicsBridge, Shape, Velocity},
        transform::LocalTransform,
    };
    use std::time::Duration;
    use xrack_runtime::Vector3D;

    #[test]
    fn layers_are_live_on_rigid_bodies_and_characters() -> Result<(), GameError> {
        let dt = Duration::from_millis(10);
        let mut app = GameApp::with_host(dt, PhysicsBridge::new(Vector3D::new(0., -10., 0.), dt)?)?;
        let floor = CollisionLayers {
            layer: 1 << 31,
            mask: 4,
        };
        let actors = CollisionLayers {
            layer: 1 | 4,
            mask: 1 << 31,
        };
        assert!(floor.collides(actors));
        assert!(actors.detects(CollisionLayers {
            layer: 1 << 31,
            mask: 0
        }));
        assert!(!actors.collides(CollisionLayers {
            layer: 1 << 31,
            mask: 0
        }));
        let base = app.world.spawn((
            LocalTransform::at(0., -0.5, 0.),
            Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(20., 1., 20.))),
            floor,
        ));
        let ball = app.world.spawn((
            LocalTransform::at(0., 1., 0.),
            Body::new(BodyMode::Dynamic { mass: 1. }, Shape::Sphere(0.25)),
            actors,
        ));
        let actor = app.world.spawn((
            LocalTransform::at(2., 1., 0.),
            CharacterMotor::default(),
            actors,
        ));
        for _ in 0..80 {
            app.step()?;
        }
        let height = |app: &GameApp<PhysicsBridge>, id| {
            app.world.get::<LocalTransform>(id).unwrap().0.origin().y
        };
        assert!((height(&app, ball) - 0.25).abs() < 0.03);
        assert_eq!(
            app.world.get::<Grounding>(actor).unwrap().support,
            Some(base)
        );
        let (body, motor) = (
            app.host.bodies[&ball].id,
            app.host.characters[&actor].handle,
        );
        app.world.remove::<CollisionLayers>(actor);
        app.world.get_mut::<CollisionLayers>(ball).unwrap().mask = 1;
        for _ in 0..30 {
            app.step()?;
        }
        assert!(height(&app, ball) < 0.);
        assert!(app.world.get::<Velocity>(ball).unwrap().linear.y < -2.);
        assert!(!app.world.get::<Grounding>(actor).unwrap().grounded);
        assert!(height(&app, actor) < 0.6);
        assert_eq!(app.host.bodies[&ball].id, body);
        assert_eq!(app.host.characters[&actor].handle, motor);
        Ok(())
    }
}
