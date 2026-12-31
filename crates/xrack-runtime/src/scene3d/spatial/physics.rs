use std::{
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
    sync::Arc,
};

use nalgebra::{Quaternion, UnitQuaternion};
use rapier3d::prelude::Pose;

use crate::{
    ItemKind, MountedItemId, Node, Point3D, Quaternion3D, SceneFeature, Value, Vector3D,
    scene::geometry::BodyStateTarget,
};

use super::super::{
    BodyObservation, MeshAsset, SceneModel,
    physics::{
        AuthoredMass, BodyControl, BodySettings, CharacterControl, DynamicControl, KinematicTarget,
        PhysicsBodyBindings, PhysicsBodySpec, PhysicsJointSpec, PhysicsShapeSpec, PhysicsWorld3D,
        SpatialPhysicsLease, TransitionListener,
    },
};

#[derive(Debug, PartialEq)]
pub(crate) struct SpatialPhysicsPlan {
    world: PhysicsWorld3D,
    owner: MountedItemId,
    pub(super) source: Arc<SceneModel>,
    declarations: PhysicsDeclarations,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PhysicsDeclarations {
    source_item: Option<MountedItemId>,
    bodies: Vec<PhysicsBodySpec>,
    controls: BTreeMap<String, BodyControl>,
    settings: BTreeMap<String, BodySettings>,
    listeners: BTreeMap<String, TransitionListener>,
    body_targets: Vec<(String, BodyStateTarget)>,
    joints: Vec<PhysicsJointSpec>,
    meshes: BTreeMap<String, MeshAsset>,
}

fn named(child: &Node) -> Option<&str> {
    child.text("__xr-spatial-name")
}

pub(in crate::scene3d) fn scoped_id(owner: MountedItemId, name: &str) -> String {
    format!("{}\0{name}", owner.raw())
}

fn position(node: &Node, field: &str) -> Point3D {
    match node.properties.get(field) {
        Some(Value::Point3D(point)) => *point,
        _ => Point3D::default(),
    }
}

fn vector(node: &Node, field: &str, default: Vector3D) -> Vector3D {
    match node.properties.get(field) {
        Some(Value::Vector3D(vector)) => *vector,
        _ => default,
    }
}

fn orientation(node: &Node, property: &str) -> Option<Vector3D> {
    let value = quaternion(node, property)?;
    let [x, y, z, w] = value.components();
    let rotation = UnitQuaternion::from_quaternion(Quaternion::new(w, x, y, z));
    let (pitch, yaw, roll) = rotation.euler_angles();
    Some(Vector3D::new(
        yaw.to_degrees(),
        pitch.to_degrees(),
        roll.to_degrees(),
    ))
}

fn quaternion(node: &Node, property: &str) -> Option<Quaternion3D> {
    match node.properties.get(property) {
        Some(Value::Quaternion3D(value)) => Some(*value),
        _ => None,
    }
}

fn kinematic_target(node: &Node) -> Option<KinematicTarget> {
    let target_position = match node.properties.get("target-position") {
        Some(Value::Point3D(target)) => Some(*target),
        _ => None,
    };
    let target_orientation = quaternion(node, "target-orientation");
    let pivot = match node.properties.get("target-pivot") {
        Some(Value::Vector3D(pivot)) => Some(*pivot),
        _ => None,
    };
    if target_position.is_none() && target_orientation.is_none() && pivot.is_none() {
        return None;
    }
    Some(KinematicTarget {
        position: target_position.unwrap_or_else(|| position(node, "position")),
        orientation: target_orientation
            .or_else(|| quaternion(node, "orientation"))
            .unwrap_or(Quaternion3D::IDENTITY),
        pivot: pivot.unwrap_or_default(),
    })
}

fn character_control(node: &Node) -> CharacterControl {
    CharacterControl {
        radius: node.number("radius").unwrap_or(0.3),
        segment_height: node.number("segment-height").unwrap_or(0.8),
        movement: vector(node, "movement", Vector3D::default()),
        gravity: match node.properties.get("gravity") {
            Some(Value::Vector3D(gravity)) => Some(*gravity),
            _ => None,
        },
        mid_air_control: node.boolean("mid-air-control", true),
        inherit_platform_velocity: node.boolean("inherit-platform-velocity", false),
        wall_slide_speed: node.number("wall-slide-speed").unwrap_or(0.0),
        wall_jump_speed: node.number("wall-jump-speed").unwrap_or(0.0),
        wall_jump_lock_seconds: node.number("wall-jump-lock-seconds").unwrap_or(0.12),
        air_jumps: node.int("air-jumps").unwrap_or_default(),
        air_jump_speed: node.number("air-jump-speed").unwrap_or_default(),
        step_height: node.number("step-height"),
        snap_distance: node.number("snap-distance"),
        max_slope: node.number("max-slope"),
        push_mass: node.number("push-mass").unwrap_or(1.0),
        report_hits: node.boolean("report-hits", false),
    }
}

fn body_settings(node: &Node, kind: &str) -> BodySettings {
    let filter = match (node.int("filter-group"), node.int("filter-ignore-groups")) {
        (None, None) => None,
        (group, ignored) => Some((group.unwrap_or(0), ignored.unwrap_or(0))),
    };
    let legacy_friction = node.number("friction").unwrap_or(0.5);
    let legacy_restitution = node.number("restitution").unwrap_or(0.0);
    let material = match node.properties.get("physics-material") {
        _ if kind == "trigger" => None,
        Some(Value::Record(record)) => {
            let number = |field, fallback| match record.field(field) {
                Some(Value::Float(value)) => *value,
                _ => fallback,
            };
            Some([
                number("static-friction", legacy_friction),
                number("dynamic-friction", legacy_friction),
                number("restitution", legacy_restitution),
            ])
        }
        _ if kind != "character" => Some([legacy_friction, legacy_friction, legacy_restitution]),
        _ => None,
    };
    let simulation_enabled = match node.properties.get("simulation-enabled") {
        Some(Value::Bool(enabled)) => Some(*enabled),
        _ => None,
    };
    let report_flags = |send, receive, default_send| {
        if kind == "trigger" {
            return None;
        }
        let flag = |name| match node.properties.get(name) {
            Some(Value::Bool(value)) => Some(*value),
            _ => None,
        };
        match (flag(send), flag(receive)) {
            (None, None) => None,
            (send, receive) => Some((send.unwrap_or(default_send), receive.unwrap_or(false))),
        }
    };
    BodySettings {
        material,
        filter,
        simulation_enabled,
        contact_reports: report_flags("send-contact-reports", "receive-contact-reports", false),
        trigger_reports: report_flags("send-trigger-reports", "receive-trigger-reports", true),
    }
}

fn authored_mass(node: &Node) -> AuthoredMass {
    let mass = node.number("mass").unwrap_or(1.0);
    let center = position(node, "center-of-mass-position");
    match node.text("mass-mode").unwrap_or("mass") {
        "mass" => AuthoredMass::Mass(mass),
        "default-density" => AuthoredMass::DefaultDensity,
        "density" => AuthoredMass::Density(node.number("density").unwrap_or(1.0)),
        "inertia-tensor" => AuthoredMass::Tensor {
            mass,
            center,
            inertia: vector(node, "inertia-tensor", Vector3D::new(1.0, 1.0, 1.0)),
            orientation: match node.properties.get("center-of-mass-orientation") {
                Some(Value::Quaternion3D(orientation)) => *orientation,
                _ => Quaternion3D::IDENTITY,
            },
        },
        "inertia-matrix" => {
            let columns = match node.properties.get("inertia-matrix") {
                None => [
                    Vector3D::new(1.0, 0.0, 0.0),
                    Vector3D::new(0.0, 1.0, 0.0),
                    Vector3D::new(0.0, 0.0, 1.0),
                ],
                Some(Value::Record(matrix)) => {
                    let [
                        Some(Value::Vector3D(x)),
                        Some(Value::Vector3D(y)),
                        Some(Value::Vector3D(z)),
                    ] = ["column-x", "column-y", "column-z"].map(|name| matrix.field(name))
                    else {
                        return AuthoredMass::Invalid;
                    };
                    [*x, *y, *z]
                }
                _ => return AuthoredMass::Invalid,
            };
            AuthoredMass::Matrix {
                mass,
                center,
                columns,
            }
        }
        _ => AuthoredMass::Invalid,
    }
}

impl PhysicsDeclarations {
    pub(super) fn collect(
        view: &Node,
        imported: &impl Fn(&str) -> Option<MeshAsset>,
    ) -> Option<Arc<Self>> {
        let mut meshes = BTreeMap::new();
        let mut bodies = Vec::new();
        let mut controls = BTreeMap::new();
        let mut settings = BTreeMap::new();
        let mut listeners = BTreeMap::new();
        let mut body_targets = Vec::new();
        let mut names = BTreeSet::new();
        for body in view
            .spatial_children()
            .map(|child| child.node)
            .filter(|node| {
                matches!(
                    node.kind,
                    ItemKind::RigidBody3D | ItemKind::CharacterController3D | ItemKind::Trigger3D
                )
            })
        {
            let Some(name) = named(body) else { continue };
            let shapes: Vec<_> = body
                .spatial_children()
                .map(|child| child.node)
                .filter(|shape| shape.kind == ItemKind::CollisionShape3D && shape.is_visible())
                .map(|shape| {
                    let mesh = shape.text("mesh").unwrap_or_default();
                    if !mesh.is_empty()
                        && !meshes.contains_key(mesh)
                        && let Some(asset) = imported(mesh)
                    {
                        meshes.insert(mesh.to_owned(), asset);
                    }
                    PhysicsShapeSpec {
                        shape: shape.text("shape").unwrap_or("box").to_owned(),
                        position: position(shape, "position"),
                        size: vector(shape, "size", Vector3D::new(1.0, 1.0, 1.0)),
                        angles: {
                            let rotation = orientation(shape, "orientation").unwrap_or_default();
                            [rotation.x, rotation.y, rotation.z]
                        },
                        mesh: mesh.to_owned(),
                    }
                })
                .collect();
            let character = body.kind == ItemKind::CharacterController3D;
            let trigger = body.kind == ItemKind::Trigger3D;
            if !character && shapes.is_empty() {
                continue;
            }
            if character || trigger {
                body_targets.extend(body.geometry_targets().filter_map(|target| {
                    Some((name.to_owned(), target.resolve()?.body_state_target()?))
                }));
            }
            let kind = if character {
                controls.insert(
                    name.to_owned(),
                    BodyControl::Character(character_control(body)),
                );
                "character"
            } else if trigger {
                "trigger"
            } else {
                body.text("body-kind").unwrap_or("dynamic")
            };
            let config = body_settings(body, kind);
            if config != BodySettings::default() {
                settings.insert(name.to_owned(), config);
            }
            names.insert(name);
            if let Some(listener) = body.physics_transition_listener() {
                listeners.insert(name.to_owned(), listener);
            }
            let initial = position(body, "position");
            let rotation = orientation(body, "orientation").unwrap_or_default();
            if kind == "dynamic" {
                let input = DynamicControl {
                    mass: Some(authored_mass(body)),
                    kinematic: match body.properties.get("is-kinematic") {
                        Some(Value::Bool(value)) => Some(*value),
                        _ => None,
                    },
                    target: kinematic_target(body),
                    gravity_enabled: match body.properties.get("gravity-enabled") {
                        Some(Value::Bool(enabled)) => Some(*enabled),
                        _ => None,
                    },
                    gravity_scale: body.number("gravity-scale"),
                    linear_damping: body.number("linear-damping"),
                    angular_damping: body.number("angular-damping"),
                    linear_axis_lock: body.int("linear-axis-lock"),
                    angular_axis_lock: body.int("angular-axis-lock"),
                };
                controls.insert(name.to_owned(), BodyControl::Dynamic(input));
            } else if kind == "kinematic"
                && let Some(target) = kinematic_target(body)
            {
                controls.insert(name.to_owned(), BodyControl::Kinematic(target));
            }
            bodies.push(PhysicsBodySpec {
                id: name.to_owned(),
                kind: kind.to_owned(),
                position: initial,
                rotation,
                orientation: None,
                collision: None,
                axis_locks: None,
                shapes,
                // Mass changes have a separate update plan for a retained body.
                mass: 1.0,
                friction: 0.5,
                restitution: 0.0,
            });
        }
        if bodies.is_empty() {
            return None;
        }
        let joints = view
            .spatial_children()
            .map(|child| child.node)
            .filter(|node| node.kind == ItemKind::PhysicsJoint3D)
            .filter_map(|joint| {
                let name = named(joint)?;
                let first = joint.text("first")?;
                let second = joint.text("second")?;
                if !names.contains(first) || !names.contains(second) {
                    // A conditional endpoint can disappear while its joint is still declared.
                    return None;
                }
                Some(PhysicsJointSpec {
                    id: name.to_owned(),
                    kind: joint.text("joint-kind").unwrap_or("fixed").to_owned(),
                    first: first.to_owned(),
                    second: second.to_owned(),
                    first_anchor: position(joint, "first-anchor"),
                    second_anchor: position(joint, "second-anchor"),
                    first_rotation: vector(joint, "first-rotation", Vector3D::default()),
                    second_rotation: vector(joint, "second-rotation", Vector3D::default()),
                    min: joint.number("min"),
                    max: joint.number("max"),
                })
            })
            .collect();
        Some(Arc::new(Self {
            source_item: view.mounted_item().map(crate::MountedItem::id),
            bodies,
            controls,
            settings,
            listeners,
            body_targets,
            joints,
            meshes,
        }))
    }

    pub(in crate::scene3d) fn source_item(&self) -> Option<MountedItemId> {
        self.source_item
    }

    pub(in crate::scene3d) fn scoped(&self, owner: MountedItemId) -> Self {
        let mut scoped = self.clone();
        for body in &mut scoped.bodies {
            body.id = scoped_id(owner, &body.id);
        }
        scoped.controls = std::mem::take(&mut scoped.controls)
            .into_iter()
            .map(|(id, control)| (scoped_id(owner, &id), control))
            .collect();
        scoped.settings = std::mem::take(&mut scoped.settings)
            .into_iter()
            .map(|(id, settings)| (scoped_id(owner, &id), settings))
            .collect();
        scoped.listeners = std::mem::take(&mut scoped.listeners)
            .into_iter()
            .map(|(id, listener)| (scoped_id(owner, &id), listener))
            .collect();
        for (id, _) in &mut scoped.body_targets {
            *id = scoped_id(owner, id);
        }
        for joint in &mut scoped.joints {
            joint.id = scoped_id(owner, &joint.id);
            joint.first = scoped_id(owner, &joint.first);
            joint.second = scoped_id(owner, &joint.second);
        }
        scoped
    }

    pub(in crate::scene3d) fn has_character(&self) -> bool {
        self.controls
            .values()
            .any(|control| matches!(control, BodyControl::Character(_)))
    }

    pub(in crate::scene3d) fn reconcile(
        &self,
        world: &PhysicsWorld3D,
        owner: MountedItemId,
        placement: Option<Pose>,
    ) -> bool {
        world
            .sync_spatial(
                owner,
                &self.bodies,
                &self.joints,
                Some(PhysicsBodyBindings {
                    controls: &self.controls,
                    settings: &self.settings,
                    listeners: &self.listeners,
                }),
                placement,
                |key| self.meshes.get(key).cloned(),
            )
            .is_some()
    }

    pub(in crate::scene3d) fn body_bindings(
        &self,
        world: &PhysicsWorld3D,
        bindings: &mut BodyBindings,
    ) {
        for (id, &target) in self.body_targets.iter().map(|(id, target)| (id, target)) {
            if let Some(body) = world.observe_body(id) {
                bindings
                    .entry(target)
                    .and_modify(|current| {
                        if current.as_ref() != Some(&body) {
                            // A single authored instance may be placed in two physics scopes.
                            *current = None;
                        }
                    })
                    .or_insert(Some(body));
            }
        }
    }
}

impl SpatialPhysicsPlan {
    pub(super) fn new(
        owner: MountedItemId,
        world: PhysicsWorld3D,
        source: Arc<SceneModel>,
        declarations: &PhysicsDeclarations,
    ) -> Self {
        Self {
            owner,
            world,
            source,
            declarations: declarations.scoped(owner),
        }
    }
}

/// Reconcile declarative physics only for scenes accepted for layout and display.
#[derive(Default)]
#[doc(hidden)]
pub struct SpatialPhysicsFrame {
    input: Weak<Node>,
    output: Option<Rc<Node>>,
    scopes: Vec<Rc<SpatialPhysicsLease>>,
    body_targets: BTreeSet<BodyStateTarget>,
}

pub(in crate::scene3d) type BodyBindings = BTreeMap<BodyStateTarget, Option<BodyObservation>>;

impl SpatialPhysicsFrame {
    #[doc(hidden)]
    pub fn prepare(&mut self, input: Rc<Node>) -> Rc<Node> {
        if self.input.as_ptr() == Rc::as_ptr(&input) {
            return self.output.clone().unwrap_or(input);
        }
        self.input = Rc::downgrade(&input);
        let mut scopes = Vec::new();
        let mut bindings = BodyBindings::new();
        reconcile(&input, &mut scopes, &mut bindings);
        // Releasing a lease removes only that scope, including joints.
        self.scopes = scopes;
        let targets = bindings.keys().copied().collect();
        for removed in self.body_targets.difference(&targets) {
            if let Some(handle) = removed.resolve() {
                handle.publish_body_state(None);
            }
        }
        self.body_targets = targets;
        for (target, body) in bindings {
            if let Some(handle) = target.resolve() {
                handle.publish_body_state(body);
            }
        }
        let (mut prepared, mut changed) = project(&input);
        let mut worlds = Vec::new();
        for lease in &self.scopes {
            let world = lease.world();
            if worlds.contains(&world) {
                continue;
            }
            worlds.push(world);
            if let Some(commit) = world.transition_commit() {
                prepared.push_scene_delegate_commit(commit);
                changed = true;
            }
        }
        self.output = changed.then(|| Rc::new(prepared));
        self.output.clone().unwrap_or(input)
    }
}

fn reconcile(node: &Node, scopes: &mut Vec<Rc<SpatialPhysicsLease>>, bindings: &mut BodyBindings) {
    if !node.contains_scene_feature(SceneFeature::SpatialPhysics) {
        return;
    }
    let mut commit = |world: &PhysicsWorld3D,
                      owner,
                      declarations: &PhysicsDeclarations,
                      placement| {
        if scopes.iter().any(|scope| scope.matches(world, owner)) {
            return;
        }
        if let Some(scope) = world.spatial_lease(owner) {
            scopes.push(scope);
            if !declarations.reconcile(world, owner, placement) {
                tracing::warn!(target: "xrack.scene3d", view = ?node.element_id(), "could not synchronize declarative physics");
            }
            declarations.body_bindings(world, bindings);
        }
    };
    if let Some(plan) = &node.metadata.spatial.spatial_physics {
        commit(&plan.world, plan.owner, &plan.declarations, None);
    }
    if let (Some(model), Some(Value::PhysicsWorld3D(world))) = (
        &node.metadata.spatial.mounted_physics_source,
        node.properties.get("physics-world"),
    ) {
        model.visit_loaded_physics(&mut |loaded| {
            commit(
                world,
                loaded.owner,
                loaded.declarations(),
                Some(loaded.placement()),
            );
        });
    }
    for child in &node.children {
        reconcile(child, scopes, bindings);
    }
}

fn project(node: &Node) -> (Node, bool) {
    let mut result = node.clone();
    let mut changed = false;
    if !node.contains_scene_feature(SceneFeature::SpatialPhysics) {
        return (result, false);
    }
    let source = node
        .metadata
        .spatial
        .mounted_physics_source
        .as_ref()
        .or_else(|| {
            node.metadata
                .spatial
                .spatial_physics
                .as_ref()
                .map(|plan| &plan.source)
        });
    if let (Some(source), Some(Value::PhysicsWorld3D(world))) =
        (source, node.properties.get("physics-world"))
    {
        let model = source.resolve_physics(world);
        if !matches!(node.properties.get("model"), Some(Value::SceneObjects(old)) if Arc::ptr_eq(old, &model))
        {
            result
                .properties
                .insert("model", Value::SceneObjects(model));
            result.prepare_scene_view(false);
            changed = true;
        }
    }
    for (index, child) in node.children.iter().enumerate() {
        let (child, updated) = project(child);
        if updated {
            result.children[index] = child;
            changed = true;
        }
    }
    (result, changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ItemMounts;

    #[test]
    fn changing_the_composition_keeps_the_mounted_source_scope() {
        let mounts = ItemMounts::default();
        let mut candidate = Node::new(ItemKind::SceneView3D, None);
        candidate.set_item_mount(&mounts, "candidate");
        let mut body = Node::new(ItemKind::RigidBody3D, Some("payload"));
        body.children
            .push(Node::new(ItemKind::CollisionShape3D, None));
        candidate.children.push(body);
        candidate.prepare_spatial_children(|_| None, (|_| None, |_| None));
        let source = candidate.export_spatial_scene().unwrap();
        let mount = crate::LoaderMount::default();
        let mounted = mount.prepare_scene(source.clone());
        let scope = |model: &SceneModel| {
            let mut owner = None;
            model.visit_loaded_physics(&mut |loaded| {
                assert!(owner.replace(loaded.owner).is_none());
            });
            owner.unwrap()
        };
        let owner = scope(&mounted);

        let mut decoration = Node::new(ItemKind::SceneView3D, None);
        decoration
            .children
            .push(Node::new(ItemKind::Node3D, Some("decoration")));
        decoration.prepare_spatial_children(|_| None, (|_| None, |_| None));
        let decoration = decoration.export_spatial_scene().unwrap();
        let composed = SceneModel::combine(&decoration, &source);
        assert_eq!(scope(&mount.prepare_scene(composed)), owner);
    }

    #[test]
    fn viewports_reconcile_their_own_bodies_in_a_shared_world() {
        let world = PhysicsWorld3D::new(Vector3D::default(), 0.01);
        let mounts = ItemMounts::default();
        let view = |slot: &str, id| {
            let mut view = Node::new(ItemKind::SceneView3D, Some(id));
            view.set_item_mount(&mounts, slot);
            view.properties
                .insert("physics-world", Value::PhysicsWorld3D(world.clone()));
            let mut body = Node::new(ItemKind::RigidBody3D, Some("box"));
            body.children
                .push(Node::new(ItemKind::CollisionShape3D, None));
            view.children.push(body);
            view.prepare_spatial_children(|_| None, (|_| None, |_| None));
            view.prepare_scene_view(false);
            view
        };
        let first = view("first", "first");
        let second = view("second", "second");
        assert_eq!(world.body_by_id("box"), 0, "building a scene is read-only");
        let mut frame = SpatialPhysicsFrame::default();
        let mut root = Node::new(ItemKind::Window, None);
        root.children.extend([first.clone(), second.clone()]);
        frame.prepare(Rc::new(root));
        let key = |view: &Node| scoped_id(view.mounted_item().unwrap().id(), "box");
        let first_id = world.body_by_id(&key(&first));
        let second_id = world.body_by_id(&key(&second));
        assert_ne!(first_id, 0);
        assert_ne!(second_id, 0);
        assert_ne!(first_id, second_id);
        assert_eq!(world.body_by_id("box"), 0, "the local name is ambiguous");

        let mut root = Node::new(ItemKind::Window, None);
        root.children.push(second);
        frame.prepare(Rc::new(root));
        assert_eq!(world.body_by_id(&key(&first)), 0);
        assert_eq!(world.body_by_id("box"), second_id);
        drop(frame);
        assert_eq!(world.body_by_id("box"), 0);
    }
}
