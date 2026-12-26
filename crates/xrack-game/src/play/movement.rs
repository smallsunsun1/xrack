//! Fixed-step motion, behavior, patrol and routed movement.
use super::*;
#[derive(Component, Clone, Default, Reflect)]
pub struct Cursor {
    pub(super) origin: [f64; 2],
    pub(super) target: usize,
    pub(super) returning: bool,
    pub(super) wait: u32,
    pub(super) done: bool,
}
impl Cursor {
    pub(super) fn advance(&mut self, pose: &mut LocalTransform, route: &Patrol) {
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
pub struct Behavior {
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
    let clocks: BTreeMap<_, _> = world.query::<LocalStep>().map(|(id, s)| (id, *s)).collect();
    for (id, pose, behavior) in world.join_mut::<LocalTransform, Behavior>() {
        if fallen.contains(&id) {
            continue;
        }
        let (end, steps) = clocks
            .get(&id)
            .map_or((time.tick, 1), |s| (s.tick, s.steps));
        for offset in (0..steps).rev() {
            let mut time = time;
            time.tick = end.saturating_sub(u64::from(offset));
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
                let fraction =
                    (4. * time.delta.as_secs_f64()).min((distance - gap).max(0.)) / distance;
                pose.set_position(origin.x + dx * fraction, origin.y, origin.z + dz * fraction);
            }
        }
    }
}
#[derive(Component, Default, Clone, Reflect)]
pub struct Destination {
    pub(super) guarded: bool,
    pub(super) retry: u8,
    pub(super) goal: [f64; 2],
    /// Reversed so a reached point can be retired without shifting the list.
    waypoints: Vec<[f64; 2]>,
}
impl Destination {
    pub(super) fn plan(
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
                || world.has::<crate::physics::Collider2D>(actor))
        {
            let space = crate::physics::Space2D::capture(world);
            let agent = crate::navigation::GroundAgent::for_actor(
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
    pub(super) fn from_path(goal: [f64; 2], mut waypoints: Vec<[f64; 2]>, guarded: bool) -> Self {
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
    pub(super) fn next(&self) -> [f64; 2] {
        self.waypoints.last().copied().unwrap_or(self.goal)
    }
    pub(super) fn advance(map: &WorldMap, world: &mut World) {
        let reached = world
            .ordered::<Self>()
            .filter_map(|(actor, d)| {
                if !LocalStep::active(world, actor) {
                    return None;
                }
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
pub(super) struct Movement;
impl Plugin for Movement {
    fn build(self, _: &mut World, plan: &mut Schedule) {
        plan.system(
            "studio.motion",
            &[],
            System::par_each::<(
                Write<LocalTransform>,
                Read<Motion>,
                Optional<Vitals>,
                Optional<LocalStep>,
            )>(|_, (mut t, m, life, clock), _| {
                if clock.is_some_and(|s| !s.advances) {
                    return;
                }
                if life.is_some_and(|v| !v.alive()) {
                    return;
                }
                if !m.gravity && m.speed != 0 {
                    let p = t.0.origin();
                    t.set_position(
                        p.x + f64::from(m.speed)
                            * STEP.as_secs_f64()
                            * clock.map_or(1., |s| f64::from(s.steps)),
                        p.y,
                        p.z,
                    );
                }
            }),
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
                Optional<LocalStep>,
            )>(|_, (drive, mut t, life, dest, goal, clock), _| {
                if clock.is_some_and(|s| !s.advances) {
                    return;
                }
                if drive.0 == [0, 0]
                    || dest.is_some()
                    || goal.is_some()
                    || life.is_some_and(|v| !v.alive())
                {
                    return;
                }
                let p = t.0.origin();
                let [dx, dz] = drive.0.map(|v| {
                    f64::from(v) * STEP.as_secs_f64() * clock.map_or(1., |s| f64::from(s.steps))
                });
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
                Optional<LocalStep>,
            )>(|_, (mut pose, route, mut cursor, life, clock), _| {
                if clock.is_some_and(|s| !s.advances) {
                    return;
                }
                if !life.is_some_and(|v| !v.alive()) {
                    for _ in 0..clock.map_or(1, |s| s.steps) {
                        cursor.advance(&mut pose, route);
                    }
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
            System::par_each::<(
                Write<LocalTransform>,
                Read<Destination>,
                Optional<Vitals>,
                Optional<crate::motion::RootMotion>,
                Optional<CharacterMotor>,
                Optional<LocalStep>,
            )>(|_, (mut pose, dest, life, root, motor, clock), _| {
                if clock.is_some_and(|s| !s.advances) {
                    return;
                }
                if root.is_some() || motor.is_some() || dest.guarded {
                    return;
                }
                if life.is_some_and(|v| !v.alive()) {
                    return;
                }
                for _ in 0..clock.map_or(1, |c| c.steps) {
                    let p = pose.0.origin();
                    let [x, z] = walk_step([p.x, p.z], dest.next());
                    pose.set_position(x, p.y, z);
                }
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
                Optional<crate::activity::CharacterController3D>,
                Optional<crate::motion::RootMotion>,
                Optional<LocalStep>,
            )>(|_, (pose, dest, mut motor, life, drive, root, clock), _| {
                if clock.is_some_and(|s| !s.advances) {
                    return;
                }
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
                Write<crate::motion::RootMotion>,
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
