//! The editor owns only authoring data. Each preview has its own ECS and physics world.
mod audio;
mod campaign;
pub mod hud;
mod views;
pub use views::PlayerView;
mod character;
mod controls;
mod detection;
mod groups;
mod platform;
mod playback;
mod recording;
mod sprite;
pub mod sync;
mod trees;
use super::{dimensions, invalid, logic};
pub use audio::{AudioMode, validate_audio};
#[cfg(not(target_arch = "wasm32"))]
use logic::host::live::Plan;
#[cfg(target_arch = "wasm32")]
pub type Plan = ();
pub use recording::ActionReplay;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HudAction {
    Navigate(xrack_game::campaign::Destination),
    Pause(bool),
    Save,
    Load,
    Buy(i64),
    Equip(i64, bool),
    Choose(bool),
    Cast,
    Input(String, bool),
    Setting(String, i64),
    Bind(String, String, String),
}

use std::path::Path;
use std::{collections::BTreeMap, io, time::Duration};
pub use trees::{TreeHandle, TreeSpawner};
use xrack_ecs::EntityRef;
use xrack_ecs::Optional;
use xrack_ecs::Resource;
use xrack_ecs::{
    AssetRef, Component, EditError, Read, Reflect, Registry, Schedule, System, World, Write,
};
use xrack_game::activity::{ActivityPlugin, ActorTimer, Facts, Sequence, Started, TimerElapsed};
use xrack_game::atlas::Flipbook;
use xrack_game::navigation::TopDownController;
use xrack_game::{
    FixedTime,
    save::SceneSave,
    spawn::{SpawnPool, Spawned},
};
use xrack_game::{
    GameApp, Plugin,
    map::{ObjectLayer, Placement, WorldMap},
    physics::{Body, BodyMode, PhysicsBridge, Shape, Velocity},
    transform::{GlobalTransform, LocalTransform},
};
use xrack_game::{
    abilities::{AbilityControl, SkillSet, SlotActivated, SlotTimers},
    animation::{Animator, AnimatorPlugin, Player},
    brain::{Brain, BrainPlugin, CastOrder, Decision},
    combat::{Attributes, CombatPlugin, Skill, Vitals},
    delivery::{Afflictions, Delivery, Expired, Flights, Impact},
    melee::{
        AttackSet, ComboQueued, Contact as WeaponContact, HurtSphere, Miss, SocketSample, Stagger,
        Staggered, Swing,
    },
    perception::{Engagement, Faction, Perception, TargetChanged},
    pursuit::{Corridor, Pursuit, PursuitMesh},
};
use xrack_runtime::scene3d::Vector3D;

use xrack_game::inventory::{Inventory, LootEvent, LootTable};
use xrack_game::squad::{SquadGoal, SquadNavigation};
use xrack_game::{
    physics::{CharacterMotor, Vehicle},
    transit::{Junction, LaneGraph, TransitPlugin, Traveler},
};
/// Simulation interval shared by local Play, recorded inputs and offline capture.
pub const STEP: Duration = Duration::from_millis(20);
pub const TICKS_PER_SECOND: u32 = 1_000_000_000 / STEP.as_nanos() as u32;
const NAME: &str = "Motion";

#[derive(Component, Reflect, Default, Clone, Copy)]
pub struct Motion {
    #[inspect(label="Speed",min=-8,max=8)]
    pub speed: i32,
    #[inspect(label = "Height", min = 0, max = 10)]
    height: i32,
    #[inspect(label = "Gravity")]
    pub gravity: bool,
}
#[derive(Component, Reflect, Clone, Copy)]
pub struct SceneLight {
    pub enabled: bool,
    pub rgb: [u8; 3],
    #[inspect(label = "Light power %", min = 0, max = 5000)]
    pub energy: u32,
    #[inspect(label = "Light radius cm", min = 10, max = 5000)]
    pub radius_cm: u32,
    #[inspect(label="Light height cm",min=-1000,max=2000)]
    pub height_cm: i32,
}
impl Default for SceneLight {
    fn default() -> Self {
        Self {
            enabled: true,
            rgb: [255, 185, 98],
            energy: 300,
            radius_cm: 600,
            height_cm: 210,
        }
    }
}
#[derive(Component, Reflect, Clone, Copy)]
pub struct Appearance {
    #[inspect(label="Angle °",min=-360,max=360,step=15)]
    pub yaw: i32,
    #[inspect(label = "Scale %", min = 25, max = 300, step = 25)]
    pub scale: i32,
    #[inspect(label="Spin °/s",min=-180,max=180,step=15)]
    pub spin: i32,
    #[inspect(label="Pitch °",min=-180,max=180,step=15)]
    pub pitch: i32,
    #[inspect(label="Roll °",min=-180,max=180,step=15)]
    pub roll: i32,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            yaw: 0,
            scale: 100,
            spin: 0,
            pitch: 0,
            roll: 0,
        }
    }
}
#[derive(Reflect, Clone, Copy, PartialEq)]
pub enum Geometry {
    #[inspect(name = "sphere", label = "Sphere")]
    Sphere,
    #[inspect(name = "box", label = "Box")]
    Box,
}
#[derive(Component, Reflect, Clone, Copy, PartialEq)]
pub struct Collider {
    #[inspect(label = "Shape")]
    pub shape: Geometry,
    #[inspect(label = "Radius cm", min = 10, max = 400, step = 10)]
    pub radius: i32,
    #[inspect(label = "Bounce %", min = 0, max = 100, step = 10)]
    pub bounce: i32,
}
#[derive(Component, Reflect, Clone, Default, PartialEq)]
pub struct JointLink {
    #[inspect(label = "Rigid body target")]
    pub target: EntityRef,
    #[inspect(label = "Ball joint")]
    pub spherical: bool,
    #[inspect(label = "Anchor X cm", min=-10000, max=10000)]
    pub anchor_x: i32,
    #[inspect(label = "Anchor Y cm", min=-10000, max=10000)]
    pub anchor_y: i32,
    #[inspect(label = "Anchor Z cm", min=-10000, max=10000)]
    pub anchor_z: i32,
}
impl JointLink {
    pub fn anchor(&self, target: [f64; 3]) -> [f64; 3] {
        let delta = [self.anchor_x, self.anchor_y, self.anchor_z];
        std::array::from_fn(|i| target[i] + f64::from(delta[i]) * 0.01)
    }
}
impl Default for Collider {
    fn default() -> Self {
        Self {
            shape: Geometry::Sphere,
            radius: 40,
            bounce: 0,
        }
    }
}
impl Collider {
    pub fn extent(self) -> f64 {
        f64::from(self.radius) * 0.01
    }
    pub fn shape(self) -> Shape {
        let r = self.extent();
        match self.shape {
            Geometry::Sphere => Shape::Sphere(r),
            Geometry::Box => Shape::Box(Vector3D::new(2. * r, 2. * r, 2. * r)),
        }
    }
}
#[derive(Component, Reflect, Clone)]
pub struct Visual {
    #[inspect(label = "Model")]
    pub model: AssetRef,
    #[inspect(label = "RGB", step = 5)]
    pub tint: [u8; 3],
}
impl Default for Visual {
    fn default() -> Self {
        Self {
            model: AssetRef::default(),
            tint: [255; 3],
        }
    }
}
#[derive(Reflect, Clone, Copy, Default, PartialEq)]
pub enum RouteMode {
    #[default]
    #[inspect(name = "loop", label = "Loop")]
    Loop,
    #[inspect(name = "ping-pong", label = "Round trip")]
    PingPong,
    #[inspect(name = "once", label = "One way")]
    Once,
}
#[derive(Clone, Copy, Reflect, Default)]
pub struct Waypoint {
    #[inspect(label="X",min=-36,max=36)]
    pub x: i32,
    #[inspect(label="Z",min=-24,max=24)]
    pub z: i32,
    #[inspect(label = "Hold frames", max = 500, step = 5)]
    wait: u32,
}
#[derive(Clone, Component, Reflect)]
pub struct Patrol {
    #[inspect(label = "Mode")]
    mode: RouteMode,
    #[inspect(label = "Speed", min = 1, max = 12)]
    speed: u32,
    #[inspect(label = "Waypoint")]
    pub points: Vec<Waypoint>,
}
impl Patrol {
    pub fn closed(&self) -> bool {
        self.mode == RouteMode::Loop && !self.points.is_empty()
    }
}
impl Default for Patrol {
    fn default() -> Self {
        Self {
            mode: RouteMode::Loop,
            speed: 3,
            points: vec![
                Waypoint {
                    x: 3,
                    z: 0,
                    wait: 0,
                },
                Waypoint {
                    x: 3,
                    z: 3,
                    wait: 0,
                },
            ],
        }
    }
}
#[derive(Component, Clone, Default, Reflect)]
struct Cursor {
    origin: [f64; 2],
    target: usize,
    returning: bool,
    wait: u32,
    done: bool,
}
impl Cursor {
    fn advance(&mut self, pose: &mut LocalTransform, route: &Patrol) {
        if self.done || route.points.is_empty() {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let last = route.points.len();
        self.target = self.target.min(last);
        let point = if self.target == 0 {
            Waypoint::default()
        } else {
            route.points[self.target - 1]
        };
        let p = pose.0.origin();
        let dx = self.origin[0] + f64::from(point.x) - p.x;
        let dz = self.origin[1] + f64::from(point.z) - p.z;
        let distance = dx.hypot(dz);
        let stride = f64::from(route.speed) * STEP.as_secs_f64();
        let fraction = if distance > stride {
            stride / distance
        } else {
            1.
        };
        pose.set_position(p.x + dx * fraction, p.y, p.z + dz * fraction);
        if distance <= stride + 1e-9 {
            self.wait = point.wait;
            if self.target == last {
                match route.mode {
                    RouteMode::Once => self.done = true,
                    RouteMode::Loop => self.target = 0,
                    RouteMode::PingPong => {
                        self.returning = true;
                        self.target -= 1;
                    }
                }
            } else if self.target == 0 {
                self.returning = false;
                self.target = 1;
            } else if self.returning {
                self.target -= 1;
            } else {
                self.target += 1;
            }
        }
    }
}
struct Ready(xrack_ecs::Entity, u32);
struct Second(xrack_ecs::Entity, i64);
struct SceneCue(xrack_ecs::Entity, i32);
fn scene_cues(
    world: &mut World,
    map: &WorldMap,
    layer: &ObjectLayer,
    tick: u64,
    initial: bool,
) -> io::Result<()> {
    if let Some(film) = &map.scene.cinematic {
        let now = tick.saturating_mul(STEP.as_millis() as u64);
        for (id, code) in film.cues_between(
            (!initial).then(|| now.saturating_sub(STEP.as_millis() as u64)),
            now,
        )? {
            if let Some(entity) = layer.entity(id).filter(|id| world.contains(*id)) {
                world.send(SceneCue(entity, code));
            }
        }
    }
    Ok(())
}

fn expose(r: &mut Registry) -> Result<(), EditError> {
    audio::expose(r)?;
    controls::expose(r)?;
    detection::expose(r)?;
    groups::register(r)?;
    platform::expose(r)?;
    sprite::expose(r)?;
    playback::register(r)?;
    r.register_method::<ActorTimer, (i64, bool), ()>(
        "ActorTimer",
        "start-timer",
        &["ticks", "repeat"],
        |timer, (ticks, repeat)| {
            timer
                .start(
                    ticks.try_into().map_err(|_| EditError::InvalidValue)?,
                    repeat,
                )
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_method::<ActorTimer, (), ()>("ActorTimer", "stop-timer", &[], |timer, ()| {
        timer.stop();
        Ok(())
    })?;
    r.register_method::<ActorTimer, (bool,), ()>(
        "ActorTimer",
        "pause-timer",
        &["paused"],
        |timer, (paused,)| {
            timer.paused = paused;
            Ok(())
        },
    )?;
    r.register_query::<ActorTimer, (), i64>("ActorTimer", "timer-left", &[], |timer, ()| {
        Ok(i64::from(timer.remaining))
    })?;
    r.register_event::<ActorTimer, TimerElapsed, (i64, i64)>(
        "ActorTimer",
        "timer-elapsed",
        &["count", "total"],
        |e| Some((e.actor, (e.count.into(), e.total.into()))),
    )?;
    r.register_event::<xrack_game::effects::Feedback,xrack_game::effects::FeedbackEvent,(i64,i64)>(
        "Feedback","play-cue",&["sound","particles"],|e|Some((e.entity,(e.cue.sound.into(),e.cue.particles.into()))))?;
    r.register_event::<xrack_game::objectives::QuestLog,xrack_game::objectives::QuestAdvanced,(i64,bool)>(
        "QuestLog","quest-advanced",&["completed","finished"], |e|Some((e.actor,(e.completed.into(),e.finished))))?;
    r.register_method::<xrack_game::brain::Blackboard, (i64, bool), ()>(
        "Blackboard",
        "remember-flag",
        &["index", "value"],
        |board, (index, value)| {
            if board.set(
                index.try_into().map_err(|_| EditError::InvalidValue)?,
                value,
            ) {
                Ok(())
            } else {
                Err(EditError::InvalidValue)
            }
        },
    )?;
    r.register_method::<Inventory, (i64, bool), ()>(
        "Inventory",
        "equip-item",
        &["item", "equipped"],
        |bag, (item, enabled)| {
            bag.equip(
                item.try_into().map_err(|_| EditError::InvalidValue)?,
                enabled,
            )
            .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_query::<Inventory, (i64,), i64>(
        "Inventory",
        "item-count",
        &["item"],
        |bag, (item,)| {
            Ok(bag
                .count(item.try_into().map_err(|_| EditError::InvalidValue)?)
                .into())
        },
    )?;
    r.register_event::<Inventory, LootEvent, (i64, i64)>(
        "Inventory",
        "loot-received",
        &["item", "count"],
        |event| {
            event
                .result
                .is_ok()
                .then_some((event.recipient, (event.item.id.into(), event.count.into())))
        },
    )?;
    character::expose(r)?;
    r.register_method::<Appearance, (i64,), i64>(
        "Appearance",
        "turn-by",
        &["degrees"],
        |a, (degrees,)| {
            a.yaw = (a.yaw + (degrees % 360) as i32).rem_euclid(360);
            Ok(a.yaw.into())
        },
    )?;
    r.register_method::<Appearance, (i64, i64), ()>(
        "Appearance",
        "set-pose",
        &["yaw", "scale"],
        |a, (yaw, scale)| {
            a.yaw = yaw.rem_euclid(360) as i32;
            a.scale = scale.try_into().map_err(|_| EditError::InvalidValue)?;
            Ok(())
        },
    )?;
    r.register_method::<Appearance, (i64,), ()>(
        "Appearance",
        "resize",
        &["percent"],
        |a, (percent,)| {
            a.scale = percent.try_into().map_err(|_| EditError::InvalidValue)?;
            Ok(())
        },
    )?;
    r.register_method::<Appearance, (i64, i64), ()>(
        "Appearance",
        "orient",
        &["pitch", "roll"],
        |a, (pitch, roll)| {
            a.pitch = pitch.try_into().map_err(|_| EditError::InvalidValue)?;
            a.roll = roll.try_into().map_err(|_| EditError::InvalidValue)?;
            Ok(())
        },
    )?;
    r.register_method::<Appearance, (), ()>("Appearance", "reset-pose", &[], |a, ()| {
        *a = Appearance::default();
        Ok(())
    })?;
    r.register_event::<Appearance, SceneCue, (i64,)>("Appearance", "scene-cue", &["code"], |e| {
        Some((e.0, (i64::from(e.1),)))
    })?;
    r.register_event::<Appearance, Ready, (i64,)>("Appearance", "ready", &["id"], |e| {
        Some((e.0, (e.1.into(),)))
    })?;
    r.register_event::<Appearance, Second, (i64,)>("Appearance", "second", &["seconds"], |e| {
        Some((e.0, (e.1,)))
    })?;
    use xrack_game::combat::{CombatEvent, SkillActivation, SkillKind};
    r.register_event::<Attributes, CombatEvent, (i64, i64)>(
        "Attributes",
        "damaged",
        &["amount", "absorbed"],
        |e| match *e {
            CombatEvent::Cast {
                target,
                kind: SkillKind::Damage,
                amount,
                absorbed,
                ..
            } => Some((target, (amount.into(), absorbed.into()))),
            _ => None,
        },
    )?;
    r.register_event::<Attributes, CombatEvent, ()>("Attributes", "defeated", &[], |e| match *e {
        CombatEvent::Defeated { target, .. } => Some((target, ())),
        _ => None,
    })?;
    r.register_event::<Skill, xrack_game::brain::CastStarted, ()>(
        "Skill",
        "cast-started",
        &[],
        |e| Some((e.0, ())),
    )?;
    r.register_event::<Skill, xrack_game::brain::CastInterrupted, ()>(
        "Skill",
        "cast-interrupted",
        &[],
        |e| Some((e.0, ())),
    )?;
    r.register_event::<Skill, SkillActivation, ()>("Skill", "cast", &[], |e| Some((e.source, ())))?;
    r.register_event::<AttackSet, SocketSample, ([f64; 3], [f64; 3])>(
        "AttackSet",
        "weapon-pose",
        &["grip", "tip"],
        |e| Some((e.actor, (e.grip, e.tip))),
    )?;
    r.register_event::<AttackSet, WeaponContact, (i64, i64)>(
        "AttackSet",
        "weapon-hit",
        &["slot", "frame"],
        |e| Some((e.source, (e.slot.into(), e.frame.into()))),
    )?;
    r.register_event::<AttackSet, Miss, (i64,)>("AttackSet", "weapon-missed", &["slot"], |e| {
        Some((e.source, (e.slot.into(),)))
    })?;
    r.register_event::<AttackSet, ComboQueued, (i64,)>(
        "AttackSet",
        "combo-queued",
        &["slot"],
        |e| Some((e.actor, (e.slot.into(),))),
    )?;
    r.register_event::<Attributes, Staggered, (i64,)>(
        "Attributes",
        "staggered",
        &["ticks"],
        |e| Some((e.actor, (e.ticks.into(),))),
    )?;
    r.register_event::<Skill, Impact, (i64,)>("Skill", "ability-hit", &["slot"], |e| {
        Some((e.source, (e.slot.into(),)))
    })?;
    r.register_event::<Skill, Expired, (i64,)>("Skill", "projectile-expired", &["slot"], |e| {
        Some((e.source, (e.slot.into(),)))
    })?;
    r.register_event::<AbilityControl, SlotActivated, (i64,)>(
        "AbilityControl",
        "ability-cast",
        &["slot"],
        |e| Some((e.actor, (i64::from(e.slot),))),
    )?;
    r.register_event::<Perception, TargetChanged, (i64, i64)>(
        "Perception",
        "target-changed",
        &["previous", "target"],
        |e| Some((e.actor, (i64::from(e.previous), i64::from(e.target)))),
    )?;
    r.register_method::<AbilityControl, (i64, EntityRef), ()>(
        "AbilityControl",
        "cast-slot",
        &["slot", "target"],
        |control, (slot, target)| {
            control
                .request(
                    u32::try_from(slot).map_err(|_| EditError::InvalidValue)?,
                    target,
                )
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_event::<Brain, xrack_game::brain::RuleChanged, (i64, i64)>(
        "Brain",
        "rule-changed",
        &["previous", "current"],
        |e| {
            Some((
                e.entity,
                (
                    e.from.map_or(-1, |i| i as i64),
                    e.to.map_or(-1, |i| i as i64),
                ),
            ))
        },
    )?;
    Ok(())
}

fn builtin_registry() -> io::Result<Registry> {
    let mut r = Registry::default();
    r.register::<xrack_game::audio::SoundSource>("SoundSource")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::audio::SoundListener>("SoundListener")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::audio::AudioMix>("AudioMix")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::view::CameraTarget2D>("CameraTarget2D")
        .map_err(io::Error::other)?;
    r.register::<Flipbook>("Flipbook")
        .map_err(io::Error::other)?;
    r.register::<ActorTimer>("ActorTimer")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::activity::InputActions>("InputActions")
        .map_err(io::Error::other)?;
    r.register::<TopDownController>("TopDownController")
        .map_err(io::Error::other)?;
    r.require("TopDownController", "InputActions")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::activity::CharacterController3D>("CharacterController3D")
        .map_err(io::Error::other)?;
    detection::register(&mut r).map_err(io::Error::other)?;
    platform::register(&mut r).map_err(io::Error::other)?;
    r.register::<Sequence>("Sequence")
        .map_err(io::Error::other)?;
    r.register::<Junction>("Junction")
        .map_err(io::Error::other)?;
    r.register::<Traveler>("Traveler")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::motion::RootMotion>("RootMotion")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::motion::MotionMatching>("MotionMatching")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::physics::FollowCamera>("FollowCamera")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::effects::Feedback>("Feedback")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::effects::CueTrack>("CueTrack")
        .map_err(io::Error::other)?;
    r.register::<CharacterMotor>("CharacterMotor")
        .map_err(io::Error::other)?;
    for dependency in ["InputActions", "CharacterMotor"] {
        r.require("CharacterController3D", dependency)
            .map_err(io::Error::other)?;
    }
    r.register::<Vehicle>("Vehicle").map_err(io::Error::other)?;
    r.register::<xrack_game::physics::Cabin>("Cabin")
        .map_err(io::Error::other)?;
    r.require("Cabin", "Vehicle").map_err(io::Error::other)?;
    trees::expose(&mut r).map_err(io::Error::other)?;
    r.register::<sync::NetworkSync>("NetworkSync")
        .map_err(io::Error::other)?;
    r.register::<logic::host::ActorInputs>("ActorInputs")
        .map_err(io::Error::other)?;
    r.register::<logic::ActorSource>(logic::NAME)
        .map_err(io::Error::other)?;
    r.require("ActorInputs", logic::NAME)
        .map_err(io::Error::other)?;
    r.register::<Motion>(NAME).map_err(io::Error::other)?;
    r.register::<xrack_game::scene::SceneTransform>(xrack_game::scene::TRANSFORM)
        .map_err(io::Error::other)?;
    r.register::<SceneLight>("SceneLight")
        .map_err(io::Error::other)?;
    r.register::<Appearance>("Appearance")
        .map_err(io::Error::other)?;
    r.register_versioned::<Collider>("Collider", 2)
        .map_err(io::Error::other)?;
    r.register::<crate::motion::Edits>(crate::motion::NAME)
        .map_err(io::Error::other)?;
    r.register::<crate::transfer::Mapping>(crate::transfer::NAME)
        .map_err(io::Error::other)?;
    r.register::<xrack_game::effects::ParticleEffect>("ParticleEffect")
        .map_err(io::Error::other)?;
    r.register::<JointLink>("JointLink")
        .map_err(io::Error::other)?;
    r.require("JointLink", "Collider")
        .map_err(io::Error::other)?;
    r.register::<Patrol>("Patrol").map_err(io::Error::other)?;
    r.register::<Visual>("Visual").map_err(io::Error::other)?;
    r.register::<Behavior>("Behavior")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::campaign::catalog::EnemyResource>(
        xrack_game::campaign::catalog::BINDING,
    )
    .map_err(io::Error::other)?;
    r.register::<Attributes>("Attributes")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::objectives::QuestLog>("QuestLog")
        .map_err(io::Error::other)?;
    r.register::<Inventory>("Inventory")
        .map_err(io::Error::other)?;
    r.register::<LootTable>("LootTable")
        .map_err(io::Error::other)?;
    r.require("LootTable", "Attributes")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::rules::Tags>("Tags")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::rules::AbilityPolicy>("AbilityPolicy")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::combat::Modifiers>("Modifiers")
        .map_err(io::Error::other)?;
    r.register::<Skill>("Skill").map_err(io::Error::other)?;
    r.register::<Delivery>("Delivery")
        .map_err(io::Error::other)?;
    r.require("Delivery", "Skill").map_err(io::Error::other)?;
    r.register::<SkillSet>("SkillSet")
        .map_err(io::Error::other)?;
    r.register::<AbilityControl>("AbilityControl")
        .map_err(io::Error::other)?;
    r.register::<Faction>("Faction").map_err(io::Error::other)?;
    r.register::<Perception>("Perception")
        .map_err(io::Error::other)?;
    r.require("AbilityControl", "Skill")
        .map_err(io::Error::other)?;
    r.register::<AttackSet>("AttackSet")
        .map_err(io::Error::other)?;
    r.register::<HurtSphere>("HurtSphere")
        .map_err(io::Error::other)?;
    r.require("HurtSphere", "Attributes")
        .map_err(io::Error::other)?;
    r.require("AttackSet", "SkillSet")
        .map_err(io::Error::other)?;
    r.require("SkillSet", "AbilityControl")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::brain::CastTiming>("CastTiming")
        .map_err(io::Error::other)?;
    r.require("CastTiming", "Skill").map_err(io::Error::other)?;
    r.require("AbilityPolicy", "Skill")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::combat::SkillLink>("SkillLink")
        .map_err(io::Error::other)?;
    r.require("SkillLink", "Skill").map_err(io::Error::other)?;
    r.register::<xrack_game::brain::Blackboard>("Blackboard")
        .map_err(io::Error::other)?;
    r.register::<Brain>("Brain").map_err(io::Error::other)?;
    r.require("Blackboard", "Brain").map_err(io::Error::other)?;
    r.register::<xrack_game::animation::AnimationLayers>("AnimationLayers")
        .map_err(io::Error::other)?;
    r.register::<Animator>("Animator")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::motion::ControlRig>("ControlRig")
        .map_err(io::Error::other)?;
    r.require("RootMotion", "CharacterMotor")
        .map_err(io::Error::other)?;
    r.require("AnimationLayers", "Animator")
        .map_err(io::Error::other)?;
    r.require("CueTrack", "Animator")
        .map_err(io::Error::other)?;
    r.require("CueTrack", "Feedback")
        .map_err(io::Error::other)?;
    r.require("RootMotion", "Animator")
        .map_err(io::Error::other)?;
    r.require("MotionMatching", "Animator")
        .map_err(io::Error::other)?;
    r.require("ControlRig", "Animator")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::animation::BlendSpace>("BlendSpace")
        .map_err(io::Error::other)?;
    r.require("BlendSpace", "Animator")
        .map_err(io::Error::other)?;
    r.require("Skill", "Attributes").map_err(io::Error::other)?;
    r.require("Brain", "Skill").map_err(io::Error::other)?;
    r.require("Perception", "Brain").map_err(io::Error::other)?;
    r.register::<Pursuit>("Pursuit").map_err(io::Error::other)?;
    r.require("Pursuit", "Brain").map_err(io::Error::other)?;
    r.register::<xrack_game::graph::DecisionGraph>("DecisionGraph")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::graph::MaterialInstance>("MaterialInstance")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::graph::MaterialGraph>("MaterialGraph")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::graph::MotionGraph>("MotionGraph")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::combat::EffectChain>("EffectChain")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::combat::StatSheet>("StatSheet")
        .map_err(io::Error::other)?;
    r.require("EffectChain", "Skill")
        .map_err(io::Error::other)?;
    r.require("DecisionGraph", "Brain")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::animation::StateBlends>("StateBlends")
        .map_err(io::Error::other)?;
    r.require("StateBlends", "MotionGraph")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::graph::motion::MotionSource>("MotionSource")
        .map_err(io::Error::other)?;
    r.require("MotionSource", "MotionGraph")
        .map_err(io::Error::other)?;
    r.require("MotionGraph", "Animator")
        .map_err(io::Error::other)?;
    r.require("Behavior", "Motion").map_err(io::Error::other)?;
    expose(&mut r).map_err(io::Error::other)?;
    Ok(r)
}
fn match_poses(world: &mut World, clock: FixedTime) -> Result<(), &'static str> {
    let actors = world
        .query::<xrack_game::motion::MotionMatching>()
        .map(|(e, _)| e)
        .collect::<Vec<_>>();
    for e in actors {
        let yaw = world.get::<Appearance>(e).map_or(0., |v| f64::from(v.yaw));
        xrack_game::motion::update_matching(world, e, clock, yaw)?;
    }
    Ok(())
}

fn runtime_registry(reg: &Registry) -> io::Result<Registry> {
    let mut r = reg.clone();
    r.register::<xrack_game::brain::PendingCast>("studio.windup")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::physics::Rider>("studio.rider")
        .map_err(io::Error::other)?;
    r.register::<SquadGoal>("studio.squad")
        .map_err(io::Error::other)?;
    r.register::<trees::Ownership>("studio.tree-owner")
        .map_err(io::Error::other)?;
    r.register::<logic::host::Memory>("studio.actor-state")
        .map_err(io::Error::other)?;
    r.register::<Spawned>("studio.spawned")
        .map_err(io::Error::other)?;
    r.register::<xrack_game::motion::MotionCursor>("studio.motion-cursor")
        .map_err(io::Error::other)?;
    r.register::<Player>("studio.player")
        .map_err(io::Error::other)?;
    r.register::<Flights>("studio.flights")
        .map_err(io::Error::other)?;
    r.register::<Afflictions>("studio.afflictions")
        .map_err(io::Error::other)?;
    r.register::<Corridor>("studio.corridor")
        .map_err(io::Error::other)?;
    r.register::<Engagement>("studio.engagement")
        .map_err(io::Error::other)?;
    r.register::<Swing>("studio.swing")
        .map_err(io::Error::other)?;
    r.register::<Stagger>("studio.stagger")
        .map_err(io::Error::other)?;
    r.register::<SlotTimers>("studio.slot-timers")
        .map_err(io::Error::other)?;
    r.register::<Decision>("studio.decision")
        .map_err(io::Error::other)?;
    r.register::<Vitals>("studio.vitals")
        .map_err(io::Error::other)?;
    r.register::<CastOrder>("studio.cast")
        .map_err(io::Error::other)?;
    r.register::<Cursor>("studio.cursor")
        .map_err(io::Error::other)?;
    r.register::<Destination>("studio.destination")
        .map_err(io::Error::other)?;
    Ok(r)
}
pub fn read<T: Reflect + Default>(map: &WorldMap, id: u32, name: &str) -> Option<T> {
    let fields = map.scene.components(id)?.get(name)?;
    let mut item = T::default();
    for (k, v) in fields {
        if k != "$version" {
            item.write_field(k, v).ok()?;
        }
    }
    Some(item)
}
pub fn visual(map: &WorldMap, id: u32) -> Option<Visual> {
    read(map, id, "Visual")
}
pub fn patrol(map: &WorldMap, id: u32) -> Option<Patrol> {
    read(map, id, "Patrol")
}
pub fn height(map: &WorldMap, id: u32) -> i32 {
    read::<Motion>(map, id, NAME).unwrap_or_default().height
}
pub fn appearance(map: &WorldMap, id: u32) -> Appearance {
    read(map, id, "Appearance").unwrap_or_default()
}
pub fn collider(map: &WorldMap, id: u32) -> Option<Collider> {
    read(map, id, "Collider").or_else(|| {
        read::<Motion>(map, id, NAME)
            .filter(|m| m.gravity)
            .map(|_| Collider::default())
    })
}
pub(crate) fn pivot(map: &WorldMap, id: u32) -> f64 {
    if let Some(motor) = read::<CharacterMotor>(map, id, "CharacterMotor") {
        motor.radius + 0.5 * motor.segment
    } else {
        collider(map, id).map_or(0.4, Collider::extent)
    }
}
pub fn position(map: &WorldMap, p: &Placement) -> [f64; 3] {
    if map
        .scene
        .components(p.id)
        .is_some_and(|d| d.contains_key(xrack_game::scene::TRANSFORM))
        && let Ok(world) = map.world_pose(p.id)
    {
        let v = world.origin();
        return [v.x, v.y, v.z];
    }
    map.map_position(p, f64::from(height(map, p.id)))
}
#[derive(Clone, Default, Reflect)]
enum Trigger {
    #[default]
    #[inspect(name = "start", label = "Start")]
    Start,
    #[inspect(name = "delay", label = "Delay")]
    Delay {
        #[inspect(label = "Delay frames", max = 30000, step = 10)]
        ticks: u32,
    },
    #[inspect(name = "near", label = "Approach")]
    Near {
        #[inspect(label = "Target")]
        target: EntityRef,
        #[inspect(label = "Radius", max = 50)]
        radius: u32,
    },
}
#[derive(Clone, Default, Reflect)]
enum Action {
    #[default]
    #[inspect(name = "idle", label = "Ready")]
    Idle,
    #[inspect(name = "follow", label = "Follow")]
    Follow(#[inspect(label = "Follow target")] EntityRef),
    #[inspect(name = "move", label = "Go to position")]
    Move {
        #[inspect(label="Target X",min=-36,max=36)]
        x: i32,
        #[inspect(label="Target Z",min=-24,max=24)]
        z: i32,
    },
}
#[derive(Component, Clone, Default, Reflect)]
struct Behavior {
    #[inspect(label = "Condition")]
    trigger: Trigger,
    #[inspect(label = "Action")]
    action: Action,
    #[inspect(label = "End frame")]
    until: Option<u32>,
}
fn behaviors(world: &mut World, _: &mut xrack_ecs::Commands) {
    if world.query::<Behavior>().next().is_none() {
        return;
    }
    let Some(time) = world.resource::<FixedTime>().copied() else {
        return;
    };
    let positions: BTreeMap<_, _> = world
        .query::<Placement>()
        .filter_map(|(e, p)| Some((p.id, world.get::<GlobalTransform>(e)?.current.origin())))
        .collect();
    let target = |r: EntityRef| positions.get(&r.id()?).map(|p| [p.x, p.z]);
    let fallen: std::collections::BTreeSet<_> = world
        .query::<Vitals>()
        .filter_map(|(e, v)| (!v.alive()).then_some(e))
        .collect();
    for (id, pose, behavior) in world.join_mut::<LocalTransform, Behavior>() {
        if fallen.contains(&id) {
            continue;
        }
        if behavior
            .until
            .is_some_and(|last| time.tick > u64::from(last))
        {
            continue;
        }
        let origin = pose.0.origin();
        let enabled = match behavior.trigger {
            Trigger::Start => true,
            Trigger::Delay { ticks } => time.tick > u64::from(ticks),
            Trigger::Near { target: r, radius } => target(r)
                .is_some_and(|[x, z]| (x - origin.x).hypot(z - origin.z) <= f64::from(radius)),
        };
        if !enabled {
            continue;
        }
        let Some([x, z]) = (match behavior.action {
            Action::Idle => None,
            Action::Move { x, z } => Some([f64::from(x), f64::from(z)]),
            Action::Follow(r) => target(r),
        }) else {
            continue;
        };
        let dx = x - origin.x;
        let dz = z - origin.z;
        let distance = dx.hypot(dz);
        if distance > 1e-9 {
            let gap = if matches!(behavior.action, Action::Follow(_)) {
                1.2
            } else {
                0.
            };
            let fraction = (4. * time.delta.as_secs_f64()).min((distance - gap).max(0.)) / distance;
            pose.set_position(origin.x + dx * fraction, origin.y, origin.z + dz * fraction);
        }
    }
}
#[derive(Component, Default, Clone, Reflect)]
struct Destination {
    guarded: bool,
    retry: u8,
    goal: [f64; 2],
    /// Reversed so a reached point can be retired without shifting the list.
    waypoints: Vec<[f64; 2]>,
}
impl Destination {
    fn plan(
        map: &WorldMap,
        world: &World,
        actor: xrack_ecs::Entity,
        goal: [f64; 2],
    ) -> io::Result<Self> {
        let origin = world
            .get::<LocalTransform>(actor)
            .ok_or_else(|| invalid("Missing actor pose"))?
            .0
            .origin();
        if !world.has::<CharacterMotor>(actor)
            && (world.has::<TopDownController>(actor)
                || world.has::<xrack_game::physics::Collider2D>(actor))
        {
            let space = xrack_game::physics::Space2D::capture(world);
            let agent = xrack_game::navigation::GroundAgent::for_actor(
                world,
                actor,
                controls::clearance(world, actor),
            )
            .ok_or_else(|| invalid("Invalid actor footprint"))?;
            let path = agent
                .route(map, &space, goal)
                .ok_or_else(|| invalid("No traversable route to destination"))?;
            return Ok(Self::from_path(goal, path, true));
        }
        let radius = if let Some(m) = world.get::<CharacterMotor>(actor) {
            m.radius
        } else if map.scene.terrain.is_some() {
            controls::clearance(world, actor)
        } else {
            0.
        };
        let waypoints = map
            .ground_route([origin.x, origin.z], goal, radius)
            .ok_or_else(|| invalid("No traversable route to destination"))?;
        Ok(Self::from_path(goal, waypoints, false))
    }
    fn from_path(goal: [f64; 2], mut waypoints: Vec<[f64; 2]>, guarded: bool) -> Self {
        // Bound checkpoint records, including winding paths through large maps.
        waypoints.truncate(xrack_ecs::MAX_LIST_ITEMS);
        waypoints.reverse();
        Self {
            goal,
            waypoints,
            guarded,
            retry: 0,
        }
    }
    fn next(&self) -> [f64; 2] {
        self.waypoints.last().copied().unwrap_or(self.goal)
    }
    fn advance(map: &WorldMap, world: &mut World) {
        let reached = world
            .ordered::<Self>()
            .filter_map(|(actor, d)| {
                if d.waypoints.len() == 1 && d.next() == d.goal {
                    return None;
                }
                let p = world.get::<LocalTransform>(actor)?.0.origin();
                let [x, z] = d.next();
                ((x - p.x).hypot(z - p.z) < 0.005).then_some((actor, d.goal, d.waypoints.len()))
            })
            .collect::<Vec<_>>();
        for (actor, goal, count) in reached {
            if count > 1 {
                if let Some(route) = world.get_mut::<Self>(actor) {
                    route.waypoints.pop();
                }
            } else if let Ok(next) = Self::plan(map, world, actor, goal)
                && let Some(route) = world.get_mut::<Self>(actor)
            {
                *route = next;
            }
        }
    }
}
// Rebuilt on load. Only the Rust slot writes this transient velocity.
#[derive(Component, Default)]
pub struct Drive(pub [i32; 2]);
pub fn walk_step([x, z]: [f64; 2], target: [f64; 2]) -> [f64; 2] {
    let dx = target[0] - x;
    let dz = target[1] - z;
    let distance = dx.hypot(dz);
    if distance <= 1e-8 {
        return [x, z];
    }
    let fraction = (6. * STEP.as_secs_f64() / distance).min(1.);
    [x + fraction * dx, z + fraction * dz]
}
struct Movement;
impl Plugin for Movement {
    fn build(self, _: &mut World, plan: &mut Schedule) {
        plan.system(
            "studio.motion",
            &[],
            System::each::<(Write<LocalTransform>, Read<Motion>, Optional<Vitals>)>(
                |_, (mut t, m, life), _| {
                    if life.is_some_and(|v| !v.alive()) {
                        return;
                    }
                    if !m.gravity && m.speed != 0 {
                        let p = t.0.origin();
                        t.set_position(p.x + f64::from(m.speed) * STEP.as_secs_f64(), p.y, p.z);
                    }
                },
            ),
        );
        plan.system(
            "studio.xr-drive",
            &["studio.motion"],
            System::each::<(
                Read<Drive>,
                Write<LocalTransform>,
                Optional<Vitals>,
                Optional<Destination>,
                Optional<SquadGoal>,
            )>(|_, (drive, mut t, life, dest, goal), _| {
                if drive.0 == [0, 0]
                    || dest.is_some()
                    || goal.is_some()
                    || life.is_some_and(|v| !v.alive())
                {
                    return;
                }
                let p = t.0.origin();
                let [dx, dz] = drive.0.map(|v| f64::from(v) * STEP.as_secs_f64());
                t.set_position(p.x + dx, p.y, p.z + dz);
            }),
        );
        plan.system(
            "studio.patrol",
            &["studio.xr-drive"],
            System::each::<(
                Write<LocalTransform>,
                Read<Patrol>,
                Write<Cursor>,
                Optional<Vitals>,
            )>(|_, (mut pose, route, mut cursor, life), _| {
                if !life.is_some_and(|v| !v.alive()) {
                    cursor.advance(&mut pose, route);
                }
            }),
        );
        plan.system(
            "studio.behavior",
            &["studio.patrol"],
            System::write(behaviors),
        );
        plan.system(
            "studio.destination",
            &["studio.behavior"],
            System::each::<(
                Write<LocalTransform>,
                Read<Destination>,
                Optional<Vitals>,
                Optional<xrack_game::motion::RootMotion>,
                Optional<CharacterMotor>,
            )>(|_, (mut pose, dest, life, root, motor), _| {
                if root.is_some() || motor.is_some() || dest.guarded {
                    return;
                }
                if life.is_some_and(|v| !v.alive()) {
                    return;
                }
                let p = pose.0.origin();
                let [x, z] = walk_step([p.x, p.z], dest.next());
                pose.set_position(x, p.y, z);
            }),
        );
        plan.system(
            "studio.character-order",
            &["studio.destination"],
            System::each::<(
                Read<LocalTransform>,
                Read<Destination>,
                Write<CharacterMotor>,
                Optional<Vitals>,
                Optional<xrack_game::activity::CharacterController3D>,
                Optional<xrack_game::motion::RootMotion>,
            )>(|_, (pose, dest, mut motor, life, drive, root), _| {
                if root.is_some() {
                    return;
                }
                motor.velocity = [0.; 3];
                if life.is_some_and(|v| !v.alive() || v.casting > 0 || v.hurt > 0) {
                    return;
                }
                let p = pose.0.origin();
                let [x, z] = dest.next();
                let (dx, dz) = (x - p.x, z - p.z);
                let d = dx.hypot(dz);
                if d > 0.001 {
                    let speed = drive
                        .map_or(6., |c| f64::from(c.speed) * 0.01)
                        .min(d / STEP.as_secs_f64());
                    motor.velocity = [dx * speed / d, 0., dz * speed / d];
                }
            }),
        );
        plan.system(
            "studio.root-motion",
            &["studio.character-order"],
            System::each::<(
                Write<xrack_game::motion::RootMotion>,
                Write<CharacterMotor>,
                Read<LocalTransform>,
                Optional<Destination>,
                Optional<Appearance>,
                Optional<Vitals>,
            )>(|_, (mut drive, mut motor, pose, target, style, life), _| {
                motor.velocity = [0.; 3];
                if life.is_some_and(|v| !v.alive() || v.casting > 0 || v.hurt > 0) {
                    return;
                }
                let style = style.copied().unwrap_or_default();
                let p = pose.0.origin();
                let (dx, dz) = target.map_or((0., 0.), |d| {
                    let [x, z] = d.next();
                    (x - p.x, z - p.z)
                });
                let remaining = dx.hypot(dz);
                if target.is_some() && remaining < 0.005 {
                    return;
                }
                let [vx, vz] = drive.advance(
                    STEP.as_millis() as u32,
                    style.yaw.into(),
                    f64::from(style.scale) * 0.01,
                );
                let [vx, vz] = if target.is_some() {
                    let speed = vx.hypot(vz).min(remaining / STEP.as_secs_f64());
                    [speed * dx / remaining, speed * dz / remaining]
                } else {
                    [vx, vz]
                };
                motor.velocity = [vx, 0., vz];
            }),
        );
    }
}
fn configure_actor(
    world: &mut World,
    map: &WorldMap,
    e: xrack_ecs::Entity,
    key: u32,
    local: LocalTransform,
    restoring: bool,
) -> io::Result<()> {
    let origin = local.0.origin();
    let (x, z) = (origin.x, origin.z);
    let parent = map.scene.parent_id(key);
    if !restoring {
        world
            .insert(e, local)
            .map_err(|_| invalid("Invalid transform"))?;
    } else if !world.has::<LocalTransform>(e) {
        return Err(invalid("Save lacks transform"));
    }
    // The scene can render at tick zero, before the first PostUpdate step.
    if world.has::<Animator>(e) && !world.has::<Player>(e) {
        if let Some(settings) = world.get::<Animator>(e)
            && world.get::<Flipbook>(e).is_some_and(|s| {
                s.follow_pose && s.active.is_empty() && s.named(&settings.idle).is_some()
            })
        {
            let idle = settings.idle.clone();
            if let Some(sprite) = world.get_mut::<Flipbook>(e) {
                sprite.play_clip(&idle, false)?;
            }
        }
        world
            .insert(e, Player::default())
            .map_err(|_| invalid("Cannot initialize animation player"))?;
    }
    if world.get::<CharacterMotor>(e).is_some_and(|m| !m.valid()) {
        return Err(invalid(
            "Invalid character capsule, jump, slope or movement settings",
        ));
    }
    if world
        .get::<xrack_game::physics::Cabin>(e)
        .is_some_and(|c| !c.valid())
    {
        return Err(invalid("Invalid seat offsets"));
    }
    if let Some(sprite) = world.get::<Flipbook>(e) {
        sprite.validate()?;
    }
    if let Some(input) = world.get::<xrack_game::activity::InputActions>(e) {
        input.validate().map_err(invalid)?;
        if let Some(drive) = world.get::<xrack_game::activity::CharacterController3D>(e) {
            drive.validate(input).map_err(invalid)?;
            if world.has::<Brain>(e) || world.has::<xrack_game::motion::RootMotion>(e) {
                return Err(invalid(
                    "A local character controller needs exclusive control of its motor",
                ));
            }
        }
    }
    detection::validate(world, e)?;
    platform::validate(world, e, map)?;
    if let Some(mix) = world.get::<xrack_game::audio::AudioMix>(e) {
        mix.validate().map_err(invalid)?;
    }
    if world.get::<Sequence>(e).is_some_and(|s| !s.valid()) {
        return Err(invalid("Timeline branches must point forward"));
    }
    if let Some(layers) = world.get::<xrack_game::animation::AnimationLayers>(e) {
        layers.validate().map_err(invalid)?;
    }
    if let Some(drive) = world.get::<xrack_game::motion::RootMotion>(e) {
        drive.validate().map_err(invalid)?;
    }
    if let Some(matching) = world.get::<xrack_game::motion::MotionMatching>(e) {
        matching.database().map_err(invalid)?;
    }
    let special = [
        world.has::<Traveler>(e),
        world.has::<Junction>(e),
        world.has::<CharacterMotor>(e),
        world.has::<Vehicle>(e),
    ];
    if world.has::<TopDownController>(e) {
        if parent.is_some()
            || special.contains(&true)
            || world.has::<Brain>(e)
            || world.has::<Behavior>(e)
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0)
        {
            return Err(invalid(
                "Top-down controls require an independent root without another motor",
            ));
        }
        let p = world
            .get::<LocalTransform>(e)
            .ok_or_else(|| invalid("Missing ground pose"))?
            .0
            .origin();
        if map
            .ground_slide([p.x, p.z], [0.; 2], controls::clearance(world, e))
            .is_none()
        {
            return Err(invalid(
                "Place the controller on clear terrain inside the map",
            ));
        }
    }
    if world.has::<logic::ActorSource>(e)
        && !world.has::<TopDownController>(e)
        && !world.has::<xrack_game::platform::PlatformController2D>(e)
        && parent.is_none()
        && !special.contains(&true)
        && !world.has::<Brain>(e)
        && !world.has::<Behavior>(e)
        && !world.has::<Patrol>(e)
        && !world.has::<Collider>(e)
        && !world
            .get::<Motion>(e)
            .is_some_and(|m| m.gravity || m.speed != 0)
    {
        world
            .insert(e, Drive::default())
            .map_err(|_| invalid("Cannot initialize XRack Speed"))?;
    }
    if special.iter().any(|&b| b) {
        if special.iter().filter(|&&b| b).count() > 1
            || parent.is_some()
            || (world.has::<Brain>(e)
                && (!world.has::<CharacterMotor>(e)
                    || world.has::<xrack_game::motion::RootMotion>(e)))
            || world.has::<Behavior>(e)
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0)
        {
            return Err(invalid(
                "Junctions, traffic, characters and vehicles each require an independent root and a single motor.",
            ));
        }
        if world.has::<CharacterMotor>(e) || world.has::<Vehicle>(e) {
            if world.has::<Collider>(e) {
                return Err(invalid(
                    "Actors and vehicles include colliders, cannot attach a separate collider",
                ));
            }
            if world.has::<Vehicle>(e) {
                world
                    .insert(
                        e,
                        Body::new(
                            BodyMode::Dynamic { mass: 1200. },
                            Shape::Box(Vector3D::new(2., 0.48, 4.)),
                        ),
                    )
                    .map_err(|_| invalid("Invalid chassis"))?;
            }
            return Ok(());
        }
    }
    if world.has::<Brain>(e)
        && (parent.is_some()
            || world.has::<Behavior>(e)
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0))
    {
        return Err(invalid(
            "Behavior trees need an independent root without patrol or other movement controllers.",
        ));
    }
    if world.has::<Behavior>(e)
        && (parent.is_some()
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0))
    {
        return Err(invalid(
            "Behavior requires a root with gravity and patrol disabled and horizontal speed set to zero.",
        ));
    }
    let m = world.get::<Motion>(e).copied().unwrap_or_default();
    if world
        .get::<xrack_game::physics::RigidBody2D>(e)
        .is_some_and(|b| b.kind == xrack_game::physics::BodyKind2D::Dynamic)
    {
        if m.gravity
            || world.has::<Patrol>(e)
            || world.has::<Behavior>(e)
            || world.has::<xrack_game::navigation::TopDownController>(e)
            || world.has::<xrack_game::platform::PlatformController2D>(e)
        {
            return Err(invalid(
                "Dynamic RigidBody2D must own its transform. Use a kinematic body with a controller.",
            ));
        }
        if !world.has::<Velocity>(e) {
            world
                .insert(e, Velocity::default())
                .map_err(|_| invalid("Cannot initialize planar velocity"))?;
        }
    }
    if !restoring && world.get::<Patrol>(e).is_some_and(|r| !r.points.is_empty()) {
        if m.gravity {
            return Err(invalid("Patrol and gravity cannot control the same object"));
        }
        if let Some(motion) = world.get_mut::<Motion>(e) {
            motion.speed = 0;
        }
        world
            .insert(
                e,
                Cursor {
                    origin: [x, z],
                    target: 1,
                    returning: false,
                    wait: 0,
                    done: false,
                },
            )
            .map_err(|_| invalid("Cannot set patrol route"))?;
    }
    if let Some(collider) = collider(map, key) {
        if m.gravity && parent.is_some() {
            return Err(invalid("Move objects with gravity to the root"));
        }
        let mode = if m.gravity {
            BodyMode::Dynamic { mass: 1. }
        } else {
            BodyMode::Kinematic
        };
        let mut body = Body::new(mode, collider.shape());
        body.restitution = f64::from(collider.bounce) * 0.01;
        world
            .insert(e, body)
            .map_err(|_| invalid("Rigid body error"))?;
        if !m.gravity || restoring {
            return Ok(());
        }
        world
            .insert(
                e,
                Velocity {
                    linear: Vector3D::new(m.speed.into(), 0., 0.),
                    ..Default::default()
                },
            )
            .map_err(|_| invalid("Invalid speed"))?;
    }
    Ok(())
}
#[derive(Resource, Default, Clone, Reflect)]
pub struct SessionStats {
    pub spawned: u64,
    pub retired: u64,
    pub casts: u64,
    pub defeats: u64,
}
pub use xrack_game::GameModule;
#[cfg(test)]
mod resource_tests;

type Factory = fn(GameProfile) -> io::Result<GameProfile>;
#[derive(Clone)]
pub struct GameProfile {
    portable: std::collections::BTreeSet<String>,
    settings: Option<(
        std::sync::Arc<xrack_game::campaign::GameSettings>,
        xrack_game::scenes::SceneCatalog,
    )>,
    sounds: std::sync::Arc<crate::assets::Sounds>,
    #[cfg(feature = "desktop")]
    pub(crate) templates: &'static [crate::desktop::ProjectTemplate],
    #[cfg(feature = "desktop")]
    pub(crate) starters: Vec<crate::desktop::ProjectStarter>,
    #[cfg(feature = "desktop")]
    pub(crate) mobile: BTreeMap<&'static str, (&'static str, &'static str)>,
    native: xrack_game::GameModules<PhysicsBridge>,
    available: BTreeMap<&'static str, (u32, Factory)>,
}
impl std::ops::Deref for GameProfile {
    type Target = Registry;
    fn deref(&self) -> &Registry {
        self.native.registry()
    }
}
impl GameProfile {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            #[cfg(feature = "desktop")]
            templates: &[],
            #[cfg(feature = "desktop")]
            starters: vec![],
            #[cfg(feature = "desktop")]
            mobile: BTreeMap::new(),
            sounds: Default::default(),
            native: xrack_game::GameModules::new(builtin_registry()?),
            portable: ["Inventory".to_owned(), "QuestLog".to_owned()].into(),
            settings: None,
            available: BTreeMap::new(),
        })
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn registry_mut(&mut self) -> &mut Registry {
        self.native.registry_mut()
    }
    /// Only trusted, compiled-in modules can be selected by project data.
    pub fn allow<M: GameModule>(mut self) -> io::Result<Self> {
        if self
            .available
            .insert(M::ID, (M::VERSION, Self::with::<M>))
            .is_some()
        {
            return Err(invalid("Duplicate native module identifier"));
        }
        Ok(self)
    }
    /// Supply optional immutable audio assets for direct sessions.
    pub fn bind_sounds(&mut self, sounds: &crate::assets::Sounds) -> io::Result<()> {
        crate::assets::validate_bank(sounds)?;
        self.sounds = std::sync::Arc::new(sounds.clone());
        Ok(())
    }
    pub fn resolve(self, catalog: &xrack_game::scenes::SceneCatalog) -> io::Result<Self> {
        if self.available.is_empty() || self.modules() == catalog.modules() {
            self.validate_catalog(catalog)?;
            return Ok(self);
        }
        let mut profile = Self::new()?;
        profile.available = self.available;
        profile.portable = self.portable;
        profile.sounds = self.sounds;
        #[cfg(feature = "desktop")]
        {
            profile.templates = self.templates;
            profile.starters = self.starters;
            profile.mobile = self.mobile;
        }
        for module in catalog.modules() {
            let Some(&(version, create)) = profile.available.get(module.id.as_str()) else {
                return Err(io::Error::other(format!(
                    "Missing game module {}@{}. Open with a compatible host.",
                    module.id, module.version
                )));
            };
            if version != module.version {
                return Err(io::Error::other(format!(
                    "Module {} requires version {}, host provides {}",
                    module.id, module.version, version
                )));
            }
            profile = create(profile)?;
        }
        profile.validate_catalog(catalog)?;
        Ok(profile)
    }
    pub fn declarations(&self, scene: &str) -> io::Result<Vec<xrack_game::map::GeneratedObject>> {
        self.native
            .declarations(scene)?
            .ok_or_else(|| invalid("No native generator for this scene"))
    }
    pub fn with<M: GameModule>(self) -> io::Result<Self> {
        self.configured(M::default)
    }
    pub fn configured<M: GameModule>(
        mut self,
        make: impl Fn() -> M + Send + Sync + 'static,
    ) -> io::Result<Self> {
        self.native = self.native.configured(make)?;
        if self.resource_schema().contains::<SessionStats>()
            || self.resource_schema().contains::<Facts>()
        {
            return Err(invalid("Built-in session resources are already persisted"));
        }
        Ok(self)
    }
    pub fn resource_schema(&self) -> &xrack_game::save::ResourceSchema {
        self.native.resources()
    }
    pub fn modules(&self) -> &[xrack_game::scenes::ModuleRequirement] {
        self.native.requirements()
    }
    pub fn optional_modules(&self) -> BTreeMap<String, u32> {
        self.available
            .iter()
            .map(|(id, (version, _))| ((*id).to_owned(), *version))
            .collect()
    }
    pub fn validate_catalog(&self, catalog: &xrack_game::scenes::SceneCatalog) -> io::Result<()> {
        if !catalog.modules().is_empty() && catalog.modules() != self.modules() {
            let describe = |modules: &[xrack_game::scenes::ModuleRequirement]| {
                modules
                    .iter()
                    .map(|m| format!("{}@{}", m.id, m.version))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            return Err(io::Error::other(format!(
                "Required game modules [{}], loaded [{}]. Choose a matching project host.",
                describe(catalog.modules()),
                describe(self.modules())
            )));
        }
        Ok(())
    }
    pub fn start(&self, map: &WorldMap, plan: Plan) -> io::Result<Session> {
        self.start_with_health(map, plan, HostHealth::default())
    }

    pub fn restore(&self, map: &WorldMap, save: &SceneSave, plan: Plan) -> io::Result<Session> {
        self.restore_with_health(map, save, plan, HostHealth::default())
    }

    /// Reuse the editor's live migration rules on an explicit pair
    /// of levels. A game-specific importer must resolve removed identities or
    /// a runtime roster that differs from its authored level.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn upgrade_save(
        &self,
        previous: &WorldMap,
        next: &WorldMap,
        checkpoint: &SceneSave,
    ) -> io::Result<SceneSave> {
        let prior = self.restore(previous, checkpoint, Plan::default())?;
        if previous == next {
            return prior.checkpoint(next);
        }
        if prior.scene != *previous
            || previous.tiles != next.tiles
            || previous.tile_size != next.tile_size
        {
            return Err(invalid(
                "Save upgrade requires the original roster and level dimensions",
            ));
        }
        let targets: BTreeMap<_, _> = next.objects.iter().map(|o| (o.id, &o.kind)).collect();
        for object in &previous.objects {
            if targets.get(&object.id).copied() != Some(&object.kind) {
                return Err(io::Error::other(format!(
                    "Missing or repurposed saved object {}",
                    object.id
                )));
            }
        }
        let migrated = prior.migrate(previous, next, Plan::default(), HostHealth::default())?;
        let result = migrated.checkpoint(next)?;
        let check = self.restore(next, &result, Plan::default())?;
        if check.checkpoint(next)?.state_digest()? != result.state_digest()? {
            return Err(invalid("Upgraded save changed during restoration"));
        }
        Ok(result)
    }

    pub fn load(&self, map: &WorldMap, path: &Path, plan: Plan) -> io::Result<Session> {
        self.restore(map, &SceneSave::read(path)?, plan)
    }

    fn effective_map<'a>(&self, map: &'a WorldMap) -> io::Result<std::borrow::Cow<'a, WorldMap>> {
        match &self.settings {
            Some((settings, _)) => xrack_game::campaign::catalog::materialize_scene(
                map,
                &settings.resources,
                TICKS_PER_SECOND,
            ),
            None => Ok(std::borrow::Cow::Borrowed(map)),
        }
    }
    pub(crate) fn start_with_health(
        &self,
        map: &WorldMap,
        plan: Plan,
        health: HostHealth,
    ) -> io::Result<Session> {
        super::materials::validate(map)?;
        let effective = self.effective_map(map)?;
        let (mut world, layer) = effective.instantiate_world(self)?;
        world.insert_resource(health);
        Session::build(&effective, world, layer, self, None, plan, None)
    }
    pub(crate) fn restore_with_health(
        &self,
        source: &WorldMap,
        save: &SceneSave,
        plan: Plan,
        health: HostHealth,
    ) -> io::Result<Session> {
        let mut data = save.restore(source, &runtime_registry(self)?)?;
        data.world.insert_resource(health);
        data.restore_resource::<Facts>("facts")?;
        data.restore_resource::<SessionStats>("session")?;
        if data.time.delta != STEP {
            return Err(invalid("Save uses another timestep"));
        }
        let mut session = Session::build(
            &data.map,
            data.world,
            data.layer,
            self,
            Some((data.time, &data.resources)),
            plan,
            None,
        )?;
        // Capturing live rows (e.g. animated yaw) into the authoring defaults
        // on restore changes the next digest even with identical ECS state.
        if let Some(original) = save.captured_layout()? {
            original.validate_components(self)?;
            session.scene = original;
        }
        session.restore_pending(save.pending_activation());
        session.resume_campaign(save.progress())?;
        Ok(session)
    }
}

#[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
pub struct FixedRuntime {
    pub app: GameApp<PhysicsBridge>,
}

pub struct Session {
    campaign: Option<xrack_game::campaign::Campaign>,
    display_alpha: f64,
    trial: recording::Trial,
    audio: audio::Playback,
    profile: GameProfile,
    pub transitions: std::collections::VecDeque<Entry>,
    pending_ready: Vec<Ready>,
    boom: Option<xrack_game::physics::CameraSample>,
    previous_boom: Option<xrack_game::physics::CameraSample>,
    seat_cameras: BTreeMap<
        u32,
        (
            Option<xrack_game::physics::CameraSample>,
            xrack_game::physics::CameraSample,
        ),
    >,
    pub transient_marks: logic::SceneMarks,
    pub actors: logic::host::Actors,
    #[cfg(not(target_arch = "wasm32"))]
    pub preview_dir: Option<std::sync::Arc<tempfile::TempDir>>,
    pub pool: SpawnPool,
    navigation: Option<SquadNavigation>,
    #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
    pub runtime: FixedRuntime,
    #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
    pub runtime: xrack::engine::GameRuntime<PhysicsBridge>,
    #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
    pub sample: Option<xrack::engine::FrameSample>,
    layer: ObjectLayer,
    groups: xrack_game::groups::GroupIndex,
    pub scene: WorldMap,
    pub(crate) runtime_registry: Registry,
    pub live: bool,
    pub log: std::collections::VecDeque<String>,
    pivots: BTreeMap<u32, f64>,
}
/// Optional host-owned health readings by stable authoring ID. Values are
/// read-only to actor code and never become scene component defaults.
#[derive(Resource, Default)]
pub struct HostHealth(pub BTreeMap<u32, i64>);

impl xrack_game::GameSession for Session {
    fn clock(&self) -> FixedTime {
        self.runtime.app.time()
    }
    fn is_paused(&self) -> bool {
        self.runtime.app.paused()
    }
    fn set_paused(&mut self, paused: bool) {
        self.pause(paused);
    }
    fn fixed_step(&mut self) -> Result<(), xrack_game::GameError> {
        self.step()
    }
}

impl Session {
    /// The authoring profile stays fixed for the lifetime of this world.
    pub fn profile(&self) -> &GameProfile {
        &self.profile
    }
    pub fn save(&self, source: &WorldMap, path: &Path) -> io::Result<()> {
        self.checkpoint(source)?.write(path)
    }
    fn pending_actors(&self) -> Vec<u32> {
        self.pending_ready.iter().map(|r| r.1).collect()
    }
    fn restore_pending(&mut self, ids: &[u32]) {
        self.pending_ready = ids
            .iter()
            .filter_map(|&id| Some(Ready(self.entity(id)?, id)))
            .collect();
    }
    pub fn checkpoint(&self, source: &WorldMap) -> io::Result<SceneSave> {
        let mut save = SceneSave::capture_live(
            source,
            &self.scene,
            &self.layer,
            &self.runtime.app.world,
            &self.runtime_registry,
            self.runtime.app.time(),
        )?;
        save.capture_resource::<SessionStats>(&self.runtime.app.world, "session")?;
        save.capture_resource::<Facts>(&self.runtime.app.world, "facts")?;
        save.capture_registered(&self.runtime.app.world, self.profile.resource_schema())?;
        if !self.pending_ready.is_empty() {
            save.set_pending_activation(self.pending_actors())?;
        }
        save.set_progress(self.capture_progress()?);
        Ok(save)
    }
    pub fn fork(&self, source: &WorldMap) -> io::Result<Self> {
        self.profile
            .restore(source, &self.checkpoint(source)?, Plan::default())
    }
    /// Rebuild physics and scheduling against a detached roster. Carry only
    /// records whose authored inputs and placement identities still match.
    pub(crate) fn migrate(
        &self,
        old: &WorldMap,
        next: &WorldMap,
        plan: Plan,
        health: HostHealth,
    ) -> io::Result<Self> {
        super::materials::validate(next)?;
        // Compare resolved defaults on both sides. Otherwise an unrelated edit
        // can reset live health or leave a new placement without its skill.
        let old = self.profile.effective_map(old)?;
        let next = self.profile.effective_map(next)?;
        let (mut world, layer) = next.instantiate_world(&self.profile)?;
        world.insert_resource(health);
        let previous = &self.runtime.app.world;
        if let Some(stats) = previous.resource::<SessionStats>() {
            world.insert_resource(stats.clone());
        }
        if let Some(facts) = previous.resource::<Facts>() {
            world.insert_resource(facts.clone());
        }
        let resources = self.profile.resource_schema().capture(previous)?;
        let mut migrated = Self::build(
            &next,
            world,
            layer,
            &self.profile,
            Some((self.runtime.app.time(), &resources)),
            plan,
            Some((self, &old)),
        )?;
        migrated.campaign = self.campaign.clone();
        Ok(migrated)
    }
    fn build(
        map: &WorldMap,
        mut world: World,
        layer: ObjectLayer,
        reg: &GameProfile,
        restore: Option<(FixedTime, &xrack_ecs::ComponentData)>,
        plan: Plan,
        migration: Option<(&Self, &WorldMap)>,
    ) -> io::Result<Self> {
        #[cfg(target_arch = "wasm32")]
        let _ = plan;
        let mut pending_ready = Vec::new();
        let same_ground = migration.is_none_or(|(_, source)| {
            source.tiles == map.tiles
                && source.tile_size == map.tile_size
                && source.scene.terrain == map.scene.terrain
        });
        let pivots: BTreeMap<_, _> = map
            .objects
            .iter()
            .map(|p| (p.id, pivot(map, p.id)))
            .collect();
        let poses = map.scene_matrices(|key| pivots[&key])?;
        for &key in pivots.keys() {
            let e = layer
                .entity(key)
                .ok_or_else(|| invalid("Entity not found"))?;
            if world
                .get::<xrack_game::objectives::QuestLog>(e)
                .is_some_and(|log| !log.valid())
            {
                return Err(invalid("Invalid quest progress or reward"));
            }
            if let Some(track) = world.get::<xrack_game::effects::CueTrack>(e)
                && (!track.valid()
                    || track.markers.iter().any(|marker| {
                        marker.node != 0
                            && !world
                                .get::<xrack_game::graph::MotionGraph>(e)
                                .is_some_and(|g| {
                                    g.graph.node(marker.node).is_some_and(|n| {
                                        matches!(n.kind, xrack_game::graph::NodeKind::State { .. })
                                    })
                                })
                    }))
            {
                return Err(invalid("Invalid, duplicate or unbound animation marker"));
            }
            if world
                .get::<xrack_game::rules::Tags>(e)
                .is_some_and(|v| !v.validate())
                || world
                    .get::<xrack_game::rules::AbilityPolicy>(e)
                    .is_some_and(|v| !v.valid())
                || world
                    .get::<xrack_game::combat::Modifiers>(e)
                    .is_some_and(|v| !v.valid())
            {
                return Err(invalid(
                    "Invalid status, ability policy or attribute modifier",
                ));
            }
            if let Some(set) = world.get::<AttackSet>(e) {
                set.validate()?;
                let skills = world
                    .get::<SkillSet>(e)
                    .ok_or_else(|| invalid("Attack tracks require skill slots"))?;
                for track in &set.tracks {
                    if track.slot as usize > skills.additional.len()
                        || (!track.combo_next.is_empty()
                            && skills.slot(&track.combo_next).is_none())
                    {
                        return Err(invalid("Attack track has a missing skill or combo target"));
                    }
                }
            }
            if world.get::<Delivery>(e).is_some_and(|d| !d.valid()) {
                return Err(invalid("Invalid skill delivery"));
            }
            if world.get::<Perception>(e).is_some_and(|p| !p.valid()) {
                return Err(invalid(
                    "Perception requires a positive sight radius within its home leash",
                ));
            }
            if world.get::<SkillSet>(e).is_some_and(|s| !s.valid()) {
                return Err(invalid("Invalid, duplicate or excessive skill slots"));
            }
            if let Some(bag) = world.get::<Inventory>(e) {
                bag.validate()
                    .map_err(|_| invalid("Invalid inventory, item stack or equipment slot"))?;
            }
            if let Some(table) = world.get::<LootTable>(e) {
                table
                    .validate()
                    .map_err(|_| invalid("Invalid loot table"))?;
            }
            if let Some(g) = world.get::<xrack_game::graph::DecisionGraph>(e) {
                super::nodes::check_graph(key, &g.graph, xrack_game::graph::Domain::Behavior)?;
            }
            if let Some(g) = world.get::<xrack_game::graph::MaterialGraph>(e) {
                super::nodes::check_graph(key, &g.graph, xrack_game::graph::Domain::Material)?;
            }
            if let Some(g) = world.get::<xrack_game::graph::MotionGraph>(e) {
                super::nodes::check_graph(key, &g.graph, xrack_game::graph::Domain::Motion)?;
            }
            let parent = map.scene.parent_id(key);
            let local = poses.local(key)?;
            configure_actor(
                &mut world,
                map,
                e,
                key,
                local,
                restore.is_some() && migration.is_none(),
            )?;
            if let Some((prior, source)) = migration {
                let current = map.scene.components(key);
                let original = source.scene.components(key);
                let old_world = &prior.runtime.app.world;
                let previous = prior.entity(key).filter(|&old| {
                    old_world
                        .get::<Placement>(old)
                        .zip(world.get::<Placement>(e))
                        .is_some_and(|(a, b)| a.kind == b.kind)
                });
                if current.is_some_and(|data| data.contains_key(logic::NAME))
                    && (previous.is_none()
                        || !original.is_some_and(|data| data.contains_key(logic::NAME))
                        || prior.pending_ready.iter().any(|event| event.1 == key))
                {
                    pending_ready.push(Ready(e, key));
                }
                if let Some(old) = previous {
                    let same = |name: &str| {
                        original.and_then(|d| d.get(name)) == current.and_then(|d| d.get(name))
                    };
                    let mut records = prior
                        .runtime_registry
                        .capture_checked(old_world, old)
                        .map_err(io::Error::other)?;
                    records.retain(|name, _| match name.as_str() {
                        "studio.actor-state" => same(logic::NAME) && same("ActorInputs"),
                        "studio.motion-cursor" => {
                            same("MotionMatching") && same("Animator") && same("MotionGraph")
                        }
                        "MotionPlayback" => {
                            same("MotionPlayback")
                                && current.is_some_and(|data| data.contains_key("MotionGraph"))
                        }
                        "studio.player" => {
                            same("AttackSet")
                                && same("SkillSet")
                                && same("Animator")
                                && same("MotionGraph")
                                && same("StateBlends")
                        }
                        "studio.vitals" => same("Attributes"),
                        "studio.rider" => same("CharacterMotor"),
                        "studio.flights" => {
                            same("Delivery")
                                && same("Skill")
                                && same("SkillSet")
                                && same("Attributes")
                        }
                        "studio.afflictions" => same("Attributes"),
                        "studio.corridor" => {
                            same_ground && same("Brain") && same("Pursuit") && same("Perception")
                        }
                        "studio.stagger" => same("Attributes"),
                        "studio.swing" => {
                            same("AttackSet")
                                && same("Skill")
                                && same("SkillSet")
                                && same("CastTiming")
                                && same("Attributes")
                                && same("Brain")
                        }
                        "studio.slot-timers" => same("SkillSet") && same("Attributes"),
                        "studio.engagement" => {
                            same("Perception") && same("Brain") && same("Faction")
                        }
                        "studio.windup" => {
                            same("AttackSet")
                                && same("Skill")
                                && same("SkillSet")
                                && same("Perception")
                                && same("CastTiming")
                                && same("SkillLink")
                                && same("Attributes")
                        }
                        "Tags" => same("Tags") && same("Attributes"),
                        "studio.decision" | "studio.cast" | "AbilityControl" => {
                            same("AttackSet")
                                && same("Brain")
                                && same("SkillSet")
                                && same("Perception")
                                && same("DecisionGraph")
                                && same("Skill")
                                && same("SkillLink")
                        }
                        "studio.cursor" => same("Patrol"),
                        "studio.destination" | "studio.squad" => {
                            same_ground
                                && same("Collider")
                                && same("Collider2D")
                                && same("TopDownController")
                                && same("CharacterMotor")
                                && same("PlatformController2D")
                                && same("CollisionLayers")
                                && same("Motion")
                                && same("Patrol")
                                && same("Brain")
                                && same("Behavior")
                        }
                        _ => current.is_some_and(|d| d.contains_key(name)) && same(name),
                    });
                    prior
                        .runtime_registry
                        .apply(&mut world, e, &records)
                        .map_err(io::Error::other)?;
                    if source.scene.parent_id(key) == parent
                        && same("Motion")
                        && same(xrack_game::scene::TRANSFORM)
                        && parent
                            .is_none_or(|id| source.world_pose(id).ok() == map.world_pose(id).ok())
                        && old_world.get::<Placement>(old) == world.get::<Placement>(e)
                        && source.scene.terrain == map.scene.terrain
                        && pivot(source, key) == pivot(map, key)
                    {
                        SceneSave::transfer_motion(
                            (old_world, &prior.layer, old),
                            (&mut world, &layer, e),
                        )?;
                        if let Some(value) = old_world.get::<LocalTransform>(old) {
                            world
                                .insert(e, *value)
                                .map_err(|_| invalid("Cannot migrate transform"))?;
                        }
                        if world.has::<Velocity>(e)
                            && let Some(v) = old_world.get::<Velocity>(old)
                        {
                            world
                                .insert(e, *v)
                                .map_err(|_| invalid("Cannot migrate velocity"))?;
                        }
                    }
                }
            }
        }
        let (w, h, scale) = dimensions(map);
        let ground = Body::new(
            BodyMode::Fixed,
            Shape::Box(Vector3D::new(w / scale, 1., h / scale)),
        );
        let base = xrack_game::physics::GroundSurface::entity(&mut world);
        world
            .insert(base, ground)
            .map_err(|_| invalid("Invalid map ground"))?;
        let height = if let Some(terrain) = &map.scene.terrain {
            let surface = terrain.collision_shape([w / scale, h / scale])?;
            world
                .insert(
                    base,
                    xrack_game::physics::Colliders(std::sync::Arc::from([surface])),
                )
                .map_err(|_| invalid("Invalid terrain collider"))?;
            0.
        } else {
            -0.5
        };
        world
            .insert(base, LocalTransform::at(0., height, 0.))
            .map_err(|_| invalid("Invalid ground pose"))?;
        let host =
            PhysicsBridge::new(Vector3D::new(0., -9.81, 0.), STEP).map_err(io::Error::other)?;
        let mut app = GameApp::resume_world(
            restore.map(|(time, _)| time).unwrap_or(FixedTime {
                tick: 0,
                delta: STEP,
            }),
            host,
            world,
        )
        .map_err(io::Error::other)?;
        if app.world.resource::<SessionStats>().is_none() {
            app.world.insert_resource(SessionStats::default());
        }
        app.pause(restore.is_some());
        if app.world.query::<Junction>().next().is_some()
            || app.world.query::<Traveler>().next().is_some()
        {
            let roads = LaneGraph::bake(&app.world, 24 * 60 * 50)?;
            app.world.insert_resource(roads);
            app.add_plugin(TransitPlugin).map_err(io::Error::other)?;
        }
        app.add_plugin(ActivityPlugin).map_err(io::Error::other)?;
        platform::install(&mut app, map)?;
        xrack_game::combat::bind_skills(&mut app.world).map_err(|_| {
            invalid("SkillLink requires a unique placement with an independent Skill")
        })?;
        xrack_game::physics::validate_seats(&app.world).map_err(io::Error::other)?;
        app.add_plugin(CombatPlugin).map_err(io::Error::other)?;
        app.add_plugin(Movement).map_err(io::Error::other)?;
        app.add_plugin(xrack_game::effects::FeedbackPlugin)
            .map_err(io::Error::other)?;
        app.add_plugin(BrainPlugin).map_err(io::Error::other)?;
        app.add_plugin(AnimatorPlugin).map_err(io::Error::other)?;
        reg.native.install(&mut app)?;
        // Plugin defaults must not overwrite checkpoint state. Restore before
        // any script observes the new world or a fixed-step system runs.
        if let Some((_, records)) = restore {
            reg.resource_schema().restore(&mut app.world, records)?;
        }
        app.propagate();
        xrack_game::physics::validate_planar_bodies(&app.world).map_err(io::Error::other)?;
        app.add_plugin(xrack_game::physics::AreaPlugin)
            .map_err(io::Error::other)?;
        let time = app.time();
        match_poses(&mut app.world, time).map_err(invalid)?;
        for &key in pivots.keys() {
            let entity = layer
                .entity(key)
                .ok_or_else(|| invalid("Joint body not attached"))?;
            configure_joint(&mut app.world, &layer, entity)?;
        }
        let scene = map.capture_world_components(reg, &app.world, &layer)?;
        sync::validate(&app.world, reg, &layer)?;
        let mut groups = xrack_game::groups::GroupIndex::default();
        groups
            .rebuild(&mut app.world, &scene, &layer)
            .map_err(|error| groups::explain_index_error(&app.world, error))?;
        let mut actors = logic::host::Actors::load(&scene, reg)?;
        #[cfg(not(target_arch = "wasm32"))]
        actors.monitor.configure(plan, &scene, reg)?;
        let frame = app.time().tick;
        if restore.is_none() && actors.listens("ready") {
            let initial: Vec<_> = app
                .world
                .join::<Appearance, Placement>()
                .map(|(e, _, p)| Ready(e, p.id))
                .collect();
            for event in initial {
                app.world.send(event);
            }
        }
        if restore.is_none() {
            scene_cues(&mut app.world, &scene, &layer, frame, true)?;
        }
        trees::refresh_handles(&mut app.world);
        actors.update(&mut app.world, frame, reg, restore.is_none(), &layer)?;
        #[cfg(not(target_arch = "wasm32"))]
        if actors.monitor.hit.is_some() {
            app.pause(true);
        }
        let mut session = Self {
            campaign: None,
            display_alpha: 1.,
            trial: recording::Trial::default(),
            audio: audio::Playback::new(reg.sounds.clone()),
            profile: reg.clone(),
            pending_ready,
            groups,
            boom: None,
            previous_boom: None,
            seat_cameras: BTreeMap::new(),
            transitions: Default::default(),
            transient_marks: Default::default(),
            actors,
            #[cfg(not(target_arch = "wasm32"))]
            preview_dir: None,
            pool: SpawnPool::new(128),
            navigation: None,
            #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
            runtime: FixedRuntime { app },
            #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
            runtime: xrack::engine::GameRuntime::new(app),
            #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
            sample: None,
            layer,
            pivots,
            scene,
            runtime_registry: runtime_registry(reg)?,
            live: false,
            log: Default::default(),
        };
        session.flush_tree_commands()?;
        session.prepare_pursuit()?;
        session.sample_boom();
        Ok(session)
    }
    pub fn spawn(&mut self, prototype: u32) -> io::Result<u32> {
        let source = self
            .position(prototype)
            .ok_or_else(|| invalid("Select a scene object"))?;
        let (w, h, k) = dimensions(&self.scene);
        let n = self.runtime.app.world.query::<Spawned>().count();
        let angle = n as f64 * 2.4;
        let radius = 2. + (n as f64).sqrt() * 0.7;
        let at = [
            ((source[0] + angle.cos() * radius) * k + w / 2.)
                .round()
                .clamp(0., w - 1.) as u32,
            ((source[2] + angle.sin() * radius) * k + h / 2.)
                .round()
                .clamp(0., h - 1.) as u32,
        ];
        if self
            .scene
            .objects
            .iter()
            .any(|o| self.scene.scene.parent_id(o.id) == Some(prototype))
        {
            return self.spawn_tree_at(prototype, at);
        }
        let (key, id) = self.pool.spawn(
            &mut self.runtime.app.world,
            &mut self.layer,
            &mut self.scene,
            &self.profile,
            prototype,
            at,
        )?;
        let point = self
            .scene
            .objects
            .iter()
            .find(|p| p.id == key)
            .ok_or_else(|| invalid("Object not found"))?;
        let basis = self
            .scene
            .transform3d(key)?
            .map_or_else(|| self.scene.point_basis(point), |pose| pose.matrix());
        let pivot = pivot(&self.scene, key);
        if let Err(err) = configure_actor(
            &mut self.runtime.app.world,
            &self.scene,
            id,
            key,
            LocalTransform(basis.then(LocalTransform::at(0., pivot, 0.).0)),
            false,
        )
        .and_then(|_| configure_joint(&mut self.runtime.app.world, &self.layer, id))
        {
            self.pool.retire(
                &mut self.runtime.app.world,
                &mut self.layer,
                &mut self.scene,
                &self.profile,
                key,
            )?;
            return Err(err);
        }
        if self.actors.listens("ready") && self.runtime.app.world.has::<Appearance>(id) {
            self.pending_ready.push(Ready(id, key));
        }
        self.pivots.insert(key, pivot);
        if let Some(s) = self.runtime.app.world.resource_mut::<SessionStats>() {
            s.spawned = s.spawned.saturating_add(1);
        }
        xrack_game::combat::initialize(&mut self.runtime.app.world);
        self.runtime.app.propagate();
        Ok(key)
    }
    pub fn prototype(&self, id: u32) -> Option<u32> {
        self.runtime
            .app
            .world
            .get::<Spawned>(self.entity(id)?)
            .map(|s| s.prototype)
    }

    /// Promote a pooled instance into an independent authoring draft. Use
    /// only the authoring registry. Spawn handles, physics bodies, runtime
    /// counters and transient components must never enter prefab defaults.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn keep_spawn(
        &self,
        draft: &WorldMap,
        id: u32,
        prefab: Option<String>,
    ) -> io::Result<(WorldMap, u32)> {
        let profile = &self.profile;
        let Some(prototype) = self.prototype(id) else {
            return Err(invalid("Select a spawned copy"));
        };
        if !self.runtime.app.paused() || self.preview_dir.is_some() {
            return Err(invalid("Pause normal simulation before keeping an object"));
        }
        let original = draft
            .objects
            .iter()
            .find(|p| p.id == prototype)
            .ok_or_else(|| invalid("Prototype is not in the draft"))?;
        let entity = self
            .entity(id)
            .ok_or_else(|| invalid("Missing runtime object"))?;
        let mut data = profile
            .capture_checked(&self.runtime.app.world, entity)
            .map_err(io::Error::other)?;
        let [x, _, z] = self
            .position(id)
            .ok_or_else(|| invalid("Missing world position"))?;
        let (width, height, scale) = dimensions(draft);
        let at = [
            (x * scale + width / 2.).round(),
            (z * scale + height / 2.).round(),
        ];
        if !(0.0..width).contains(&at[0]) || !(0.0..height).contains(&at[1]) {
            return Err(invalid("Move the object inside the scene first"));
        }
        if self.scene.scene.parent_id(id).is_some() {
            return Err(invalid("Keep the root of the spawned hierarchy"));
        }
        if self
            .scene
            .objects
            .iter()
            .any(|o| self.scene.scene.parent_id(o.id) == Some(id))
        {
            return self.keep_tree(draft, id, prototype, at.map(|v| v as u32), prefab);
        }
        let mut next = draft.clone();
        let key = next.place(&original.kind, at.map(|v| v as u32))?;
        for (name, fields) in &mut data {
            let inspected = profile
                .inspect_fields(name, Some(fields), None)
                .map_err(io::Error::other)?;
            for (path, property, value) in inspected.iter() {
                if property.kind != xrack_ecs::FieldKind::Entity || value == "0" {
                    continue;
                }
                let target = value.parse::<u32>().map_err(io::Error::other)?;
                if target == id {
                    fields.insert(path.to_string(), key.to_string());
                } else if !draft.objects.iter().any(|o| o.id == target) {
                    return Err(invalid("Object still references a runtime-only entity"));
                }
            }
        }
        next.set_components(key, data)?;
        next.validate_references(profile)?;
        if let Some(name) = prefab {
            next.capture_registered(name, &[key], profile)?;
        }
        Ok((next, key))
    }
    /// Resolve simultaneous prompts by stable authored identity.
    pub fn pending_choice(&self) -> Option<(u32, u32, &str, &str, &str)> {
        self.runtime
            .app
            .world
            .join::<Sequence, Placement>()
            .filter_map(|(_, track, p)| {
                let (text, yes, no) = track.choice()?;
                Some((p.id, track.cursor, text, yes, no))
            })
            .min_by_key(|item| item.0)
    }
    /// Blocking choices take priority over timed lines. Both use persistent
    /// placement IDs so host and player make the same selection on a tie.
    pub fn current_dialogue(&self) -> Option<(u32, u32, &str, &str, &str)> {
        self.pending_choice().or_else(|| {
            self.runtime
                .app
                .world
                .join::<Sequence, Placement>()
                .filter_map(|(_, track, p)| Some((p.id, track.cursor, track.dialogue()?, "", "")))
                .min_by_key(|item| item.0)
        })
    }
    pub fn choose_dialogue(&mut self, id: u32, beat: u32, accept: bool) -> io::Result<()> {
        if self.pending_choice().map(|c| (c.0, c.1)) != Some((id, beat)) {
            return Err(invalid("Dialogue changed"));
        }
        let entity = self
            .entity(id)
            .ok_or_else(|| invalid("Missing dialogue actor"))?;
        self.runtime
            .app
            .world
            .get_mut::<Sequence>(entity)
            .ok_or_else(|| invalid("Dialogue actor removed"))?
            .choose(beat, accept)
            .map_err(invalid)?;
        self.trial.order(recording::Order::Choice {
            actor: id,
            beat,
            accept,
        });
        Ok(())
    }
    pub fn retire(&mut self, id: u32) -> io::Result<u32> {
        let owner = self
            .entity(id)
            .and_then(|e| self.runtime.app.world.get::<trees::Ownership>(e))
            .map(|link| link.owner);
        let prototype = self.retire_placement(id)?;
        if let Some(owner) = owner.and_then(|id| self.entity(id))
            && let Some(spawner) = self.runtime.app.world.get_mut::<TreeSpawner>(owner)
        {
            spawner.forget(id);
        }
        Ok(prototype)
    }
    fn retire_placement(&mut self, id: u32) -> io::Result<u32> {
        // Avoid leaving orphaned ownership links in saves. Children can be retired first.
        if self
            .runtime
            .app
            .world
            .query::<trees::Ownership>()
            .next()
            .is_some()
        {
            let keys = self.scene.subtree_ids(id)?;
            if self
                .runtime
                .app
                .world
                .query::<trees::Ownership>()
                .any(|(_, o)| keys.contains(&o.owner))
            {
                return Err(invalid("Recycle summoned trees before their owner"));
            }
        }
        if self.scene.scene.parent_id(id).is_some() {
            return Err(invalid("Recycle the root of the spawned hierarchy"));
        }
        if self
            .scene
            .objects
            .iter()
            .any(|o| self.scene.scene.parent_id(o.id) == Some(id))
        {
            return self.discard_tree(id);
        }
        let prototype = self
            .layer
            .entity(id)
            .and_then(|e| self.runtime.app.world.get::<Spawned>(e))
            .ok_or_else(|| invalid("Select a runtime object"))?
            .prototype;
        self.pool.retire(
            &mut self.runtime.app.world,
            &mut self.layer,
            &mut self.scene,
            &self.profile,
            id,
        )?;
        self.pending_ready.retain(|event| event.1 != id);
        self.pivots.remove(&id);
        #[cfg(not(target_arch = "wasm32"))]
        self.actors.monitor.forget(id);
        self.actors.outputs.remove(&id);
        self.transient_marks.remove(&id);
        if let Some(s) = self.runtime.app.world.resource_mut::<SessionStats>() {
            s.retired = s.retired.saturating_add(1);
        }
        Ok(prototype)
    }
    fn bake_navigation(&self, pursuit: bool) -> Result<SquadNavigation, &'static str> {
        let (w, h, scale) = dimensions(&self.scene);
        let bounds = [w / scale, h / scale];
        let terrain = self.scene.scene.terrain.as_ref();
        let passable = |[x, z]: [f64; 2]| {
            terrain.is_none_or(|t| {
                let [nx, nz] = t.size().map(|a| a as f64 * t.spacing());
                t.surface([x * scale * nx / w, z * scale * nz / h])
                    .passable()
            })
        };
        // Formation slots retain their own grid and obstacle membership.
        // Only the pursuing controller needs exact terrain cell boundaries.
        match terrain.map(|t| t.size()) {
            Some(size) if pursuit && size[0].saturating_mul(size[1]) <= 10_000 => {
                SquadNavigation::bake_cells(bounds, size, passable)
            }
            _ => SquadNavigation::bake(bounds, passable),
        }
    }
    fn navigation(&mut self) -> Result<(), &'static str> {
        if self.navigation.is_none() {
            self.navigation = Some(self.bake_navigation(false)?);
        }
        Ok(())
    }
    fn prepare_pursuit(&mut self) -> io::Result<()> {
        if self.runtime.app.world.resource::<PursuitMesh>().is_none()
            && self
                .runtime
                .app
                .world
                .query::<Pursuit>()
                .any(|(_, p)| p.enabled)
        {
            let nav = self.bake_navigation(true).map_err(invalid)?;
            self.runtime
                .app
                .world
                .insert_resource(PursuitMesh::new(nav));
            xrack_game::pursuit::refresh(&mut self.runtime.app.world);
        }
        Ok(())
    }
    pub fn step(&mut self) -> Result<(), xrack_game::GameError> {
        self.display_alpha = 1.;
        use xrack_game::{animation::AnimationEvent, brain::RuleChanged, combat::CombatEvent};
        if let Err(error) = self.before_actions() {
            self.take_control();
            self.pause(true);
            return Err(xrack_game::GameError::Host(error.to_string()));
        }
        Destination::advance(&self.scene, &mut self.runtime.app.world);
        let slides = controls::walk(&self.scene, &mut self.runtime.app.world);
        self.prepare_pursuit()
            .map_err(|e| xrack_game::GameError::Host(e.to_string()))?;
        if self.runtime.app.world.query::<SquadGoal>().next().is_some() {
            self.navigation()
                .map_err(|s| xrack_game::GameError::Host(s.into()))?;
            if let Some(nav) = &mut self.navigation {
                nav.step(&mut self.runtime.app.world, STEP.as_secs_f64())
                    .map_err(|s| xrack_game::GameError::Host(s.into()))?;
            }
        }
        #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
        self.runtime.app.step()?;
        #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
        {
            self.sample = Some(self.runtime.step()?);
        }
        let time = self.runtime.app.time();
        let frame = time.tick;
        let world = &mut self.runtime.app.world;
        self.groups
            .dispatch(world, &self.scene, &self.layer)
            .map_err(|e| xrack_game::GameError::Host(e.to_string()))?;
        for slide in slides {
            world.send(slide);
        }
        match_poses(world, time).map_err(|e| xrack_game::GameError::Host(e.into()))?;
        scene_cues(world, &self.scene, &self.layer, frame, false)
            .map_err(|e| xrack_game::GameError::Host(e.to_string()))?;
        for event in self.pending_ready.drain(..) {
            if world.contains(event.0) {
                world.send(event);
            }
        }
        let per_second = 1000 / STEP.as_millis() as u64;
        if self.actors.listens("second") && frame.is_multiple_of(per_second) {
            let ids: Vec<_> = world.query::<Appearance>().map(|(e, _)| e).collect();
            for id in ids {
                world.send(Second(id, (frame / per_second) as i64));
            }
        }
        self.audio
            .step(&mut self.runtime.app.world, frame)
            .map_err(|e| xrack_game::GameError::Host(e.to_string()))?;
        self.actors
            .update(
                &mut self.runtime.app.world,
                frame,
                &self.runtime_registry,
                true,
                &self.layer,
            )
            .map_err(|e| xrack_game::GameError::Host(e.to_string()))?;
        self.flush_tree_commands()
            .map_err(|e| xrack_game::GameError::Host(e.to_string()))?;
        let events = self.runtime.app.world.current_events::<CombatEvent>();
        let casts = self
            .runtime
            .app
            .world
            .current_events::<xrack_game::combat::SkillActivation>()
            .len() as u64;
        let deaths = events
            .iter()
            .filter(|e| matches!(e, CombatEvent::Defeated { .. }))
            .count() as u64;
        if let Some(stats) = self.runtime.app.world.resource_mut::<SessionStats>() {
            stats.casts = stats.casts.saturating_add(casts);
            stats.defeats = stats.defeats.saturating_add(deaths);
        }
        let world = &self.runtime.app.world;
        let key = |id| world.get::<Placement>(id).map_or(0, |p| p.id);
        let tick = self.runtime.app.time().tick;
        let mut record = |text: String| {
            self.log.push_front(format!("{tick}  {text}"));
            self.log.truncate(12);
        };
        for e in world.current_events::<Started>() {
            record(format!(
                "#{} Timeline {}  {:?}",
                key(e.actor),
                e.beat + 1,
                e.cue
            ));
        }
        for e in world.current_events::<RuleChanged>() {
            record(format!(
                "#{}  Rule {}",
                key(e.entity),
                e.to.map_or("—".into(), |i| (i + 1).to_string())
            ));
        }
        for event in world.current_events::<AnimationEvent>() {
            match *event {
                AnimationEvent::Changed { entity, to, .. } => {
                    record(format!("#{}  → {to:?}", key(entity)))
                }
                AnimationEvent::Cue { entity, state } => {
                    record(format!("#{}  {state:?} Marker", key(entity)))
                }
                AnimationEvent::Step(entity) => record(format!("#{}  Footstep", key(entity))),
            }
        }
        for event in world.current_events::<CombatEvent>() {
            match *event {
                CombatEvent::Cast {
                    source,
                    target,
                    kind,
                    amount,
                    absorbed,
                } => record(format!(
                    "#{} → #{}  {kind:?} {amount}  Absorb {absorbed}",
                    key(source),
                    key(target)
                )),
                CombatEvent::Launched {
                    source,
                    target,
                    slot,
                } => record(format!(
                    "#{} → #{}  Projectile {slot}",
                    key(source),
                    key(target)
                )),
                CombatEvent::Defeated { target, .. } => record(format!("#{}  Fallen", key(target))),
                CombatEvent::Rejected { source, reason } => {
                    record(format!("#{}  {reason:?}", key(source)))
                }
            }
        }
        self.sample_boom();
        if let Err(error) = self.after_actions() {
            self.cancel_recording();
            self.take_control();
            self.pause(true);
            return Err(xrack_game::GameError::Host(error.to_string()));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.actors.monitor.hit.is_some() {
            self.pause_after_step();
        }
        Ok(())
    }
    pub fn direct(
        &mut self,
        map: &WorldMap,
        view: Option<xrack_game::view::OrbitRig>,
        [px, py]: [f64; 2],
    ) -> io::Result<()> {
        self.direct_actor(map, view, [px, py], None)
    }
    pub fn direct_actor(
        &mut self,
        map: &WorldMap,
        view: Option<xrack_game::view::OrbitRig>,
        [px, py]: [f64; 2],
        actor: Option<u32>,
    ) -> io::Result<()> {
        let target = if let Some(rig) = view {
            crate::scenery::pick_view_ground(map, rig, [px, py])?
        } else {
            [(px - 360.) / 20., (py - 240.) / 20.]
        };
        self.direct_ground(map, target, actor)
    }
    pub fn direct_ground(
        &mut self,
        map: &WorldMap,
        target: [f64; 2],
        actor: Option<u32>,
    ) -> io::Result<()> {
        let e = self.ground_actor(map, target, actor)?;
        self.order_ground(e, target)
    }
    fn ground_actor(
        &self,
        map: &WorldMap,
        target: [f64; 2],
        actor: Option<u32>,
    ) -> io::Result<xrack_ecs::Entity> {
        let (w, h, scale) = dimensions(map);
        if !target.iter().all(|v| v.is_finite())
            || target[0].abs() > w / (2. * scale)
            || target[1].abs() > h / (2. * scale)
        {
            return Err(invalid("Target outside map"));
        }
        let e = map
            .objects
            .iter()
            .filter(|o| {
                actor.map_or_else(|| o.kind == "spawn", |key| key == o.id)
                    && map.scene.parent_id(o.id).is_none()
            })
            .filter_map(|o| self.layer.entity(o.id))
            .find(|&id| {
                !self
                    .runtime
                    .app
                    .world
                    .get::<Motion>(id)
                    .is_some_and(|m| m.gravity)
            })
            .ok_or_else(|| invalid("Requires a root with gravity off spawn"))?;
        Ok(e)
    }
    fn order_ground(&mut self, e: xrack_ecs::Entity, target: [f64; 2]) -> io::Result<()> {
        if self.runtime.app.world.has::<xrack_game::physics::Rider>(e) {
            return Err(invalid("Dismount before issuing a movement command"));
        }
        if self
            .runtime
            .app
            .world
            .get::<Vitals>(e)
            .is_some_and(|v| !v.alive())
        {
            return Err(invalid("Actor is down"));
        }
        let prototype = self
            .runtime
            .app
            .world
            .get::<Placement>(e)
            .ok_or_else(|| invalid("Missing scene ID"))?
            .id;
        if self
            .runtime
            .app
            .world
            .has::<xrack_game::platform::PlatformController2D>(e)
        {
            xrack_game::platform::PlatformStage::order(&mut self.runtime.app.world, e, target)?;
            self.trial.order(recording::Order::Move {
                actor: prototype,
                point: target.map(f64::to_bits),
            });
            return Ok(());
        }
        let mut members = vec![e];
        members.extend(
            self.runtime
                .app
                .world
                .ordered::<Spawned>()
                .filter_map(|(id, spawn)| {
                    (spawn.prototype == prototype
                        && self
                            .runtime
                            .app
                            .world
                            .get::<Vitals>(id)
                            .is_none_or(Vitals::alive))
                    .then_some(id)
                }),
        );
        if members.len() > 1 {
            self.navigation().map_err(invalid)?;
            self.navigation
                .as_mut()
                .ok_or_else(|| invalid("Navigation initialization failed"))?
                .order(&mut self.runtime.app.world, &members, target)
                .map_err(invalid)?;
        } else {
            let route = Destination::plan(&self.scene, &self.runtime.app.world, e, target)?;
            self.runtime.app.world.remove::<SquadGoal>(e);
            self.runtime
                .app
                .world
                .insert(e, route)
                .map_err(|_| invalid("Cannot set destination"))?;
        }
        for &id in &members {
            if members.len() > 1 {
                self.runtime.app.world.remove::<Destination>(id);
            }
            if let Some(m) = self.runtime.app.world.get_mut::<Motion>(id) {
                m.speed = 0;
            }
            self.runtime.app.world.remove::<Cursor>(id);
            self.runtime.app.world.remove::<Behavior>(id);
            self.runtime
                .app
                .world
                .remove::<xrack_game::graph::DecisionGraph>(id);
            self.runtime.app.world.remove::<Brain>(id);
        }
        self.trial.order(recording::Order::Move {
            actor: prototype,
            point: target.map(f64::to_bits),
        });
        Ok(())
    }
    pub fn entity(&self, id: u32) -> Option<xrack_ecs::Entity> {
        self.layer.entity(id)
    }
    pub fn hero(&self) -> Option<xrack_ecs::Entity> {
        self.scene
            .objects
            .iter()
            .find(|o| o.kind == "spawn")
            .and_then(|p| self.entity(p.id))
    }
    /// Seat and input commands use authored placement IDs, including after load.
    pub fn board_actor(
        &mut self,
        actor: u32,
        vehicle: u32,
        seat: u32,
        reach: f64,
    ) -> io::Result<()> {
        let e = self
            .entity(actor)
            .ok_or_else(|| invalid("Missing passenger"))?;
        let car = self
            .entity(vehicle)
            .ok_or_else(|| invalid("Missing vehicle"))?;
        let app = &mut self.runtime.app;
        app.host
            .board(&mut app.world, e, car, seat, reach)
            .map_err(io::Error::other)?;
        app.world.remove::<Destination>(e);
        app.world.remove::<SquadGoal>(e);
        app.world.remove::<CastOrder>(e);
        Ok(())
    }
    pub fn drive_actor(
        &mut self,
        actor: u32,
        throttle: f64,
        steering: f64,
        brake: f64,
    ) -> io::Result<()> {
        let id = self
            .entity(actor)
            .ok_or_else(|| invalid("Missing driver"))?;
        PhysicsBridge::drive(&mut self.runtime.app.world, id, throttle, steering, brake)
            .map_err(io::Error::other)
    }
    pub fn dismount_actor(&mut self, actor: u32) -> io::Result<()> {
        let id = self
            .entity(actor)
            .ok_or_else(|| invalid("Missing passenger"))?;
        let app = &mut self.runtime.app;
        app.host
            .dismount(&mut app.world, id)
            .map_err(io::Error::other)
    }
    pub fn cast(&mut self) -> io::Result<()> {
        self.cast_actor(None)
    }
    /// Queue a zero-based slot on a specific target. Recording stores the
    /// placement IDs so that playback never depends on ECS allocation order.
    pub fn cast_slot(&mut self, actor: u32, slot: u32, target: u32) -> io::Result<()> {
        let source = self
            .entity(actor)
            .ok_or_else(|| invalid("Missing caster"))?;
        let to = self
            .entity(target)
            .ok_or_else(|| invalid("Missing cast target"))?;
        let world = &mut self.runtime.app.world;
        if !xrack_game::melee::combo_open(world, source, slot, target) {
            xrack_game::combat::check_slot(world, source, to, slot).map_err(|reason| {
                io::Error::other(format!("Cannot cast slot {slot}: {reason:?}"))
            })?;
        }
        if world.has::<CastOrder>(source) {
            return Err(invalid("Commands pending"));
        }
        world
            .get_mut::<AbilityControl>(source)
            .ok_or_else(|| invalid("Missing AbilityControl"))?
            .request(slot, EntityRef::new(target))
            .map_err(|_| invalid("Commands pending"))?;
        self.trial.order(recording::Order::Slot {
            actor,
            slot,
            target,
        });
        Ok(())
    }
    pub fn cast_actor(&mut self, actor: Option<u32>) -> io::Result<()> {
        let id = actor
            .map_or_else(|| self.hero(), |key| self.entity(key))
            .ok_or_else(|| invalid("Missing caster"))?;
        let skill = xrack_game::combat::equipped_skill(&self.runtime.app.world, id)
            .map_err(|_| invalid("Attach a valid Skill to the spawn point"))?;
        let target = if skill.target.id().is_some() {
            self.layer
                .resolve(&self.runtime.app.world, skill.target)
                .ok_or_else(|| invalid("Target not found"))?
        } else {
            id
        };
        xrack_game::combat::check(&self.runtime.app.world, id, target, &skill).map_err(
            |reason| {
                use xrack_game::{combat::Rejected, gameplay::CastError};
                invalid(match reason {
                    Rejected::Busy => "Cast already in progress",
                    Rejected::Defeated => "Caster or target is down",
                    Rejected::OutOfRange => "Target outside cast range. Move closer",
                    Rejected::Gate(CastError::CoolingDown) => "Skill on cooldown",
                    Rejected::Gate(CastError::InsufficientMana) => "Low mana",
                    _ => "Cannot cast. Check target and base attributes",
                })
            },
        )?;
        if self.runtime.app.world.has::<CastOrder>(id)
            || self
                .runtime
                .app
                .world
                .get::<AbilityControl>(id)
                .is_some_and(|c| c.pending)
        {
            return Err(invalid("Commands pending"));
        }
        self.runtime
            .app
            .world
            .insert(
                id,
                CastOrder {
                    target: skill.target,
                },
            )
            .map_err(|_| invalid("Invalid actor"))?;
        if let Some(p) = self.runtime.app.world.get::<Placement>(id) {
            self.trial.order(recording::Order::Cast { actor: p.id });
        }
        Ok(())
    }
    /// Replace authored logic only. Preserve transient commands, combat,
    /// animation cursors, body bindings, current tick and the live roster.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reload_logic(&mut self, source: &WorldMap, next: &WorldMap) -> io::Result<()> {
        self.reload_watching(source, next, self.actors.monitor.plan.clone())
    }
    /// Validate a new graph and its breakpoint plan on detached actor
    /// instances before the live ECS accepts any replacement records.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reload_watching(
        &mut self,
        source: &WorldMap,
        next: &WorldMap,
        plan: Plan,
    ) -> io::Result<()> {
        let reg = &self.profile;
        const KEYS: &[&str] = &[
            logic::NAME,
            "Skill",
            "Brain",
            "DecisionGraph",
            "Animator",
            "MotionGraph",
            "BlendSpace",
            "StateBlends",
            "ControlRig",
            "StatSheet",
            "EffectChain",
            "Behavior",
            "Attributes",
        ];
        let mut baseline = next.clone();
        let mut live = self.scene.clone();
        let mut updates = Vec::new();
        for object in &source.objects {
            let id = object.id;
            let old = source.scene.components(id).cloned().unwrap_or_default();
            let mut candidate = next.scene.components(id).cloned().unwrap_or_default();
            let mut current = live.scene.components(id).cloned().unwrap_or_default();
            let mut patch = xrack_ecs::ComponentData::new();
            let actor = self
                .entity(id)
                .ok_or_else(|| invalid("Missing live entity"))?;
            for &name in KEYS {
                if candidate.get(name) == old.get(name) {
                    continue;
                }
                let (Some(record), Some(prior)) = (candidate.get(name).cloned(), old.get(name))
                else {
                    return Err(invalid(
                        "Reload after stopping play to add or remove components",
                    ));
                };
                reg.inspect_live(&self.runtime.app.world, actor, name)
                    .map_err(io::Error::other)?;
                current.insert(name.to_owned(), record.clone());
                patch.insert(name.to_owned(), record);
                candidate.insert(name.to_owned(), prior.clone());
            }
            if !patch.is_empty() {
                live.set_components(id, current)?;
                baseline.set_components(id, candidate)?;
                super::nodes::validate(&live, id, "DecisionGraph")?;
                super::nodes::validate(&live, id, "MotionGraph")?;
                updates.push((actor, patch));
            }
        }
        if &baseline != source {
            return Err(invalid("Hierarchy, Model or map changed. Stop play first"));
        }
        // A runtime copy has a placement absent from the authoring map.
        // Stage its shared source in the same batch as the prototype, while
        // preserving the runtime identity and all unrelated components.
        for (entity, spawn, placement) in self.runtime.app.world.join::<Spawned, Placement>() {
            let script = |map: &WorldMap| {
                map.scene
                    .components(spawn.prototype)
                    .and_then(|c| c.get(logic::NAME))
                    .cloned()
            };
            let (Some(old), Some(new)) = (script(source), script(next)) else {
                continue;
            };
            if old == new
                || old.get("shared").is_none_or(String::is_empty)
                || old.get("shared") != new.get("shared")
            {
                continue;
            }
            let Some(mut current) = live.scene.components(placement.id).cloned() else {
                continue;
            };
            let Some(copy) = current.get_mut(logic::NAME) else {
                continue;
            };
            if copy.get("shared") != old.get("shared") {
                continue;
            }
            let text = new
                .get("source")
                .ok_or_else(|| invalid("Missing shared actor source"))?;
            copy.insert("source".into(), text.clone());
            updates.push((
                entity,
                BTreeMap::from([(logic::NAME.to_owned(), copy.clone())]),
            ));
            live.set_components(placement.id, current)?;
        }
        live.validate_references(reg)?;
        let mut actors = logic::host::Actors::load(&live, reg)?;
        actors.monitor.configure(plan, &live, reg)?;
        let mut storage = actors.reload(
            &self.runtime.app.world,
            self.runtime.app.time().tick,
            reg,
            &live,
            &self.layer,
        )?;
        self.runtime_registry
            .apply_batch(
                &mut self.runtime.app.world,
                updates.iter().map(|(id, data)| (*id, data)),
            )
            .map_err(io::Error::other)?;
        storage.apply(&mut self.runtime.app.world);
        actors.apply_motion(&mut self.runtime.app.world);
        self.actors = actors;
        self.scene = live;
        Ok(())
    }
    pub fn inspect(&self, id: u32, name: &str) -> Option<xrack_ecs::Inspection> {
        self.runtime_registry
            .inspect_live(&self.runtime.app.world, self.layer.entity(id)?, name)
            .ok()
    }
    pub fn editable(&self, id: u32, name: &str, path: &str) -> bool {
        let Some(entity) = self.layer.entity(id) else {
            return false;
        };
        match name {
            "NetworkSync"
            | "Groups"
            | "MotionPlayback"
            | "TreeSpawner"
            | "ActorInputs"
            | "MotionSource"
            | xrack_game::scene::TRANSFORM
            | logic::NAME
            | "Retarget"
            | "ClipEdits"
            | "RootMotion"
            | "MotionMatching"
            | "Collider"
            | "InputActions"
            | "TopDownController"
            | "JointLink"
            | "RigidBody2D"
            | "Joint2D"
            | "DecisionGraph"
            | "MotionGraph"
            | "StateBlends" => false,
            "Brain" if self.runtime.app.world.has::<Destination>(entity) => false,
            "Attributes" if matches!(path, "health" | "mana") => false,
            "Motion" => {
                path == "speed"
                    && !self.runtime.app.world.has::<Cursor>(entity)
                    && !self.runtime.app.world.has::<Behavior>(entity)
                    && !self.runtime.app.world.has::<Brain>(entity)
                    && !self.runtime.app.world.has::<TopDownController>(entity)
                    && !self.runtime.app.world.has::<Destination>(entity)
                    && !self.runtime.app.world.has::<SquadGoal>(entity)
                    && !self
                        .runtime
                        .app
                        .world
                        .get::<Motion>(entity)
                        .is_some_and(|m| m.gravity)
            }
            "Patrol" => self.runtime.app.world.has::<Cursor>(entity),
            _ => true,
        }
    }
    pub fn world_pose(&self, id: u32) -> Option<xrack_runtime::scene3d::Transform3D> {
        let pose = self
            .runtime
            .app
            .world
            .get::<GlobalTransform>(self.layer.entity(id)?)?
            .current;
        Some(pose.then(LocalTransform::at(0., -*self.pivots.get(&id)?, 0.).0))
    }

    pub fn position(&self, id: u32) -> Option<[f64; 3]> {
        let p = self.world_pose(id)?.origin();
        Some([p.x, p.y, p.z])
    }
}

// Runtime joint handles belong to this world. Keep only the reflected stable
// target in the scene and rebuild after every body has been configured.
fn joint_target(
    world: &World,
    layer: &ObjectLayer,
    entity: xrack_ecs::Entity,
) -> io::Result<Option<(xrack_ecs::Entity, bool)>> {
    let Some(link) = world.get::<JointLink>(entity) else {
        return Ok(None);
    };
    let Some(key) = link.target.id() else {
        return Ok(None);
    };
    let target = layer
        .entity(key)
        .ok_or_else(|| invalid("Joint target not found"))?;
    if entity == target {
        return Err(invalid("Cannot join a body to itself"));
    }
    let (Some(a), Some(b)) = (world.get::<Body>(entity), world.get::<Body>(target)) else {
        return Err(invalid("Both joint bodies require colliders"));
    };
    if !matches!(a.mode, BodyMode::Dynamic { .. }) && !matches!(b.mode, BodyMode::Dynamic { .. }) {
        return Err(invalid("Enable gravity on at least one joint body"));
    }
    let spherical = link.spherical;
    Ok(Some((target, spherical)))
}
pub fn validate_bodies(map: &WorldMap, reg: &Registry) -> io::Result<()> {
    let (mut world, layer) = map.instantiate_world(reg)?;
    let poses = map.scene_matrices(|id| pivot(map, id))?;
    for obj in &map.objects {
        let e = layer
            .entity(obj.id)
            .ok_or_else(|| invalid("Collider not found"))?;
        configure_actor(&mut world, map, e, obj.id, poses.local(obj.id)?, false)?;
    }
    for (e, _) in world.query::<JointLink>() {
        joint_target(&world, &layer, e)?;
    }
    xrack_game::physics::validate_planar_bodies(&world).map_err(io::Error::other)?;
    Ok(())
}
fn configure_joint(
    world: &mut World,
    layer: &ObjectLayer,
    entity: xrack_ecs::Entity,
) -> io::Result<()> {
    let Some((target, spherical)) = joint_target(world, layer, entity)? else {
        return Ok(());
    };
    let anchor = world
        .get::<GlobalTransform>(target)
        .ok_or_else(|| invalid("Joint target has no world transform"))?
        .current
        .origin();
    let [x, y, z] = world
        .get::<JointLink>(entity)
        .ok_or_else(|| invalid("Joint removed"))?
        .anchor([anchor.x, anchor.y, anchor.z]);
    let anchor = xrack_runtime::scene3d::Point3D::new(x, y, z);
    world
        .insert(
            entity,
            xrack_game::physics::Joint {
                first: entity,
                second: target,
                anchor,
                spherical,
            },
        )
        .map_err(|_| invalid("Joint creation failed"))?;
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub tick: u64,
    pub id: u32,
    pub event: xrack_game::animation::MotionTransition,
}

impl Session {
    pub fn transition(&self, id: u32, cursor: Option<u64>) -> Option<Entry> {
        self.transitions
            .iter()
            .rev()
            .find(|row| {
                row.id == id
                    && cursor.is_none_or(|n| n == row.tick)
                    && self.entity(id) == Some(row.event.entity)
            })
            .copied()
    }
}
