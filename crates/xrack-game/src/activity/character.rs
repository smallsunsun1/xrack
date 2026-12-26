//! Optional local input driver. The capsule motor can also be driven by a
//! game system or an actor script without installing this component.
use super::{Component, FixedTime, InputActions, Reflect, World};
use crate::{
    combat::Vitals,
    physics::{CharacterMotor, Rider},
};

#[derive(Component, Clone, Debug, PartialEq, Eq, Reflect)]
pub struct CharacterController3D {
    #[inspect(label = "Speed cm/s", min = 1, max = 10000)]
    pub speed: u16,
    /// Zero accelerates immediately.
    #[inspect(label = "Acceleration cm/s²", min = 0, max = 60000)]
    pub acceleration: u16,
    #[inspect(label="Input yaw °",min=-180,max=180)]
    pub heading: i16,
    #[inspect(label = "Jump action")]
    pub jump_action: String,
    #[inspect(label = "Jump cm/s", min = 1, max = 10000)]
    pub jump_speed: u16,
    #[inspect(label = "Release speed %", min = 0, max = 100)]
    pub release: u8,
}
impl Default for CharacterController3D {
    fn default() -> Self {
        Self {
            speed: 500,
            acceleration: 0,
            heading: 0,
            jump_action: "interact".into(),
            jump_speed: 520,
            release: 50,
        }
    }
}
impl CharacterController3D {
    pub fn validate(&self, input: &InputActions) -> Result<(), &'static str> {
        if !(1..=10000).contains(&self.speed)
            || !(1..=10000).contains(&self.jump_speed)
            || self.release > 100
            || self.acceleration > 60000
            || !(-180..=180).contains(&self.heading)
        {
            return Err("Invalid character control settings");
        }
        if !self.jump_action.is_empty() && !input.has_action(&self.jump_action) {
            return Err("Choose a jump action from the actor's input bindings");
        }
        Ok(())
    }
    fn intent(&self, input: &InputActions, motor: &CharacterMotor, dt: f64) -> Intent {
        let axis = input.frame().movement;
        let speed = f64::from(self.speed) * 0.01;
        let (s, c) = f64::from(self.heading).to_radians().sin_cos();
        let forward = if motor.climbing { 0. } else { axis.z };
        let target = [
            (axis.x * c + forward * s) * speed,
            if motor.climbing { -axis.z * speed } else { 0. },
            (forward * c - axis.x * s) * speed,
        ];
        let old = motor.velocity;
        let delta: [f64; 3] = std::array::from_fn(|i| target[i] - old[i]);
        let length = delta[0].hypot(delta[1]).hypot(delta[2]);
        let limit = f64::from(self.acceleration) * 0.01 * dt;
        let velocity = if self.acceleration == 0 || length <= limit {
            target
        } else {
            std::array::from_fn(|i| old[i] + delta[i] * limit / length)
        };
        let action = &self.jump_action;
        let launch = !motor.climbing && !action.is_empty() && input.just_pressed(action);
        let cut = !motor.climbing
            && self.release < 100
            && !action.is_empty()
            && input.just_released(action)
            && !input.held(action);
        Intent {
            velocity,
            jump: launch.then_some(f64::from(self.jump_speed) * 0.01),
            cut: cut.then_some(f64::from(self.release) * 0.01),
        }
    }
}
#[derive(Default)]
struct Intent {
    velocity: [f64; 3],
    jump: Option<f64>,
    cut: Option<f64>,
}

pub(super) fn drive(w: &mut World) {
    let Some(dt) = w
        .resource::<FixedTime>()
        .map(|clock| clock.delta.as_secs_f64())
    else {
        return;
    };
    let updates = w
        .query::<CharacterController3D>()
        .filter_map(|(id, settings)| {
            if w.has::<Rider>(id) || !crate::play::LocalStep::active(w, id) {
                return None;
            }
            let motor = w.get::<CharacterMotor>(id)?;
            let intent = if w
                .get::<Vitals>(id)
                .is_some_and(|v| !v.alive() || v.hurt > 0 || v.casting > 0)
            {
                Intent::default()
            } else {
                let input = w.get::<InputActions>(id)?;
                settings.intent(input, motor, dt)
            };
            (intent.jump.is_some() || intent.cut.is_some() || intent.velocity != motor.velocity)
                .then_some((id, intent))
        })
        .collect::<Vec<_>>();
    for (id, intent) in updates {
        if let Some(motor) = w.get_mut::<CharacterMotor>(id) {
            motor.velocity = intent.velocity;
            if let Some(speed) = intent.jump {
                motor.jump = speed;
                motor.release = None;
            }
            if let Some(factor) = intent.cut {
                motor.release = Some(factor);
            }
        }
    }
}
