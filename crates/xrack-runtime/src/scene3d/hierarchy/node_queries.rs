//! Resolve named instances, spatial mappings, and node frames for inspection.

use super::*;

impl SceneModel {
    pub fn node_reference(&self, row: i64) -> String {
        let Ok(row) = u32::try_from(row) else {
            return String::new();
        };
        self.node_key(row)
            .map_or_else(String::new, |(key, namespace)| {
                format_node_reference(key, namespace)
            })
    }

    pub(in crate::scene3d) fn node_key(&self, row: u32) -> Option<(crate::RowKey, &Arc<str>)> {
        if let Some(composition) = self.composition() {
            return composition.node_key(row);
        }
        Some(((*self.row_keys.get(row as usize)?)?, &self.node_namespace))
    }

    /// Resolves an opaque node reference to its current source row. Removed or
    /// ambiguous targets have no row in this snapshot.
    pub fn resolve_node(&self, reference: &str) -> i64 {
        let Some((key, namespace)) = parse_node_reference(reference) else {
            return -1;
        };
        self.resolve_node_key(key, namespace).map_or(-1, i64::from)
    }

    pub(in crate::scene3d) fn resolve_node_key(
        &self,
        key: crate::RowKey,
        namespace: &str,
    ) -> Option<u32> {
        let mut result = None;
        self.match_node_key(key, namespace, 0, &mut result)
            .then_some(result)
            .flatten()
    }

    /// Resolve a set of opaque references in one pass over this scene snapshot.
    /// Missing and ambiguous references are omitted.
    #[doc(hidden)]
    pub fn resolve_nodes(&self, references: &[String]) -> Vec<u32> {
        if let [reference] = references {
            return u32::try_from(self.resolve_node(reference))
                .into_iter()
                .collect();
        }
        let mut matches = references
            .iter()
            .filter_map(|reference| parse_node_reference(reference))
            .map(|key| (key, (None, false)))
            .collect::<BTreeMap<_, _>>();
        if matches.is_empty() {
            return Vec::new();
        }
        for row in 0..self.source_rows {
            if let Some((key, namespace)) = self.node_key(row)
                && let Some((found, ambiguous)) = matches.get_mut(&(key, namespace.as_ref()))
            {
                *ambiguous |= found.replace(row).is_some();
            }
        }
        let mut rows = matches
            .into_values()
            .filter_map(|(row, ambiguous)| if ambiguous { None } else { row })
            .collect::<Vec<_>>();
        rows.sort_unstable();
        rows
    }

    pub(super) fn match_node_key(
        &self,
        key: crate::RowKey,
        namespace: &str,
        offset: u32,
        result: &mut Option<u32>,
    ) -> bool {
        if let Some(composition) = self.composition() {
            return composition.match_node_key(key, namespace, offset, result);
        }
        if self.node_namespace.as_ref() == namespace
            && let Some(row) = self.row_keys.iter().position(|value| *value == Some(key))
        {
            if result.is_some() {
                return false;
            }
            *result = Some(offset + row as u32);
        }
        true
    }

    pub(crate) fn same_node_sources(&self, other: &Self) -> bool {
        match (self.composition(), other.composition()) {
            (Some(left), Some(right)) => left.same_node_sources(right),
            (None, None) => {
                self.row_keys == other.row_keys && self.node_namespace == other.node_namespace
            }
            _ => false,
        }
    }

    pub fn instance(&self, address: [i64; 3]) -> Instance3D {
        self.primary_geometry().instance(address)
    }

    /// Read the placement selected for a named camera.
    pub fn instance_camera(
        &self,
        camera: &str,
        viewport: Point2D,
        address: [i64; 3],
    ) -> Instance3D {
        self.camera(camera, [viewport.x.0, viewport.y.0])
            .map_or_else(Instance3D::default, |camera| {
                self.geometry(&camera).instance(address)
            })
    }

    /// Read the placement selected for an orbit camera.
    pub fn instance_orbit(
        &self,
        [yaw, pitch, distance]: [f64; 3],
        viewport: Point2D,
        address: [i64; 3],
    ) -> Instance3D {
        SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
            .map_or_else(Instance3D::default, |camera| {
                self.geometry(&camera).instance(address)
            })
    }

    /// Read a glTF node in the current world pose of the named scene row.
    pub fn scene_node(&self, object: &str, selector: &str) -> MeshNode3D {
        self.asset_node(object, |catalog| catalog.node(selector))
    }

    /// Read a glTF node by its original source index.
    pub fn scene_node_at(&self, object: &str, source: i64) -> MeshNode3D {
        self.asset_node(object, |catalog| catalog.node_at(source))
    }

    fn asset_node(
        &self,
        object: &str,
        select: impl FnOnce(&MeshNodeCatalog) -> MeshNode3D,
    ) -> MeshNode3D {
        self.find_frame(object)
            .and_then(|(_, frame, _)| frame.asset.as_deref())
            .and_then(|frame| frame.pose_node(select(&frame.catalog)))
            .unwrap_or_default()
    }

    /// World origin and two axes of a declarative 2D item.
    #[doc(hidden)]
    pub fn spatial_plane(&self, name: &str, units_per_pixel: f32) -> Option<[[f32; 3]; 3]> {
        self.spatial_plane_with_opacity(name, units_per_pixel)
            .map(|(axes, _)| axes)
    }

    pub(in crate::scene3d) fn spatial_plane_with_opacity(
        &self,
        name: &str,
        units_per_pixel: f32,
    ) -> Option<([[f32; 3]; 3], f32)> {
        let (_, frame, _) = self.find_frame(name)?;
        if !frame.visible || !units_per_pixel.is_finite() || units_per_pixel <= 0.0 {
            return None;
        }
        let scale_axis = |axis: [f32; 3], scale: f32| -> [f32; 3] {
            (frame.linear * Vector3::from(axis) * scale).into()
        };
        Some((
            [
                frame.origin.into(),
                scale_axis([1.0, 0.0, 0.0], units_per_pixel),
                scale_axis([0.0, 1.0, 0.0], -units_per_pixel),
            ],
            frame.opacity.level(),
        ))
    }

    /// Convert a point between authored nodes. An empty endpoint means world space.
    pub fn map_position(&self, from: &str, to: &str, point: Point3D) -> Option<Point3D> {
        let (source, destination) = self.mapping_endpoints(from, to)?;
        let mut point = Vector3::new(point.x, point.y, point.z);
        if from != to {
            if let Some((_, source, _)) = source {
                point = source.linear.cast::<f64>() * point + source.origin.cast::<f64>();
            }
            if let Some((_, destination, _)) = destination {
                point = destination.inverse.cast::<f64>() * (point - destination.origin.cast());
            }
        }
        finite_coordinates(point).map(|[x, y, z]| Point3D::new(x, y, z))
    }

    /// Convert a direction using inherited rotations, preserving its magnitude.
    pub fn map_direction(&self, from: &str, to: &str, direction: Vector3D) -> Option<Vector3D> {
        let (source, destination) = self.mapping_endpoints(from, to)?;
        let mut direction = Vector3::new(direction.x, direction.y, direction.z);
        if from != to {
            if let Some((scene, source, _)) = source {
                direction = scene.node_rotation(source) * direction;
            }
            if let Some((scene, destination, _)) = destination {
                direction = scene
                    .node_rotation(destination)
                    .inverse_transform_vector(&direction);
            }
        }
        finite_coordinates(direction).map(|[x, y, z]| Vector3D::new(x, y, z))
    }

    /// Convert a displacement using the complete affine basis of each endpoint.
    pub fn map_vector(&self, from: &str, to: &str, vector: Vector3D) -> Option<Vector3D> {
        let (source, destination) = self.mapping_endpoints(from, to)?;
        let mut vector = Vector3::new(vector.x, vector.y, vector.z);
        if from != to {
            if let Some((_, source, _)) = source {
                vector = source.linear.cast::<f64>() * vector;
            }
            if let Some((_, destination, _)) = destination {
                vector = destination.inverse.cast::<f64>() * vector;
            }
        }
        finite_coordinates(vector).map(|[x, y, z]| Vector3D::new(x, y, z))
    }

    /// Full affine map of a node's local coordinates into world space.
    pub fn node_transform(&self, id: &str) -> Option<crate::scene3d::Transform3D> {
        let (_, frame, _) = self.mapping_frame(id)?;
        let [x, y, z] = finite_coordinates(frame.origin.cast())?;
        let [basis_x, basis_y, basis_z] = std::array::from_fn(|axis| {
            let vector = frame.linear.column(axis).into_owned().cast::<f64>();
            Vector3D::new(vector.x, vector.y, vector.z)
        });
        Some(crate::scene3d::Transform3D::from_basis(
            Point3D::new(x, y, z),
            basis_x,
            basis_y,
            basis_z,
        ))
    }

    /// World-space position of the node's local origin, including its pivot.
    pub fn node_position(&self, id: &str) -> Option<Point3D> {
        let (_, frame, _) = self.mapping_frame(id)?;
        finite_coordinates(frame.origin.cast()).map(|[x, y, z]| Point3D::new(x, y, z))
    }

    /// Inherited rotation in world space, as used by direction mapping.
    pub fn node_orientation(&self, id: &str) -> Option<Quaternion3D> {
        let (scene, frame, _) = self.mapping_frame(id)?;
        Some(Quaternion3D::from_unit(scene.node_rotation(frame)))
    }

    /// Lengths of the node's three world basis vectors.
    pub fn node_scale(&self, id: &str) -> Option<Vector3D> {
        let (_, frame, _) = self.mapping_frame(id)?;
        let basis = frame.linear.cast::<f64>();
        finite_coordinates(Vector3::new(
            basis.column(0).norm(),
            basis.column(1).norm(),
            basis.column(2).norm(),
        ))
        .map(|[x, y, z]| Vector3D::new(x, y, z))
    }

    pub(in crate::scene3d) fn spatial_pose_at_row(
        &self,
        row: u32,
        name: &str,
    ) -> Option<crate::scene3d::SpatialPose> {
        let (model, frame) = self.frame_at_named_row(row, name)?;
        if !frame.visible {
            return None;
        }
        Some(crate::scene3d::SpatialPose::new(
            frame.origin.cast(),
            Quaternion3D::from_unit(model.node_rotation(frame)),
            frame.linear.cast(),
        ))
    }

    pub(in crate::scene3d) fn spatial_camera_at_row(
        &self,
        row: u32,
        name: &str,
        viewport: [f64; 2],
    ) -> Option<SceneCamera> {
        let (model, frame) = self.frame_at_named_row(row, name)?;
        let camera = model.cameras.get(name)?;
        if !frame.visible || camera.row != frame.row || camera.imported_node.is_some() {
            return None;
        }
        SceneCamera::from_node(&camera.pose, viewport)
    }

    pub(in crate::scene3d) fn frame_at_named_row(
        &self,
        row: u32,
        name: &str,
    ) -> Option<(&Self, &NodeFrame)> {
        if let Some(composition) = self.composition() {
            return composition.frame_at_named_row(row, name);
        }
        let frame = self.frames.get(name)?;
        (frame.row == row).then_some((self, frame))
    }

    /// Approximate world-space arc length of the named or stably referenced path.
    pub fn path_length(&self, path: &str) -> f64 {
        self.prepared_path(path)
            .map_or(0.0, crate::scene3d::path::PreparedPath::length)
    }

    /// Position along a path at its normalized world-space distance.
    pub fn path_position(&self, path: &str, progress: f64) -> Option<Point3D> {
        let (position, _) = self.prepared_path(path)?.sample(progress)?;
        let [x, y, z] = <[f32; 3]>::from(position).map(f64::from);
        Some(Point3D::new(x, y, z))
    }

    /// World-space unit tangent along a path at its normalized distance.
    pub fn path_tangent(&self, path: &str, progress: f64) -> Option<Vector3D> {
        let (_, tangent) = self.prepared_path(path)?.sample(progress)?;
        let [x, y, z] = <[f32; 3]>::from(tangent?).map(f64::from);
        Some(Vector3D::new(x, y, z))
    }

    fn prepared_path(&self, name: &str) -> Option<&crate::scene3d::path::PreparedPath> {
        let (_, frame, _) = self.find_frame(name)?;
        frame.visible.then_some(())?;
        frame.path.as_ref()?.prepared()
    }

    pub(in crate::scene3d) fn planar_reflection(
        &self,
        name: &str,
        camera: &SceneCamera,
    ) -> Option<(Vector3<f32>, Vector3<f32>, f32)> {
        let (_, frame, offset) = self.find_frame(name)?;
        let bias = frame.reflection_clip_bias?;
        if !frame.visible
            || self.has_subtree_lods()
                && !self
                    .base_geometry(camera)
                    .node_visible(offset + frame.subtree[0])
        {
            return None;
        }
        // The local XY plane's normal transforms with inverse transpose,
        // including nonuniform scale inherited from a parent.
        let normal = frame
            .inverse
            .transpose()
            .column(2)
            .into_owned()
            .try_normalize(1e-8)?;
        Some((frame.origin, normal, bias))
    }

    fn mapping_endpoints(
        &self,
        from: &str,
        to: &str,
    ) -> Option<(Option<LocatedFrame<'_>>, Option<LocatedFrame<'_>>)> {
        let resolve = |id: &str| {
            if id.is_empty() {
                Some(None)
            } else {
                self.mapping_frame(id).map(Some)
            }
        };
        Some((resolve(from)?, resolve(to)?))
    }

    fn mapping_frame(&self, id: &str) -> Option<LocatedFrame<'_>> {
        if let Some(parts) = self.composition()
            && !id.starts_with(NODE_REFERENCE_PREFIX)
        {
            parts.unique_frame(id).ok().flatten()
        } else {
            self.find_frame(id)
        }
    }

    pub(super) fn find_frame(&self, id: &str) -> Option<LocatedFrame<'_>> {
        if id.starts_with(NODE_REFERENCE_PREFIX) {
            return self.frame_at_row(u32::try_from(self.resolve_node(id)).ok()?);
        }
        match self.composition() {
            Some(parts) => parts.frame(id),
            None => self.frames.get(id).map(|frame| (self, frame, 0)),
        }
    }

    #[doc(hidden)]
    pub fn named_row(&self, name: &str) -> Option<i64> {
        if name.starts_with(NODE_REFERENCE_PREFIX) {
            let row = self.resolve_node(name);
            return (row >= 0).then_some(row);
        }
        match self.composition() {
            Some(parts) => parts.named_row(name),
            None => self.frames.get(name).map(|frame| i64::from(frame.row)),
        }
    }

    #[doc(hidden)]
    pub fn inspection_nodes(&self) -> Vec<SceneInspectionNode> {
        self.inspection_with_visibility(None)
    }

    #[doc(hidden)]
    pub fn inspection_nodes_for_camera(&self, camera: &SceneCamera) -> Vec<SceneInspectionNode> {
        self.inspection_with_visibility(Some((&self.base_geometry(camera), 0)))
    }

    fn inspection_with_visibility(
        &self,
        visibility: Option<(&SceneGeometry, u16)>,
    ) -> Vec<SceneInspectionNode> {
        let mut nodes = Vec::new();
        self.append_inspection_nodes(0, visibility, &mut nodes);
        nodes.sort_unstable_by_key(|node| node.row);
        nodes
    }

    pub(super) fn append_inspection_nodes(
        &self,
        offset: u32,
        visibility: Option<(&SceneGeometry, u16)>,
        result: &mut Vec<SceneInspectionNode>,
    ) {
        if let Some(composition) = self.composition() {
            composition.append_inspection_nodes(offset, visibility, result);
            return;
        }
        result.extend(self.frames.iter().map(|(id, frame)| SceneInspectionNode {
            row: frame.row + offset,
            id: id.to_owned(),
            parent: frame.inspection_parent.map(|row| row + offset),
            kind: frame.inspection_kind,
            visible: frame.visible
                && visibility.is_none_or(|(geometry, scope)| {
                    geometry.node_visible(scope + frame.subtree[0])
                }),
            world_position: frame.origin.into(),
            details: frame.inspection.clone(),
        }));
    }

    #[doc(hidden)]
    pub fn inspection_source(&self, row: u32) -> Option<SceneInspectionSource> {
        let (_, frame, _) = self.frame_at_row(row)?;
        frame.inspection.as_ref()?.source.clone()
    }

    #[doc(hidden)]
    pub fn inspection_placement_keys(&self, row: u32) -> Option<&[Arc<str>]> {
        let (model, _, _) = self.frame_at_row(row)?;
        Some(
            model
                .placement_source
                .as_ref()
                .map_or(&[], |source| source.authored_keys.as_slice()),
        )
    }

    pub(super) fn frame_at_row(&self, row: u32) -> Option<LocatedFrame<'_>> {
        if let Some(composition) = self.composition() {
            return composition.frame_at_row(row);
        }
        self.frames
            .values()
            .find(|frame| frame.row == row)
            .map(|frame| (self, frame, 0))
    }

    /// The pivot and bases used to edit the authored transform. Loaded
    /// roots keep the mount as their parent coordinate system.
    pub(in crate::scene3d) fn edit_frame(&self, row: i64) -> Option<SceneEditFrame> {
        let (owner, frame, _) = self.frame_at_row(u32::try_from(row).ok()?)?;
        if !frame.visible || !frame.translation_editable {
            return None;
        }
        let (parent, rotation) = if frame.rotation_parent.is_empty() {
            owner.placement_source.as_deref().map_or(
                (Matrix3::identity(), frame.rotation),
                |mount| {
                    (
                        mount.transform.linear,
                        mount.rotation.inverse() * frame.rotation,
                    )
                },
            )
        } else {
            (
                owner.frames.get(&frame.rotation_parent)?.linear,
                frame.rotation,
            )
        };
        Some(SceneEditFrame {
            pivot: frame.origin + frame.linear * frame.pivot,
            parent,
            local: frame.linear,
            rotation,
            quaternion_rotation: frame.quaternion_rotation,
        })
    }

    pub(super) fn node_rotation<'a>(&'a self, mut frame: &'a NodeFrame) -> UnitQuaternion<f64> {
        let mut rotation = UnitQuaternion::identity();
        loop {
            rotation =
                UnitQuaternion::from_rotation_matrix(&frame.rotation.cast::<f64>()) * rotation;
            let Some(parent) = self.frames.get(&frame.rotation_parent) else {
                break;
            };
            frame = parent;
        }
        rotation.renormalize();
        rotation
    }

    pub(crate) fn light_scope(&self, id: &str) -> Option<SceneLightScope> {
        let (_, frame, offset) = self.node_frame(id)?;
        let [first, last] = frame.subtree;
        Some(SceneLightScope::subtree(first, last).shifted(offset))
    }

    /// The generation status from the current scene snapshot.
    pub fn geometry_status(&self, id: &str) -> &'static str {
        self.find_frame(id)
            .map_or(GeometryStatus::Empty, |(_, frame, _)| frame.geometry_status)
            .name()
    }

    pub fn geometry_error(&self, id: &str) -> &'static str {
        self.find_frame(id)
            .map_or(GeometryStatus::Empty, |(_, frame, _)| frame.geometry_status)
            .error()
    }

    pub(crate) fn node_frame(&self, id: &str) -> Option<LocatedFrame<'_>> {
        self.find_frame(id).filter(|(_, frame, _)| frame.visible)
    }

    pub(crate) fn particle_surface_frame(
        &self,
        id: &str,
    ) -> Option<(&[SceneObject], SceneLightScope, SceneTransform, u16)> {
        let (scene, frame, offset) = self.node_frame(id)?;
        let [first, last] = frame.subtree;
        Some((
            scene.source_geometry().objects(),
            SceneLightScope::subtree(first, last).shifted(offset),
            frame.transform(),
            offset,
        ))
    }

    pub(crate) fn particle_scene_surface(
        &self,
        shape: &Arc<crate::scene3d::particles::surface::ParticleSceneShape>,
    ) -> Option<crate::scene3d::particles::surface::SceneSurface> {
        self.scene_particle_surfaces.project(self, shape)
    }

    pub(super) fn node_attachment(
        &self,
        parent: &str,
        selector: &str,
    ) -> Option<([[f32; 4]; 3], u16)> {
        let (_, frame, offset) = self.node_frame(parent)?;
        let (origin, linear) = if selector.is_empty() {
            (frame.origin, frame.linear)
        } else {
            let asset = frame.asset.as_deref()?;
            let ordinal = asset.catalog.selector_ordinal(selector)?;
            asset.world_axes(ordinal)?
        };
        let rows = std::array::from_fn(|row| {
            [
                linear[(row, 0)],
                linear[(row, 1)],
                linear[(row, 2)],
                origin[row],
            ]
        });
        Some((rows, frame.subtree[0] + offset))
    }

    pub(crate) fn rotate_node_direction<'a>(
        &'a self,
        mut frame: &'a NodeFrame,
        mut direction: Vector3<f32>,
    ) -> Vector3<f32> {
        loop {
            direction = frame.rotation * direction;
            let Some(parent) = self.frames.get(&frame.rotation_parent) else {
                break;
            };
            frame = parent;
        }
        direction.normalize()
    }
}
