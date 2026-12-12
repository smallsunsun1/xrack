//! Convert dynamic host records before reconciling any bodies or joints.
use super::{
    PhysicsBodyScope, PhysicsBodySpec, PhysicsJointSpec, PhysicsShapeSpec, PhysicsWorld3D,
};
use crate::{
    RecordList, RecordValue, Value, Vector3D,
    scene3d::{MeshAsset, hierarchy::CollisionShapeSpec},
};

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
        let orientation = match row.field("orientation") {
            Some(Value::Quaternion3D(value)) => Some(*value),
            None => None,
            _ => return None,
        };
        let mask = |name, default| match row.field(name) {
            Some(Value::Int(value)) => Some(*value),
            None => Some(default),
            _ => None,
        };
        let collision =
            if row.field("collision-layer").is_some() || row.field("collision-mask").is_some() {
                Some((
                    mask("collision-layer", 1)?,
                    mask("collision-mask", i64::from(u32::MAX))?,
                ))
            } else {
                None
            };
        let axis_locks = if row.field("linear-axis-lock").is_some()
            || row.field("angular-axis-lock").is_some()
        {
            Some((mask("linear-axis-lock", 0)?, mask("angular-axis-lock", 0)?))
        } else {
            None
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
            orientation,
            collision,
            axis_locks,
            shapes: shapes.into_iter().collect::<Option<Vec<_>>>()?,
            mass: number("mass", 1.0)?,
            friction: number("friction", 0.5)?,
            restitution: number("restitution", 0.0)?,
        })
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
}
impl PhysicsBodyScope {
    pub(crate) fn sync_records(
        &self,
        world: &PhysicsWorld3D,
        bodies: &RecordList,
        group: &str,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> bool {
        body_specs(bodies).is_some_and(|bodies| self.sync(world, bodies, group, imported))
    }

    pub(crate) fn sync_scene_records(
        &self,
        world: &PhysicsWorld3D,
        bodies: &RecordList,
        joints: &RecordList,
        group: &str,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> bool {
        let (Some(bodies), Some(joints)) = (body_specs(bodies), joint_specs(joints)) else {
            return false;
        };
        self.reconcile(world, bodies, Some(joints), group, imported)
    }
}
impl PhysicsWorld3D {
    #[doc(hidden)]
    pub fn sync_body_records(
        &self,
        records: &RecordList,
        group: Option<&str>,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> bool {
        body_specs(records).is_some_and(|specs| match group {
            Some(group) => self.sync_bodies_in_group(specs, group, imported),
            None => self.sync_bodies(specs, imported),
        })
    }

    #[doc(hidden)]
    pub fn sync_scene_records(
        &self,
        bodies: &RecordList,
        joints: &RecordList,
        group: Option<&str>,
        imported: impl Fn(&str) -> Option<MeshAsset>,
    ) -> bool {
        let (Some(bodies), Some(joints)) = (body_specs(bodies), joint_specs(joints)) else {
            return false;
        };
        match group {
            Some(group) => self.sync_scene_in_group(bodies, joints, group, imported),
            None => self.sync_scene(bodies, joints, imported),
        }
    }
}

fn body_specs(records: &RecordList) -> Option<Vec<PhysicsBodySpec>> {
    let (_, specs) = records
        .model()
        .inspect_rows(0, usize::MAX, PhysicsBodySpec::from_record);
    specs.into_iter().collect()
}

fn joint_specs(records: &RecordList) -> Option<Vec<PhysicsJointSpec>> {
    let (_, specs) = records
        .model()
        .inspect_rows(0, usize::MAX, PhysicsJointSpec::from_record);
    specs.into_iter().collect()
}
