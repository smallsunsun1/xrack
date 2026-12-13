//! Leases share the runtime's ownership rules with Physics3D.sync-owned-bodies.
//! A failed migration keeps the old group. Dropping a binding releases its own group.
use super::*;

pub(super) fn fits(v: Vector3D) -> bool {
    [v.x, v.y, v.z]
        .into_iter()
        .all(|v| v.abs() <= f32::MAX as f64)
}
fn position(slot: &GameSpawnSlot, planar: bool, scale: f64) -> Point3D {
    if planar {
        Point3D::new(slot.center.x.0 / scale, slot.center.y.0 / scale, 0.)
    } else {
        slot.position
    }
}
fn rotation(slot: &GameSpawnSlot, planar: bool) -> Quaternion3D {
    let q = slot.orientation;
    if planar {
        Quaternion3D::new(0., 0., q.z(), q.w())
    } else {
        q
    }
}
fn shape(kind: &str, size: Vector3D) -> Vec<PhysicsShapeSpec> {
    vec![PhysicsShapeSpec {
        shape: kind.into(),
        size,
        position: Point3D::default(),
        angles: [0.; 3],
        mesh: String::new(),
    }]
}

#[derive(Default)]
struct Group {
    scope: PhysicsBodyScope,
    world: PhysicsWorld3D,
    name: String,
    last: Option<(PhysicsWorld3D, String, i64)>,
}
impl Group {
    fn replace(&mut self, world: &PhysicsWorld3D, name: &str, specs: Vec<PhysicsBodySpec>) -> bool {
        let empty = specs.is_empty();
        if !self.scope.sync(world, specs, name, |_| None) {
            return false;
        }
        if empty {
            self.world = PhysicsWorld3D::default();
            self.name.clear();
        } else {
            self.world = world.clone();
            self.name = name.to_owned();
        }
        true
    }
    fn id(&self, h: GameSpawnHandle) -> i64 {
        if h.ticket <= 0 {
            return 0;
        }
        self.world.body_by_id_in_group(&h.key(), &self.name)
    }
    fn lookup(&self, slots: &[GameSpawnSlot], h: GameSpawnHandle) -> i64 {
        if slots
            .get(h.slot as usize)
            .is_some_and(|s| s.active && s.handle() == h)
        {
            self.id(h)
        } else {
            0
        }
    }
    fn batch(&mut self) -> Option<i64> {
        let id = self.world.step_batch_id();
        if id <= 0
            || self.world.step_count() <= 0
            || self
                .last
                .as_ref()
                .is_some_and(|(w, n, b)| *w == self.world && *n == self.name && *b == id)
        {
            return None;
        }
        self.last = Some((self.world.clone(), self.name.clone(), id));
        Some(id)
    }
}

/// Owns the trigger volume group for a single spawn pool.
#[derive(Default)]
pub struct GameSpawnSensors {
    group: Group,
}
impl GameSpawnSensors {
    pub fn sensor(&self, slots: &[GameSpawnSlot], h: GameSpawnHandle) -> i64 {
        self.group.lookup(slots, h)
    }
    pub fn sync(&mut self, world: &PhysicsWorld3D, input: &SensorRequest) -> bool {
        let planar = input.space == SpawnSensorSpace::Planar;
        if planar && (!input.scale.0.is_finite() || input.scale.0 <= 0.) {
            return false;
        }
        let mut specs = vec![];
        let mut volumes = input.volumes.iter();
        for (i, slot) in input.slots.iter().enumerate().filter(|(_, s)| s.active) {
            let Some(v) = volumes.next() else {
                return false;
            };
            if slot.slot != i as i64 || slot.ticket <= 0 {
                return false;
            }
            let name = match v.shape {
                SpawnSensorShape::Sphere => "sphere",
                SpawnSensorShape::Box => "box",
                SpawnSensorShape::Capsule => "capsule",
            };
            specs.push(PhysicsBodySpec {
                id: slot.handle().key(),
                kind: "trigger".into(),
                position: position(slot, planar, input.scale.0),
                rotation: Vector3D::default(),
                orientation: Some(v.orientation),
                collision: Some((v.collision_layer, v.collision_mask)),
                axis_locks: None,
                shapes: shape(name, v.size),
                mass: 1.,
                friction: 0.5,
                restitution: 0.,
            });
        }
        volumes.next().is_none() && self.group.replace(world, &input.group, specs)
    }
    pub fn clear(&mut self) -> bool {
        self.group.replace(&PhysicsWorld3D::default(), "", vec![])
    }
    pub fn events(&mut self, slots: &[GameSpawnSlot]) -> Vec<GameSpawnSensorEvent> {
        let Some(batch) = self.group.batch() else {
            return vec![];
        };
        let mut events = vec![];
        for slot in slots.iter().filter(|s| s.active) {
            let entity = slot.handle();
            let sensor = self.group.id(entity);
            if sensor <= 0 {
                continue;
            }
            for entry in self.group.world.trigger_events(sensor) {
                events.push(GameSpawnSensorEvent {
                    entity,
                    sensor,
                    body: entry.saturating_abs(),
                    entering: entry > 0,
                    batch,
                });
            }
        }
        events
    }
    pub fn apply(&mut self, world: &PhysicsWorld3D, input: SensorRequest) -> SensorUpdate {
        let mut events = vec![];
        let ok = match input.op {
            SensorOp::Sync => self.sync(world, &input),
            SensorOp::Clear => self.clear(),
            SensorOp::Deliver => {
                events = self.events(&input.slots);
                true
            }
        };
        SensorUpdate {
            ok,
            owns: !self.group.name.is_empty(),
            events,
        }
    }
}

#[derive(Clone)]
struct Origin {
    row: GameSpawnSlot,
    profile: GameSpawnBodyProfile,
}

/// Dynamic bodies and optional hierarchy-driven targets in one physics group.
#[derive(Default)]
pub struct GameSpawnBodies {
    group: Group,
    origins: Vec<Option<Origin>>,
    planar: bool,
    scale: f64,
    watching: bool,
}
impl GameSpawnBodies {
    pub fn body(&self, slots: &[GameSpawnSlot], h: GameSpawnHandle) -> i64 {
        self.group.lookup(slots, h)
    }
    fn reconcile(&mut self, world: &PhysicsWorld3D, input: &BodyRequest, rig: bool) -> bool {
        let scale = input.scale.0;
        if !scale.is_finite() || scale <= 0. {
            return false;
        }
        let retain = rig
            && self.group.world == *world
            && self.group.name == input.group
            && self.planar == input.planar
            && (!input.planar || self.scale == scale);
        let mut profiles = input.profiles.iter();
        let mut specs = vec![];
        let mut origins = vec![];
        for (index, row) in input.slots.iter().enumerate() {
            if !row.active {
                if rig {
                    origins.push(None);
                }
                continue;
            }
            if row.slot != index as i64
                || row.ticket <= 0
                || !fits(vector(position(row, input.planar, scale)))
            {
                return false;
            }
            let Some(profile) = profiles.next() else {
                return false;
            };
            let initial = self
                .origins
                .get(index)
                .and_then(Option::as_ref)
                .filter(|o| {
                    retain
                        && o.row.handle() == row.handle()
                        && o.row.kind == row.kind
                        && o.profile == *profile
                })
                .map_or(row, |o| &o.row);
            if rig {
                origins.push(Some(Origin {
                    row: initial.clone(),
                    profile: profile.clone(),
                }));
            }
            let kind = match profile.shape {
                SpawnBodyShape::Sphere => "sphere",
                SpawnBodyShape::Box => "box",
                SpawnBodyShape::Capsule => "capsule",
            };
            specs.push(PhysicsBodySpec {
                id: row.handle().key(),
                kind: "dynamic".into(),
                position: position(initial, input.planar, scale),
                rotation: Vector3D::default(),
                orientation: Some(rotation(initial, rig && input.planar)),
                collision: Some((profile.collision_layer, profile.collision_mask)),
                axis_locks: Some(if input.planar { (4, 3) } else { (0, 0) }),
                shapes: shape(kind, profile.size),
                mass: profile.mass,
                friction: profile.friction,
                restitution: profile.restitution,
            });
        }
        if profiles.next().is_some() || rig && specs.len() != input.targets.len() {
            return false;
        }
        let owns = !specs.is_empty();
        if !self.group.replace(world, &input.group, specs) {
            return false;
        }
        self.scale = scale;
        self.planar = input.planar;
        self.origins = origins;
        if owns && (input.watch || self.watching) {
            for slot in input.slots.iter().filter(|s| s.active) {
                world.set_contact_events(self.group.id(slot.handle()), input.watch);
            }
        }
        self.watching = owns && input.watch;
        true
    }
    pub fn sync(&mut self, world: &PhysicsWorld3D, input: &BodyRequest) -> bool {
        self.reconcile(world, input, false)
    }
    pub fn sync_rig(&mut self, world: &PhysicsWorld3D, input: &BodyRequest) -> bool {
        self.reconcile(world, input, true) && self.drive(world, input)
    }
    pub fn drive(&self, world: &PhysicsWorld3D, input: &BodyRequest) -> bool {
        if self.origins.len() != input.slots.len()
            || self.planar != input.planar
            || self.scale != input.scale.0
        {
            return false;
        }
        let mut flags = input.targets.iter();
        let mut targets = vec![];
        for (slot, old) in input.slots.iter().zip(&self.origins) {
            if slot.active != old.is_some() {
                return false;
            }
            let Some(origin) = old else {
                continue;
            };
            if slot.handle() != origin.row.handle() || slot.kind != origin.row.kind {
                return false;
            }
            let body = self.group.id(slot.handle());
            let Some(flag) = flags.next() else {
                return false;
            };
            if body <= 0 {
                return false;
            }
            targets.push(PhysicsBodyDrive3D {
                body,
                kinematic: *flag != 0,
                position: position(slot, self.planar, self.scale),
                orientation: rotation(slot, self.planar),
            });
        }
        flags.next().is_none()
            && (targets.is_empty()
                || (*world == self.group.world
                    && self.group.name == input.group
                    && world.drive_bodies(&targets)))
    }
    pub fn sample(&self, slots: &[GameSpawnSlot]) -> Vec<GameSpawnSlot> {
        slots
            .iter()
            .map(|slot| {
                let mut out = slot.clone();
                let id = self.group.id(slot.handle());
                if id > 0 {
                    let p = self.group.world.position(id);
                    out.position = p;
                    out.orientation = self.group.world.orientation(id);
                    out.center = Point2D::new(
                        Length(p.x * self.scale),
                        Length(if self.planar { p.y } else { p.z } * self.scale),
                    );
                } else {
                    out.active = false;
                }
                out
            })
            .collect()
    }
    pub fn clear(&mut self) -> bool {
        if !self.group.replace(&PhysicsWorld3D::default(), "", vec![]) {
            return false;
        }
        self.origins.clear();
        self.watching = false;
        true
    }
    pub fn capture(&self, slots: &[GameSpawnSlot]) -> Vec<GameSpawnBodyMotion> {
        let w = &self.group.world;
        slots
            .iter()
            .filter(|s| s.active)
            .filter_map(|s| {
                let body = self.group.id(s.handle());
                if body <= 0 || !w.is_dynamic(body) {
                    return None;
                }
                Some(GameSpawnBodyMotion {
                    slot: s.slot,
                    kind: s.kind.clone(),
                    motion: RigidBodyMotion3D {
                        body,
                        position: w.position(body),
                        orientation: w.orientation(body),
                        velocity: w.velocity(body),
                        angular_velocity: w.angular_velocity(body),
                    },
                })
            })
            .collect()
    }
    pub fn restore(&self, slots: &[GameSpawnSlot], states: &[GameSpawnBodyMotion]) -> bool {
        let mut motions = vec![];
        for state in states {
            let Some(slot) = slots.get(state.slot as usize) else {
                return false;
            };
            if !slot.active || slot.slot != state.slot || slot.kind != state.kind {
                return false;
            }
            let body = self.group.id(slot.handle());
            if body <= 0 {
                return false;
            }
            // Saved solver handles have no meaning in the restored world.
            motions.push(PhysicsBodyMotion3D {
                body,
                ..state.motion
            });
        }
        motions.is_empty() || self.group.world.restore_motion(&motions)
    }
    pub fn events(&mut self, slots: &[GameSpawnSlot]) -> Vec<GameSpawnContactEvent> {
        if !self.watching {
            return vec![];
        }
        let Some(batch) = self.group.batch() else {
            return vec![];
        };
        let mut events = vec![];
        for slot in slots.iter().filter(|s| s.active) {
            let entity = slot.handle();
            let body = self.group.id(entity);
            if body <= 0 {
                continue;
            }
            for contact in self.group.world.contact_events(body) {
                events.push(GameSpawnContactEvent {
                    entity,
                    body,
                    other_body: contact.saturating_abs(),
                    entering: contact > 0,
                    batch,
                });
            }
        }
        events
    }
    pub fn apply(&mut self, world: &PhysicsWorld3D, input: BodyRequest) -> BodyUpdate {
        let mut result = BodyUpdate::default();
        result.ok = match input.op {
            BodyOp::Sync => self.sync(world, &input),
            BodyOp::Rig => self.sync_rig(world, &input),
            BodyOp::Drive => self.drive(world, &input),
            BodyOp::Sample => true,
            BodyOp::Clear => self.clear(),
            BodyOp::Capture => {
                result.motions = self.capture(&input.slots);
                true
            }
            BodyOp::Restore => self.restore(&input.slots, &input.motions),
            BodyOp::Deliver => {
                if input.watch {
                    result.events = self.events(&input.slots);
                }
                true
            }
        };
        if result.ok
            && matches!(
                input.op,
                BodyOp::Sync | BodyOp::Rig | BodyOp::Sample | BodyOp::Clear | BodyOp::Restore
            )
        {
            result.poses = self.sample(&input.slots);
        }
        result.owns = !self.group.name.is_empty();
        result
    }
}
