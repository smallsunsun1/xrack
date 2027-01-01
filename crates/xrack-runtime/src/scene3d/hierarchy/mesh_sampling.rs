//! Select mesh sources, animation samples, and cached material overrides.

use super::*;

/// Resolve geometry with the same precedence for drawing and local bounds.
pub(in crate::scene3d) fn resolve_scene_mesh(
    geometry: Option<SceneGeometryInput<'_>>,
    mesh_asset: Option<&crate::MeshAsset3D>,
    mesh: &str,
    renderables: bool,
    imported: impl Fn(&str) -> Option<MeshAsset>,
) -> Option<(Option<MeshAsset>, GeometryStatus)> {
    let mut status = GeometryStatus::Empty;
    let mesh = match geometry {
        Some(SceneGeometryInput::Disabled) => None,
        Some(SceneGeometryInput::Authored(mesh)) => {
            let mesh = mesh?;
            renderables.then_some(MeshAsset::Static(mesh))
        }
        Some(SceneGeometryInput::Outline(outline)) => {
            status = outline.status;
            outline.mesh.filter(|_| renderables).map(MeshAsset::Static)
        }
        Some(SceneGeometryInput::Parametric(geometry)) if geometry.is_outline() => {
            if renderables {
                let outline = geometry.prepare_geometry(None);
                status = outline.status;
                outline.mesh.map(MeshAsset::Static)
            } else {
                None
            }
        }
        Some(SceneGeometryInput::Parametric(geometry)) if geometry.is_disabled_axis_grid() => None,
        Some(SceneGeometryInput::Parametric(geometry)) if !geometry.shape.is_empty() => {
            if renderables {
                Some(MeshAsset::Static(geometry.mesh()?))
            } else if geometry.is_valid() {
                None
            } else {
                return None;
            }
        }
        _ if let Some(asset) = mesh_asset.and_then(crate::MeshAsset3D::asset) => {
            Some(asset.clone())
        }
        _ if mesh.is_empty() => None,
        _ => Some(MeshAsset::resolve(mesh, imported)?),
    };
    if mesh.is_some() {
        status = GeometryStatus::Ready;
    }
    Some((mesh, status))
}

impl SceneNodeDefinition<'_> {
    pub fn prepare(
        self,
        imported: impl Fn(&str) -> Option<MeshAsset>,
        renderables: bool,
    ) -> Option<SceneNode> {
        let weighted = matches!(
            &self.geometry,
            Some(SceneGeometryInput::Authored(Some(mesh))) if mesh.influences().is_some()
        );
        if self.instance_of.is_empty() && weighted != self.skin_joints.is_some() {
            return None;
        }
        let narrow = |values: [f64; 3]| values.map(|value| value as f32);
        let (local, rotation) = if self.lod_of.is_empty() {
            if let Some(orientation) = self.orientation {
                SceneTransform::local_with_rotation(
                    narrow(self.position),
                    narrow(self.scale),
                    narrow(self.pivot),
                    orientation.rotation_f32(),
                )?
            } else {
                SceneTransform::local(
                    narrow(self.position),
                    narrow(self.scale),
                    narrow(self.angles),
                    narrow(self.pivot),
                )?
            }
        } else {
            // A replacement inherits the primary row's transform and appearance.
            (
                SceneTransform {
                    linear: Matrix3::identity(),
                    origin: Vector3::zeros(),
                    inverse: Matrix3::identity(),
                    reflected: false,
                },
                Rotation3::identity(),
            )
        };
        let (mesh, geometry_status) = if self.instance_of.is_empty() {
            resolve_scene_mesh(
                self.geometry,
                self.mesh_asset,
                self.mesh,
                renderables,
                imported,
            )?
        } else {
            (None, GeometryStatus::Empty)
        };
        let node_catalog = mesh.as_ref().and_then(MeshAsset::shared_node_catalog);
        let imported_light_overrides = node_catalog.as_ref().and_then(|catalog| {
            catalog.resolve_overrides(
                self.imported_light_overrides,
                |edit| &edit.node,
                |node| node.has_light,
            )
        });
        let imported_camera_overrides = node_catalog.as_ref().and_then(|catalog| {
            catalog.resolve_overrides(
                self.imported_camera_overrides,
                |edit| &edit.node,
                |node| node.has_camera,
            )
        });
        let mesh = mesh.map(|asset| asset.select_material_variant(self.material_variant));
        let owns_mesh = self.instance_of.is_empty();
        let appearance = if owns_mesh {
            crate::scene3d::mesh::material::SceneAppearance::new(self.material, self.material_slots)
        } else {
            None
        };
        let morph_weights = if owns_mesh {
            self.morph_weights
                .iter()
                .map(|&(name, weight)| (name.to_owned(), weight))
                .collect()
        } else {
            Arc::from([])
        };
        let physics = if renderables && !self.physics_body.is_empty() && self.lod_of.is_empty() {
            let (offset, _) =
                SceneTransform::local([0.0; 3], narrow(self.scale), [0.0; 3], narrow(self.pivot))?;
            Some(Arc::new(BodyAttachment {
                id: self.physics_body.into(),
                offset,
            }))
        } else {
            None
        };
        let range = InstanceRange::new(self.instance_start_index, self.instance_count_override);
        let placements = InstancePlacements::new(
            self.instance_table,
            self.random_instances,
            range,
            crate::scene3d::MAX_MESH_INSTANCES,
        );
        // A separate table selects outer placements of the entire model.
        let imported_instances = if placements.is_some() {
            InstanceRange::default()
        } else {
            range
        };
        Some(SceneNode {
            id: self.id,
            inspection_kind: None,
            inspection: None,
            spatial_row_key: None,
            spatial_motion: None,
            parent: self.parent,
            parent_node: (!self.parent_node.is_empty()).then(|| self.parent_node.into_boxed_str()),
            mesh,
            geometry_status,
            node_catalog,
            model_blend: self.model_blend.filter(|_| renderables).map(Arc::new),
            collision_shapes: self.collision_shapes,
            instance_of: self.instance_of,
            instance_root: self.instance_root,
            instance_data: self.instance_data.map(|data| {
                data.map(|value| {
                    let value = value as f32;
                    if value.is_finite() { value } else { 0.0 }
                })
            }),
            instance_template: self.instance_template,
            placements,
            imported_instances,
            instance_has_transparency: self.instance_has_transparency,
            instance_depth_sorting: self.instance_depth_sorting,
            instance_shadow_bounds: self.instance_shadow_bounds.and_then(|bounds| {
                let [min, max] = bounds.map(|v| narrow([v.x, v.y, v.z]));
                let bounds = Bounds3D { min, max };
                (bounds.is_finite() && (0..3).all(|axis| min[axis] < max[axis])).then_some(bounds)
            }),
            prototype_row: None,
            animation: self.animation,
            imported_light_overrides,
            imported_camera_overrides,
            morph_weights,
            visible: self.visible,
            opacity: local_scene_opacity(self.opacity),
            local,
            position: Vector3::from(narrow(self.position)),
            pivot: Vector3::from(narrow(self.pivot)),
            rotation,
            quaternion_rotation: self.orientation.is_some(),
            aim: aim::NodeAim::new(self.aim_target, self.aim_point, self.aim_up),
            path: None,
            follow: None,
            decal: None,
            reflection_clip_bias: None,
            authored_skin: self.skin_joints.map(AuthoredSkin::Joints),
            physics,
            world_locked: false,
            camera: self.camera,
            look_at: self.look_at,
            look_at_point: self.look_at_point,
            camera_up: self.camera_up,
            color: self.color,
            depth_bias: if self.depth_bias.is_finite() {
                self.depth_bias
            } else {
                0.0
            },
            motion_vector_enabled: self.motion_vector_enabled,
            motion_vector_scale: self.motion_vector_scale,
            instancing_lod: InstancingLodRange::from_limits(self.instancing_lod_range),
            instancing_lod_factor: (self.instancing_lod_factor.is_finite()
                && self.instancing_lod_factor >= 0.0)
                .then(|| self.instancing_lod_factor.min(1.0)),
            appearance,
            lightmap: self.lightmap,
            bake_role: BakeRole::from_name(self.bake_role),
            lightmap_resolution: self.lightmap_resolution,
            casts_shadow: self.casts_shadow,
            receives_shadow: self.receives_shadow,
            receives_reflections: self.receives_reflections,
            casts_reflections: self.casts_reflections,
            layers: self.layers,
            pickable: self.pickable,
            collidable: self.collidable,
            trigger: self.trigger,
            row: 0,
            lighting_index: 0,
            lod_switch: self.lod_switch,
            lod_camera: self.lod_camera,
            lod_fade_distance: self
                .lod_fade_distance
                .filter(|width| width.is_finite() && *width >= 0.0),
            lod_of: self.lod_of,
            lod_max_size: self.lod_max_size,
            lod_min_distance: self.lod_min_distance,
            lod_bias: lod_bias(self.lod_bias),
            camera_lod_bias: lod_bias(self.camera_lod_bias),
        })
    }
}

fn lod_bias(value: f64) -> f64 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        1.0
    }
}

impl PhaseHistory {
    // FIFO of immutable phases. A change of the current cast is the
    // only reason to scan old entries. A hot frame looks up just its keys.
    pub(super) fn rotate(&mut self, last: Samples, current: &Samples) {
        if current.is_empty() {
            *self = Self::default();
            return;
        }
        let rigs: std::collections::HashSet<_> = current.keys().map(|key| key.rig).collect();
        if !self.rigs.is_subset(&rigs) {
            self.poses.retain(|key, (_, sample)| {
                if rigs.contains(&key.rig) {
                    return true;
                }
                self.placements -= sample.placements.len();
                false
            });
            self.order.retain(|key| self.poses.contains_key(key));
        }
        self.rigs = rigs;
        for (key, entry) in last {
            if key.clip.is_none()
                || !self.rigs.contains(&key.rig)
                || entry.1.placements.is_empty()
                || entry.1.placements.len() > 32
                || entry
                    .1
                    .pose
                    .as_ref()
                    .is_some_and(|p| p.matrices.len() > 128)
                || self.poses.contains_key(&key)
            {
                continue;
            }
            self.placements += entry.1.placements.len();
            self.poses.insert(key, entry);
            self.order.push_back(key);
        }
        while self.order.len() > 2048 || self.placements > 8192 {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some((_, sample)) = self.poses.remove(&old) {
                self.placements -= sample.placements.len();
            }
        }
    }
}

pub(super) fn styled_mesh(
    styles: &mut HashMap<(usize, usize, bool), Mesh3D>,
    mesh: Mesh3D,
    appearance: Option<&Arc<crate::scene3d::mesh::material::SceneAppearance>>,
    instance_blending: bool,
) -> Mesh3D {
    if appearance.is_none() && !instance_blending {
        return mesh;
    }
    let source = match &mesh {
        Mesh3D::Box => 0,
        Mesh3D::Sphere => 1,
        Mesh3D::Imported(mesh) => Arc::as_ptr(mesh) as usize,
    };
    let style = appearance.map_or(0, |appearance| Arc::as_ptr(appearance) as usize);
    styles
        .entry((source, style, instance_blending))
        .or_insert_with(|| {
            let mesh = mesh.styled(appearance);
            if instance_blending {
                mesh.with_instance_blending()
            } else {
                mesh
            }
        })
        .clone()
}
