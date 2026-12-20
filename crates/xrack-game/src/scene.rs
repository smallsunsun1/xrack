//! Scene poses shared by authoring, headless simulation and the viewport.
//! Explicit transforms are parent-local, in scene units. The map pin is
//! a bounded projection for spatial queries, never a second source of truth.
use crate::{
    map::{Placement, WorldMap},
    transform::{LocalTransform, decompose},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::{Component, Fields, Inspection, Reflect};
use xrack_runtime::{
    Quaternion3D,
    scene3d::{Point3D, Transform3D, Vector3D},
};

pub const TRANSFORM: &str = "Transform3D";

#[derive(
    Component, Reflect, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct SceneTransform {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub pitch: f64,
    pub yaw: f64,
    pub roll: f64,
    #[inspect(label = "Scale X")]
    pub scale_x: f64,
    #[inspect(label = "Scale Y")]
    pub scale_y: f64,
    #[inspect(label = "Scale Z")]
    pub scale_z: f64,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
impl Default for SceneTransform {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            z: 0.,
            pitch: 0.,
            yaw: 0.,
            roll: 0.,
            scale_x: 1.,
            scale_y: 1.,
            scale_z: 1.,
        }
    }
}
impl SceneTransform {
    pub fn at([x, y, z]: [f64; 3]) -> Self {
        Self {
            x,
            y,
            z,
            ..Self::default()
        }
    }
    pub fn read(fields: &Fields) -> io::Result<Self> {
        let mut pose = Self::default();
        for (name, value) in fields {
            if name != "$version" {
                pose.write_field(name, value)
                    .map_err(|_| invalid(format!("Invalid {TRANSFORM}.{name}")))?;
            }
        }
        pose.validate()?;
        Ok(pose)
    }
    pub fn fields(self) -> io::Result<Fields> {
        self.validate()?;
        Ok(Inspection::collect(&self).stored)
    }
    pub fn validate(self) -> io::Result<()> {
        if ![self.x, self.y, self.z, self.pitch, self.yaw, self.roll]
            .iter()
            .all(|v| v.is_finite())
            || ![self.scale_x, self.scale_y, self.scale_z]
                .iter()
                .all(|v| (1e-6..=1e6).contains(v))
        {
            return Err(invalid(
                "Expected finite coordinates and positive scale between 1e-6 and 1e6",
            ));
        }
        Ok(())
    }
    pub fn matrix(self) -> Transform3D {
        Transform3D::from_trs(
            Point3D::new(self.x, self.y, self.z),
            Quaternion3D::from_euler(Vector3D::new(self.pitch, self.yaw, self.roll)),
            Vector3D::new(self.scale_x, self.scale_y, self.scale_z),
        )
    }
    pub fn from_matrix(m: Transform3D) -> io::Result<Self> {
        let (_, scale) = decompose(m).ok_or_else(|| {
            invalid("A singular or sheared transform cannot be edited as local TRS")
        })?;
        let p = m.origin();
        let (x, y, z) = (m.basis_x(), m.basis_y(), m.basis_z());
        let horizontal = x.x.hypot(x.y);
        let (pitch, roll) = if horizontal > 1e-10 * scale.x {
            ((y.z / scale.y).atan2(z.z / scale.z), x.y.atan2(x.x))
        } else {
            ((-z.y / scale.z).atan2(y.y / scale.y), 0.)
        };
        let value = Self {
            x: p.x,
            y: p.y,
            z: p.z,
            pitch: pitch.to_degrees(),
            yaw: (-x.z).atan2(horizontal).to_degrees(),
            roll: roll.to_degrees(),
            scale_x: scale.x,
            scale_y: scale.y,
            scale_z: scale.z,
        };
        value.validate()?;
        Ok(value)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SceneObject {
    pub id: u32,
    pub parent: Option<u32>,
    pub local: SceneTransform,
    pub world: Transform3D,
}

/// A validated snapshot. No handles from a running world are serialized.
#[derive(Debug, Default)]
pub struct SceneFrame {
    pub objects: BTreeMap<u32, SceneObject>,
}

/// Solved pivots for a whole scene. Local basis calculation is shared by
/// the plain ECS loader and Studio's physics-aware Play sessions.
pub struct SceneMatrices {
    poses: BTreeMap<u32, (Option<u32>, Transform3D)>,
}
impl SceneMatrices {
    pub fn world(&self, id: u32) -> io::Result<Transform3D> {
        self.poses
            .get(&id)
            .map(|v| v.1)
            .ok_or_else(|| invalid("Missing scene pose"))
    }
    pub fn local(&self, id: u32) -> io::Result<LocalTransform> {
        let world = self.world(id)?;
        let matrix = match self.poses[&id].0 {
            Some(parent) => world.then(
                self.world(parent)?
                    .inverse()
                    .ok_or_else(|| invalid("Singular parent"))?,
            ),
            None => world,
        };
        Ok(LocalTransform(matrix))
    }
}

impl WorldMap {
    pub fn scene_matrices(&self, pivot: impl Fn(u32) -> f64) -> io::Result<SceneMatrices> {
        let frame = self.scene_frame()?;
        let mut poses = BTreeMap::new();
        for p in &self.objects {
            let basis = frame
                .objects
                .get(&p.id)
                .map_or_else(|| self.point_basis(p), |node| node.world);
            let height = pivot(p.id);
            if !height.is_finite() {
                return Err(invalid("Invalid pivot"));
            }
            poses.insert(
                p.id,
                (
                    self.scene.parent_id(p.id),
                    basis.then(LocalTransform::at(0., height, 0.).0),
                ),
            );
        }
        Ok(SceneMatrices { poses })
    }
    fn instance_basis(&self, id: u32) -> Transform3D {
        match self.scene.parent(id).and_then(|g| g.translation()) {
            Some([x, y, z]) => LocalTransform::at(x, y, z).0,
            None => Transform3D::IDENTITY,
        }
    }
    /// Bake virtual instance origins into the roots before breaking a link.
    pub fn detach_prefab(&mut self, id: u32) -> io::Result<bool> {
        let Some(instance) = self.scene.parent(id) else {
            return Ok(false);
        };
        let mut baked = Vec::new();
        for &member in instance.members() {
            if self.scene.parent_id(member).is_none() && self.transform3d(member)?.is_some() {
                let mut data = self.scene.components(member).cloned().unwrap_or_default();
                data.insert(
                    TRANSFORM.into(),
                    SceneTransform::from_matrix(self.world_pose(member)?)?.fields()?,
                );
                baked.push((member, data));
            }
        }
        for (key, data) in baked {
            self.scene.assign(key, data);
        }
        Ok(self.scene.detach(id))
    }

    /// A native level does not need a tile grid. The default grid is a
    /// working surface for 2D tools and never clips the spatial coordinates.
    pub fn new_scene() -> io::Result<Self> {
        Self::new([32, 20], [32, 32])
    }

    /// Create a complete spatial node in one transaction. Position is local
    /// to the given parent, without a round trip through the map projection.
    pub fn place_3d(
        &mut self,
        kind: &str,
        parent: Option<u32>,
        local: SceneTransform,
    ) -> io::Result<u32> {
        self.place_many_3d([(kind, parent, local)])?
            .first()
            .copied()
            .ok_or_else(|| invalid("Missing placed object"))
    }

    /// Stage a bulk import once. A parent can be an existing node or an
    /// earlier row in this transaction. A failed row consumes no IDs.
    pub fn place_many_3d<'a>(
        &mut self,
        rows: impl IntoIterator<Item = (&'a str, Option<u32>, SceneTransform)>,
    ) -> io::Result<Vec<u32>> {
        let mut next = self.clone();
        let mut present: BTreeSet<_> = self.objects.iter().map(|p| p.id).collect();
        let mut created = Vec::new();
        for (kind, parent, local) in rows {
            if parent.is_some_and(|id| !present.contains(&id)) {
                return Err(invalid("Unknown spatial parent"));
            }
            let fields = local.fields()?;
            let id = next.place(kind, [0, 0])?;
            if let Some(key) = parent {
                next.scene.parents.insert(id, key);
            }
            next.scene
                .assign(id, [(TRANSFORM.to_owned(), fields)].into());
            present.insert(id);
            created.push(id);
        }
        next.sync_anchors()?;
        next.validate()?;
        *self = next;
        Ok(created)
    }

    pub fn transform3d(&self, id: u32) -> io::Result<Option<SceneTransform>> {
        self.scene
            .components(id)
            .and_then(|c| c.get(TRANSFORM))
            .map(SceneTransform::read)
            .transpose()
    }

    pub fn scene_units(&self) -> (f64, f64, f64) {
        let [w, h] = self.extent().unwrap_or([1, 1]).map(f64::from);
        (w, h, (w / 36.).max(h / 24.))
    }

    /// Point-map adapter. Height above the surface belongs to the caller.
    pub fn map_position(&self, p: &Placement, height: f64) -> [f64; 3] {
        let (w, h, k) = self.scene_units();
        let [x, z] = p.at.map(f64::from);
        let ground = self.scene.terrain.as_ref().map_or(0., |t| {
            let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
            t.elevation([(x / w - 0.5) * nx, (z / h - 0.5) * nz])
        });
        [(x - w / 2.) / k, ground + height, (z - h / 2.) / k]
    }

    pub fn project_position(&self, at: [f64; 3]) -> [u32; 2] {
        let (w, h, k) = self.scene_units();
        [
            (at[0] * k + w / 2.).round().clamp(0., w - 1.) as u32,
            (at[2] * k + h / 2.).round().clamp(0., h - 1.) as u32,
        ]
    }

    /// Objects without an explicit transform keep their absolute Tiled
    /// positions. Only transformed rows need to be materialized here.
    pub fn scene_frame(&self) -> io::Result<SceneFrame> {
        let mut frame = SceneFrame::default();
        if !self.scene.has_spatial_objects() {
            return Ok(frame);
        }
        let points: BTreeMap<_, _> = self.objects.iter().map(|o| (o.id, o)).collect();
        for (id, _) in self.hierarchy() {
            let Some(local) = self.transform3d(id)? else {
                continue;
            };
            let parent = self.scene.parent_id(id);
            let parent_pose = match parent {
                Some(key) => frame
                    .objects
                    .get(&key)
                    .map(|node| node.world)
                    .unwrap_or_else(|| self.point_basis(points[&key])),
                None => self.instance_basis(id),
            };
            let world = local.matrix().then(parent_pose);
            if decompose(world).is_none() {
                return Err(invalid(format!(
                    "Object #{id} has a singular or sheared world transform"
                )));
            }
            frame.objects.insert(
                id,
                SceneObject {
                    id,
                    parent,
                    local,
                    world,
                },
            );
        }
        Ok(frame)
    }

    pub fn point_basis(&self, p: &Placement) -> Transform3D {
        let height = self
            .scene
            .components(p.id)
            .and_then(|d| d.get("Motion"))
            .and_then(|m| m.get("height"))
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0);
        let [x, y, z] = self.map_position(p, f64::from(height));
        LocalTransform::at(x, y, z).0
    }

    pub fn world_pose(&self, id: u32) -> io::Result<Transform3D> {
        let mut result = Transform3D::IDENTITY;
        let mut cursor = Some(id);
        let mut remaining = self.objects.len();
        while let Some(key) = cursor {
            if remaining == 0 {
                return Err(invalid("Invalid transform hierarchy"));
            }
            remaining -= 1;
            if let Some(local) = self.transform3d(key)? {
                result = result.then(local.matrix());
                cursor = self.scene.parent_id(key);
                if cursor.is_none() {
                    result = result.then(self.instance_basis(key));
                }
            } else {
                let p = self
                    .objects
                    .iter()
                    .find(|o| o.id == key)
                    .ok_or_else(|| invalid("Missing scene object"))?;
                result = result.then(self.point_basis(p));
                break;
            }
        }
        Ok(result)
    }

    pub fn relative_pose(
        &self,
        id: u32,
        world: Transform3D,
        parent: Option<u32>,
    ) -> io::Result<SceneTransform> {
        let local = match parent {
            Some(id) => world.then(
                self.world_pose(id)?
                    .inverse()
                    .ok_or_else(|| invalid("Singular parent"))?,
            ),
            None => world.then(
                self.instance_basis(id)
                    .inverse()
                    .ok_or_else(|| invalid("Invalid instance transform"))?,
            ),
        };
        SceneTransform::from_matrix(local)
    }

    pub fn set_transform3d(&mut self, id: u32, pose: SceneTransform) -> io::Result<()> {
        if !self.objects.iter().any(|p| p.id == id) {
            return Err(invalid("Missing scene object"));
        }
        let mut data = self.scene.components(id).cloned().unwrap_or_default();
        data.insert(TRANSFORM.into(), pose.fields()?);
        self.set_components(id, data)
    }

    /// Apply one inspector gesture as a single validated snapshot. Intermediate
    /// poses can contain shear even when the completed change is representable.
    pub fn set_transforms3d(&mut self, poses: &[(u32, SceneTransform)]) -> io::Result<()> {
        if poses.is_empty() {
            return Ok(());
        }
        let mut ids: BTreeSet<_> = self.objects.iter().map(|p| p.id).collect();
        let mut pending = Vec::with_capacity(poses.len());
        for &(id, pose) in poses {
            if !ids.remove(&id) {
                return Err(invalid("Missing or duplicate scene object"));
            }
            let old = self.scene.components(id).cloned().unwrap_or_default();
            let mut data = old.clone();
            data.insert(TRANSFORM.into(), pose.fields()?);
            crate::authoring::check_data(&data)?;
            pending.push((id, old, data));
        }
        for (id, _, data) in &mut pending {
            self.scene.assign(*id, std::mem::take(data));
        }
        if let Err(error) = self.sync_anchors() {
            for (id, old, _) in pending {
                self.scene.assign(id, old);
            }
            return Err(error);
        }
        Ok(())
    }
    pub(crate) fn sync_anchors(&mut self) -> io::Result<()> {
        let frame = self.scene_frame()?;
        if frame.objects.is_empty() {
            return Ok(());
        }
        let anchors: BTreeMap<_, _> = frame
            .objects
            .iter()
            .map(|(&key, object)| {
                let p = object.world.origin();
                (key, self.project_position([p.x, p.y, p.z]))
            })
            .collect();
        for point in &mut self.objects {
            if let Some(pos) = anchors.get(&point.id) {
                point.at = *pos;
            }
        }
        Ok(())
    }

    /// A map-space drag edits the root local poses only. Descendants
    /// inherit the motion through the parent basis exactly once.
    pub(crate) fn spatial_moves(
        &self,
        ids: &BTreeSet<u32>,
        delta: [i64; 2],
    ) -> io::Result<Vec<(u32, xrack_ecs::ComponentData)>> {
        let mut changes = Vec::new();
        let k = self.scene_units().2;
        let shift = Vector3D::new(delta[0] as f64 / k, 0., delta[1] as f64 / k);
        for &id in ids {
            if self.scene.parent_id(id).is_some_and(|p| ids.contains(&p)) {
                continue;
            }
            if self.scene.parent(id).is_some_and(|g| {
                g.translation().is_some() && g.members().iter().all(|p| ids.contains(p))
            }) {
                continue;
            }
            let Some(mut local) = self.transform3d(id)? else {
                continue;
            };
            let v = match self.scene.parent_id(id) {
                None => shift,
                Some(parent) => self
                    .world_pose(parent)?
                    .inverse()
                    .ok_or_else(|| invalid("Singular parent"))?
                    .map_vector(shift),
            };
            local.x += v.x;
            local.y += v.y;
            local.z += v.z;
            let mut data = self.scene.components(id).cloned().unwrap_or_default();
            data.insert(TRANSFORM.into(), local.fields()?);
            changes.push((id, data));
        }
        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{History, WorldMap};
    fn close(a: Transform3D, b: Transform3D) {
        for (x, y) in a.coefficients().into_iter().zip(b.coefficients()) {
            assert!((x - y).abs() < 1e-7, "{a:?} != {b:?}");
        }
    }
    #[test]
    fn spatial_hierarchy_survives_save_reparent_delete_and_history() -> io::Result<()> {
        let mut map = WorldMap::new([64, 64], [16, 16])?;
        let parent = map.place("base", [500, 500])?;
        let child = map.place("arm", [550, 500])?;
        let p = SceneTransform {
            yaw: 90.,
            x: -1.25,
            y: 12.75,
            z: 1.,
            scale_x: 2.,
            scale_y: 2.,
            scale_z: 2.,
            ..Default::default()
        };
        let c = SceneTransform {
            pitch: 30.,
            roll: 14.,
            x: 1.5,
            y: 0.25,
            z: -0.5,
            scale_x: 0.5,
            scale_y: 2.,
            ..Default::default()
        };
        map.set_transform3d(parent, p)?;
        map.reparent(child, Some(parent))?;
        map.set_transform3d(child, c)?;
        let world = c.matrix().then(p.matrix());
        close(map.world_pose(child)?, world);
        let copy = WorldMap::from_tiled(&map.to_tiled()?)?;
        assert_eq!(copy, map);
        let mut reg = xrack_ecs::Registry::default();
        reg.register::<SceneTransform>(TRANSFORM)
            .map_err(io::Error::other)?;
        let (ecs, layer) = copy.instantiate_world(&reg)?;
        close(
            ecs.get::<crate::transform::GlobalTransform>(layer.entity(child).unwrap())
                .unwrap()
                .current,
            world,
        );
        let pivoted = copy.scene_matrices(|id| if id == parent { 1.5 } else { 0.25 })?;
        close(
            pivoted.local(child)?.0.then(pivoted.local(parent)?.0),
            world.then(LocalTransform::at(0., 0.25, 0.).0),
        );
        close(copy.scene_frame()?.objects[&child].world, world);
        let mut history = History::new(copy, 10);
        history.translate(&[parent, child], [16, 32])?;
        let step = map.scene_units().2;
        close(
            history.current().world_pose(child)?,
            world.then(LocalTransform::at(16. / step, 0., 32. / step).0),
        );
        assert!(history.undo());
        assert_eq!(history.current(), &map);
        assert!(history.redo());
        map.reparent(child, None)?;
        close(map.world_pose(child)?, world);
        map.reparent(child, Some(parent))?;
        close(map.world_pose(child)?, world);
        assert!(map.remove(parent));
        assert_eq!(map.scene.parent_id(child), None);
        close(map.world_pose(child)?, world);
        Ok(())
    }
    #[test]
    fn spatial_prefabs_keep_offsets_and_bake_on_detach() -> io::Result<()> {
        let mut map = WorldMap::new([64, 64], [16, 16])?;
        let root = map.place("base", [500, 500])?;
        let child = map.place("arm", [550, 500])?;
        map.set_transform3d(
            root,
            SceneTransform {
                yaw: 37.,
                x: 1.5,
                ..Default::default()
            },
        )?;
        map.reparent(child, Some(root))?;
        map.set_transform3d(child, SceneTransform::at([1.5, 0., 0.]))?;
        let world = map.world_pose(child)?;
        let prefab = map.capture_prefab("Pair".into(), &[child, root])?;
        let origin = map.scene.instances()[0].origin();
        let ids = map.instantiate(prefab, [origin[0] + 64, origin[1] - 32])?;
        let k = map.scene_units().2;
        let expected = world.then(LocalTransform::at(64. / k, 0., -32. / k).0);
        close(map.world_pose(ids[1])?, expected);
        assert!(map.prefab_overrides(ids[0])?.is_empty());
        map.set_transform3d(ids[1], SceneTransform::at([1., 2., 3.]))?;
        map.reset_instance(ids[0])?;
        close(map.world_pose(ids[1])?, expected);
        map.move_subtrees(&[ids[0]], [32, 12])?;
        assert!(map.prefab_overrides(ids[0])?.is_empty());
        let expected = expected.then(LocalTransform::at(32. / k, 0., 12. / k).0);
        close(map.world_pose(ids[1])?, expected);
        assert!(map.detach_prefab(ids[0])?);
        close(map.world_pose(ids[1])?, expected);
        Ok(())
    }

    #[test]
    fn multi_edit_validates_the_final_basis_and_arrangement_preserves_it() -> io::Result<()> {
        use crate::authoring::PlacementEdit;
        let mut map = WorldMap::new([64, 64], [16, 16])?;
        let a = map.place("root", [1, 1])?;
        let b = map.place("child", [2, 2])?;
        map.reparent(b, Some(a))?;
        let scaled = SceneTransform {
            scale_x: 2.,
            ..Default::default()
        };
        let rotated = SceneTransform {
            yaw: 45.,
            ..Default::default()
        };
        map.set_transform3d(a, scaled)?;
        assert!(map.set_transform3d(b, rotated).is_err());
        map.set_transforms3d(&[(b, rotated), (a, SceneTransform::default())])?;
        let old = map.clone();
        assert!(map.set_transforms3d(&[(b, rotated), (a, scaled)]).is_err());
        assert_eq!(map, old);
        assert!(map.set_transforms3d(&[(a, scaled), (a, rotated)]).is_err());
        assert_eq!(map, old);
        map.arrange(&[b], b, PlacementEdit::Unparent)?;
        close(map.world_pose(b)?, rotated.matrix());
        map.arrange(&[a, b], a, PlacementEdit::ParentToActive)?;
        let k = map.scene_units().2;
        map.arrange(&[a, b], a, PlacementEdit::Translate([20, 10]))?;
        close(
            map.world_pose(b)?,
            rotated
                .matrix()
                .then(LocalTransform::at(20. / k, 0., 10. / k).0),
        );
        Ok(())
    }
    #[test]
    fn invalid_transforms_do_not_publish_a_partial_hierarchy() -> io::Result<()> {
        let mut map = WorldMap::new([32, 32], [8, 8])?;
        let a = map.place("a", [1, 1])?;
        let b = map.place("b", [5, 5])?;
        map.set_transform3d(
            a,
            SceneTransform {
                scale_x: 2.,
                ..Default::default()
            },
        )?;
        map.reparent(b, Some(a))?;
        let before = map.clone();
        for bad in [
            SceneTransform {
                yaw: 45.,
                ..Default::default()
            },
            SceneTransform {
                scale_z: 0.,
                ..Default::default()
            },
            SceneTransform {
                y: f64::NAN,
                ..Default::default()
            },
        ] {
            assert!(map.set_transform3d(b, bad).is_err());
            assert_eq!(map, before);
        }
        assert!(map.reparent(a, Some(b)).is_err());
        assert_eq!(map, before);
        for yaw in [-90., 0., 32., 90., 121.] {
            let pose = SceneTransform {
                pitch: 17.,
                yaw,
                roll: 38.,
                ..Default::default()
            };
            close(
                SceneTransform::from_matrix(pose.matrix())?.matrix(),
                pose.matrix(),
            );
        }
        Ok(())
    }
}
