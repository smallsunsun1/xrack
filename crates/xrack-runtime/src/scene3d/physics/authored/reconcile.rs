//! First validate the full batch against the current simulation, then apply it.
//! The preparation phase only has shared access to the world.
use super::super::mass::AuthoredMassChange;
use super::{
    AuthoredBody, AuthoredJoint, AuthoredOwner, BodyControl, BodySettings, JointChanges,
    PhysicsBodyBindings, PhysicsBodySpec, PhysicsJointSpec, PreparedBody, PreparedBodyControl,
    PreparedBodySettings, Simulation, axis_locks, install_axis_locks,
};
use crate::scene3d::MeshAsset;
use rapier3d::prelude::{InteractionGroups, LockedAxes, Pose, RigidBodyBuilder, RigidBodyHandle};
use std::collections::{BTreeMap, BTreeSet};

type Relocation<'a> = (&'a str, i64, RigidBodyHandle, Pose, Pose);
type TriggerUpdate<'a> = (
    &'a PhysicsBodySpec,
    i64,
    RigidBodyHandle,
    Option<Pose>,
    Option<InteractionGroups>,
);
type ControlUpdate<'a> = (
    &'a str,
    i64,
    Option<BodyControl>,
    Option<PreparedBodyControl>,
);
type SettingsUpdate<'a> = (
    &'a str,
    i64,
    Option<BodySettings>,
    Option<PreparedBodySettings>,
);

pub(super) struct Changes<'a> {
    prepared: Vec<PreparedBody>,
    relocated: Vec<Relocation<'a>>,
    updated_triggers: Vec<TriggerUpdate<'a>>,
    updated_inputs: Vec<ControlUpdate<'a>>,
    updated_masses: Vec<(i64, AuthoredMassChange)>,
    updated_settings: Vec<SettingsUpdate<'a>>,
    removed: Vec<(String, i64)>,
    joints: JointChanges,
}

impl<'a> Changes<'a> {
    pub(super) fn prepare(
        simulation: &Simulation,
        specs: &'a [PhysicsBodySpec],
        joints: Option<&[PhysicsJointSpec]>,
        bindings: Option<&PhysicsBodyBindings<'_>>,
        owner: &AuthoredOwner,
        placement: Pose,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> Option<Self> {
        let mut seen = BTreeSet::new();
        let mut prepared = Vec::new();
        let mut relocated = Vec::new();
        let mut updated_triggers = Vec::new();
        let mut updated_inputs = Vec::new();
        let mut updated_masses = Vec::new();
        let mut updated_settings = Vec::new();
        for spec in specs {
            if spec.id.trim().is_empty() || !seen.insert(spec.id.as_str()) {
                return None;
            }
            let groups = spec.collision_groups()?;
            let locks = match spec.axis_locks {
                Some((linear, angular)) => axis_locks(linear, angular)?,
                None => LockedAxes::empty(),
            };
            let control = bindings.and_then(|bindings| bindings.controls.get(&spec.id));
            let settings = bindings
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
                if &body.owner != owner {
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
                        updated_settings.push((spec.id.as_str(), body.handle, settings, prepared));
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
                if matches!(owner, AuthoredOwner::Group(_))
                    && body.meshes == meshes
                    && spec.same_trigger_shape(&body.spec)
                {
                    let pose = if spec.position != body.spec.position
                        || spec.orientation != body.spec.orientation
                        || spec.rotation != body.spec.rotation
                    {
                        Some(spec.pose()?)
                    } else {
                        None
                    };
                    let handle = *simulation.bodies.get(&body.handle)?;
                    simulation.world.bodies.get(handle)?;
                    let groups = (spec.collision != body.spec.collision).then_some(groups);
                    updated_triggers.push((spec, body.handle, handle, pose, groups));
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
            let pose = placement * spec.pose()?;
            if !pose.translation.is_finite() {
                return None;
            }
            prepared.push(PreparedBody {
                spec: spec.clone(),
                meshes,
                pose,
                builder: builder.pose(pose).locked_axes(locks),
                colliders,
                groups,
                character,
                control: control.cloned(),
                input,
                settings,
                prepared_settings,
                follows_default_density,
            });
        }

        let joints = match joints {
            Some(joints) => {
                simulation.prepare_authored_joints(joints, &seen, &prepared, owner, placement)?
            }
            None => JointChanges::default(),
        };
        // Check allocations and removals before the first edit.
        let additions = prepared.len().checked_add(joints.add.len())?;
        simulation
            .next_id
            .checked_add(i64::try_from(additions).ok()?)?;
        let mut removed = Vec::new();
        for (id, existing) in &simulation.authored_bodies {
            if &existing.owner == owner && !seen.contains(id.as_str()) {
                removed.push((id.clone(), existing.handle));
            }
        }
        for handle in removed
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
        Some(Self {
            prepared,
            relocated,
            updated_triggers,
            updated_inputs,
            updated_masses,
            updated_settings,
            removed,
            joints,
        })
    }

    pub(super) fn apply(
        self,
        simulation: &mut Simulation,
        bindings: Option<PhysicsBodyBindings<'_>>,
        owner: AuthoredOwner,
        placement: Pose,
    ) -> Option<(bool, bool)> {
        let Self {
            prepared,
            relocated,
            updated_triggers,
            updated_inputs,
            updated_masses,
            updated_settings,
            removed,
            joints,
        } = self;
        let bodies_changed = !prepared.is_empty() || !removed.is_empty();
        let joints_changed = !joints.add.is_empty() || !joints.remove.is_empty();
        let mut inputs_changed = !updated_masses.is_empty();
        let poses_changed = !relocated.is_empty()
            || updated_triggers
                .iter()
                .any(|(_, _, _, pose, _)| pose.is_some());
        for (spec, id, handle, pose, groups) in updated_triggers {
            if let Some(pose) = pose {
                simulation.world.bodies[handle].set_position(pose, false);
                simulation.snap_pose_history(id, pose);
            }
            if let Some(groups) = groups {
                inputs_changed |= simulation.apply_collision_filter(id, groups)?;
            }
            let stored = &mut simulation.authored_bodies.get_mut(&spec.id)?.spec;
            stored.position = spec.position;
            stored.rotation = spec.rotation;
            stored.orientation = spec.orientation;
            stored.collision = spec.collision;
        }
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
            groups,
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
            let handle = simulation.insert_physics_body(builder, colliders, character, groups)?;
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
                    owner: owner.clone(),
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
            let handle =
                simulation.register_joint(endpoints, joint.kind, joint.data, Some(name.clone()))?;
            simulation.authored_joints.insert(
                name,
                AuthoredJoint {
                    owner: owner.clone(),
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
    }
}
