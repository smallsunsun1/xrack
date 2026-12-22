//! Persist the native motor cursor exactly. IDs in support and ladder
//! fields are authored scene keys or deterministic tile-run identifiers.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlatformRecord {
    position: [u64; 2],
    spawn: [u64; 2],
    velocity: [u64; 2],
    ignored_platform_row: i64,
    ignored_platform: String,
    supported_at: [u64; 2],
    platform_velocity: [u64; 2],
    departure_velocity: [u64; 2],
    ground_age: u64,
    pending_jump_age: u64,
    pending_jump_window: u64,
    pending_jump_factor: u64,
    jump_release_open: bool,
    air_jumps_used: i64,
    wall_kick: u64,
    wall_lock: u64,
    ignored_ladder: String,
    climbing_ladder: String,
    supporting_platform: String,
    carried_motion: [u64; 2],
    hit_wall: bool,
    hit_ceiling: bool,
    wall_side: i64,
    wall_sliding: bool,
    jump_count: i64,
    air_jump_count: i64,
    grounded: bool,
    floor: i64,
    order: Option<PlatformOrder>,
}

impl PlatformRecord {
    pub(crate) fn capture(w: &World, actor: Entity) -> Option<Box<Self>> {
        let state = w.get::<PlatformController2D>(actor)?.state.as_ref()?;
        let m = &state.motion;
        let bits = |v: Vector2D| [v.x.0.to_bits(), v.y.0.to_bits()];
        let at = |p: Point2D| [p.x.0.to_bits(), p.y.0.to_bits()];
        Some(Box::new(Self {
            position: at(m.position),
            spawn: at(state.spawn),
            velocity: bits(m.velocity),
            ignored_platform_row: m.ignored_platform_row,
            ignored_platform: m.ignored_platform.clone(),
            supported_at: at(m.supported_at),
            platform_velocity: bits(m.platform_velocity),
            departure_velocity: bits(m.departure_velocity),
            ground_age: m.ground_age.to_bits(),
            pending_jump_age: m.pending_jump_age.to_bits(),
            pending_jump_window: m.pending_jump_window.to_bits(),
            pending_jump_factor: m.pending_jump_factor.to_bits(),
            jump_release_open: m.jump_release_open,
            air_jumps_used: m.air_jumps_used,
            wall_kick: m.wall_kick.0.to_bits(),
            wall_lock: m.wall_lock.to_bits(),
            ignored_ladder: m.ignored_ladder.clone(),
            climbing_ladder: m.climbing_ladder.clone(),
            supporting_platform: m.supporting_platform.clone(),
            carried_motion: bits(m.carried_motion),
            hit_wall: m.hit_wall,
            hit_ceiling: m.hit_ceiling,
            wall_side: m.wall_side,
            wall_sliding: m.wall_sliding,
            jump_count: m.jump_count,
            air_jump_count: m.air_jump_count,
            grounded: state.grounded,
            floor: state.floor,
            order: state.order.clone(),
        }))
    }

    pub(crate) fn restore(&self, w: &mut World, actor: Entity) -> io::Result<()> {
        let bad = || invalid("Invalid platform motion checkpoint");
        let number = |v: u64| {
            let n = f64::from_bits(v);
            if n.is_finite() && n.abs() <= 1e12 {
                Ok(n)
            } else {
                Err(bad())
            }
        };
        let vector = |[x, z]: [u64; 2]| -> io::Result<_> {
            Ok(Vector2D::new(Length(number(x)?), Length(number(z)?)))
        };
        let at = |[x, z]: [u64; 2]| -> io::Result<_> { Ok(point(number(x)?, number(z)?)) };
        if [
            &self.ignored_platform,
            &self.ignored_ladder,
            &self.climbing_ladder,
            &self.supporting_platform,
        ]
        .iter()
        .any(|s| s.len() > 64 || s.contains('\0'))
            || !(-1..=1).contains(&self.wall_side)
            || self.jump_count < 0
            || self.air_jump_count < 0
            || self.air_jumps_used < 0
            || self.air_jump_count > self.jump_count
            || self.air_jumps_used > self.air_jump_count
            || self.order.as_ref().is_some_and(|o| !o.valid())
            || self.floor < -1
            || self.ignored_platform_row < -1
            || !(0. ..=1.).contains(&number(self.pending_jump_factor)?)
        {
            return Err(bad());
        }
        let motion = MotorState {
            position: at(self.position)?,
            velocity: vector(self.velocity)?,
            ignored_platform_row: self.ignored_platform_row,
            ignored_platform: self.ignored_platform.clone(),
            supported_at: at(self.supported_at)?,
            platform_velocity: vector(self.platform_velocity)?,
            departure_velocity: vector(self.departure_velocity)?,
            ground_age: number(self.ground_age)?,
            pending_jump_age: number(self.pending_jump_age)?,
            pending_jump_window: number(self.pending_jump_window)?,
            pending_jump_factor: number(self.pending_jump_factor)?,
            jump_release_open: self.jump_release_open,
            air_jumps_used: self.air_jumps_used,
            wall_kick: Length(number(self.wall_kick)?),
            wall_lock: number(self.wall_lock)?,
            ignored_ladder: self.ignored_ladder.clone(),
            climbing_ladder: self.climbing_ladder.clone(),
            supporting_platform: self.supporting_platform.clone(),
            carried_motion: vector(self.carried_motion)?,
            hit_wall: self.hit_wall,
            hit_ceiling: self.hit_ceiling,
            wall_side: self.wall_side,
            wall_sliding: self.wall_sliding,
            jump_count: self.jump_count,
            air_jump_count: self.air_jump_count,
        };
        w.get_mut::<PlatformController2D>(actor)
            .ok_or_else(bad)?
            .state = Some(PlatformState {
            motion,
            spawn: at(self.spawn)?,
            grounded: self.grounded,
            floor: self.floor,
            order: self.order.clone(),
        });
        Ok(())
    }
}
