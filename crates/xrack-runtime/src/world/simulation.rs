//! One solver for the live rigid bodies. Separate probes never advance it.
use super::*;
use crate::{PhysicsBodyMotion3D, PhysicsBodySpec, PhysicsJointSpec, PhysicsShapeSpec};
use WorldStatus::*;

fn shape(name: &str, position: Point3D, size: Vector3D) -> PhysicsShapeSpec {
    PhysicsShapeSpec {
        shape: name.into(),
        position,
        size,
        angles: [0.; 3],
        mesh: String::new(),
    }
}
fn dimensions(
    s: &WorldShape,
    m: Transform3D,
    q: Quaternion3D,
    scale: Vector3D,
) -> (Vector2D, Vector3D) {
    let (x, y) = (s.map_size.x.0, s.map_size.y.0);
    let inv = q.inverse();
    let transform = |v| inv.rotate(m.map_vector(v));
    let v = s.size;
    if s.kind == WorldShapeKind::Box {
        let a = transform(Vector3D::new(v.x, 0., 0.));
        let b = transform(Vector3D::new(0., v.y, 0.));
        let c = transform(Vector3D::new(0., 0., v.z));
        let spans = Vector3D::new(
            a.x.abs() + b.x.abs() + c.x.abs(),
            a.y.abs() + b.y.abs() + c.y.abs(),
            a.z.abs() + b.z.abs() + c.z.abs(),
        );
        (
            Vector2D::new(Length(x * scale.x), Length(y * scale.y)),
            spans,
        )
    } else {
        let width = x * scale.x.max(scale.y);
        let spine = transform(Vector3D::new(0., v.y - v.x, 0.));
        let d = v.x * scale.x.max(scale.y).max(scale.z) + spine.x.hypot(spine.z);
        (
            Vector2D::new(Length(width), Length(width + (y - x) * scale.y)),
            Vector3D::new(d, d + spine.y.abs(), d),
        )
    }
}
fn probe(specs: Vec<PhysicsBodySpec>, volumes: &[WorldVolume]) -> Checked<Vec<WorldOverlap>> {
    if !volumes.iter().any(|v| v.sensor) {
        return Ok(vec![]);
    }
    let world = PhysicsWorld3D::new(Vector3D::default(), 1. / 60.);
    if !world.sync_bodies(specs, |_| None) || !world.step() {
        return Err(InvalidCollider);
    }
    let mut out = vec![];
    let mut targets = HashMap::new();
    for v in volumes.iter().filter(|v| !v.sensor && v.piece == 0) {
        targets.insert(world.body_by_id(&v.handle.key()), (v.index, v.handle));
    }
    for v in volumes.iter().filter(|v| v.sensor && v.piece == 0) {
        let ids = world.trigger_bodies(world.body_by_id(&v.handle.key()));
        let mut hits = ids
            .iter()
            .filter_map(|key| targets.get(key))
            .collect::<Vec<_>>();
        hits.sort_by_key(|x| x.0);
        out.extend(hits.into_iter().map(|&(_, body)| WorldOverlap {
            sensor: v.handle,
            body,
        }));
    }
    Ok(out)
}
fn diff<T: PartialEq + Clone>(a: &[T], b: &[T]) -> Vec<T> {
    a.iter().filter(|v| !b.contains(v)).cloned().collect()
}
fn angles(initial: Quaternion3D, current: Quaternion3D) -> Vector3D {
    let q = initial.inverse().then(current);
    let x = q.rotate(Vector3D::new(1., 0., 0.));
    let y = q.rotate(Vector3D::new(0., 1., 0.));
    let z = q.rotate(Vector3D::new(0., 0., 1.));
    let h = x.x.hypot(x.y);
    Vector3D::new(
        if h < 1e-8 {
            0.
        } else {
            y.z.atan2(z.z).to_degrees()
        },
        (-x.z).atan2(h).to_degrees(),
        if h < 1e-8 {
            (-y.x).atan2(y.y)
        } else {
            x.y.atan2(x.x)
        }
        .to_degrees(),
    )
}
fn joint_name(i: usize) -> String {
    format!("joint/{i}")
}
fn motor(sim: &PhysicsWorld3D, native: i64, m: &WorldJointMotor, target: f64) -> bool {
    sim.set_joint_position_motor(native, target, m.stiffness, m.damping, m.max_force)
}
fn report(sim: &PhysicsWorld3D, id: i64, fixed: bool, enabled: bool) -> bool {
    sim.set_contact_reports(id, enabled, enabled && !fixed)
        && (fixed || sim.set_contact_events(id, enabled))
}
impl WorldFrame {
    fn root_handle(&self, id: &str) -> Option<GameSpawnHandle> {
        self.entities
            .iter()
            .find(|e| {
                e.id == id
                    && self
                        .snapshot
                        .items
                        .get(e.index as usize)
                        .is_some_and(|p| p.parent < 0)
            })
            .map(|e| e.handle)
    }
    pub(super) fn sync(
        &mut self,
        c: &WorldConfig,
        old: &Self,
        sim: &PhysicsWorld3D,
        op: WorldOp,
    ) -> Checked<()> {
        let mut planar = Vec::new();
        let mut scene = Vec::new();
        let mut bodies = Vec::new();
        let mut drives = Vec::new();
        self.volumes.clear();
        for (index, collider) in c.colliders.iter().enumerate() {
            let Some(e) = self
                .entities
                .iter()
                .find(|e| e.id == collider.id && e.part == collider.part)
            else {
                continue;
            };
            let h = e.handle;
            let i = e.index as usize;
            let p = &self.slots[h.slot as usize];
            let root = &self.snapshot.items[self.snapshot.items[i].anchor as usize];
            let m = self.matrix(i).ok_or(InvalidPose)?;
            let mut flat_shapes = vec![];
            let mut shapes = vec![];
            for (piece, s) in collider.shapes.iter().enumerate() {
                let name = match s.kind {
                    WorldShapeKind::Box => "box",
                    WorldShapeKind::Sphere => "sphere",
                    WorldShapeKind::Capsule => "capsule",
                };
                let map_offset = root.map_transform().map_vector(s.map_offset);
                let offset = m.map_vector(s.offset);
                let (pixels, size) = dimensions(s, m, p.orientation, root.scale);
                let depth = if s.kind == WorldShapeKind::Box {
                    1.
                } else {
                    pixels.x.0 / 100.
                };
                flat_shapes.push(shape(
                    name,
                    Point3D::new(
                        s.map_offset.x.0 * root.scale.x / 100.,
                        s.map_offset.y.0 * root.scale.y / 100.,
                        0.,
                    ),
                    Vector3D::new(pixels.x.0 / 100., pixels.y.0 / 100., depth),
                ));
                shapes.push(shape(
                    name,
                    point(p.orientation.inverse().rotate(offset)),
                    size,
                ));
                self.volumes.push(WorldVolume {
                    index: index as i64,
                    piece: piece as i64,
                    kind: s.kind,
                    handle: h,
                    sensor: collider.sensor,
                    layer: collider.layer,
                    mask: collider.mask,
                    center: shift(p.center, map_offset),
                    angle: -root.rotation.z,
                    map_size: pixels,
                    orientation: p.orientation,
                    size,
                    position: add(p.position, offset),
                });
            }
            let spec = PhysicsBodySpec {
                id: h.key(),
                kind: if collider.sensor { "trigger" } else { "fixed" }.into(),
                position: p.position,
                rotation: Vector3D::default(),
                orientation: Some(p.orientation),
                collision: Some((collider.layer, collider.mask)),
                axis_locks: None,
                shapes,
                mass: 1.,
                friction: 0.5,
                restitution: 0.,
            };
            planar.push(PhysicsBodySpec {
                position: Point3D::new(p.center.x.0 / 100., p.center.y.0 / 100., 0.),
                orientation: Some(Quaternion3D::from_axis_angle(
                    Vector3D::new(0., 0., 1.),
                    -root.rotation.z,
                )),
                shapes: flat_shapes,
                ..spec.clone()
            });
            if op != WorldOp::Finish
                && !collider.sensor
                && self.snapshot.items[i].parent < 0
                && let Some(b) = c.rigid_bodies.iter().find(|b| b.id == e.id)
            {
                let flat = b.mode == WorldBodyMode::Planar;
                drives.push((h, b, sim.body_by_id(&spec.id)));
                bodies.push(PhysicsBodySpec {
                    kind: if b.mode == WorldBodyMode::Fixed {
                        "fixed"
                    } else {
                        "dynamic"
                    }
                    .into(),
                    mass: b.mass,
                    friction: b.friction,
                    restitution: b.restitution,
                    axis_locks: Some((
                        if flat { 4 } else { 0 },
                        if b.lock_rotation {
                            7
                        } else if flat {
                            3
                        } else {
                            0
                        },
                    )),
                    ..spec.clone()
                });
            }
            scene.push(spec);
        }
        self.map_overlaps = probe(planar, &self.volumes)?;
        self.scene_overlaps = probe(scene, &self.volumes)?;
        self.events.lost_map = diff(&old.map_overlaps, &self.map_overlaps);
        self.events.lost_scene = diff(&old.scene_overlaps, &self.scene_overlaps);
        self.events.new_map = diff(&self.map_overlaps, &old.map_overlaps);
        self.events.new_scene = diff(&self.scene_overlaps, &old.scene_overlaps);
        if op != WorldOp::Finish {
            let mut joints = Vec::new();
            let mut motors = vec![];
            self.joint_states.clear();
            for (i, j) in c.joints.iter().enumerate() {
                let (Some(first), Some(second)) =
                    (self.root_handle(&j.first), self.root_handle(&j.second))
                else {
                    continue;
                };
                let kind = match j.kind {
                    WorldJointKind::Fixed => "fixed",
                    WorldJointKind::Spherical => "spherical",
                    WorldJointKind::Revolute => "revolute",
                    WorldJointKind::Prismatic => "prismatic",
                    WorldJointKind::Distance => "distance",
                };
                let axes = |v: Vector3D| Vector3D::new(v.y, v.x, v.z);
                let key = joint_name(i);
                let mut target = 0.;
                let drive = c.motors.iter().find(|m| m.id == j.id);
                if let Some(m) = drive {
                    let saved = self
                        .snapshot
                        .targets
                        .iter()
                        .find(|t| op == WorldOp::Restore && t.id == j.id);
                    let last = old
                        .joint_states
                        .iter()
                        .find(|s| s.id == j.id && s.first == first && s.second == second);
                    target = saved
                        .map(|s| s.target)
                        .or_else(|| last.map(|s| s.target))
                        .unwrap_or(m.target);
                    motors.push((i, m, target, sim.joint_by_id(&key)));
                }
                self.joint_states.push(WorldJointState {
                    id: j.id.clone(),
                    kind: j.kind,
                    first,
                    second,
                    min: j.min,
                    max: j.max,
                    target,
                    motor: drive.is_some(),
                    ..Default::default()
                });
                joints.push(PhysicsJointSpec {
                    id: key,
                    kind: kind.into(),
                    first: first.key(),
                    second: second.key(),
                    first_anchor: j.first_anchor,
                    second_anchor: j.second_anchor,
                    first_rotation: axes(j.first_rotation),
                    second_rotation: axes(j.second_rotation),
                    min: Some(j.min),
                    max: Some(j.max),
                });
            }
            if (!bodies.is_empty() || !old.motions.is_empty())
                && (!sim.sync_scene(bodies, joints, |_| None) || !sim.set_gravity(c.gravity))
            {
                return Err(InvalidBody);
            }
            self.motions.clear();
            let mut moved = vec![];
            for (h, b, previous) in drives {
                let body = sim.body_by_id(&h.key());
                let fixed = b.mode == WorldBodyMode::Fixed;
                if body == 0 || !report(sim, body, fixed, c.report_contacts) {
                    return Err(InvalidBody);
                }
                if !fixed {
                    if !sim.set_soft_ccd(body, c.contact_prediction) {
                        return Err(InvalidBody);
                    }
                    let prior = old.motions.iter().find(|p| p.handle == h);
                    let slot = &self.slots[h.slot as usize];
                    if let Some(last) = prior.filter(|_| body == previous) {
                        if last.position != slot.position || last.orientation != slot.orientation {
                            moved.push(PhysicsBodyMotion3D {
                                body,
                                position: slot.position,
                                orientation: slot.orientation,
                                velocity: last.velocity,
                                angular_velocity: last.angular_velocity,
                            });
                        }
                    } else {
                        let (v, w) = self
                            .snapshot
                            .motions
                            .iter()
                            .find(|p| op == WorldOp::Restore && p.id == b.id)
                            .map(|p| (p.velocity, p.angular_velocity))
                            .or_else(|| prior.map(|p| (p.velocity, p.angular_velocity)))
                            .unwrap_or((b.velocity, b.angular_velocity));
                        if !sim.set_gravity_scale(body, b.gravity_scale)
                            || !sim.set_linear_velocity(body, v)
                            || !sim.set_angular_velocity(body, w)
                        {
                            return Err(InvalidBody);
                        }
                    }
                }
                self.motions.push(WorldMotion {
                    id: b.id.clone(),
                    handle: h,
                    mode: b.mode,
                    ..Default::default()
                });
            }
            if !moved.is_empty() && !sim.restore_motion(&moved) {
                return Err(InvalidPose);
            }
            for (i, m, target, before) in motors {
                let id = sim.joint_by_id(&joint_name(i));
                if id == 0 || (before != id && !motor(sim, id, m, target)) {
                    return Err(InvalidJoint);
                }
            }
        }
        self.sample(c, sim);
        self.contact_changes(c, sim, old, op == WorldOp::Finish);
        Ok(())
    }

    fn sample(&mut self, c: &WorldConfig, sim: &PhysicsWorld3D) {
        self.snapshot.motions.clear();
        self.snapshot.targets.clear();
        for m in &mut self.motions {
            let id = sim.body_by_id(&m.handle.key());
            m.position = sim.position(id);
            m.orientation = sim.orientation(id);
            m.velocity = sim.velocity(id);
            m.angular_velocity = sim.angular_velocity(id);
            m.sleeping = sim.is_sleeping(id);
            if m.mode != WorldBodyMode::Fixed {
                m.mass = sim.mass(id);
                self.snapshot.motions.push(WorldSavedMotion {
                    id: m.id.clone(),
                    velocity: m.velocity,
                    angular_velocity: m.angular_velocity,
                });
            }
        }
        for s in &mut self.joint_states {
            let Some(i) = c.joints.iter().position(|j| j.id == s.id) else {
                continue;
            };
            let id = sim.joint_by_id(&joint_name(i));
            s.first_anchor = sim.joint_anchor(id, 0);
            s.second_anchor = sim.joint_anchor(id, 1);
            s.axis = sim.orientation(sim.body_by_id(&s.first.key())).rotate(
                Quaternion3D::from_euler(c.joints[i].first_rotation)
                    .rotate(Vector3D::new(1., 0., 0.)),
            );
            s.position = sim.joint_position(id);
            s.linear_impulse = sim.joint_linear_impulse(id);
            s.angular_impulse = sim.joint_angular_impulse(id);
            if s.motor {
                self.snapshot.targets.push(WorldMotorTarget {
                    id: s.id.clone(),
                    target: s.target,
                });
            }
        }
    }
    pub(super) fn control(
        &mut self,
        c: &WorldConfig,
        sim: &PhysicsWorld3D,
        cmd: &WorldRequest,
    ) -> Checked<()> {
        if cmd.op == WorldOp::Drive {
            let state = self
                .joint_states
                .iter_mut()
                .find(|s| s.id == cmd.name && s.motor)
                .ok_or(InvalidJoint)?;
            let i = c
                .joints
                .iter()
                .position(|j| j.id == cmd.name)
                .ok_or(InvalidJoint)?;
            let m = c
                .motors
                .iter()
                .find(|m| m.id == cmd.name)
                .ok_or(InvalidJoint)?;
            if !(state.min..=state.max).contains(&cmd.target)
                || !motor(sim, sim.joint_by_id(&joint_name(i)), m, cmd.target)
            {
                return Err(InvalidJoint);
            }
            state.target = cmd.target;
        } else {
            let b = self
                .motions
                .iter()
                .find(|b| b.handle == cmd.handle)
                .ok_or(InvalidBody)?;
            let v = cmd.vector;
            if b.mode == WorldBodyMode::Fixed
                || (b.mode == WorldBodyMode::Planar && v.z != 0.)
                || ![v.x, v.y, v.z].iter().all(|x| x.abs() <= 1e6)
                || !sim.apply_impulse(sim.body_by_id(&cmd.handle.key()), v)
            {
                return Err(InvalidBody);
            }
        }
        self.sample(c, sim);
        Ok(())
    }
    pub(super) fn advance(&mut self, c: &WorldConfig, sim: &PhysicsWorld3D) -> Checked<()> {
        if !self.motions.iter().any(|m| m.mode != WorldBodyMode::Fixed) || !self.pending.is_empty()
        {
            return Err(InvalidBody);
        }
        let mut proposals = vec![];
        for m in &self.motions {
            let body = sim.body_by_id(&m.handle.key());
            let fixed = m.mode == WorldBodyMode::Fixed;
            if body <= 0 || !report(sim, body, fixed, c.report_contacts) {
                return Err(InvalidBody);
            }
            if !fixed {
                let edit = self.edit_of(m.handle).ok_or(InvalidBody)?;
                let initial = self.snapshot.items[edit.index as usize].pose.orientation;
                proposals.push((body, edit, initial));
            }
        }
        if !sim.step() {
            return Err(InvalidBody);
        }
        self.pending = proposals
            .into_iter()
            .map(|(body, mut edit, initial)| {
                edit.position = sim.position(body);
                edit.rotation = angles(initial, sim.orientation(body));
                edit
            })
            .collect();
        Ok(())
    }
    pub(super) fn rollback(&self, sim: &PhysicsWorld3D) {
        let before = self
            .motions
            .iter()
            .filter(|m| m.mode != WorldBodyMode::Fixed)
            .map(|m| PhysicsBodyMotion3D {
                body: sim.body_by_id(&m.handle.key()),
                position: m.position,
                orientation: m.orientation,
                velocity: m.velocity,
                angular_velocity: m.angular_velocity,
            })
            .collect::<Vec<_>>();
        sim.restore_motion(&before);
    }
    fn contact_changes(&mut self, c: &WorldConfig, sim: &PhysicsWorld3D, old: &Self, step: bool) {
        let mut pairs = vec![];
        if c.report_contacts && step {
            for receiver in self
                .motions
                .iter()
                .filter(|m| m.mode != WorldBodyMode::Fixed)
            {
                let id = sim.body_by_id(&receiver.handle.key());
                let points = sim.contacts(id);
                let touching = sim.contact_bodies(id);
                let mut seen = HashSet::new();
                for body in touching
                    .iter()
                    .copied()
                    .chain(points.iter().map(|p| p.body))
                {
                    if !seen.insert(body) {
                        continue;
                    }
                    let Some(peer) = self
                        .motions
                        .iter()
                        .find(|m| sim.body_by_id(&m.handle.key()) == body)
                    else {
                        continue;
                    };
                    if peer.mode != WorldBodyMode::Fixed
                        && peer.handle.ticket <= receiver.handle.ticket
                    {
                        continue;
                    }
                    let samples = points
                        .iter()
                        .filter(|p| p.body == body)
                        .map(|p| WorldContactPoint {
                            position: p.position,
                            normal: p.normal,
                            impulse: p.impulse,
                            normal_impulse: p.normal_impulse,
                        })
                        .collect::<Vec<_>>();
                    pairs.push(WorldContact {
                        key: format!("{}:{}", receiver.handle.ticket, peer.handle.ticket),
                        body: receiver.handle,
                        other: peer.handle,
                        touching: touching.contains(&body),
                        normal_impulse: samples.iter().map(|p| p.normal_impulse).sum(),
                        points: samples,
                    });
                }
            }
        } else if c.report_contacts {
            let unchanged = |h| {
                self.index(h).zip(old.index(h)).is_some_and(|(a, b)| {
                    let (x, y) = (&self.snapshot.items[a], &old.snapshot.items[b]);
                    x.pose.position == y.pose.position
                        && x.pose.orientation == y.pose.orientation
                        && x.rotation == y.rotation
                        && x.scale == y.scale
                })
            };
            pairs.extend(
                old.contacts
                    .iter()
                    .filter(|p| unchanged(p.body) && unchanged(p.other))
                    .cloned(),
            );
        }
        let changes = |a: &[WorldContact], b: &[WorldContact]| {
            a.iter()
                .filter(|x| x.touching && !b.iter().any(|y| y.key == x.key && y.touching))
                .cloned()
                .collect()
        };
        self.events.ended = changes(&old.contacts, &pairs);
        self.events.started = changes(&pairs, &old.contacts);
        if step {
            self.events.solved = pairs
                .iter()
                .filter(|p| p.normal_impulse > 0.)
                .cloned()
                .collect();
        }
        self.contacts = pairs;
    }
}
