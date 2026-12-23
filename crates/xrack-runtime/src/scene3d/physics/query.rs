//! Spatial queries against the same collider geometry used by the solver.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashSet},
};

use rapier3d::{
    parry::{
        bounding_volume::{Aabb, BoundingVolume},
        partitioning::{Bvh, BvhBuildStrategy, TraversalAction},
        query::{RayCast, RayIntersection, ShapeCastOptions},
        shape::SharedShape,
    },
    prelude::{Collider, Pose, QueryFilter, QueryPipeline, Ray, RigidBodyHandle, Vector},
};

use super::{
    PhysicsCollider3D, PhysicsWorld3D, Simulation, contacts::as_vector, scene_pose, vector,
};
use crate::{Point3D, Vector3D};

/// One query contact on a rigid body. A body handle of zero denotes a miss.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhysicsHit3D {
    pub body: i64,
    pub distance: f64,
    pub position: Point3D,
    pub normal: Vector3D,
    pub sensor: bool,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct PhysicsSightSample3D {
    pub position: Point3D,
    pub weight: f64,
}

#[doc(hidden)]
pub const MAX_PHYSICS_SIGHT_SAMPLES: usize = 64;

/// Select which colliders a physics query will consider.
#[derive(Clone, Copy, Debug)]
pub struct PhysicsQueryFilter3D {
    group_mask: i64,
    ignore_body: i64,
    include_sensors: bool,
}

impl PhysicsQueryFilter3D {
    pub const fn new(group_mask: i64, ignore_body: i64, include_sensors: bool) -> Self {
        Self {
            group_mask,
            ignore_body,
            include_sensors,
        }
    }
}

impl Default for PhysicsQueryFilter3D {
    fn default() -> Self {
        Self::new(u32::MAX as i64, 0, false)
    }
}

struct QueryVolume {
    shape: SharedShape,
    pose: Pose,
}

/// Translations over one fixed step, keyed by handles in one physics world.
/// Supply the centre displacement of each target to test relative motion.
#[derive(Default)]
pub struct PhysicsTranslations3D {
    offsets: BTreeMap<i64, Vector>,
    padding: Vector,
}
impl PhysicsTranslations3D {
    pub fn insert(&mut self, body: i64, delta: Vector3D) -> bool {
        let Some(v) = vector([delta.x, delta.y, delta.z]) else {
            return false;
        };
        if body <= 0 {
            return false;
        }
        if v == Vector::ZERO {
            self.offsets.remove(&body);
        } else {
            self.padding = self.padding.max(v.abs());
            self.offsets.insert(body, v);
        }
        true
    }
}

/// Current overlaps and complete traversals during a translational sweep.
/// An overlap at either endpoint is never reported as a traversal.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct PhysicsOverlaps3D {
    pub inside: Vec<i64>,
    pub crossed: Vec<i64>,
}

impl QueryVolume {
    fn new(center: Point3D, rotation: Vector3D, shapes: PhysicsCollider3D) -> Option<Self> {
        let (shape, local) = shapes.into_convex_shape()?;
        let pose = scene_pose(center, rotation)? * local;
        let bounds = shape.compute_aabb(&pose);
        (bounds.mins.is_finite() && bounds.maxs.is_finite()).then_some(Self { shape, pose })
    }
}

struct ShapeSweep {
    volume: QueryVolume,
    ray: RaySegment,
    local_bounds: Aabb,
}

impl ShapeSweep {
    fn new(volume: QueryVolume, direction: Vector3D, max_distance: f64) -> Option<Self> {
        let ray = RaySegment::from_vector(volume.pose.translation, direction, max_distance)?;
        let centered = Pose {
            translation: Vector::ZERO,
            ..volume.pose
        };
        let local_bounds = volume.shape.compute_aabb(&centered);
        let end = ray.ray.point_at(ray.max_distance);
        ((end + local_bounds.mins).is_finite() && (end + local_bounds.maxs).is_finite()).then_some(
            Self {
                volume,
                ray,
                local_bounds,
            },
        )
    }

    // A visitor can tighten the sweep distance or stop after enough distinct
    // bodies. Use an explicit stop so contacts at time zero still tie correctly.
    fn visit(
        &self,
        query: QueryPipeline<'_>,
        mut hit: impl FnMut((PhysicsHit3D, u32)) -> Option<f32>,
    ) {
        let mut limit = self.ray.max_distance;
        let shape = self.volume.shape.as_ref();
        query.bvh.traverse(|node| {
            // Sweep the volume's center against the Minkowski-expanded bounds.
            let bounds = node.aabb();
            let expanded = Aabb::new(
                bounds.mins - self.local_bounds.maxs,
                bounds.maxs - self.local_bounds.mins,
            );
            if !expanded.intersects_local_ray(&self.ray.ray, limit) {
                return TraversalAction::Prune;
            }
            if let Some(leaf) = node.leaf_data()
                && let Some((collider, handle)) = query.colliders.get_unknown_gen(leaf)
                && query.filter.test(query.bodies, handle, collider)
            {
                let pose = collider.position();
                let relative = pose.inv_mul(&self.volume.pose);
                let velocity = pose.rotation.inverse() * self.ray.ray.dir;
                let options = ShapeCastOptions {
                    compute_impact_geometry_on_penetration: true,
                    ..ShapeCastOptions::with_max_time_of_impact(limit)
                };
                if let Ok(Some(contact)) = query.dispatcher.cast_shapes(
                    &relative,
                    velocity,
                    collider.shape(),
                    shape,
                    options,
                ) && let Some(contact) = contact_hit(
                    collider,
                    contact.time_of_impact,
                    pose.transform_point(contact.witness1),
                    pose.rotation * contact.normal1,
                ) {
                    let Some(next) = hit((contact, leaf)) else {
                        return TraversalAction::EarlyExit;
                    };
                    limit = limit.min(next);
                }
            }
            TraversalAction::Continue
        });
    }
}

struct RaySegment {
    ray: Ray,
    max_distance: f32,
}

impl RaySegment {
    fn new(origin: Point3D, direction: Vector3D, max_distance: f64) -> Option<Self> {
        let origin = vector([origin.x, origin.y, origin.z])?;
        Self::from_vector(origin, direction, max_distance)
    }

    fn from_vector(origin: Vector, direction: Vector3D, max_distance: f64) -> Option<Self> {
        let scale = direction
            .x
            .abs()
            .max(direction.y.abs())
            .max(direction.z.abs());
        let direction = vector([
            direction.x / scale,
            direction.y / scale,
            direction.z / scale,
        ])?
        .try_normalize()?;
        let ray = Ray::new(origin, direction);
        let distance = max_distance as f32;
        (max_distance >= 0.0 && distance.is_finite() && ray.point_at(distance).is_finite())
            .then_some(Self {
                ray,
                max_distance: distance,
            })
    }

    fn at_origin(&self, origin: Point3D) -> Option<Self> {
        let start = vector([origin.x, origin.y, origin.z])?;
        let ray = Ray::new(start, self.ray.dir);
        ray.point_at(self.max_distance).is_finite().then_some(Self {
            ray,
            max_distance: self.max_distance,
        })
    }

    fn hit(&self, collider: &Collider, intersection: RayIntersection) -> Option<PhysicsHit3D> {
        let distance = intersection.time_of_impact;
        let point = self.ray.point_at(distance);
        contact_hit(collider, distance, point, intersection.normal)
    }

    fn nearest_hit(&self, query: &QueryPipeline<'_>) -> PhysicsHit3D {
        let mut best = None::<(PhysicsHit3D, u32)>;
        let mut limit = self.max_distance;
        query.bvh.traverse(|node| {
            if !node.aabb().intersects_local_ray(&self.ray, limit) {
                return TraversalAction::Prune;
            }
            if let Some(leaf) = node.leaf_data()
                && let Some((collider, handle)) = query.colliders.get_unknown_gen(leaf)
                && query.filter.test(query.bodies, handle, collider)
                && let Some(contact) = collider.shape().cast_ray_and_get_normal(
                    collider.position(),
                    &self.ray,
                    limit,
                    false,
                )
                && let Some(hit) = self.hit(collider, contact)
                && best
                    .as_ref()
                    .is_none_or(|best| hit_order(&(hit, leaf), best).is_lt())
            {
                limit = contact.time_of_impact;
                best = Some((hit, leaf));
            }
            TraversalAction::Continue
        });
        best.map(|(hit, _)| hit).unwrap_or_default()
    }
}

/// Scalar queries count bodies, never individual colliders. A presence test
/// stops on the first valid hit without allocating a set.
struct BodyCount {
    limit: i64,
    count: i64,
    seen: HashSet<i64>,
}

impl BodyCount {
    fn new(limit: i64) -> Self {
        Self {
            limit,
            count: 0,
            seen: HashSet::new(),
        }
    }

    fn reached(&mut self, body: i64) -> bool {
        if self.limit <= 0 {
            return true;
        }
        if self.limit == 1 || self.seen.insert(body) {
            self.count += 1;
        }
        self.count >= self.limit
    }

    fn collect(limit: i64, bodies: impl Iterator<Item = i64>) -> i64 {
        let mut result = Self::new(limit);
        for body in bodies {
            if result.reached(body) {
                break;
            }
        }
        result.count
    }
}

impl PhysicsWorld3D {
    /// Cast rays against a single snapshot. Position i always maps to hit i,
    /// including invalid rays and misses. Do not call game code under the borrow.
    pub fn ray_cast_batch(
        &self,
        origins: &[Point3D],
        direction: Vector3D,
        distance: f64,
        filter: PhysicsQueryFilter3D,
        hits: &mut [PhysicsHit3D],
    ) -> bool {
        if origins.len() != hits.len() {
            return false;
        }
        let Some(template) = RaySegment::new(Point3D::default(), direction, distance) else {
            hits.fill(PhysicsHit3D::default());
            return true;
        };
        if !origins.is_empty()
            && self
                .with_query(filter, |query| {
                    for (origin, out) in origins.iter().zip(hits.iter_mut()) {
                        *out = template
                            .at_origin(*origin)
                            .map(|ray| ray.nearest_hit(&query))
                            .unwrap_or_default();
                    }
                })
                .is_none()
        {
            hits.fill(PhysicsHit3D::default());
        }
        true
    }

    /// Count agents that see at least one body, or no body for a negated test.
    #[doc(hidden)]
    pub fn agent_ray_count(
        &self,
        origins: &[Point3D],
        direction: Vector3D,
        distance: f64,
        filter: PhysicsQueryFilter3D,
        empty: bool,
    ) -> i64 {
        let Some(template) = RaySegment::new(Point3D::default(), direction, distance) else {
            return if empty { origins.len() as i64 } else { 0 };
        };
        let matched = self
            .with_query(filter, |query| {
                origins
                    .iter()
                    .filter(|&&origin| {
                        template.at_origin(origin).is_some_and(|ray| {
                            query
                                .intersect_ray(ray.ray, ray.max_distance, false)
                                .any(|(_, collider, contact)| ray.hit(collider, contact).is_some())
                        })
                    })
                    .count()
            })
            .unwrap_or_default();
        if empty {
            (origins.len() - matched) as i64
        } else {
            matched as i64
        }
    }

    #[doc(hidden)]
    pub fn agent_overlap_count(
        &self,
        centers: &[Point3D],
        rotation: Vector3D,
        shapes: PhysicsCollider3D,
        filter: PhysicsQueryFilter3D,
        empty: bool,
    ) -> i64 {
        let matched = shapes
            .into_convex_shape()
            .and_then(|(shape, local)| {
                let base = scene_pose(Point3D::default(), rotation)?;
                self.with_query(filter, |query| {
                    centers
                        .iter()
                        .filter(|&&center| {
                            let Some(start) = vector([center.x, center.y, center.z]) else {
                                return false;
                            };
                            let pose = Pose::from_parts(start, base.rotation) * local;
                            let bounds = shape.compute_aabb(&pose);
                            bounds.mins.is_finite()
                                && bounds.maxs.is_finite()
                                && query.intersect_shape(pose, shape.as_ref()).next().is_some()
                        })
                        .count()
                })
            })
            .unwrap_or_default();
        if empty {
            (centers.len() - matched) as i64
        } else {
            matched as i64
        }
    }

    /// Find the nearest collider surface. Geometry is queried at its current pose.
    pub fn ray_cast(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max_distance: f64,
        group_mask: i64,
        ignore_body: i64,
        include_sensors: bool,
    ) -> PhysicsHit3D {
        let Some(ray) = RaySegment::new(origin, direction, max_distance) else {
            return PhysicsHit3D::default();
        };
        let filter = PhysicsQueryFilter3D::new(group_mask, ignore_body, include_sensors);
        self.with_query(filter, |query| ray.nearest_hit(&query))
            .unwrap_or_default()
    }

    /// Visible weight divided by total weight. The samples share one spatial query.
    #[doc(hidden)]
    pub fn sight_exposure(
        &self,
        origin: Point3D,
        forward: Vector3D,
        view: [f64; 2],
        samples: impl IntoIterator<Item = PhysicsSightSample3D>,
        filter: PhysicsQueryFilter3D,
        target_body: i64,
    ) -> f64 {
        let [fov, max_distance] = view;
        let forward_length = forward.x.hypot(forward.y).hypot(forward.z);
        let Some(ray_origin) = vector([origin.x, origin.y, origin.z]) else {
            return 0.0;
        };
        let Ok(mask) = u32::try_from(filter.group_mask) else {
            return 0.0;
        };
        if !(fov > 0.0
            && fov <= 360.0
            && max_distance.is_finite()
            && max_distance > 0.0
            && forward_length.is_finite()
            && forward_length > 0.0)
        {
            return 0.0;
        }
        let samples: Vec<_> = samples
            .into_iter()
            .take(MAX_PHYSICS_SIGHT_SAMPLES + 1)
            .collect();
        if samples.len() > MAX_PHYSICS_SIGHT_SAMPLES
            || samples.iter().any(|sample| {
                !sample.weight.is_finite()
                    || sample.weight < 0.0
                    || sample.weight > 0.0
                        && ![sample.position.x, sample.position.y, sample.position.z]
                            .into_iter()
                            .all(f64::is_finite)
            })
        {
            return 0.0;
        }
        let max_weight = samples
            .iter()
            .map(|sample| sample.weight)
            .fold(0.0, f64::max);
        if max_weight == 0.0 {
            return 0.0;
        }
        let [fx, fy, fz] = [forward.x, forward.y, forward.z].map(|axis| axis / forward_length);
        let cone = (fov.to_radians() / 2.0).cos() - 1e-12;
        let measure = |query: Option<&QueryPipeline<'_>>| {
            let mut visible = 0.0;
            let mut total = 0.0;
            for sample in samples.iter().filter(|sample| sample.weight > 0.0) {
                let weight = sample.weight / max_weight;
                total += weight;
                let [dx, dy, dz] = [
                    sample.position.x - origin.x,
                    sample.position.y - origin.y,
                    sample.position.z - origin.z,
                ];
                let distance = dx.hypot(dy).hypot(dz);
                if !distance.is_finite() || distance > max_distance {
                    continue;
                }
                if distance > 0.0 {
                    if fov < 360.0
                        && (dx / distance) * fx + (dy / distance) * fy + (dz / distance) * fz < cone
                    {
                        continue;
                    }
                    if let Some(query) = query {
                        let Some(ray) = RaySegment::from_vector(
                            ray_origin,
                            Vector3D::new(dx, dy, dz),
                            distance,
                        ) else {
                            continue;
                        };
                        let body = ray.nearest_hit(query).body;
                        if body != 0 && body != target_body {
                            continue;
                        }
                    }
                }
                visible += weight;
            }
            visible / total
        };
        if mask == 0 {
            measure(None)
        } else {
            self.with_query(filter, |query| measure(Some(&query)))
                .unwrap_or_default()
        }
    }

    /// Return one nearest surface per intersected body, ordered by distance and body handle.
    pub fn ray_cast_all(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max_distance: f64,
        group_mask: i64,
        ignore_body: i64,
        include_sensors: bool,
    ) -> Vec<PhysicsHit3D> {
        let Some(ray) = RaySegment::new(origin, direction, max_distance) else {
            return Vec::new();
        };
        let filter = PhysicsQueryFilter3D::new(group_mask, ignore_body, include_sensors);
        self.with_query(filter, |query| {
            let mut per_body = BTreeMap::new();
            for (handle, collider, contact) in query.intersect_ray(ray.ray, ray.max_distance, false)
            {
                if let Some(hit) = ray.hit(collider, contact) {
                    let candidate = (hit, handle.into_raw_parts().0);
                    keep_nearest_for_body(&mut per_body, candidate);
                }
            }
            sorted_hits(per_body)
        })
        .unwrap_or_default()
    }

    /// Count valid ray hits in the same filtered world as ray_cast_all.
    #[doc(hidden)]
    pub fn ray_cast_count(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max_distance: f64,
        filter: PhysicsQueryFilter3D,
        limit: i64,
    ) -> i64 {
        let Some(ray) = RaySegment::new(origin, direction, max_distance) else {
            return 0;
        };
        self.with_query(filter, |query| {
            BodyCount::collect(
                limit,
                query
                    .intersect_ray(ray.ray, ray.max_distance, false)
                    .filter_map(|(_, collider, contact)| {
                        ray.hit(collider, contact).map(|h| h.body)
                    }),
            )
        })
        .unwrap_or_default()
    }

    /// Move a convex or compound volume without rotation and return its nearest contact.
    pub fn shape_cast(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PhysicsCollider3D,
        direction: Vector3D,
        max_distance: f64,
        filter: PhysicsQueryFilter3D,
    ) -> PhysicsHit3D {
        let Some(sweep) = QueryVolume::new(center, rotation, shapes)
            .and_then(|volume| ShapeSweep::new(volume, direction, max_distance))
        else {
            return PhysicsHit3D::default();
        };
        self.with_query(filter, |query| {
            let mut best = None;
            sweep.visit(query, |candidate| {
                if best
                    .as_ref()
                    .is_none_or(|best| hit_order(&candidate, best).is_lt())
                {
                    best = Some(candidate);
                }
                Some(candidate.0.distance as f32)
            });
            best.map(|(hit, _)| hit).unwrap_or_default()
        })
        .unwrap_or_default()
    }

    /// Return one contact per intersected body, in travel order.
    pub fn shape_cast_all(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PhysicsCollider3D,
        direction: Vector3D,
        max_distance: f64,
        filter: PhysicsQueryFilter3D,
    ) -> Vec<PhysicsHit3D> {
        let Some(sweep) = QueryVolume::new(center, rotation, shapes)
            .and_then(|volume| ShapeSweep::new(volume, direction, max_distance))
        else {
            return Vec::new();
        };
        self.with_query(filter, |query| {
            let mut per_body = BTreeMap::new();
            sweep.visit(query, |candidate| {
                keep_nearest_for_body(&mut per_body, candidate);
                Some(sweep.ray.max_distance)
            });
            sorted_hits(per_body)
        })
        .unwrap_or_default()
    }

    #[doc(hidden)]
    pub fn shape_cast_count(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PhysicsCollider3D,
        travel: (Vector3D, f64),
        filter: PhysicsQueryFilter3D,
        limit: i64,
    ) -> i64 {
        let Some(sweep) = QueryVolume::new(center, rotation, shapes)
            .and_then(|volume| ShapeSweep::new(volume, travel.0, travel.1))
        else {
            return 0;
        };
        self.with_query(filter, |query| {
            let mut result = BodyCount::new(limit);
            sweep.visit(query, |(hit, _)| {
                (!result.reached(hit.body)).then_some(sweep.ray.max_distance)
            });
            result.count
        })
        .unwrap_or_default()
    }

    #[doc(hidden)]
    pub fn shape_overlap_count(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PhysicsCollider3D,
        filter: PhysicsQueryFilter3D,
        limit: i64,
    ) -> i64 {
        let Some(volume) = QueryVolume::new(center, rotation, shapes) else {
            return 0;
        };
        self.with_query(filter, |query| {
            BodyCount::collect(
                limit,
                query
                    .intersect_shape(volume.pose, volume.shape.as_ref())
                    .map(|(_, collider)| collider.user_data as i64),
            )
        })
        .unwrap_or_default()
    }

    /// Return each overlapping body once, in handle order.
    pub fn shape_overlap(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PhysicsCollider3D,
        filter: PhysicsQueryFilter3D,
    ) -> Vec<i64> {
        let Some(volume) = QueryVolume::new(center, rotation, shapes) else {
            return Vec::new();
        };
        self.with_query(filter, |query| {
            let mut bodies: Vec<_> = query
                .intersect_shape(volume.pose, volume.shape.as_ref())
                .map(|(_, collider)| collider.user_data as i64)
                .collect();
            bodies.sort_unstable();
            bodies.dedup();
            bodies
        })
        .unwrap_or_default()
    }

    /// Observe a moving volume at its final pose. Sweep relative translations
    /// against actual Rapier collider shapes, including compound bodies. The
    /// caller handles discrete changes of shape, rotation and filtering.
    pub fn shape_observations(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PhysicsCollider3D,
        delta: Vector3D,
        motions: &PhysicsTranslations3D,
        filter: PhysicsQueryFilter3D,
    ) -> Option<PhysicsOverlaps3D> {
        let volume = QueryVolume::new(center, rotation, shapes)?;
        let translation = vector([delta.x, delta.y, delta.z])?;
        if filter.group_mask == 0 {
            return Some(PhysicsOverlaps3D::default());
        }
        let shape = volume.shape.as_ref();
        let last = shape.compute_aabb(&volume.pose);
        let bounds = Aabb::new(
            last.mins - translation.max(Vector::ZERO) - motions.padding,
            last.maxs - translation.min(Vector::ZERO) + motions.padding,
        );
        if !bounds.mins.is_finite() || !bounds.maxs.is_finite() {
            return None;
        }
        self.with_query(filter, |query| {
            let mut reports = BTreeMap::<i64, (bool, bool, bool)>::new();
            for (target, handle) in query
                .bvh
                .leaves(|node| node.aabb().intersects(&bounds))
                .filter_map(|leaf| query.colliders.get_unknown_gen(leaf))
            {
                if !query.filter.test(query.bodies, handle, target) {
                    continue;
                }
                let key = target.user_data as i64;
                let pose = target.position();
                let end = pose.inv_mul(&volume.pose);
                let overlaps = |p: &Pose| {
                    query
                        .dispatcher
                        .intersection_test(p, target.shape(), shape)
                        .is_ok_and(|result| result.intersecting)
                };
                let (started, inside, crossed) = reports.entry(key).or_default();
                if *inside {
                    continue;
                }
                if overlaps(&end) {
                    *inside = true;
                    continue;
                }
                let displacement =
                    translation - motions.offsets.get(&key).copied().unwrap_or_default();
                if displacement == Vector::ZERO || *started {
                    continue;
                }
                let velocity = pose.rotation.inverse() * displacement;
                let mut start = end;
                start.translation -= velocity;
                if overlaps(&start) {
                    *started = true;
                    continue;
                }
                if !*crossed {
                    *crossed = query
                        .dispatcher
                        .cast_shapes(
                            &start,
                            velocity,
                            target.shape(),
                            shape,
                            ShapeCastOptions::with_max_time_of_impact(1.),
                        )
                        .is_ok_and(|hit| hit.is_some());
                }
            }
            let mut result = PhysicsOverlaps3D::default();
            for (key, (start, inside, crossed)) in reports {
                if inside {
                    result.inside.push(key);
                } else if crossed && !start {
                    result.crossed.push(key);
                }
            }
            result
        })
    }

    fn with_query<T>(
        &self,
        filter: PhysicsQueryFilter3D,
        query: impl FnOnce(QueryPipeline<'_>) -> T,
    ) -> Option<T> {
        let PhysicsQueryFilter3D {
            group_mask,
            ignore_body,
            include_sensors,
        } = filter;
        let mask = u32::try_from(group_mask).ok()?;
        if mask == 0 {
            return None;
        }
        let state = self.0.as_ref()?;
        state.query_changed.track();
        let mut simulation = state.state.try_borrow_mut().ok()?;
        simulation.prepare_query_bvh();
        let accepts = |_, collider: &Collider| {
            collider.is_enabled() && (collider.collision_groups().memberships.bits() & mask != 0)
        };
        let mut filter = QueryFilter {
            exclude_rigid_body: simulation.bodies.get(&ignore_body).copied(),
            predicate: Some(&accepts),
            ..QueryFilter::default()
        };
        if !include_sensors {
            filter = filter.exclude_sensors();
        }
        Some(query(simulation.query_pipeline(filter)))
    }
}

impl Simulation {
    pub(super) fn body_can_arrive(
        &mut self,
        handle: RigidBodyHandle,
        destination: Pose,
        arrival: Vector,
    ) -> bool {
        let travel = destination.translation - arrival;
        if !travel.is_finite() {
            return false;
        }
        let start = Pose::from_parts(arrival, destination.rotation);
        self.prepare_query_bvh();
        let query = self.query_pipeline(QueryFilter::default().exclude_sensors());
        let Some(body) = query.bodies.get(handle) else {
            return false;
        };
        body.colliders()
            .iter()
            .filter_map(|&collider| query.colliders.get(collider))
            .filter(|collider| collider.is_enabled() && !collider.is_sensor())
            .all(|collider| {
                let Some(local_pose) = collider.position_wrt_parent() else {
                    return false;
                };
                let first = start * *local_pose;
                let last = destination * *local_pose;
                let bounds = collider
                    .shape()
                    .compute_aabb(&first)
                    .merged(&collider.shape().compute_aabb(&last));
                if !bounds.mins.is_finite() || !bounds.maxs.is_finite() {
                    return false;
                }
                query
                    .bvh
                    .leaves(|node| node.aabb().intersects(&bounds))
                    .filter_map(|leaf| query.colliders.get_unknown_gen(leaf))
                    .filter(|(other, other_handle)| {
                        other.parent() != Some(handle)
                            && other.is_enabled()
                            && query.filter.test(query.bodies, *other_handle, other)
                            && collider.collision_groups().test(other.collision_groups())
                    })
                    .all(|(other, _)| exit_path_clear(&query, collider, other, first, last, travel))
            })
    }

    pub(super) fn query_pipeline<'a>(&'a self, filter: QueryFilter<'a>) -> QueryPipeline<'a> {
        let world = &self.world;
        let mut pipeline = world.broad_phase.as_query_pipeline(
            world.narrow_phase.query_dispatcher(),
            &world.bodies,
            &world.colliders,
            filter,
        );
        if let Some(bvh) = &self.query_bvh {
            pipeline.bvh = bvh;
        }
        pipeline
    }

    pub(super) fn invalidate_query_bvh(&mut self) {
        self.query_changed = true;
        self.query_bvh_dirty = true;
        self.query_bvh = None;
    }

    pub(super) fn use_stepped_query_bvh(&mut self) {
        self.query_changed = true;
        self.query_bvh_dirty = false;
        self.query_bvh = None;
    }

    pub(super) fn prepare_query_bvh(&mut self) {
        if self.query_bvh_dirty && self.query_bvh.is_none() {
            let world = &mut self.world;
            world
                .bodies
                .propagate_modified_body_positions_to_colliders(&mut world.colliders);
            let colliders = || {
                world
                    .colliders
                    .iter()
                    .filter(|(_, collider)| collider.is_enabled())
            };
            let tree = if colliders().take(3).count() < 3 {
                // Parry's bulk builder assumes dense leaf IDs in its one- and
                // two-leaf cases. Collider slots can be sparse after removal.
                let mut tree = Bvh::new();
                for (handle, collider) in colliders() {
                    tree.insert(collider.compute_aabb(), handle.into_raw_parts().0);
                }
                tree
            } else {
                Bvh::from_iter(
                    BvhBuildStrategy::Binned,
                    colliders().map(|(handle, collider)| {
                        (handle.into_raw_parts().0 as usize, collider.compute_aabb())
                    }),
                )
            };
            self.query_bvh = Some(tree);
        }
    }
}

fn exit_path_clear(
    query: &QueryPipeline<'_>,
    mover: &Collider,
    obstacle: &Collider,
    start: Pose,
    end: Pose,
    travel: Vector,
) -> bool {
    let surface = obstacle.position();
    let fits = |pose| {
        query
            .dispatcher
            .contact(
                &surface.inv_mul(&pose),
                obstacle.shape(),
                mover.shape(),
                0.0,
            )
            .is_ok_and(|contact| contact.is_none_or(|hit| hit.dist >= -1.0e-4))
    };
    if !fits(end) {
        return false;
    }
    if travel == Vector::ZERO {
        return true;
    }
    let velocity = surface.rotation.inverse() * travel;
    let options = ShapeCastOptions {
        stop_at_penetration: false,
        ..ShapeCastOptions::with_max_time_of_impact(1.0)
    };
    fits(start)
        && query
            .dispatcher
            .cast_shapes(
                &surface.inv_mul(&start),
                velocity,
                obstacle.shape(),
                mover.shape(),
                options,
            )
            .is_ok_and(|hit| {
                hit.is_none_or(|hit| {
                    hit.time_of_impact >= 1.0 - 1.0e-5
                        || (hit.time_of_impact <= 1.0e-5 && hit.normal1.dot(velocity) >= -1.0e-6)
                })
            })
}

fn contact_hit(
    collider: &Collider,
    distance: f32,
    point: Vector,
    normal: Vector,
) -> Option<PhysicsHit3D> {
    (distance.is_finite() && point.is_finite() && normal.is_finite()).then(|| PhysicsHit3D {
        body: collider.user_data as i64,
        distance: f64::from(distance),
        position: Point3D::new(point.x.into(), point.y.into(), point.z.into()),
        normal: as_vector(normal),
        sensor: collider.is_sensor(),
    })
}

fn keep_nearest_for_body(
    per_body: &mut BTreeMap<i64, (PhysicsHit3D, u32)>,
    candidate: (PhysicsHit3D, u32),
) {
    let best = per_body.entry(candidate.0.body).or_insert(candidate);
    if hit_order(&candidate, best).is_lt() {
        *best = candidate;
    }
}

fn sorted_hits(per_body: BTreeMap<i64, (PhysicsHit3D, u32)>) -> Vec<PhysicsHit3D> {
    let mut hits: Vec<_> = per_body.into_values().collect();
    hits.sort_by(hit_order);
    hits.into_iter().map(|(hit, _)| hit).collect()
}

fn hit_order(left: &(PhysicsHit3D, u32), right: &(PhysicsHit3D, u32)) -> Ordering {
    left.0
        .distance
        .total_cmp(&right.0.distance)
        .then_with(|| left.0.body.cmp(&right.0.body))
        .then_with(|| left.1.cmp(&right.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: i64 = u32::MAX as i64;

    #[test]
    fn area_queries_sweep_relative_motion_and_see_relocated_sensors_immediately() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.02);
        let shape = || {
            PhysicsCollider3D::from_shapes(vec![
                crate::PhysicsShape3D::new(
                    "box",
                    Point3D::default(),
                    Vector3D::new(0.1, 2., 2.),
                    [0.; 3],
                )
                .unwrap(),
            ])
        };
        let prop = world.add_sphere(Point3D::new(8., 0., 0.), 0.1, 0., 0., 0.);
        let far = world.add_sphere(Point3D::new(8., 5., 0.), 0.1, 0., 0., 0.);
        let sensor = world.add_trigger(Point3D::new(-5., 0., 0.), Vector3D::default(), shape());
        assert!(world.set_collision_layers(sensor, 2, 0));
        let query = |motion: &PhysicsTranslations3D, travel: f64, mask: i64, areas: bool| {
            world
                .shape_observations(
                    Point3D::default(),
                    Vector3D::default(),
                    shape(),
                    Vector3D::new(travel, 0., 0.),
                    motion,
                    PhysicsQueryFilter3D::new(mask, 0, areas),
                )
                .unwrap()
        };
        let mut motion = PhysicsTranslations3D::default();
        assert!(motion.insert(prop, Vector3D::new(16., 0., 0.)));
        assert!(motion.insert(far, Vector3D::new(16., 0., 0.)));
        assert_eq!(query(&motion, 0., ALL, true).crossed, [prop]);
        assert!(query(&motion, 16., ALL, false).crossed.is_empty());
        assert!(!world.set_trigger_pose(prop, Point3D::default(), Vector3D::default()));
        assert!(world.set_trigger_pose(sensor, Point3D::default(), Vector3D::new(0., 30., 0.)));
        assert_eq!(query(&motion, 0., 2, true).inside, [sensor]);
        assert!(query(&motion, 0., 2, false).inside.is_empty());
        assert!(world.set_trigger_pose(sensor, Point3D::new(6., 0., 0.), Vector3D::default()));
        assert!(motion.insert(sensor, Vector3D::new(6., 0., 0.)));
        assert!(query(&motion, 0., 2, true).crossed.is_empty());
    }

    #[test]
    fn ray_queries_share_current_collider_geometry_and_filter_by_group_and_body() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.1);
        let origin = Point3D::default();
        let direction = Vector3D::new(2.0, 0.0, 0.0);
        let size = Vector3D::new(1.0, 2.0, 2.0);
        let sensor = world.add_box_trigger(Point3D::new(1.0, 0.0, 0.0), size, Vector3D::default());
        let first = world.add_box(Point3D::new(3.0, 0.0, 0.0), size, 1.0, 0.0, 0.0);
        let tied = world.add_box(Point3D::new(3.0, 0.0, 0.0), size, 0.0, 0.0, 0.0);
        let last = world.add_box(Point3D::new(6.0, 0.0, 0.0), size, 0.0, 0.0, 0.0);
        assert!(world.set_collision_filter(last, 3, ALL));

        let closest = world.ray_cast(origin, direction, 9.0, ALL, 0, false);
        assert_eq!(closest.body, first);
        assert_eq!(closest.distance, 2.5);
        assert_eq!(closest.position, Point3D::new(2.5, 0.0, 0.0));
        assert_eq!(closest.normal, Vector3D::new(-1.0, 0.0, 0.0));
        let hits = world.ray_cast_all(origin, direction, 9.0, ALL, 0, true);
        for (mask, ignore, sensors) in [
            (ALL, 0, true),
            (ALL, first, false),
            (8, 0, false),
            (0, 0, true),
        ] {
            let filter = PhysicsQueryFilter3D::new(mask, ignore, sensors);
            let all = world.ray_cast_all(origin, direction, 9.0, mask, ignore, sensors);
            for limit in [1, 2, i64::MAX] {
                assert_eq!(
                    world.ray_cast_count(origin, direction, 9.0, filter, limit),
                    limit.min(all.len() as i64)
                );
            }
            assert_eq!(
                world.ray_cast(origin, direction, 9.0, mask, ignore, sensors),
                all.first().copied().unwrap_or_default()
            );
        }
        assert_eq!(
            hits.iter().map(|hit| hit.body).collect::<Vec<_>>(),
            [sensor, first, tied, last]
        );
        assert!(hits[0].sensor);
        assert_eq!(hits[1], closest);
        assert_eq!(
            world
                .ray_cast(origin, direction, 9.0, ALL, first, false)
                .body,
            tied
        );
        assert_eq!(
            world
                .ray_cast(origin, direction, 9.0, 1 << 3, 0, false)
                .body,
            last
        );
        assert_eq!(
            world.ray_cast(origin, direction, 2.0, ALL, 0, false).body,
            0
        );
        assert_eq!(
            world
                .ray_cast(origin, Vector3D::default(), 9.0, ALL, 0, false)
                .body,
            0
        );
        assert!(
            world
                .ray_cast_all(origin, direction, 9.0, 0, 0, true)
                .is_empty()
        );

        assert!(world.reset_body(first, Point3D::new(2.0, 0.0, 0.0), Vector3D::default()));
        assert_eq!(
            world
                .ray_cast(origin, direction, 9.0, ALL, 0, false)
                .distance,
            1.5
        );
        assert!(world.set_linear_velocity(first, Vector3D::new(-5.0, 0.0, 0.0)));
        assert!(world.step());
        let moved = world.ray_cast(origin, direction, 9.0, ALL, 0, false);
        assert_eq!(moved.body, first);
        assert!((moved.distance - (world.position(first).x - 0.5)).abs() < 1e-6);
        assert!(world.remove(first));
        assert_eq!(
            world.ray_cast(origin, direction, 9.0, ALL, 0, false).body,
            tied
        );
        assert!(world.clear());
        assert!(
            world
                .ray_cast_all(origin, direction, 9.0, ALL, 0, true)
                .is_empty()
        );
    }

    #[test]
    fn sight_exposure_weights_visible_samples_and_keeps_target_contacts_visible() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.016);
        let screen = world.add_box(
            Point3D::new(0.0, 0.6, -0.2),
            Vector3D::new(3.0, 1.2, 0.3),
            0.0,
            0.0,
            0.0,
        );
        let target = world.add_character(Point3D::new(0.0, 0.89, 1.0), 0.26, 1.26);
        let origin = Point3D::new(0.0, 1.4, -3.0);
        let forward = Vector3D::new(0.0, 0.0, 1.0);
        let measure = |samples, filter| {
            world.sight_exposure(origin, forward, [90.0, 8.0], samples, filter, target)
        };
        let samples = [
            PhysicsSightSample3D {
                position: Point3D::new(0.0, 1.65, 1.0),
                weight: 2.0,
            },
            PhysicsSightSample3D {
                position: Point3D::new(0.0, 0.85, 1.0),
                weight: 2.0,
            },
            PhysicsSightSample3D {
                position: Point3D::new(0.0, 0.3, 1.0),
                weight: 1.0,
            },
        ];
        assert_eq!(measure(samples, PhysicsQueryFilter3D::default()), 0.4);
        assert_eq!(
            measure(samples, PhysicsQueryFilter3D::new(0, 0, false)),
            1.0
        );
        assert!(world.remove(screen));
        assert_eq!(measure(samples, PhysicsQueryFilter3D::default()), 1.0);
        let mut outside = samples;
        outside[0].position = Point3D::new(0.0, 1.65, -5.0);
        outside[1].weight = 0.0;
        assert_eq!(measure(outside, PhysicsQueryFilter3D::default()), 1.0 / 3.0);
        outside[2].weight = f64::NAN;
        assert_eq!(measure(outside, PhysicsQueryFilter3D::default()), 0.0);
    }

    #[test]
    fn ray_binding_tracks_collider_changes_instead_of_queued_loads() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.1);
        let body = world.add_sphere(Point3D::new(3.0, 0.0, 0.0), 0.5, 1.0, 0.0, 0.0);
        let bound = crate::Property::default();
        let read = || {
            world.ray_cast(
                Point3D::default(),
                Vector3D::new(1.0, 0.0, 0.0),
                10.0,
                1,
                0,
                false,
            )
        };
        assert_eq!(bound.get(read).distance, 2.5);
        assert!(world.apply_force(body, Vector3D::new(10.0, 0.0, 0.0)));
        assert!(!bound.is_dirty());
        assert!(world.step());
        assert!(bound.is_dirty());
        assert!(bound.get(read).distance > 2.5);
        assert!(world.set_collision_filter(body, 1, 0));
        assert!(bound.is_dirty());
        assert_eq!(bound.get(read).body, 0);
    }

    #[test]
    fn queries_rebuild_with_sparse_collider_handles_after_removal() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.01);
        let make_box = |x| {
            world.add_box(
                Point3D::new(x, 0.0, 0.0),
                Vector3D::new(1.0, 1.0, 1.0),
                0.0,
                0.0,
                0.0,
            )
        };
        let bodies = [make_box(2.0), make_box(4.0), make_box(6.0)];
        let query = || {
            world
                .ray_cast(
                    Point3D::default(),
                    Vector3D::new(1.0, 0.0, 0.0),
                    8.0,
                    1,
                    0,
                    false,
                )
                .body
        };
        for body in bodies {
            assert_ne!(body, 0);
            assert_eq!(query(), body);
            assert!(world.remove(body));
        }
        assert_eq!(query(), 0);
    }

    #[test]
    fn convex_sweeps_hit_off_axis_geometry_at_the_surface() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.02);
        let origin = Point3D::default();
        let rotation = Vector3D::default();
        let direction = Vector3D::new(1.0, 0.0, 0.0);
        let sensor = world.add_box_trigger(
            Point3D::new(1.0, 0.0, 0.0),
            Vector3D::new(0.2, 0.3, 0.3),
            rotation,
        );
        let first = world.add_box(
            Point3D::new(2.0, 0.5, 0.0),
            Vector3D::new(0.6, 0.4, 0.6),
            0.0,
            0.0,
            0.0,
        );
        let second = world.add_box(
            Point3D::new(4.0, 0.4, 0.0),
            Vector3D::new(0.6, 0.4, 0.6),
            0.0,
            0.0,
            0.0,
        );
        let sphere = || {
            PhysicsCollider3D::prepare(&crate::VecModel::from(vec![0]), |_| {
                crate::PhysicsShape3D::new("sphere", origin, Vector3D::new(0.9, 0.9, 0.9), [0.0; 3])
            })
        };
        assert_eq!(
            world.ray_cast(origin, direction, 6.0, ALL, 0, false).body,
            0
        );
        let filtered = PhysicsQueryFilter3D::default();
        let hit = world.shape_cast(origin, rotation, sphere(), direction, 6.0, filtered);
        assert_eq!(hit.body, first);
        assert!(
            (hit.distance - (1.7 - (0.45_f64.powi(2) - 0.3_f64.powi(2)).sqrt())).abs() < 0.001,
            "{hit:?}"
        );
        assert!(
            (hit.position.x - 1.7).abs() < 0.001 && (hit.position.y - 0.3).abs() < 0.001,
            "{hit:?}"
        );
        assert!(hit.normal.x < -0.6 && hit.normal.y < -0.6, "{hit:?}");
        assert_eq!(
            world
                .shape_cast(origin, rotation, sphere(), direction, 1.0, filtered)
                .body,
            0
        );
        let all = world.shape_cast_all(
            origin,
            rotation,
            sphere(),
            direction,
            6.0,
            PhysicsQueryFilter3D::new(ALL, 0, true),
        );
        assert_eq!(
            all.iter().map(|hit| hit.body).collect::<Vec<_>>(),
            [sensor, first, second]
        );
        assert!(all[0].sensor);
        assert_eq!(all[1], hit);
        let penetrating = world.shape_cast(
            Point3D::new(2.0, 0.5, 0.0),
            rotation,
            sphere(),
            direction,
            6.0,
            filtered,
        );
        assert_eq!(penetrating.body, first);
        assert_eq!(penetrating.distance, 0.0);
    }

    #[test]
    fn compound_volume_overlap_uses_rotation_and_filters_per_body() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.016);
        let origin = Point3D::default();
        let rotation = Vector3D::default();
        let probe_parts = crate::VecModel::from(vec![
            Point3D::new(-1.0, 0.0, 0.0),
            Point3D::new(1.0, 0.0, 0.0),
        ]);
        let probe = || {
            PhysicsCollider3D::prepare(&probe_parts, |center| {
                crate::PhysicsShape3D::new("box", *center, Vector3D::new(0.4, 0.4, 0.4), [0.0; 3])
            })
        };
        let body = world.add_sphere(Point3D::new(0.0, 0.0, 1.0), 0.3, 0.0, 0.0, 0.0);
        let sensor = world.add_box_trigger(
            Point3D::new(0.0, 0.0, -1.0),
            Vector3D::new(0.4, 0.4, 0.4),
            rotation,
        );
        assert!(world.set_collision_filter(sensor, 2, 0));
        let yaw = Vector3D::new(90.0, 0.0, 0.0);
        let all = PhysicsQueryFilter3D::new(ALL, 0, true);
        for filter in [
            all,
            PhysicsQueryFilter3D::new(4, 0, true),
            PhysicsQueryFilter3D::new(ALL, sensor, true),
            PhysicsQueryFilter3D::new(ALL, body, false),
        ] {
            let overlaps = world.shape_overlap(origin, yaw, probe(), filter);
            let start = Point3D::new(0., 0., -3.);
            let dir = Vector3D::new(0., 0., 1.);
            let sweeps = world.shape_cast_all(start, yaw, probe(), dir, 6., filter);
            for limit in [1, 2, i64::MAX] {
                assert_eq!(
                    world.shape_overlap_count(origin, yaw, probe(), filter, limit),
                    limit.min(overlaps.len() as i64)
                );
                assert_eq!(
                    world.shape_cast_count(start, yaw, probe(), (dir, 6.), filter, limit),
                    limit.min(sweeps.len() as i64)
                );
            }
            assert_eq!(
                world.shape_cast(start, yaw, probe(), dir, 6., filter),
                sweeps.first().copied().unwrap_or_default()
            );
        }
        assert!(
            world
                .shape_overlap(origin, rotation, probe(), all)
                .is_empty()
        );
        assert_eq!(
            world.shape_overlap(origin, yaw, probe(), all),
            [body, sensor]
        );
        assert_eq!(
            world.shape_overlap(origin, yaw, probe(), PhysicsQueryFilter3D::new(4, 0, true)),
            [sensor]
        );
        assert_eq!(
            world.shape_overlap(
                origin,
                yaw,
                probe(),
                PhysicsQueryFilter3D::new(ALL, sensor, true)
            ),
            [body]
        );
        let hits = world.shape_cast_all(
            Point3D::new(0.0, 0.0, -3.0),
            yaw,
            probe(),
            Vector3D::new(0.0, 0.0, 1.0),
            7.0,
            all,
        );
        assert_eq!(
            hits.iter().map(|hit| hit.body).collect::<Vec<_>>(),
            [sensor, body]
        );
        assert!(hits[0].distance < hits[1].distance);
    }

    #[test]
    fn convex_queries_contact_static_meshes_and_planes() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.016);
        let origin = Point3D::default();
        let size = Vector3D::new(1.0, 1.0, 1.0);
        let zero = Vector3D::default();
        let prepare = |kind, mesh| {
            PhysicsCollider3D::prepare(&crate::VecModel::from(vec![0]), |_| {
                crate::PhysicsShape3D::new_with_mesh(kind, origin, size, [0.0; 3], mesh, |_| None)
            })
        };
        let mesh = world.add_body(
            origin,
            zero,
            prepare("mesh", "primitive:box"),
            0.0,
            0.0,
            0.0,
        );
        let plane = world.add_body(
            Point3D::new(0.0, -2.0, 0.0),
            zero,
            prepare("plane", ""),
            0.0,
            0.0,
            0.0,
        );
        assert!(mesh > 0 && plane > 0);
        let start = Point3D::new(0.0, 2.0, 0.0);
        let down = Vector3D::new(0.0, -1.0, 0.0);
        let filter = PhysicsQueryFilter3D::default();
        let hits = world.shape_cast_all(start, zero, prepare("sphere", ""), down, 6.0, filter);
        assert_eq!(
            hits.iter().map(|hit| hit.body).collect::<Vec<_>>(),
            [mesh, plane]
        );
        assert!((hits[0].position.y - 0.5).abs() < 1e-4, "{hits:?}");
        assert!((hits[1].position.y + 2.0).abs() < 1e-4, "{hits:?}");
        assert!(hits.iter().all(|hit| hit.normal.y > 0.999));
        assert_eq!(
            world
                .shape_cast(
                    start,
                    zero,
                    prepare("mesh", "primitive:box"),
                    down,
                    6.0,
                    filter
                )
                .body,
            0,
        );
        assert_eq!(
            world.shape_overlap(
                Point3D::new(0.0, 0.7, 0.0),
                zero,
                prepare("sphere", ""),
                filter
            ),
            [mesh],
        );
    }

    #[test]
    fn a_compound_body_has_one_hit_and_an_inside_origin_hits_its_exit_surface() {
        use crate::PhysicsShape3D;
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.016);
        let origin = Point3D::default();
        let direction = Vector3D::new(1.0, 0.0, 0.0);
        let rotation = Vector3D::default();
        let size = Vector3D::new(1.0, 1.0, 1.0);
        let centers = crate::VecModel::from(vec![origin, Point3D::new(2.0, 0.0, 0.0)]);
        let shapes = crate::PhysicsCollider3D::prepare(&centers, |center| {
            PhysicsShape3D::new("box", *center, size, [0.0; 3])
        });
        let body = world.add_body(origin, rotation, shapes, 0.0, 0.0, 0.0);
        assert!(body > 0);
        let hits = world.ray_cast_all(origin, direction, 6.0, ALL, 0, false);
        let filter = PhysicsQueryFilter3D::new(ALL, 0, false);
        let probe = || {
            PhysicsCollider3D::prepare(&centers, |center| {
                PhysicsShape3D::new("box", *center, size, [0.0; 3])
            })
        };
        assert_eq!(
            world.ray_cast_count(origin, direction, 6., filter, i64::MAX),
            1
        );
        assert_eq!(
            world.shape_overlap_count(origin, rotation, probe(), filter, i64::MAX),
            1
        );
        assert_eq!(
            world.shape_cast_count(
                Point3D::new(-4., 0., 0.),
                rotation,
                probe(),
                (direction, 10.),
                filter,
                i64::MAX
            ),
            1
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].distance, 0.5);
        assert_eq!(hits[0].body, body);
        assert_eq!(
            world.ray_cast(origin, direction, 6.0, ALL, 0, false),
            hits[0]
        );
    }

    #[test]
    fn batch_rays_match_each_individual_probe_and_preserve_invalid_lanes() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.1);
        let direction = Vector3D::new(1., 0., 0.);
        let body = world.add_box(
            Point3D::new(5., 0., 0.),
            Vector3D::new(2., 2., 2.),
            0.,
            0.,
            0.,
        );
        let origins = [
            Point3D::default(),
            Point3D::new(0., 3., 0.),
            Point3D::new(f64::NAN, 0., 0.),
            Point3D::default(),
        ];
        let mut hits = [PhysicsHit3D::default(); 4];
        for (mask, ignore) in [(ALL, 0), (ALL, body), (0, 0)] {
            let filter = PhysicsQueryFilter3D::new(mask, ignore, false);
            let expected = origins.map(|o| world.ray_cast(o, direction, 8., mask, ignore, false));
            assert!(world.ray_cast_batch(&origins, direction, 8., filter, &mut hits));
            assert_eq!(hits, expected);
            let n = hits.iter().filter(|hit| hit.body != 0).count() as i64;
            assert_eq!(
                world.agent_ray_count(&origins, direction, 8., filter, false),
                n
            );
            assert_eq!(
                world.agent_ray_count(&origins, direction, 8., filter, true),
                4 - n
            );
            assert!(!world.ray_cast_batch(&origins, direction, 8., filter, &mut hits[..2]));
        }
    }

    #[test]
    fn bounded_counts_stop_at_distinct_body_thresholds() {
        for (limit, count, visited) in [(1, 1, 1), (2, 2, 3), (3, 3, 5), (i64::MAX, 3, 6)] {
            let mut steps = 0;
            let bodies = [7, 7, 8, 7, 9, 9].into_iter().inspect(|_| steps += 1);
            assert_eq!(BodyCount::collect(limit, bodies), count);
            assert_eq!(steps, visited);
        }
    }
}
