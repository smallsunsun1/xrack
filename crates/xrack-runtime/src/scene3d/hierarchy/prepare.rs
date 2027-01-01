//! Assemble scene geometry, cameras, lights, physics, and attachments in hierarchy order.

use super::*;

pub(crate) fn prepare_model<T: Clone>(
    model: &VecModel<T>,
    project: impl Fn(T) -> Option<SceneNode>,
    renderables: bool,
    (observe_rows, preparation): (bool, ScenePreparation),
) -> Arc<SceneModel> {
    prepare_cached_model(
        None,
        model,
        project,
        renderables,
        (observe_rows, preparation),
    )
}

pub(in crate::scene3d) fn prepare_cached_model<T: Clone>(
    rows: Option<&crate::scene3d::projection::ProjectedRows>,
    model: &VecModel<T>,
    project: impl Fn(T) -> Option<SceneNode>,
    renderables: bool,
    (observe_rows, preparation): (bool, ScenePreparation),
) -> Arc<SceneModel> {
    let persistent =
        rows.filter(|_| observe_rows && renderables && preparation != ScenePreparation::Fragment);
    if let Some(cache) = persistent {
        let mut hierarchy = cache.hierarchy.take();
        let result = hierarchy.patch(model.structure_stamp_untracked(), |index, key| {
            cache.project(key, || project(model.row(index)?))
        });
        cache.hierarchy.replace(hierarchy);
        if let Some(scene) = result {
            return scene;
        }
    }
    let project_row = |index: usize, row: T| {
        let mut node = project(row)?;
        node.row = index as u32;
        Some(node)
    };
    let (source_rows, nodes): (_, Vec<_>) = if observe_rows {
        // A live model can change through another handle after this read.
        let count = model.len().min(MAX_NODES);
        let nodes = (0..count)
            .filter_map(|index| {
                let Some(cache) = rows else {
                    return project_row(index, model.row(index)?);
                };
                let key = model.row_key_untracked(index)?;
                let mut node = cache.project(key, || project(model.row(index)?))?;
                node.row = index as u32;
                Some(node)
            })
            .collect();
        (count, nodes)
    } else {
        let (_, rows) = model.inspect_rows(0, MAX_NODES, T::clone);
        let count = rows.len();
        let nodes = rows
            .into_iter()
            .enumerate()
            .filter_map(|(index, row)| project_row(index, row))
            .collect();
        (count, nodes)
    };
    let mut scene = if preparation == ScenePreparation::Fragment {
        SceneModel {
            source_rows: source_rows as u32,
            fragment: Some(nodes.into()),
            ..SceneModel::default()
        }
    } else {
        let mut meshes = SceneMeshCache::default();
        let placement_source = (preparation == ScenePreparation::Mountable)
            .then(|| Box::new(PlacementSource::authored(nodes.clone().into())));
        let mut scene = prepare_scene_with_physics(
            nodes,
            source_rows as u32,
            renderables,
            &mut meshes,
            BranchAppearance::default(),
        );
        scene.placement_source = placement_source;
        scene
    };
    // Inline prepared scenes can be reconstructed on each read. Their temporary
    // model row keys would invalidate otherwise identical composed scenes.
    if renderables && (observe_rows || preparation == ScenePreparation::Fragment) {
        scene.row_keys = (0..source_rows)
            .map(|row| model.row_key_untracked(row))
            .collect();
    }
    let scene = Arc::new(scene);
    if let Some(cache) = persistent {
        cache.remember(&scene);
    }
    scene
}

#[cfg(test)]
pub(in crate::scene3d) fn prepare_spatial_nodes(
    nodes: Vec<SceneNode>,
    declarations: Option<Arc<PhysicsDeclarations>>,
) -> Arc<SceneModel> {
    project_spatial_nodes(nodes, declarations, None)
}

pub(in crate::scene3d) fn project_spatial_nodes(
    mut nodes: Vec<SceneNode>,
    declarations: Option<Arc<PhysicsDeclarations>>,
    history: Option<&SpatialSamples>,
) -> Arc<SceneModel> {
    for (row, node) in nodes.iter_mut().enumerate() {
        node.row = row as u32;
    }
    let count = nodes.len() as u32;
    let keys = nodes.iter().map(|node| node.spatial_row_key).collect();
    let source = PlacementSource::authored(nodes.clone().into());
    let source = PlacementSource {
        physics: declarations,
        ..source
    };
    let mut cache = SceneMeshCache::default();
    if let Some(history) = history {
        cache.previous = history.0.take();
        cache.history = history.1.take();
    }
    let mut scene =
        prepare_scene_with_physics(nodes, count, true, &mut cache, BranchAppearance::default());
    if let Some(history) = history {
        // A single imported model can contain many internal instances.
        // Bound retention separately from the per-traversal entry limit.
        let mut remaining = 4096usize;
        cache.samples.retain(|_, (_, sample)| {
            if let Some(left) = remaining.checked_sub(sample.placements.len()) {
                remaining = left;
                true
            } else {
                false
            }
        });
        cache.history.rotate(cache.previous, &cache.samples);
        history.1.replace(cache.history);
        history.0.replace(cache.samples);
    }
    scene.placement_source = Some(Box::new(source));
    scene.row_keys = keys;
    Arc::new(scene)
}

pub(super) fn prepare_scene_with_physics(
    nodes: Vec<SceneNode>,
    source_rows: u32,
    renderables: bool,
    cache: &mut SceneMeshCache,
    appearance: BranchAppearance,
) -> SceneModel {
    let bindings: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| node.physics.as_ref().map(|_| index))
        .collect();
    let original = (!bindings.is_empty()).then(|| nodes.clone());
    let mut scene = prepare_nodes(nodes, source_rows, renderables, cache, appearance);
    if let Some(nodes) = original {
        scene.physics = Some(Box::new(PhysicsScene {
            nodes,
            bindings,
            cache: Mutex::new(PhysicsSceneCache {
                meshes: std::mem::take(cache),
                projection: None,
            }),
        }));
    }
    scene
}

pub(super) fn prepare_nodes(
    mut nodes: Vec<SceneNode>,
    source_rows: u32,
    renderables: bool,
    cache: &mut SceneMeshCache,
    appearance: BranchAppearance,
) -> SceneModel {
    cache.samples.clear();
    let mut alternatives: HashMap<String, Vec<LodLevel>> = HashMap::new();
    let mut has_authored_skin = false;
    let mut has_subtree_lods = false;
    nodes.retain_mut(|node| {
        if node.lod_of.is_empty() {
            has_authored_skin |= node.authored_skin.is_some();
            has_subtree_lods |= renderables && node.lod_switch;
            return true;
        }
        let threshold = if node.lod_min_distance.is_finite() && node.lod_min_distance > 0.0 {
            Some(LodThreshold::Distance(node.lod_min_distance))
        } else if node.lod_max_size.is_finite() && node.lod_max_size > 0.0 {
            Some(LodThreshold::Projected(node.lod_max_size))
        } else {
            None
        };
        if renderables
            && node.visible
            && let Some(threshold) = threshold
            && let Some(mesh) = node.mesh.take()
        {
            alternatives
                .entry(std::mem::take(&mut node.lod_of))
                .or_default()
                .push(LodLevel {
                    threshold,
                    mesh,
                    posed: OnceLock::new(),
                });
        }
        false
    });
    let scope_span = nodes.len() as u16;
    let has_instance_roots = nodes.iter().any(|node| !node.instance_root.is_empty());
    let has_sockets = nodes.iter().any(|node| node.parent_node.is_some());
    let prototypes = if renderables || has_instance_roots || has_sockets {
        resolve_prototypes(&mut nodes, renderables)
    } else {
        Vec::new()
    };
    let track_cameras = nodes.iter().any(|node| node.camera.is_some());
    let track_imported = renderables
        && nodes.iter().any(|node| {
            node.mounts_asset_attachments() && node.mesh.as_ref().is_some_and(MeshAsset::has_lights)
        });
    let track_imported_cameras = nodes.iter().any(|node| {
        node.mounts_asset_attachments() && node.mesh.as_ref().is_some_and(MeshAsset::has_cameras)
    });
    let mut imported_cameras = ImportedCameras::default();
    let mut imported_lights = None;
    let mut collision_rows = Vec::new();
    let mut hidden_collider_budget = MAX_NODES;
    if !track_cameras
        && !track_imported_cameras
        && nodes.iter().all(|row| {
            row.id.is_empty()
                && row.parent.is_empty()
                && row.parent_node.is_none()
                && row.instance_root.is_empty()
                && row.authored_skin.is_none()
                && !matches!(row.mesh, Some(MeshAsset::Lods(_)))
        })
    {
        let mut objects = Vec::new();
        if renderables {
            for mut node in nodes.into_iter().filter(|node| node.visible) {
                let world = WorldPose::root(&node, track_imported, appearance);
                collision_rows.extend(node.collision_row(
                    MeshMount::at(world.transform),
                    cache,
                    &mut hidden_collider_budget,
                ));
                node.append_scene(
                    (world, Some(MeshMount::at(world.transform))),
                    Some(&mut objects),
                    Some((&mut imported_lights, MAX_SCENE_LIGHTS)),
                    None,
                    None,
                    (cache, None),
                );
            }
        }
        return SceneModel {
            geometry: ModelGeometry::Prepared(SceneGeometry::new(objects, 0)),
            scene_particle_surfaces: Default::default(),
            collision_rows,
            collision_geometry: OnceLock::new(),
            cameras: BTreeMap::new(),
            first_camera: None,
            imported_lights: imported_lights.map(Arc::from),
            frames: HashMap::new(),
            spatial_panels: Box::default(),
            model_bounds_targets: None,
            lod_groups: Vec::new(),
            subtree_lods: None,
            lod_selection: SceneLodSelection::Primary,
            physics: None,
            loaded_physics: None,
            spatial_particles: None,
            spatial_lights: None,
            spatial_reflections: None,
            spatial_fog: None,
            decals: None,
            spatial_sections: None,
            source_rows,
            row_keys: Default::default(),
            node_namespace: Default::default(),
            fragment: None,
            placement_source: None,
            scope_span,
        };
    }
    let ids = node_indices(&nodes);
    let has_constraints = nodes
        .iter()
        .any(|node| node.aim.is_some() || node.follow.is_some());
    let needs_tree = has_sockets
        || has_constraints
        || has_subtree_lods
        || nodes.iter().any(|node| !node.transform_parent().is_empty());
    let parents: Vec<_> = if needs_tree {
        nodes
            .iter()
            .map(|node| {
                if node.parent_node.is_some() && node.parent.is_empty() {
                    Parent::Invalid
                } else {
                    scene_reference(node.transform_parent(), &ids)
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let sockets = if has_sockets {
        resolve_sockets(&nodes, &parents, &prototypes, cache)
    } else {
        HashMap::new()
    };
    let track_rotation = track_cameras || track_imported || track_imported_cameras;
    let (subtrees, mut poses) = if needs_tree {
        (
            light_subtrees(&parents),
            world_poses(
                &nodes,
                &parents,
                &sockets,
                track_rotation,
                renderables,
                appearance,
            ),
        )
    } else {
        // Each root occupies a single slot in row order. Named roots still
        // produce frames for picking, references and scoped lights.
        let poses = nodes
            .iter()
            .map(|node| {
                Pose::Ready(WorldPose::root(
                    node,
                    track_rotation && needs_scene_rotation(node, renderables),
                    appearance,
                ))
            })
            .collect();
        (Vec::new(), poses)
    };
    let subtree = |index: usize| {
        subtrees
            .get(index)
            .copied()
            .unwrap_or([(index + 1) as u16; 2])
    };
    let mut paths = if has_constraints {
        aim::resolve(&nodes, &parents, &sockets, &ids, &mut poses)
    } else {
        HashMap::new()
    };
    let mut subtree_lods = if has_subtree_lods {
        SubtreeLods::prepare(&nodes, &parents, &poses, &subtrees)
    } else {
        None
    };
    // Filter light candidates by the selected branch before using viewport slots.
    let light_limit = if subtree_lods.is_some() {
        MAX_NODES * MAX_SCENE_LIGHTS
    } else {
        MAX_SCENE_LIGHTS
    };
    let named_camera_owners = if track_imported_cameras {
        nodes
            .iter()
            .enumerate()
            .map(|(index, node)| ids.get(node.id.as_str()).copied().flatten() == Some(index))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let spatial_panels = nodes
        .iter()
        .filter(|node| node.inspection_kind == Some("Item2D"))
        .filter_map(|node| {
            Some((
                node.row,
                MountedItemId::from_spatial_row(node.spatial_row_key?)?,
            ))
        })
        .collect();
    let decals: Vec<_> = nodes
        .iter()
        .zip(&poses)
        .enumerate()
        .filter_map(|(index, (node, pose))| {
            let Pose::Ready(world) = pose else {
                return None;
            };
            let decal = node.decal.as_deref().filter(|_| world.visible)?;
            let target = decal.target.as_ref();
            let sibling = node
                .id
                .rsplit_once('/')
                .filter(|_| !target.contains('/'))
                .map(|(scope, _)| format!("{scope}/{target}"));
            let lookup = sibling
                .as_deref()
                .filter(|name| ids.contains_key(name))
                .unwrap_or(target);
            let receiver = ids
                .get(lookup)
                .copied()
                .flatten()
                .map(|index| nodes[index].row);
            Some(crate::scene3d::decal::PlacedDecal {
                decal: decal.clone(),
                receiver,
                rank: subtree(index)[0],
                transform: world.transform,
                color: node.color,
                opacity: world.opacity.level(),
                layers: node.layers,
                material: node.appearance.clone(),
            })
        })
        .collect();
    let named_frames = ids.iter().filter_map(|(&id, index)| {
        let index = (*index)?;
        let Pose::Ready(world) = poses[index] else {
            return None;
        };
        let node = &nodes[index];
        let aimed_rotation = world.rotation.filter(|_| world.aimed);
        Some((
            id.to_owned(),
            NodeFrame {
                row: node.row,
                origin: world.transform.origin,
                opacity: world.opacity,
                geometry_status: node.geometry_status,
                inspection_parent: match parents.get(index).copied() {
                    Some(Parent::Node(parent)) => nodes.get(parent).map(|node| node.row),
                    _ => None,
                },
                inspection_kind: node.inspection_kind.unwrap_or_else(|| {
                    if node.mesh.is_some() {
                        "Model3D"
                    } else if node.camera.is_some() {
                        "Camera3D"
                    } else {
                        "Node3D"
                    }
                }),
                inspection: node.inspection.clone(),
                reflection_clip_bias: node.reflection_clip_bias,
                path: node.path.as_deref().map(|path| {
                    Box::new(crate::scene3d::path::PathFrame::new(
                        path.clone(),
                        world.transform,
                        paths.remove(&index),
                    ))
                }),
                linear: world.transform.linear,
                inverse: world.transform.inverse,
                rotation: aimed_rotation.map_or_else(
                    || {
                        sockets
                            .get(&index)
                            .copied()
                            .flatten()
                            .filter(|_| !node.world_locked)
                            .map_or(node.rotation, |socket| {
                                socket.rotation.to_rotation_matrix() * node.rotation
                            })
                    },
                    |rotation| rotation.to_rotation_matrix(),
                ),
                rotation_parent: if node.world_locked || world.aimed {
                    String::new()
                } else {
                    node.transform_parent().to_owned()
                },
                pivot: node.pivot,
                quaternion_rotation: node.quaternion_rotation,
                translation_editable: !node.world_locked
                    && !world.aimed
                    && node.physics.is_none()
                    && node.parent_node.is_none(),
                visible: world.visible,
                subtree: subtree(index),
                asset: None,
            },
        ))
    });
    let mut frames = HashMap::with_capacity(ids.len());
    frames.extend(named_frames);
    let mut first_authored = None;
    let mut cameras = if track_cameras {
        nodes
            .iter()
            .zip(&poses)
            .enumerate()
            .filter_map(|(index, (node, pose))| {
                let Pose::Ready(world) = pose else {
                    return None;
                };
                if !world.visible {
                    return None;
                }
                let named = ids.get(node.id.as_str()).copied().flatten() == Some(index);
                let candidate = first_authored.is_none() && !node.instance_template;
                if !named && !candidate {
                    return None;
                }
                let settings = node.camera?;
                let mut rotation = world.rotation?;
                rotation.renormalize();
                let mut camera = CameraNode {
                    eye: world.transform.origin,
                    rotation,
                    settings,
                    lod_bias: node.camera_lod_bias,
                    layers: node.layers,
                };
                let target = frames
                    .get(&node.look_at)
                    .filter(|frame| frame.visible)
                    .map(|frame| {
                        let [x, y, z] = <[f32; 3]>::from(frame.origin).map(f64::from);
                        Point3D::new(x, y, z)
                    })
                    .or(node.look_at_point);
                if let Some(target) = target {
                    camera.aim_at(target, node.camera_up);
                }
                let entry = CameraEntry {
                    row: node.row,
                    imported_node: None,
                    pose: camera,
                };
                let name = named.then(|| Arc::<str>::from(node.id.as_str()));
                if candidate {
                    first_authored = Some(AutomaticCamera {
                        entry,
                        name: name.clone(),
                    });
                }
                name.map(|name| (name, entry))
            })
            .collect()
    } else {
        BTreeMap::new()
    };
    let by_index: HashMap<_, _> = alternatives
        .into_iter()
        .filter_map(|(id, levels)| Some((ids.get(&*id).copied().flatten()?, levels)))
        .collect();
    let instance_roots: Vec<_> = if has_instance_roots && renderables {
        nodes
            .iter()
            .map(|node| scene_reference(&node.instance_root, &ids))
            .collect()
    } else {
        Vec::new()
    };
    let mut authored_skins: HashMap<_, _> = if renderables && has_authored_skin {
        nodes
            .iter()
            .zip(&poses)
            .enumerate()
            .filter_map(|(index, (node, pose))| {
                let (Some(AuthoredSkin::Joints(bindings)), Pose::Ready(world)) =
                    (&node.authored_skin, pose)
                else {
                    return None;
                };
                if !world.visible {
                    return None;
                }
                let root = instance_roots.get(index).copied().unwrap_or(Parent::Root);
                let prototype = prototypes.get(index).copied().flatten();
                let mount = MeshMount::resolve(world.transform, root, prototype, &poses)?;
                let palette = authored_palette(bindings, mount.world, &ids, &poses)?;
                skin_compatible(node.mesh.as_ref()?, palette.len())
                    .then_some((index, (mount, palette)))
            })
            .collect()
    } else {
        HashMap::new()
    };
    // Automatic rigid levels share one validated placement stream. Only
    // these homogeneous batches can preserve physical offsets lazily.
    let automatic_tables = nodes
        .iter()
        .any(|n| matches!(n.mesh, Some(MeshAsset::Lods(_))));
    let mut deferred = (renderables
        && !nodes.is_empty()
        && !has_subtree_lods
        && !has_sockets
        && !has_constraints
        && !has_authored_skin
        && by_index.is_empty()
        && nodes.iter().all(|node| {
            node.placements
                .as_ref()
                .is_some_and(|table| table.len() >= 128)
                && matches!(match &node.mesh{
                    Some(MeshAsset::Lods(levels)) if node.instancing_lod_factor.is_none() && node.lod_bias>0.=>Some(levels.primary()),
                    other=>other.as_ref(),
                }, Some(MeshAsset::Static(mesh)) if mesh.influences().is_none() && mesh.morph_geometry().is_none())
                && node.model_blend.is_none()
                && node.physics.is_none()
                && node.collision_shapes.is_none()
                && node.instance_of.is_empty()
                && node.instance_root.is_empty()
                && !node.instance_template
                && node.visible
                && node.opacity > 0.
                && node.decal.is_none()
        }))
    .then(Vec::new);
    // Preserve primary row order, including each replacement's position in it.
    let mut objects = Vec::new();
    let mut lod_groups = Vec::new();
    let mut table_rows = 0usize;
    if renderables || track_imported_cameras {
        for (index, (mut node, pose)) in nodes.into_iter().zip(poses.iter().copied()).enumerate() {
            if let Pose::Ready(world) = pose
                && world.visible
            {
                node.lighting_index = subtree(index)[0];
                node.opacity = world.opacity.level();
                if let Some(blend) = node
                    .model_blend
                    .as_mut()
                    .filter(|blend| blend.uses_scene_nodes())
                {
                    Arc::make_mut(blend).bind_scene_nodes(|name| {
                        if name.is_empty() {
                            return None;
                        }
                        if node.inspection_kind == Some("Model3D")
                            && !name.contains('/')
                            && let Some((parent, _)) = node.id.rsplit_once('/')
                        {
                            let sibling = format!("{parent}/{name}");
                            if let Some(frame) = frames.get(&sibling) {
                                return Some(frame.transform());
                            }
                        }
                        frames.get(name).map(NodeFrame::transform)
                    });
                }
                let prototype = prototypes.get(index).copied().flatten();
                let root = instance_roots.get(index).copied().unwrap_or(Parent::Root);
                let mount = if node.authored_skin.is_some() {
                    let Some((mount, palette)) = authored_skins.remove(&index) else {
                        continue;
                    };
                    node.authored_skin = Some(AuthoredSkin::Palette(palette));
                    Some(mount)
                } else {
                    MeshMount::resolve(world.transform, root, prototype, &poses)
                };
                // Stable triangle identities are part of the blend clock.
                let (levels, automatic) =
                    if renderables && mount.is_some() && node.model_blend.is_none() {
                        let primary = prototype.unwrap_or(index);
                        by_index.get(&primary).map_or_else(
                            || (node.automatic_levels(), true),
                            |levels| {
                                let levels = levels
                                    .iter()
                                    .filter(|level| {
                                        if let Some(AuthoredSkin::Palette(palette)) =
                                            &node.authored_skin
                                        {
                                            skin_compatible(&level.mesh, palette.len())
                                        } else {
                                            true
                                        }
                                    })
                                    .map(|level| LodLevel {
                                        threshold: level.threshold,
                                        mesh: level.mesh.clone(),
                                        posed: OnceLock::new(),
                                    })
                                    .collect();
                                (levels, false)
                            },
                        )
                    } else {
                        (Vec::new(), false)
                    };
                if renderables
                    && let Some(mount) = mount
                    && subtree_lods
                        .as_ref()
                        .is_none_or(|lod| lod.primary_contains(node.lighting_index))
                {
                    collision_rows.extend(node.collision_row(
                        mount,
                        cache,
                        &mut hidden_collider_budget,
                    ));
                }
                let mut candidate = mount
                    .filter(|_| !levels.is_empty())
                    .map(|mount| (node.clone(), mount, levels, automatic));
                let mut start = objects.len();
                let before_batches = deferred.as_ref().map_or(0, Vec::len);
                let cameras = named_camera_owners
                    .get(index)
                    .map(|&named| (&mut imported_cameras, named));
                let node_frame = if node.node_catalog.is_some() {
                    frames.get_mut(&node.id).map(|frame| &mut frame.asset)
                } else {
                    None
                };
                node.append_scene(
                    (world, mount),
                    renderables.then_some(&mut objects),
                    renderables.then_some((&mut imported_lights, light_limit)),
                    cameras,
                    node_frame,
                    (cache, deferred.as_mut()),
                );
                let mut end = objects.len();
                if automatic_tables
                    && let Some(batches) = deferred.as_mut()
                    && batches.len() > before_batches
                {
                    let batch = &mut batches[before_batches];
                    let count = batch.table.len();
                    // If any offset is uncertain, restore the ordinary expansion
                    // in source order. Previously validated ranges remain valid.
                    let metrics = if table_rows + count <= MAX_NODES {
                        deferred_lod_bounds(batch)
                    } else {
                        None
                    };
                    let mut accepted = false;
                    if let Some((bounds, radius)) = metrics {
                        if let Some((source, mount, levels, true)) = candidate.as_mut() {
                            levels.sort_by(|a, b| {
                                a.threshold.cutoff(1.).total_cmp(&b.threshold.cutoff(1.))
                            });
                            levels.dedup_by(|a, b| a.threshold == b.threshold);
                            if let Some(radius) = rigid_table_levels(
                                &mut batch.template,
                                source,
                                levels,
                                true,
                                radius,
                                true,
                            ) {
                                lod_groups.push(LodGroup {
                                    range: table_rows..table_rows + count,
                                    source: source.clone(),
                                    mount: *mount,
                                    levels: std::mem::take(levels),
                                    instance_radius: Some(radius),
                                    fixed_level: None,
                                    morph_error_scale: 1.,
                                    bounds,
                                });
                                accepted = true;
                            }
                        } else if candidate.is_none() {
                            accepted = true;
                        }
                    }
                    if accepted {
                        table_rows += count;
                        continue;
                    }
                    for (index, packet) in deferred.take().into_iter().flatten().enumerate() {
                        if index == before_batches {
                            start = objects.len();
                        }
                        SceneNode::expand_table(packet, &mut objects);
                    }
                    end = objects.len();
                }
                if let Some((mut source, mount, mut levels, automatic)) = candidate
                    && start < end
                {
                    if levels
                        .iter()
                        .any(|level| matches!(level.threshold, LodThreshold::Distance(_)))
                    {
                        levels.retain(|level| matches!(level.threshold, LodThreshold::Distance(_)));
                    }
                    levels.sort_by(|a, b| {
                        a.threshold.cutoff(1.0).total_cmp(&b.threshold.cutoff(1.0))
                    });
                    levels.dedup_by(|a, b| a.threshold == b.threshold);
                    // Keep only the selected level in the render key. Equivalent factors
                    // leave the posed geometry and cached viewport eligible for reuse.
                    let factor = source.instancing_lod_factor.take();
                    let fixed_level = if source.lod_bias == 0.0 {
                        Some(0)
                    } else {
                        factor.map(|factor| {
                            let step = (factor * levels.len() as f64).round() as usize;
                            // Levels are stored from coarsest to finest, preceded by the primary.
                            if step == 0 {
                                0
                            } else {
                                levels.len() + 1 - step
                            }
                        })
                    };
                    let morph_error_scale = if automatic && fixed_level.is_none() {
                        objects[start..end]
                            .iter()
                            .filter_map(SceneObject::morph_weights)
                            .flat_map(|weights| weights.iter().copied())
                            .map(|weight| f64::from(weight.abs()))
                            .fold(1.0, f64::max)
                    } else {
                        1.0
                    };
                    // The union and maximum per-copy size use the same posed box.
                    let mut radius = 0.0_f64;
                    let rigid_candidate = automatic && source.placements.is_some();
                    let mut bounds = objects[start].world_bounds();
                    if rigid_candidate {
                        radius = LodProjection::Orthographic(1.).size(bounds);
                    }
                    for object in &objects[start + 1..end] {
                        let next = object.world_bounds();
                        bounds = bounds.union(next);
                        if rigid_candidate {
                            radius = radius.max(LodProjection::Orthographic(1.).size(next));
                        }
                    }
                    let instance_radius = rigid_candidate
                        .then(|| {
                            rigid_table_levels(
                                &mut objects[start..end],
                                &source,
                                &levels,
                                fixed_level.is_none(),
                                radius,
                                false,
                            )
                        })
                        .flatten();
                    lod_groups.push(LodGroup {
                        instance_radius,
                        range: start..end,
                        source,
                        mount,
                        levels,
                        fixed_level,
                        morph_error_scale,
                        bounds,
                    });
                }
            }
        }
    }
    let mut first_camera = match (first_authored, imported_cameras.first) {
        (Some(authored), Some(imported)) => Some(if authored.entry.row <= imported.entry.row {
            authored
        } else {
            imported
        }),
        (authored, imported) => authored.or(imported),
    };
    for (id, camera) in imported_cameras.named {
        if let Some(camera) = camera {
            cameras.entry(id).or_insert(camera);
        }
    }
    if let Some(lods) = &mut subtree_lods {
        lods.resolve_local_cameras(&cameras);
    }
    if let Some(camera) = &mut first_camera
        && let Some(name) = &camera.name
        && cameras.get(name) != Some(&camera.entry)
    {
        camera.name = None;
    }
    SceneModel {
        geometry: match deferred {
            Some(batches) => ModelGeometry::Tables(TableScene {
                projected: OnceLock::new(),
                batches,
                expanded: OnceLock::new(),
            }),
            None => ModelGeometry::Prepared(SceneGeometry::new(objects, 0)),
        },
        scene_particle_surfaces: Default::default(),
        collision_rows,
        collision_geometry: OnceLock::new(),
        cameras,
        first_camera,
        imported_lights: imported_lights.map(Arc::from),
        frames,
        spatial_panels,
        model_bounds_targets: None,
        lod_selection: SceneLodSelection::for_groups(&lod_groups, subtree_lods.is_some()),
        lod_groups,
        subtree_lods,
        physics: None,
        loaded_physics: None,
        spatial_particles: None,
        spatial_lights: None,
        spatial_reflections: None,
        spatial_fog: None,
        decals: (!decals.is_empty()).then(|| decals.into()),
        spatial_sections: None,
        source_rows,
        row_keys: Default::default(),
        node_namespace: Default::default(),
        fragment: None,
        placement_source: None,
        scope_span,
    }
}
