//! Each root owns an independent pair of 3D and planar solvers. Descendants
//! inherit its space. Other rigid roots can join through a stable scene ID.
use super::*;
use crate::{map::Placement, play::LocalStep};
use xrack_ecs::{EntityRef, Reflect};

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicsSpace {
    /// Zero creates a space. A nonzero reference joins an existing owner.
    pub owner: EntityRef,
    /// Applied to the host's gravity on the owning entity only.
    #[inspect(min=-400,max=400)]
    pub gravity_percent: i16,
}
impl Default for PhysicsSpace {
    fn default() -> Self {
        Self {
            owner: EntityRef::default(),
            gravity_percent: 100,
        }
    }
}
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) struct Member(pub Entity);
pub(super) fn owner(w: &World, e: Entity) -> Option<Entity> {
    w.get::<Member>(e).map(|v| v.0)
}

#[derive(xrack_ecs::Resource)]
struct SpaceRevision(xrack_ecs::Revision);

/// Recompute only the explicitly isolated branches. Validate links before
/// publishing membership, and remove obsolete tags when a tree is detached.
pub(super) fn membership(w: &World) -> Result<Option<BTreeMap<Entity, Entity>>, GameError> {
    // The gameplay input phase and the physics phase both need membership.
    // Avoid walking subtrees again unless topology or space bindings changed.
    if let Some(cursor) = w.resource::<SpaceRevision>().map(|r| r.0)
        && !w.structure_changed(cursor)
        && !w.component_changed::<Placement>(cursor)
        && !w.component_changed::<PhysicsSpace>(cursor)
        && !w.component_changed::<Joint>(cursor)
    {
        return Ok(None);
    }
    if w.query::<PhysicsSpace>().next().is_none() && w.query::<Member>().next().is_none() {
        return Ok(None);
    }
    let mut roots = BTreeMap::new();
    let mut pending = Vec::new();
    for (e, space) in w.query::<PhysicsSpace>() {
        if space.owner.id().is_none() {
            if !(-400..=400).contains(&space.gravity_percent) {
                return Err(error("Invalid gravity scale"));
            }
            if let Some(p) = w.get::<Placement>(e) {
                roots.insert(p.id, e);
            }
        }
    }
    for (e, space) in w.query::<PhysicsSpace>() {
        let root = match space.owner.id() {
            None => e,
            Some(id) => *roots
                .get(&id)
                .ok_or_else(|| error("PhysicsSpace owner must point directly to a space root"))?,
        };
        pending.push((e, root));
    }
    let mut members = BTreeMap::new();
    while let Some((e, root)) = pending.pop() {
        members.insert(e, root);
        pending.extend(
            w.children(e)
                .iter()
                .filter(|&&c| !w.has::<PhysicsSpace>(c))
                .map(|&c| (c, root)),
        );
    }
    for (_, joint) in w.query::<Joint>() {
        if members.get(&joint.first) != members.get(&joint.second) {
            return Err(error("Joint cannot cross physics spaces"));
        }
    }
    Ok(Some(members))
}

pub(crate) fn assign(w: &mut World) -> Result<(), GameError> {
    let Some(members) = membership(w)? else {
        return Ok(());
    };
    let stale: Vec<_> = w
        .query::<Member>()
        .filter_map(|(e, _)| (!members.contains_key(&e)).then_some(e))
        .collect();
    for e in stale {
        w.remove::<Member>(e);
    }
    for (e, root) in members {
        if owner(w, e) != Some(root) {
            let _ = w.insert(e, Member(root));
        }
    }
    w.insert_resource(SpaceRevision(w.revision()));
    Ok(())
}

impl PhysicsBridge {
    /// Number of dedicated worlds, excluding the host's default world.
    pub fn space_count(&self) -> usize {
        self.worlds.len()
    }
    pub fn space_for(&self, w: &World, actor: Entity) -> Option<&Self> {
        if !w.contains(actor) {
            return None;
        }
        match owner(w, actor) {
            Some(id) => self.worlds.get(&id),
            None => Some(self),
        }
    }

    pub(super) fn advance_spaces(
        &mut self,
        w: &mut World,
        time: FixedTime,
    ) -> Result<(), GameError> {
        assign(w)?;
        self.worlds.retain(|&e, _| owner(w, e) == Some(e));
        let mut spaces = Vec::new();
        for (e, s) in w.query::<PhysicsSpace>() {
            if s.owner.id().is_some() {
                continue;
            }
            let scale = f64::from(s.gravity_percent) / 100.;
            let g = self.gravity;
            let gravity = Vector3D::new(g.x * scale, g.y * scale, g.z * scale);
            if self.worlds.get(&e).is_none_or(|b| b.gravity != gravity) {
                let mut bridge = Self::new(gravity, time.delta)?;
                bridge.space = Some(e);
                self.worlds.insert(e, bridge);
            }
            spaces.push((w.get::<Placement>(e).map(|p| p.id), e));
        }
        spaces.sort_unstable();
        self.simulate_space(w, time, 1)?;
        for (_, e) in spaces {
            let child = self
                .worlds
                .get_mut(&e)
                .ok_or_else(|| error("Missing physics space"))?;
            child.simultaneous = self.simultaneous;
            child.character_worker_limit = self.character_worker_limit;
            let steps = LocalStep::count(w, e);
            // GlobalTransform interpolation is keyed to the host frame.
            child.simulate_space(w, time, steps)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameApp;
    use std::time::Duration;
    fn place(id: u32) -> Placement {
        Placement {
            id,
            kind: "object".into(),
            at: [0; 2],
        }
    }
    fn link(id: u32) -> PhysicsSpace {
        PhysicsSpace {
            owner: EntityRef::new(id),
            ..Default::default()
        }
    }
    fn clock(tick: u64, steps: u8) -> LocalStep {
        LocalStep {
            tick,
            steps,
            paused: steps == 0,
            advances: steps != 0,
        }
    }
    #[test]
    fn overlapping_worlds_have_independent_gravity_queries_and_pause() -> Result<(), GameError> {
        let dt = Duration::from_millis(20);
        let mut app = GameApp::with_host(dt, PhysicsBridge::new(Vector3D::new(0., -10., 0.), dt)?)?;
        let owner = app.world.spawn((
            place(1),
            LocalTransform::at(0., 0., 0.),
            PhysicsSpace {
                gravity_percent: -100,
                ..Default::default()
            },
            clock(2, 2),
        ));
        let spec = Body::new(BodyMode::Dynamic { mass: 1. }, Shape::Sphere(0.3));
        let a = app
            .world
            .spawn((place(2), LocalTransform::at(2., 0., 0.), spec, link(1)));
        let b = app
            .world
            .spawn((place(3), LocalTransform::at(2., 0., 0.), spec));
        let ray = RayCast3D {
            offset: [0.; 3],
            target: [5., 0., 0.],
            ..Default::default()
        };
        let probe = app
            .world
            .spawn((LocalTransform::at(0., 0., 0.), ray.clone()));
        app.world.set_parent(probe, Some(owner)).unwrap();
        let other = app.world.spawn((LocalTransform::at(0., 0., 0.), ray));
        app.step()?;
        assert_eq!(app.host.space_count(), 1);
        assert_eq!(app.host.body_count(), 2);
        let hit = |e| {
            app.world
                .get::<RayCast3D>(e)
                .unwrap()
                .result
                .unwrap()
                .target
                .entity
        };
        assert_eq!(hit(probe), a);
        assert_eq!(hit(other), b);
        assert!(app.world.current_events::<Contact>().is_empty());
        let speed = |w: &World, e| w.get::<Velocity>(e).unwrap().linear.y;
        assert!((speed(&app.world, a) - 0.4).abs() < 0.01);
        assert!((speed(&app.world, b) + 0.2).abs() < 0.01);
        *app.world.get_mut::<LocalStep>(owner).unwrap() = clock(2, 0);
        let before = app.world.get::<LocalTransform>(a).unwrap().0;
        for _ in 0..10 {
            app.step()?;
        }
        assert_eq!(before, app.world.get::<LocalTransform>(a).unwrap().0);
        assert!(speed(&app.world, b) < -2.);
        *app.world.get_mut::<LocalStep>(owner).unwrap() = clock(3, 1);
        app.step()?;
        assert!((speed(&app.world, a) - 0.6).abs() < 0.01);
        app.world.remove::<PhysicsSpace>(a);
        app.world.remove::<PhysicsSpace>(owner);
        app.step()?;
        assert_eq!(app.host.space_count(), 0);
        assert_eq!(app.host.body_count(), 2);
        assert!(super::owner(&app.world, probe).is_none());
        Ok(())
    }

    #[test]
    fn a_joint_cannot_link_two_solvers() -> Result<(), GameError> {
        let dt = Duration::from_millis(20);
        let mut app = GameApp::with_host(dt, PhysicsBridge::new(Vector3D::default(), dt)?)?;
        let body = Body::new(BodyMode::Dynamic { mass: 1. }, Shape::Sphere(0.3));
        let a = app.world.spawn((
            place(1),
            LocalTransform::at(0., 0., 0.),
            PhysicsSpace::default(),
            body,
        ));
        let b = app
            .world
            .spawn((place(2), LocalTransform::at(1., 0., 0.), body));
        app.world.spawn((Joint {
            first: a,
            second: b,
            spherical: false,
            anchor: Point3D::default(),
        },));
        assert!(app.step().is_err());
        assert_eq!(app.time().tick, 0);
        assert!(!app.failed());
        app.world.insert(b, link(1)).unwrap();
        app.step()?;
        assert_eq!(app.host.joint_count(), 1);
        Ok(())
    }
}
