//! Expand authored, instanced, and skinned meshes into scene objects.

use super::*;

impl SceneNode {
    fn shadow_bounds_in(&self, mount: MeshMount) -> Option<Arc<[[f32; 3]; 2]>> {
        let root = mount.root.unwrap_or(mount.world);
        let bounds = self.instance_shadow_bounds?.transform(root.rows());
        bounds
            .is_finite()
            .then(|| Arc::new([bounds.min, bounds.max]))
    }
    pub(super) fn transform_parent(&self) -> &str {
        if self.parent.is_empty() && !self.instance_of.is_empty() {
            &self.instance_root
        } else {
            &self.parent
        }
    }

    pub(super) fn mounts_asset_attachments(&self) -> bool {
        !self.instance_template && self.instance_of.is_empty()
    }

    pub(super) fn automatic_levels(&self) -> Vec<LodLevel> {
        match self.mesh.as_ref() {
            Some(MeshAsset::Lods(lods)) => lods
                .levels()
                .iter()
                .map(|level| LodLevel {
                    threshold: LodThreshold::Projected(level.max_size),
                    mesh: lods.replacement(level),
                    posed: OnceLock::new(),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    pub(super) fn collision_row(
        &mut self,
        mount: MeshMount,
        cache: &mut SceneMeshCache,
        hidden_budget: &mut usize,
    ) -> Option<CollisionRow> {
        if self.instance_template {
            return None;
        }
        let geometry = if let Some(shapes) = self.collision_shapes.take() {
            CollisionRowGeometry::Authored(shapes)
        } else if self.opacity == 0.0 && (self.collidable || self.trigger) && *hidden_budget != 0 {
            // With no authored shapes, the posed render mesh also defines collision.
            let mut node = self.clone();
            node.opacity = 1.0;
            let asset = node.mesh.take()?;
            let mut objects = Vec::new();
            node.append_mesh(
                asset,
                mount,
                Some(&mut objects),
                ImportAttachments::default(),
                cache,
                None,
            );
            objects.truncate(*hidden_budget);
            *hidden_budget -= objects.len();
            CollisionRowGeometry::Resolved(objects)
        } else {
            return None;
        };
        Some(CollisionRow {
            row: self.row,
            id: self.id.clone(),
            world: mount.world,
            root: mount.root,
            placements: self.placements.clone(),
            geometry,
            layers: self.layers,
            collidable: self.collidable,
            trigger: self.trigger,
        })
    }

    pub(super) fn append_scene(
        mut self,
        (world, mount): (WorldPose, Option<MeshMount>),
        objects: Option<&mut Vec<SceneObject>>,
        lights: Option<(&mut Option<Vec<SceneLight>>, usize)>,
        cameras: Option<(&mut ImportedCameras, bool)>,
        node_frame: Option<&mut Option<Box<AssetNodeFrame>>>,
        (cache, deferred): (&mut SceneMeshCache, Option<&mut Vec<TableBatch>>),
    ) {
        if self.instance_template {
            return;
        }
        let mounts_attachments = self.mounts_asset_attachments();
        if let Some(asset) = self.mesh.take() {
            let nodes = node_frame.and_then(|frame| {
                let catalog = self.node_catalog.take()?;
                let transform = mount?.world;
                *frame = Some(Box::new(AssetNodeFrame {
                    catalog,
                    transform,
                    pose: AssetNodePose::Rest,
                }));
                frame.as_deref_mut()
            });
            let attachments = ImportAttachments {
                nodes,
                rotation: world.rotation,
                lights: lights
                    .filter(|_| {
                        mounts_attachments && asset.has_lights() && world.rotation.is_some()
                    })
                    .map(|(lights, limit)| (lights.get_or_insert_with(Vec::new), limit)),
                cameras: cameras.filter(|_| {
                    mounts_attachments && asset.has_cameras() && world.rotation.is_some()
                }),
            };
            let objects = objects.filter(|_| mount.is_some() && self.opacity > 0.0);
            let mount = mount.unwrap_or_else(|| MeshMount::at(world.transform));
            self.append_mesh(asset, mount, objects, attachments, cache, deferred);
        }
    }

    pub(super) fn append_mesh(
        self,
        asset: MeshAsset,
        mount: MeshMount,
        objects: Option<&mut Vec<SceneObject>>,
        attachments: ImportAttachments<'_>,
        cache: &mut SceneMeshCache,
        deferred: Option<&mut Vec<TableBatch>>,
    ) {
        let Some(table) = self.placements.clone() else {
            return self.append_mesh_base(asset, mount, objects, attachments, cache);
        };
        let row = self.row;
        let depth_sorting = self.instance_depth_sorting;
        let shadow_bounds = self.shadow_bounds_in(mount);
        let mut template = Vec::new();
        let sample = table.len() != 0
            && objects
                .as_ref()
                .is_some_and(|objects| objects.len() < MAX_NODES);
        self.append_mesh_base(
            asset,
            mount,
            sample.then_some(&mut template),
            attachments,
            cache,
        );
        let Some(objects) = objects.filter(|_| !template.is_empty()) else {
            return;
        };
        let batch = TableBatch {
            template,
            table,
            mount,
            row,
            depth_sorting,
            shadow_bounds,
        };
        if let Some(packets) = deferred {
            packets.push(batch);
        } else {
            Self::expand_table(batch, objects);
        }
    }

    pub(super) fn expand_table(batch: TableBatch, objects: &mut Vec<SceneObject>) {
        let TableBatch {
            template,
            table,
            mount,
            row,
            depth_sorting,
            shadow_bounds,
        } = batch;
        let root = mount.root.unwrap_or(mount.world);
        let rigid_table = template.len() == 1 && table.len() >= 128;
        let parts: Vec<_> = template
            .into_iter()
            .filter_map(|object| {
                let part = object.relative_to(root)?;
                let direct = part.identity_placement();
                let identity = table_stream::identity(&part, &table, rigid_table && direct, root);
                Some((part, identity, direct))
            })
            .collect();
        if parts.is_empty() {
            return;
        }
        let count = table.len().min((MAX_NODES - objects.len()) / parts.len());
        // Whole-table movement changes only the origin of each immutable
        // placement. Do not multiply linear and inverse matrices for it.
        let translation_only = root.translation_only();
        let deferred = !translation_only && parts[0].1.as_ref().is_some_and(|s| s.parent.is_some());
        let basis_limit = if deferred {
            333_330.0 / root.linear.amax().max(root.inverse.amax())
        } else {
            0.0
        };
        let samples = table.indices().take(count).filter_map(|index| {
            let mut sample = table.sample(index)?;
            if translation_only {
                sample.transform.origin += root.origin;
                sample.transform = sample.transform.checked_origin()?;
            } else if deferred {
                sample.transform = root.place_rigid(sample.transform, basis_limit)?;
            } else {
                sample.transform = root.child(sample.transform)?;
            }
            Some((index as u32, sample))
        });
        let place = |(part, identity, direct): &(SceneObject, Option<_>, bool),
                     (index, sample): (u32, InstancePlacement)| {
            let mut object = if *direct {
                part.clone().at_placement(sample.transform)
            } else {
                part.clone().with_parent_transform(sample.transform)?
            };
            table_stream::stamp(
                &mut object,
                identity,
                row,
                mount.world,
                depth_sorting,
                &shadow_bounds,
                index,
                sample,
            );
            Some(object)
        };
        if let [part] = parts.as_slice() {
            objects.extend(samples.filter_map(|sample| place(part, sample)));
        } else {
            // Keep each part's copies contiguous so the GPU can draw them together.
            let samples: Vec<_> = samples.collect();
            for part in &parts {
                objects.extend(
                    samples
                        .iter()
                        .copied()
                        .filter_map(|sample| place(part, sample)),
                );
            }
        }
    }

    fn append_mesh_base(
        self,
        asset: MeshAsset,
        mount: MeshMount,
        objects: Option<&mut Vec<SceneObject>>,
        attachments: ImportAttachments<'_>,
        cache: &mut SceneMeshCache,
    ) {
        let renderables = objects
            .as_ref()
            .is_some_and(|objects| objects.len() < MAX_NODES);
        if !renderables
            && attachments.lights.is_none()
            && attachments.cameras.is_none()
            && attachments.nodes.is_none()
        {
            return;
        }
        let world = mount.world;
        let instance_blending =
            self.opacity < 1.0 || self.instance_has_transparency && self.placements.is_some();
        let object = |id, mesh: crate::scene3d::Mesh3D, transform| {
            let (mesh, transform) =
                mesh.with_model_blend(self.model_blend.as_deref(), transform, world);
            let moving = mesh.model_blend().is_some();
            let lightmap = self.lightmap.as_ref().filter(|_| {
                !mesh.lightmap_uvs().is_empty()
                    && mesh.skin_geometry().is_none()
                    && mesh.morph_geometry().is_none()
            });
            let mut object = SceneObject::from_transform(id, mesh, transform, self.color)
                .with_depth_bias(self.depth_bias)
                .with_motion_vectors(
                    self.motion_vector_enabled && !moving,
                    self.motion_vector_scale,
                )
                .with_shadows(self.casts_shadow, self.receives_shadow)
                .with_pickable(self.pickable)
                .with_collidable(self.collidable)
                .with_trigger(self.trigger)
                .with_source_row(self.row);
            object.receives_reflections = self.receives_reflections;
            object.opacity = self.opacity;
            object.casts_reflections = self.casts_reflections;
            object.layers = self.layers;
            object.lighting_index = self.lighting_index;
            object.instance_data = self.instance_data;
            object.instancing_lod = self.instancing_lod;
            object.lightmap = lightmap.cloned();
            object.bake_role = self.bake_role;
            object.lightmap_resolution = self.lightmap_resolution;
            object
        };
        match asset {
            MeshAsset::Lods(lods) => {
                self.append_mesh_base(lods.primary().clone(), mount, objects, attachments, cache)
            }
            MeshAsset::Variants(variants) => self.append_mesh_base(
                variants.primary().clone(),
                mount,
                objects,
                attachments,
                cache,
            ),
            MeshAsset::Static(mesh) => {
                if let Some(objects) = objects.filter(|_| renderables) {
                    let mut object = object(
                        self.id,
                        styled_mesh(
                            &mut cache.styles,
                            mesh,
                            self.appearance.as_ref(),
                            instance_blending,
                        ),
                        world,
                    );
                    if let Some(weights) = object
                        .mesh
                        .morph_geometry()
                        .and_then(|geometry| geometry.weights_from_rest(&self.morph_weights))
                    {
                        let Some(posed) = object.with_morph(weights) else {
                            return;
                        };
                        object = posed;
                    }
                    if let Some(AuthoredSkin::Palette(palette)) = self.authored_skin {
                        objects.extend(object.with_skin(palette));
                    } else {
                        objects.push(object);
                    }
                }
            }
            MeshAsset::Animated(rig) => {
                let shadow_bounds = if self.placements.is_none() {
                    self.shadow_bounds_in(mount)
                } else {
                    None
                };
                let retain_pose = attachments.nodes.is_some()
                    || (self.prototype_row.is_some() && self.node_catalog.is_some());
                let key = (
                    self.prototype_row.unwrap_or(self.row),
                    Arc::as_ptr(&rig) as usize,
                );
                let pose = cache.socket_poses.get(&key);
                let sample = |lights, cameras| {
                    let weights: Vec<_> = self
                        .morph_weights
                        .iter()
                        .filter(|_| renderables)
                        .map(|(name, weight)| (name.as_str(), *weight))
                        .collect();
                    let overrides = rig.morph_overrides(&weights);
                    rig.sample(
                        &self.animation,
                        MeshSampleOptions {
                            renderables,
                            retain_pose,
                            pose,
                            overrides: &overrides,
                            lights,
                            cameras,
                            instance_space: mount.instance_space.as_ref(),
                            instance_range: self.imported_instances,
                            light_overrides: self.imported_light_overrides.as_deref(),
                            camera_overrides: self.imported_camera_overrides.as_deref(),
                        },
                    )
                };
                let mut positioned_lights = Vec::new();
                let mut positioned_cameras = Vec::new();
                let collect_lights = attachments
                    .lights
                    .as_ref()
                    .is_some_and(|(lights, limit)| lights.len() < *limit);
                let shared = if renderables
                    && self.prototype_row.is_none()
                    && pose.is_none()
                    && mount.instance_space.is_none()
                    && self.morph_weights.is_empty()
                    && self.imported_camera_overrides.is_none()
                    && self.imported_light_overrides.is_none()
                {
                    rig.shared_sample_key(&self.animation)
                        .map(|(clip, time)| SharedSampleKey {
                            rig: key.1,
                            clip,
                            time,
                            instances: self.imported_instances,
                            retain_pose,
                            orientations: collect_lights || attachments.cameras.is_some(),
                        })
                } else {
                    None
                };
                let lights = collect_lights.then_some(&mut positioned_lights);
                let cameras = attachments
                    .cameras
                    .is_some()
                    .then_some(&mut positioned_cameras);
                let local_sample;
                let sampled: &SampledMesh = if self.prototype_row.is_some() {
                    cache
                        .poses
                        .entry((key.0, key.1, self.imported_instances))
                        .or_insert_with(|| sample(None, None))
                } else if let Some(key) = shared
                    && (cache.samples.len() < 256 || cache.samples.contains_key(&key))
                {
                    &cache
                        .samples
                        .entry(key)
                        .or_insert_with(|| {
                            cache
                                .previous
                                .remove(&key)
                                .or_else(|| cache.history.poses.get(&key).cloned())
                                .unwrap_or_else(|| (rig.clone(), Arc::new(sample(lights, cameras))))
                        })
                        .1
                } else {
                    local_sample = sample(lights, cameras);
                    &local_sample
                };
                if let Some((frame, matrices)) = attachments.nodes.zip(sampled.pose.as_ref()) {
                    frame.pose = AssetNodePose::Animated(matrices.clone());
                }
                if let Some(((lights, limit), rotation)) =
                    attachments.lights.zip(attachments.rotation)
                {
                    let remaining = limit.saturating_sub(lights.len());
                    lights.extend(
                        positioned_lights
                            .into_iter()
                            .filter_map(|mut light| {
                                light.layers = self.layers;
                                light.node_rank = self.lighting_index;
                                light.mounted_on(world.origin, world.linear, rotation)
                            })
                            .take(remaining),
                    );
                }
                if let Some(((cameras, named), rotation)) =
                    attachments.cameras.zip(attachments.rotation)
                {
                    for camera in positioned_cameras {
                        let mut pose = camera.pose;
                        pose.eye = world.origin + world.linear * pose.eye;
                        if !pose.eye.iter().all(|value| value.is_finite()) {
                            continue;
                        }
                        pose.rotation = rotation * pose.rotation;
                        pose.rotation.renormalize();
                        pose.lod_bias = self.camera_lod_bias;
                        pose.layers = self.layers;
                        let entry = CameraEntry {
                            row: self.row,
                            imported_node: Some(camera.source_node),
                            pose,
                        };
                        let selector = named.then(|| {
                            Arc::<str>::from(format!("{}/#{}", self.id, camera.source_node))
                        });
                        cameras.first.get_or_insert_with(|| AutomaticCamera {
                            entry,
                            name: selector.clone(),
                        });
                        if let Some(selector) = selector {
                            let keys = std::iter::once(selector).chain(
                                camera
                                    .name
                                    .map(|name| Arc::<str>::from(format!("{}/{name}", self.id))),
                            );
                            for key in keys {
                                cameras
                                    .named
                                    .entry(key)
                                    .and_modify(|old| *old = None)
                                    .or_insert(Some(entry));
                            }
                        }
                    }
                }
                let Some(objects) = objects else {
                    return;
                };
                for placement in &sampled.placements {
                    if objects.len() == MAX_NODES {
                        break;
                    }
                    if let Some(mut placed) =
                        placed_mesh(&rig, placement, world, |mesh, transform| {
                            let blend = instance_blending
                                || self.instance_has_transparency && placement.source.1.is_some();
                            let mesh = styled_mesh(
                                &mut cache.styles,
                                mesh,
                                self.appearance.as_ref(),
                                blend,
                            );
                            object(self.id.clone(), mesh, transform)
                        })
                    {
                        if let ((node, Some(ordinal)), Some(anchor)) =
                            (placement.source, placement.instance_anchor)
                        {
                            placed.instance_order = Some(InstanceOrder {
                                group: [self.row, node],
                                ordinal,
                                group_origin: (world.origin + world.linear * anchor).into(),
                                origin: placed.transform_rows().map(|row| row[3]),
                                depth_sorting: self.instance_depth_sorting,
                            });
                            placed.instance_shadow_bounds.clone_from(&shadow_bounds);
                        }
                        objects.push(placed);
                    }
                    if objects.len() == MAX_NODES {
                        break;
                    }
                }
            }
        }
    }
}

fn placed_mesh(
    rig: &AnimatedMesh,
    placement: &MeshPlacement,
    world: SceneTransform,
    make_object: impl FnOnce(Mesh3D, SceneTransform) -> SceneObject,
) -> Option<SceneObject> {
    // Uninstanced glTF skins use scene-space joints. The local placement
    // of the skinned mesh is identity, so the actor already has its inverse.
    let transform = if placement.skin.is_some() && placement.transform == Matrix4::identity() {
        world.checked()?
    } else {
        world.mesh_node(&placement.transform)?
    };
    let mesh = rig.meshes().get(placement.mesh)?.clone();
    let mut object = make_object(mesh, transform);
    object.imported_placement = Some(placement.source);
    if let Some(tint) = placement.tint {
        object.color = multiply_instance_tint(object.color, tint);
    }
    object.instance_data = object.instance_data.or(placement.instance_data);
    if let Some(weights) = &placement.morph {
        object = object.with_morph(weights.clone())?;
    }
    if placement.skin.is_some() {
        object = object.with_placement_skin(placement)?;
    }
    Some(object)
}

pub(crate) fn multiply_instance_tint(color: Color, tint: [f32; 4]) -> Color {
    if tint == [1.0; 4] {
        return color;
    }
    let linear = crate::scene3d::lighting::linear_color(color);
    let mut rgba = color.0.to_be_bytes();
    for channel in 0..3 {
        let value = linear[channel] * tint[channel];
        let encoded = if value <= 0.0031308 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        rgba[channel] = (encoded * 255.0).round() as u8;
    }
    rgba[3] = (f32::from(rgba[3]) * tint[3]).round() as u8;
    Color(u32::from_be_bytes(rgba))
}

pub(crate) fn rest_mesh_bounds(asset: &MeshAsset) -> crate::Bounds3D {
    match asset {
        MeshAsset::Lods(lods) => rest_mesh_bounds(lods.primary()),
        MeshAsset::Variants(variants) => rest_mesh_bounds(variants.primary()),
        MeshAsset::Static(mesh) => {
            let (min, max) = mesh.bounds();
            crate::Bounds3D::from_spatial(Some(Bounds3D { min, max }))
        }
        MeshAsset::Animated(rig) => *rig.rest_bounds.get_or_init(|| {
            crate::Bounds3D::from_spatial(
                rest_mesh_objects(asset)
                    .iter()
                    .map(SceneObject::world_bounds)
                    .filter(|bounds| bounds.is_finite())
                    .reduce(Bounds3D::union),
            )
        }),
    }
}

/// Primary geometry in the authored glTF rest pose, using the same node and
/// deformation transforms as a model drawn without an animation clip.
pub(crate) fn rest_mesh_objects(asset: &MeshAsset) -> Vec<SceneObject> {
    let identity = SceneTransform::identity();
    let object = |mesh, transform| {
        SceneObject::from_transform(String::new(), mesh, transform, Color(0xffffffff))
    };
    match asset {
        MeshAsset::Lods(lods) => rest_mesh_objects(lods.primary()),
        MeshAsset::Variants(variants) => rest_mesh_objects(variants.primary()),
        MeshAsset::Static(mesh) => vec![object(mesh.clone(), identity)],
        MeshAsset::Animated(rig) => rig
            .sample(
                &MeshAnimationBlend::default(),
                MeshSampleOptions {
                    renderables: true,
                    retain_pose: false,
                    pose: None,
                    overrides: &[],
                    lights: None,
                    cameras: None,
                    instance_space: None,
                    instance_range: InstanceRange::default(),
                    light_overrides: None,
                    camera_overrides: None,
                },
            )
            .placements
            .into_iter()
            .filter_map(|placement| placed_mesh(rig, &placement, identity, object))
            .collect(),
    }
}
