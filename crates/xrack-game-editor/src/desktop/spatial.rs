//! Coordinate conversion at the boundary between the legacy point tools and
//! parent-local editing. The scene document owns all durable transform data.
use super::{ViewDrag, WorldMap, invalid, play};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_game::scene::{SceneTransform, TRANSFORM};

pub(super) fn visual_pose(
    map: &WorldMap,
    id: u32,
    session: Option<&play::Session>,
    static_entity: Option<xrack_ecs::Entity>,
) -> Option<SceneTransform> {
    if !map.scene.components(id)?.contains_key(TRANSFORM) {
        return None;
    }
    let matrix = if let Some(game) = session
        && static_entity.is_none()
    {
        game.display_pose(id)?
    } else {
        map.world_pose(id).ok()?
    };
    SceneTransform::from_matrix(matrix).ok()
}

/// Keep ray intersections in world space, including positions outside
/// the optional map. Map pins are only used by legacy 2D tools.
pub(super) fn floor(map: &WorldMap, [x, z]: [f64; 2]) -> [f64; 3] {
    let y = map.scene.terrain.as_ref().map_or(0., |t| {
        let (w, h, k) = map.scene_units();
        let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
        t.elevation([x * nx * k / w, z * nz * k / h])
    });
    [x, y, z]
}

pub(super) fn place(map: &mut WorldMap, kind: &str, at: [f64; 3]) -> io::Result<u32> {
    let id = map.place(kind, map.project_position(at))?;
    map.set_transform3d(id, from_point(map, id, at))?;
    Ok(id)
}

fn from_point(map: &WorldMap, id: u32, [x, y, z]: [f64; 3]) -> SceneTransform {
    let look = play::appearance(map, id);
    let scale = f64::from(look.scale) / 100.;
    SceneTransform {
        x,
        y,
        z,
        pitch: look.pitch.into(),
        yaw: look.yaw.into(),
        roll: look.roll.into(),
        scale_x: scale,
        scale_y: scale,
        scale_z: scale,
    }
}

pub(super) fn promote(map: &mut WorldMap, selection: &[u32]) -> io::Result<()> {
    let mut selected: BTreeSet<u32> = selection.iter().copied().collect();
    // Snapshot both kinds of object before changing a parent. Already-spatial
    // children need rebasing when the old point gains rotation and scale.
    let poses = map.scene_matrices(|_| 0.)?;
    let mut converted = BTreeMap::new();
    let mut pending = Vec::new();
    for (id, _) in map.hierarchy() {
        let parent = map.scene.parent_id(id);
        if parent.is_some_and(|p| selected.contains(&p)) {
            selected.insert(id);
        }
        if !selected.contains(&id) {
            continue;
        }
        let previous = poses.world(id)?;
        let existing = map.transform3d(id)?.is_some();
        let world = if existing {
            previous
        } else {
            let p = previous.origin();
            let world = from_point(map, id, [p.x, p.y, p.z]).matrix();
            converted.insert(id, world);
            world
        };
        let pose = if let Some(basis) = parent.and_then(|p| converted.get(&p)) {
            SceneTransform::from_matrix(
                world.then(
                    basis
                        .inverse()
                        .ok_or_else(|| invalid("Invalid parent basis"))?,
                ),
            )?
        } else if !existing {
            map.relative_pose(id, world, parent)?
        } else {
            continue;
        };
        pending.push((id, pose));
    }
    map.set_transforms3d(&pending)
}

fn roots(map: &WorldMap, ids: &[u32]) -> io::Result<Vec<u32>> {
    let selected: BTreeSet<_> = ids.iter().copied().collect();
    let mut roots = vec![];
    let mut subtree = BTreeSet::new();
    for (key, _) in map.hierarchy() {
        if map
            .scene
            .parent_id(key)
            .is_some_and(|p| subtree.contains(&p))
        {
            subtree.insert(key);
        } else if selected.contains(&key) {
            if map.transform3d(key)?.is_none() {
                return Err(invalid(
                    "Convert the entire selection to 3D before moving it",
                ));
            }
            subtree.insert(key);
            roots.push(key);
        }
    }
    Ok(roots)
}
pub(super) fn translate(map: &mut WorldMap, ids: &[u32], delta: [f64; 3]) -> io::Result<()> {
    map.translate_3d(ids, delta)
}

pub(super) fn turn_individually(map: &mut WorldMap, group: &[u32]) -> io::Result<()> {
    let mut updates = Vec::new();
    for key in roots(map, group)? {
        let mut pose = map
            .transform3d(key)?
            .ok_or_else(|| invalid("Select a spatial object"))?;
        pose.yaw += 90.;
        updates.push((key, pose));
    }
    map.set_transforms3d(&updates)
}
pub(super) fn ground(map: &mut WorldMap, group: &[u32]) -> io::Result<()> {
    let mut updates = Vec::new();
    for id in roots(map, group)? {
        let world = map.world_pose(id)?;
        let p = world.origin();
        let at = floor(map, [p.x, p.z]);
        let shift = xrack_game::transform::LocalTransform::at(0., at[1] - p.y, 0.).0;
        updates.push((
            id,
            map.relative_pose(id, world.then(shift), map.scene.parent_id(id))?,
        ));
    }
    map.set_transforms3d(&updates)
}
pub(super) fn pivot(
    map: &WorldMap,
    id: u32,
    group: &[u32],
    gizmo: super::tool_windows::Gizmo,
) -> io::Result<[f64; 3]> {
    if gizmo.pivot == 3 {
        return Ok(gizmo.pinned);
    }
    let origin = map.world_pose(id)?.origin();
    if gizmo.pivot != 2 {
        return Ok([origin.x, origin.y, origin.z]);
    }
    let keys = roots(map, group)?;
    if keys.is_empty() {
        return Err(invalid("Select at least one object"));
    }
    let mut result = [0.; 3];
    let count = keys.len() as f64;
    for key in keys {
        let p = map.world_pose(key)?.origin();
        for (v, axis) in result.iter_mut().zip([p.x, p.y, p.z]) {
            *v += axis / count;
        }
    }
    Ok(result)
}
pub(super) fn drag(map: &mut WorldMap, id: u32, group: &[u32], drag: ViewDrag) -> io::Result<()> {
    let ViewDrag {
        tool,
        vertex_delta,
        camera,
        gizmo,
        start,
        end,
    } = drag;
    let dx = (end[0] - start[0]) * gizmo.gain();
    let dy = (end[1] - start[1]) * gizmo.gain();
    let quantize = |v: f64, step: f64| {
        if gizmo.snap {
            (v / step).round() * step
        } else {
            v
        }
    };
    let p = map.world_pose(id)?.origin();
    let xyz = [p.x, p.y, p.z];
    let step = f64::from(gizmo.step(map.tile_size[0])) / map.scene_units().2;
    match tool {
        Some(axis @ 8..=10) => {
            let axis = usize::from(axis - 8);
            let center = pivot(map, id, group, gizmo)?;
            let ring = super::picking::Ring::new(map, id, gizmo, camera, center, axis);
            let degrees = quantize(ring.angle(start, end), f64::from(gizmo.angle()));
            let [x, y, z] = gizmo.direction(map, id, axis);
            use xrack_runtime::{
                Quaternion3D,
                scene3d::{Point3D, Transform3D, Vector3D},
            };
            let rot = Quaternion3D::from_axis_angle(Vector3D::new(x, y, z), degrees);
            let change = SceneTransform::from_matrix(Transform3D::from_trs(
                Point3D::new(0., 0., 0.),
                rot,
                Vector3D::new(1., 1., 1.),
            ))?;
            if gizmo.pivot == 0 {
                for key in roots(map, group)? {
                    let p = map.world_pose(key)?.origin();
                    map.transform_about_3d(&[key], [p.x, p.y, p.z], change)?;
                }
                Ok(())
            } else {
                map.transform_about_3d(group, center, change)
            }
        }
        Some(mode @ (1 | 2)) => {
            if gizmo.pivot != 0 {
                let at = pivot(map, id, group, gizmo)?;
                let mut change = SceneTransform::default();
                if mode == 1 {
                    let step = f64::from(gizmo.angle());
                    change.pitch = quantize(dy / 3., step);
                    change.yaw = quantize(dx / 3., step);
                } else {
                    let scale = quantize(1. + dx / 200., f64::from(gizmo.size()) / 100.).max(0.01);
                    [change.scale_x, change.scale_y, change.scale_z] = [scale; 3];
                }
                return map.transform_about_3d(group, at, change);
            }
            let mut edited = Vec::new();
            for key in roots(map, group)? {
                let mut pose = map
                    .transform3d(key)?
                    .ok_or_else(|| invalid("Missing local pose"))?;
                if mode == 1 {
                    let step = f64::from(gizmo.angle());
                    pose.pitch = quantize(pose.pitch + dy / 3., step);
                    pose.yaw = quantize(pose.yaw + dx / 3., step);
                } else {
                    let scale = quantize(1. + dx / 200., f64::from(gizmo.size()) / 100.).max(0.01);
                    pose.scale_x *= scale;
                    pose.scale_y *= scale;
                    pose.scale_z *= scale;
                }
                edited.push((key, pose));
            }
            map.set_transforms3d(&edited)
        }
        Some(axis @ 5..=7) => {
            let dir = gizmo.direction(map, id, usize::from(axis - 5));
            let distance = quantize(camera.along_direction(xyz, dir, [dx, dy]), step);
            translate(map, group, dir.map(|v| distance * v))
        }
        _ => {
            if let Some(delta) = vertex_delta {
                return translate(map, group, delta);
            }
            let point = |at| {
                camera
                    .intersect_plane(at, p.y)
                    .ok_or_else(|| invalid("View ray misses ground plane"))
            };
            let (a, b) = (point(start)?, point(end)?);
            let delta = |i: usize| quantize((b[i] - a[i]) * gizmo.gain(), step);
            translate(map, group, [delta(0), 0., delta(1)])?;
            if gizmo.surface {
                ground(map, group)?;
            }
            Ok(())
        }
    }
}
