//! Three-dimensional sensors share the rigid body scene. Keep trigger
//! geometry queryable while excluding it from solid contacts and impulses.
mod cast;
pub use cast::{RayCast3D, RayChanged3D, RayHit3D};
#[cfg(test)]
mod tests;
use super::{
    AreaPhase, CollisionLayers, CollisionObject, Entity, FixedTime, GameError, GlobalTransform,
    GroundSurface, LocalTransform, PhysicsBridge, Point3D, Transform3D, Vector3D, World, error,
    layers,
};
use crate::{map::Placement, scene::SceneTransform, transform};
use std::collections::BTreeMap;
use xrack_ecs::{Component, Reflect};
use xrack_runtime::{
    PhysicsCollider3D, PhysicsQueryFilter3D, PhysicsShape3D, PhysicsTranslations3D, Quaternion3D,
};

#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VolumeShape {
    #[default]
    #[inspect(name = "box", label = "Box")]
    Box,
    #[inspect(name = "sphere", label = "Sphere")]
    Sphere,
    #[inspect(name = "capsule", label = "Capsule")]
    Capsule,
    #[inspect(name = "cylinder", label = "Cylinder")]
    Cylinder,
}

/// A single nonblocking detection volume. Dimensions and offsets are in
/// centimetres. A round shape uses X as diameter. Y includes both caps.
#[derive(Component, Reflect, Clone, Debug, PartialEq, Eq)]
pub struct Area3D {
    pub shape: VolumeShape,
    pub size: [u16; 3],
    pub offset: [i16; 3],
    pub angles: [i16; 3],
    pub monitoring: bool,
    pub monitorable: bool,
    pub bodies: bool,
    pub areas: bool,
    #[ecs(skip)]
    pub(crate) members: Vec<CollisionObject>,
}
impl Default for Area3D {
    fn default() -> Self {
        Self {
            shape: VolumeShape::Box,
            size: [200; 3],
            offset: [0; 3],
            angles: [0; 3],
            monitoring: true,
            monitorable: true,
            bodies: true,
            areas: true,
            members: Vec::new(),
        }
    }
}
impl Area3D {
    pub fn new(shape: VolumeShape, size: [u16; 3]) -> Self {
        Self {
            shape,
            size,
            ..Default::default()
        }
    }
    pub fn members(&self) -> &[CollisionObject] {
        &self.members
    }
    pub fn contains(&self, entity: Entity, area: bool) -> bool {
        self.members
            .iter()
            .any(|target| target.entity == entity && target.area == area)
    }
    pub fn valid(&self) -> bool {
        !self.size.contains(&0)
            && (self.shape != VolumeShape::Capsule || self.size[1] >= self.size[0])
            && self.angles.iter().all(|n| (-360..=360).contains(n))
    }
    pub fn dimensions(&self) -> [f64; 3] {
        let [x, y, z] = self.size.map(|v| f64::from(v) * 0.01);
        match self.shape {
            VolumeShape::Box => [x, y, z],
            VolumeShape::Sphere => [x; 3],
            _ => [x, y, x],
        }
    }
    /// World-space orientation and centre for visualization and queries.
    pub fn transform(&self, owner: Transform3D) -> Transform3D {
        let [x, y, z] = self.offset.map(|n| f64::from(n) * 0.01);
        let [a, b, c] = self.angles.map(f64::from);
        Transform3D::from_trs(
            Point3D::new(x, y, z),
            Quaternion3D::from_euler(Vector3D::new(a, b, c)),
            Vector3D::new(1., 1., 1.),
        )
        .then(owner)
    }
    fn prepare(&self) -> Option<PhysicsShape3D> {
        if !self.valid() {
            return None;
        }
        let kind = match self.shape {
            VolumeShape::Box => "box",
            VolumeShape::Sphere => "sphere",
            VolumeShape::Capsule => "capsule",
            VolumeShape::Cylinder => "cylinder",
        };
        let [x, y, z] = self.dimensions();
        PhysicsShape3D::new(kind, Point3D::default(), Vector3D::new(x, y, z), [0.; 3])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaEvent3D {
    pub observer: Entity,
    pub target: CollisionObject,
    pub phase: AreaPhase,
}

pub(super) struct Sensor {
    handle: i64,
    kind: VolumeShape,
    size: [u16; 3],
    shape: PhysicsShape3D,
    center: Point3D,
    rotation: Vector3D,
    layer: u32,
    watching: [bool; 2],
    mask: u32,
    travel: Vector3D,
    continuous: bool,
}
fn offset(a: Point3D, b: Point3D) -> Vector3D {
    Vector3D::new(a.x - b.x, a.y - b.y, a.z - b.z)
}
fn object(world: &World, entity: Entity, area: bool) -> CollisionObject {
    CollisionObject {
        entity,
        area,
        id: world.get::<Placement>(entity).map_or(0, |p| p.id),
    }
}

pub(super) type Handles = BTreeMap<i64, CollisionObject>;
impl PhysicsBridge {
    fn bind_sensors(&mut self, w: &World) -> Result<(), GameError> {
        self.sensors.retain(|&owner, s| {
            if super::spaces::owner(w, owner) == self.space
                && w.get::<Area3D>(owner)
                    .is_some_and(|area| area.shape == s.kind && area.size == s.size)
            {
                return true;
            }
            self.physics.remove(s.handle);
            false
        });
        for (owner, area) in w.ordered::<Area3D>() {
            if super::spaces::owner(w, owner) != self.space {
                continue;
            }
            if !w.has::<LocalTransform>(owner) || !area.valid() {
                return Err(error("Invalid 3D detection volume or transform"));
            }
            let pose = area.transform(transform::pose(w, owner));
            let angles = SceneTransform::from_matrix(pose)
                .map_err(|_| error("Sheared 3D detection volume"))?;
            let center = pose.origin();
            let rotation = Vector3D::new(angles.pitch, angles.yaw, angles.roll);
            let groups = CollisionLayers::of(w, owner);
            let layer = if area.monitorable { groups.layer } else { 0 };
            let watching = [
                area.monitoring && area.bodies,
                area.monitoring && area.areas,
            ];
            let mask = groups.mask;
            if let Some(sensor) = self.sensors.get_mut(&owner) {
                sensor.continuous = sensor.rotation == rotation
                    && sensor.mask == mask
                    && sensor.watching == watching;
                sensor.travel = offset(center, sensor.center);
                if (sensor.center != center || sensor.rotation != rotation)
                    && !self
                        .physics
                        .set_trigger_pose(sensor.handle, center, rotation)
                {
                    return Err(error("Invalid area pose"));
                }
                if sensor.layer != layer
                    && !self.physics.set_collision_layers(sensor.handle, layer, 0)
                {
                    return Err(error("Invalid area layer"));
                }
                sensor.center = center;
                sensor.rotation = rotation;
                sensor.mask = mask;
                sensor.layer = layer;
                sensor.watching = watching;
            } else {
                let shape = area.prepare().ok_or_else(|| error("Invalid area shape"))?;
                let handle = self.physics.add_trigger(
                    center,
                    rotation,
                    PhysicsCollider3D::from_shapes(vec![shape.clone()]),
                );
                if handle == 0 || !self.physics.set_collision_layers(handle, layer, 0) {
                    if handle != 0 {
                        self.physics.remove(handle);
                    }
                    return Err(error("Cannot install query volume"));
                }
                self.sensors.insert(
                    owner,
                    Sensor {
                        handle,
                        kind: area.shape,
                        size: area.size,
                        shape,
                        center,
                        rotation,
                        layer,
                        mask,
                        watching,
                        travel: Vector3D::default(),
                        continuous: true,
                    },
                );
            }
        }
        Ok(())
    }

    // The swept blade may reach past a solid wall even though the
    // character controller stopped at it. Test the line to the hurt sphere
    // on active frames using the same layer mask as ordinary 3D probes.
    fn melee_cover(&self, w: &mut World) {
        use crate::melee::{AttackSet, HurtSphere, Swing};
        let active: Vec<_> = w
            .query::<Swing>()
            .filter_map(|(id, s)| {
                if super::spaces::owner(w, id) != self.space {
                    return None;
                }
                let track = w.get::<AttackSet>(id)?.get(s.slot)?;
                (!s.hit
                    && s.frame >= f64::from(track.hit_frame)
                    && s.previous_frame <= f64::from(track.hit_end))
                .then_some((id, s.target))
            })
            .collect();
        if active.is_empty() {
            return;
        }
        let ids: BTreeMap<_, _> = w.query::<Placement>().map(|(id, p)| (p.id, id)).collect();
        let handle = |id| {
            self.bodies
                .get(&id)
                .map(|body| body.id)
                .or_else(|| self.characters.get(&id).map(|c| c.handle))
                .unwrap_or_default()
        };
        for (source, key) in active {
            let Some(&target) = ids.get(&key) else {
                continue;
            };
            let a = transform::pose(w, source).origin();
            let b = transform::pose(w, target).origin();
            let height = w
                .get::<HurtSphere>(target)
                .map_or(1., |v| f64::from(v.height_cm) * 0.01);
            let from = Point3D::new(a.x, a.y + 1., a.z);
            let to = Point3D::new(b.x, b.y + height, b.z);
            let direction = offset(to, from);
            let length = direction.x.hypot(direction.y).hypot(direction.z);
            if length <= 1e-8 || !length.is_finite() {
                continue;
            }
            let mask = i64::from(CollisionLayers::of(w, source).mask);
            let blocker = self
                .physics
                .ray_cast_all(from, direction, length, mask, handle(source), false)
                .into_iter()
                .next();
            if blocker.is_some_and(|hit| hit.body != handle(target))
                && let Some(s) = w.get_mut::<Swing>(source)
            {
                s.occluded = true;
            }
        }
    }

    pub(super) fn observe(&mut self, w: &mut World, time: FixedTime) -> Result<(), GameError> {
        self.melee_cover(w);
        let areas = w.query::<Area3D>().next().is_some();
        if !areas && self.sensors.is_empty() && w.query::<RayCast3D>().next().is_none() {
            return Ok(());
        }
        self.bind_sensors(w)?;
        let mut handles = Handles::new();
        let mut motion = PhysicsTranslations3D::default();
        for (entity, handle) in self
            .bodies
            .iter()
            .map(|(&e, b)| (e, b.id))
            .chain(self.characters.iter().map(|(&e, c)| (e, c.handle)))
        {
            handles.insert(handle, object(w, entity, false));
            if areas && let Some(pose) = w.get::<GlobalTransform>(entity) {
                let start = pose.sample(time.tick, 0.).origin();
                let end = transform::pose(w, entity).origin();
                if start != end && !motion.insert(handle, offset(end, start)) {
                    return Err(error("Invalid body displacement"));
                }
            }
        }
        for (&e, s) in &self.sensors {
            handles.insert(s.handle, object(w, e, true));
            if s.continuous && !motion.insert(s.handle, s.travel) {
                return Err(error("Invalid area displacement"));
            }
        }
        let mut events = Vec::new();
        let mut order = self
            .sensors
            .keys()
            .map(|&e| object(w, e, true))
            .collect::<Vec<_>>();
        order.sort_unstable();
        for source in order {
            let observer = source.entity;
            let s = &self.sensors[&observer];
            let area = w
                .get::<Area3D>(observer)
                .ok_or_else(|| error("Missing area monitor"))?;
            let mut members = Vec::new();
            let mut crossed = Vec::new();
            if area.monitoring && s.mask != 0 && (area.bodies || area.areas) {
                let result = self
                    .physics
                    .shape_observations(
                        s.center,
                        s.rotation,
                        PhysicsCollider3D::from_shapes(vec![s.shape.clone()]),
                        s.travel,
                        &motion,
                        PhysicsQueryFilter3D::new(s.mask.into(), s.handle, area.areas),
                    )
                    .ok_or_else(|| error("Invalid area query"))?;
                let target = |handle: i64| {
                    let o = *handles.get(&handle)?;
                    (o.entity != observer
                        && !w.has::<GroundSurface>(o.entity)
                        && (o.area || area.bodies))
                        .then_some(o)
                };
                members.extend(result.inside.into_iter().filter_map(target));
                if s.continuous {
                    crossed.extend(result.crossed.into_iter().filter_map(target));
                }
            }
            members.sort_unstable();
            layers::area_transitions(area.members(), &members, crossed, |target, phase| {
                events.push(AreaEvent3D {
                    observer,
                    target,
                    phase,
                })
            });
            if area.members() != members
                && let Some(a) = w.get_mut::<Area3D>(observer)
            {
                a.members = members;
            }
        }
        for event in events {
            w.send(event);
        }
        self.sample_casts(w, &handles)
    }
}
