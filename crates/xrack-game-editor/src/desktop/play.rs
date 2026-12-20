//! Studio-specific picking, document staging and live inspector edits.
use super::{invalid, logic::host::live::Plan};
pub use crate::play::*;
use std::io;
use xrack_ecs::FieldEdit;
use xrack_game::map::WorldMap;
/// Transform the ray into collider space. Its parameter remains camera
/// depth even with non-uniform scaling, so overlapping surfaces sort correctly.
fn collider_hit(
    map: &WorldMap,
    id: u32,
    shape: Collider,
    camera: xrack_game::view::OrbitRig,
    screen: [f64; 2],
) -> Option<f64> {
    use xrack_runtime::scene3d::{Point3D, Vector3D};
    let (o, d) = camera.ray(screen);
    let r = shape.extent();
    let inverse = map
        .world_pose(id)
        .ok()?
        .then(xrack_game::transform::LocalTransform::at(0., r, 0.).0)
        .inverse()?;
    let o = inverse.map_point(Point3D::new(o[0], o[1], o[2]));
    let d = inverse.map_vector(Vector3D::new(d[0], d[1], d[2]));
    let (near, far) = match shape.shape {
        Geometry::Sphere => {
            let a = d.x * d.x + d.y * d.y + d.z * d.z;
            let b = d.x * o.x + d.y * o.y + d.z * o.z;
            let c = o.x * o.x + o.y * o.y + o.z * o.z - r * r;
            let discr = b * b - a * c;
            if discr < 0. || a <= 0. {
                return None;
            }
            ((-b - discr.sqrt()) / a, (-b + discr.sqrt()) / a)
        }
        Geometry::Box => {
            let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
            for (v, slope) in [(o.x, d.x), (o.y, d.y), (o.z, d.z)] {
                if slope.abs() <= 1e-12 {
                    if v.abs() > r {
                        return None;
                    }
                    continue;
                }
                let (a, b) = ((-r - v) / slope, (r - v) / slope);
                near = near.max(a.min(b));
                far = far.min(a.max(b));
            }
            (near, far)
        }
    };
    let t = near.max(0.01);
    (t <= far && t <= 1000.).then_some(t)
}
pub(super) fn pick(
    meshes: &std::collections::BTreeMap<u32, super::picking::Mesh>,
    map: &WorldMap,
    region: super::district::Region,
    hidden: &std::collections::BTreeSet<u32>,
    at: [f64; 2],
    camera: xrack_game::view::OrbitRig,
) -> io::Result<u32> {
    map.objects
        .iter()
        .filter(|p| region.contains(p.at) && !hidden.contains(&p.id))
        .filter_map(|p| {
            if let Some(mesh) = meshes.get(&p.id) {
                return mesh.hit(camera, at).map(|depth| (p.id, 0., depth));
            }
            if map
                .scene
                .components(p.id)
                .is_some_and(|c| c.contains_key(xrack_game::scene::TRANSFORM))
                && let Some(shape) = collider(map, p.id)
            {
                return collider_hit(map, p.id, shape, camera, at).map(|depth| (p.id, 0., depth));
            }
            let [x, y, z] = position(map, p);
            let depth = camera.depth([x, y, z]);
            if !(0.01..=1000.).contains(&depth) {
                return None;
            }
            let k = camera.scale_at([x, y, z]);
            let scale = super::spatial::visual_pose(map, p.id, None, None).map_or_else(
                || f64::from(appearance(map, p.id).scale) * 0.01,
                |pose| pose.scale_x.max(pose.scale_y).max(pose.scale_z),
            );
            let [sx, sy] = camera.project([x, y + 0.4 * scale, z]);
            let dy = if matches!(p.kind.as_str(), "oak" | "wood" | "camp") {
                at[1].clamp(sy - 0.76 * k * scale, sy) - at[1]
            } else {
                sy - at[1]
            };
            let d = (sx - at[0]).hypot(dy);
            (d < (0.92 * k * scale.clamp(0.7, 2.5)).max(9.)).then_some((p.id, d, depth))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
        .map(|r| r.0)
        .ok_or_else(|| invalid("Select the model center"))
}
pub fn partition_preview(map: &WorldMap, reg: &GameProfile, plan: Plan) -> io::Result<Session> {
    let folder = std::sync::Arc::new(tempfile::tempdir()?);
    let packed = super::project::stream_map(map, reg, &folder.path().join("preview.xrscene"))?;
    let mut session = reg.start(&packed, plan)?;
    session.preview_dir = Some(folder);
    Ok(session)
}
pub fn edit(
    session: &mut Session,
    inspector: &super::inspector::Inspector,
    id: u32,
    edit: FieldEdit<'_>,
) -> io::Result<()> {
    if !session.live || !session.runtime.app.paused() {
        return Err(invalid("Pause and enable live debug"));
    }
    let e = session
        .entity(id)
        .ok_or_else(|| invalid("Object not found"))?;
    let name = inspector.name();
    let path = match edit {
        FieldEdit::Set(k, _) | FieldEdit::Adjust(k, _) | FieldEdit::List(k, _) => k,
    };
    if !session.editable(id, name, path) {
        return Err(invalid("Stop play to edit this field"));
    }
    let mut draft = session.scene.clone();
    let before = inspector
        .registry()
        .capture_checked(&session.runtime.app.world, e)
        .map_err(io::Error::other)?;
    if !before.contains_key(name) {
        return Err(invalid("Attach the component to the draft"));
    }
    draft.set_components(id, before)?;
    inspector.update(&mut draft, id, name, Some(edit))?;
    draft.validate_references(inspector.registry())?;
    inspector.validate(&draft)?;
    let value = draft
        .scene
        .components(id)
        .and_then(|d| d.get(name))
        .and_then(|f| f.get(path))
        .ok_or_else(|| invalid("Field not found"))?;
    session
        .runtime_registry
        .write(&mut session.runtime.app.world, e, name, path, value)
        .map_err(io::Error::other)?;
    session.scene = draft;
    Ok(())
}
