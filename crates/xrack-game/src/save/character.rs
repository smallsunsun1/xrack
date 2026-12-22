//! Save step-boundary motion independently of a solver's internal handles.
//! Floating point values round-trip by bits, as for transforms and velocities.
use super::{ObjectLayer, World, invalid, io, numbers};
use crate::physics::{CharacterMotor, CharacterStatus, Grounding};
use serde::{Deserialize, Serialize};
use xrack_ecs::Entity;
use xrack_runtime::{CharacterState3D, QueuedJump3D};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CharacterRecord {
    support: u32,
    velocity: [u64; 3],
    airborne: [u32; 3],
    gravity_velocity: [u32; 3],
    platform_velocity: [u32; 3],
    departure_velocity: [u32; 3],
    carried: [u64; 3],
    climbing: bool,
    grounded: bool,
    hit_wall: bool,
    hit_ceiling: bool,
    since_ground: Option<u64>,
    buffered_jump: Option<(u32, u64, u64, bool)>,
    release_open: bool,
    jumps: i64,
    air_used: i64,
    air_count: i64,
    wall_normal: Option<[u32; 3]>,
    wall_sliding: bool,
    wall_count: i64,
    wall_push: [u32; 3],
    wall_lock: u64,
}

impl CharacterRecord {
    pub(super) fn capture(w: &World, entity: Entity) -> Option<Box<Self>> {
        let status = w.get::<CharacterMotor>(entity)?.status?;
        let s = status.state;
        Some(Box::new(Self {
            support: status.support_id,
            velocity: status.velocity.map(f64::to_bits),
            airborne: s.airborne.map(f32::to_bits),
            gravity_velocity: s.gravity_velocity.map(f32::to_bits),
            platform_velocity: s.platform_velocity.map(f32::to_bits),
            departure_velocity: s.departure_velocity.map(f32::to_bits),
            carried: s.carried.map(f64::to_bits),
            climbing: s.climbing,
            grounded: s.grounded,
            hit_wall: s.hit_wall,
            hit_ceiling: s.hit_ceiling,
            since_ground: s.since_ground,
            buffered_jump: s
                .buffered_jump
                .map(|q| (q.speed.to_bits(), q.seconds.to_bits(), q.waited, q.released)),
            release_open: s.release_open,
            jumps: s.jumps,
            air_used: s.air_used,
            air_count: s.air_count,
            wall_normal: s.wall_normal.map(|v| v.map(f32::to_bits)),
            wall_sliding: s.wall_sliding,
            wall_count: s.wall_count,
            wall_push: s.wall_push.map(f32::to_bits),
            wall_lock: s.wall_lock.to_bits(),
        }))
    }
    pub(super) fn restore(
        &self,
        w: &mut World,
        layer: &ObjectLayer,
        actor: Entity,
    ) -> io::Result<()> {
        let state = CharacterState3D {
            airborne: self.airborne.map(f32::from_bits),
            gravity_velocity: self.gravity_velocity.map(f32::from_bits),
            platform_velocity: self.platform_velocity.map(f32::from_bits),
            departure_velocity: self.departure_velocity.map(f32::from_bits),
            carried: numbers(self.carried)?,
            climbing: self.climbing,
            grounded: self.grounded,
            hit_wall: self.hit_wall,
            hit_ceiling: self.hit_ceiling,
            since_ground: self.since_ground,
            buffered_jump: self
                .buffered_jump
                .map(|(speed, seconds, waited, released)| QueuedJump3D {
                    speed: f32::from_bits(speed),
                    seconds: f64::from_bits(seconds),
                    waited,
                    released,
                }),
            release_open: self.release_open,
            jumps: self.jumps,
            air_used: self.air_used,
            air_count: self.air_count,
            wall_normal: self.wall_normal.map(|v| v.map(f32::from_bits)),
            wall_sliding: self.wall_sliding,
            wall_count: self.wall_count,
            wall_push: self.wall_push.map(f32::from_bits),
            wall_lock: f64::from_bits(self.wall_lock),
        };
        let support = if self.support == 0 && state.grounded {
            Some(crate::physics::GroundSurface::entity(w))
        } else {
            layer.entity(self.support)
        };
        if !state.valid() || support == Some(actor) || (self.support != 0 && !state.grounded) {
            return Err(invalid("Invalid character checkpoint"));
        }
        let m = w
            .get_mut::<CharacterMotor>(actor)
            .ok_or_else(|| invalid("Missing character for saved motion"))?;
        m.status = Some(CharacterStatus {
            state,
            velocity: numbers(self.velocity)?,
            support_id: self.support,
        });
        w.insert(
            actor,
            Grounding {
                grounded: state.grounded,
                hit_wall: state.hit_wall,
                support,
            },
        )
        .map_err(|_| invalid("Cannot restore character grounding"))?;
        Ok(())
    }
}
