use super::{STEP, pose, route::Drive};
use xrack::{
    ecs::{Entity, World},
    game::{
        FixedTime, GameError, GameHost,
        navigation::{Agent, steer},
        physics::{PhysicsBridge, WheelState},
        transform::{GlobalTransform, LocalTransform},
    },
    scene3d::Vector3D,
};
struct Mover {
    id: Entity,
    yaw: f64,
    direction: f64,
    sidewalk: f64,
}
#[derive(Default)]
pub struct Drivers {
    walkers: Vec<Mover>,
    lanes: Vec<Mover>,
    pub dynamic: Vec<Entity>,
}
impl Drivers {
    pub fn lead(&self) -> Option<Entity> {
        self.lanes.first().map(|v| v.id)
    }
    pub fn walker(&self) -> Option<Entity> {
        self.walkers.first().map(|v| v.id)
    }
    pub fn complete(&self, walkers: usize, dynamic: usize) -> bool {
        self.walkers.len() == walkers
            && self.lanes.len() + dynamic == 500
            && self.dynamic.len() == dynamic
    }
    pub fn add(&mut self, id: Entity, key: u32, yaw: f64, sidewalk: f64) {
        let target = if key == 7 {
            &mut self.lanes
        } else {
            &mut self.walkers
        };
        target.push(Mover {
            sidewalk,
            id,
            yaw,
            direction: yaw.to_radians().cos().signum(),
        });
    }
}
pub struct Simulation {
    drivers: Drivers,
    pub physics: PhysicsBridge,
    pub drive: Option<Drive>,
    pub grounded: usize,
}
impl Simulation {
    pub fn new(drivers: Drivers) -> Result<Self, GameError> {
        Ok(Self {
            drivers,
            physics: PhysicsBridge::new(Vector3D::new(0., -9.81, 0.), STEP)?,
            grounded: 0,
            drive: None,
        })
    }
}
fn missing() -> GameError {
    GameError::Host("detached mobile instance".into())
}
// Wrap the lane out of sight. Interpolating the reset would streak an
// instance through the entire street in a single simulation step.
fn move_root(w: &mut World, item: &Mover, position: [f64; 3], old_z: f64) -> Result<(), GameError> {
    let next = pose(position, item.yaw, 1.);
    w.get_mut::<LocalTransform>(item.id).ok_or_else(missing)?.0 = next;
    if (position[2] - old_z).abs() > 100. {
        *w.get_mut::<GlobalTransform>(item.id).ok_or_else(missing)? =
            GlobalTransform::stationary(next);
    }
    Ok(())
}
impl GameHost for Simulation {
    fn shutdown(&mut self) {
        self.physics.shutdown();
    }
    fn physics(&mut self, w: &mut World, time: FixedTime) -> Result<(), GameError> {
        let dt = time.delta.as_secs_f64();
        let offset = if let Some(d) = &mut self.drive {
            d.advance(w, time)?
        } else {
            0.
        };
        let people = &self.drivers.walkers;
        let mut agents = Vec::with_capacity(people.len());
        for item in people {
            let p = w
                .get::<LocalTransform>(item.id)
                .ok_or_else(missing)?
                .0
                .origin();
            agents.push(Agent {
                position: [p.x, p.y, p.z],
                velocity: [0., 0., item.direction * 1.15],
                radius: 0.38,
                speed: 1.45,
            });
        }
        let velocities =
            steer(&agents, 0.9).ok_or_else(|| GameError::Host("invalid walker state".into()))?;
        for ((mover, agent), v) in people.iter().zip(agents).zip(velocities) {
            let [x, _, z] = agent.position;
            let next = [
                (x + v[0] * dt).clamp(mover.sidewalk - 3.8, mover.sidewalk + 3.8),
                0.,
                (z + v[2] * dt + 368. + offset).rem_euclid(372.) - 368. - offset,
            ];
            move_root(w, mover, next, z)?;
        }
        for item in &self.drivers.lanes {
            if self.drive.as_ref().is_some_and(|d| d.lead == item.id) {
                continue;
            }
            let t = w.get::<LocalTransform>(item.id).ok_or_else(missing)?;
            let p = t.0.origin();
            let z =
                (p.z + item.direction * dt * 6. + 378. + offset).rem_euclid(378.) - 378. - offset;
            move_root(w, item, [p.x, p.y, z], p.z)?;
        }
        if self.drive.is_some() {
            // Periodically reverse the eight independently simulated test
            // cars so a long exercise keeps wheels on the ground collider.
            let throttle = (time.tick as f64 * dt * 0.21).cos() * 0.25;
            for &id in &self.drivers.dynamic {
                w.get_mut::<xrack::game::physics::Vehicle>(id)
                    .ok_or_else(missing)?
                    .throttle = throttle;
            }
        }
        self.physics.physics(w, time)?;
        self.grounded = self
            .drivers
            .dynamic
            .iter()
            .filter(|&&id| w.get::<WheelState>(id).is_some_and(|s| s.grounded > 0))
            .count();
        Ok(())
    }
}

#[test]
fn lane_wrap_has_no_intermediate_pose_across_the_city() {
    use xrack::game::GameApp;
    let mut app = GameApp::new(STEP).unwrap();
    let id = app.world.spawn((LocalTransform::at(6., 0.65, -0.1),));
    app.propagate();
    let item = Mover {
        sidewalk: 0.,
        id,
        yaw: 0.,
        direction: 1.,
    };
    move_root(&mut app.world, &item, [6., 0.65, -377.8], -0.1).unwrap();
    app.propagate();
    let global = app.world.get::<GlobalTransform>(id).unwrap();
    assert_eq!(global.sample(1, 0.5).origin().z, -377.8);
}
