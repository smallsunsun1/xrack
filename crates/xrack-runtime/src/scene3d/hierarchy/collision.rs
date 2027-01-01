//! Project authored and simulated colliders for scene queries and debug rendering.

use super::*;

impl SceneCollisionShape {
    pub fn new(
        shape: &str,
        position: Point3D,
        size: Vector3D,
        angles: [f64; 3],
        mesh: &str,
        imported: impl FnOnce(&str) -> Option<MeshAsset>,
    ) -> Option<Self> {
        let angles = angles.map(|value| value as f32);
        if !angles.into_iter().all(f32::is_finite) {
            return None;
        }
        Self::with_rotation(
            shape,
            position,
            size,
            euler_rotation(angles),
            mesh,
            imported,
        )
    }

    pub(in crate::scene3d) fn with_rotation(
        shape: &str,
        position: Point3D,
        size: Vector3D,
        rotation: Rotation3<f32>,
        mesh: &str,
        imported: impl FnOnce(&str) -> Option<MeshAsset>,
    ) -> Option<Self> {
        let extent = [size.x, size.y, size.z];
        let (asset, scale) = match shape {
            "box" => (MeshAsset::Static(Mesh3D::Box), extent),
            "sphere" => (
                MeshAsset::Static(Mesh3D::Sphere),
                extent.map(|value| value * 0.5),
            ),
            "cylinder" => (
                MeshAsset::Static(Mesh3D::builtin("primitive:cylinder")?),
                extent,
            ),
            "cone" => (
                MeshAsset::Static(Mesh3D::builtin("primitive:cone")?),
                extent,
            ),
            "capsule" => (
                MeshAsset::Static(
                    SceneParametricGeometry {
                        shape: "capsule",
                        radius: Some(size.x * 0.5),
                        height: Some(size.y),
                        ..SceneParametricGeometry::default()
                    }
                    .mesh()?,
                ),
                [1.0, 1.0, size.z / size.x],
            ),
            "mesh" if !mesh.is_empty() => (MeshAsset::resolve(mesh, imported)?, extent),
            _ => return None,
        };
        let (local, _) = SceneTransform::local_with_rotation(
            [position.x, position.y, position.z].map(|value| value as f32),
            scale.map(|value| value as f32),
            [0.0; 3],
            rotation,
        )?;
        Some(Self { asset, local })
    }

    pub(super) fn from_record(
        row: &RecordValue,
        imported: impl FnOnce(&str) -> Option<MeshAsset>,
    ) -> Option<Self> {
        let spec = CollisionShapeSpec::from_record(row)?;
        Self::new(
            spec.shape,
            spec.position,
            spec.size,
            spec.angles,
            spec.mesh,
            imported,
        )
    }
}

impl<'a> CollisionShapeSpec<'a> {
    pub(crate) fn from_record(row: &'a RecordValue) -> Option<Self> {
        let Value::String(shape) = row.field("shape")? else {
            return None;
        };
        let position = match row.field("position") {
            Some(Value::Point3D(position)) => *position,
            _ => Point3D::default(),
        };
        let size = match row.field("size") {
            Some(Value::Vector3D(size)) => *size,
            _ => Vector3D::new(1.0, 1.0, 1.0),
        };
        let angles = ["yaw", "pitch", "roll"].map(|name| match row.field(name) {
            Some(Value::Float(value)) => *value,
            _ => 0.0,
        });
        let mesh = match row.field("mesh") {
            Some(Value::String(mesh)) => mesh.as_str(),
            _ => "",
        };
        Some(Self {
            shape: shape.as_str(),
            position,
            size,
            angles,
            mesh,
        })
    }
}

#[doc(hidden)]
pub fn prepare_collision_shapes<T: 'static>(
    inputs: &SceneMeshInputs,
    model: &VecModel<T>,
    prepare: impl FnMut(&T) -> Option<SceneCollisionShape>,
) -> Option<Arc<[SceneCollisionShape]>> {
    inputs.remember(model);
    let (count, shapes) = model.inspect_rows(0, MAX_NODES, prepare);
    (count > 0).then(|| shapes.into_iter().flatten().collect::<Vec<_>>().into())
}

impl CollisionRow {
    pub(super) fn append(&self, colliders: &mut Vec<SceneObject>) {
        if !self.collidable && !self.trigger {
            return;
        }
        let shapes = match &self.geometry {
            CollisionRowGeometry::Authored(shapes) => shapes,
            CollisionRowGeometry::Resolved(objects) => {
                colliders.extend(
                    objects
                        .iter()
                        .take(MAX_NODES.saturating_sub(colliders.len()))
                        .cloned(),
                );
                return;
            }
        };
        let Some(table) = &self.placements else {
            return self.append_shapes(shapes, self.world, None, colliders);
        };
        let root = self.root.unwrap_or(self.world);
        let Some(relative) = self.world.relative_to(root) else {
            return;
        };
        for index in table.indices() {
            if colliders.len() >= MAX_NODES {
                break;
            }
            if let Some(world) = table
                .transform(index)
                .and_then(|placement| root.child(placement))
                .and_then(|placement| placement.child(relative))
            {
                self.append_shapes(shapes, world, Some(index as u32), colliders);
            }
        }
    }

    fn append_shapes(
        &self,
        shapes: &[SceneCollisionShape],
        mounted: SceneTransform,
        index: Option<u32>,
        colliders: &mut Vec<SceneObject>,
    ) {
        for shape in shapes {
            if colliders.len() >= MAX_NODES {
                break;
            }
            let Some(world) = mounted.child(shape.local) else {
                continue;
            };
            if let MeshAsset::Static(mesh) = &shape.asset {
                colliders.extend(self.collision_object(
                    SceneObject::from_transform(
                        String::new(),
                        mesh.clone(),
                        world,
                        Color(0xffffffff),
                    ),
                    index,
                ));
            } else {
                let remaining = MAX_NODES - colliders.len();
                colliders.extend(
                    rest_mesh_objects(&shape.asset)
                        .into_iter()
                        .filter_map(|mesh| {
                            self.collision_object(mesh.with_parent_transform(world)?, index)
                        })
                        .take(remaining),
                );
            }
        }
    }

    fn collision_object(&self, object: SceneObject, index: Option<u32>) -> Option<SceneObject> {
        let mut object = object
            .with_pickable(false)
            .with_collidable(self.collidable)
            .with_trigger(self.trigger)
            .with_source_row(self.row);
        // Open triangle surfaces cannot describe the interior of a trigger.
        if self.trigger && !object.is_trigger() {
            return None;
        }
        object.id.clone_from(&self.id);
        object.layers = self.layers;
        if let Some(index) = index {
            object.imported_placement = Some((NO_MESH_NODE, Some(index)));
        }
        Some(object)
    }
}

impl SceneModel {
    pub(super) fn with_physics(&self, world: &PhysicsWorld3D) -> Option<Arc<Self>> {
        if let Some(composition) = self.composition() {
            return composition.with_physics(world);
        }
        let source = self.physics.as_ref()?;
        let ids = source.bindings.iter().map(|&index| {
            source.nodes[index]
                .physics
                .as_ref()
                .map_or("", |link| link.id.as_str())
        });
        let poses = world.scene_poses(ids)?;
        let mut cache = source
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(previous) = cache
            .projection
            .as_ref()
            .filter(|previous| previous.poses == poses)
        {
            return Some(previous.model.clone());
        }

        let mut nodes = source.nodes.clone();
        for (&index, pose) in source.bindings.iter().zip(&poses) {
            let node = &mut nodes[index];
            let Some((link, pose)) = node.physics.take().zip(*pose) else {
                continue;
            };
            let q = pose.rotation;
            let rotation = UnitQuaternion::from_quaternion(Quaternion::new(q.w, q.x, q.y, q.z))
                .to_rotation_matrix();
            let linear = *rotation.matrix();
            let rigid = SceneTransform {
                linear,
                origin: Vector3::from(pose.translation.to_array()),
                inverse: linear.transpose(),
                reflected: false,
            };
            if let Some(transform) = rigid.child(link.offset) {
                node.local = transform;
                node.position = rigid.origin;
                node.rotation = rotation;
                node.world_locked = true;
            }
        }
        let placement_source = self.placement_source.as_ref().map(|source| {
            if source.physics.is_some() {
                return source.clone();
            }
            let mut updated = PlacementSource::authored(nodes.clone().into());
            updated.authored_keys.clone_from(&source.authored_keys);
            updated.appearance = source.appearance;
            Box::new(updated)
        });
        let appearance = placement_source
            .as_ref()
            .map_or_else(BranchAppearance::default, |source| source.appearance);
        let mut model = prepare_nodes(nodes, self.source_rows, true, &mut cache.meshes, appearance);
        model.placement_source = placement_source;
        model.spatial_particles.clone_from(&self.spatial_particles);
        model.spatial_lights.clone_from(&self.spatial_lights);
        model
            .spatial_reflections
            .clone_from(&self.spatial_reflections);
        model.spatial_fog.clone_from(&self.spatial_fog);
        model
            .model_bounds_targets
            .clone_from(&self.model_bounds_targets);
        model.spatial_sections.clone_from(&self.spatial_sections);
        model.row_keys = self.row_keys.clone();
        model.node_namespace = self.node_namespace.clone();
        model.fragment.clone_from(&self.fragment);
        model
            .scene_particle_surfaces
            .inherit(&self.scene_particle_surfaces);
        let model = Arc::new(model);
        cache.projection = Some(PhysicsProjection {
            poses,
            model: model.clone(),
        });
        Some(model)
    }

    /// Posed solids and triggers used by scene sweeps. Authored collision
    /// parts take precedence over the visual mesh for the same object.
    pub fn collision_geometry(&self) -> &SceneGeometry {
        if !self.has_collision_shapes() {
            return self.primary_geometry();
        }
        self.collision_geometry.get_or_init(|| {
            if let Some(composition) = self.composition() {
                return composition.collisions();
            }
            // Replace every rendered part of a row with its authored shapes.
            // Preserve row order for equal-distance hits and model indices.
            let mut renderables = self.objects().iter().peekable();
            let mut colliders = Vec::new();
            for row in &self.collision_rows {
                while colliders.len() < MAX_NODES
                    && renderables
                        .peek()
                        .is_some_and(|object| object.scene_row() < Some(row.row))
                {
                    colliders.extend(renderables.next().cloned());
                }
                while renderables
                    .peek()
                    .is_some_and(|object| object.scene_row() == Some(row.row))
                {
                    renderables.next();
                }
                row.append(&mut colliders);
                if colliders.len() >= MAX_NODES {
                    break;
                }
            }
            colliders.extend(
                renderables
                    .cloned()
                    .take(MAX_NODES.saturating_sub(colliders.len())),
            );
            SceneGeometry::new(colliders, 0)
        })
    }

    /// Draw the same posed collision geometry used by the sphere and capsule queries.
    #[doc(hidden)]
    pub fn collision_debug_lines(&self, layers: u64) -> Option<crate::PhysicsDebugLines> {
        if layers == 0 {
            return None;
        }
        // An authored camera may rebuild a view's composition while its
        // mounted collision geometry is still shared.
        let geometry = self
            .composition()
            .and_then(SceneComposition::single_collision_source)
            .unwrap_or_else(|| self.collision_geometry());
        let mut cache = geometry
            .collision_debug
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = cache.iter().position(|(mask, _)| *mask == layers)
            && let Some((mask, lines)) = cache.remove(index)
        {
            let result = (!lines.vertices().is_empty()).then(|| lines.clone());
            cache.push_front((mask, lines));
            return result;
        }
        const VERTEX_LIMIT: usize = 32_768;
        let mut triangle_budget = 32_768;
        let mut vertices = Vec::new();
        for object in geometry
            .objects
            .iter()
            .filter(|object| object.layers & layers != 0)
        {
            object.append_collision_debug(&mut vertices, VERTEX_LIMIT, &mut triangle_budget);
            if vertices.len() >= VERTEX_LIMIT || triangle_budget == 0 {
                break;
            }
        }
        let lines = crate::PhysicsDebugLines::from_vertices(vertices);
        let result = (!lines.vertices().is_empty()).then(|| lines.clone());
        cache.truncate(3);
        cache.push_front((layers, lines));
        result
    }

    pub(crate) fn has_collision_shapes(&self) -> bool {
        !self.collision_rows.is_empty()
            || self.composition().is_some_and(|parts| parts.has_colliders)
    }

    pub(crate) fn has_triggers(&self, layers: u64) -> bool {
        layers != 0
            && layers
                & self.collision_geometry().trigger_layers.get_or_init(|| {
                    self.collision_geometry()
                        .objects()
                        .iter()
                        .filter(|object| object.is_trigger())
                        .fold(0, |mask, object| mask | object.layers)
                })
                != 0
    }

    pub(crate) fn visit_sweep(
        &self,
        mut span: BoundsSegment,
        mut visit: impl FnMut(usize, f64) -> f64,
    ) {
        let geometry = self.collision_geometry();
        if geometry.is_empty() {
            return;
        }
        if let Some(bounds) = geometry
            .visibility
            .get_or_init(|| VisibilityIndex::new(&geometry.objects))
        {
            bounds.visit_sweep(span, visit);
        } else {
            for index in 0..geometry.len() {
                span.max = visit(index, span.max);
            }
        }
    }
}
