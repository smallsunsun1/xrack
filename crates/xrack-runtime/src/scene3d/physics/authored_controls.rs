use rapier3d::prelude::{ColliderBuilder, LockedAxes, Pose, RigidBody, Rotation, Vector};

use crate::{Point3D, Quaternion3D, Vector3D};

use super::{
    Simulation,
    character::{AirJumpOptions, Character},
    character_wall::WallOptions,
    dynamics::{axis_locks, install_axis_locks},
    kinematic::pose_about_pivot,
    mass::AuthoredMass,
    vector,
};

#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene3d) enum BodyControl {
    Dynamic(DynamicControl),
    Kinematic(KinematicTarget),
    Character(CharacterControl),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::scene3d) struct DynamicControl {
    pub mass: Option<AuthoredMass>,
    pub kinematic: Option<bool>,
    pub target: Option<KinematicTarget>,
    pub gravity_enabled: Option<bool>,
    pub gravity_scale: Option<f64>,
    pub linear_damping: Option<f64>,
    pub angular_damping: Option<f64>,
    pub linear_axis_lock: Option<i64>,
    pub angular_axis_lock: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene3d) struct KinematicTarget {
    pub position: Point3D,
    pub orientation: Quaternion3D,
    pub pivot: Vector3D,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene3d) struct CharacterControl {
    pub radius: f64,
    pub segment_height: f64,
    pub movement: Vector3D,
    pub gravity: Option<Vector3D>,
    pub mid_air_control: bool,
    pub inherit_platform_velocity: bool,
    pub wall_slide_speed: f64,
    pub wall_jump_speed: f64,
    pub wall_jump_lock_seconds: f64,
    pub air_jumps: i64,
    pub air_jump_speed: f64,
    pub step_height: Option<f64>,
    pub snap_distance: Option<f64>,
    pub max_slope: Option<f64>,
    pub push_mass: f64,
    pub report_hits: bool,
}

pub(super) enum PreparedBodyControl {
    Dynamic {
        input: DynamicInput,
        kinematic: Option<bool>,
        target: Option<Pose>,
    },
    Kinematic(Pose),
    Character(CharacterInput),
}

impl KinematicTarget {
    pub(super) fn prepare(self, placement: Pose) -> Option<Pose> {
        let [x, y, z, w] = self.orientation.components().map(|value| value as f32);
        let rotation = Rotation::from_xyzw(x, y, z, w).normalize();
        let translation = vector([self.position.x, self.position.y, self.position.z])?;
        let local = pose_about_pivot(Pose::from_parts(translation, rotation), self.pivot)?;
        let pose = placement * local;
        pose.translation.is_finite().then_some(pose)
    }
}

pub(super) struct DynamicInput {
    gravity_scale: Option<f32>,
    linear_damping: Option<f32>,
    angular_damping: Option<f32>,
    linear_axis_lock: Option<LockedAxes>,
    angular_axis_lock: Option<LockedAxes>,
}

pub(super) struct CharacterInput {
    pub movement: Vector,
    pub gravity: Option<Vector>,
    pub mid_air_control: bool,
    pub inherit_platform_velocity: bool,
    pub wall: WallOptions,
    pub air: AirJumpOptions,
    pub step_height: f32,
    pub snap_distance: Option<f32>,
    pub slope: Option<f32>,
    pub push_mass: f32,
    pub report_hits: bool,
}

fn nonnegative(value: f64) -> Option<f32> {
    let value = value as f32;
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn optional<T, U>(input: Option<T>, parse: impl FnOnce(T) -> Option<U>) -> Option<Option<U>> {
    match input {
        Some(input) => Some(Some(parse(input)?)),
        None => Some(None),
    }
}

impl DynamicControl {
    fn prepare(&self) -> Option<DynamicInput> {
        let scale = optional(self.gravity_scale, |scale| {
            let scale = scale as f32;
            scale.is_finite().then_some(scale)
        })?;
        let gravity_scale = match self.gravity_enabled {
            Some(false) => Some(0.0),
            Some(true) => Some(scale.unwrap_or(1.0)),
            None => scale,
        };
        Some(DynamicInput {
            gravity_scale,
            linear_damping: optional(self.linear_damping, nonnegative)?,
            angular_damping: optional(self.angular_damping, nonnegative)?,
            linear_axis_lock: optional(self.linear_axis_lock, |mask| axis_locks(mask, 0))?,
            angular_axis_lock: optional(self.angular_axis_lock, |mask| axis_locks(0, mask))?,
        })
    }
}

impl DynamicInput {
    fn apply(self, body: &mut RigidBody) -> bool {
        let mut changed = false;
        if let Some(scale) = self.gravity_scale
            && scale != body.gravity_scale()
        {
            body.set_gravity_scale(scale, true);
            changed = true;
        }
        if let Some(damping) = self.linear_damping
            && damping != body.linear_damping()
        {
            body.set_linear_damping(damping);
            body.wake_up(true);
            changed = true;
        }
        if let Some(damping) = self.angular_damping
            && damping != body.angular_damping()
        {
            body.set_angular_damping(damping);
            body.wake_up(true);
            changed = true;
        }
        let current = body.locked_axes();
        let linear = self
            .linear_axis_lock
            .unwrap_or(current & LockedAxes::TRANSLATION_LOCKED);
        let angular = self
            .angular_axis_lock
            .unwrap_or(current & LockedAxes::ROTATION_LOCKED);
        let locks = linear | angular;
        if locks != current {
            install_axis_locks(body, locks);
            changed = true;
        }
        changed
    }
}

impl CharacterControl {
    pub(super) fn capsule(&self) -> Option<(ColliderBuilder, Character)> {
        Character::capsule(self.radius, self.segment_height)
    }

    fn prepare(&self, placement: Pose) -> Option<CharacterInput> {
        let movement =
            placement.rotation * vector([self.movement.x, self.movement.y, self.movement.z])?;
        let gravity = match self.gravity {
            Some(value) => Some(vector([value.x, value.y, value.z])?),
            None => None,
        };
        if !movement.is_finite()
            || (placement.rotation * Vector::Y - Vector::Y).length_squared() > 1.0e-6
        {
            return None;
        }
        let height = self.segment_height + 2.0 * self.radius;
        Some(CharacterInput {
            movement,
            gravity,
            mid_air_control: self.mid_air_control,
            inherit_platform_velocity: self.inherit_platform_velocity,
            wall: WallOptions::new(
                self.wall_slide_speed,
                self.wall_jump_speed,
                self.wall_jump_lock_seconds,
            )?,
            air: AirJumpOptions::new(self.air_jumps, self.air_jump_speed).unwrap_or_default(),
            step_height: nonnegative(self.step_height.unwrap_or(height * 0.25))?,
            snap_distance: optional(self.snap_distance, nonnegative)?,
            slope: optional(self.max_slope, |value| {
                (0.0..90.0)
                    .contains(&value)
                    .then_some(value.to_radians() as f32)
            })?,
            push_mass: nonnegative(self.push_mass)?,
            report_hits: self.report_hits,
        })
    }
}

impl BodyControl {
    pub(super) fn mass(&self) -> Option<&AuthoredMass> {
        match self {
            Self::Dynamic(input) => input.mass.as_ref(),
            _ => None,
        }
    }

    pub(super) fn dimensions(&self) -> Option<[f64; 2]> {
        match self {
            Self::Character(spec) => Some([spec.radius, spec.segment_height]),
            Self::Kinematic(_) | Self::Dynamic(_) => None,
        }
    }

    pub(super) fn prepare(&self, placement: Pose) -> Option<PreparedBodyControl> {
        match self {
            Self::Dynamic(input) => Some(PreparedBodyControl::Dynamic {
                input: input.prepare()?,
                kinematic: input.kinematic,
                target: if input.kinematic == Some(false) {
                    None
                } else {
                    optional(input.target, |target| target.prepare(placement))?
                },
            }),
            Self::Kinematic(target) => {
                Some(PreparedBodyControl::Kinematic(target.prepare(placement)?))
            }
            Self::Character(input) => {
                Some(PreparedBodyControl::Character(input.prepare(placement)?))
            }
        }
    }
}

impl PreparedBodyControl {
    pub(super) fn validate_retained(&self, simulation: &Simulation, body: i64) -> Option<()> {
        if let Self::Dynamic {
            kinematic: Some(enabled),
            ..
        } = self
        {
            simulation.kinematic_body(body, *enabled)?;
        }
        Some(())
    }

    pub(super) fn apply(self, simulation: &mut Simulation, body: i64) -> Option<bool> {
        Some(match self {
            Self::Dynamic {
                input,
                kinematic,
                target,
            } => {
                let mut changed = false;
                if let Some(enabled) = kinematic {
                    changed |= simulation.set_kinematic_mode(body, enabled)?;
                }
                let handle = *simulation.bodies.get(&body)?;
                let rigid = simulation.world.bodies.get_mut(handle)?;
                changed |= input.apply(rigid);
                if let Some(target) = target
                    && rigid.is_kinematic()
                {
                    simulation.queue_kinematic_pose(body, target)?;
                }
                changed
            }
            Self::Kinematic(pose) => {
                // A host can take over the body with set-kinematic. In that
                // case a declarative target has no effect until it is kinematic.
                let _ = simulation.queue_kinematic_pose(body, pose);
                false
            }
            Self::Character(input) => {
                let mut changed = false;
                if let Some(character) = simulation.characters.get_mut(&body) {
                    changed = character.set_air_jump_options(input.air);
                    simulation.character_hits_changed |=
                        character.apply_input(input, simulation.world.gravity);
                }
                changed
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d::prelude::RigidBodyBuilder;

    #[test]
    fn authored_dynamics_preserve_unbound_controls_and_clear_only_locked_velocity() {
        let mut body = RigidBodyBuilder::dynamic()
            .locked_axes(LockedAxes::ROTATION_LOCKED_Z)
            .gravity_scale(2.0)
            .angular_damping(3.0)
            .linvel(Vector::new(4.0, 5.0, 6.0))
            .angvel(Vector::new(1.0, 2.0, 0.0))
            .build();
        let controls = DynamicControl {
            linear_axis_lock: Some(2),
            linear_damping: Some(4.0),
            ..DynamicControl::default()
        };
        assert!(controls.prepare().unwrap().apply(&mut body));
        assert_eq!(body.linvel(), Vector::new(4.0, 0.0, 6.0));
        assert_eq!(body.angvel(), Vector::new(1.0, 2.0, 0.0));
        assert_eq!(
            body.locked_axes(),
            LockedAxes::TRANSLATION_LOCKED_Y | LockedAxes::ROTATION_LOCKED_Z
        );
        assert_eq!(body.gravity_scale(), 2.0);
        assert_eq!(body.linear_damping(), 4.0);
        assert_eq!(body.angular_damping(), 3.0);
        assert!(!controls.prepare().unwrap().apply(&mut body));
        assert!(!body.gyroscopic_forces_enabled());
        let unlock = DynamicControl {
            angular_axis_lock: Some(0),
            ..DynamicControl::default()
        };
        assert!(unlock.prepare().unwrap().apply(&mut body));
        assert!(body.gyroscopic_forces_enabled());
        assert!(
            DynamicControl {
                linear_axis_lock: Some(8),
                ..controls
            }
            .prepare()
            .is_none()
        );
    }
}
