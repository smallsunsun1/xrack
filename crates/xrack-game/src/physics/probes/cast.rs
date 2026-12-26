use super::*;
use xrack_runtime::PhysicsHit3D;

/// Local origin and displacement in metres. A nonzero radius sweeps a
/// sphere. The selected target is stable when several shapes tie.
#[derive(Clone, Component, Reflect, Debug, PartialEq)]
pub struct RayCast3D {
    pub enabled: bool,
    pub bodies: bool,
    pub areas: bool,
    pub filter: crate::physics::RayFilter,
    pub offset: [f64; 3],
    pub target: [f64; 3],
    #[inspect(min = 0.0, max = 1000.0)]
    pub radius: f64,
    #[ecs(skip)]
    pub result: Option<RayHit3D>,
}

impl Default for RayCast3D {
    fn default() -> Self {
        Self {
            enabled: true,
            bodies: true,
            areas: false,
            filter: Default::default(),
            offset: [0.; 3],
            target: [0., 0., -4.],
            radius: 0.,
            result: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit3D {
    pub target: CollisionObject,
    pub point: [f64; 3],
    pub normal: [f64; 3],
    pub distance: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayChanged3D {
    pub observer: Entity,
    pub previous: Option<CollisionObject>,
    pub current: Option<CollisionObject>,
}

impl RayCast3D {
    pub fn valid(&self) -> bool {
        self.filter.valid()
            && (0. ..=1000.).contains(&self.radius)
            && self
                .offset
                .into_iter()
                .chain(self.target)
                .all(|v| v.abs() <= 1e6)
            && (!self.enabled || self.target != [0.; 3])
    }
    pub fn segment(&self, owner: Transform3D) -> [Point3D; 2] {
        let [x, y, z] = self.offset;
        let [dx, dy, dz] = self.target;
        [
            owner.map_point(Point3D::new(x, y, z)),
            owner.map_point(Point3D::new(x + dx, y + dy, z + dz)),
        ]
    }
}

impl PhysicsBridge {
    pub(super) fn sample_casts(&self, w: &mut World, handles: &Handles) -> Result<(), GameError> {
        let mut changes = Vec::new();
        for (observer, ray) in w.query::<RayCast3D>() {
            if crate::physics::spaces::owner(w, observer) != self.space {
                continue;
            }
            if !ray.valid() || !w.has::<LocalTransform>(observer) {
                return Err(error("Invalid 3D probe"));
            }
            let next = if ray.enabled && (ray.bodies || ray.areas) {
                let [from, to] = ray.segment(transform::pose(w, observer));
                let direction = offset(to, from);
                let length = direction.x.hypot(direction.y).hypot(direction.z);
                if !(length as f32).is_finite() || length <= 0. {
                    return Err(error("Invalid 3D probe direction"));
                }
                let mask = i64::from(CollisionLayers::of(w, observer).mask);
                let ignore = self
                    .bodies
                    .get(&observer)
                    .map(|b| b.id)
                    .or_else(|| self.characters.get(&observer).map(|c| c.handle))
                    .unwrap_or_default();
                let hits = if ray.radius > 0. {
                    let d = ray.radius * 2.;
                    let part = PhysicsShape3D::new(
                        "sphere",
                        Point3D::default(),
                        Vector3D::new(d, d, d),
                        [0.; 3],
                    )
                    .ok_or_else(|| error("Invalid 3D probe radius"))?;
                    self.physics.shape_cast_all(
                        from,
                        Vector3D::default(),
                        PhysicsCollider3D::from_shapes(vec![part]),
                        direction,
                        length,
                        PhysicsQueryFilter3D::new(mask, ignore, ray.areas),
                    )
                } else {
                    self.physics
                        .ray_cast_all(from, direction, length, mask, ignore, ray.areas)
                };
                let parent = w.parent(observer);
                hits.into_iter()
                    .filter_map(|h: PhysicsHit3D| {
                        let target = *handles.get(&h.body)?;
                        if target.entity == observer
                            || (!target.area && !ray.bodies)
                            || !ray.filter.accepts(parent, target)
                        {
                            return None;
                        }
                        let (p, n) = (h.position, h.normal);
                        Some(RayHit3D {
                            target,
                            point: [p.x, p.y, p.z],
                            normal: [n.x, n.y, n.z],
                            distance: h.distance,
                        })
                    })
                    .min_by(|a, b| {
                        a.distance
                            .total_cmp(&b.distance)
                            .then_with(|| a.target.cmp(&b.target))
                    })
            } else {
                None
            };
            if ray.result != next {
                changes.push((object(w, observer, false), ray.result, next));
            }
        }
        changes.sort_unstable_by_key(|c| c.0);
        for (source, last, next) in changes {
            let observer = source.entity;
            if let Some(ray) = w.get_mut::<RayCast3D>(observer) {
                ray.result = next;
            }
            let previous = last.map(|r| r.target);
            let current = next.map(|r| r.target);
            if previous != current {
                w.send(RayChanged3D {
                    observer,
                    previous,
                    current,
                });
            }
        }
        Ok(())
    }
}
