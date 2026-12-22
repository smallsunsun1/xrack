//! Side-view movement on the XZ board. The native TileCharacter2D solver
//! owns contacts, ladder motion, jump windows and lift carry. Stage data
//! translates world metres to centimetres with a top-left grid origin.
mod checkpoint;
pub(crate) use checkpoint::PlatformRecord;
mod orders;
pub use orders::PlatformOrder;
#[cfg(test)]
mod tests;

use crate::{
    FixedTime, Plugin,
    activity::InputActions,
    atlas::Flipbook,
    combat::Vitals,
    map::{Placement, WorldMap},
    physics::{CollisionLayers, JumpKind},
    terrain::PlatformTile,
    transform::{GlobalTransform, LocalTransform},
};
use std::io;
use xrack_ecs::{Component, Entity, Reflect, Resource, Schedule, Stage, System, World};
use xrack_runtime::{
    Length, Point2D, TileCells, Vector2D,
    world::{LadderRegion2D, MotorConfig, MotorInput, MotorState, PlatformTop2D, TeleportPlan},
};

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn point(x: f64, y: f64) -> Point2D {
    Point2D::new(Length(x), Length(y))
}
fn distance(a: Point2D, b: Point2D) -> f64 {
    (a.x.0 - b.x.0).hypot(a.y.0 - b.y.0)
}

/// A one-way top centred on its owning transform. Animate the owner with
/// any system or authored patrol. The stable placement ID identifies riders.
#[derive(Component, Reflect, Clone, Copy, Debug)]
pub struct MovingPlatform2D {
    #[inspect(label = "Width cm", min = 1, max = 20000)]
    pub width: u16,
    #[inspect(label = "Top offset cm")]
    pub offset: i16,
    pub enabled: bool,
}
impl Default for MovingPlatform2D {
    fn default() -> Self {
        Self {
            width: 300,
            offset: 0,
            enabled: true,
        }
    }
}

#[derive(Component, Reflect, Clone, Debug, PartialEq)]
pub struct PlatformController2D {
    #[inspect(label = "Body width cm", min = 1, max = 2000)]
    pub width: u16,
    #[inspect(label = "Body height cm", min = 1, max = 2000)]
    pub height: u16,
    #[inspect(label = "Speed cm/s", min = 1, max = 10000)]
    pub speed: u16,
    #[inspect(label = "Gravity cm/s²", min = 1, max = 60000)]
    pub gravity: u16,
    #[inspect(label = "Jump cm/s", min = 1, max = 10000)]
    pub jump_speed: u16,
    #[inspect(label = "Release speed %", min = 0, max = 100)]
    pub release: u8,
    #[inspect(label = "Extra jumps", min = 0, max = 32)]
    pub extra: u8,
    pub air_speed: u16,
    #[inspect(label = "Step height cm", min = 0, max = 2000)]
    pub step: u16,
    #[inspect(label = "Ladder cm/s")]
    pub climb_speed: u16,
    #[inspect(label = "Speed limit cm/s", min = 1, max = 60000)]
    pub fall_limit: u16,
    #[inspect(label = "Jump buffer ms", min = 0, max = 5000)]
    pub buffer_ms: u16,
    #[inspect(label = "Floor grace ms", min = 0, max = 5000)]
    pub grace_ms: u16,
    #[inspect(label = "Wall slide cm/s")]
    pub wall_slide: u16,
    #[inspect(label = "Wall jump cm/s")]
    pub wall_jump: u16,
    #[inspect(label = "Wall lock ms", min = 0, max = 5000)]
    pub wall_lock_ms: u16,
    pub inherit_velocity: bool,
    pub face_movement: bool,
    pub jump_action: String,
    pub local: bool,
    pub enabled: bool,
    pub respawn: bool,
    /// Continuous script input when no local axis is held.
    pub axis: [f64; 2],
    /// One-step requests. A press and a cut in the same tick are a tap.
    pub jump: bool,
    pub cut: bool,
    pub drop: bool,
    #[ecs(skip)]
    pub state: Option<PlatformState>,
}
impl Default for PlatformController2D {
    fn default() -> Self {
        Self {
            width: 72,
            height: 120,
            speed: 480,
            gravity: 1600,
            jump_speed: 710,
            release: 52,
            extra: 0,
            air_speed: 0,
            step: 0,
            climb_speed: 300,
            fall_limit: 1800,
            buffer_ms: 120,
            grace_ms: 90,
            wall_slide: 0,
            wall_jump: 0,
            wall_lock_ms: 120,
            inherit_velocity: true,
            face_movement: false,
            jump_action: "interact".into(),
            local: true,
            enabled: true,
            respawn: true,
            axis: [0.; 2],
            jump: false,
            cut: false,
            drop: false,
            state: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlatformState {
    pub motion: MotorState,
    pub spawn: Point2D,
    pub grounded: bool,
    pub floor: i64,
    pub order: Option<PlatformOrder>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformEvent {
    Jumped {
        actor: Entity,
        kind: JumpKind,
        side: i64,
        remaining: i64,
    },
    Landed {
        actor: Entity,
        cell: i64,
        platform: u32,
    },
    Dropped(Entity),
    Climbing {
        actor: Entity,
        active: bool,
    },
    Respawned(Entity),
    Arrived(Entity),
    Blocked(Entity),
}

impl PlatformController2D {
    pub fn validate(&self, input: Option<&InputActions>) -> io::Result<()> {
        if !(1..=2000).contains(&self.width)
            || !(1..=2000).contains(&self.height)
            || !(1..=10000).contains(&self.speed)
            || !(1..=60000).contains(&self.gravity)
            || !(1..=10000).contains(&self.jump_speed)
            || self.release > 100
            || self.extra > 32
            || self.step > 2000
            || !(1..=60000).contains(&self.fall_limit)
            || self.buffer_ms > 5000
            || self.grace_ms > 5000
            || self.wall_lock_ms > 5000
            || self.axis.iter().any(|v| !(-1. ..=1.).contains(v))
        {
            return Err(invalid("Invalid platform character settings"));
        }
        if self.local
            && !self.jump_action.is_empty()
            && input.is_some_and(|a| !a.has_action(&self.jump_action))
        {
            return Err(invalid("Select a bound platform jump action"));
        }
        Ok(())
    }
    pub fn velocity(&self) -> [f64; 3] {
        self.state.as_ref().map_or([0.; 3], |s| {
            [
                s.motion.velocity.x.0 / 100.,
                0.,
                s.motion.velocity.y.0 / 100.,
            ]
        })
    }
    pub fn air_left(&self) -> i64 {
        (i64::from(self.extra) - self.state.as_ref().map_or(0, |s| s.motion.air_jumps_used)).max(0)
    }
    fn configure(&self, c: &mut MotorConfig) {
        let len = |n: u16| Length(f64::from(n));
        c.body_width = len(self.width);
        c.body_height = len(self.height);
        c.speed = len(self.speed);
        c.step_height = len(self.step);
        c.gravity = len(self.gravity);
        c.jump_speed = len(self.jump_speed);
        c.jump_cut_factor = f64::from(self.release) * 0.01;
        c.air_jumps = i64::from(self.extra);
        c.air_jump_speed = len(self.air_speed);
        c.jump_buffer_seconds = f64::from(self.buffer_ms) * 0.001;
        c.coyote_seconds = f64::from(self.grace_ms) * 0.001;
        c.wall_slide_speed = len(self.wall_slide);
        c.wall_jump_speed = len(self.wall_jump);
        c.wall_jump_lock_seconds = f64::from(self.wall_lock_ms) * 0.001;
        c.max_fall_speed = len(self.fall_limit);
        c.climb_speed = len(self.climb_speed);
        c.inherit_platform_velocity = self.inherit_velocity;
    }
}

#[derive(Resource)]
pub struct PlatformStage {
    config: MotorConfig,
    cells: Vec<i64>,
    size: [f64; 2],
}
impl PlatformStage {
    pub fn new(map: &WorldMap) -> io::Result<Self> {
        let terrain = map
            .scene
            .terrain
            .as_ref()
            .ok_or_else(|| invalid("Paint a platform grid first"))?;
        let [cols, rows] = terrain.size();
        let (width, height, unit) = map.scene_units();
        let size = [width / unit * 100., height / unit * 100.];
        let [dx, dz] = [size[0] / cols as f64, size[1] / rows as f64];
        let mut cells = terrain
            .platform_cells()
            .map(|v| v as i64)
            .collect::<Vec<_>>();
        let mut config = MotorConfig {
            map_columns: cols as i64,
            tile_width: Length(dx),
            tile_height: Length(dz),
            blocking: vec![PlatformTile::Solid as i64],
            one_way: vec![PlatformTile::OneWay as i64],
            ..MotorConfig::standard()
        };
        if cells.contains(&(PlatformTile::RiseRight as i64)) {
            config.rise_right.push(PlatformTile::RiseRight as i64);
        }
        if cells.contains(&(PlatformTile::RiseLeft as i64)) {
            config.rise_left.push(PlatformTile::RiseLeft as i64);
        }
        for x in 0..cols {
            let mut y = 0;
            while y < rows {
                if cells[x + y * cols] != PlatformTile::Ladder as i64 {
                    y += 1;
                    continue;
                }
                let top = y;
                while y < rows && cells[x + y * cols] == PlatformTile::Ladder as i64 {
                    y += 1;
                }
                // The ladder mouth is also a one-way landing so a climber
                // can stop at the top or leave it horizontally.
                cells[x + top * cols] = PlatformTile::OneWay as i64;
                config.ladders.push(LadderRegion2D {
                    id: format!("tile-{}", x + top * cols),
                    origin: point(dx * x as f64, dz * top as f64),
                    width: Length(dx),
                    height: Length(dz * (y - top) as f64),
                });
            }
        }
        Ok(Self {
            config,
            cells,
            size,
        })
    }

    fn pixel(&self, [x, z]: [f64; 2]) -> Point2D {
        point(100. * x + self.size[0] * 0.5, 100. * z + self.size[1] * 0.5)
    }
    fn world(&self, p: Point2D) -> [f64; 2] {
        [
            (p.x.0 - self.size[0] * 0.5) * 0.01,
            (p.y.0 - self.size[1] * 0.5) * 0.01,
        ]
    }
    pub fn clear_start(&mut self, actor: &PlatformController2D, at: [f64; 2]) -> bool {
        actor.configure(&mut self.config);
        let p = self.pixel(at);
        let half = [f64::from(actor.width) * 0.5, f64::from(actor.height) * 0.5];
        [p.x.0, p.y.0]
            .into_iter()
            .enumerate()
            .all(|(i, x)| x >= half[i] && x <= self.size[i] - half[i])
            && self
                .config
                .motor(TileCells::Slice(&self.cells))
                .can_teleport(TeleportPlan {
                    arrival: p,
                    destination: p,
                    velocity: Vector2D::default(),
                })
    }

    fn initial(&self, p: Point2D) -> PlatformState {
        let motion = MotorState::at(p);
        let motor = self.config.motor(TileCells::Slice(&self.cells));
        PlatformState {
            floor: motor.floor(&motion),
            grounded: motor.grounded(&motion),
            motion,
            spawn: p,
            order: None,
        }
    }

    fn lifts(&self, w: &World, tick: u64) -> Vec<(CollisionLayers, PlatformTop2D)> {
        let mut tops = w
            .query::<MovingPlatform2D>()
            .filter_map(|(e, lift)| {
                let id = w.get::<Placement>(e)?.id;
                if !lift.enabled || lift.width == 0 || id == 0 {
                    return None;
                }
                let pose = w.get::<GlobalTransform>(e)?;
                let position = |p: xrack_runtime::Point3D| {
                    let mut at = self.pixel([p.x, p.z]);
                    at.x.0 -= f64::from(lift.width) * 0.5;
                    at.y.0 += f64::from(lift.offset);
                    at
                };
                Some((
                    id,
                    CollisionLayers::of(w, e),
                    PlatformTop2D {
                        id: id.to_string(),
                        previous: position(pose.sample(tick, 0.).origin()),
                        position: position(pose.current.origin()),
                        width: Length(f64::from(lift.width)),
                    },
                ))
            })
            .collect::<Vec<_>>();
        tops.sort_by_key(|row| row.0);
        tops.into_iter()
            .map(|(_, layer, top)| (layer, top))
            .collect()
    }
}

impl PlatformStage {
    pub fn initialize(&mut self, w: &mut World) -> io::Result<()> {
        let actors = w
            .ordered::<PlatformController2D>()
            .map(|(e, _)| e)
            .collect::<Vec<_>>();
        for actor in actors {
            let p = w
                .get::<LocalTransform>(actor)
                .ok_or_else(|| invalid("A platform actor needs a transform"))?
                .0
                .origin();
            let c = w
                .get::<PlatformController2D>(actor)
                .ok_or_else(|| invalid("Missing platform controller"))?;
            c.validate(w.get::<InputActions>(actor))?;
            if w.parent(actor).is_some() || w.has::<MovingPlatform2D>(actor) {
                return Err(invalid("A platform character must be an independent root"));
            }
            if let Some(state) = &c.state {
                if distance(self.pixel([p.x, p.z]), state.motion.position) > 1e-5 {
                    return Err(invalid("Saved platform position differs from the actor"));
                }
            } else {
                if !self.clear_start(c, [p.x, p.z]) {
                    return Err(invalid("Place the character clear of solid platform tiles"));
                }
                let state = self.initial(self.pixel([p.x, p.z]));
                if let Some(c) = w.get_mut::<PlatformController2D>(actor) {
                    c.state = Some(state);
                }
            }
        }
        Ok(())
    }
    fn advance(&mut self, w: &mut World, time: FixedTime) {
        let lifts = self.lifts(w, time.tick);
        let mut actors = w
            .ordered::<PlatformController2D>()
            .map(|(id, _)| (w.get::<Placement>(id).map(|p| p.id), id))
            .collect::<Vec<_>>();
        actors.sort_unstable();
        for (_, actor) in actors {
            let Some(origin) = w.get::<LocalTransform>(actor).map(|t| t.0.origin()) else {
                continue;
            };
            let p = self.pixel([origin.x, origin.z]);
            let Some(c) = w.get::<PlatformController2D>(actor) else {
                continue;
            };
            if !c.enabled {
                continue;
            }
            c.configure(&mut self.config);
            let layers = CollisionLayers::of(w, actor);
            self.config.moving_platforms.clear();
            self.config.moving_platforms.extend(
                lifts
                    .iter()
                    .filter(|(group, _)| layers.collides(*group))
                    .map(|(_, top)| top.clone()),
            );
            let mut state = c.state.clone().unwrap_or_else(|| self.initial(p));
            if distance(state.motion.position, p) > 1e-5 {
                let spawn = state.spawn;
                state = self.initial(p);
                state.spawn = spawn;
            }
            let mut axis = c.axis;
            let mut jump = c.jump;
            let mut cut = c.cut;
            let mut drop = c.drop;
            if c.local
                && let Some(input) = w.get::<InputActions>(actor)
            {
                let v = input.frame().movement;
                if v.x != 0. || v.z != 0. {
                    axis = [v.x, v.z];
                }
                if !c.jump_action.is_empty() {
                    jump |= input.just_pressed(&c.jump_action);
                    cut |= input.just_released(&c.jump_action) && !input.held(&c.jump_action);
                }
            }
            let dt = time.delta.as_secs_f64();
            let locked = w
                .get::<Vitals>(actor)
                .is_some_and(|life| !life.alive() || life.hurt > 0 || life.casting > 0);
            if axis != [0.; 2] || jump || drop {
                state.order = None;
            }
            if locked {
                axis = [0.; 2];
                jump = false;
                drop = false;
                cut = false;
            } else if let Some(order) = &mut state.order {
                let planned = order.controls(&self.config, state.motion.position, dt);
                axis = [planned.horizontal, planned.vertical];
                jump = planned.jump;
                cut = false;
                drop = planned.drop;
            } else if jump && axis[1] > 0.5 {
                drop = true;
            }
            let was_climbing = !state.motion.climbing_ladder.is_empty();
            let motor = self.config.motor(TileCells::Slice(&self.cells));
            let dropped = drop && motor.drop_through(&mut state.motion);
            let frame = motor.advance(
                state.motion,
                MotorInput {
                    seconds: dt,
                    horizontal: axis[0],
                    vertical: axis[1],
                    jump: jump && !dropped,
                    jump_released: cut && !dropped,
                },
            );
            state.motion = frame.state;
            state.grounded = motor.grounded(&state.motion);
            state.floor = motor.floor(&state.motion);
            let at = state.motion.position;
            let face = c.face_movement;
            let remaining = (i64::from(c.extra) - state.motion.air_jumps_used).max(0);
            if c.respawn
                && (at.y.0 > self.size[1] + f64::from(c.height)
                    || at.x.0 < -f64::from(c.width)
                    || at.x.0 > self.size[0] + f64::from(c.width))
            {
                state = self.initial(state.spawn);
                w.send(PlatformEvent::Respawned(actor));
            } else {
                if dropped {
                    w.send(PlatformEvent::Dropped(actor));
                }
                if frame.jumped {
                    let kind = if frame.air {
                        JumpKind::Air
                    } else if frame.side != 0 {
                        JumpKind::Wall
                    } else {
                        JumpKind::Ground
                    };
                    w.send(PlatformEvent::Jumped {
                        actor,
                        kind,
                        side: frame.side,
                        remaining,
                    });
                }
                if frame.landed {
                    w.send(PlatformEvent::Landed {
                        actor,
                        cell: frame.cell,
                        platform: state.motion.supporting_platform.parse().unwrap_or_default(),
                    });
                }
                let climbing = !state.motion.climbing_ladder.is_empty();
                if was_climbing != climbing {
                    w.send(PlatformEvent::Climbing {
                        actor,
                        active: climbing,
                    });
                }
                if let Some(order) = state.order.as_mut() {
                    if state.grounded && distance(at, order.goal()) < 1e-4 {
                        if !order.next_leg() {
                            state.order = None;
                            w.send(PlatformEvent::Arrived(actor));
                        }
                    } else if order.expired() {
                        state.order = None;
                        w.send(PlatformEvent::Blocked(actor));
                    }
                }
            }
            let [x, z] = self.world(state.motion.position);
            if (x != origin.x || z != origin.z)
                && let Some(t) = w.get_mut::<LocalTransform>(actor)
            {
                t.set_position(x, origin.y, z);
            }
            if face
                && axis[0] != 0.
                && let Some(sprite) = w.get_mut::<Flipbook>(actor)
            {
                sprite.mirror = axis[0] < 0.;
            }
            if let Some(c) = w.get_mut::<PlatformController2D>(actor) {
                c.state = Some(state);
                c.jump = false;
                c.cut = false;
                c.drop = false;
            }
        }
        self.config.moving_platforms.clear();
    }
}

/// Install after ActivityPlugin. Platforms can move during the normal
/// Update stage. Characters resolve carry using the propagated endpoints.
impl Plugin for PlatformStage {
    fn build(self, w: &mut World, s: &mut Schedule) {
        w.insert_resource(self);
        s.system(
            "platform.move",
            &[],
            System::write(|w, _| {
                let Some(&time) = w.resource::<FixedTime>() else {
                    return;
                };
                let Some(mut stage) = w.remove_resource::<Self>() else {
                    return;
                };
                stage.advance(w, time);
                w.insert_resource(stage);
            })
            .in_stage(Stage::Physics),
        );
    }
}

impl PlatformController2D {
    /// Sample against a level floor using the exact gameplay motor. No
    /// entity is advanced. The second tick releases a short tap.
    pub fn jump_trace(
        &self,
        seconds: f64,
        tap: bool,
        steps: u16,
    ) -> Option<crate::physics::JumpTrace> {
        use crate::physics::JumpTrace;
        if !seconds.is_finite() || seconds <= 0. || steps == 0 || self.validate(None).is_err() {
            return None;
        }
        let mut config = MotorConfig {
            tile_width: Length(2000.),
            tile_height: Length(100_000.),
            ..MotorConfig::standard()
        };
        self.configure(&mut config);
        let motor = config.motor(TileCells::Slice(&[0, 1]));
        let start = point(1000., 100_000. - f64::from(self.height) * 0.5);
        let mut state = MotorState::at(start);
        if !motor.grounded(&state) {
            return None;
        }
        let mut trace = JumpTrace {
            heights: vec![0.],
            landed: false,
        };
        for i in 0..steps {
            let frame = motor.advance(
                state,
                MotorInput {
                    seconds,
                    jump: i == 0,
                    jump_released: i == 1 && tap,
                    ..Default::default()
                },
            );
            state = frame.state;
            trace
                .heights
                .push(((start.y.0 - state.position.y.0) * 0.01).max(0.));
            if motor.grounded(&state) {
                trace.landed = true;
                break;
            }
        }
        Some(trace)
    }
}
