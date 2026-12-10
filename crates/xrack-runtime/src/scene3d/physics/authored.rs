//! Reconcile authored body declarations with a running simulation.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
};

use rapier3d::prelude::{
    ColliderBuilder, GenericJoint, GenericJointBuilder, Pose, RigidBodyBuilder, Vector,
};

use super::{
    BodyControl, PhysicsCollider3D, PhysicsShape3D, PhysicsWorld3D, Simulation, TransitionListener,
    authored_controls::PreparedBodyControl,
    body_settings::{BodySettings, PreparedBodySettings},
    character::Character,
    collider_material,
    dynamics::install_axis_locks,
    joints::{JointKind, distance_coupling, set_distance_axis},
    scene_pose, sensor_collider,
};
use crate::scene3d::hierarchy::CollisionShapeSpec;
use crate::{MountedItemId, Point3D, RecordList, RecordValue, Value, Vector3D, scene3d::MeshAsset};

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsShapeSpec {
    pub shape: String,
    pub position: Point3D,
    pub size: Vector3D,
    pub angles: [f64; 3],
    pub mesh: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsBodySpec {
    pub id: String,
    pub kind: String,
    pub position: Point3D,
    pub rotation: Vector3D,
    pub shapes: Vec<PhysicsShapeSpec>,
    pub mass: f64,
    pub friction: f64,
    pub restitution: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsJointSpec {
    pub id: String,
    pub kind: String,
    pub first: String,
    pub second: String,
    pub first_anchor: Point3D,
    pub second_anchor: Point3D,
    pub first_rotation: Vector3D,
    pub second_rotation: Vector3D,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

pub(super) struct AuthoredJoint {
    owner: Option<MountedItemId>,
    pub(super) handle: Option<i64>,
    pub(super) endpoints: [i64; 2],
    spec: PhysicsJointSpec,
}

struct PreparedBody {
    spec: PhysicsBodySpec,
    meshes: BTreeMap<String, Option<MeshAsset>>,
    pose: Pose,
    builder: RigidBodyBuilder,
    colliders: Vec<ColliderBuilder>,
    character: Option<Character>,
    control: Option<BodyControl>,
    input: Option<PreparedBodyControl>,
    settings: Option<BodySettings>,
    prepared_settings: Option<PreparedBodySettings>,
    follows_default_density: bool,
}

struct PreparedJoint {
    spec: PhysicsJointSpec,
    endpoints: [i64; 2],
    kind: JointKind,
    data: GenericJoint,
}

#[derive(Default)]
struct JointChanges {
    remove: Vec<String>,
    add: Vec<PreparedJoint>,
}

pub(in crate::scene3d) struct PhysicsBodyBindings<'a> {
    pub controls: &'a BTreeMap<String, BodyControl>,
    pub settings: &'a BTreeMap<String, BodySettings>,
    pub listeners: &'a BTreeMap<String, TransitionListener>,
}

pub(super) struct AuthoredBody {
    owner: Option<MountedItemId>,
    placement: Pose,
    pub(super) handle: i64,
    control: Option<BodyControl>,
    settings: Option<BodySettings>,
    spec: PhysicsBodySpec,
    meshes: BTreeMap<String, Option<MeshAsset>>,
}

impl PhysicsBodySpec {
    fn from_record(row: &RecordValue) -> Option<Self> {
        let Value::String(id) = row.field("id")? else {
            return None;
        };
        let Value::String(kind) = row.field("body-kind")? else {
            return None;
        };
        let Value::Point3D(position) = row.field("position")? else {
            return None;
        };
        let Value::RecordList(shapes) = row.field("shapes")? else {
            return None;
        };
        let rotation = match row.field("rotation") {
            Some(Value::Vector3D(value)) => *value,
            None => Vector3D::default(),
            _ => return None,
        };
        let number = |name, default| match row.field(name) {
            Some(Value::Float(value)) => Some(*value),
            None => Some(default),
            _ => None,
        };
        let (_, shapes) = shapes.model().inspect_rows(0, usize::MAX, |row| {
            let shape = CollisionShapeSpec::from_record(row)?;
            Some(PhysicsShapeSpec {
                shape: shape.shape.to_owned(),
                position: shape.position,
                size: shape.size,
                angles: shape.angles,
                mesh: shape.mesh.to_owned(),
            })
        });
        Some(Self {
            id: id.clone(),
            kind: kind.clone(),
            position: *position,
            rotation,
            shapes: shapes.into_iter().collect::<Option<Vec<_>>>()?,
            mass: number("mass", 1.0)?,
            friction: number("friction", 0.5)?,
            restitution: number("restitution", 0.0)?,
        })
    }

    fn prepare(
        &self,
        imported: &impl Fn(&str) -> Option<MeshAsset>,
    ) -> Option<(RigidBodyBuilder, Vec<ColliderBuilder>)> {
        let parts = self
            .shapes
            .iter()
            .map(|shape| {
                PhysicsShape3D::new_with_mesh(
                    &shape.shape,
                    shape.position,
                    shape.size,
                    shape.angles,
                    &shape.mesh,
                    imported,
                )
            })
            .collect::<Option<Vec<_>>>()?;
        let shapes = PhysicsCollider3D::from_shapes(parts);
        let material = |collider| collider_material(collider, self.friction, self.restitution);
        let (body, colliders) = match self.kind.as_str() {
            "fixed" => (
                RigidBodyBuilder::fixed(),
                shapes.into_surface_builders(true, self.friction, self.restitution)?,
            ),
            "dynamic" => {
                let mass = self.mass as f32;
                if !(mass > 0.0 && mass.is_finite() && mass.recip().is_finite()) {
                    return None;
                }
                (
                    RigidBodyBuilder::dynamic().ccd_enabled(true),
                    vec![material(shapes.into_convex()?.mass(mass))?],
                )
            }
            "kinematic" => (
                RigidBodyBuilder::kinematic_position_based().ccd_enabled(true),
                shapes.into_surface_builders(false, self.friction, self.restitution)?,
            ),
            "trigger" => (
                RigidBodyBuilder::fixed(),
                vec![sensor_collider(shapes.into_convex()?)],
            ),
            _ => return None,
        };
        (!colliders.is_empty()).then_some((body, colliders))
    }
}

impl PhysicsJointSpec {
    fn from_record(row: &RecordValue) -> Option<Self> {
        let string = |name| match row.field(name)? {
            Value::String(value) => Some(value.clone()),
            _ => None,
        };
        let point = |name| match row.field(name)? {
            Value::Point3D(value) => Some(*value),
            _ => None,
        };
        let rotation = |name| match row.field(name) {
            Some(Value::Vector3D(value)) => Some(*value),
            None => Some(Vector3D::default()),
            _ => None,
        };
        let number = |name| match row.field(name) {
            Some(Value::Float(value)) => Some(Some(*value)),
            None => Some(None),
            _ => None,
        };
        Some(Self {
            id: string("id")?,
            kind: string("joint-kind")?,
            first: string("first")?,
            second: string("second")?,
            first_anchor: point("first-anchor")?,
            second_anchor: point("second-anchor")?,
            first_rotation: rotation("first-rotation")?,
            second_rotation: rotation("second-rotation")?,
            min: number("min")?,
            max: number("max")?,
        })
    }

    fn prepare(&self, kind: JointKind, [first, second]: [Pose; 2]) -> Option<GenericJoint> {
        let a = scene_pose(self.first_anchor, self.first_rotation)?;
        let b = scene_pose(self.second_anchor, self.second_rotation)?;
        let mut joint = GenericJointBuilder::new(kind.locked_axes())
            .local_frame1(a)
            .local_frame2(b);
        let mut lower = 0.0;
        match (kind, self.min, self.max) {
            (JointKind::Fixed | JointKind::Spherical, _, _)
            | (JointKind::Prismatic | JointKind::Revolute, None, None) => {}
            (JointKind::Distance, min, Some(max)) => {
                let (axis, limits) = kind.limits(min.unwrap_or(0.0), max)?;
                lower = limits[0];
                joint = joint.limits(axis, limits);
            }
            (JointKind::Prismatic | JointKind::Revolute, Some(min), Some(max)) => {
                let (axis, limits) = kind.limits(min, max)?;
                joint = joint.limits(axis, limits);
            }
            _ => return None,
        }
        let mut joint = joint.build();
        if kind == JointKind::Distance {
            joint.coupled_axes = distance_coupling(lower);
            if joint.coupled_axes.is_empty() {
                let offset = (second * b).translation - (first * a).translation;
                let axis = offset.try_normalize().unwrap_or(Vector::X);
                set_distance_axis(&mut joint, first, second, axis);
            }
        }
        Some(joint)
    }
}

impl Simulation {
    fn prepare_authored_joints(
        &self,
        specs: &[PhysicsJointSpec],
        body_ids: &BTreeSet<&str>,
        pending: &[PreparedBody],
        owner: Option<MountedItemId>,
        placement: Pose,
    ) -> Option<JointChanges> {
        let pending: BTreeMap<_, _> = pending
            .iter()
            .enumerate()
            .map(|(index, body)| {
                let id = self.next_id.checked_add(i64::try_from(index).ok()?)?;
                Some((
                    body.spec.id.as_str(),
                    (id, body.spec.kind.as_str(), body.pose),
                ))
            })
            .collect::<Option<_>>()?;
        let endpoint = |name: &str| {
            if let Some(&endpoint) = pending.get(name) {
                return Some(endpoint);
            }
            if !body_ids.contains(name) {
                return None;
            }
            let body = self.authored_bodies.get(name)?;
            let handle = *self.bodies.get(&body.handle)?;
            let pose = *self.world.bodies.get(handle)?.position();
            let pose = if body.placement == placement {
                pose
            } else {
                placement * body.placement.inverse() * pose
            };
            Some((body.handle, body.spec.kind.as_str(), pose))
        };
        let mut retained = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut changes = JointChanges::default();
        for spec in specs {
            if spec.id.trim().is_empty() || !seen.insert(spec.id.as_str()) {
                return None;
            }
            let (first, first_kind, first_pose) = endpoint(&spec.first)?;
            let (second, second_kind, second_pose) = endpoint(&spec.second)?;
            if first == second
                || [first_kind, second_kind].contains(&"trigger")
                || ![first_kind, second_kind].contains(&"dynamic")
            {
                return None;
            }
            let endpoints = [first, second];
            if let Some(current) = self.authored_joints.get(&spec.id) {
                if current.owner != owner {
                    return None;
                }
                if current.endpoints == endpoints && &current.spec == spec {
                    retained.insert(spec.id.as_str());
                    continue;
                }
            }
            let kind = JointKind::parse(&spec.kind)?;
            let data = spec.prepare(kind, [first_pose, second_pose])?;
            changes.add.push(PreparedJoint {
                spec: spec.clone(),
                endpoints,
                kind,
                data,
            });
        }
        for (name, joint) in self
            .authored_joints
            .iter()
            .filter(|(name, joint)| joint.owner == owner && !retained.contains(name.as_str()))
        {
            if let Some(handle) = joint.handle {
                let entry = self.joints.get(&handle)?;
                self.world.impulse_joints.get(entry.handle)?;
            }
            changes.remove.push(name.clone());
        }
        Some(changes)
    }
}

fn authored_by_id<'a, T>(entries: &'a BTreeMap<String, T>, id: &str) -> Option<&'a T> {
    if let Some(entry) = entries.get(id) {
        return Some(entry);
    }
    let mut matches = entries.iter().filter_map(|(key, entry)| {
        let (_, name) = key.split_once('\0')?;
        (name == id).then_some(entry)
    });
    let entry = matches.next()?;
    matches.next().is_none().then_some(entry)
}

impl Simulation {
    pub(super) fn authored_body_handle(&self, scoped_id: &str) -> Option<i64> {
        self.authored_bodies.get(scoped_id).map(|body| body.handle)
    }
}

/// A scope remains registered while an accepted frame uses it.
pub(in crate::scene3d) struct SpatialPhysicsLease {
    world: PhysicsWorld3D,
    owner: MountedItemId,
}

impl SpatialPhysicsLease {
    pub(in crate::scene3d) fn world(&self) -> &PhysicsWorld3D {
        &self.world
    }

    pub(in crate::scene3d) fn matches(&self, world: &PhysicsWorld3D, owner: MountedItemId) -> bool {
        self.owner == owner && &self.world == world
    }
}

impl Drop for SpatialPhysicsLease {
    fn drop(&mut self) {
        if let Some(state) = &self.world.0 {
            state.spatial_scopes.borrow_mut().remove(&self.owner);
        }
        let _ = self
            .world
            .sync_spatial(self.owner, &[], &[], None, None, |_| None);
    }
}

impl PhysicsWorld3D {
    pub(in crate::scene3d) fn spatial_lease(
        &self,
        owner: MountedItemId,
    ) -> Option<Rc<SpatialPhysicsLease>> {
        let state = self.0.as_ref()?;
        let mut scopes = state.spatial_scopes.borrow_mut();
        if let Some(scope) = scopes.get(&owner).and_then(Weak::upgrade) {
            return Some(scope);
        }
        let scope = Rc::new(SpatialPhysicsLease {
            owner,
            world: self.clone(),
        });
        scopes.insert(owner, Rc::downgrade(&scope));
        Some(scope)
    }

    /// Synchronize a world-owned set of authored bodies, retaining unchanged definitions.
    pub fn sync_bodies(
        &self,
        specs: Vec<PhysicsBodySpec>,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> bool {
        self.sync_authored(&specs, None, None, imported, None, None)
            .is_some()
    }

    /// Reconcile named bodies and their local-frame constraints in a single update.
    pub fn sync_scene(
        &self,
        bodies: Vec<PhysicsBodySpec>,
        joints: Vec<PhysicsJointSpec>,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> bool {
        self.sync_authored(&bodies, Some(&joints), None, imported, None, None)
            .is_some()
    }

    pub(in crate::scene3d) fn sync_spatial(
        &self,
        owner: MountedItemId,
        bodies: &[PhysicsBodySpec],
        joints: &[PhysicsJointSpec],
        bindings: Option<PhysicsBodyBindings<'_>>,
        placement: Option<Pose>,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> Option<bool> {
        self.sync_authored(
            bodies,
            Some(joints),
            bindings,
            imported,
            Some(owner),
            placement,
        )
    }

    fn sync_authored(
        &self,
        specs: &[PhysicsBodySpec],
        joints: Option<&[PhysicsJointSpec]>,
        bindings: Option<PhysicsBodyBindings<'_>>,
        imported: impl Fn(&str) -> Option<MeshAsset>,
        owner: Option<MountedItemId>,
        placement: Option<Pose>,
    ) -> Option<bool> {
        let placement = placement.unwrap_or(Pose::IDENTITY);
        self.update_selectively(|simulation| {
            let mut seen = BTreeSet::new();
            let mut prepared = Vec::new();
            let mut relocated = Vec::new();
            let mut updated_inputs = Vec::new();
            let mut updated_masses = Vec::new();
            let mut updated_settings = Vec::new();
            for spec in specs {
                if spec.id.trim().is_empty() || !seen.insert(spec.id.as_str()) {
                    return None;
                }
                let control = bindings
                    .as_ref()
                    .and_then(|bindings| bindings.controls.get(&spec.id));
                let settings = bindings
                    .as_ref()
                    .and_then(|bindings| bindings.settings.get(&spec.id))
                    .copied();
                let authored_mass = control.and_then(BodyControl::mass);
                let input = match control {
                    Some(control @ BodyControl::Dynamic(_)) if spec.kind == "dynamic" => {
                        Some(control.prepare(placement)?)
                    }
                    Some(control @ BodyControl::Kinematic(_)) if spec.kind == "kinematic" => {
                        Some(control.prepare(placement)?)
                    }
                    Some(control @ BodyControl::Character(_)) if spec.kind == "character" => {
                        Some(control.prepare(placement)?)
                    }
                    Some(_) => return None,
                    None => None,
                };
                let meshes: BTreeMap<_, _> = spec
                    .shapes
                    .iter()
                    .filter(|shape| {
                        matches!(shape.shape.as_str(), "convex-mesh" | "mesh" | "heightfield")
                    })
                    .map(|shape| (shape.mesh.clone(), imported(&shape.mesh)))
                    .collect();
                if let Some(body) = simulation.authored_bodies.get(&spec.id) {
                    if body.owner != owner {
                        return None;
                    }
                    if &body.spec == spec
                        && body.meshes == meshes
                        && body.control.as_ref().and_then(BodyControl::dimensions)
                            == control.and_then(BodyControl::dimensions)
                    {
                        if body.control.as_ref() != control {
                            if let Some(input) = &input {
                                input.validate_retained(simulation, body.handle)?;
                            }
                            if let Some(mass) = authored_mass
                                && Some(mass) != body.control.as_ref().and_then(BodyControl::mass)
                            {
                                updated_masses.push((
                                    body.handle,
                                    simulation.prepare_authored_mass(body.handle, mass)?,
                                ));
                            }
                            updated_inputs.push((
                                spec.id.as_str(),
                                body.handle,
                                control.cloned(),
                                input,
                            ));
                        }
                        if body.settings != settings {
                            let prepared = match settings {
                                Some(settings) => Some(settings.prepare()?),
                                None => None,
                            };
                            updated_settings.push((
                                spec.id.as_str(),
                                body.handle,
                                settings,
                                prepared,
                            ));
                        }
                        if body.placement != placement {
                            let delta = placement * body.placement.inverse();
                            let handle = *simulation.bodies.get(&body.handle)?;
                            let rigid = simulation.world.bodies.get(handle)?;
                            let pose = delta * *rigid.position();
                            if !pose.translation.is_finite() {
                                return None;
                            }
                            relocated.push((spec.id.as_str(), body.handle, handle, delta, pose));
                        }
                        continue;
                    }
                }
                let (builder, mut colliders, character) = match control {
                    Some(BodyControl::Character(control)) => {
                        let (shape, character) = control.capsule()?;
                        (
                            RigidBodyBuilder::kinematic_position_based(),
                            vec![shape],
                            Some(character),
                        )
                    }
                    _ => {
                        let (builder, shapes) =
                            spec.prepare(&|key| meshes.get(key).and_then(Clone::clone))?;
                        (builder, shapes, None)
                    }
                };
                let follows_default_density = match authored_mass {
                    Some(mass) => {
                        mass.configure_colliders(simulation.default_density, &mut colliders)?
                    }
                    None => false,
                };
                let prepared_settings = match settings {
                    Some(settings) => Some(settings.prepare()?),
                    None => None,
                };
                let pose = placement * scene_pose(spec.position, spec.rotation)?;
                if !pose.translation.is_finite() {
                    return None;
                }
                prepared.push(PreparedBody {
                    spec: spec.clone(),
                    meshes,
                    pose,
                    builder: builder.pose(pose),
                    colliders,
                    character,
                    control: control.cloned(),
                    input,
                    settings,
                    prepared_settings,
                    follows_default_density,
                });
            }

            let joints = match joints {
                Some(joints) => simulation
                    .prepare_authored_joints(joints, &seen, &prepared, owner, placement)?,
                None => JointChanges::default(),
            };
            // Check allocations and removals before the first edit.
            let additions = prepared.len().checked_add(joints.add.len())?;
            simulation
                .next_id
                .checked_add(i64::try_from(additions).ok()?)?;
            let mut removed = Vec::new();
            for (id, existing) in &simulation.authored_bodies {
                if existing.owner == owner && !seen.contains(id.as_str()) {
                    removed.push((id.clone(), existing.handle));
                }
            }
            for handle in
                removed
                    .iter()
                    .map(|(_, handle)| *handle)
                    .chain(prepared.iter().filter_map(|body| {
                        simulation
                            .authored_bodies
                            .get(&body.spec.id)
                            .map(|body| body.handle)
                    }))
            {
                let body = simulation.bodies.get(&handle)?;
                simulation.world.bodies.get(*body)?;
            }
            let bodies_changed = !prepared.is_empty() || !removed.is_empty();
            let joints_changed = !joints.add.is_empty() || !joints.remove.is_empty();
            let poses_changed = !relocated.is_empty();
            for (id, body, handle, delta, pose) in relocated {
                let rigid = simulation.world.bodies.get_mut(handle)?;
                let next = delta * *rigid.next_position();
                let velocity = *rigid.vels();
                rigid.set_position(pose, true);
                if rigid.is_dynamic() {
                    rigid.set_linvel(delta.rotation * velocity.linvel, true);
                    rigid.set_angvel(delta.rotation * velocity.angvel, true);
                    let locks = rigid.locked_axes();
                    if !locks.is_empty() {
                        install_axis_locks(rigid, locks);
                    }
                }
                if rigid.is_kinematic() {
                    rigid.set_next_kinematic_position(next);
                }
                if let Some(motion) = simulation.kinematic_motion.get_mut(&body) {
                    motion.reframe(delta);
                }
                if let Some(character) = simulation.characters.get_mut(&body) {
                    character.reframe(delta);
                }
                simulation.snap_pose_history(body, pose);
                simulation.authored_bodies.get_mut(id)?.placement = placement;
            }
            if poses_changed {
                simulation.invalidate_query_bvh();
            }
            let mut inputs_changed = !updated_masses.is_empty();
            for (body, mass) in updated_masses {
                simulation.install_authored_mass(body, mass)?;
            }
            for (id, handle, control, input) in updated_inputs {
                if let Some(input) = input {
                    inputs_changed |= input.apply(simulation, handle)?;
                }
                simulation.authored_bodies.get_mut(id)?.control = control;
            }
            for (id, handle, settings, prepared) in updated_settings {
                if let Some(prepared) = prepared {
                    inputs_changed |= prepared.apply(simulation, handle)?;
                }
                simulation.authored_bodies.get_mut(id)?.settings = settings;
            }
            for name in joints.remove {
                if let Some(handle) = simulation.authored_joints.get(&name)?.handle {
                    simulation.remove_joint(handle)?;
                } else {
                    simulation.authored_joints.remove(&name);
                }
            }
            for (id, handle) in removed {
                simulation.remove_physics_body(handle)?;
                simulation.authored_bodies.remove(&id);
            }
            for PreparedBody {
                spec,
                meshes,
                builder,
                colliders,
                character,
                control,
                input,
                settings,
                prepared_settings,
                follows_default_density,
                ..
            } in prepared
            {
                if let Some(existing) = simulation.authored_bodies.remove(&spec.id) {
                    simulation.remove_physics_body(existing.handle)?;
                }
                let handle = simulation.insert_physics_body(builder, colliders, character)?;
                if follows_default_density {
                    simulation.default_density_bodies.insert(handle);
                }
                if let Some(input) = input {
                    input.apply(simulation, handle)?;
                }
                if let Some(prepared) = prepared_settings {
                    prepared.apply(simulation, handle)?;
                }
                let id = spec.id.clone();
                simulation.authored_bodies.insert(
                    id,
                    AuthoredBody {
                        owner,
                        placement,
                        handle,
                        control,
                        settings,
                        spec,
                        meshes,
                    },
                );
            }
            for joint in joints.add {
                let [first, second] = joint.endpoints;
                let endpoints = [
                    *simulation.bodies.get(&first)?,
                    *simulation.bodies.get(&second)?,
                ];
                let name = joint.spec.id.clone();
                let handle = simulation.register_joint(
                    endpoints,
                    joint.kind,
                    joint.data,
                    Some(name.clone()),
                )?;
                simulation.authored_joints.insert(
                    name,
                    AuthoredJoint {
                        owner,
                        handle: Some(handle),
                        endpoints: joint.endpoints,
                        spec: joint.spec,
                    },
                );
            }
            if let Some(bindings) = bindings {
                for (id, listener) in bindings.listeners {
                    if let Some(body) = simulation.authored_bodies.get(id) {
                        if listener.observes_contacts() && body.spec.kind != "trigger" {
                            simulation.contact_events.observe_declaratively(body.handle);
                        }
                        simulation.transitions.listen(body.handle, *listener);
                    }
                }
            }
            simulation.authored_changed |= bodies_changed;
            simulation.authored_joints_changed |= joints_changed;
            let changed = bodies_changed || joints_changed || poses_changed;
            Some((changed, changed || inputs_changed))
        })
    }

    /// Resolve a declared body by its authoring ID. Zero denotes a missing body.
    pub fn body_by_id(&self, id: &str) -> i64 {
        let read = || {
            let state = self.0.as_ref()?;
            state.authored_changed.track();
            let simulation = state.state.try_borrow().ok()?;
            authored_by_id(&simulation.authored_bodies, id).map(|body| body.handle)
        };
        read().unwrap_or(0)
    }

    /// Resolve a declared joint by its authoring ID. Zero denotes a missing joint.
    pub fn joint_by_id(&self, id: &str) -> i64 {
        let read = || {
            let state = self.0.as_ref()?;
            state.authored_joints_changed.track();
            let simulation = state.state.try_borrow().ok()?;
            authored_by_id(&simulation.authored_joints, id).and_then(|joint| joint.handle)
        };
        read().unwrap_or_default()
    }

    pub(crate) fn scene_poses<'a>(
        &self,
        ids: impl Iterator<Item = &'a str>,
    ) -> Option<Vec<Option<Pose>>> {
        let state = self.0.as_ref()?;
        state.authored_changed.track();
        let simulation = state.state.try_borrow().ok()?;
        let poses: Vec<_> = ids
            .map(|id| {
                let body = simulation.authored_bodies.get(id)?;
                simulation.render_pose(body.handle)
            })
            .collect();
        if poses.iter().any(Option::is_some) {
            state.changed.track();
            state.clock_changed.track();
            Some(poses)
        } else {
            None
        }
    }

    #[doc(hidden)]
    pub fn sync_body_records(
        &self,
        records: &RecordList,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> bool {
        let (_, specs) = records
            .model()
            .inspect_rows(0, usize::MAX, PhysicsBodySpec::from_record);
        specs
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .is_some_and(|specs| self.sync_bodies(specs, imported))
    }

    #[doc(hidden)]
    pub fn sync_scene_records(
        &self,
        bodies: &RecordList,
        joints: &RecordList,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> bool {
        let (_, bodies) = bodies
            .model()
            .inspect_rows(0, usize::MAX, PhysicsBodySpec::from_record);
        let (_, joints) = joints
            .model()
            .inspect_rows(0, usize::MAX, PhysicsJointSpec::from_record);
        let (Some(bodies), Some(joints)) = (
            bodies.into_iter().collect::<Option<Vec<_>>>(),
            joints.into_iter().collect::<Option<Vec<_>>>(),
        ) else {
            return false;
        };
        self.sync_scene(bodies, joints, imported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(id: &str, kind: &str, x: f64) -> PhysicsBodySpec {
        PhysicsBodySpec {
            id: id.into(),
            kind: kind.into(),
            position: Point3D::new(x, 0.0, 0.0),
            rotation: Vector3D::default(),
            shapes: vec![PhysicsShapeSpec {
                shape: "box".into(),
                position: Point3D::default(),
                size: Vector3D::new(1.0, 1.0, 1.0),
                angles: [0.0; 3],
                mesh: String::new(),
            }],
            mass: 1.0,
            friction: 0.3,
            restitution: 0.0,
        }
    }

    #[test]
    fn broken_authored_joint_stays_detached_until_the_declaration_changes() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.01);
        let bodies = vec![body("rack", "fixed", 0.0), body("panel", "dynamic", 1.0)];
        let spec = PhysicsJointSpec {
            id: "latch".into(),
            kind: "fixed".into(),
            first: "rack".into(),
            second: "panel".into(),
            first_anchor: Point3D::default(),
            second_anchor: Point3D::new(-1.0, 0.0, 0.0),
            first_rotation: Vector3D::default(),
            second_rotation: Vector3D::default(),
            min: None,
            max: None,
        };
        assert!(world.sync_scene(bodies.clone(), vec![spec.clone()], |_| None));
        let joint = world.joint_by_id("latch");
        let panel = world.body_by_id("panel");
        assert!(joint > 0 && panel > 0);
        assert!(world.set_joint_break_impulse(joint, 1.0, 0.0));
        assert!(world.apply_force(panel, Vector3D::new(1200.0, 0.0, 0.0)));
        assert!(world.step());
        assert!(world.joint_broken(joint));
        assert_eq!(world.joint_by_id("latch"), 0);

        assert!(world.sync_scene(bodies.clone(), vec![spec.clone()], |_| None));
        assert_eq!(world.joint_by_id("latch"), 0);
        assert_eq!(world.body_by_id("panel"), panel);
        assert!(world.sync_scene(bodies.clone(), Vec::new(), |_| None));
        assert!(world.sync_scene(bodies, vec![spec], |_| None));
        assert!(world.joint_by_id("latch") > joint);
    }

    #[test]
    fn invalid_character_input_does_not_publish_a_new_kinematic_target() {
        use super::super::CharacterControl;
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.01);
        let owner = MountedItemId::allocate();
        let mut rider = body("rider", "character", 20.0);
        rider.shapes.clear();
        let bodies = [body("platform", "kinematic", 0.0), rider];

        let controls = |x, speed| {
            BTreeMap::from([
                (
                    "platform".into(),
                    BodyControl::Kinematic(crate::scene3d::physics::KinematicTarget {
                        position: Point3D::new(x, 0.0, 0.0),
                        orientation: crate::Quaternion3D::IDENTITY,
                        pivot: Vector3D::default(),
                    }),
                ),
                (
                    "rider".into(),
                    BodyControl::Character(CharacterControl {
                        radius: 0.25,
                        segment_height: 0.7,
                        movement: Vector3D::new(speed, 0.0, 0.0),
                        gravity: None,
                        mid_air_control: true,
                        inherit_platform_velocity: false,
                        wall_slide_speed: 0.0,
                        wall_jump_speed: 0.0,
                        wall_jump_lock_seconds: 0.12,
                        air_jumps: 0,
                        air_jump_speed: 0.0,
                        step_height: None,
                        snap_distance: None,
                        max_slope: None,
                        push_mass: 1.0,
                        report_hits: false,
                    }),
                ),
            ])
        };
        let sync = |x, speed| {
            world.sync_spatial(
                owner,
                &bodies,
                &[],
                Some(PhysicsBodyBindings {
                    controls: &controls(x, speed),
                    settings: &BTreeMap::new(),
                    listeners: &BTreeMap::new(),
                }),
                None,
                |_| None,
            )
        };
        assert_eq!(sync(1.0, 0.0), Some(true));
        let platform = world.body_by_id("platform");
        let rider = world.body_by_id("rider");
        assert_ne!(platform, 0);
        assert_ne!(rider, 0);
        assert_eq!(sync(2.0, f64::NAN), None);
        assert!(world.step());
        assert_eq!(world.position(platform).x, 1.0);

        assert!(sync(2.0, 0.8).is_some());
        assert!(world.step());
        assert_eq!(world.position(platform).x, 2.0);
        assert!(world.position(rider).x > 20.0);
        assert_eq!(world.body_by_id("rider"), rider);
        assert_eq!(world.body_by_id("platform"), platform);
    }

    #[test]
    fn mounted_scope_keeps_constraints_and_releases_with_its_last_frame() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.01);
        let owner = MountedItemId::allocate();
        let first_frame = world.spatial_lease(owner).unwrap();
        let second_frame = world.spatial_lease(owner).unwrap();
        assert!(Rc::ptr_eq(&first_frame, &second_frame));
        let specs = [
            body("mount", "fixed", 0.0),
            body("platform", "dynamic", 1.0),
        ];
        let joints = [PhysicsJointSpec {
            id: "constraint".into(),
            kind: "fixed".into(),
            first: "mount".into(),
            second: "platform".into(),
            first_anchor: Point3D::default(),
            second_anchor: Point3D::new(-1.0, 0.0, 0.0),
            first_rotation: Vector3D::default(),
            second_rotation: Vector3D::default(),
            min: None,
            max: None,
        }];
        assert_eq!(
            world.sync_spatial(owner, &specs, &joints, None, None, |_| None),
            Some(true)
        );
        let platform = world.body_by_id("platform");
        let constraint = world.joint_by_id("constraint");
        assert_ne!(platform, 0);
        assert_ne!(constraint, 0);

        let translated = scene_pose(Point3D::new(4.0, 0.0, 0.0), Vector3D::default());
        assert_eq!(
            world.sync_spatial(owner, &specs, &joints, None, translated, |_| { None }),
            Some(true)
        );
        assert_eq!(world.position(platform), Point3D::new(5.0, 0.0, 0.0));
        assert_eq!(world.body_by_id("platform"), platform);
        assert_eq!(world.joint_by_id("constraint"), constraint);

        drop(first_frame);
        assert_eq!(world.joint_by_id("constraint"), constraint);
        drop(second_frame);
        assert_eq!(world.body_by_id("platform"), 0);
        assert_eq!(world.joint_by_id("constraint"), 0);
    }

    #[test]
    fn authored_scene_replaces_only_affected_constraints_and_rejects_invalid_edits() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.01);
        let mut bodies = vec![
            body("mount", "fixed", 0.0),
            body("door", "dynamic", 1.0),
            body("track", "fixed", 6.0),
            body("slider", "dynamic", 8.0),
        ];
        let origin = Point3D::default();
        let base = PhysicsJointSpec {
            id: "hinge".into(),
            kind: "revolute".into(),
            first: "mount".into(),
            second: "door".into(),
            first_anchor: origin,
            second_anchor: Point3D::new(-1.0, 0.0, 0.0),
            first_rotation: Vector3D::new(0.0, 0.0, 90.0),
            second_rotation: Vector3D::new(0.0, 0.0, 90.0),
            min: None,
            max: None,
        };
        let rail = PhysicsJointSpec {
            id: "rail".into(),
            kind: "prismatic".into(),
            first: "track".into(),
            second: "slider".into(),
            second_anchor: Point3D::new(-2.0, 0.0, 0.0),
            first_rotation: Vector3D::default(),
            second_rotation: Vector3D::default(),
            ..base.clone()
        };
        let joints = vec![base.clone(), rail.clone()];
        assert!(world.sync_scene(bodies.clone(), joints.clone(), |_| None));
        let mount = world.body_by_id("mount");
        let door = world.body_by_id("door");
        let hinge = world.joint_by_id("hinge");
        let rail_id = world.joint_by_id("rail");
        assert!(world.set_joint_motor(hinge, 80.0, 100.0));
        assert!(world.set_joint_motor(rail_id, 2.0, 100.0));
        for _ in 0..12 {
            assert!(world.step());
        }
        assert!(world.joint_position(hinge) > 1.0);
        let pose = world.position(door);
        let rail_position = world.joint_position(rail_id);
        let reversed = bodies.iter().rev().cloned().collect();
        assert!(world.sync_scene(reversed, vec![rail, base.clone()], |_| None));
        assert_eq!(world.body_by_id("door"), door);
        assert_eq!(world.joint_by_id("hinge"), hinge);
        assert_eq!(world.joint_by_id("rail"), rail_id);
        assert_eq!(world.position(door), pose);

        bodies[0].position.x = -0.3;
        let mut invalid = joints.clone();
        invalid[1].second = "missing".into();
        assert!(!world.sync_scene(bodies.clone(), invalid, |_| None));
        assert_eq!(world.body_by_id("mount"), mount);
        assert_eq!(world.joint_by_id("hinge"), hinge);
        assert!(world.sync_scene(bodies, joints, |_| None));
        assert_ne!(world.body_by_id("mount"), mount);
        assert_eq!(world.body_by_id("door"), door);
        assert_eq!(world.position(door), pose);
        assert_ne!(world.joint_by_id("hinge"), hinge);
        assert!(!world.remove_joint(hinge));
        assert_eq!(world.joint_by_id("rail"), rail_id);
        for _ in 0..8 {
            assert!(world.step());
        }
        assert!(world.joint_position(rail_id) > rail_position + 0.05);
        assert!(world.remove(door));
        assert_eq!(world.joint_by_id("hinge"), 0);
        assert!(world.remove_joint(rail_id));
        assert_eq!(world.joint_by_id("rail"), 0);
    }

    #[test]
    fn reconciliation_preserves_unchanged_bodies_and_excludes_manual_bodies() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.1);
        let runner = body("runner", "dynamic", 0.0);
        let ramp = body("ramp", "fixed", 5.0);
        let elevator = body("lift", "kinematic", 10.0);
        let sensor = body("sensor", "trigger", 0.0);
        let manual = world.add_sphere(Point3D::new(-5.0, 0.0, 0.0), 0.5, 1.0, 0.0, 0.0);
        assert!(world.sync_bodies(
            vec![runner.clone(), ramp, elevator.clone(), sensor.clone()],
            |_| None,
        ));
        let runner_id = world.body_by_id("runner");
        let ramp_id = world.body_by_id("ramp");
        let lift_id = world.body_by_id("lift");
        let sensor_id = world.body_by_id("sensor");
        assert!(world.is_kinematic(lift_id));
        assert!(world.set_linear_velocity(runner_id, Vector3D::new(2.0, 0.0, 0.0)));
        assert!(world.step());
        assert!(world.trigger_overlaps(sensor_id, runner_id));
        let position = world.position(runner_id);
        let velocity = world.velocity(runner_id);
        assert!(world.sync_bodies(
            vec![sensor, elevator, body("ramp", "fixed", 8.0), runner],
            |_| None,
        ));
        assert_eq!(world.body_by_id("runner"), runner_id);
        assert_eq!(world.body_by_id("sensor"), sensor_id);
        assert_eq!(world.position(runner_id), position);
        assert_eq!(world.velocity(runner_id), velocity);
        assert!(world.trigger_overlaps(sensor_id, runner_id));
        assert_ne!(world.body_by_id("ramp"), ramp_id);
        assert_eq!(world.position(world.body_by_id("ramp")).x, 8.0);
        assert!(world.remove(lift_id));
        assert_eq!(world.body_by_id("lift"), 0);
        assert!(world.sync_bodies(Vec::new(), |_| None));
        assert_eq!(world.body_by_id("runner"), 0);
        assert_eq!(world.position(manual).x, -5.0);
        assert!(world.sync_bodies(vec![body("new", "fixed", 1.0)], |_| None));
        world.clear();
        assert_eq!(world.body_by_id("new"), 0);
    }

    #[test]
    fn a_replaced_mesh_asset_updates_only_the_dependent_body() {
        use crate::scene3d::Mesh3D;

        let world = PhysicsWorld3D::new(Vector3D::default(), 0.1);
        let mut mesh_body = body("mesh", "dynamic", 0.0);
        mesh_body.shapes[0].shape = "convex-mesh".into();
        mesh_body.shapes[0].mesh = "external".into();
        let fixed = body("fixed", "fixed", 4.0);
        let specs = vec![mesh_body, fixed];
        let box_mesh = |_: &str| Some(MeshAsset::Static(Mesh3D::Box));
        assert!(world.sync_bodies(specs.clone(), box_mesh));
        let mesh = world.body_by_id("mesh");
        let fixed = world.body_by_id("fixed");
        assert!(mesh > 0 && fixed > 0);
        assert!(world.sync_bodies(specs.clone(), box_mesh));
        assert_eq!(world.body_by_id("mesh"), mesh);
        assert!(!world.sync_bodies(specs.clone(), |_| None));
        assert_eq!(world.body_by_id("mesh"), mesh);
        assert!(world.sync_bodies(specs, |_| Some(MeshAsset::Static(Mesh3D::Sphere))));
        assert_ne!(world.body_by_id("mesh"), mesh);
        assert_eq!(world.body_by_id("fixed"), fixed);
    }

    #[test]
    fn rejected_batches_leave_declarations_and_identifiers_intact() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.1);
        let runner = body("runner", "dynamic", 1.0);
        let ramp = body("ramp", "fixed", 8.0);
        assert!(world.sync_bodies(vec![runner.clone(), ramp], |_| None));
        let runner_id = world.body_by_id("runner");
        let ramp_id = world.body_by_id("ramp");
        let replacement = body("runner", "dynamic", -2.0);
        let mut invalid = body("second", "dynamic", 0.0);
        invalid.shapes[0].size.x = 0.0;
        assert!(!world.sync_bodies(vec![replacement.clone(), invalid], |_| None));
        assert!(!world.sync_bodies(vec![replacement, runner.clone()], |_| None));
        assert_eq!(world.body_by_id("runner"), runner_id);
        assert_eq!(world.body_by_id("ramp"), ramp_id);
        assert_eq!(world.position(runner_id).x, 1.0);
        assert!(world.sync_bodies(vec![runner, body("another", "fixed", -8.0)], |_| None));
        assert_eq!(world.body_by_id("another"), ramp_id + 1);
        assert_eq!(world.body_by_id("ramp"), 0);
    }
}
