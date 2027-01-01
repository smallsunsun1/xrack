//! Resolve loader and attachment placement and merge scene fragments.

use super::*;

impl PlacementSource {
    pub(super) fn authored(nodes: Arc<[SceneNode]>) -> Self {
        Self {
            nodes,
            physics: None,
            transform: SceneTransform::identity(),
            rotation: Rotation3::identity(),
            appearance: BranchAppearance::default(),
            authored_keys: Vec::new(),
        }
    }
}

impl ScenePlacement {
    pub(super) fn new(transform: SceneTransform, rotation: Rotation3<f32>) -> Self {
        Self {
            transform,
            rotation,
            appearance: BranchAppearance::default(),
        }
    }

    pub(super) fn identity() -> Self {
        Self::new(SceneTransform::identity(), Rotation3::identity())
    }

    pub(super) fn then_child(
        self,
        transform: SceneTransform,
        rotation: Rotation3<f32>,
    ) -> Option<Self> {
        Some(Self {
            transform: self.transform.child(transform)?,
            rotation: self.rotation * rotation,
            ..self
        })
    }

    pub(super) fn at(scene: &SceneModel, frame: &NodeFrame) -> Self {
        Self {
            transform: frame.transform(),
            rotation: scene
                .node_rotation(frame)
                .cast::<f32>()
                .to_rotation_matrix(),
            appearance: BranchAppearance {
                opacity: frame.opacity,
                visible: frame.visible,
            },
        }
    }

    pub(super) fn between(before: LocatedFrame<'_>, after: LocatedFrame<'_>) -> Option<Self> {
        let (old_scene, old, _) = before;
        let (new_scene, new, _) = after;
        let before = old.transform();
        let after = new.transform();
        let old_rotation = old_scene.node_rotation(old);
        let new_rotation = new_scene.node_rotation(new);
        if before == after && old_rotation == new_rotation && old.opacity == new.opacity {
            return None;
        }
        Some(Self {
            transform: if before == after {
                SceneTransform::identity()
            } else {
                after.displacement_from(before)?
            },
            rotation: if old_rotation == new_rotation {
                Rotation3::identity()
            } else {
                (new_rotation * old_rotation.inverse())
                    .cast::<f32>()
                    .to_rotation_matrix()
            },
            appearance: BranchAppearance {
                opacity: new.opacity.difference_from(old.opacity),
                visible: true,
            },
        })
    }
}

impl Default for SceneLoaderTransform {
    fn default() -> Self {
        Self {
            position: Point3D::default(),
            orientation: Quaternion3D::IDENTITY,
            scale: Vector3D::new(1.0, 1.0, 1.0),
            pivot: Point3D::default(),
        }
    }
}

impl Default for SceneMountPlacement {
    fn default() -> Self {
        Self::from(SceneLoaderTransform::default())
    }
}

impl From<SceneLoaderTransform> for SceneMountPlacement {
    fn from(transform: SceneLoaderTransform) -> Self {
        Self {
            transform,
            opacity: 1.0,
            visible: true,
        }
    }
}

impl SceneMountPlacement {
    pub(super) fn resolve(self) -> Option<ScenePlacement> {
        let pose = self.transform;
        let (transform, rotation) = SceneTransform::local_with_rotation(
            pose.position.narrow()?,
            [
                pose.scale.x as f32,
                pose.scale.y as f32,
                pose.scale.z as f32,
            ],
            pose.pivot.narrow()?,
            pose.orientation.rotation_f32(),
        )?;
        Some(ScenePlacement {
            transform,
            rotation,
            appearance: BranchAppearance {
                opacity: WorldOpacity::local(local_scene_opacity(self.opacity)),
                visible: self.visible,
            },
        })
    }
}

impl SceneLoaderCache {
    pub fn project(
        &mut self,
        scene: &Arc<SceneModel>,
        mount: u64,
        placement: SceneMountPlacement,
    ) -> Arc<SceneModel> {
        let placement = placement.resolve();
        if self.source.as_ptr() == Arc::as_ptr(scene) {
            if let Some((old, projected)) = &self.placement
                && *old == placement
            {
                return projected.clone();
            }
        } else {
            self.source = Arc::downgrade(scene);
            self.meshes = SceneMeshCache::default();
        }
        let projected = placement
            .and_then(|placement| {
                let namespace: Arc<str> = format!("loader-{mount:x}").into();
                scene.place_loaded_scene(
                    (&namespace, &namespace, None),
                    placement,
                    &mut self.meshes,
                    Some(&mut self.physics_owners),
                )
            })
            .unwrap_or_default();
        if !self.physics_owners.is_empty() {
            let mut active = BTreeSet::new();
            projected.visit_loaded_physics(&mut |loaded| {
                active.insert(loaded.owner);
            });
            self.physics_owners
                .retain(|_, owner| active.contains(owner));
        }
        self.placement = Some((placement, projected.clone()));
        projected
    }
}

impl SceneAttachmentCache {
    pub(in crate::scene3d) const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub(in crate::scene3d) fn attach(
        &mut self,
        base: &Arc<SceneModel>,
        parent: &str,
        child: &Arc<SceneModel>,
        key: &str,
        active: bool,
    ) -> Arc<SceneModel> {
        if !active {
            return base.clone();
        }
        let Some(row) = base
            .named_row(parent)
            .and_then(|row| u32::try_from(row).ok())
        else {
            return base.clone();
        };
        self.attach_at_row(base, row, child, key, true)
    }

    pub(in crate::scene3d) fn attach_at_row(
        &mut self,
        base: &Arc<SceneModel>,
        row: u32,
        child: &Arc<SceneModel>,
        key: &str,
        authored: bool,
    ) -> Arc<SceneModel> {
        if key.is_empty() || key.len() > 256 || child.source_rows == 0 {
            return base.clone();
        }
        let Some((scene, frame, _)) = base.frame_at_row(row).filter(|(_, frame, _)| frame.visible)
        else {
            return base.clone();
        };
        let parent = base.node_reference(i64::from(row));
        let index = self.entries.iter().position(|entry| {
            entry.key.as_ref() == key
                && entry.authored == authored
                && entry.parent == parent
                && (!parent.is_empty()
                    || (entry.row == row && entry.base.as_ptr() == Arc::as_ptr(base)))
        });
        let mut entry = index
            .and_then(|index| self.entries.remove(index))
            .unwrap_or_else(|| SceneAttachment {
                key: key.into(),
                authored,
                parent,
                row,
                base: Weak::new(),
                child: Weak::new(),
                pose: None,
                placed: None,
                combined: None,
                meshes: SceneMeshCache::default(),
                physics_owners: BTreeMap::new(),
            });
        let source_changed = entry.child.as_ptr() != Arc::as_ptr(child);
        let pose = ScenePlacement::at(scene, frame);
        if source_changed || entry.pose != Some(pose) {
            if source_changed {
                entry.child = Arc::downgrade(child);
                entry.meshes = SceneMeshCache::default();
            }
            entry.pose = Some(pose);
            let namespace = scene_placement_namespace(&entry.key);
            entry.placed = child.place_loaded_scene(
                (&namespace, &namespace, authored.then_some(&namespace)),
                pose,
                &mut entry.meshes,
                Some(&mut entry.physics_owners),
            );
            {
                let mut active = BTreeSet::new();
                if let Some(placed) = &entry.placed {
                    placed.visit_loaded_physics(&mut |loaded| {
                        active.insert(loaded.owner);
                    });
                }
                entry
                    .physics_owners
                    .retain(|_, owner| active.contains(owner));
            }
            entry.combined = None;
        }
        if entry.base.as_ptr() != Arc::as_ptr(base) || entry.row != row || entry.combined.is_none()
        {
            entry.row = row;
            entry.base = Arc::downgrade(base);
            entry.combined = entry.placed.as_ref().map(|placed| {
                SceneModel::from_parts_with_parents([
                    (base.clone(), None),
                    (placed.clone(), Some(row)),
                ])
            });
        }
        let result = entry.combined.clone().unwrap_or_else(|| base.clone());
        self.entries.push_front(entry);
        // A published scene keeps its placement and solver owners. Bound the
        // history of idle results separately from currently used attachments.
        let mut idle = 0;
        self.entries.retain(|entry| {
            if entry
                .combined
                .as_ref()
                .is_some_and(|scene| Arc::strong_count(scene) > 1)
            {
                true
            } else {
                idle += 1;
                idle <= 6
            }
        });
        result
    }
}

impl SceneModel {
    /// Instantiate a reusable scene in world space. An inactive mount is empty.
    pub fn mount_fragment(
        &self,
        key: &str,
        position: Point3D,
        orientation: Quaternion3D,
        scale: Vector3D,
        active: bool,
    ) -> Arc<Self> {
        let result = (|| {
            if !active {
                return None;
            }
            let (transform, rotation) = SceneTransform::local_with_rotation(
                position.narrow()?,
                [scale.x as f32, scale.y as f32, scale.z as f32],
                [0.0; 3],
                orientation.rotation_f32(),
            )?;
            self.place_fragment(
                key,
                true,
                ScenePlacement::new(transform, rotation),
                &mut SceneMeshCache::default(),
            )
        })();
        result.unwrap_or_default()
    }

    pub(super) fn place_loaded_scene(
        self: &Arc<Self>,
        (part_path, namespace, authored_key): (&str, &Arc<str>, Option<&Arc<str>>),
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
        owners: Option<&mut BTreeMap<LoadedPhysicsKey, MountedItemId>>,
    ) -> Option<Arc<Self>> {
        if let Some(composition) = self.composition() {
            return composition.place_loaded_parts(
                (part_path, namespace, authored_key),
                placement,
                cache,
                owners,
            );
        }
        if let Some(mut source) = self.authored_placement() {
            source.authored_keys.extend(authored_key.cloned());
            let placed_namespace = self.nested_namespace(namespace);
            let owner = source
                .physics
                .as_ref()
                .zip(owners)
                .map(|(physics, owners)| {
                    let origin = self
                        .loaded_physics
                        .as_ref()
                        .map(|loaded| loaded.owner)
                        .or(physics.source_item());
                    let scope = if let Some(origin) = origin {
                        LoadedPhysicsKey::Item(placed_namespace.clone(), origin)
                    } else if let Some(key) = self.row_keys.iter().flatten().copied().min() {
                        LoadedPhysicsKey::SourceRow(placed_namespace.clone(), key)
                    } else {
                        LoadedPhysicsKey::ScenePart(part_path.to_owned())
                    };
                    *owners.entry(scope).or_insert_with(MountedItemId::allocate)
                });
            self.place_authored(
                source,
                (&placed_namespace, Some(namespace)),
                placement,
                cache,
                owner,
            )
        } else {
            (placement.transform == SceneTransform::identity()
                && placement.appearance == BranchAppearance::default())
            .then(|| self.clone())
        }
    }

    // Apply a resolved parent-pose change to an already placed attachment.
    // Its namespace and registered physics owners still describe the same mount.
    pub(super) fn relocate_attachment(
        &self,
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<Self>> {
        if let Some(composition) = self.composition() {
            return composition.relocate_attachments(placement, cache);
        }
        let source = self.placement_source.as_deref()?.clone();
        let mut placed = self.place_authored(
            source,
            (&self.node_namespace, None),
            placement,
            cache,
            self.loaded_physics.as_ref().map(|physics| physics.owner),
        )?;
        Arc::get_mut(&mut placed)?
            .spatial_reflections
            .clone_from(&self.spatial_reflections);
        Some(placed)
    }

    /// Mount a fragment in the local frame of a named node in this scene.
    pub fn attach_fragment(
        self: &Arc<Self>,
        parent: &str,
        fragment: &Self,
        key: &str,
        active: bool,
    ) -> Arc<Self> {
        if active
            && let Some((scene, frame, _)) = self.find_frame(parent)
            && frame.visible
            && let Some(mounted) = fragment.place_fragment(
                key,
                true,
                ScenePlacement::at(scene, frame),
                &mut SceneMeshCache::default(),
            )
        {
            Self::combine(self, &mounted)
        } else {
            self.clone()
        }
    }

    /// Duplicate the whole authored subtree with a separate identity namespace
    /// for each supplied key. Placement data affects the subtree root pose.
    pub fn repeat_fragment(
        &self,
        keys: &[String],
        placements: &crate::InstanceTable3D,
    ) -> Arc<Self> {
        if self.source_rows == 0 || !self.has_authored_placement() {
            return Arc::default();
        }
        let limit = MAX_NODES / self.source_rows as usize;
        let mut counts = HashMap::new();
        for key in keys.iter().take(placements.len()).take(MAX_NODES) {
            *counts.entry(key.as_str()).or_insert(0usize) += 1;
        }
        let mut cache = SceneMeshCache::default();
        let models = keys
            .iter()
            .take(placements.len())
            .take(MAX_NODES)
            .enumerate()
            .filter_map(|(index, key)| {
                if counts.get(key.as_str()) != Some(&1) {
                    return None;
                }
                let transform = placements.transform(index)?;
                let rotation = Rotation3::from_matrix_eps(
                    &transform.linear,
                    1.0e-5,
                    24,
                    Rotation3::identity(),
                );
                self.place_fragment(
                    key,
                    true,
                    ScenePlacement::new(transform, rotation),
                    &mut cache,
                )
            })
            .take(limit);
        Self::from_parts(models)
    }

    pub(super) fn place_fragment(
        &self,
        key: &str,
        authored: bool,
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<Self>> {
        if key.is_empty() || key.len() > 256 {
            return None;
        }
        // A slash separates an outer placement key from a prior instance's
        // namespace. Escape public keys so literal slashes do not alias either.
        let namespace = scene_placement_namespace(key);
        self.place_fragment_in(&namespace, authored, placement, cache)
    }

    fn authored_placement(&self) -> Option<PlacementSource> {
        self.fragment
            .as_ref()
            .map(|nodes| PlacementSource::authored(nodes.clone()))
            .or_else(|| self.placement_source.as_deref().cloned())
    }

    pub(super) fn has_authored_placement(&self) -> bool {
        self.fragment.is_some()
            || self.placement_source.is_some()
            || self
                .composition()
                .is_some_and(|scene| scene.has_authored_placement())
    }

    pub(super) fn place_fragment_in(
        &self,
        namespace: &Arc<str>,
        authored: bool,
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<Self>> {
        if let Some(composition) = self.composition() {
            return composition.place_fragments(namespace, authored, placement, cache);
        }
        let mut source = self.authored_placement()?;
        if authored {
            source.authored_keys.push(namespace.clone());
        }
        let key = self.nested_namespace(namespace);
        self.place_authored(source, (&key, Some(namespace)), placement, cache, None)
    }

    fn nested_namespace(&self, namespace: &Arc<str>) -> Arc<str> {
        if self.node_namespace.is_empty() {
            namespace.clone()
        } else {
            format!("{namespace}/{}", self.node_namespace).into()
        }
    }

    pub(super) fn place_authored(
        &self,
        mut source: PlacementSource,
        (namespace, probe_namespace): (&Arc<str>, Option<&Arc<str>>),
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
        _owner: Option<MountedItemId>,
    ) -> Option<Arc<Self>> {
        let transform = placement.transform.child(source.transform)?;
        let rotation = placement.rotation * source.rotation;
        source.transform = transform;
        source.rotation = rotation;
        source.appearance = placement.appearance.combine(source.appearance);
        let mut nodes = source.nodes.to_vec();
        let loaded_physics = if let Some((definitions, owner)) = source.physics.as_ref().zip(_owner)
        {
            let loaded = LoadedPhysics::new(definitions, owner, transform, rotation)?;
            for link in nodes.iter_mut().filter_map(|node| node.physics.as_mut()) {
                loaded.scope_attachment(Arc::make_mut(link));
            }
            Some(Box::new(loaded))
        } else {
            None
        };
        for node in &mut nodes {
            if let Some(aim) = &mut node.aim {
                // Aim targets use authoring-scene coordinates even for nested nodes.
                aim.place(transform);
            }
            if !node.world_locked && !node.transform_parent().is_empty() {
                continue;
            }
            let Some(local) = transform.child(node.local) else {
                node.visible = false;
                continue;
            };
            node.position = transform.origin + transform.linear * node.position;
            if let Some(follow) = &mut node.follow {
                follow.offset = transform.linear * follow.offset;
            }
            node.rotation = rotation * node.rotation;
            node.local = local;
        }
        cache.poses.clear();
        cache.socket_poses.clear();
        let mut result = if nodes.iter().any(|node| node.physics.is_some()) {
            prepare_scene_with_physics(nodes, self.source_rows, true, cache, source.appearance)
        } else {
            prepare_nodes(nodes, self.source_rows, true, cache, source.appearance)
        };
        result.placement_source = Some(Box::new(source));
        {
            result.loaded_physics = loaded_physics;
        }
        result.spatial_particles.clone_from(&self.spatial_particles);
        result.spatial_lights.clone_from(&self.spatial_lights);
        result.spatial_fog.clone_from(&self.spatial_fog);
        result.spatial_sections.clone_from(&self.spatial_sections);
        result
            .model_bounds_targets
            .clone_from(&self.model_bounds_targets);
        result.row_keys = self.row_keys.clone();
        result.node_namespace = namespace.clone();
        result.spatial_reflections = self.spatial_reflections.as_ref().map(|probes| {
            probes
                .iter()
                .cloned()
                .map(|probe| probe.in_namespace(probe_namespace.unwrap_or(&result.node_namespace)))
                .collect()
        });
        result
            .scene_particle_surfaces
            .inherit(&self.scene_particle_surfaces);
        Some(Arc::new(result))
    }
}
