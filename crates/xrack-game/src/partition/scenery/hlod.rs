//! Cook small distant silhouettes from the host's static shape hints.
//! Geometry stays in the directory so a missing detail page cannot leave a hole.
use super::{Hint, WorldMap, invalid};
use crate::{foliage::Ground, terrain::surface_mesh};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};
use xrack_runtime::scene3d::{MeshAsset3D, MeshVertex};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hull {
    pub kind: u8,
    members: Vec<u32>,
    /// Counterclockwise footprint in millimeters on the XZ plane.
    outline: Vec<[i32; 2]>,
    range: [i32; 2],
}

fn convex(mut points: Vec<[i32; 2]>) -> Vec<[i32; 2]> {
    points.sort_unstable();
    points.dedup();
    let mut hull = Vec::<[i32; 2]>::new();
    for _ in 0..2 {
        let start = hull.len();
        for &p in &points {
            while hull.len() >= start + 2 {
                let a = hull[hull.len() - 2];
                let b = hull[hull.len() - 1];
                if i64::from(b[0] - a[0]) * i64::from(p[1] - a[1])
                    > i64::from(b[1] - a[1]) * i64::from(p[0] - a[0])
                {
                    break;
                }
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
        points.reverse();
    }
    hull
}

pub(super) fn cook(map: &WorldMap, entries: &[Hint]) -> io::Result<Vec<Hull>> {
    let extent = map
        .extent()
        .ok_or_else(|| invalid("invalid proxy extent"))?;
    let ground = Ground {
        extent,
        terrain: map.scene.terrain.as_ref(),
    };
    let [w, h] = extent.map(f64::from);
    let unit = (w / 36.).max(h / 24.);
    let bucket = if map.scene.stream_quality.radius() == 1 {
        64
    } else {
        32
    };
    let mut regions = BTreeMap::<_, Vec<Hint>>::new();
    for &entry @ Hint(_, at, kind, _) in entries {
        regions
            .entry((kind, at[0] / bucket, at[1] / bucket))
            .or_default()
            .push(entry);
    }
    let mm = |v: f64| (v * 1000.).round() as i32;
    let mut result = vec![];
    for ((kind, _, _), objects) in regions.into_iter().filter(|(_, g)| g.len() > 1) {
        let mut vertices = Vec::new();
        let mut members = vec![];
        let mut range = [i32::MAX, i32::MIN];
        for Hint(id, at, _, percent) in objects {
            let k = f64::from(percent) / 100.;
            let (width, depth, height, base) = match kind {
                1 => (1.4, 1.4, 1.9, 0.5),
                2 => (2.65, 2., 1.62, 0.01),
                _ => (0.54, 0.54, 1.22, 0.),
            };
            let x = (f64::from(at[0]) - w * 0.5) / unit;
            let z = (f64::from(at[1]) - h * 0.5) / unit;
            let y = ground.height(at) + base * k;
            range[0] = range[0].min(mm(y));
            range[1] = range[1].max(mm(y + height * k));
            for [dx, dz] in [[-1., -1.], [-1., 1.], [1., 1.], [1., -1.]] {
                let (dx, dz) = if kind == 1 {
                    ((dx + dz) * 0.5, (dx - dz) * 0.5)
                } else {
                    (dx, dz)
                };
                vertices.push([mm(x + dx * width * k * 0.5), mm(z + dz * depth * k * 0.5)]);
            }
            members.push(id);
        }
        let outline = convex(vertices);
        if outline.len() >= 3 {
            result.push(Hull {
                kind,
                members,
                outline,
                range,
            });
        }
    }
    Ok(result)
}
// Loading a cooked map validates indices and bounds, never rebuilding the
// convex envelopes. Old directories may omit hulls altogether.
pub(super) fn check(hulls: &[Hull], hints: &[Hint]) -> bool {
    let mut actors = hints.iter().map(|h| (h.0, h.2)).collect::<BTreeMap<_, _>>();
    for hull in hulls {
        if hull.members.len() < 2
            || hull
                .members
                .iter()
                .any(|id| actors.remove(id) != Some(hull.kind))
            || hull.outline.len() < 3
            || hull.outline.len() > 4 * hull.members.len()
            || hull.range[0] >= hull.range[1]
            || hull.range.iter().any(|y| y.unsigned_abs() > 2_000_000)
            || hull
                .outline
                .iter()
                .flatten()
                .any(|x| x.unsigned_abs() > 64_000)
        {
            return false;
        }
        let n = hull.outline.len();
        for i in 0..n {
            let [ax, az] = hull.outline[i];
            let [bx, bz] = hull.outline[(i + 1) % n];
            let [cx, cz] = hull.outline[(i + 2) % n];
            if i64::from(bx - ax) * i64::from(cz - az) <= i64::from(bz - az) * i64::from(cx - ax) {
                return false;
            }
        }
    }
    true
}
impl Hull {
    pub fn members(&self) -> &[u32] {
        &self.members
    }
    pub fn mesh(&self) -> io::Result<MeshAsset3D> {
        let mut points = Vec::new();
        let vertex = |i: usize, top: bool, normal: [f32; 3]| {
            let [x, z] = self.outline[i];
            MeshVertex {
                position: [x, self.range[usize::from(top)], z].map(|v| v as f32 * 0.001),
                normal,
                uv: [0.; 2],
                uv1: [0.; 2],
                color: [1.; 4],
            }
        };
        let n = self.outline.len();
        for i in 0..n {
            let j = (i + 1) % n;
            let [x, z] = self.outline[i];
            let dx = self.outline[j][0] as f32 - x as f32;
            let dz = self.outline[j][1] as f32 - z as f32;
            let length = dx.hypot(dz).max(1.);
            let normal = [dz / length, 0., -dx / length];
            for (k, top) in [
                (i, false),
                (i, true),
                (j, true),
                (i, false),
                (j, true),
                (j, false),
            ] {
                points.push(vertex(k, top, normal));
            }
        }
        for i in 1..n.saturating_sub(1) {
            for k in [0, i + 1, i] {
                points.push(vertex(k, true, [0., 1., 0.]));
            }
            for k in [0, i, i + 1] {
                points.push(vertex(k, false, [0., -1., 0.]));
            }
        }
        surface_mesh(points, None)
    }
}

#[test]
fn cooked_hulls_preserve_type_and_exclude_singletons() -> io::Result<()> {
    let map = WorldMap::new([32, 20], [32, 32])?;
    let list = cook(
        &map,
        &[
            Hint(1, [1, 2], 2, 100),
            Hint(2, [18, 19], 2, 90),
            Hint(3, [2, 2], 1, 100),
            Hint(4, [81, 2], 2, 100),
        ],
    )?;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].members(), [1, 2]);
    assert!(list[0].outline.len() > 4);
    assert!(list[0].mesh()?.bounds().valid());
    Ok(())
}
