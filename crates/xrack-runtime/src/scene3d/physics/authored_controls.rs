use rapier3d::prelude::{ColliderBuilder, Pose, Vector};

use crate::{Point3D, Vector3D};

use super::{Simulation, character::Character, scene_pose, vector};

#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene3d) enum BodyControl {
    Kinematic {
        position: Point3D,
        orientation: Vector3D,
    },
    Character(CharacterControl),
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene3d) struct CharacterControl {
    pub radius: f64,
    pub segment_height: f64,
    pub movement: Vector3D,
    pub gravity: Option<Vector3D>,
    pub mid_air_control: bool,
    pub step_height: Option<f64>,
    pub snap_distance: Option<f64>,
    pub max_slope: Option<f64>,
    pub push_mass: f64,
    pub report_hits: bool,
}

pub(super) enum PreparedBodyControl {
    Kinematic(Pose),
    Character(CharacterInput),
}

pub(super) struct CharacterInput {
    pub movement: Vector,
    pub gravity: Option<Vector>,
    pub mid_air_control: bool,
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

fn optional<T>(input: Option<f64>, parse: impl FnOnce(f64) -> Option<T>) -> Option<Option<T>> {
    match input {
        Some(input) => Some(Some(parse(input)?)),
        None => Some(None),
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
    pub(super) fn dimensions(&self) -> Option<[f64; 2]> {
        match self {
            Self::Character(spec) => Some([spec.radius, spec.segment_height]),
            Self::Kinematic { .. } => None,
        }
    }

    pub(super) fn prepare(&self, placement: Pose) -> Option<PreparedBodyControl> {
        match self {
            Self::Kinematic {
                position,
                orientation,
            } => {
                let pose = placement * scene_pose(*position, *orientation)?;
                pose.translation
                    .is_finite()
                    .then_some(PreparedBodyControl::Kinematic(pose))
            }
            Self::Character(input) => {
                Some(PreparedBodyControl::Character(input.prepare(placement)?))
            }
        }
    }
}

impl PreparedBodyControl {
    pub(super) fn apply(self, simulation: &mut Simulation, body: i64) {
        match self {
            Self::Kinematic(pose) => {
                // A host can take over the body with set-kinematic. In that
                // case a declarative target has no effect until it is kinematic.
                let _ = simulation.queue_kinematic_pose(body, pose);
            }
            Self::Character(input) => {
                if let Some(character) = simulation.characters.get_mut(&body) {
                    simulation.character_hits_changed |=
                        character.apply_input(input, simulation.world.gravity);
                }
            }
        }
    }
}
