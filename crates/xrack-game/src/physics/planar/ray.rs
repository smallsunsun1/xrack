//! Fixed-step sight, reach and clearance checks. A positive radius changes
//! the probe from a ray into a circular shape cast.
use super::{
    CollisionObject, Hit2D, Projection, Query2D, Space2D, add, mul,
    shape::{basis, rotate},
};
use crate::{navigation::Point, physics::CollisionLayers};
use xrack_ecs::{Component, Entity, Reflect, World};
use xrack_runtime::scene3d::Transform3D;

#[derive(Component, Reflect, Clone, Debug, PartialEq)]
pub struct RayCast2D {
    pub enabled: bool,
    pub bodies: bool,
    pub areas: bool,
    pub filter: crate::physics::RayFilter,
    #[inspect(label = "Local X cm")]
    pub x: i16,
    #[inspect(label = "Local Z cm")]
    pub z: i16,
    #[inspect(label = "Probe radius cm", min = 0, max = 10000)]
    pub radius: u16,
    #[ecs(skip)]
    pub result: Option<RayHit2D>,
}
impl Default for RayCast2D {
    fn default() -> Self {
        Self {
            enabled: true,
            bodies: true,
            areas: false,
            filter: Default::default(),
            x: 200,
            z: 0,
            radius: 0,
            result: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit2D {
    pub hit: Hit2D,
    pub point: Point,
    pub distance: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RayChanged2D {
    pub observer: Entity,
    pub previous: Option<CollisionObject>,
    pub current: Option<CollisionObject>,
}

impl RayCast2D {
    pub fn segment(&self, t: Transform3D) -> [Point; 2] {
        let [center, axis] = basis(t);
        let offset = rotate([f64::from(self.x) * 0.01, f64::from(self.z) * 0.01], axis);
        [center, add(center, offset)]
    }
    pub fn cast(&self, w: &World, observer: Entity, space: &Space2D) -> Option<RayHit2D> {
        if !self.enabled {
            return None;
        }
        let [start, end] = self.segment(super::space::pose(w, observer)?);
        let filter = Query2D {
            mask: CollisionLayers::of(w, observer).mask,
            exclude: Some(observer),
            bodies: self.bodies,
            areas: self.areas,
            moving_layer: None,
        };
        let radius = f64::from(self.radius) * 0.01;
        let delta = super::sub(end, start);
        let parent = w.parent(observer);
        let hit = space.cast_matching(
            Projection::circle(start, radius)?,
            delta,
            filter,
            |target| self.filter.accepts(parent, target),
        )?;
        let advance = mul(delta, hit.contact.fraction);
        let point = add(add(start, advance), mul(hit.contact.normal, -radius));
        Some(RayHit2D {
            hit,
            point,
            distance: advance[0].hypot(advance[1]),
        })
    }
}

pub(super) fn update(w: &mut World, space: &Space2D, emit: bool) {
    let mut changes = w
        .query::<RayCast2D>()
        .filter_map(|(entity, probe)| {
            let next = probe.cast(w, entity, space);
            (probe.result != next).then_some((Space2D::key(w, entity, false), probe.result, next))
        })
        .collect::<Vec<_>>();
    changes.sort_unstable_by_key(|row| row.0);
    for (key, before, next) in changes {
        let observer = key.entity;
        let previous = before.map(|r| r.hit.target);
        let current = next.map(|r| r.hit.target);
        if let Some(probe) = w.get_mut::<RayCast2D>(observer) {
            probe.result = next;
        }
        if emit && previous != current {
            w.send(RayChanged2D {
                observer,
                previous,
                current,
            });
        }
    }
}
