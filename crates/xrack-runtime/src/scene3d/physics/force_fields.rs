//! Local acceleration and drag for overlapping dynamic bodies.

use std::collections::BTreeMap;

use nalgebra::Vector3;
use rapier3d::prelude::{Collider, Pose, QueryFilter, SharedShape, Vector};

use super::{Load, PhysicsWorld3D, Simulation, scene_pose, vector};
use crate::{Point3D, Vector3D};

pub const MAX_PHYSICS_FORCE_FIELDS: usize = 64;

#[derive(Clone, Copy, Default)]
pub struct PhysicsForceField3D {
    pub center: Point3D,
    pub size: Vector3D,
    pub rotation: Vector3D,
    pub radius: f64,
    pub acceleration: Vector3D,
    pub attraction: f64,
    pub drag: f64,
    pub group_mask: i64,
    pub priority: i64,
    pub replace_gravity: bool,
}

pub(super) struct ForceField {
    pose: Pose,
    shape: SharedShape,
    acceleration: Vector3<f64>,
    attraction: f64,
    drag: f64,
    group_mask: u32,
    priority: i64,
    replace_gravity: bool,
}

impl ForceField {
    fn prepare(field: PhysicsForceField3D) -> Option<Self> {
        let pose = scene_pose(field.center, field.rotation)?;
        let radius = field.radius as f32;
        let shape = if field.radius == 0.0 {
            let half = vector([field.size.x * 0.5, field.size.y * 0.5, field.size.z * 0.5])?;
            if half.min_element() <= 0.0 {
                return None;
            }
            SharedShape::cuboid(half.x, half.y, half.z)
        } else if radius.is_finite() && radius > 0.0 {
            SharedShape::ball(radius)
        } else {
            return None;
        };
        let bounds = shape.compute_aabb(&pose);
        let acceleration = vector([
            field.acceleration.x,
            field.acceleration.y,
            field.acceleration.z,
        ])?;
        if !bounds.mins.is_finite()
            || !bounds.maxs.is_finite()
            || !(field.attraction as f32).is_finite()
            || !field.drag.is_finite()
            || field.drag < 0.0
        {
            return None;
        }
        Some(Self {
            pose,
            shape,
            acceleration: wide(acceleration),
            attraction: field.attraction,
            drag: field.drag,
            group_mask: u32::try_from(field.group_mask).ok()?,
            priority: field.priority,
            replace_gravity: field.replace_gravity,
        })
    }
}

#[derive(Default)]
struct LocalLoad {
    last_field: Option<usize>,
    acceleration: Vector3<f64>,
    drag: f64,
    replace_gravity: bool,
}

impl PhysicsWorld3D {
    /// Atomically replace the fields used by every subsequent physics substep.
    pub fn set_force_fields(&self, fields: impl IntoIterator<Item = PhysicsForceField3D>) -> bool {
        let fields = fields.into_iter();
        let mut prepared = Vec::with_capacity(fields.size_hint().0.min(MAX_PHYSICS_FORCE_FIELDS));
        for field in fields {
            let Some(field) = ForceField::prepare(field) else {
                return false;
            };
            if prepared.len() >= MAX_PHYSICS_FORCE_FIELDS {
                return false;
            }
            prepared.push(field);
        }
        prepared.sort_by_key(|field| std::cmp::Reverse(field.priority));
        self.update_selectively(|simulation| {
            simulation.force_fields = prepared;
            Some(((), false))
        })
        .is_some()
    }
}

impl Simulation {
    pub(super) fn queue_field_loads(&mut self) {
        if self.force_fields.is_empty() {
            return;
        }
        self.prepare_query_bvh();
        let mut loads = BTreeMap::<i64, LocalLoad>::new();
        for (index, field) in self.force_fields.iter().enumerate() {
            if field.group_mask == 0 {
                continue;
            }
            let accepts = |_, collider: &Collider| {
                collider.is_enabled()
                    && collider.collision_groups().memberships.bits() & field.group_mask != 0
            };
            let filter = QueryFilter {
                predicate: Some(&accepts),
                ..QueryFilter::only_dynamic()
            }
            .exclude_sensors();
            let query = self.query_pipeline(filter);
            for (_, collider) in query.intersect_shape(field.pose, field.shape.as_ref()) {
                let Some(body) = collider
                    .parent()
                    .and_then(|handle| self.world.bodies.get(handle))
                    .filter(|body| body.is_enabled())
                else {
                    continue;
                };
                let id = collider.user_data as i64;
                let load = loads.entry(id).or_default();
                if load.last_field == Some(index) || load.replace_gravity {
                    continue;
                }
                load.last_field = Some(index);
                load.acceleration += field.acceleration;
                if field.attraction != 0.0 {
                    let offset = wide(field.pose.translation) - wide(body.center_of_mass());
                    if let Some(direction) = offset.try_normalize(1.0e-8) {
                        load.acceleration += direction * field.attraction;
                    }
                }
                load.drag += field.drag;
                load.replace_gravity = field.replace_gravity;
            }
        }
        let dt = f64::from(self.world.integration_parameters.dt);
        let gravity = wide(self.world.gravity);
        for (id, load) in loads {
            let Some(body) = self
                .bodies
                .get(&id)
                .and_then(|handle| self.world.bodies.get(*handle))
            else {
                continue;
            };
            let drag = -(-load.drag * dt).exp_m1() / dt;
            let mut acceleration = load.acceleration - wide(body.linvel()) * drag;
            if load.replace_gravity {
                acceleration -= gravity * f64::from(body.gravity_scale());
            }
            let force = acceleration * f64::from(body.mass());
            if let Some(force) = vector([force.x, force.y, force.z])
                && force != Vector::ZERO
            {
                let _ = self.add_queued_load(
                    id,
                    Load {
                        force,
                        torque: Vector::ZERO,
                    },
                );
            }
        }
    }
}

fn wide(vector: Vector) -> Vector3<f64> {
    Vector3::new(vector.x.into(), vector.y.into(), vector.z.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(acceleration: Vector3D) -> PhysicsForceField3D {
        PhysicsForceField3D {
            size: Vector3D::new(4.0, 4.0, 4.0),
            acceleration,
            group_mask: 2,
            ..PhysicsForceField3D::default()
        }
    }

    fn near(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1.0e-4, "{actual} != {expected}");
    }

    #[test]
    fn field_precedence_handles_mass_mask_invalid_updates_and_substeps() {
        let world = PhysicsWorld3D::new(Vector3D::new(0.0, -6.0, 0.0), 1.0 / 60.0);
        let light = world.add_sphere(Point3D::new(-0.6, 0.0, 0.0), 0.1, 1.0, 0.0, 0.0);
        let heavy = world.add_sphere(Point3D::new(0.6, 0.0, 0.0), 0.1, 3.0, 0.0, 0.0);
        let excluded = world.add_sphere(Point3D::new(0.0, 0.0, 0.6), 0.1, 1.0, 0.0, 0.0);
        assert!(world.set_collision_filter(light, 1, 0));
        assert!(world.set_collision_filter(heavy, 1, 0));
        assert!(world.set_collision_filter(excluded, 0, 0));
        let wind = PhysicsForceField3D {
            priority: 11,
            ..field(Vector3D::new(2.0, 0.0, 0.0))
        };
        let zero_gravity = PhysicsForceField3D {
            priority: 10,
            replace_gravity: true,
            ..field(Vector3D::default())
        };
        let lower = field(Vector3D::new(-30.0, -50.0, 0.0));
        assert!(world.set_force_fields([lower, zero_gravity, wind]));
        assert!(!world.set_force_fields([
            wind,
            PhysicsForceField3D {
                radius: -1.0,
                ..wind
            }
        ]));
        assert!(!world.set_force_fields([wind; MAX_PHYSICS_FORCE_FIELDS + 1]));
        assert_eq!(world.advance(0.25, 20), 15);
        for body in [light, heavy] {
            near(world.velocity(body).x, 0.5);
            near(world.velocity(body).y, 0.0);
        }
        near(world.velocity(excluded).x, 0.0);
        near(world.velocity(excluded).y, -1.5);
        // A replacement truncates contributors of equal priority after its row.
        let wind = PhysicsForceField3D {
            priority: 10,
            ..wind
        };
        assert!(world.set_force_fields([zero_gravity, wind]));
        assert!(world.step());
        near(world.velocity(light).x, 0.5);
        assert!(world.set_force_fields([]));
        assert!(world.step());
        near(world.velocity(light).y, -0.1);
    }

    #[test]
    fn point_field_preserves_explicit_loads_and_uses_fresh_collider_positions() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 1.0 / 60.0);
        let body = world.add_sphere(Point3D::new(0.8, 0.0, 0.0), 0.1, 1.0, 0.0, 0.0);
        assert!(world.set_collision_filter(body, 1, 0));
        assert!(world.set_force_fields([PhysicsForceField3D {
            radius: 1.0,
            attraction: 6.0,
            ..field(Vector3D::default())
        }]));
        assert!(world.set_continuous_load(body, Vector3D::new(0.0, 3.0, 0.0), Vector3D::default()));
        assert!(world.apply_force(body, Vector3D::new(0.0, 0.0, 6.0)));
        assert!(world.step());
        near(world.velocity(body).x, -0.1);
        near(world.velocity(body).y, 0.05);
        near(world.velocity(body).z, 0.1);
        assert!(world.set_force_fields([]));
        assert!(world.step());
        near(world.velocity(body).x, -0.1);
        near(world.velocity(body).y, 0.1);
        near(world.velocity(body).z, 0.1);

        assert!(world.set_force_fields([field(Vector3D::new(6.0, 0.0, 0.0))]));
        assert!(world.reset_body(body, Point3D::new(4.0, 0.0, 0.0), Vector3D::default()));
        assert!(world.step());
        near(world.velocity(body).x, 0.0);
        assert!(world.reset_body(body, Point3D::default(), Vector3D::default()));
        assert!(world.step());
        near(world.velocity(body).x, 0.1);
    }
}
