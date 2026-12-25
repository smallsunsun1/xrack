//! Read-only animation and HUD inputs from the last resolved simulation step.
use crate::{
    navigation::TopDownController, physics::CharacterMotor, platform::PlatformController2D,
};
use xrack_ecs::{Entity, World};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Moving,
    Rising,
    Falling,
    Climbing,
    WallSliding,
}
impl Phase {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Moving => "moving",
            Self::Rising => "rising",
            Self::Falling => "falling",
            Self::Climbing => "climbing",
            Self::WallSliding => "wall-sliding",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    /// Horizontal metres/second. Platform games use only the X component.
    pub speed: f64,
    /// Positive is up, including on the downward-positive platform map.
    pub vertical: f64,
    pub grounded: bool,
    pub climbing: bool,
    pub wall_sliding: bool,
}
impl Motion {
    pub fn sample(world: &World, entity: Entity) -> Option<Self> {
        if let Some(c) = world.get::<PlatformController2D>(entity) {
            let state = c.state.as_ref()?;
            let [x, _, down] = c.velocity();
            return Some(Self {
                speed: x.abs(),
                vertical: -down,
                grounded: state.grounded,
                climbing: !state.motion.climbing_ladder.is_empty(),
                wall_sliding: state.motion.wall_sliding,
            });
        }
        if let Some(motor) = world.get::<CharacterMotor>(entity) {
            let status = motor.status?;
            let [x, y, z] = status.velocity;
            return Some(Self {
                speed: x.hypot(z),
                vertical: y,
                grounded: status.state.grounded,
                climbing: status.state.climbing,
                wall_sliding: status.state.wall_sliding,
            });
        }
        let drive = world.get::<TopDownController>(entity)?;
        let [x, z] = drive.motion.velocity;
        Some(Self {
            speed: if drive.enabled { x.hypot(z) } else { 0. },
            vertical: 0.,
            grounded: true,
            climbing: false,
            wall_sliding: false,
        })
    }
    pub fn phase(self) -> Phase {
        if self.climbing {
            Phase::Climbing
        } else if self.wall_sliding {
            Phase::WallSliding
        } else if !self.grounded {
            if self.vertical > 0. {
                Phase::Rising
            } else {
                Phase::Falling
            }
        } else if self.speed > 1e-5 {
            Phase::Moving
        } else {
            Phase::Idle
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controller_samples_use_actual_motion_and_never_predict_contacts() {
        let mut w = World::new();
        let mut top = TopDownController::default();
        top.motion.velocity = [3., 4.];
        let hero = w.spawn((top,));
        let ground = Motion::sample(&w, hero).unwrap();
        assert_eq!(ground.speed, 5.);
        assert_eq!(ground.phase(), Phase::Moving);
        let actor = w.spawn((CharacterMotor::default(),));
        assert!(Motion::sample(&w, actor).is_none());
        let mut state = crate::physics::CharacterStatus {
            velocity: [3., 2., 4.],
            ..Default::default()
        };
        w.get_mut::<CharacterMotor>(actor).unwrap().status = Some(state);
        assert_eq!(Motion::sample(&w, actor).unwrap().phase(), Phase::Rising);
        state.state.grounded = true;
        state.velocity[1] = 0.;
        w.get_mut::<CharacterMotor>(actor).unwrap().status = Some(state);
        assert_eq!(Motion::sample(&w, actor), Some(ground));
        state.state.wall_sliding = true;
        w.get_mut::<CharacterMotor>(actor).unwrap().status = Some(state);
        assert_eq!(
            Motion::sample(&w, actor).unwrap().phase(),
            Phase::WallSliding
        );
    }
}
