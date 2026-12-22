//! The controller's simulation history, independent of collider handles,
//! visual state and presentation. A host rebinds support by its own keys.
use super::PhysicsCharacterInput3D;
use rapier3d::prelude::Pose;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QueuedJump3D {
    pub speed: f32,
    pub seconds: f64,
    pub waited: u64,
    pub released: bool,
}

/// Values at a fixed-step boundary. Inputs, configuration and capsule pose
/// are supplied separately by the owner. Contact reports are per-step data.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterState3D {
    pub airborne: [f32; 3],
    pub gravity_velocity: [f32; 3],
    pub platform_velocity: [f32; 3],
    pub departure_velocity: [f32; 3],
    pub carried: [f64; 3],
    pub climbing: bool,
    pub grounded: bool,
    pub hit_wall: bool,
    pub hit_ceiling: bool,
    pub since_ground: Option<u64>,
    pub buffered_jump: Option<QueuedJump3D>,
    pub release_open: bool,
    pub jumps: i64,
    pub air_used: i64,
    pub air_count: i64,
    pub wall_normal: Option<[f32; 3]>,
    pub wall_sliding: bool,
    pub wall_count: i64,
    pub wall_push: [f32; 3],
    pub wall_lock: f64,
}

impl CharacterState3D {
    pub fn valid(&self) -> bool {
        [
            self.airborne,
            self.gravity_velocity,
            self.platform_velocity,
            self.departure_velocity,
            self.wall_push,
        ]
        .into_iter()
        .flatten()
        .all(f32::is_finite)
            && self.carried.into_iter().all(f64::is_finite)
            && self.wall_lock.is_finite()
            && self.wall_lock >= 0.
            && self.jumps >= 0
            && self.air_count >= 0
            && self.wall_count >= 0
            && self.air_used >= 0
            && self.air_used <= self.air_count
            && self.air_count.saturating_add(self.wall_count) <= self.jumps
            && self
                .wall_normal
                .is_none_or(|[x, y, z]| (x.hypot(y).hypot(z) - 1.).abs() < 0.001)
            && (!self.wall_sliding || self.wall_normal.is_some())
            && self.buffered_jump.is_none_or(|q| {
                q.speed >= 0. && q.speed.is_finite() && q.seconds.is_finite() && q.seconds > 0.
            })
    }
}

impl PhysicsCharacterInput3D {
    /// Apply the same units and validation as an authored scene character.
    pub fn valid(&self) -> bool {
        self.radius > 0.
            && self.radius as f32 > 0.
            && self.segment_height >= 0.
            && ((2. * self.radius + self.segment_height) as f32).is_finite()
            && super::character::AirJumpOptions::new(self.air_jumps, self.air_jump_speed).is_some()
            && self.prepare(Pose::IDENTITY).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PhysicsWorld3D, Point3D, Vector3D};
    #[test]
    fn reversing_and_strafing_leave_a_wall_skin_without_crossing_the_solid() {
        for kinematic in [false, true] {
            for away in [true, false] {
                let world = PhysicsWorld3D::new(Vector3D::new(0., -9.81, 0.), 0.02);
                world.add_box(
                    Point3D::new(0., -0.5, 0.),
                    Vector3D::new(36., 1., 24.),
                    0.,
                    0.5,
                    0.,
                );
                let wall = world.add_box(
                    Point3D::new(0., 1., 0.),
                    Vector3D::new(2., 2., 2.),
                    if kinematic { 1. } else { 0. },
                    0.5,
                    0.,
                );
                if kinematic {
                    assert!(world.set_kinematic(wall, true));
                }
                let actor = world.add_character(Point3D::new(-5., 0.88, 0.), 0.32, 1.12);
                assert!(world.set_character_hit_reports(actor, true));
                assert!(world.set_character_movement(actor, Vector3D::new(5., 0., 0.)));
                for _ in 0..85 {
                    assert!(world.step());
                }
                let prior = world.position(actor);
                assert!(prior.x < -1.31 && prior.x > -1.4, "{prior:?}");
                let next = if away {
                    Vector3D::new(-5., 0., 0.)
                } else {
                    Vector3D::new(0., 0., 5.)
                };
                assert!(world.set_character_movement(actor, next));
                for i in 1..=3 {
                    assert!(world.step());
                    let p = world.position(actor);
                    let stride = if away { prior.x - p.x } else { p.z - prior.z };
                    let normals = world
                        .character_hits(actor)
                        .into_iter()
                        .map(|h| h.normal)
                        .take(3)
                        .collect::<Vec<_>>();
                    assert!(
                        p.x <= -1.31 && stride > 0.09 * f64::from(i),
                        "kinematic={kinematic} away={away} step={i} {prior:?} to {p:?}, contacts {normals:?}"
                    );
                }
            }
        }
    }
    #[test]
    fn configure_restore_and_resume_a_released_air_jump_at_the_same_height() {
        let step = 0.02;
        let start = |at| {
            let w = PhysicsWorld3D::new(Vector3D::new(0., -10., 0.), step);
            let ground = w.add_box(
                Point3D::new(0., -0.5, 0.),
                Vector3D::new(20., 1., 20.),
                0.,
                0.,
                0.,
            );
            let actor = w.add_character(at, 0.3, 1.);
            let config = PhysicsCharacterInput3D {
                radius: 0.3,
                segment_height: 1.,
                movement: Vector3D::new(1., 0., 0.),
                gravity: None,
                mid_air_control: true,
                inherit_platform_velocity: true,
                wall_slide_speed: 1.,
                wall_jump_speed: 2.,
                wall_jump_lock_seconds: 0.12,
                air_jumps: 1,
                air_jump_speed: 3.5,
                step_height: Some(0.15),
                snap_distance: Some(0.1),
                max_slope: Some(45.),
                push_mass: 1.,
                report_hits: true,
            };
            assert!(config.valid());
            assert!(w.configure_character(actor, &config));
            let bad = PhysicsCharacterInput3D {
                max_slope: Some(90.),
                ..config
            };
            assert!(!bad.valid());
            assert!(!w.configure_character(actor, &bad));
            (w, actor, ground)
        };
        let (w, id, _) = start(Point3D::new(0., 1., 0.));
        for _ in 0..20 {
            assert!(w.step());
        }
        assert!(w.character_grounded(id));
        assert!(w.jump_character(id, 4.));
        for _ in 0..4 {
            assert!(w.step());
        }
        assert!(w.jump_character(id, 4.));
        assert!(w.release_character_jump(id, 0.6));
        assert!(w.step());
        let state = w.character_state(id).unwrap();
        assert_eq!((state.jumps, state.air_count), (2, 1));
        let (copy, other, base) = start(w.position(id));
        assert!(!copy.restore_character_state(other, base, &state));
        assert!(!copy.restore_character_state(
            other,
            0,
            &CharacterState3D {
                wall_lock: f64::NAN,
                ..state
            }
        ));
        assert!(copy.restore_character_state(other, 0, &state));
        for _ in 0..45 {
            assert!(w.step() && copy.step());
            assert_eq!(w.character_state(id), copy.character_state(other));
            assert_eq!(w.position(id), copy.position(other));
        }
        assert!(copy.character_grounded(other));
    }
}
