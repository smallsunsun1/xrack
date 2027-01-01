//! Resolve parent chains, sockets, skin palettes, and inherited world transforms.

use super::*;

pub(super) fn finite_coordinates(value: Vector3<f64>) -> Option<[f64; 3]> {
    let point = [value.x, value.y, value.z];
    point.into_iter().all(f64::is_finite).then_some(point)
}

pub(super) fn local_scene_opacity(value: f64) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0) as f32
    } else {
        1.0
    }
}

impl Default for BranchAppearance {
    fn default() -> Self {
        Self {
            opacity: WorldOpacity::default(),
            visible: true,
        }
    }
}

impl BranchAppearance {
    pub(super) fn combine(self, child: Self) -> Self {
        Self {
            opacity: self.opacity.combine(child.opacity),
            visible: self.visible && child.visible,
        }
    }
}

impl WorldOpacity {
    pub(super) fn local(opacity: f32) -> Self {
        if opacity == 0.0 {
            Self {
                zero_count: 1,
                ..Self::default()
            }
        } else if opacity == 1.0 {
            Self::default()
        } else {
            Self {
                log_product: f64::from(opacity).ln(),
                ..Self::default()
            }
        }
    }

    pub(super) fn combine(self, child: Self) -> Self {
        Self {
            log_product: self.log_product + child.log_product,
            zero_count: self.zero_count + child.zero_count,
        }
    }

    pub(super) fn difference_from(self, previous: Self) -> Self {
        Self {
            log_product: self.log_product - previous.log_product,
            zero_count: self.zero_count - previous.zero_count,
        }
    }

    pub(super) fn level(self) -> f32 {
        if self.zero_count > 0 {
            0.0
        } else if self.log_product >= 0.0 {
            1.0
        } else {
            self.log_product.exp() as f32
        }
    }
}

impl WorldPose {
    pub(super) fn root(node: &SceneNode, track_cameras: bool, inherited: BranchAppearance) -> Self {
        Self {
            transform: node.local,
            visible: inherited.visible && node.visible,
            opacity: inherited.opacity.combine(WorldOpacity::local(node.opacity)),
            aimed: false,
            rotation: track_cameras.then(|| UnitQuaternion::from_rotation_matrix(&node.rotation)),
        }
    }

    pub(super) fn child(self, node: &SceneNode, camera_ancestor: bool) -> Option<Self> {
        if node.world_locked {
            let inherited = BranchAppearance {
                opacity: self.opacity,
                visible: self.visible,
            };
            return Some(Self::root(node, camera_ancestor, inherited));
        }
        let transform = self.transform.child(node.local)?;
        let rotation = self
            .rotation
            .filter(|_| camera_ancestor)
            .map(|parent| parent * UnitQuaternion::from_rotation_matrix(&node.rotation));
        Some(Self {
            transform,
            rotation,
            visible: self.visible && node.visible,
            opacity: self.opacity.combine(WorldOpacity::local(node.opacity)),
            aimed: false,
        })
    }

    pub(super) fn with_socket(mut self, socket: Option<&Option<SceneSocket>>) -> Option<Self> {
        if let Some(socket) = socket {
            let socket = (*socket)?;
            self.transform = self.transform.child(socket.transform)?;
            self.rotation = self.rotation.map(|rotation| rotation * socket.rotation);
        }
        Some(self)
    }
}

impl MeshMount {
    pub(super) fn at(world: SceneTransform) -> Self {
        Self {
            world,
            root: None,
            instance_space: None,
        }
    }

    pub(super) fn resolve(
        world: SceneTransform,
        root: Parent,
        prototype: Option<usize>,
        poses: &[Pose],
    ) -> Option<Self> {
        let root = match root {
            Parent::Root => return Some(Self::at(world)),
            Parent::Invalid => return None,
            Parent::Node(index) => match poses[index] {
                Pose::Ready(root) if root.visible => root.transform,
                _ => return None,
            },
        };
        if let Some(index) = prototype {
            let Pose::Ready(prototype) = poses[index] else {
                return None;
            };
            let model = prototype.transform.relative_to(root)?;
            Some(Self {
                root: Some(root),
                ..Self::at(world.child(model)?)
            })
        } else {
            Some(Self {
                world,
                root: Some(root),
                instance_space: Some(MeshInstanceSpace {
                    to_model: root.relative_to(world)?.matrix(),
                    to_root: world.relative_to(root)?.matrix(),
                }),
            })
        }
    }
}

pub(super) fn node_indices(nodes: &[SceneNode]) -> HashMap<&str, Option<usize>> {
    let mut ids = HashMap::new();
    for (index, node) in nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| !node.id.is_empty())
    {
        ids.entry(node.id.as_str())
            .and_modify(|entry| *entry = None)
            .or_insert(Some(index));
    }
    ids
}

pub(super) fn resolve_prototypes(nodes: &mut [SceneNode], renderables: bool) -> Vec<Option<usize>> {
    if !nodes.iter().any(|node| !node.instance_of.is_empty()) {
        return Vec::new();
    }
    let ids = node_indices(nodes);
    let sources: Vec<_> = nodes
        .iter()
        .map(|node| {
            if node.instance_of.is_empty() || node.instance_template {
                return None;
            }
            let index = ids.get(node.instance_of.as_str()).copied().flatten()?;
            let source = &nodes[index];
            (source.instance_of.is_empty()
                && (!renderables
                    || source.mesh.is_some()
                    || source.collision_shapes.is_some()
                    || source.geometry_status != GeometryStatus::Empty))
                .then_some(index)
        })
        .collect();
    for (index, &source) in sources.iter().enumerate() {
        let Some(source) = source else { continue };
        let Ok([instance, prototype]) = nodes.get_disjoint_mut([index, source]) else {
            continue;
        };
        if instance.instance_root.is_empty() {
            instance.instance_root.clone_from(&prototype.instance_root);
        }
        if !renderables {
            continue;
        }
        instance.mesh = prototype.mesh.clone();
        instance.geometry_status = prototype.geometry_status;
        if instance.authored_skin.is_none() {
            instance.authored_skin.clone_from(&prototype.authored_skin);
        }
        if instance.collision_shapes.is_none() {
            instance.collision_shapes = prototype.collision_shapes.clone();
        }
        instance.appearance = prototype.appearance.clone();
        instance.animation = prototype.animation.clone();
        instance.node_catalog = prototype.node_catalog.clone();
        instance.morph_weights = prototype.morph_weights.clone();
        instance.prototype_row = Some(prototype.row);
    }
    sources
}

pub(super) fn authored_palette(
    bindings: &[SceneSkinJoint],
    mesh: SceneTransform,
    ids: &HashMap<&str, Option<usize>>,
    poses: &[Pose],
) -> Option<JointPalette> {
    let mut seen = std::collections::BTreeSet::new();
    bindings
        .iter()
        .map(|joint| {
            let index = ids.get(joint.node.as_ref()).copied().flatten()?;
            if !seen.insert(index) {
                return None;
            }
            let Pose::Ready(world) = poses[index] else {
                return None;
            };
            let local = world.transform.relative_to(mesh)?;
            joint_rows(local.matrix() * joint.inverse_bind)
        })
        .collect::<Option<Vec<_>>>()
        .map(Into::into)
}

pub(super) fn skin_compatible(asset: &MeshAsset, joints: usize) -> bool {
    matches!(
        asset,
        MeshAsset::Static(mesh) if mesh.skin_geometry().is_some_and(|skin| skin.joint_count <= joints)
    )
}

pub(super) fn needs_scene_rotation(node: &SceneNode, renderables: bool) -> bool {
    node.camera.is_some()
        || node.mounts_asset_attachments()
            && (node.mesh.as_ref().is_some_and(MeshAsset::has_cameras)
                || renderables && node.mesh.as_ref().is_some_and(MeshAsset::has_lights))
}

fn rotation_ancestry(nodes: &[SceneNode], parents: &[Parent], renderables: bool) -> Vec<bool> {
    // Only view and imported light chains need a separate, scale-free orientation.
    let mut needed = vec![false; nodes.len()];
    for (mut index, _) in nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| needs_scene_rotation(node, renderables))
    {
        while !needed[index] {
            needed[index] = true;
            let Parent::Node(parent) = parents[index] else {
                break;
            };
            index = parent;
        }
    }
    needed
}

pub(super) fn resolve_sockets(
    nodes: &[SceneNode],
    parents: &[Parent],
    prototypes: &[Option<usize>],
    cache: &mut SceneMeshCache,
) -> HashMap<usize, Option<SceneSocket>> {
    let mut sockets = HashMap::new();
    let mut resolved = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let Some(selector) = node.parent_node.as_deref() else {
            continue;
        };
        let socket = (|| {
            let Parent::Node(parent) = parents[index] else {
                return None;
            };
            let source = prototypes.get(parent).copied().flatten().unwrap_or(parent);
            let host = &nodes[source];
            let catalog = host.node_catalog.as_ref()?;
            let ordinal = catalog.selector_ordinal(selector)?;
            *resolved.entry((source, ordinal)).or_insert_with(|| {
                let asset = host.mesh.as_ref()?;
                let matrix = if let Some(rig) = asset.animated_primary() {
                    let key = (host.row, Arc::as_ptr(rig) as usize);
                    let pose = cache.socket_poses.entry(key).or_insert_with(|| {
                        Arc::new(rig.sample_pose(&host.animation, host.mounts_asset_attachments()))
                    });
                    *pose.matrices.get(ordinal)?.as_ref()?
                } else {
                    catalog.entries().get(ordinal)?.rest_matrix()
                };
                let transform = SceneTransform::identity().mesh_node(&matrix)?;
                let rotation = matrix_orientation(matrix)?;
                Some(SceneSocket {
                    transform,
                    rotation,
                })
            })
        })();
        sockets.insert(index, socket);
    }
    sockets
}

pub(super) fn world_poses(
    nodes: &[SceneNode],
    parents: &[Parent],
    sockets: &HashMap<usize, Option<SceneSocket>>,
    track_rotation: bool,
    renderables: bool,
    appearance: BranchAppearance,
) -> Vec<Pose> {
    let rotation_nodes = if track_rotation {
        rotation_ancestry(nodes, parents, renderables)
    } else {
        Vec::new()
    };
    let tracks_rotation = |index| rotation_nodes.get(index).copied().unwrap_or(false);
    let mut poses = vec![Pose::Pending; nodes.len()];
    let mut trail = Vec::new();
    for index in 0..nodes.len() {
        if !matches!(poses[index], Pose::Pending) {
            continue;
        }
        let mut current = index;
        let mut inherited = loop {
            match poses[current] {
                Pose::Ready(world) => break Some(world),
                Pose::Unavailable | Pose::Resolving => break None,
                Pose::Pending => {}
            }
            let node = &nodes[current];
            match parents[current] {
                Parent::Root => {
                    let root = WorldPose::root(node, tracks_rotation(current), appearance);
                    poses[current] = Pose::Ready(root);
                    break Some(root);
                }
                Parent::Invalid => {
                    poses[current] = Pose::Unavailable;
                    break None;
                }
                Parent::Node(parent) => {
                    poses[current] = Pose::Resolving;
                    trail.push(current);
                    current = parent;
                }
            }
        };
        for child in trail.drain(..).rev() {
            inherited = inherited
                .and_then(|world| world.with_socket(sockets.get(&child)))
                .and_then(|world| world.child(&nodes[child], tracks_rotation(child)));
            poses[child] = inherited.map_or(Pose::Unavailable, Pose::Ready);
        }
    }
    poses
}

/// Number each subtree once, independently of draw order and camera LOD.
pub(super) fn light_subtrees(parents: &[Parent]) -> Vec<[u16; 2]> {
    let root = parents.len();
    let mut children = vec![None; root + 1];
    let mut siblings = vec![None; root];
    for (index, parent) in parents.iter().enumerate().rev() {
        let parent = match parent {
            Parent::Root => root,
            Parent::Node(parent) => *parent,
            Parent::Invalid => continue,
        };
        siblings[index] = children[parent].replace(index);
    }

    let mut ranges = vec![[0; 2]; root];
    let mut stack = Vec::new();
    let mut child = children[root];
    let mut number = 0;
    while child.is_some() || !stack.is_empty() {
        if let Some(node) = child {
            number += 1;
            ranges[node][0] = number;
            stack.push(node);
            child = children[node];
        } else if let Some(node) = stack.pop() {
            ranges[node][1] = number;
            child = siblings[node];
        }
    }
    ranges
}
