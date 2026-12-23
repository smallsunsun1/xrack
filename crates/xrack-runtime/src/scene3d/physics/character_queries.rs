//! Narrow-phase queries for the simultaneous character controller. Rapier
//! still owns the broad phase, shape hits, contact manifolds and slide rules.
use super::{Pose, Rotation, Vector};
use rapier3d::parry::{
    query::{
        ClosestPoints, Contact, DefaultQueryDispatcher, NonlinearRigidMotion, QueryDispatcher,
        ShapeCastHit, ShapeCastOptions, ShapeDistance, ShapeIntersection, Unsupported,
    },
    shape::{Capsule, Shape},
};
use std::sync::Mutex;

pub(super) struct CharacterQueries {
    recent: Mutex<Box<[Option<Entry>]>>,
}
impl Default for CharacterQueries {
    fn default() -> Self {
        Self {
            recent: Mutex::new(vec![None; SLOTS].into_boxed_slice()),
        }
    }
}

// Use only exact, value-based keys. No collider or world handle can escape a
// query snapshot, including when a Tokio worker later runs a different world.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Other {
    Box([u32; 3]),
    Capsule([u32; 7]),
}
fn capsule_key(shape: &Capsule) -> [u32; 7] {
    let a = shape.segment.a;
    let b = shape.segment.b;
    [a.x, a.y, a.z, b.x, b.y, b.z, shape.radius].map(f32::to_bits)
}
fn upright(shape: &Capsule) -> bool {
    let a = shape.segment.a;
    let b = shape.segment.b;
    a.x == 0. && a.z == 0. && b.x == 0. && b.z == 0. && a.y == -b.y
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cast {
    fixed: Other,
    moving: [u32; 7],
    translation: [u32; 3],
    rotation: [u32; 4],
    direction: [u32; 3],
    distance: u32,
    stop: bool,
    geometry: bool,
}

#[derive(Clone, Copy)]
struct Entry {
    cast: Cast,
    limit: f32,
    result: Option<ShapeCastHit>,
}
// Dense contacts tend to repeat a small set of floor, side and stair
// sweeps. A miss only covers the tested interval. A hit stores the
// first contact and is valid at all limits that include that contact.
const SLOTS: usize = 32;
impl Cast {
    fn slot(self) -> usize {
        let [x, y, z] = self.translation;
        let [dx, dy, dz] = self.direction;
        let mixed = x
            ^ y.rotate_left(9)
            ^ z.rotate_left(19)
            ^ dx.rotate_left(13)
            ^ dy.rotate_left(5)
            ^ dz.rotate_right(5)
            ^ self.distance;
        (mixed.wrapping_mul(0x9e3779b9) >> (u32::BITS - SLOTS.ilog2())) as usize
    }
}

fn separated(center: Vector, velocity: Vector, limit: f32, extents: Vector, radius: f32) -> bool {
    // An enclosing box for the *entire* swept center segment. Axial core
    // extents are included before comparing the Euclidean radius, so misses
    // in the diagonal corners of the broad-phase AABB cost no GJK solve.
    // Center the sweep at its midpoint. A symmetric box based at the start
    // would include an equal distance behind the moving character.
    let delta = velocity * limit;
    let travel = delta.abs();
    let gap = ((center + delta * 0.5).abs() - travel * 0.5 - extents).max(Vector::ZERO);
    let scale = center
        .abs()
        .max_element()
        .max(extents.max_element())
        .max(travel.max_element());
    let padded = radius + 0.003 + 0.0001 * (scale + radius);
    gap.length_squared() > padded * padded
}

impl QueryDispatcher for CharacterQueries {
    fn cast_shapes(
        &self,
        position: &Pose,
        velocity: Vector,
        a: &dyn Shape,
        b: &dyn Shape,
        options: ShapeCastOptions,
    ) -> Result<Option<ShapeCastHit>, Unsupported> {
        let solve = || DefaultQueryDispatcher.cast_shapes(position, velocity, a, b, options);
        let Some(cap) = b.as_capsule() else {
            return solve();
        };
        if !upright(cap)
            || position.rotation != Rotation::IDENTITY
            || !(0.0..=1024.).contains(&options.max_time_of_impact)
            || !options.target_distance.is_finite()
            || options.target_distance < 0.
            || !velocity.is_finite()
            || !position.translation.is_finite()
        {
            return solve();
        }
        let axis = Vector::Y * cap.segment.b.y.abs();
        let skin = cap.radius + options.target_distance;
        enum Obstacle<'a> {
            Body(&'a Capsule),
            Box(&'a rapier3d::parry::shape::Cuboid),
        }
        let (fixed, extents, radius, shape) =
            if let Some(other) = a.as_capsule().filter(|s| upright(s)) {
                (
                    Other::Capsule(capsule_key(other)),
                    axis + Vector::Y * other.segment.b.y.abs(),
                    skin + other.radius,
                    Obstacle::Body(other),
                )
            } else if let Some(cube) = a.as_cuboid() {
                (
                    Other::Box(cube.half_extents.to_array().map(f32::to_bits)),
                    axis + cube.half_extents,
                    skin,
                    Obstacle::Box(cube),
                )
            } else {
                return solve();
            };
        if separated(
            position.translation,
            velocity,
            options.max_time_of_impact,
            extents,
            radius,
        ) {
            return Ok(None);
        }
        let cast = Cast {
            fixed,
            moving: capsule_key(cap),
            translation: position.translation.to_array().map(f32::to_bits),
            rotation: position.rotation.to_array().map(f32::to_bits),
            direction: velocity.to_array().map(f32::to_bits),
            distance: options.target_distance.to_bits(),
            stop: options.stop_at_penetration,
            geometry: options.compute_impact_geometry_on_penetration,
        };
        // Same Parry support-map solver as DefaultQueryDispatcher for
        // these two pairs. Keeping concrete shapes lets Rust inline the
        // support point queries inside the GJK iterations.
        let solve = || {
            use rapier3d::parry::query::details::cast_shapes_support_map_support_map as cast_pair;
            match shape {
                Obstacle::Body(body) => cast_pair(position, velocity, body, cap, options),
                Obstacle::Box(cube) => cast_pair(position, velocity, cube, cap, options),
            }
        };
        let slot = cast.slot();
        // Each job owns its characters for the duration of the step. The
        // mutex lets the dispatcher satisfy Rapier's Sync contract. An
        // observer using a shared snapshot need not wait for this cache.
        let Ok(mut entries) = self.recent.try_lock() else {
            return Ok(solve());
        };
        let limit = options.max_time_of_impact;
        if let Some(entry) = entries[slot]
            && entry.cast == cast
            && (entry.result.is_some() || limit <= entry.limit)
        {
            // Parry computes directional distance first, then filters it by
            // max_time_of_impact. A shorter sweep must never gain a hit.
            return Ok(entry.result.filter(|h| h.time_of_impact <= limit));
        }
        let result = solve();
        entries[slot] = Some(Entry {
            cast,
            limit,
            result,
        });
        Ok(result)
    }
    fn intersection_test(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
    ) -> Result<ShapeIntersection, Unsupported> {
        DefaultQueryDispatcher.intersection_test(p, a, b)
    }
    fn distance(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
    ) -> Result<ShapeDistance, Unsupported> {
        DefaultQueryDispatcher.distance(p, a, b)
    }
    fn contact(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        limit: f32,
    ) -> Result<Option<Contact>, Unsupported> {
        DefaultQueryDispatcher.contact(p, a, b, limit)
    }
    fn closest_points(
        &self,
        p: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        limit: f32,
    ) -> Result<ClosestPoints, Unsupported> {
        DefaultQueryDispatcher.closest_points(p, a, b, limit)
    }
    fn cast_shapes_nonlinear(
        &self,
        m1: &NonlinearRigidMotion,
        a: &dyn Shape,
        m2: &NonlinearRigidMotion,
        b: &dyn Shape,
        start: f32,
        end: f32,
        stop: bool,
    ) -> Result<Option<ShapeCastHit>, Unsupported> {
        DefaultQueryDispatcher.cast_shapes_nonlinear(m1, a, m2, b, start, end, stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharacterJob, PhysicsWorld3D, Point3D, Vector3D};
    use rapier3d::parry::shape::{Ball, Cuboid};

    fn same_hit(expected: Option<ShapeCastHit>, actual: Option<ShapeCastHit>) {
        match (expected, actual) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                assert_eq!(a.time_of_impact.to_bits(), b.time_of_impact.to_bits());
                assert_eq!(
                    (a.normal1, a.normal2, a.witness1, a.witness2),
                    (b.normal1, b.normal2, b.witness1, b.witness2)
                );
                assert_eq!(
                    (a.status, a.subshape1, a.subshape2),
                    (b.status, b.subshape1, b.subshape2)
                );
            }
            pair => panic!("cast result differs: {pair:?}"),
        }
    }
    #[test]
    fn repeated_and_separated_casts_match_rapier_across_skin_and_shape_changes() {
        let a = Capsule::new_y(0.42, 0.37);
        let shorter = Capsule::new_y(0.05, 0.18);
        let b = Cuboid::new(Vector::new(1., 0.15, 1.8));
        let wall = Cuboid::new(Vector::new(0.05, 1., 2.));
        let horizontal = Capsule::new_x(0.6, 0.25);
        let sphere = Ball::new(0.4);
        let shapes: [&dyn Shape; 6] = [&a, &shorter, &b, &wall, &horizontal, &sphere];
        let mut seed = 7u32;
        let mut number = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 8388608. - 1.
        };
        let mut hits = 0;
        let queries = CharacterQueries::default();
        eprintln!(
            "cast cache slots={SLOTS} payload_bytes={}",
            SLOTS * std::mem::size_of::<Option<Entry>>()
        );
        for n in 0..8192 {
            let delta = if n % 5 == 0 {
                Vector::new(0.75 + number() * 0.0001, 0., 0.)
            } else {
                Vector::new(number(), number(), number()) * 1.8
            };
            let rotation = if n % 17 == 0 {
                Rotation::from_rotation_x(0.1)
            } else {
                Rotation::IDENTITY
            };
            let pose = Pose::from_parts(delta, rotation);
            let direction = if n % 11 == 0 {
                -Vector::X
            } else {
                Vector::new(number(), number(), number()).normalize_or_zero()
            };
            let other = shapes[n % shapes.len()];
            let moving = if n % 13 == 0 { &shorter } else { &a };
            for limit in [0.001, 0.3, 1.7, 0.3, 0.001] {
                let settings = ShapeCastOptions {
                    target_distance: if n % 5 == 0 { 0.01 } else { 0.002 },
                    stop_at_penetration: n % 2 == 1,
                    compute_impact_geometry_on_penetration: n % 3 != 0,
                    max_time_of_impact: limit,
                };
                let expected = DefaultQueryDispatcher
                    .cast_shapes(&pose, direction, other, moving, settings)
                    .unwrap();
                hits += usize::from(expected.is_some());
                for _ in 0..2 {
                    let result = queries
                        .cast_shapes(&pose, direction, other, moving, settings)
                        .unwrap();
                    same_hit(expected, result);
                }
            }
        }
        assert!(hits > 500 && hits < 39000);
    }

    #[test]
    fn shorter_sweeps_do_not_hide_later_contacts_or_reuse_early_hits() {
        let queries = CharacterQueries::default();
        let mover = Capsule::new_y(0.5, 0.25);
        let other = Capsule::new_y(0.45, 0.35);
        let cube = Cuboid::new(Vector::new(0.6, 0.6, 0.6));
        let pose = Pose::from_parts(Vector::new(1.5, 0.1, 0.), Rotation::IDENTITY);
        for target in [&other as &dyn Shape, &cube] {
            let check = |limit, distance| {
                let options = ShapeCastOptions {
                    target_distance: distance,
                    max_time_of_impact: limit,
                    ..Default::default()
                };
                let reference = DefaultQueryDispatcher
                    .cast_shapes(&pose, -Vector::X, target, &mover, options)
                    .unwrap();
                same_hit(
                    reference,
                    queries
                        .cast_shapes(&pose, -Vector::X, target, &mover, options)
                        .unwrap(),
                );
                reference
            };
            for distance in [0., 0.002, 0.12] {
                assert!(check(0.1, distance).is_none());
                let t = check(2., distance).unwrap().time_of_impact;
                assert!(check(t.next_down(), distance).is_none());
                assert!(check(t, distance).is_some());
                assert!(check(t.next_up(), distance).is_some());
            }
        }
    }

    #[test]
    fn opposing_crowds_keep_their_poses_contacts_and_support_on_stairs() {
        static SEEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        fn optimized(mut jobs: Vec<CharacterJob>, run: fn(&mut CharacterJob)) -> Vec<CharacterJob> {
            SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            jobs.iter_mut().for_each(run);
            jobs
        }
        fn reference(mut jobs: Vec<CharacterJob>, _: fn(&mut CharacterJob)) -> Vec<CharacterJob> {
            for job in &mut jobs {
                job.run_with(Some(&DefaultQueryDispatcher));
            }
            jobs
        }
        fn make() -> (PhysicsWorld3D, Vec<i64>) {
            let w = PhysicsWorld3D::new(Vector3D::new(0., -9.81, 0.), 1. / 60.);
            w.add_box(
                Point3D::new(0., -0.5, 0.),
                Vector3D::new(19., 1., 19.),
                0.,
                0.2,
                0.,
            );
            w.add_box(
                Point3D::new(0., 0.1, 0.),
                Vector3D::new(1.6, 0.2, 4.),
                0.,
                0.2,
                0.,
            );
            w.add_box(
                Point3D::new(0., 0.9, 2.3),
                Vector3D::new(0.3, 1.8, 1.),
                0.,
                0.2,
                0.,
            );
            let mut ids = Vec::new();
            for index in 0..144 {
                let x = (f64::from(index % 12) - 5.5) * 0.72;
                let z = (f64::from(index / 12) - 5.5) * 0.68;
                let id = w.add_character(Point3D::new(x, 1.05, z), 0.28, 0.84);
                assert!(id > 0);
                assert!(w.set_character_options(id, 0.32, 0.25, 45., 1.));
                ids.push(id);
            }
            (w, ids)
        }
        let (a, ids) = make();
        let (b, others) = make();
        assert_eq!(ids, others);
        let mut walls = 0;
        for step in 0..84 {
            for &id in &ids {
                let p = a.position(id);
                let v = Vector3D::new(-p.x * 1.2, 0., -p.z * 1.2);
                assert!(a.set_character_movement(id, v) && b.set_character_movement(id, v));
            }
            assert!(a.step_with(Some(reference)));
            assert!(b.step_with(Some(optimized)));
            for &id in &ids {
                assert_eq!(a.position(id), b.position(id), "actor {id} at step {step}");
                assert_eq!(a.character_state(id), b.character_state(id));
                assert_eq!(a.character_collisions(id), b.character_collisions(id));
                assert_eq!(a.character_support(id), b.character_support(id));
                walls += usize::from(b.character_hit_wall(id));
            }
        }
        assert!(walls > 0);
        assert_eq!(SEEN.load(std::sync::atomic::Ordering::Relaxed), 84);
    }
}
