use std::{
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
    sync::Arc,
};

use nalgebra::{Quaternion, UnitQuaternion};

use crate::{ItemKind, MountedItemId, Node, Point3D, SceneFeature, Value, Vector3D};

use super::super::{
    MeshAsset, SceneModel,
    physics::{PhysicsBodySpec, PhysicsJointSpec, PhysicsShapeSpec, PhysicsWorld3D},
};

#[derive(Debug, PartialEq)]
pub(crate) struct SpatialPhysicsPlan {
    world: PhysicsWorld3D,
    owner: MountedItemId,
    source: Arc<SceneModel>,
    bodies: Vec<PhysicsBodySpec>,
    joints: Vec<PhysicsJointSpec>,
    meshes: BTreeMap<String, MeshAsset>,
}

fn named(child: &Node) -> Option<&str> {
    child.text("__xr-spatial-name")
}

pub(super) fn scoped_id(owner: MountedItemId, name: &str) -> String {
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

fn angles(node: &Node) -> [f64; 3] {
    let Some(Value::Quaternion3D(value)) = node.properties.get("orientation") else {
        return [0.0; 3];
    };
    let [x, y, z, w] = value.components();
    let rotation = UnitQuaternion::from_quaternion(Quaternion::new(w, x, y, z));
    let (pitch, yaw, roll) = rotation.euler_angles();
    [yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees()]
}

impl SpatialPhysicsPlan {
    pub(super) fn collect(
        view: &Node,
        owner: MountedItemId,
        world: PhysicsWorld3D,
        source: Arc<SceneModel>,
        imported: &impl Fn(&str) -> Option<MeshAsset>,
    ) -> Option<Rc<Self>> {
        let mut meshes = BTreeMap::new();
        let mut bodies = Vec::new();
        let mut names = BTreeSet::new();
        for body in view
            .children
            .iter()
            .filter(|node| node.kind == ItemKind::RigidBody3D)
        {
            let Some(name) = named(body) else { continue };
            let shapes: Vec<_> = body
                .children
                .iter()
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
                        angles: angles(shape),
                        mesh: mesh.to_owned(),
                    }
                })
                .collect();
            if shapes.is_empty() {
                continue;
            }
            names.insert(name);
            let [yaw, pitch, roll] = angles(body);
            bodies.push(PhysicsBodySpec {
                id: scoped_id(owner, name),
                kind: body.text("body-kind").unwrap_or("dynamic").to_owned(),
                position: position(body, "position"),
                rotation: Vector3D::new(yaw, pitch, roll),
                shapes,
                mass: body.number("mass").unwrap_or(1.0),
                friction: body.number("friction").unwrap_or(0.5),
                restitution: body.number("restitution").unwrap_or(0.0),
            });
        }
        if bodies.is_empty() {
            return None;
        }
        let joints = view
            .children
            .iter()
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
                    id: scoped_id(owner, name),
                    kind: joint.text("joint-kind").unwrap_or("fixed").to_owned(),
                    first: scoped_id(owner, first),
                    second: scoped_id(owner, second),
                    first_anchor: position(joint, "first-anchor"),
                    second_anchor: position(joint, "second-anchor"),
                    first_rotation: vector(joint, "first-rotation", Vector3D::default()),
                    second_rotation: vector(joint, "second-rotation", Vector3D::default()),
                    min: joint.number("min"),
                    max: joint.number("max"),
                })
            })
            .collect();
        Some(Rc::new(Self {
            world,
            owner,
            source,
            bodies,
            joints,
            meshes,
        }))
    }

    fn reconcile(&self) -> Option<bool> {
        self.world
            .sync_spatial(self.owner, &self.bodies, &self.joints, |key| {
                self.meshes.get(key).cloned()
            })
    }
}

/// Reconcile declarative physics only for scenes accepted for layout and display.
#[derive(Default)]
#[doc(hidden)]
pub struct SpatialPhysicsFrame {
    input: Weak<Node>,
    output: Option<Rc<Node>>,
    worlds: BTreeMap<MountedItemId, PhysicsWorld3D>,
}

impl SpatialPhysicsFrame {
    #[doc(hidden)]
    pub fn prepare(&mut self, input: Rc<Node>) -> Rc<Node> {
        if self.input.as_ptr() == Rc::as_ptr(&input) {
            return self.output.clone().unwrap_or(input);
        }
        self.input = Rc::downgrade(&input);
        let mut worlds = BTreeMap::new();
        visit_plans(&input, &mut |plan| {
            worlds.insert(plan.owner, plan.world.clone());
        });
        for (owner, world) in &self.worlds {
            if worlds.get(owner) != Some(world) {
                let _ = world.sync_spatial(*owner, &[], &[], |_| None);
            }
        }
        self.worlds = worlds;
        let (prepared, changed) = project(&input);
        self.output = changed.then(|| Rc::new(prepared));
        self.output.clone().unwrap_or(input)
    }
}

impl Drop for SpatialPhysicsFrame {
    fn drop(&mut self) {
        for (owner, world) in &self.worlds {
            let _ = world.sync_spatial(*owner, &[], &[], |_| None);
        }
    }
}

fn visit_plans(node: &Node, visit: &mut impl FnMut(&SpatialPhysicsPlan)) {
    if !node.contains_scene_feature(SceneFeature::SpatialPhysics) {
        return;
    }
    if let Some(plan) = &node.spatial_physics {
        visit(plan);
    }
    for child in &node.children {
        visit_plans(child, visit);
    }
}

fn project(node: &Node) -> (Node, bool) {
    let mut result = node.clone();
    let mut changed = false;
    if !node.contains_scene_feature(SceneFeature::SpatialPhysics) {
        return (result, false);
    }
    if let Some(plan) = &node.spatial_physics {
        let updated = plan.reconcile();
        if updated == Some(true) {
            let model = plan.source.resolve_physics(&plan.world);
            if !matches!(node.properties.get("model"), Some(Value::SceneObjects(old)) if Arc::ptr_eq(old, &model))
            {
                result
                    .properties
                    .insert("model", Value::SceneObjects(model));
                result.prepare_scene_view(false);
                changed = true;
            }
        } else if updated.is_none() {
            tracing::warn!(target: "xrack.scene3d", view = ?node.element_id(), "could not synchronize declarative physics");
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
