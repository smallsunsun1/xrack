//! Resolve spatial constraints before publishing world transforms.

use std::collections::HashMap;

use nalgebra::{UnitQuaternion, Vector3};

use super::{Parent, Pose, SceneNode, SceneSocket, SceneTransform, WorldPose, finite_coordinates};
use crate::scene3d::path::PreparedPath;
use crate::{Point3D, Vector3D, scene3d::rotation::look_at_basis};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct NodeAim {
    target: String,
    point: Option<Vector3<f32>>,
    up: Option<Vector3D>,
}

impl NodeAim {
    pub(super) fn new(
        target: &str,
        point: Option<Point3D>,
        up: Option<Vector3D>,
    ) -> Option<Box<Self>> {
        let point = point
            .map(|point| Vector3::new(point.x as f32, point.y as f32, point.z as f32))
            .filter(|point| point.iter().all(|coordinate| coordinate.is_finite()));
        (!target.is_empty() || point.is_some()).then(|| {
            Box::new(Self {
                target: target.into(),
                point,
                up,
            })
        })
    }

    pub(super) fn place(&mut self, transform: SceneTransform) {
        self.point = self
            .point
            .map(|point| transform.origin + transform.linear * point)
            .filter(|point| point.iter().all(|coordinate| coordinate.is_finite()));
        self.up = self.up.and_then(|up| {
            let [x, y, z] = finite_coordinates(
                transform.linear.cast::<f64>() * Vector3::new(up.x, up.y, up.z),
            )?;
            Some(Vector3D::new(x, y, z))
        });
    }

    fn pose(
        &self,
        world: WorldPose,
        anchor: Vector3<f32>,
        target: Option<Vector3<f32>>,
    ) -> Option<WorldPose> {
        let orient = |target: Vector3<f32>| {
            let direction = target - anchor;
            let tolerance = 4.0 * f32::EPSILON * anchor.amax().max(target.amax()).max(1.0);
            if direction.amax() <= tolerance {
                return None;
            }
            orient_pose(world, anchor, direction, self.up)
        };
        target
            .and_then(orient)
            .or_else(|| self.point.and_then(orient))
    }
}

fn orient_pose(
    world: WorldPose,
    anchor: Vector3<f32>,
    direction: Vector3<f32>,
    up_override: Option<Vector3D>,
) -> Option<WorldPose> {
    let transform = world.transform;
    let local_up = transform.linear.column(1);
    let up = |[x, y, z]: [f32; 3]| Vector3D::new(x.into(), y.into(), z.into());
    let point = |[x, y, z]: [f32; 3]| Point3D::new(x.into(), y.into(), z.into());
    let original_up = up(local_up.into());
    let basis = look_at_basis(
        Point3D::default(),
        point((-transform.linear.column(2)).into()),
        original_up,
        Some(transform.linear.column(0).into_owned().cast::<f64>()),
    )?;
    let target_basis = look_at_basis(
        Point3D::default(),
        point(direction.into()),
        up_override
            .filter(|up| *up != Vector3D::default())
            .unwrap_or(original_up),
        Some(basis * Vector3::x()),
    )?;
    // Apply a rigid delta in world space. Even a sheared or mirrored
    // parent keeps its inherited distances, and mesh -Z follows the aim.
    let delta = (target_basis * basis.inverse()).cast::<f32>();
    let transform = super::SceneTransform {
        linear: delta * transform.linear,
        origin: anchor + delta * (transform.origin - anchor),
        inverse: transform.inverse * delta.inverse(),
        reflected: transform.reflected,
    }
    .checked()?;
    Some(WorldPose {
        transform,
        rotation: Some(UnitQuaternion::from_rotation_matrix(&target_basis.cast())),
        aimed: true,
        ..world
    })
}

pub(super) fn resolve(
    nodes: &[SceneNode],
    parents: &[Parent],
    sockets: &HashMap<usize, Option<SceneSocket>>,
    ids: &HashMap<&str, Option<usize>>,
    poses: &mut [Pose],
) -> HashMap<usize, Option<PreparedPath>> {
    let parent_index = |index: usize| match parents[index] {
        Parent::Node(parent) if !nodes[index].world_locked => Some(parent),
        _ => None,
    };
    let reference = |row, name: &str| {
        let target = ids.get(name).copied().flatten()?;
        (target != row && matches!(poses[target], Pose::Ready(world) if world.visible))
            .then_some(target)
    };
    let mut targets: Vec<_> = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            if node.world_locked || !matches!(poses[index], Pose::Ready(_)) {
                return [None, None];
            }
            let follow = node.follow.as_ref().and_then(|follow| {
                // Unqualified IDs first address siblings, including repeated or loaded parts.
                let scoped = node
                    .id
                    .rsplit_once('/')
                    .filter(|_| !follow.target.contains('/'))
                    .map(|(scope, _)| format!("{scope}/{}", follow.target));
                let target = match scoped.as_deref().filter(|name| ids.contains_key(name)) {
                    Some(name) => reference(index, name),
                    None => reference(index, &follow.target),
                }?;
                nodes[target].path.as_ref().map(|_| target)
            });
            let aim = node
                .aim
                .as_ref()
                .and_then(|aim| reference(index, &aim.target));
            [follow, aim]
        })
        .collect();
    if targets.iter().flatten().all(Option::is_none)
        && !nodes.iter().zip(poses.iter()).any(|(node, pose)| {
            !node.world_locked
                && matches!(pose, Pose::Ready(_))
                && node.aim.as_ref().is_some_and(|aim| aim.point.is_some())
        })
    {
        return HashMap::new();
    }

    // Following depends on the target's full pose. Aiming only needs its
    // anchor, so independent aim constraints may still face one another.
    let mut dependencies: Vec<_> = targets
        .iter()
        .enumerate()
        .map(|(index, &[follow, aim])| {
            if !matches!(poses[index], Pose::Ready(_)) {
                return [None; 3];
            }
            let aim_dependency = aim.and_then(|target| {
                if targets[target][0].is_some() {
                    Some(target)
                } else {
                    parent_index(target)
                }
            });
            [parent_index(index), follow, aim_dependency]
        })
        .collect();
    let (mut order, has_cycle) = dependency_order(&dependencies);
    if has_cycle {
        let components = strongly_connected(&dependencies, &order);
        for (index, edges) in dependencies.iter_mut().enumerate() {
            for (edge, target) in edges[1..].iter_mut().zip(&mut targets[index]) {
                if edge.is_some_and(|dependency| components[index] == components[dependency]) {
                    *edge = None;
                    *target = None;
                }
            }
        }
        order = dependency_order(&dependencies).0;
    }

    let mut paths: HashMap<usize, Option<PreparedPath>> = HashMap::new();
    let mut followed = vec![None; nodes.len()];
    let mut changed = vec![false; nodes.len()];
    for index in order {
        let Pose::Ready(previous) = poses[index] else {
            continue;
        };
        let node = &nodes[index];
        let aim = node.aim.as_deref().filter(|_| !node.world_locked);
        let [follow_target, aim_target] = targets[index];
        if follow_target.is_none()
            && aim_target.is_none()
            && aim.is_none_or(|aim| aim.point.is_none())
            && !parent_index(index).is_some_and(|parent| changed[parent])
        {
            continue;
        }
        let inherited = |row| {
            let parent = parent_index(row)?;
            let Pose::Ready(world) = poses[parent] else {
                return None;
            };
            world.with_socket(sockets.get(&row))
        };
        let anchor = |row: usize| {
            if let Some(position) = followed[row] {
                return Some(position);
            }
            let node = &nodes[row];
            if node.world_locked || parent_index(row).is_none() {
                return Some(node.position);
            }
            let parent = inherited(row)?.transform;
            Some(parent.linear * node.position + parent.origin)
        };
        let parent = inherited(index);
        let world = if parent_index(index).is_none() {
            Some(previous)
        } else {
            parent.and_then(|parent| parent.child(node, previous.rotation.is_some()))
        };
        let aim_position = aim_target.and_then(anchor);
        let mut followed_anchor = None;
        poses[index] = world.map_or(Pose::Unavailable, |mut world| {
            let mut pivot = anchor(index);
            if let (Some(target), Some(follow), Some(old_anchor)) =
                (follow_target, &node.follow, pivot)
            {
                let path = paths.entry(target).or_insert_with(|| {
                    let Pose::Ready(world) = poses[target] else {
                        return None;
                    };
                    nodes[target].path.as_ref()?.prepare(world.transform)
                });
                if let Some((point, tangent)) =
                    path.as_ref().and_then(|path| path.sample(follow.progress))
                {
                    let offset = parent.map_or(follow.offset, |parent| {
                        parent.transform.linear * follow.offset
                    });
                    let position = point + offset;
                    let transform = super::SceneTransform {
                        origin: world.transform.origin + (position - old_anchor),
                        ..world.transform
                    };
                    if let Some(transform) = transform.checked() {
                        world.transform = transform;
                        pivot = Some(position);
                        followed_anchor = pivot;
                        if follow.orient
                            && let Some(tangent) = tangent
                            && let Some(oriented) = orient_pose(world, position, tangent, follow.up)
                        {
                            world = oriented;
                        }
                    }
                }
            }
            if let (Some(aim), Some(pivot)) = (aim, pivot)
                && let Some(aimed) = aim.pose(world, pivot, aim_position)
            {
                world = aimed;
            }
            Pose::Ready(world)
        });
        followed[index] = followed_anchor;
        changed[index] = true;
    }
    paths
}

fn dependency_order<const N: usize>(dependencies: &[[Option<usize>; N]]) -> (Vec<usize>, bool) {
    #[derive(Clone, Copy, PartialEq)]
    enum Visit {
        New,
        Entered,
        Done,
    }
    let mut status = vec![Visit::New; dependencies.len()];
    let mut order = Vec::with_capacity(dependencies.len());
    let mut stack = Vec::new();
    let mut cycle = false;
    for root in 0..dependencies.len() {
        if status[root] != Visit::New {
            continue;
        }
        status[root] = Visit::Entered;
        stack.push((root, 0));
        while let Some((node, next)) = stack.last_mut() {
            let Some(edge) = dependencies[*node].get(*next) else {
                status[*node] = Visit::Done;
                order.push(*node);
                stack.pop();
                continue;
            };
            *next += 1;
            if let Some(edge) = *edge {
                match status[edge] {
                    Visit::New => {
                        status[edge] = Visit::Entered;
                        stack.push((edge, 0));
                    }
                    Visit::Entered => cycle = true,
                    Visit::Done => {}
                }
            }
        }
    }
    (order, cycle)
}

// The second pass of Kosaraju's algorithm walks reverse edges in decreasing finish order.
fn strongly_connected<const N: usize>(
    dependencies: &[[Option<usize>; N]],
    order: &[usize],
) -> Vec<usize> {
    let size = dependencies.len();
    let mut incoming = vec![None; size];
    let mut edges = Vec::with_capacity(N * size);
    for (node, dependencies) in dependencies.iter().enumerate() {
        for &dependency in dependencies.iter().flatten() {
            edges.push((node, incoming[dependency].replace(edges.len())));
        }
    }
    let mut components = vec![size; size];
    let mut stack = Vec::new();
    for &root in order.iter().rev() {
        if components[root] != size {
            continue;
        }
        components[root] = root;
        stack.push(root);
        while let Some(node) = stack.pop() {
            let mut edge = incoming[node];
            while let Some(index) = edge {
                let (child, next) = edges[index];
                edge = next;
                if components[child] == size {
                    components[child] = root;
                    stack.push(child);
                }
            }
        }
    }
    components
}

#[cfg(test)]
mod tests {
    use super::{dependency_order, strongly_connected};

    #[test]
    fn mounted_root_follower_transforms_its_offset_as_a_vector() -> Result<(), &'static str> {
        use std::sync::Arc;

        use super::super::{
            SceneMeshCache, SceneNodeDefinition, ScenePlacement, SceneTransform,
            prepare_spatial_nodes,
        };
        use crate::{
            Point3D, VecModel,
            scene3d::path::{PathFollower, ScenePath, ScenePathPoints},
        };

        let mut rail = SceneNodeDefinition {
            id: "rail".into(),
            scale: [1.0; 3],
            visible: true,
            ..Default::default()
        }
        .prepare(|_| None, true)
        .ok_or("invalid node")?;
        let points = VecModel::from(vec![Point3D::default(), Point3D::new(1.0, 0.0, 0.0)]);
        rail.path = Some(Box::new(ScenePath {
            points: ScenePathPoints::from_model(&points, Some),
            closed: false,
            smooth: false,
        }));
        let mut cart = SceneNodeDefinition {
            id: "cart".into(),
            position: [0.25, 1.0, 0.0],
            scale: [1.0; 3],
            visible: true,
            ..Default::default()
        }
        .prepare(|_| None, true)
        .ok_or("invalid node")?;
        cart.follow = Some(Box::new(PathFollower {
            target: "rail".into(),
            progress: 0.5,
            offset: cart.position,
            orient: false,
            up: None,
        }));
        let scene = prepare_spatial_nodes(vec![rail, cart], None);
        let (transform, rotation) =
            SceneTransform::local([-1.5, 0.0, 0.0], [2.0, 1.0, 1.0], [0.0; 3], [0.0; 3])
                .ok_or("invalid transform")?;
        let placed = scene
            .place_loaded_scene(
                ("first", &Arc::from("first"), None),
                ScenePlacement::new(transform, rotation),
                &mut SceneMeshCache::default(),
                None,
            )
            .ok_or("invalid mounted scene")?;
        assert_eq!(
            placed.map_position("cart", "", Point3D::default()),
            Some(Point3D::new(0.0, 1.0, 0.0)),
        );
        Ok(())
    }

    #[test]
    fn cycle_members_exclude_nodes_that_only_depend_on_the_cycle() {
        let edges = [
            [None, Some(2)],
            [None, Some(0)],
            [Some(1), None],
            [Some(2), None],
            [None, None],
            [None, Some(4)],
        ];
        let (order, cyclic) = dependency_order(&edges);
        assert!(cyclic);
        let groups = strongly_connected(&edges, &order);
        assert_eq!(groups[0], groups[1]);
        assert_eq!(groups[1], groups[2]);
        assert_ne!(groups[2], groups[3]);
        assert_ne!(groups[4], groups[5]);
    }
}
