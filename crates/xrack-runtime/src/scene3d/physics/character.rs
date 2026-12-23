//! Capsule character movement against the physics world's actual colliders.

use rapier3d::{
    control::{
        CharacterAutostep, CharacterCollision, CharacterLength, KinematicCharacterController,
    },
    parry::{
        query::{ShapeCastHit, ShapeCastOptions, contact},
        shape::{Shape, SharedShape},
    },
    prelude::{
        Collider, ColliderBuilder, ColliderHandle, Pose, QueryFilter, QueryFilterFlags,
        QueryPipeline, QueryPipelineMut, Ray, RigidBodyBuilder, Vector,
    },
};

use super::authored_controls::CharacterInput;
use super::character_wall::{WallMotion, WallOptions};
use super::{CharacterState3D, PhysicsCharacterInput3D, QueuedJump3D};
use super::{
    PhysicsContact3D, PhysicsWorld3D, Simulation, contacts::as_vector, transitions::Transition,
    vector,
};
use crate::{Point3D, Vector3D};

const SIDE: i64 = 1;
const UP: i64 = 2;
const DOWN: i64 = 4;

#[derive(Clone)]
struct BufferedJump {
    speed: f32,
    seconds: f64,
    waited_steps: u64,
    released: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct AirJumpOptions {
    limit: i64,
    speed: f32,
}

impl AirJumpOptions {
    pub(super) fn new(limit: i64, speed: f64) -> Option<Self> {
        let narrowed = speed as f32;
        (limit >= 0 && speed >= 0.0 && narrowed.is_finite() && (speed == 0.0 || narrowed > 0.0))
            .then_some(Self {
                limit,
                speed: narrowed,
            })
    }
}

#[derive(Clone, Default)]
struct AirJumps {
    options: AirJumpOptions,
    used: i64,
    count: i64,
    launched_since_step: bool,
}

impl AirJumps {
    fn remaining(&self) -> i64 {
        (self.options.limit - self.used).max(0)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct CapsuleSize {
    radius: f32,
    segment_height: f32,
}

impl CapsuleSize {
    fn new(radius: f64, segment_height: f64) -> Option<Self> {
        let radius = radius as f32;
        let segment_height = segment_height as f32;
        let height = 2.0 * radius + segment_height;
        (height.is_finite() && radius > 0.0 && segment_height >= 0.0).then_some(Self {
            radius,
            segment_height,
        })
    }

    fn shape(self) -> SharedShape {
        if self.segment_height == 0.0 {
            SharedShape::ball(self.radius)
        } else {
            SharedShape::capsule_y(self.segment_height * 0.5, self.radius)
        }
    }

    fn skin(self) -> f32 {
        (self.radius * 0.02).max(f32::EPSILON)
    }
}

impl super::BodyObservation {
    pub(crate) fn handle(&self) -> i64 {
        self.world().read_character(self.body, |_| self.body)
    }

    pub(crate) fn collisions(&self) -> i64 {
        self.world().character_collisions(self.body)
    }

    pub(crate) fn grounded(&self) -> bool {
        self.world().character_grounded(self.body)
    }

    pub(crate) fn support(&self) -> i64 {
        self.world().character_support(self.body)
    }

    pub(crate) fn carried_motion(&self) -> Vector3D {
        self.world().character_carried_motion(self.body)
    }

    pub(crate) fn air_jumps_left(&self) -> i64 {
        self.world().character_air_jumps_left(self.body)
    }

    pub(crate) fn air_jump_count(&self) -> i64 {
        self.world().character_air_jump_count(self.body)
    }
}

#[derive(Clone)]
pub(super) struct Character {
    size: CapsuleSize,
    controller: KinematicCharacterController,
    pub(super) gravity: Vector,
    pub(super) follows_world_gravity: bool,
    movement: Vector,
    airborne_movement: Vector,
    gravity_velocity: Vector,
    platform_velocity: Vector,
    carried_motion: Vector3D,
    departure_velocity: Vector,
    inherit_platform_velocity: bool,
    mid_air_control: bool,
    climbing: bool,
    skin: f32,
    min_step_width: f32,
    push_mass: f32,
    flags: i64,
    support: i64,
    steps_since_ground: Option<u64>,
    buffered_jump: Option<BufferedJump>,
    jump_release_open: bool,
    jump_count: i64,
    air: AirJumps,
    wall: WallMotion,
    hits: Vec<CharacterCollision>,
    // Retain repeated narrow-phase results only while touching crowds or
    // sliding against multiple surfaces. Never serialize this derived data.
    queries: Option<std::sync::Arc<super::character_queries::CharacterQueries>>,
    report_hits: bool,
    reports: Vec<PhysicsContact3D>,
}

/// Host dispatches owned jobs. The shared scene copy contains no UI handles.
pub type CharacterExecutor = fn(Vec<CharacterJob>, fn(&mut CharacterJob)) -> Vec<CharacterJob>;
pub(super) type Dispatch<'a> =
    &'a dyn Fn(Vec<CharacterJob>, fn(&mut CharacterJob)) -> Vec<CharacterJob>;

struct QuerySnapshot {
    bodies: super::RigidBodySet,
    colliders: super::ColliderSet,
    bvh: super::Bvh,
    step: f64,
}

pub struct CharacterJob {
    data: std::sync::Arc<QuerySnapshot>,
    actors: Vec<Sweep>,
}
struct Sweep {
    id: i64,
    body: super::RigidBodyHandle,
    collider: ColliderHandle,
    character: Character,
    next: Option<Pose>,
}
impl CharacterJob {
    fn run(&mut self) {
        self.run_with(None);
    }
    pub(super) fn run_with(
        &mut self,
        reference: Option<&dyn rapier3d::parry::query::QueryDispatcher>,
    ) {
        let data = &self.data;
        let local = super::character_queries::CharacterQueries::default();
        for actor in &mut self.actors {
            let c = &mut actor.character;
            let retained = if reference.is_none() && (c.flags & SIDE != 0 || c.hits.len() > 1) {
                Some(c.queries.get_or_insert_with(Default::default).clone())
            } else {
                c.queries = None;
                None
            };
            let dispatcher = reference.unwrap_or_else(|| retained.as_deref().unwrap_or(&local));
            let collider = &data.colliders[actor.collider];
            let queries = QueryPipeline {
                dispatcher,
                bvh: &data.bvh,
                bodies: &data.bodies,
                colliders: &data.colliders,
                filter: QueryFilter::default()
                    .exclude_sensors()
                    .exclude_rigid_body(actor.body)
                    .groups(collider.collision_groups()),
            };
            actor.next = Some(
                actor
                    .character
                    .sweep(
                        queries,
                        collider.shape(),
                        *data.bodies[actor.body].position(),
                        data.step,
                    )
                    .0,
            );
        }
    }
}

impl Simulation {
    fn concurrent_sweeps(&mut self, dispatch: Dispatch<'_>) -> bool {
        if self.characters.len() < 128 || self.characters.values().any(|c| c.report_hits) {
            return false;
        }
        let world = &mut self.world;
        if world.bodies.len() > self.characters.len() + 256
            || world.bodies.iter().filter(|(_, b)| !b.is_fixed()).count() != self.characters.len()
            || world.bodies.iter().any(|(_, b)| b.is_dynamic())
        {
            return false;
        }
        let query = world.broad_phase.as_query_pipeline(
            world.narrow_phase.query_dispatcher(),
            &world.bodies,
            &world.colliders,
            QueryFilter::default(),
        );
        let data = std::sync::Arc::new(QuerySnapshot {
            bodies: world.bodies.clone(),
            colliders: world.colliders.clone(),
            bvh: self.query_bvh.as_ref().unwrap_or(query.bvh).clone(),
            step: self.clock.timestep(),
        });
        let groups = self.characters.len().div_ceil(24).min(32);
        let mut jobs: Vec<_> = (0..groups)
            .map(|_| CharacterJob {
                data: data.clone(),
                actors: Vec::with_capacity(self.characters.len().div_ceil(groups)),
            })
            .collect();
        // Stripe placement order across chunks. Actors near one another
        // often have similar contact density and expensive slide paths.
        for (i, (&id, c)) in self.characters.iter().enumerate() {
            let Some(&body) = self.bodies.get(&id) else {
                return false;
            };
            let Some(rigid) = world
                .bodies
                .get(body)
                .filter(|b| b.is_enabled() && b.is_kinematic())
            else {
                return false;
            };
            let Some(&collider) = rigid.colliders().first() else {
                return false;
            };
            jobs[i % groups].actors.push(Sweep {
                id,
                body,
                collider,
                character: c.clone(),
                next: None,
            });
        }
        let results = dispatch(jobs, CharacterJob::run);
        if results.len() != groups
            || results.iter().any(|j| {
                !std::sync::Arc::ptr_eq(&data, &j.data) || j.actors.iter().any(|a| a.next.is_none())
            })
        {
            return false;
        }
        for job in results {
            for actor in job.actors {
                if let Some(next) = actor.next {
                    world.bodies[actor.body].set_next_kinematic_position(next);
                    self.characters.insert(actor.id, actor.character);
                }
            }
        }
        true
    }
}

impl PhysicsWorld3D {
    /// Add an upright capsule. Segment height is the distance between the hemisphere centers.
    pub fn add_character(&self, center: Point3D, radius: f64, segment_height: f64) -> i64 {
        let Some(center) = vector([center.x, center.y, center.z]) else {
            return 0;
        };
        let Some((shape, character)) = Character::capsule(radius, segment_height) else {
            return 0;
        };
        self.insert_colliders(
            RigidBodyBuilder::kinematic_position_based().translation(center),
            [shape],
            Some(character),
        )
    }

    /// Set the persistent desired velocity in world units per second.
    pub fn set_character_movement(&self, body: i64, velocity: Vector3D) -> bool {
        let Some(velocity) = vector([velocity.x, velocity.y, velocity.z]) else {
            return false;
        };
        self.update_character(body, |character| character.movement = velocity)
    }

    /// Configure an existing capsule with the shared authored controller
    /// settings. Resize explicitly before applying a different shape.
    pub fn configure_character(&self, body: i64, settings: &PhysicsCharacterInput3D) -> bool {
        let Some(size) = CapsuleSize::new(settings.radius, settings.segment_height) else {
            return false;
        };
        let Some(input) = settings.prepare(Pose::IDENTITY) else {
            return false;
        };
        if AirJumpOptions::new(settings.air_jumps, settings.air_jump_speed).is_none() {
            return false;
        }
        self.update(|simulation| {
            let actor = simulation.characters.get_mut(&body)?;
            if actor.size != size {
                return None;
            }
            actor.set_air_jump_options(input.air);
            simulation.character_hits_changed |= actor.apply_input(input, simulation.world.gravity);
            simulation.settings_changed = true;
            Some(())
        })
        .is_some()
    }

    pub fn character_state(&self, body: i64) -> Option<CharacterState3D> {
        self.read_character(body, |c| {
            Some(CharacterState3D {
                airborne: c.airborne_movement.to_array(),
                gravity_velocity: c.gravity_velocity.to_array(),
                platform_velocity: c.platform_velocity.to_array(),
                departure_velocity: c.departure_velocity.to_array(),
                carried: [c.carried_motion.x, c.carried_motion.y, c.carried_motion.z],
                climbing: c.climbing,
                grounded: c.flags & DOWN != 0,
                hit_wall: c.flags & SIDE != 0,
                hit_ceiling: c.flags & UP != 0,
                since_ground: c.steps_since_ground,
                buffered_jump: c.buffered_jump.as_ref().map(|q| QueuedJump3D {
                    speed: q.speed,
                    seconds: q.seconds,
                    waited: q.waited_steps,
                    released: q.released,
                }),
                release_open: c.jump_release_open,
                jumps: c.jump_count,
                air_used: c.air.used,
                air_count: c.air.count,
                wall_normal: c.wall.normal.map(|n| n.to_array()),
                wall_sliding: c.wall.sliding,
                wall_count: c.wall.jump_count,
                wall_push: c.wall.push.to_array(),
                wall_lock: c.wall.lock_seconds,
            })
        })
    }

    /// Restore only at a completed step boundary after the body and its
    /// support have been created in this world. Reject missing supports.
    pub fn restore_character_state(
        &self,
        body: i64,
        support: i64,
        state: &CharacterState3D,
    ) -> bool {
        if !state.valid() || (support != 0 && (!state.grounded || support == body)) {
            return false;
        }
        self.update(|simulation| {
            if support != 0 && !simulation.bodies.contains_key(&support) {
                return None;
            }
            let c = simulation.characters.get_mut(&body)?;
            c.airborne_movement = Vector::from_array(state.airborne);
            c.gravity_velocity = Vector::from_array(state.gravity_velocity);
            c.platform_velocity = Vector::from_array(state.platform_velocity);
            c.departure_velocity = Vector::from_array(state.departure_velocity);
            let [x, y, z] = state.carried;
            c.carried_motion = Vector3D::new(x, y, z);
            c.climbing = state.climbing;
            c.flags = (i64::from(state.grounded) * DOWN)
                | (i64::from(state.hit_wall) * SIDE)
                | (i64::from(state.hit_ceiling) * UP);
            c.support = support;
            c.steps_since_ground = state.since_ground;
            c.buffered_jump = state.buffered_jump.map(|q| BufferedJump {
                speed: q.speed,
                seconds: q.seconds,
                waited_steps: q.waited,
                released: q.released,
            });
            c.jump_release_open = state.release_open;
            c.jump_count = state.jumps;
            c.air.used = state.air_used;
            c.air.count = state.air_count;
            c.air.launched_since_step = false;
            c.wall.normal = state.wall_normal.map(Vector::from_array);
            c.wall.sliding = state.wall_sliding;
            c.wall.jump_count = state.wall_count;
            c.wall.push = Vector::from_array(state.wall_push);
            c.wall.lock_seconds = state.wall_lock;
            c.wall.launch = false;
            c.hits.clear();
            c.reports.clear();
            Some(())
        })
        .is_some()
    }

    pub fn set_character_gravity(&self, body: i64, gravity: Vector3D) -> bool {
        let Some(gravity) = vector([gravity.x, gravity.y, gravity.z]) else {
            return false;
        };
        self.update_selectively(|simulation| {
            let character = simulation.characters.get_mut(&body)?;
            character.follows_world_gravity = false;
            character.update_gravity(gravity);
            simulation.settings_changed = true;
            Some((true, false))
        })
        .is_some()
    }

    pub fn set_character_mid_air_control(&self, body: i64, enabled: bool) -> bool {
        self.update_character(body, |character| character.mid_air_control = enabled)
    }

    /// Retain the last step's horizontal and upward platform velocity on leaving it.
    pub fn set_character_inherit_platform_velocity(&self, body: i64, enabled: bool) -> bool {
        self.update_character(body, |character| {
            character.set_platform_inheritance(enabled)
        })
    }

    /// Configure falling speed on walls, horizontal wall jump speed and its input lock.
    pub fn set_character_wall_options(&self, body: i64, slide: f64, jump: f64, lock: f64) -> bool {
        let Some(options) = WallOptions::new(slide, jump, lock) else {
            return false;
        };
        self.update_character(body, |character| character.wall.configure(options))
    }

    /// Switch between normal motion and collision-constrained climbing velocity.
    pub fn set_character_climbing(&self, body: i64, enabled: bool) -> bool {
        self.update_selectively(|simulation| {
            let character = simulation.characters.get_mut(&body)?;
            Some(((), character.set_climbing(enabled)))
        })
        .is_some()
    }

    pub fn character_climbing(&self, body: i64) -> bool {
        self.read_character(body, |character| character.climbing)
    }

    /// Resize a character in place, keeping the bottom of its collider at the same world height.
    /// A blocked resize leaves the pose, collider and controller state unchanged.
    pub fn set_character_shape(&self, body: i64, radius: f64, segment_height: f64) -> bool {
        let Some(size) = CapsuleSize::new(radius, segment_height) else {
            return false;
        };
        self.update_selectively(|simulation| {
            let changed = simulation.resize_character(body, size)?;
            Some(((), changed))
        })
        .is_some()
    }

    /// Override only the stair sweep. Zero disables stepping, while None
    /// restores the standard quarter-height step for the current capsule.
    pub fn set_character_step_height(&self, body: i64, height: Option<f64>) -> bool {
        if height.is_some_and(|h| h < 0. || !(h as f32).is_finite()) {
            return false;
        }
        self.update_character(body, |character| {
            let capsule = character.size;
            let step = height.map_or((capsule.segment_height + 2. * capsule.radius) * 0.25, |h| {
                h as f32
            });
            character.controller.autostep = autostep(step, character.min_step_width);
        })
    }

    /// Set stair and ground-snap distances, slope limit in degrees, and pushing mass.
    pub fn set_character_options(
        &self,
        body: i64,
        step_height: f64,
        snap_distance: f64,
        max_slope: f64,
        push_mass: f64,
    ) -> bool {
        if !(0.0..90.0).contains(&max_slope) {
            return false;
        }
        let [step_height, snap_distance, push_mass] =
            [step_height, snap_distance, push_mass].map(|value| value as f32);
        if ![step_height, snap_distance, push_mass]
            .into_iter()
            .all(|value| value.is_finite() && value >= 0.0)
        {
            return false;
        }
        let slope = max_slope.to_radians() as f32;
        self.update_character(body, |character| {
            character.controller.autostep = autostep(step_height, character.min_step_width);
            character.controller.snap_to_ground =
                (snap_distance > 0.0).then_some(CharacterLength::Absolute(snap_distance));
            character.controller.max_slope_climb_angle = slope;
            character.controller.min_slope_slide_angle = slope;
            character.push_mass = push_mass;
        })
    }

    pub fn jump_character(&self, body: i64, speed: f64) -> bool {
        self.request_character_jump(body, speed, 0.0, 0.0)
    }

    /// Set the air-jump allowance and speed. Zero speed uses the requested jump speed.
    pub fn set_character_air_jumps(&self, body: i64, count: i64, speed: f64) -> bool {
        let Some(options) = AirJumpOptions::new(count, speed) else {
            return false;
        };
        self.update_selectively(|simulation| {
            let character = simulation.characters.get_mut(&body)?;
            Some(((), character.set_air_jump_options(options)))
        })
        .is_some()
    }

    /// Jump from support, within the grace window, from a wall, or using an air jump.
    /// Both windows are measured in simulated seconds. A newer accepted request replaces a queued one.
    pub fn request_character_jump(
        &self,
        body: i64,
        speed: f64,
        buffer_seconds: f64,
        coyote_seconds: f64,
    ) -> bool {
        let speed = speed as f32;
        if !(speed.is_finite() && speed > 0.0)
            || ![buffer_seconds, coyote_seconds]
                .into_iter()
                .all(|seconds| seconds.is_finite() && seconds >= 0.0)
        {
            return false;
        }
        self.update_selectively(|simulation| {
            let timestep = simulation.clock.timestep();
            let character = simulation.characters.get(&body)?;
            if character.climbing
                || (character.air.options.limit > 0 && character.air.launched_since_step)
            {
                return None;
            }
            let in_grace = coyote_seconds > 0.0
                && character
                    .steps_since_ground
                    .is_some_and(|steps| steps as f64 * timestep <= coyote_seconds);
            let ground_jump = character.flags & DOWN != 0 || in_grace;
            let wall = if !ground_jump && character.wall.can_jump() {
                simulation.contact_character_wall(body)
            } else {
                None
            };
            let character = simulation.characters.get_mut(&body)?;
            if ground_jump {
                character.launch_jump(speed);
                Some(((), true))
            } else if let Some(normal) = wall {
                character.launch_wall_jump(speed, normal);
                Some(((), true))
            } else if character.air.remaining() > 0 {
                character.launch_air_jump(speed);
                Some(((), true))
            } else if buffer_seconds > 0.0 {
                character.buffered_jump = Some(BufferedJump {
                    speed,
                    seconds: buffer_seconds,
                    waited_steps: 0,
                    released: false,
                });
                Some(((), false))
            } else {
                None
            }
        })
        .is_some()
    }

    /// Shorten the newest accepted jump once, including a jump still in the buffer.
    pub fn release_character_jump(&self, body: i64, factor: f64) -> bool {
        if !(0.0..1.0).contains(&factor) {
            return false;
        }
        let factor = factor as f32;
        self.update_selectively(|simulation| {
            let character = simulation.characters.get_mut(&body)?;
            if let Some(pending) = &mut character.buffered_jump {
                if pending.released {
                    return None;
                }
                pending.speed *= factor;
                pending.released = true;
                return Some(((), false));
            }
            if !character.jump_release_open || character.gravity_velocity.y <= 0.0 {
                return None;
            }
            character.gravity_velocity.y *= factor;
            character.jump_release_open = false;
            Some(((), true))
        })
        .is_some()
    }

    pub fn teleport_character(&self, body: i64, center: Point3D) -> bool {
        let Some(center) = vector([center.x, center.y, center.z]) else {
            return false;
        };
        self.update(|simulation| {
            let character = simulation.characters.get_mut(&body)?;
            let handle = *simulation.bodies.get(&body)?;
            simulation
                .world
                .bodies
                .get_mut(handle)?
                .set_position(Pose::from_translation(center), true);
            character.set_climbing(false);
            character.gravity_velocity = Vector::ZERO;
            character.airborne_movement = character.movement;
            character.platform_velocity = Vector::ZERO;
            character.carried_motion = Vector3D::default();
            character.departure_velocity = Vector::ZERO;
            character.flags = 0;
            character.support = 0;
            character.steps_since_ground = None;
            character.buffered_jump = None;
            character.jump_release_open = false;
            character.jump_count = 0;
            character.air.used = 0;
            character.air.count = 0;
            character.air.launched_since_step = false;
            character.wall.clear();
            character.wall.jump_count = 0;
            simulation.character_hits_changed |= !character.reports.is_empty();
            character.reports.clear();
            simulation.snap_pose_history(body, Pose::from_translation(center));
            simulation.invalidate_query_bvh();
            Some(())
        })
        .is_some()
    }

    /// Check the live character table, not just the rigid body's kinematic flag.
    pub fn is_character(&self, body: i64) -> bool {
        self.read_character(body, |_| true)
    }

    pub fn character_grounded(&self, body: i64) -> bool {
        self.character_collisions(body) & DOWN != 0
    }

    pub fn character_hit_wall(&self, body: i64) -> bool {
        self.character_collisions(body) & SIDE != 0
    }

    pub fn character_hit_ceiling(&self, body: i64) -> bool {
        self.character_collisions(body) & UP != 0
    }

    /// The horizontal normal of the current airborne wall contact, or zero.
    pub fn character_wall_normal(&self, body: i64) -> Vector3D {
        self.read_character(body, |character| {
            as_vector(character.wall.normal.unwrap_or_default())
        })
    }

    pub fn character_wall_sliding(&self, body: i64) -> bool {
        self.read_character(body, |character| character.wall.sliding)
    }

    pub fn character_wall_jump_count(&self, body: i64) -> i64 {
        self.read_character(body, |character| character.wall.jump_count)
    }

    /// The last step's side (1), above (2), and ground (4) flags.
    pub fn character_collisions(&self, body: i64) -> i64 {
        self.read_character(body, |character| character.flags)
    }

    /// The body supporting this character after its last move, or zero.
    pub fn character_support(&self, body: i64) -> i64 {
        self.read_character(body, |character| character.support)
    }

    /// Motion applied by kinematic supports in the latest completed step batch.
    pub fn character_carried_motion(&self, body: i64) -> Vector3D {
        self.read_character(body, |character| character.carried_motion)
    }

    /// Number of jumps initiated since the character was created or teleported.
    pub fn character_jump_count(&self, body: i64) -> i64 {
        self.read_character(body, |character| character.jump_count)
    }

    pub fn character_air_jumps_left(&self, body: i64) -> i64 {
        self.read_character(body, |character| character.air.remaining())
    }

    pub fn character_air_jump_count(&self, body: i64) -> i64 {
        self.read_character(body, |character| character.air.count)
    }

    /// Enable shape-hit snapshots for a character. Reporting is disabled initially.
    pub fn set_character_hit_reports(&self, body: i64, enabled: bool) -> bool {
        self.update(|simulation| {
            let character = simulation.characters.get_mut(&body)?;
            character.report_hits = enabled;
            if !enabled {
                simulation.character_hits_changed |= !character.reports.is_empty();
                character.reports.clear();
            }
            Some(())
        })
        .is_some()
    }

    /// Read the shape hits from the latest completed step or batch, in sweep order.
    pub fn character_hits(&self, body: i64) -> Vec<PhysicsContact3D> {
        let read = || {
            let state = self.0.as_ref()?;
            state.character_hits_changed.track();
            let simulation = state.state.try_borrow().ok()?;
            simulation
                .characters
                .get(&body)
                .map(|character| character.reports.clone())
        };
        read().unwrap_or_default()
    }

    fn update_character(&self, body: i64, edit: impl FnOnce(&mut Character)) -> bool {
        self.update(|simulation| {
            edit(simulation.characters.get_mut(&body)?);
            Some(())
        })
        .is_some()
    }

    fn read_character<T: Default>(&self, body: i64, read: impl FnOnce(&Character) -> T) -> T {
        let value = || {
            let state = self.0.as_ref()?;
            state.changed.track();
            state
                .state
                .try_borrow()
                .ok()?
                .characters
                .get(&body)
                .map(read)
        };
        value().unwrap_or_default()
    }
}

impl Simulation {
    fn contact_character_wall(&mut self, id: i64) -> Option<Vector> {
        self.prepare_query_bvh();
        let character = self.characters.get(&id)?;
        let handle = *self.bodies.get(&id)?;
        let body = self
            .world
            .bodies
            .get(handle)
            .filter(|body| body.is_enabled())?;
        let collider = self.world.colliders.get(*body.colliders().first()?)?;
        let query = self.query_pipeline(
            QueryFilter::default()
                .exclude_sensors()
                .exclude_rigid_body(handle)
                .groups(collider.collision_groups()),
        );
        character.wall_contact(
            &query,
            collider.shape(),
            *body.position(),
            character.movement,
        )
    }

    fn resize_character(&mut self, id: i64, size: CapsuleSize) -> Option<bool> {
        let character = self.characters.get(&id)?;
        let handle = *self.bodies.get(&id)?;
        let body = self
            .world
            .bodies
            .get(handle)
            .filter(|body| body.is_enabled())?;
        let [collider_handle] = *body.colliders() else {
            return None;
        };
        let collider = self
            .world
            .colliders
            .get(collider_handle)
            .filter(|collider| collider.is_enabled())?;
        if character.size == size {
            return Some(false);
        }

        let local = *collider.position_wrt_parent()?;
        let groups = collider.collision_groups();
        let old_pose = *body.position();
        let centered = Pose::from_parts(Vector::ZERO, old_pose.rotation) * local;
        let old_min = collider.shape().compute_aabb(&centered).mins.y;
        let shape = size.shape();
        let new_min = shape.compute_aabb(&centered).mins.y;
        let pose = Pose::from_parts(
            old_pose.translation + Vector::Y * (old_min - new_min),
            old_pose.rotation,
        );
        let collider_pose = pose * local;
        let bounds = shape.compute_aabb(&collider_pose);
        if !bounds.mins.is_finite() || !bounds.maxs.is_finite() {
            return None;
        }

        self.prepare_query_bvh();
        let filter = QueryFilter::default()
            .exclude_sensors()
            .exclude_rigid_body(handle)
            .groups(groups);
        let blocked = self
            .query_pipeline(filter)
            .intersect_shape(collider_pose, shape.as_ref())
            .any(|(_, other)| {
                // Intersection can include a resting touch. Only penetration
                // deeper than roundoff prevents the change of shape.
                match contact(
                    &collider_pose,
                    shape.as_ref(),
                    other.position(),
                    other.shape(),
                    0.0,
                ) {
                    Ok(Some(hit)) => !hit.dist.is_finite() || hit.dist < -1e-6,
                    Ok(None) => false,
                    Err(_) => true,
                }
            });
        if blocked {
            return None;
        }

        let character = self.characters.get_mut(&id)?;
        let body = self.world.bodies.get_mut(handle)?;
        let collider = self.world.colliders.get_mut(collider_handle)?;
        collider.set_shape(shape);
        body.set_position(pose, true);
        body.recompute_mass_properties_from_colliders(&self.world.colliders);
        character.size = size;
        character.skin = size.skin();
        character.min_step_width = size.radius;
        character.controller.offset = CharacterLength::Absolute(character.skin);
        if let Some(step) = &mut character.controller.autostep {
            step.min_width = CharacterLength::Absolute(size.radius);
        }
        self.snap_pose_history(id, pose);
        self.invalidate_query_bvh();
        self.mass_changed = true;
        Some(true)
    }

    pub(super) fn begin_character_batch(&mut self) {
        for character in self.characters.values_mut() {
            self.character_hits_changed |= !character.reports.is_empty();
            character.reports.clear();
            character.carried_motion = Vector3D::default();
        }
    }

    pub(super) fn prepare_character_step(&mut self, executor: Option<Dispatch<'_>>) {
        if self.characters.is_empty() {
            return;
        }
        self.prepare_query_bvh();
        if let Some(executor) = executor
            && self.concurrent_sweeps(executor)
        {
            return;
        }
        let world = &mut self.world;
        let timestep = self.clock.timestep();
        for (id, character) in &mut self.characters {
            let Some(&body) = self.bodies.get(id) else {
                continue;
            };
            let Some(rigid) = world.bodies.get(body).filter(|rigid| rigid.is_enabled()) else {
                continue;
            };
            let Some(collider) = rigid
                .colliders()
                .first()
                .and_then(|handle| world.colliders.get(*handle))
            else {
                continue;
            };
            let pose = *rigid.position();
            let groups = collider.collision_groups();
            let shape = collider.shared_shape().clone();
            let filter = QueryFilter::default()
                .exclude_sensors()
                .exclude_rigid_body(body)
                .groups(groups);
            let dispatcher = world.narrow_phase.query_dispatcher();
            let mut query = if let Some(bvh) = &self.query_bvh {
                QueryPipelineMut {
                    dispatcher,
                    bvh,
                    bodies: &mut world.bodies,
                    colliders: &mut world.colliders,
                    filter,
                }
            } else {
                world.broad_phase.as_query_pipeline_mut(
                    dispatcher,
                    &mut world.bodies,
                    &mut world.colliders,
                    filter,
                )
            };
            let report_start = character.reports.len();
            let next = character.move_step(&mut query, &*shape, pose, timestep);
            self.character_hits_changed |= !character.reports.is_empty();
            if character.reports.len() > report_start
                && self.transitions.listens_for(*id, Transition::ShapeHit)
            {
                for &hit in &character.reports[report_start..] {
                    self.transitions.report_shape_hit(*id, hit);
                }
            }
            if let Some(rigid) = world.bodies.get_mut(body) {
                rigid.set_next_kinematic_position(next);
            }
        }
    }

    pub(super) fn forget_character_body(&mut self, body: i64) {
        self.character_hits_changed |= self
            .characters
            .remove(&body)
            .is_some_and(|character| !character.reports.is_empty());
        for character in self.characters.values_mut() {
            if character.support == body {
                character.leave_support();
            }
            let count = character.reports.len();
            character.reports.retain(|point| point.body != body);
            self.character_hits_changed |= character.reports.len() != count;
        }
    }

    pub(super) fn clear_characters(&mut self) {
        self.character_hits_changed |= self
            .characters
            .values()
            .any(|character| !character.reports.is_empty());
        self.characters.clear();
    }
}

impl Character {
    pub(super) fn capsule(radius: f64, segment_height: f64) -> Option<(ColliderBuilder, Self)> {
        let size = CapsuleSize::new(radius, segment_height)?;
        let height = size.segment_height + 2.0 * size.radius;
        let skin = size.skin();
        let min_step_width = size.radius;
        Some((
            ColliderBuilder::new(size.shape()),
            Self {
                size,
                controller: KinematicCharacterController {
                    offset: CharacterLength::Absolute(skin),
                    autostep: autostep(height * 0.25, min_step_width),
                    ..Default::default()
                },
                gravity: Vector::ZERO,
                follows_world_gravity: true,
                movement: Vector::ZERO,
                airborne_movement: Vector::ZERO,
                gravity_velocity: Vector::ZERO,
                platform_velocity: Vector::ZERO,
                carried_motion: Vector3D::default(),
                departure_velocity: Vector::ZERO,
                inherit_platform_velocity: false,
                mid_air_control: true,
                climbing: false,
                skin,
                min_step_width,
                push_mass: 1.0,
                flags: 0,
                support: 0,
                steps_since_ground: None,
                buffered_jump: None,
                jump_release_open: false,
                jump_count: 0,
                air: AirJumps::default(),
                wall: WallMotion::default(),
                hits: Vec::new(),
                queries: None,
                report_hits: false,
                reports: Vec::new(),
            },
        ))
    }

    pub(super) fn apply_input(&mut self, input: CharacterInput, world_gravity: Vector) -> bool {
        self.movement = input.movement;
        self.mid_air_control = input.mid_air_control;
        self.set_platform_inheritance(input.inherit_platform_velocity);
        self.wall.configure(input.wall);
        self.follows_world_gravity = input.gravity.is_none();
        self.update_gravity(input.gravity.unwrap_or(world_gravity));
        let defaults = KinematicCharacterController::default();
        self.controller.autostep = autostep(input.step_height, self.min_step_width);
        self.controller.snap_to_ground = input
            .snap_distance
            .map_or(defaults.snap_to_ground, |distance| {
                (distance > 0.0).then_some(CharacterLength::Absolute(distance))
            });
        self.controller.max_slope_climb_angle =
            input.slope.unwrap_or(defaults.max_slope_climb_angle);
        self.controller.min_slope_slide_angle =
            input.slope.unwrap_or(defaults.min_slope_slide_angle);
        self.push_mass = input.push_mass;
        self.report_hits = input.report_hits;
        if !input.report_hits && !self.reports.is_empty() {
            self.reports.clear();
            return true;
        }
        false
    }

    pub(super) fn set_air_jump_options(&mut self, options: AirJumpOptions) -> bool {
        std::mem::replace(&mut self.air.options, options) != options
    }

    pub(super) fn reframe(&mut self, delta: Pose) {
        self.movement = delta.rotation * self.movement;
        self.airborne_movement = delta.rotation * self.airborne_movement;
        self.gravity_velocity = delta.rotation * self.gravity_velocity;
        self.platform_velocity = delta.rotation * self.platform_velocity;
        self.departure_velocity = delta.rotation * self.departure_velocity;
        self.wall.reframe(delta.rotation);
        self.hits.clear();
    }

    pub(super) fn update_gravity(&mut self, gravity: Vector) {
        self.gravity = gravity;
        if gravity == Vector::ZERO {
            self.gravity_velocity = Vector::ZERO;
            self.jump_release_open = false;
        }
    }

    fn set_platform_inheritance(&mut self, enabled: bool) {
        self.inherit_platform_velocity = enabled;
        if !enabled {
            self.departure_velocity = Vector::ZERO;
        }
    }

    fn inherit_departure(&mut self, velocity: Vector) {
        if self.inherit_platform_velocity && !self.climbing {
            self.departure_velocity = Vector::new(velocity.x, velocity.y.max(0.0), velocity.z);
        }
    }

    fn leave_support(&mut self) {
        if self.flags & DOWN != 0 {
            self.inherit_departure(self.platform_velocity);
        }
        self.flags &= !DOWN;
        self.support = 0;
        self.platform_velocity = Vector::ZERO;
    }

    fn set_climbing(&mut self, enabled: bool) -> bool {
        if self.climbing == enabled {
            return false;
        }
        self.climbing = enabled;
        self.gravity_velocity = Vector::ZERO;
        self.movement = Vector::ZERO;
        self.airborne_movement = Vector::ZERO;
        self.platform_velocity = Vector::ZERO;
        self.departure_velocity = Vector::ZERO;
        self.buffered_jump = None;
        self.jump_release_open = false;
        self.wall.clear();
        self.steps_since_ground = None;
        true
    }

    fn launch_jump(&mut self, speed: f32) {
        self.gravity_velocity.y = speed;
        self.jump_release_open = speed > 0.0;
        self.airborne_movement = self.movement;
        self.leave_support();
        self.steps_since_ground = None;
        self.buffered_jump = None;
        self.jump_count = self.jump_count.saturating_add(1);
        self.air.launched_since_step = true;
    }

    fn launch_air_jump(&mut self, requested_speed: f32) {
        let speed = if self.air.options.speed > 0.0 {
            self.air.options.speed
        } else {
            requested_speed
        };
        let horizontal = self.airborne_movement;
        self.launch_jump(speed);
        self.airborne_movement = horizontal;
        self.air.used += 1;
        self.air.count = self.air.count.saturating_add(1);
    }

    fn launch_wall_jump(&mut self, speed: f32, normal: Vector) {
        self.launch_jump(speed);
        self.departure_velocity = Vector::ZERO;
        self.airborne_movement = self.wall.start_jump(normal);
    }

    fn wall_contact(
        &self,
        query: &QueryPipeline<'_>,
        shape: &dyn Shape,
        pose: Pose,
        movement: Vector,
    ) -> Option<Vector> {
        if self.climbing || self.flags & DOWN != 0 {
            return None;
        }
        self.wall.contact(
            query,
            shape,
            pose,
            self.skin,
            self.controller.max_slope_climb_angle.cos(),
            movement,
        )
    }

    fn advance_jump_windows(&mut self, timestep: f64, wall: Option<Vector>) {
        if let Some(mut pending) = self.buffered_jump.take() {
            if self.flags & DOWN != 0 {
                self.launch_jump(pending.speed);
                self.jump_release_open &= !pending.released;
            } else if self.wall.can_jump()
                && let Some(normal) = wall
            {
                self.launch_wall_jump(pending.speed, normal);
                self.jump_release_open &= !pending.released;
            } else {
                pending.waited_steps = pending.waited_steps.saturating_add(1);
                // A request can still use support reached exactly at the expiry boundary.
                if pending.waited_steps as f64 * timestep <= pending.seconds {
                    self.buffered_jump = Some(pending);
                }
            }
        }
        self.steps_since_ground = self.steps_since_ground.map(|steps| steps.saturating_add(1));
    }

    fn move_step(
        &mut self,
        queries: &mut QueryPipelineMut<'_>,
        shape: &dyn Shape,
        pose: Pose,
        timestep: f64,
    ) -> Pose {
        let (next, landing) = self.sweep(queries.as_ref(), shape, pose, timestep);
        let dt = timestep as f32;
        let solve_impulses = self.push_mass > 0.0
            && self.hits.iter().any(|hit| {
                queries
                    .colliders
                    .get(hit.handle)
                    .and_then(|collider| collider.parent())
                    .and_then(|handle| queries.bodies.get(handle))
                    .is_some_and(|body| body.is_dynamic())
            });
        if self.report_hits {
            self.report_movement(queries, shape, dt, landing, solve_impulses);
        } else if solve_impulses {
            self.controller.solve_character_collision_impulses(
                dt,
                queries,
                shape,
                self.push_mass,
                &self.hits,
            );
        }
        next
    }

    fn sweep(
        &mut self,
        queries: QueryPipeline<'_>,
        shape: &dyn Shape,
        pose: Pose,
        timestep: f64,
    ) -> (Pose, Option<(ColliderHandle, ShapeCastHit)>) {
        let dt = timestep as f32;
        let wall = self.wall_contact(&queries, shape, pose, self.movement);
        self.advance_jump_windows(timestep, wall);
        self.air.launched_since_step = false;
        let was_grounded = self.flags & DOWN != 0;
        let previous_platform_velocity = std::mem::take(&mut self.platform_velocity);
        self.hits.clear();
        self.flags = 0;
        self.support = 0;
        if self.climbing || was_grounded || self.mid_air_control || self.gravity == Vector::ZERO {
            self.airborne_movement = self.movement;
        }
        if !self.climbing {
            self.gravity_velocity += self.gravity * dt;
        }
        let push = self.wall.take_push(timestep);
        let input = push.unwrap_or(self.airborne_movement);
        let mut velocity = input + self.gravity_velocity + self.departure_velocity;
        self.wall.sliding = false;
        if push.is_none()
            && let Some(limit) = self.wall.slide_limit(wall, self.movement)
            && velocity.y < 0.0
        {
            let slowed = velocity.y.max(-limit);
            if self.gravity_velocity.y < 0.0 {
                // Downward input may also be capped without turning gravity into lift.
                self.gravity_velocity.y = (self.gravity_velocity.y + slowed - velocity.y).min(0.0);
            }
            velocity.y = slowed;
            self.wall.sliding = true;
        }
        let desired = velocity * dt;
        if !desired.is_finite() {
            self.gravity_velocity = Vector::ZERO;
            self.departure_velocity = Vector::ZERO;
            self.jump_release_open = false;
            return (pose, None);
        }
        let controller = if self.climbing {
            KinematicCharacterController {
                autostep: None,
                snap_to_ground: None,
                ..self.controller
            }
        } else {
            self.controller
        };
        let mut stair_landing = None;
        let mut carried = Vector3D::default();
        let mut next = {
            // Long horizontal sweeps on a triangulated grade can redirect an
            // entire stride along a single edge normal. Bound the distance over
            // which any one contact can lift the capsule, with a fixed work cap.
            let count = if was_grounded && !self.climbing && desired.y <= 0.0 {
                ((desired.x.hypot(desired.z) / self.size.radius).ceil() as usize).clamp(1, 16)
            } else {
                1
            };
            let mut next = pose;
            for _ in 0..count {
                let pose = next;
                let start = self.hits.len();
                let desired = desired / count as f32;
                // KCC uses its dt for last-step platform velocity. Carry is computed
                // below from the actual upcoming kinematic transform instead.
                let moved = controller.move_shape(0.0, &queries, shape, &pose, desired, |hit| {
                    self.hits.push(hit);
                });
                let tangent = Vector::new(desired.x, 0.0, desired.z);
                let horizontal = Vector::new(moved.translation.x, 0.0, moved.translation.z);
                let floor = self.controller.max_slope_climb_angle.cos();
                // The first cast can advance by a fraction of the skin before
                // repeated floor hits stall the rest of the requested stride.
                let contacts = &self.hits[start..];
                let stalled = horizontal.length_squared() <= 1.0e-10
                    || (contacts.len() > 1
                        && horizontal.length_squared() <= self.skin * self.skin
                        && horizontal.length_squared() < tangent.length_squared() * 0.25);
                let moved = if was_grounded
                    && desired.y <= 0.0
                    && tangent.length_squared() > 1.0e-10
                    && stalled
                    && !contacts.is_empty()
                    && contacts.iter().all(|contact| {
                        let n = contact.hit.normal1;
                        n.y >= floor || n.dot(tangent) >= -1.0e-5 * tangent.length()
                    }) {
                    // At a wall/floor seam a zero-time skin hit can persist
                    // while moving parallel to, or away from, the wall.
                    // Keep the full query and a positive offset. Never
                    // discard an opposing wall or bypass a closed corner.
                    self.hits.truncate(start);
                    KinematicCharacterController {
                        offset: CharacterLength::Absolute(self.skin * 0.125),
                        snap_to_ground: None,
                        ..controller
                    }
                    .move_shape(0.0, &queries, shape, &pose, tangent, |hit| {
                        self.hits.push(hit);
                    })
                } else {
                    moved
                };
                // Rapier slides even pure gravity along a supporting plane.
                // At rest keep the contact point, but still run support queries
                // and apply moving-platform carry below.
                if was_grounded
                    && !self.climbing
                    && tangent == Vector::ZERO
                    && self.airborne_movement == Vector::ZERO
                    && desired.y < 0.0
                    && self.hits.len() > start
                    && self.hits[start..].iter().all(|h| h.hit.normal1.y >= floor)
                {
                    // Preserve settling and positive skin clearance. Discard only
                    // the slide after the first contact with the support.
                    let hit_y = self.hits[start].translation_applied.y;
                    next = pose.append_translation(Vector::Y * moved.translation.y.max(hit_y));
                    break;
                }
                next = pose.append_translation(moved.translation);
                if moved.translation.length_squared() < 1.0e-10 {
                    break;
                }
            }
            if !self.climbing
                && was_grounded
                && desired.y <= 0.0
                && let Some((stepped, landing)) = self.try_stair(
                    &queries,
                    shape,
                    pose,
                    desired,
                    next.translation - pose.translation,
                )
            {
                next = stepped;
                self.hits.clear();
                stair_landing = landing;
            }
            if desired.y <= 0.0
                && let Some(support) = self.find_support(&queries, shape, &next)
            {
                self.flags |= DOWN;
                self.support = support.user_data as i64;
                if !self.climbing
                    && let Some(handle) = support.parent()
                    && let Some(platform) = queries
                        .bodies
                        .get(handle)
                        .filter(|body| body.is_kinematic())
                {
                    let offset = platform
                        .position()
                        .inverse_transform_point(next.translation);
                    let carry = platform.next_position().transform_point(offset) - next.translation;
                    if carry.is_finite() && carry.length_squared() > 1e-10 {
                        let exclude_platform =
                            |_, collider: &Collider| collider.parent() != Some(handle);
                        let rider_filter = QueryFilter {
                            predicate: Some(&exclude_platform),
                            ..queries.filter
                        };
                        let rider_queries = QueryPipeline {
                            filter: rider_filter,
                            ..queries
                        };
                        let carry_controller = KinematicCharacterController {
                            autostep: None,
                            snap_to_ground: None,
                            ..self.controller
                        };
                        let adjusted = carry_controller.move_shape(
                            0.0,
                            &rider_queries,
                            shape,
                            &next,
                            carry,
                            |hit| {
                                self.hits.push(hit);
                            },
                        );
                        let before_carry = next.translation;
                        next = next.append_translation(adjusted.translation);
                        carried = Vector3D::new(
                            f64::from(next.translation.x) - f64::from(before_carry.x),
                            f64::from(next.translation.y) - f64::from(before_carry.y),
                            f64::from(next.translation.z) - f64::from(before_carry.z),
                        );
                        if carry.y < 0.0 && adjusted.translation.y - carry.y > self.skin {
                            self.flags &= !DOWN;
                            self.support = 0;
                        } else {
                            let velocity = adjusted.translation / dt;
                            if velocity.is_finite() {
                                self.platform_velocity = velocity;
                            }
                        }
                    }
                }
            }
            next
        };
        let floor = self.controller.max_slope_climb_angle.cos();
        for hit in &self.hits {
            let normal = hit.hit.normal1;
            if normal.y < -0.5 {
                self.flags |= UP;
            } else if normal.y < floor {
                self.flags |= SIDE;
            }
            for velocity in [&mut self.gravity_velocity, &mut self.departure_velocity] {
                let into = velocity.dot(normal);
                if into < 0.0 {
                    *velocity -= normal * into;
                }
            }
        }
        if !self.climbing && self.flags & DOWN != 0 {
            self.air.used = 0;
            self.departure_velocity = Vector::ZERO;
            self.steps_since_ground = Some(0);
            if self.gravity_velocity.y <= 0.0 {
                // Resolve the support reaction before the next tick. Otherwise
                // projecting vertical gravity along a ramp or into a wall leaves
                // a persistent lateral velocity, even after input stops.
                if self.gravity.x == 0.0 && self.gravity.z == 0.0 {
                    self.gravity_velocity = Vector::ZERO;
                } else {
                    self.gravity_velocity.y = 0.0;
                }
            }
        } else if was_grounded {
            self.inherit_departure(previous_platform_velocity);
        }
        if self.flags & (UP | DOWN) != 0 || self.gravity_velocity.y <= 0.0 {
            self.jump_release_open = false;
        }
        if !next.translation.is_finite() {
            next.translation = pose.translation;
        } else {
            self.carried_motion = Vector3D::new(
                self.carried_motion.x + carried.x,
                self.carried_motion.y + carried.y,
                self.carried_motion.z + carried.z,
            );
        }
        if self.flags & (SIDE | DOWN) != 0 {
            self.wall.stop_push();
        }
        self.wall.normal = self.wall_contact(&queries, shape, next, input);
        self.wall.sliding &= self.wall.normal.is_some();
        (next, stair_landing)
    }

    fn report_movement(
        &mut self,
        queries: &mut QueryPipelineMut<'_>,
        shape: &dyn Shape,
        dt: f32,
        stair_landing: Option<(ColliderHandle, ShapeCastHit)>,
        solve_impulses: bool,
    ) {
        if let Some((handle, hit)) = stair_landing
            && let Some(collider) = queries.colliders.get(handle)
            && let Some(report) = shape_hit_report(collider.user_data as i64, hit, Vector::ZERO)
        {
            self.reports.push(report);
        }

        for hit in &self.hits {
            let target = queries
                .colliders
                .get(hit.handle)
                .map(|collider| (collider.user_data as i64, collider.parent()));
            let momentum = |queries: &QueryPipelineMut<'_>| {
                let body = queries.bodies.get(target?.1?)?;
                body.is_dynamic().then(|| (body.linvel(), body.mass()))
            };
            let before = if solve_impulses {
                momentum(queries)
            } else {
                None
            };
            if solve_impulses {
                // Keep Rapier's per-hit solve order. Measure the struck body's
                // momentum around just this solve, before the rigid-body step.
                self.controller.solve_character_collision_impulses(
                    dt,
                    queries,
                    shape,
                    self.push_mass,
                    std::iter::once(hit),
                );
            }
            let impulse = before
                .and_then(|(before, mass)| {
                    momentum(queries).map(|(after, _)| (before - after) * mass)
                })
                .unwrap_or(Vector::ZERO);
            if let Some((body, _)) = target
                && let Some(point) = shape_hit_report(body, hit.hit, impulse)
            {
                self.reports.push(point);
            }
        }
    }

    fn try_stair(
        &self,
        queries: &QueryPipeline<'_>,
        shape: &dyn Shape,
        pose: Pose,
        desired: Vector,
        moved: Vector,
    ) -> Option<(Pose, Option<(ColliderHandle, ShapeCastHit)>)> {
        let autostep = self.controller.autostep?;
        let CharacterLength::Absolute(height) = autostep.max_height else {
            return None;
        };
        let horizontal = Vector::new(desired.x, 0.0, desired.z);
        let direction = horizontal.try_normalize()?;
        let distance = horizontal.length();
        if distance - moved.dot(direction) <= self.skin {
            return None;
        }
        let floor = self.controller.max_slope_climb_angle.cos();
        if !self.hits.iter().any(|hit| {
            hit.hit.normal1.y < floor
                && queries
                    .colliders
                    .get(hit.handle)
                    .and_then(|collider| collider.parent())
                    .and_then(|handle| queries.bodies.get(handle))
                    .is_some_and(|body| !body.is_dynamic())
        }) {
            return None;
        }
        let climb_queries = QueryPipeline {
            filter: QueryFilter {
                flags: queries.filter.flags | QueryFilterFlags::EXCLUDE_DYNAMIC,
                ..queries.filter
            },
            ..*queries
        };
        let cast = |queries: &QueryPipeline<'_>, from: &Pose, dir, max, target| {
            queries.cast_shape(
                from,
                dir,
                shape,
                ShapeCastOptions {
                    max_time_of_impact: max,
                    target_distance: target,
                    stop_at_penetration: false,
                    compute_impact_geometry_on_penetration: true,
                },
            )
        };
        // Use the current footprint for clearance, and look far enough ahead
        // to test the walkable top beyond the capsule's rounded leading edge.
        let lift = height + self.skin;
        if cast(queries, &pose, Vector::Y, lift, self.skin * 0.25).is_some() {
            return None;
        }
        let lifted = pose.append_translation(Vector::Y * lift);
        if cast(queries, &lifted, direction, distance, self.skin).is_some() {
            return None;
        }
        let forward = lifted.append_translation(horizontal);
        let lookahead = cast(queries, &forward, direction, self.min_step_width, self.skin)
            .map_or(self.min_step_width, |(_, hit)| hit.time_of_impact);
        let probe = forward.append_translation(direction * lookahead);
        let (_, landing) = cast(&climb_queries, &probe, -Vector::Y, lift, self.skin)?;
        let rise = lift - landing.time_of_impact;
        if rise <= self.skin || landing.normal1.y < floor {
            return None;
        }
        let actual_landing = cast(
            queries,
            &forward,
            -Vector::Y,
            landing.time_of_impact,
            self.skin,
        );
        let lower = actual_landing.map_or(landing.time_of_impact, |(_, hit)| hit.time_of_impact);
        Some((
            forward.append_translation(-Vector::Y * lower),
            actual_landing,
        ))
    }

    fn find_support<'a>(
        &self,
        queries: &QueryPipeline<'a>,
        shape: &dyn Shape,
        pose: &Pose,
    ) -> Option<&'a Collider> {
        let floor = self.controller.max_slope_climb_angle.cos();
        let reach = self.skin * 2.0 + 0.01;
        if let Some((handle, hit)) = queries.cast_shape(
            pose,
            -Vector::Y,
            shape,
            ShapeCastOptions {
                max_time_of_impact: reach,
                target_distance: self.skin,
                stop_at_penetration: false,
                compute_impact_geometry_on_penetration: true,
            },
        ) && hit.normal1.y + 1e-4 >= floor
        {
            return queries.colliders.get(handle);
        }
        // A tangent wall can win a near-zero shape hit. A short ray at the
        // capsule's foot checks the floor with no side extent in that case.
        let foot = pose.transform_point(Vector::Y * shape.compute_local_aabb().mins.y);
        let ray = Ray::new(foot + Vector::Y * reach, -Vector::Y);
        let (handle, hit) = queries.cast_ray_and_get_normal(&ray, reach * 2.0, false)?;
        if hit.normal.y + 1e-4 < floor {
            return None;
        }
        queries.colliders.get(handle)
    }
}

fn autostep(height: f32, width: f32) -> Option<CharacterAutostep> {
    (height > 0.0).then_some(CharacterAutostep {
        max_height: CharacterLength::Absolute(height),
        min_width: CharacterLength::Absolute(width),
        include_dynamic_bodies: false,
    })
}

fn shape_hit_report(body: i64, hit: ShapeCastHit, impulse: Vector) -> Option<PhysicsContact3D> {
    let position = hit.witness1;
    let normal = hit.normal1;
    if body <= 0 || !position.is_finite() || !normal.is_finite() || !impulse.is_finite() {
        return None;
    }
    Some(PhysicsContact3D {
        body,
        position: Point3D::new(position.x.into(), position.y.into(), position.z.into()),
        normal: as_vector(normal),
        impulse: as_vector(impulse),
        normal_impulse: f64::from(impulse.dot(normal).max(0.0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capsule_holds_a_grade_and_sweeps_both_directions_at_speed() {
        use crate::{PhysicsCollider3D, PhysicsShape3D};
        let world = PhysicsWorld3D::new(Vector3D::new(0., -9.81, 0.), 0.02);
        let samples = (0..37 * 21)
            .map(|i| ((i % 37 - 18) * 12) as f32 / 100.)
            .collect::<Vec<_>>();
        let ground = PhysicsShape3D::height_grid([37, 21], &samples, 36., 22.5).unwrap();
        let floor = world.add_body(
            Point3D::default(),
            Vector3D::default(),
            PhysicsCollider3D::from_shapes(vec![ground]),
            0.,
            0.5,
            0.,
        );
        assert_ne!(floor, 0);
        let x = -8.75390625;
        let z = 0.4921875;
        let wall = -6.46875;
        assert_ne!(
            world.add_box(
                Point3D::new(wall, 0.6 + wall * 0.12, z),
                Vector3D::new(1.2, 1.2, 1.2),
                0.,
                0.5,
                0.
            ),
            0
        );
        let actor = world.add_character(Point3D::new(x, 0.4 + x * 0.12, z), 0.25, 0.3);
        let walk = |dx: f64, steps| {
            assert!(world.set_character_movement(actor, Vector3D::new(dx / 0.02, 0., 0.)));
            for _ in 0..steps {
                assert!(world.step());
                let p = world.position(actor);
                let gap = p.y - 0.4 - p.x * 0.12;
                assert!(gap.abs() < 0.025, "gap {gap} at {p:?}");
                assert_eq!(world.character_support(actor), floor);
            }
            world.position(actor).x
        };
        assert!((walk(0., 17) - x).abs() < 0.005);
        walk(0.21, 1);
        let stopped = walk(1.49, 3);
        assert!((wall - 0.9..wall - 0.84).contains(&stopped), "{stopped}");
        let back = walk(-1.49, 4);
        assert!((stopped - back - 5.96).abs() < 0.05);
        assert!((walk(0., 300) - back).abs() < 0.005);
    }

    #[test]
    fn character_lookup_excludes_platforms_and_removed_handles() {
        let world = world();
        let platform = world.add_kinematic_box(
            Point3D::new(0.0, 0.15, 0.0),
            Vector3D::new(3.0, 0.3, 3.0),
            Vector3D::default(),
            0.5,
            0.0,
        );
        let actor = world.add_character(Point3D::new(0.0, 1.006, 0.0), 0.28, 0.84);
        assert!(world.is_kinematic(platform));
        assert!(!world.is_character(platform));
        assert!(world.is_character(actor));
        assert!(world.remove(actor));
        assert!(!world.is_character(actor));
    }

    #[test]
    fn jump_release_cuts_intrinsic_rise_once_and_keeps_platform_departure() {
        let world = world();
        let platform = world.add_kinematic_box(
            Point3D::new(0.0, 0.15, 0.0),
            Vector3D::new(3.0, 0.3, 3.0),
            Vector3D::default(),
            0.5,
            0.0,
        );
        let actor = world.add_character(Point3D::new(0.0, 1.006, 0.0), 0.28, 0.84);
        assert!(world.step());
        assert_eq!(world.character_support(actor), platform);
        assert!(!world.release_character_jump(actor, 0.5));
        assert!(world.set_character_inherit_platform_velocity(actor, true));
        assert!(world.set_kinematic_target(
            platform,
            Point3D::new(0.024, 0.175, 0.0),
            Vector3D::default(),
        ));
        assert!(world.step());
        let before = world.position(actor);
        assert!(world.jump_character(actor, 3.2));
        assert!(!world.release_character_jump(actor, 1.0));
        assert!(!world.release_character_jump(actor, f64::NAN));
        assert!(world.release_character_jump(actor, 0.5));
        assert!(!world.release_character_jump(actor, 0.5));
        assert!(world.step());
        let after = world.position(actor);
        assert!((after.x - before.x - 0.024).abs() < 0.001);
        assert!((after.y - before.y - ((1.6 - 9.81 * 0.016) * 0.016 + 0.025)).abs() < 0.004);
    }

    #[test]
    fn climbing_holds_and_sweeps_the_capsule_then_resumes_configured_gravity() {
        let world = world();
        ground(&world);
        let actor = world.add_character(Point3D::new(0.0, 1.0, 0.0), 0.24, 0.40);
        let gravity = Vector3D::new(0.0, -5.0, 0.0);
        assert!(world.set_character_gravity(actor, gravity));
        assert!(world.set_character_mid_air_control(actor, false));
        assert!(world.request_character_jump(actor, 3.2, 2.0, 0.0));
        assert!(world.set_character_climbing(actor, true));
        assert!(world.character_climbing(actor));
        assert!(!world.request_character_jump(actor, 3.2, 2.0, 0.0));
        assert!(world.set_character_movement(actor, Vector3D::new(0.0, 1.5, 0.0)));
        for _ in 0..8 {
            assert!(world.step());
        }
        assert!((world.position(actor).y - (1.0 + 8.0 * 1.5 * 0.016)).abs() < 1e-5);
        assert!(world.set_character_climbing(actor, true));
        assert!(world.step());
        assert!((world.position(actor).y - (1.0 + 9.0 * 1.5 * 0.016)).abs() < 1e-5);

        let ceiling = world.add_box(
            Point3D::new(0.0, 1.93, 0.0),
            Vector3D::new(2.0, 0.26, 2.0),
            0.0,
            0.5,
            0.0,
        );
        for _ in 0..18 {
            assert!(world.step());
        }
        assert!(world.character_hit_ceiling(actor));
        assert!(
            world.position(actor).y < 1.37,
            "{:?}",
            world.position(actor)
        );
        assert!(world.remove(ceiling));
        assert!(world.set_character_movement(actor, Vector3D::default()));
        let held = world.position(actor);
        for _ in 0..12 {
            assert!(world.step());
        }
        assert_eq!(world.position(actor), held);

        assert!(world.set_character_climbing(actor, false));
        assert!(!world.character_climbing(actor));
        assert_eq!(world.character_gravity(actor), gravity);
        for _ in 0..55 {
            assert!(world.step());
        }
        assert!(world.position(actor).y < held.y);
        assert!(world.character_grounded(actor));
        assert_eq!(world.character_jump_count(actor), 0);
    }

    #[test]
    fn resizing_preserves_feet_and_support_and_honors_collision_groups() {
        let world = world();
        let floor = ground(&world);
        let actor = world.add_character(Point3D::new(0.0, 0.605, 0.0), 0.24, 0.72);
        assert!(world.step());
        assert_eq!(world.character_support(actor), floor);
        let standing = world.position(actor);
        assert!(world.set_character_shape(actor, 0.24, 0.12));
        let crouched = world.position(actor);
        assert!((standing.y - crouched.y - 0.30).abs() < 1e-6);
        assert_eq!(world.character_support(actor), floor);

        let sensor = world.add_box_trigger(
            Point3D::new(0.0, 0.95, 0.0),
            Vector3D::new(2.0, 0.2, 2.0),
            Vector3D::default(),
        );
        assert!(sensor > 0);
        assert!(world.set_character_shape(actor, 0.24, 0.72));
        assert!(world.set_character_shape(actor, 0.24, 0.12));
        let before_blocked = world.position(actor);
        let roof = world.add_box(
            Point3D::new(0.0, 0.95, 0.0),
            Vector3D::new(2.0, 0.2, 2.0),
            0.0,
            0.0,
            0.0,
        );
        assert!(!world.set_character_shape(actor, 0.24, 0.72));
        assert_eq!(world.position(actor), before_blocked);
        assert_eq!(world.character_support(actor), floor);

        assert!(world.set_collision_filter(actor, 1, 1 << 2));
        assert!(world.set_collision_filter(roof, 2, 0));
        let cast_actor = || {
            world
                .ray_cast(
                    Point3D::new(-2.0, 1.0, 0.0),
                    Vector3D::new(1.0, 0.0, 0.0),
                    4.0,
                    1 << 1,
                    0,
                    false,
                )
                .body
        };
        assert_eq!(cast_actor(), 0);
        assert!(world.set_character_shape(actor, 0.24, 0.72));
        assert_eq!(
            cast_actor(),
            actor,
            "resize publishes query bounds before stepping"
        );
        assert!((world.position(actor).y - standing.y).abs() < 1e-6);
        assert!(!world.set_character_shape(actor, f64::NAN, 0.12));
        assert!(!world.set_character_shape(roof, 0.24, 0.12));
    }

    #[test]
    fn resizing_an_airborne_character_preserves_buffered_jump_and_motion() {
        let world = world();
        let _floor = ground(&world);
        let actor = world.add_character(Point3D::new(0.0, 1.05, 0.0), 0.24, 0.72);
        assert!(world.set_character_movement(actor, Vector3D::new(0.8, 0.0, 0.0)));
        assert!(world.request_character_jump(actor, 3.2, 0.7, 0.0));
        assert!(world.set_character_shape(actor, 0.24, 0.12));
        for _ in 0..40 {
            assert!(world.step());
            if world.character_jump_count(actor) > 0 {
                break;
            }
        }
        assert_eq!(world.character_jump_count(actor), 1);
        let before = world.position(actor);
        assert!(world.set_character_shape(actor, 0.27, 0.50));
        let resized = world.position(actor);
        assert!((resized.y - before.y - 0.22).abs() < 1e-6);
        assert_eq!(world.character_jump_count(actor), 1);
        assert!(world.step());
        let rising = world.position(actor);
        assert!(rising.y > resized.y && rising.x > resized.x, "{rising:?}");
    }

    fn world() -> PhysicsWorld3D {
        PhysicsWorld3D::new(Vector3D::new(0.0, -9.81, 0.0), 0.016)
    }

    fn ground(world: &PhysicsWorld3D) -> i64 {
        world.add_box(
            Point3D::new(0.0, -0.1, 0.0),
            Vector3D::new(20.0, 0.2, 12.0),
            0.0,
            0.0,
            0.0,
        )
    }

    #[test]
    fn resting_capsule_can_walk_without_passing_through_a_wall() {
        let world = PhysicsWorld3D::new(Vector3D::new(0.0, -9.81, 0.0), 0.01);
        let platform = world.add_box(
            Point3D::new(0.0, -0.2, 0.0),
            Vector3D::new(3.2, 0.4, 2.0),
            1.0,
            0.5,
            0.0,
        );
        assert!(world.set_kinematic(platform, true));
        let wall = world.add_box(
            Point3D::new(0.55, 0.8, 0.0),
            Vector3D::new(0.2, 1.6, 1.8),
            0.0,
            0.5,
            0.0,
        );
        assert_ne!(wall, 0);
        let rider = world.add_character(Point3D::new(0.0, 0.78, 0.0), 0.25, 0.7);
        assert!(world.set_character_options(rider, 0.15, 0.08, 45.0, 1.0));
        assert_eq!(world.advance(0.4, 40), 40);
        assert_eq!(world.character_support(rider), platform);
        assert!(world.set_character_movement(rider, Vector3D::new(0.9, 0.0, 0.0)));
        assert_eq!(world.advance(0.1, 10), 10);
        assert!(world.position(rider).x > 0.065);
        assert_eq!(world.advance(0.3, 30), 30);
        let stopped = world.position(rider);
        assert!(stopped.x > 0.13 && stopped.x < 0.202, "{stopped:?}");
        assert!(world.character_hit_wall(rider));
        assert!(world.character_grounded(rider));
    }

    #[test]
    fn shape_hits_are_opt_in_world_space_and_clear_after_removal() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.016);
        let wall = world.add_box(
            Point3D::new(0.25, 0.7, 0.0),
            Vector3D::new(0.2, 2.0, 2.0),
            0.0,
            0.0,
            0.0,
        );
        let player = world.add_character(Point3D::new(-1.0, 0.7, 0.0), 0.28, 0.84);
        assert!(world.set_character_movement(player, Vector3D::new(2.0, 0.0, 0.0)));
        for _ in 0..35 {
            assert!(world.step());
        }
        assert!(world.character_hit_wall(player));
        assert!(world.character_hits(player).is_empty());
        assert!(world.set_character_hit_reports(player, true));
        assert!(world.step());
        let hits = world.character_hits(player);
        assert!(!hits.is_empty());
        for hit in hits {
            assert_eq!(hit.body, wall);
            assert!((hit.position.x - 0.15).abs() < 0.005, "{hit:?}");
            assert!(hit.normal.x < -0.99);
            assert_eq!(hit.normal_impulse, 0.0);
        }
        assert!(world.remove(wall));
        assert!(world.character_hits(player).is_empty());
    }

    #[test]
    fn reports_measure_push_momentum_without_changing_the_trajectory() {
        let setup = |reporting| {
            let world = PhysicsWorld3D::new(Vector3D::default(), 0.016);
            let crate_body = world.add_box(
                Point3D::new(0.0, 0.7, 0.0),
                Vector3D::new(0.55, 1.15, 0.8),
                0.45,
                0.0,
                0.0,
            );
            let player = world.add_character(Point3D::new(-1.15, 0.7, 0.0), 0.28, 0.84);
            assert!(world.set_character_options(player, 0.0, 0.0, 45.0, 4.0));
            assert!(world.set_character_hit_reports(player, reporting));
            assert!(world.set_character_movement(player, Vector3D::new(2.0, 0.0, 0.0)));
            (world, player, crate_body)
        };
        let (recorded, player, target) = setup(true);
        let (quiet, quiet_player, quiet_target) = setup(false);
        let mut measured = false;
        for _ in 0..48 {
            let speed = recorded.velocity(target).x;
            assert!(recorded.step());
            assert!(quiet.step());
            assert_eq!(recorded.position(player), quiet.position(quiet_player));
            assert_eq!(recorded.velocity(target), quiet.velocity(quiet_target));
            assert!(quiet.character_hits(quiet_player).is_empty());
            let impulse = -recorded
                .character_hits(player)
                .iter()
                .filter(|hit| hit.body == target)
                .map(|hit| hit.impulse.x)
                .sum::<f64>();
            if impulse > 0.01 {
                let velocity_delta = recorded.velocity(target).x - speed;
                assert!((impulse - velocity_delta * 0.45).abs() < 1e-4);
                measured = true;
            }
        }
        assert!(measured);
        assert!(recorded.set_character_hit_reports(player, false));
        assert!(recorded.character_hits(player).is_empty());
    }

    #[test]
    fn capsule_walks_up_a_step_and_is_stopped_by_a_wall() {
        let world = world();
        let floor = ground(&world);
        let stair = world.add_box(
            Point3D::new(0.6, 0.11, 0.0),
            Vector3D::new(1.2, 0.22, 2.0),
            0.0,
            0.2,
            0.0,
        );
        world.add_box(
            Point3D::new(2.1, 1.0, 0.0),
            Vector3D::new(0.2, 2.0, 3.0),
            0.0,
            0.2,
            0.0,
        );
        let player = world.add_character(Point3D::new(-1.4, 0.706, 0.0), 0.28, 0.84);
        assert!(player > 0 && world.step());
        assert_eq!(world.character_support(player), floor);
        assert!(world.set_character_options(player, 0.32, 0.25, 45.0, 1.0));
        assert!(world.set_character_movement(player, Vector3D::new(1.6, 0.0, 0.0)));
        for _ in 0..80 {
            assert!(world.step());
        }
        let on_step = world.position(player);
        assert!(
            on_step.x > 0.28 && (on_step.y - 0.926).abs() < 0.025,
            "{on_step:?}"
        );
        assert_eq!(world.character_support(player), stair);
        for _ in 0..85 {
            assert!(world.step());
        }
        let stopped = world.position(player);
        assert!((stopped.x - 1.714).abs() < 0.05, "{stopped:?}");
        assert_eq!(world.character_support(player), floor);
        assert_ne!(world.character_collisions(player) & SIDE, 0);
    }

    #[test]
    fn platform_carry_uses_the_upcoming_transform_and_does_not_drift_after_stop() {
        let world = world();
        let zero = Vector3D::default();
        let platform = world.add_kinematic_box(
            Point3D::new(0.0, 0.15, 0.0),
            Vector3D::new(3.0, 0.3, 3.0),
            zero,
            0.5,
            0.0,
        );
        let player = world.add_character(Point3D::new(0.0, 1.006, 0.0), 0.28, 0.84);
        assert!(world.step());
        assert_eq!(world.character_support(player), platform);
        let initial = world.position(player);
        assert!(!world.set_kinematic_target(player, Point3D::default(), zero));
        assert!(world.set_kinematic_target(platform, Point3D::new(0.5, 0.32, -0.25), zero));
        assert!(world.step());
        let lifted = world.position(player);
        assert!((lifted.x - initial.x - 0.5).abs() < 0.01, "{lifted:?}");
        assert!((lifted.y - initial.y - 0.17).abs() < 0.01, "{lifted:?}");
        assert!((lifted.z - initial.z + 0.25).abs() < 0.01);
        assert_eq!(world.character_support(player), platform);
        assert!(world.step());
        let stopped = world.position(player);
        assert!((stopped.x - lifted.x).abs() < 1e-5);
        assert!((stopped.y - lifted.y).abs() < 0.01);
        assert!(world.set_kinematic_target(platform, Point3D::new(0.5, 0.13, -0.25), zero));
        assert!(world.step());
        assert!((world.position(player).y - stopped.y + 0.19).abs() < 0.01);
        assert!(world.remove(platform));
        assert!(!world.character_grounded(player));
        assert_eq!(world.character_support(player), 0);
    }

    #[test]
    fn jumping_from_a_turning_platform_keeps_horizontal_and_upward_velocity() {
        for lift in [-0.025, 0.025] {
            let world = world();
            let platform = world.add_kinematic_box(
                Point3D::new(0.0, 0.15, 0.0),
                Vector3D::new(3.0, 0.3, 3.0),
                Vector3D::default(),
                0.5,
                0.0,
            );
            let player = world.add_character(Point3D::new(0.75, 1.006, 0.0), 0.28, 0.84);
            assert!(world.step());
            assert_eq!(world.character_support(player), platform);
            let initial = world.position(player);
            assert!(world.set_kinematic_target(
                platform,
                Point3D::new(0.024, 0.15 + lift, 0.0),
                Vector3D::new(4.0, 0.0, 0.0),
            ));
            assert!(world.step());
            let supported = world.position(player);
            assert!((supported.z - initial.z).abs() > 0.02, "{supported:?}");
            // Enabling it after the carry can still use that completed step's motion.
            assert!(world.set_character_inherit_platform_velocity(player, true));
            assert!(world.jump_character(player, 3.2));
            assert!(world.step());
            let jumping = world.position(player);
            assert!((jumping.x - supported.x - (supported.x - initial.x)).abs() < 0.001);
            assert!((jumping.z - supported.z - (supported.z - initial.z)).abs() < 0.001);
            let expected_height = (3.2 - 9.81 * 0.016) * 0.016 + lift.max(0.0);
            assert!(
                (jumping.y - supported.y - expected_height).abs() < 0.004,
                "{jumping:?}"
            );
            assert!(!world.character_grounded(player));
        }
    }

    #[test]
    fn walking_off_a_platform_retains_velocity_until_landing() {
        let world = world();
        let floor = ground(&world);
        let platform = world.add_kinematic_box(
            Point3D::new(0.0, 0.65, 0.0),
            Vector3D::new(1.0, 0.2, 2.0),
            Vector3D::default(),
            0.5,
            0.0,
        );
        let player = world.add_character(Point3D::new(0.0, 1.456, 0.0), 0.28, 0.84);
        assert!(world.step());
        assert_eq!(world.character_support(player), platform);
        assert!(world.set_character_inherit_platform_velocity(player, true));
        assert!(world.set_character_movement(player, Vector3D::new(3.0, 0.0, 0.0)));
        for tick in 1..=40 {
            assert!(world.set_kinematic_target(
                platform,
                Point3D::new(f64::from(tick) * 0.02, 0.65, 0.0),
                Vector3D::default(),
            ));
            assert!(world.step());
            if !world.character_grounded(player) {
                break;
            }
        }
        assert!(!world.character_grounded(player));
        assert!(world.set_character_movement(player, Vector3D::default()));
        let departure = world.position(player);
        assert!(world.step());
        assert!((world.position(player).x - departure.x - 0.02).abs() < 0.004);
        for _ in 0..60 {
            assert!(world.step());
            if world.character_grounded(player) {
                break;
            }
        }
        assert_eq!(world.character_support(player), floor);
        let landed = world.position(player);
        assert!(world.step());
        assert!((world.position(player).x - landed.x).abs() < 1e-5);
    }

    #[test]
    fn jump_clears_support_and_mid_air_control_can_hold_the_departure_velocity() {
        let world = world();
        ground(&world);
        let player = world.add_character(Point3D::new(0.0, 0.706, 0.0), 0.28, 0.84);
        assert!(world.step());
        assert!(world.character_grounded(player));
        assert!(world.set_character_mid_air_control(player, false));
        assert!(world.set_character_movement(player, Vector3D::new(1.5, 0.0, 0.0)));
        assert!(world.jump_character(player, 3.2));
        assert!(!world.jump_character(player, 3.2));
        assert!(world.set_character_movement(player, Vector3D::new(-1.5, 0.0, 0.0)));
        for _ in 0..12 {
            assert!(world.step());
        }
        let airborne = world.position(player);
        assert!(airborne.x > 0.25 && airborne.y > 1.05, "{airborne:?}");
        assert!(!world.character_grounded(player));
        assert!(world.teleport_character(player, Point3D::new(3.0, 0.706, 0.0)));
        assert!(world.step());
        assert!(world.character_grounded(player));
    }

    #[test]
    fn a_rotated_wall_slows_descent_and_launches_along_its_horizontal_normal() {
        let (world, _, rider) = wall_chamber();
        for _ in 0..40 {
            assert!(world.step());
            if world.character_wall_sliding(rider) {
                break;
            }
        }
        assert!(world.character_wall_sliding(rider));
        let normal = world.character_wall_normal(rider);
        assert!(normal.x > 0.6 && normal.z.abs() > 0.3, "{normal:?}");
        assert_eq!(normal.y, 0.0);
        let contact = world.position(rider);
        assert!(world.step());
        let launch = world.position(rider);
        assert!((contact.y - launch.y - 0.016 * 0.8).abs() < 0.002);

        assert!(world.jump_character(rider, 4.6));
        assert!(!world.jump_character(rider, 4.6));
        assert_eq!(world.character_wall_jump_count(rider), 1);
        assert!(world.step());
        let airborne = world.position(rider);
        assert!((airborne.x - launch.x - normal.x * 0.016 * 5.0).abs() < 0.002);
        assert!((airborne.z - launch.z - normal.z * 0.016 * 5.0).abs() < 0.002);
        assert!(airborne.y > launch.y + 0.06);
        assert!(!world.character_wall_sliding(rider));
    }

    #[test]
    fn wall_and_coyote_jumps_do_not_spend_an_air_jump() {
        let (world, _, rider) = wall_chamber();
        assert!(world.set_character_air_jumps(rider, 1, 3.0));
        for _ in 0..40 {
            assert!(world.step());
            if world.character_wall_sliding(rider) {
                break;
            }
        }
        assert!(world.character_wall_sliding(rider));
        assert!(world.jump_character(rider, 4.6));
        assert!(!world.jump_character(rider, 4.6));
        assert_eq!(world.character_wall_jump_count(rider), 1);
        assert_eq!(world.character_air_jumps_left(rider), 1);

        let world = self::world();
        world.add_box(
            Point3D::new(0.0, -0.1, 0.0),
            Vector3D::new(2.0, 0.2, 2.0),
            0.0,
            0.5,
            0.0,
        );
        let rider = world.add_character(Point3D::new(0.8, 0.456, 0.0), 0.22, 0.45);
        assert!(world.set_character_air_jumps(rider, 1, 3.0));
        assert!(!world.set_character_air_jumps(rider, 2, f64::NAN));
        assert!(world.step());
        assert!(world.character_grounded(rider));
        assert!(world.set_character_movement(rider, Vector3D::new(3.5, 0.0, 0.0)));
        for _ in 0..20 {
            assert!(world.step());
            if !world.character_grounded(rider) {
                break;
            }
        }
        assert!(!world.character_grounded(rider));
        assert!(world.request_character_jump(rider, 4.6, 0.0, 0.08));
        assert_eq!(world.character_air_jumps_left(rider), 1);
        assert!(world.step());
        assert!(world.jump_character(rider, 4.6));
        assert_eq!(world.character_air_jumps_left(rider), 0);
        assert_eq!(world.character_air_jump_count(rider), 1);
        assert_eq!(
            world.read_character(rider, |character| character.gravity_velocity.y),
            3.0
        );
        assert!(!world.jump_character(rider, 4.6));
    }

    #[test]
    fn a_buffered_wall_jump_uses_live_contact() {
        let (world, wall, rider) = wall_chamber();
        assert!(world.request_character_jump(rider, 4.6, 0.5, 0.0));
        for _ in 0..40 {
            assert!(world.step());
            if world.character_wall_jump_count(rider) > 0 {
                break;
            }
        }
        assert_eq!(world.character_jump_count(rider), 1);
        assert_eq!(world.character_wall_jump_count(rider), 1);
        assert!(world.teleport_character(rider, Point3D::new(0.6, 4.6, 0.0)));
        for _ in 0..40 {
            assert!(world.step());
            if world.character_wall_sliding(rider) {
                break;
            }
        }
        assert!(world.character_wall_sliding(rider));
        assert!(world.remove(wall));
        assert!(!world.jump_character(rider, 4.6));
        assert!(world.step());
        assert_eq!(world.character_wall_normal(rider), Vector3D::default());
        assert_eq!(world.character_wall_jump_count(rider), 0);
    }

    #[test]
    fn limiting_wall_descent_does_not_store_upward_motion_from_downward_input() {
        let (world, _, rider) = wall_chamber();
        for _ in 0..40 {
            assert!(world.step());
            if world.character_wall_sliding(rider) {
                break;
            }
        }
        assert!(world.character_wall_sliding(rider));
        assert!(world.set_character_movement(rider, Vector3D::new(-2.0, -6.0, 0.0)));
        assert!(world.step());
        assert!(world.character_wall_sliding(rider));
        let sliding = world.position(rider);
        assert!(world.set_character_movement(rider, Vector3D::default()));
        assert!(world.step());
        assert!(world.position(rider).y < sliding.y);
    }

    fn wall_chamber() -> (PhysicsWorld3D, i64, i64) {
        let world = world();
        let wall = world.add_kinematic_box(
            Point3D::new(0.0, 3.0, 0.0),
            Vector3D::new(0.24, 6.0, 6.0),
            Vector3D::new(32.0, 0.0, 0.0),
            0.5,
            0.0,
        );
        let rider = world.add_character(Point3D::new(0.6, 4.6, 0.0), 0.24, 0.38);
        assert!(world.set_character_wall_options(rider, 0.8, 5.0, 0.16));
        assert!(world.set_character_movement(rider, Vector3D::new(-2.0, 0.0, 0.0)));
        (world, wall, rider)
    }

    #[test]
    fn jump_reports_the_ceiling_and_does_not_cross_it() {
        let world = world();
        ground(&world);
        world.add_box(
            Point3D::new(0.0, 1.65, 0.0),
            Vector3D::new(3.0, 0.2, 3.0),
            0.0,
            0.0,
            0.0,
        );
        let player = world.add_character(Point3D::new(0.0, 0.706, 0.0), 0.28, 0.84);
        assert!(world.step());
        assert!(world.jump_character(player, 3.2));
        let mut hit_ceiling = false;
        for _ in 0..12 {
            assert!(world.step());
            hit_ceiling |= world.character_hit_ceiling(player);
            assert!(world.position(player).y + 0.7 <= 1.552);
        }
        assert!(hit_ceiling);
    }

    #[test]
    fn character_pushes_dynamic_bodies_and_passes_through_sensors() {
        let world = world();
        ground(&world);
        let crate_body = world.add_box(
            Point3D::new(-0.05, 0.26, 0.0),
            Vector3D::new(0.5, 0.52, 0.6),
            0.45,
            0.0,
            0.0,
        );
        let trigger = world.add_box_trigger(
            Point3D::new(1.05, 0.9, 0.0),
            Vector3D::new(0.8, 1.4, 1.5),
            Vector3D::default(),
        );
        let player = world.add_character(Point3D::new(-1.1, 0.706, 0.0), 0.28, 0.84);
        assert!(world.set_character_options(player, 0.25, 0.18, 45.0, 4.0));
        assert!(world.set_character_movement(player, Vector3D::new(2.0, 0.0, 0.0)));
        let mut entered = false;
        for _ in 0..88 {
            assert!(world.step());
            entered |= world.trigger_entered(trigger).contains(&player);
        }
        assert!(
            world.position(crate_body).x > 0.6,
            "{:?}",
            world.position(crate_body)
        );
        assert!(
            world.position(player).x > 0.7 && entered,
            "{:?}",
            world.position(player)
        );
    }
}
