//! The editor owns only authoring data. Each preview has its own ECS and physics world.
use super::{dimensions, invalid};
use std::path::Path;
use std::{collections::BTreeMap, io, time::Duration};
use xrack_ecs::Optional;
use xrack_ecs::Resource;
use xrack_ecs::{
    AssetRef, Component, EditError, Fields, Read, Reflect, Registry, Schedule, System, World, Write,
};
use xrack_ecs::{EntityRef, FieldEdit};
use xrack_game::activity::{ActivityPlugin, Facts, Sequence, Started};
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
    animation::{Animator, AnimatorPlugin, Player},
    brain::{Brain, BrainPlugin, CastOrder, Decision},
    combat::{Attributes, CombatPlugin, Skill, Vitals},
};
use xrack_runtime::scene3d::Vector3D;

use xrack_game::squad::{SquadGoal, SquadNavigation};
use xrack_game::{
    physics::{CharacterMotor, Vehicle},
    transit::{Junction, LaneGraph, TransitPlugin, Traveler},
};
const STEP: Duration = Duration::from_millis(20);
const NAME: &str = "Motion";

#[derive(Component, Reflect, Default, Clone, Copy)]
struct Motion {
    #[inspect(label="速度",min=-8,max=8)]
    speed: i32,
    #[inspect(label = "高度", min = 0, max = 10)]
    height: i32,
    #[inspect(label = "重力")]
    gravity: bool,
}
#[derive(Component, Reflect, Clone, Copy)]
pub struct Appearance {
    #[inspect(label="角度 °",min=-360,max=360,step=15)]
    pub yaw: i32,
    #[inspect(label = "缩放 %", min = 25, max = 300, step = 25)]
    pub scale: i32,
    #[inspect(label="自转 °/s",min=-180,max=180,step=15)]
    pub spin: i32,
    #[inspect(label="俯仰 °",min=-180,max=180,step=15)]
    pub pitch: i32,
    #[inspect(label="翻滚 °",min=-180,max=180,step=15)]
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
    #[inspect(name = "sphere", label = "球形")]
    Sphere,
    #[inspect(name = "box", label = "方盒")]
    Box,
}
#[derive(Component, Reflect, Clone, Copy)]
pub struct Collider {
    #[inspect(label = "形状")]
    pub shape: Geometry,
    #[inspect(label = "半径 cm", min = 10, max = 400, step = 10)]
    pub radius: i32,
    #[inspect(label = "回弹 %", min = 0, max = 100, step = 10)]
    pub bounce: i32,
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
}
fn upgrade_collider(fields: &mut Fields) -> Result<(), EditError> {
    if let Some(old) = fields.remove("sphere") {
        if fields.contains_key("shape") {
            return Err(EditError::InvalidValue);
        }
        fields.insert(
            "shape".into(),
            match old.as_str() {
                "true" => "sphere",
                "false" => "box",
                _ => return Err(EditError::InvalidValue),
            }
            .into(),
        );
    }
    Ok(())
}
#[derive(Component, Reflect, Clone)]
pub struct Visual {
    #[inspect(label = "模型")]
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
    #[inspect(name = "loop", label = "循环")]
    Loop,
    #[inspect(name = "ping-pong", label = "往返")]
    PingPong,
    #[inspect(name = "once", label = "单程")]
    Once,
}
#[derive(Clone, Copy, Reflect, Default)]
pub struct Waypoint {
    #[inspect(label="X",min=-36,max=36)]
    pub x: i32,
    #[inspect(label="Z",min=-24,max=24)]
    pub z: i32,
    #[inspect(label = "停留帧", max = 500, step = 5)]
    wait: u32,
}
#[derive(Clone, Component, Reflect)]
pub struct Patrol {
    #[inspect(label = "模式")]
    mode: RouteMode,
    #[inspect(label = "速度", min = 1, max = 12)]
    speed: u32,
    #[inspect(label = "路径点")]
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
        *pose = LocalTransform::at(p.x + dx * fraction, p.y, p.z + dz * fraction);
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
pub fn registry() -> io::Result<Registry> {
    let mut r = Registry::default();
    r.register::<xrack_game::rules::flow::Script>("Script")
        .map_err(io::Error::other)?;
    r.register::<Sequence>("Sequence")
        .map_err(io::Error::other)?;
    r.register::<Junction>("Junction")
        .map_err(io::Error::other)?;
    r.register::<Traveler>("Traveler")
        .map_err(io::Error::other)?;
    r.register::<CharacterMotor>("CharacterMotor")
        .map_err(io::Error::other)?;
    r.register::<Vehicle>("Vehicle").map_err(io::Error::other)?;
    r.register::<Motion>(NAME).map_err(io::Error::other)?;
    r.register::<Appearance>("Appearance")
        .map_err(io::Error::other)?;
    r.register_versioned::<Collider>("Collider", &[upgrade_collider])
        .map_err(io::Error::other)?;
    r.register::<Patrol>("Patrol").map_err(io::Error::other)?;
    r.register::<Visual>("Visual").map_err(io::Error::other)?;
    r.register::<Behavior>("Behavior")
        .map_err(io::Error::other)?;
    r.register::<Attributes>("Attributes")
        .map_err(io::Error::other)?;
    r.register::<Skill>("Skill").map_err(io::Error::other)?;
    r.register::<Brain>("Brain").map_err(io::Error::other)?;
    r.register::<Animator>("Animator")
        .map_err(io::Error::other)?;
    r.require("Skill", "Attributes").map_err(io::Error::other)?;
    r.require("Script", "Appearance")
        .map_err(io::Error::other)?;
    r.require("Brain", "Skill").map_err(io::Error::other)?;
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
    r.require("MotionGraph", "Animator")
        .map_err(io::Error::other)?;
    r.require("Behavior", "Motion").map_err(io::Error::other)?;
    Ok(r)
}
fn runtime_registry(reg: &Registry) -> io::Result<Registry> {
    let mut r = reg.clone();
    r.register::<xrack_game::rules::flow::State>("studio.script")
        .map_err(io::Error::other)?;
    r.register::<SquadGoal>("studio.squad")
        .map_err(io::Error::other)?;
    r.register::<Spawned>("studio.spawned")
        .map_err(io::Error::other)?;
    r.register::<Player>("studio.player")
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
pub(super) fn read<T: Reflect + Default>(map: &WorldMap, id: u32, name: &str) -> Option<T> {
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
pub fn position(map: &WorldMap, p: &Placement) -> [f64; 3] {
    let (w, h, scale) = dimensions(map);
    let [px, pz] = p.at.map(f64::from);
    let y = map.scene.terrain.as_ref().map_or(0., |t| {
        let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
        t.elevation([(px / w - 0.5) * nx, (pz / h - 0.5) * nz])
    });
    [
        (px - w / 2.) / scale,
        y + f64::from(height(map, p.id)),
        (pz - h / 2.) / scale,
    ]
}
pub fn pick(
    map: &WorldMap,
    region: super::district::Region,
    hidden: &std::collections::BTreeSet<u32>,
    at: [f64; 2],
    camera: xrack_game::view::OrbitRig,
) -> io::Result<u32> {
    map.objects
        .iter()
        .filter(|p| region.contains(p.at) && !hidden.contains(&p.id))
        .filter_map(|p| {
            let [x, y, z] = position(map, p);
            let depth = camera.depth([x, y, z]);
            if !(0.01..=1000.).contains(&depth) {
                return None;
            }
            let k = camera.scale_at([x, y, z]);
            let scale = f64::from(appearance(map, p.id).scale) * 0.01;
            let [sx, sy] = camera.project([x, y + 0.4 * scale, z]);
            let dy = if matches!(p.kind.as_str(), "oak" | "wood" | "camp") {
                at[1].clamp(sy - 0.76 * k * scale, sy) - at[1]
            } else {
                sy - at[1]
            };
            let d = (sx - at[0]).hypot(dy);
            (d < (0.92 * k * scale.clamp(0.7, 2.5)).max(9.)).then_some((p.id, d, depth))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
        .map(|r| r.0)
        .ok_or_else(|| invalid("请点选模型中心"))
}
#[derive(Clone, Default, Reflect)]
enum Trigger {
    #[default]
    #[inspect(name = "start", label = "开始")]
    Start,
    #[inspect(name = "delay", label = "延时")]
    Delay {
        #[inspect(label = "延迟帧", max = 30000, step = 10)]
        ticks: u32,
    },
    #[inspect(name = "near", label = "接近")]
    Near {
        #[inspect(label = "目标")]
        target: EntityRef,
        #[inspect(label = "半径", max = 50)]
        radius: u32,
    },
}
#[derive(Clone, Default, Reflect)]
enum Action {
    #[default]
    #[inspect(name = "idle", label = "待命")]
    Idle,
    #[inspect(name = "follow", label = "跟随")]
    Follow(#[inspect(label = "跟随目标")] EntityRef),
    #[inspect(name = "move", label = "前往坐标")]
    Move {
        #[inspect(label="目标 X",min=-36,max=36)]
        x: i32,
        #[inspect(label="目标 Z",min=-24,max=24)]
        z: i32,
    },
}
#[derive(Component, Clone, Default, Reflect)]
struct Behavior {
    #[inspect(label = "条件")]
    trigger: Trigger,
    #[inspect(label = "动作")]
    action: Action,
    #[inspect(label = "截止帧")]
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
            *pose =
                LocalTransform::at(origin.x + dx * fraction, origin.y, origin.z + dz * fraction);
        }
    }
}
#[derive(Component, Default, Clone, Reflect)]
struct Destination([f64; 2]);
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
                        *t = LocalTransform::at(
                            p.x + f64::from(m.speed) * STEP.as_secs_f64(),
                            p.y,
                            p.z,
                        );
                    }
                },
            ),
        );
        plan.system(
            "studio.patrol",
            &["studio.motion"],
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
            System::each::<(Write<LocalTransform>, Read<Destination>, Optional<Vitals>)>(
                |_, (mut pose, dest, life), _| {
                    if life.is_some_and(|v| !v.alive()) {
                        return;
                    }
                    let p = pose.0.origin();
                    let dx = dest.0[0] - p.x;
                    let dz = dest.0[1] - p.z;
                    let distance = dx.hypot(dz);
                    if distance > 1e-8 {
                        let fraction = (6. * STEP.as_secs_f64() / distance).min(1.);
                        *pose = LocalTransform::at(p.x + fraction * dx, p.y, p.z + fraction * dz);
                    }
                },
            ),
        );
    }
}
fn configure_actor(
    world: &mut World,
    map: &WorldMap,
    e: xrack_ecs::Entity,
    key: u32,
    [x, y, z]: [f64; 3],
    restoring: bool,
) -> io::Result<()> {
    let parent = map.scene.parent_id(key);
    if !restoring {
        world
            .insert(e, LocalTransform::at(x, y, z))
            .map_err(|_| invalid("变换错误"))?;
    } else if !world.has::<LocalTransform>(e) {
        return Err(invalid("存档缺少变换"));
    }
    if world.get::<Sequence>(e).is_some_and(|s| !s.valid()) {
        return Err(invalid("时间线分支只能指向后续节点"));
    }
    let special = [
        world.has::<Traveler>(e),
        world.has::<Junction>(e),
        world.has::<CharacterMotor>(e),
        world.has::<Vehicle>(e),
    ];
    if special.iter().any(|&b| b) {
        if special.iter().filter(|&&b| b).count() > 1
            || parent.is_some()
            || world.has::<Brain>(e)
            || world.has::<Behavior>(e)
            || world.has::<Patrol>(e)
            || world
                .get::<Motion>(e)
                .is_some_and(|m| m.gravity || m.speed != 0)
        {
            return Err(invalid(
                "路口、交通、角色和车辆需要独立的根对象和唯一运动控制器",
            ));
        }
        if world.has::<CharacterMotor>(e) || world.has::<Vehicle>(e) {
            if map.scene.terrain.is_some() || world.has::<Collider>(e) {
                return Err(invalid("角色和车辆自带碰撞体，物理预览需要平面场景"));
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
                    .map_err(|_| invalid("底盘错误"))?;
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
            "行为树需要根级对象，不能同时挂载巡逻、行为或其他运动控制器",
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
            "行为需要根级对象，关闭重力和巡逻并将水平速度设为 0",
        ));
    }
    let m = world.get::<Motion>(e).copied().unwrap_or_default();
    if !restoring && world.get::<Patrol>(e).is_some_and(|r| !r.points.is_empty()) {
        if m.gravity {
            return Err(invalid("巡逻和重力不能同时控制同一对象"));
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
            .map_err(|_| invalid("无法设置巡逻路径"))?;
    }
    if let Some(collider) = collider(map, key) {
        if m.gravity && parent.is_some() {
            return Err(invalid("请先把启用重力的对象移到根级"));
        }
        if m.gravity && map.scene.terrain.is_some() {
            return Err(invalid("当前重力预览仅支持平面地图"));
        }
        let r = collider.extent();
        let shape = if collider.shape == Geometry::Sphere {
            Shape::Sphere(r)
        } else {
            Shape::Box(Vector3D::new(2. * r, 2. * r, 2. * r))
        };
        let mode = if m.gravity {
            BodyMode::Dynamic { mass: 1. }
        } else {
            BodyMode::Kinematic
        };
        let mut body = Body::new(mode, shape);
        body.restitution = f64::from(collider.bounce) * 0.01;
        world.insert(e, body).map_err(|_| invalid("刚体错误"))?;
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
            .map_err(|_| invalid("速度错误"))?;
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
pub struct Session {
    pub(crate) scripts: crate::scripts::Runner,
    pub(super) scenery: super::world::Resident,
    pub(super) preview_dir: Option<std::sync::Arc<tempfile::TempDir>>,
    pub pool: SpawnPool,
    navigation: Option<SquadNavigation>,
    pub runtime: xrack::engine::GameRuntime<PhysicsBridge>,
    pub sample: Option<xrack::engine::FrameSample>,
    layer: ObjectLayer,
    pub scene: WorldMap,
    registry: Registry,
    pub live: bool,
    pub log: std::collections::VecDeque<String>,
    pivots: BTreeMap<u32, f64>,
}
impl Session {
    pub fn partition_preview(map: &WorldMap, reg: &Registry) -> io::Result<Self> {
        let folder = std::sync::Arc::new(tempfile::tempdir()?);
        let packed = super::project::stream_map(map, reg, &folder.path().join("preview.tmj"))?;
        let mut session = Self::start(&packed, reg)?;
        session.preview_dir = Some(folder);
        Ok(session)
    }
    pub fn start(map: &WorldMap, reg: &Registry) -> io::Result<Self> {
        super::materials::validate(map)?;
        let (world, layer) = map.instantiate_world(reg)?;
        Self::build(map, world, layer, reg, None)
    }
    pub fn save(&self, source: &WorldMap, path: &Path) -> io::Result<()> {
        let mut save = SceneSave::capture_live(
            source,
            &self.scene,
            &self.layer,
            &self.runtime.app.world,
            &self.registry,
            self.runtime.app.time(),
        )?;
        save.capture_resource::<SessionStats>(&self.runtime.app.world, "session")?;
        save.capture_resource::<Facts>(&self.runtime.app.world, "facts")?;
        save.write(path)
    }
    pub fn load(source: &WorldMap, reg: &Registry, path: &Path) -> io::Result<Self> {
        let mut data = SceneSave::read(path)?.restore(source, &runtime_registry(reg)?)?;
        data.restore_resource::<Facts>("facts")?;
        data.restore_resource::<SessionStats>("session")?;
        if data.time.delta != STEP {
            return Err(invalid("存档时间步长不匹配"));
        }
        Self::build(&data.map, data.world, data.layer, reg, Some(data.time))
    }
    fn build(
        map: &WorldMap,
        mut world: World,
        layer: ObjectLayer,
        reg: &Registry,
        restore: Option<FixedTime>,
    ) -> io::Result<Self> {
        let pivots: BTreeMap<_, _> = map
            .objects
            .iter()
            .map(|p| (p.id, collider(map, p.id).map_or(0.4, Collider::extent)))
            .collect();
        let points: BTreeMap<_, _> = map
            .objects
            .iter()
            .map(|p| {
                let mut xyz = position(map, p);
                xyz[1] += pivots[&p.id];
                (p.id, xyz)
            })
            .collect();
        for (&key, &at) in &points {
            let e = layer.entity(key).ok_or_else(|| invalid("找不到实体"))?;
            if let Some(g) = world.get::<xrack_game::graph::DecisionGraph>(e) {
                g.graph
                    .validate(xrack_game::graph::Domain::Behavior)
                    .map_err(invalid)?;
            }
            if let Some(g) = world.get::<xrack_game::graph::MaterialGraph>(e) {
                g.graph
                    .validate(xrack_game::graph::Domain::Material)
                    .map_err(invalid)?;
            }
            if let Some(g) = world.get::<xrack_game::graph::MotionGraph>(e) {
                g.graph
                    .validate(xrack_game::graph::Domain::Motion)
                    .map_err(invalid)?;
            }
            let parent = map.scene.parent_id(key);
            let [x, y, z] = parent
                .and_then(|k| points.get(&k))
                .map_or(at, |p| std::array::from_fn(|i| at[i] - p[i]));
            configure_actor(&mut world, map, e, key, [x, y, z], restore.is_some())?;
        }
        let (w, h, scale) = dimensions(map);
        world.spawn((
            LocalTransform::at(0., -0.5, 0.),
            Body::new(
                BodyMode::Fixed,
                Shape::Box(Vector3D::new(w / scale, 1., h / scale)),
            ),
        ));
        let scripts = crate::scripts::Runner::build(&mut world, reg)?;
        let host =
            PhysicsBridge::new(Vector3D::new(0., -9.81, 0.), STEP).map_err(io::Error::other)?;
        let mut app = GameApp::resume_world(
            restore.unwrap_or(FixedTime {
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
        app.add_plugin(CombatPlugin).map_err(io::Error::other)?;
        app.add_plugin(Movement).map_err(io::Error::other)?;
        app.add_plugin(BrainPlugin).map_err(io::Error::other)?;
        app.add_plugin(AnimatorPlugin).map_err(io::Error::other)?;
        app.propagate();
        let mut scene = map.clone();
        for obj in &map.objects {
            let id = layer.entity(obj.id).ok_or_else(|| invalid("对象不存在"))?;
            scene.set_components(
                obj.id,
                reg.capture_checked(&app.world, id)
                    .map_err(io::Error::other)?,
            )?;
        }
        Ok(Self {
            scenery: Default::default(),
            preview_dir: None,
            scripts,
            pool: SpawnPool::new(128),
            navigation: None,
            runtime: xrack::engine::GameRuntime::new(app),
            sample: None,
            layer,
            pivots,
            scene,
            registry: runtime_registry(reg)?,
            live: false,
            log: Default::default(),
        })
    }
    pub fn spawn(&mut self, reg: &Registry, prototype: u32) -> io::Result<u32> {
        let source = self
            .position(prototype)
            .ok_or_else(|| invalid("选择一个场景对象"))?;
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
        let (key, id) = self.pool.spawn(
            &mut self.runtime.app.world,
            &mut self.layer,
            &mut self.scene,
            reg,
            prototype,
            at,
        )?;
        let point = self
            .scene
            .objects
            .iter()
            .find(|p| p.id == key)
            .ok_or_else(|| invalid("对象不存在"))?;
        let [x, y, z] = position(&self.scene, point);
        let pivot = collider(&self.scene, key).map_or(0.4, Collider::extent);
        if let Err(err) = configure_actor(
            &mut self.runtime.app.world,
            &self.scene,
            id,
            key,
            [x, y + pivot, z],
            false,
        )
        .and_then(|_| self.scripts.attach(&mut self.runtime.app.world, reg, id))
        {
            self.pool.retire(
                &mut self.runtime.app.world,
                &mut self.layer,
                &mut self.scene,
                reg,
                key,
            )?;
            return Err(err);
        }
        self.pivots.insert(key, pivot);
        if let Some(s) = self.runtime.app.world.resource_mut::<SessionStats>() {
            s.spawned = s.spawned.saturating_add(1);
        }
        xrack_game::combat::initialize(&mut self.runtime.app.world);
        self.runtime.app.propagate();
        Ok(key)
    }
    pub fn retire(&mut self, reg: &Registry, id: u32) -> io::Result<u32> {
        let prototype = self
            .layer
            .entity(id)
            .and_then(|e| self.runtime.app.world.get::<Spawned>(e))
            .ok_or_else(|| invalid("请先选择运行时生成的对象"))?
            .prototype;
        self.pool.retire(
            &mut self.runtime.app.world,
            &mut self.layer,
            &mut self.scene,
            reg,
            id,
        )?;
        self.scripts.remove(id);
        self.pivots.remove(&id);
        if let Some(s) = self.runtime.app.world.resource_mut::<SessionStats>() {
            s.retired = s.retired.saturating_add(1);
        }
        Ok(prototype)
    }
    fn navigation(&mut self) -> Result<(), &'static str> {
        if self.navigation.is_none() {
            let (w, h, scale) = dimensions(&self.scene);
            self.navigation = Some(SquadNavigation::bake([w / scale, h / scale], |[x, z]| {
                self.scene.scene.terrain.as_ref().is_none_or(|t| {
                    let [nx, nz] = t.size().map(|a| a as f64 * t.spacing());
                    !matches!(
                        t.surface([x * scale * nx / w, z * scale * nz / h]),
                        xrack_game::terrain::Surface::Water | xrack_game::terrain::Surface::Rock
                    )
                })
            })?);
        }
        Ok(())
    }
    pub(crate) fn run_script(&mut self, mode: crate::scripts::Drive) -> Result<(), String> {
        let tick = self.runtime.app.time().tick;
        let result = self.scripts.drive(
            &mut self.runtime.app.world,
            &self.registry,
            &mut self.scene,
            tick,
            mode,
        );
        if self.scripts.stopped.is_some() || result.is_err() {
            self.runtime.app.pause(true);
        }
        result
    }
    pub fn step(&mut self) -> Result<(), xrack_game::GameError> {
        if self.scripts.pending {
            return self
                .run_script(crate::scripts::Drive::Continue)
                .map_err(xrack_game::GameError::Host);
        }
        use xrack_game::{animation::AnimationEvent, brain::RuleChanged, combat::CombatEvent};
        if self.runtime.app.world.query::<SquadGoal>().next().is_some() {
            self.navigation()
                .map_err(|s| xrack_game::GameError::Host(s.into()))?;
            if let Some(nav) = &mut self.navigation {
                nav.step(&mut self.runtime.app.world, STEP.as_secs_f64())
                    .map_err(|s| xrack_game::GameError::Host(s.into()))?;
            }
        }
        self.sample = Some(self.runtime.step()?);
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
                "#{} 时间线 {}  {:?}",
                key(e.actor),
                e.beat + 1,
                e.cue
            ));
        }
        for e in world.current_events::<RuleChanged>() {
            record(format!(
                "#{}  规则 {}",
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
                    record(format!("#{}  {state:?} 标记", key(entity)))
                }
                AnimationEvent::Step(entity) => record(format!("#{}  脚步", key(entity))),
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
                    "#{} → #{}  {kind:?} {amount}  吸收 {absorbed}",
                    key(source),
                    key(target)
                )),
                CombatEvent::Defeated { target, .. } => record(format!("#{}  倒下", key(target))),
                CombatEvent::Rejected { source, reason } => {
                    record(format!("#{}  {reason:?}", key(source)))
                }
            }
        }
        self.scripts
            .schedule(&mut self.runtime.app.world, tick)
            .map_err(xrack_game::GameError::Host)?;
        if self.scripts.pending {
            self.run_script(crate::scripts::Drive::Continue)
                .map_err(xrack_game::GameError::Host)?;
        }
        Ok(())
    }
    pub fn direct(
        &mut self,
        map: &WorldMap,
        view: Option<xrack_game::view::OrbitRig>,
        [px, py]: [f64; 2],
    ) -> io::Result<()> {
        let target = if let Some(rig) = view {
            rig.intersect_plane([px, py], 0.)
                .ok_or_else(|| invalid("请点击地面"))?
        } else {
            [(px - 360.) / 20., (py - 240.) / 20.]
        };
        let (w, h, scale) = dimensions(map);
        if !target.iter().all(|v| v.is_finite())
            || target[0].abs() > w / (2. * scale)
            || target[1].abs() > h / (2. * scale)
        {
            return Err(invalid("目标超出地图"));
        }
        let e = map
            .objects
            .iter()
            .filter(|o| o.kind == "spawn" && map.scene.parent_id(o.id).is_none())
            .filter_map(|o| self.layer.entity(o.id))
            .find(|&id| {
                !self
                    .runtime
                    .app
                    .world
                    .get::<Motion>(id)
                    .is_some_and(|m| m.gravity)
            })
            .ok_or_else(|| invalid("需要一个根级且未启用重力的 spawn"))?;
        if self
            .runtime
            .app
            .world
            .get::<Vitals>(e)
            .is_some_and(|v| !v.alive())
        {
            return Err(invalid("角色已倒下"));
        }
        let prototype = self
            .runtime
            .app
            .world
            .get::<Placement>(e)
            .ok_or_else(|| invalid("缺少场景 ID"))?
            .id;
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
                .ok_or_else(|| invalid("导航初始化失败"))?
                .order(&mut self.runtime.app.world, &members, target)
                .map_err(invalid)?;
        } else {
            self.runtime.app.world.remove::<SquadGoal>(e);
            self.runtime
                .app
                .world
                .insert(e, Destination(target))
                .map_err(|_| invalid("无法设置目的地"))?;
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
    pub fn cast(&mut self) -> io::Result<()> {
        let id = self.hero().ok_or_else(|| invalid("需要出生点"))?;
        let skill = self
            .runtime
            .app
            .world
            .get::<Skill>(id)
            .copied()
            .ok_or_else(|| invalid("请给出生点挂载 Skill"))?;
        let target = if skill.target.id().is_some() {
            self.layer
                .resolve(&self.runtime.app.world, skill.target)
                .ok_or_else(|| invalid("目标不存在"))?
        } else {
            id
        };
        xrack_game::combat::check(&self.runtime.app.world, id, target, &skill).map_err(
            |reason| {
                use xrack_game::{combat::Rejected, gameplay::CastError};
                invalid(match reason {
                    Rejected::Defeated => "施放者或目标已倒下",
                    Rejected::OutOfRange => "目标超出施放距离，请靠近目标",
                    Rejected::Gate(CastError::CoolingDown) => "技能冷却中",
                    Rejected::Gate(CastError::InsufficientMana) => "法力不足",
                    _ => "无法施放，请检查目标与基础属性",
                })
            },
        )?;
        if self.runtime.app.world.has::<CastOrder>(id) {
            return Err(invalid("已有待执行的指令"));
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
            .map_err(|_| invalid("无效角色"))?;
        Ok(())
    }
    /// Replace authored logic only. Preserve transient commands, combat,
    /// animation cursors, body bindings, current tick and the live roster.
    pub fn reload_logic(
        &mut self,
        source: &WorldMap,
        next: &WorldMap,
        reg: &Registry,
    ) -> io::Result<()> {
        const KEYS: &[&str] = &[
            "Script",
            "Skill",
            "Brain",
            "DecisionGraph",
            "Animator",
            "MotionGraph",
            "StatSheet",
            "EffectChain",
            "Behavior",
            "Attributes",
        ];
        let mut baseline = next.clone();
        let mut live = self.scene.clone();
        let mut updates = Vec::new();
        let mut replacements = Vec::new();
        for object in &source.objects {
            let id = object.id;
            let old = source.scene.components(id).cloned().unwrap_or_default();
            let mut candidate = next.scene.components(id).cloned().unwrap_or_default();
            let mut current = live.scene.components(id).cloned().unwrap_or_default();
            let mut patch = xrack_ecs::ComponentData::new();
            let actor = self.entity(id).ok_or_else(|| invalid("缺少运行实体"))?;
            for &name in KEYS {
                if candidate.get(name) == old.get(name) {
                    continue;
                }
                let (Some(record), Some(prior)) = (candidate.get(name).cloned(), old.get(name))
                else {
                    return Err(invalid("组件增删需要停止试玩后重新加载"));
                };
                reg.inspect_live(&self.runtime.app.world, actor, name)
                    .map_err(io::Error::other)?;
                if name == "Script" {
                    let script =
                        super::scripts::read(next, id)?.ok_or_else(|| invalid("缺少脚本图"))?;
                    let program =
                        self.scripts
                            .replacement(&self.runtime.app.world, id, &script, reg)?;
                    replacements.push((id, program));
                }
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
            return Err(invalid("层级、模型或地图已变化，请先停止试玩"));
        }
        live.validate_references(reg)?;
        self.registry
            .apply_batch(
                &mut self.runtime.app.world,
                updates.iter().map(|(id, data)| (*id, data)),
            )
            .map_err(io::Error::other)?;
        for (id, program) in replacements {
            self.scripts.replace(id, program);
        }
        self.scene = live;
        Ok(())
    }
    pub fn inspect(&self, id: u32, name: &str) -> Option<xrack_ecs::Inspection> {
        self.registry
            .inspect_live(&self.runtime.app.world, self.layer.entity(id)?, name)
            .ok()
    }
    pub fn edit(
        &mut self,
        inspector: &super::inspector::Inspector,
        id: u32,
        edit: FieldEdit<'_>,
    ) -> io::Result<()> {
        if !self.live || !self.runtime.app.paused() {
            return Err(invalid("请先暂停并开启实时调试"));
        }
        let e = self.layer.entity(id).ok_or_else(|| invalid("对象不存在"))?;
        let name = inspector.name();
        let path = match edit {
            FieldEdit::Set(k, _) | FieldEdit::Adjust(k, _) | FieldEdit::List(k, _) => k,
        };
        if !self.editable(id, name, path) {
            return Err(invalid("该字段需停止试玩后修改"));
        }
        let mut draft = self.scene.clone();
        let before = inspector
            .registry()
            .capture_checked(&self.runtime.app.world, e)
            .map_err(io::Error::other)?;
        if !before.contains_key(name) {
            return Err(invalid("先在草稿中挂载该组件"));
        }
        draft.set_components(id, before)?;
        inspector.update(&mut draft, id, name, Some(edit))?;
        draft.validate_references(inspector.registry())?;
        inspector.validate(&draft)?;
        let value = draft
            .scene
            .components(id)
            .and_then(|d| d.get(name))
            .and_then(|f| f.get(path))
            .ok_or_else(|| invalid("字段不存在"))?;
        self.registry
            .write(&mut self.runtime.app.world, e, name, path, value)
            .map_err(io::Error::other)?;
        self.scene = draft;
        Ok(())
    }
    pub fn editable(&self, id: u32, name: &str, path: &str) -> bool {
        let Some(entity) = self.layer.entity(id) else {
            return false;
        };
        match name {
            "Script" | "Collider" | "DecisionGraph" | "MotionGraph" => false,
            "Brain" if self.runtime.app.world.has::<Destination>(entity) => false,
            "Attributes" if matches!(path, "health" | "mana") => false,
            "Motion" => {
                path == "speed"
                    && !self.runtime.app.world.has::<Cursor>(entity)
                    && !self.runtime.app.world.has::<Behavior>(entity)
                    && !self.runtime.app.world.has::<Brain>(entity)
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
    pub fn position(&self, id: u32) -> Option<[f64; 3]> {
        let p = self
            .runtime
            .app
            .world
            .get::<GlobalTransform>(self.layer.entity(id)?)?
            .current
            .origin();
        Some([p.x, p.y - self.pivots.get(&id)?, p.z])
    }
}
