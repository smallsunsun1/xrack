//! Settings, sampled motion and transitions for a capsule character. Input
//! velocity remains separate from displacement after gravity and contacts.
use super::{CharacterMotor, Entity, World};
use xrack_ecs::Reflect;
use xrack_runtime::{CharacterState3D, PhysicsCharacterInput3D, Vector3D};

#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
pub struct MotorOptions {
    /// None follows world gravity. A zero vector enables free movement.
    pub gravity: Option<[f64; 3]>,
    pub mid_air_control: bool,
    pub inherit_platform_velocity: bool,
    /// None keeps the solver's capsule-relative default.
    pub snap_distance: Option<f64>,
    pub max_slope: Option<f64>,
    #[inspect(label = "Pushing mass", min = 0.0, max = 100000.0)]
    pub push_mass: f64,
    #[inspect(label = "Extra jumps", min = 0, max = 32)]
    pub air_jumps: u8,
    #[inspect(label = "Air jump m/s", min = 0.0, max = 1000.0)]
    pub air_jump_speed: f64,
    #[inspect(label = "Jump buffer ms", min = 0, max = 5000)]
    pub buffer_ms: u16,
    #[inspect(label = "Ground grace ms", min = 0, max = 5000)]
    pub grace_ms: u16,
    #[inspect(label = "Wall slide m/s", min = 0.0, max = 1000.0)]
    pub wall_slide: f64,
    #[inspect(label = "Wall jump m/s", min = 0.0, max = 1000.0)]
    pub wall_jump: f64,
    #[inspect(label = "Wall jump lock ms", min = 0, max = 5000)]
    pub wall_lock_ms: u16,
    pub report_hits: bool,
}

impl Default for MotorOptions {
    fn default() -> Self {
        Self {
            gravity: None,
            mid_air_control: true,
            inherit_platform_velocity: false,
            snap_distance: None,
            max_slope: None,
            push_mass: 1.,
            air_jumps: 0,
            air_jump_speed: 0.,
            buffer_ms: 120,
            grace_ms: 80,
            wall_slide: 0.,
            wall_jump: 0.,
            wall_lock_ms: 120,
            report_hits: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct CharacterStatus {
    pub state: CharacterState3D,
    pub velocity: [f64; 3],
    pub support_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JumpKind {
    Ground,
    Wall,
    Air,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CharacterEvent {
    Floor {
        actor: Entity,
        grounded: bool,
        support: u32,
    },
    Landed {
        actor: Entity,
        support: u32,
        speed: f64,
    },
    Jumped {
        actor: Entity,
        kind: JumpKind,
        count: i64,
    },
    Ceiling {
        actor: Entity,
    },
    WallSlide {
        actor: Entity,
        sliding: bool,
        normal: [f64; 3],
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterHit {
    pub actor: Entity,
    pub body: Entity,
    pub id: u32,
    pub normal: [f64; 3],
    pub point: [f64; 3],
    pub impulse: [f64; 3],
}
impl CharacterStatus {
    pub fn wall_normal(self) -> [f64; 3] {
        self.state.wall_normal.unwrap_or_default().map(f64::from)
    }
    pub(super) fn publish(self, w: &mut World, actor: Entity, last: Option<Self>) {
        let old = last.unwrap_or_default();
        let (a, b) = (old.state, self.state);
        let support = self.support_id;
        if b.grounded != a.grounded || support != old.support_id {
            w.send(CharacterEvent::Floor {
                actor,
                grounded: b.grounded,
                support,
            });
            if !a.grounded && b.grounded && last.is_some() {
                w.send(CharacterEvent::Landed {
                    actor,
                    support,
                    speed: (-old.velocity[1]).max(0.),
                });
            }
        }
        if b.jumps > a.jumps {
            let kind = if b.wall_count > a.wall_count {
                JumpKind::Wall
            } else if b.air_count > a.air_count {
                JumpKind::Air
            } else {
                JumpKind::Ground
            };
            w.send(CharacterEvent::Jumped {
                actor,
                kind,
                count: b.jumps,
            });
        }
        if b.wall_sliding != a.wall_sliding {
            w.send(CharacterEvent::WallSlide {
                actor,
                sliding: b.wall_sliding,
                normal: self.wall_normal(),
            });
        }
        if b.hit_ceiling && !a.hit_ceiling {
            w.send(CharacterEvent::Ceiling { actor });
        }
    }
}

impl CharacterMotor {
    pub fn valid(&self) -> bool {
        let opts = self.options;
        let finite = |v: f64| (v as f32).is_finite();
        self.input(self.step_height).valid()
            && finite(self.jump)
            && self.jump >= 0.
            && (self.jump == 0. || self.jump as f32 > 0.)
            && self.release.is_none_or(|f| (0. ..1.).contains(&f))
            && opts.air_jumps <= 32
            && opts.buffer_ms <= 5000
            && opts.grace_ms <= 5000
            && opts.wall_lock_ms <= 5000
            && opts.push_mass <= 100000.
            && opts.air_jump_speed <= 1000.
            && opts.wall_slide <= 1000.
            && opts.wall_jump <= 1000.
    }
    pub fn air_left(&self) -> i64 {
        (i64::from(self.options.air_jumps) - self.status.map_or(0, |s| s.state.air_used)).max(0)
    }
    pub(super) fn input(&self, step_height: Option<f64>) -> PhysicsCharacterInput3D {
        let o = self.options;
        let vector = |[x, y, z]: [f64; 3]| Vector3D::new(x, y, z);
        PhysicsCharacterInput3D {
            radius: self.radius,
            segment_height: self.segment,
            movement: vector(self.velocity),
            gravity: o.gravity.map(vector),
            mid_air_control: o.mid_air_control,
            inherit_platform_velocity: o.inherit_platform_velocity,
            wall_slide_speed: o.wall_slide,
            wall_jump_speed: o.wall_jump,
            wall_jump_lock_seconds: f64::from(o.wall_lock_ms) * 0.001,
            air_jumps: o.air_jumps.into(),
            air_jump_speed: o.air_jump_speed,
            step_height,
            snap_distance: o.snap_distance,
            max_slope: o.max_slope,
            push_mass: o.push_mass,
            report_hits: o.report_hits,
        }
    }
}

/// Sample heights after a ground jump in an isolated flat physics world.
/// The first value is the launch height. An optional short press releases
/// after the first integrated step, just like the local action driver.
#[derive(Clone, Debug, PartialEq)]
pub struct JumpTrace {
    pub heights: Vec<f64>,
    pub landed: bool,
}
impl CharacterMotor {
    pub fn jump_trace(
        &self,
        gravity: Vector3D,
        step: std::time::Duration,
        speed: f64,
        cut: Option<f64>,
        steps: u16,
    ) -> Option<JumpTrace> {
        use xrack_runtime::{PhysicsWorld3D, Point3D};
        if !self.valid()
            || !speed.is_finite()
            || speed <= 0.
            || steps == 0
            || step.is_zero()
            || cut.is_some_and(|f| !(0. ..1.).contains(&f))
        {
            return None;
        }
        let world = PhysicsWorld3D::new(gravity, step.as_secs_f64());
        let floor = world.add_box(
            Point3D::new(0., -0.5, 0.),
            Vector3D::new(2000., 1., 2000.),
            0.,
            0.,
            0.,
        );
        let at = Point3D::new(0., self.radius + self.segment * 0.5, 0.);
        let actor = world.add_character(at, self.radius, self.segment);
        let mut config = self.input(self.step_height);
        config.movement = Vector3D::default();
        config.report_hits = false;
        if floor == 0 || actor == 0 || !world.configure_character(actor, &config) {
            return None;
        }
        for _ in 0..8 {
            if !world.step() {
                return None;
            }
            if world.character_grounded(actor) {
                break;
            }
        }
        let start = world.position(actor).y;
        if !world.character_grounded(actor) || !world.jump_character(actor, speed) {
            return None;
        }
        let mut trace = JumpTrace {
            heights: vec![0.],
            landed: false,
        };
        for i in 0..steps {
            if !world.step() {
                return None;
            }
            if i == 0
                && let Some(factor) = cut
            {
                world.release_character_jump(actor, factor);
            }
            trace
                .heights
                .push((world.position(actor).y - start).max(0.));
            if world.character_grounded(actor) {
                trace.landed = true;
                break;
            }
        }
        Some(trace)
    }
}
#[test]
fn a_short_press_has_a_lower_peak_and_lands_sooner() {
    let motor = CharacterMotor::default();
    let trace = |cut| {
        motor
            .jump_trace(
                Vector3D::new(0., -9.81, 0.),
                std::time::Duration::from_millis(20),
                5.,
                cut,
                160,
            )
            .unwrap()
    };
    let held = trace(None);
    let tap = trace(Some(0.5));
    let peak = |s: &JumpTrace| s.heights.iter().copied().fold(0., f64::max);
    assert!(held.landed && tap.landed && held.heights.len() > tap.heights.len());
    assert!((1.15..1.28).contains(&peak(&held)));
    assert!(peak(&tap) < peak(&held) * 0.45);
    assert!(!trace(Some(0.2)).heights.is_empty());
}
