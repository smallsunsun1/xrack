//! Pose-aware triangle selection and axis-ring hit testing share the exact
//! marker transform and projected paths used by the viewport.
use super::{Editor, Marker, WorldMap, tool_windows::Gizmo};
use std::{collections::BTreeSet, fmt::Write};
use xrack_game::view::OrbitRig;
use xrack_runtime::{
    MeshAsset3D, Quaternion3D,
    scene3d::{Point3D, Transform3D, Vector3D},
};

type V = [f64; 3];
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn intersect(o: V, d: V, a: V, b: V, c: V) -> Option<f64> {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let h = cross(d, ac);
    let det = dot(ab, h);
    if det.abs() <= 1e-12 * (dot(ab, ab) * dot(h, h)).sqrt() {
        return None;
    }
    let p = sub(o, a);
    let u = dot(p, h) / det;
    let q = cross(p, ab);
    let v = dot(d, q) / det;
    let t = dot(ac, q) / det;
    (u >= -1e-8 && v >= -1e-8 && u + v <= 1. + 1e-8 && (0.01..=1000.).contains(&t)).then_some(t)
}
pub(super) struct Mesh {
    mesh: MeshAsset3D,
    matrix: Transform3D,
    motion: Option<xrack_runtime::scene3d::MeshAnimationBlend>,
    posed: std::cell::OnceCell<Vec<[[f32; 3]; 3]>>,
}
impl Mesh {
    pub(super) fn from_row(m: &Marker) -> Option<(u32, Self)> {
        if !m.file || m.model.asset()?.geometry_meshes().is_empty() {
            return None;
        }
        let s = m.axis_scale;
        let matrix = Transform3D::from_trs(
            Point3D::new(m.x + m.ox, m.oy, m.z + m.oz),
            Quaternion3D::from_euler(Vector3D::new(m.pitch, m.yaw, m.roll)),
            Vector3D::new(s.x * m.scale, s.y * m.scale, s.z * m.scale),
        );
        Some((
            u32::try_from(m.actor_key).ok()?,
            Self {
                mesh: m.model.clone(),
                matrix,
                motion: crate::motion::rig(&m.model).map(|_| {
                    use xrack_runtime::scene3d::{
                        MeshAnimationBlend, MeshAnimationLayer, MeshAnimationNodeOverride,
                        MeshPlayback,
                    };
                    let play = |clip: &str, time: f64, looping: bool| MeshPlayback {
                        clip: clip.to_owned(),
                        time,
                        looping,
                    };
                    let mut layers: Vec<_> = m
                        .mix
                        .layers
                        .snapshot()
                        .iter()
                        .filter_map(|layer| {
                            MeshAnimationLayer::new(
                                play(&layer.clip, layer.time, layer.looping),
                                layer.root_node.clone(),
                                layer.weight,
                                &layer.mode,
                            )
                        })
                        .collect();
                    if layers.is_empty()
                        && m.mix.vertical_weight > 0.
                        && let Some(layer) = MeshAnimationLayer::new(
                            play(&m.mix.vertical, m.mix.vertical_time, true),
                            String::new(),
                            m.mix.vertical_weight,
                            "blend",
                        )
                    {
                        layers.push(layer);
                    }
                    let node_overrides = m
                        .overrides
                        .snapshot()
                        .iter()
                        .filter_map(|joint| {
                            MeshAnimationNodeOverride::new(
                                &joint.node,
                                None,
                                Some(joint.rotation),
                                None,
                                joint.weight,
                            )
                        })
                        .collect();
                    MeshAnimationBlend {
                        from: play(&m.clip, m.clip_time, m.looping),
                        to: play(&m.target_clip, m.target_time, m.target_loop),
                        weight: m.blend,
                        layers: layers.into(),
                        node_overrides,
                    }
                }),
                posed: Default::default(),
            },
        ))
    }
    fn sampled(&self) -> Option<&[[[f32; 3]; 3]]> {
        let motion = self.motion.as_ref()?;
        let rig = crate::motion::rig(&self.mesh)?;
        Some(self.posed.get_or_init(|| {
            let mut triangles = Vec::new();
            rig.visit_sampled_triangles(motion, |tri| triangles.push(tri));
            triangles
        }))
    }
    pub(super) fn hit(&self, camera: OrbitRig, at: [f64; 2]) -> Option<f64> {
        let (o, d) = camera.ray(at);
        let inverse = self.matrix.inverse()?;
        let o = inverse.map_point(Point3D::new(o[0], o[1], o[2]));
        let d = inverse.map_vector(Vector3D::new(d[0], d[1], d[2]));
        let o = [o.x, o.y, o.z];
        let d = [d.x, d.y, d.z];
        if let Some(triangles) = self.sampled() {
            return triangles
                .iter()
                .filter_map(|tri| {
                    let [a, b, c] = tri.map(|v| v.map(f64::from));
                    intersect(o, d, a, b, c)
                })
                .min_by(f64::total_cmp);
        }
        let bounds = self.mesh.bounds();
        if bounds.valid() {
            let (lo, hi) = (bounds.min(), bounds.max());
            let (mut entry, mut exit) = (0.01_f64, 1000.0_f64);
            for (i, (left, right)) in [(lo.x, hi.x), (lo.y, hi.y), (lo.z, hi.z)]
                .into_iter()
                .enumerate()
            {
                if d[i].abs() < 1e-12 {
                    if o[i] < left || o[i] > right {
                        return None;
                    }
                } else {
                    let (u, v) = ((left - o[i]) / d[i], (right - o[i]) / d[i]);
                    entry = entry.max(u.min(v));
                    exit = exit.min(u.max(v));
                }
            }
            if entry > exit {
                return None;
            }
        }
        let mut best = None;
        for mesh in self.mesh.asset()?.geometry_meshes() {
            for (range, _) in mesh.triangle_sections() {
                for tri in mesh.vertices()[range].as_chunks::<3>().0 {
                    let p = |i: usize| tri[i].position.map(f64::from);
                    if let Some(t) = intersect(o, d, p(0), p(1), p(2))
                        && best.is_none_or(|b| t < b)
                    {
                        best = Some(t);
                    }
                }
            }
        }
        best
    }
    fn nearest(&self, camera: OrbitRig, at: [f64; 2]) -> Option<(f64, f64, V)> {
        let mut best: Option<(f64, f64, V)> = None;
        let mut test = |position: [f32; 3]| {
            let [x, y, z] = position.map(f64::from);
            let p = self.matrix.map_point(Point3D::new(x, y, z));
            let point = [p.x, p.y, p.z];
            let depth = camera.depth(point);
            if !(0.01..=1000.).contains(&depth) {
                return;
            }
            let [x, y] = camera.project(point);
            let dist = (x - at[0]).hypot(y - at[1]);
            if dist <= 12. && best.is_none_or(|(a, b, _)| (dist, depth) < (a, b)) {
                best = Some((dist, depth, point));
            }
        };
        if let Some(triangles) = self.sampled() {
            for p in triangles.iter().flatten() {
                test(*p);
            }
        } else {
            for mesh in self.mesh.asset()?.geometry_meshes() {
                for p in mesh.vertices() {
                    test(p.position);
                }
            }
        }
        best
    }
}
impl Editor {
    pub(super) fn vertex_shift(&self, id: u32, start: [f64; 2], end: [f64; 2]) -> Option<V> {
        if !self.gizmo().vertices || self.tool != 0 {
            return None;
        }
        let source = self.pick_meshes.get(&id)?.nearest(self.camera, start)?.2;
        let map = self.doc.current();
        let mut excluded: BTreeSet<u32> = self.targets(id).into_iter().collect();
        for (key, _) in map.hierarchy() {
            if map
                .scene
                .parent_id(key)
                .is_some_and(|p| excluded.contains(&p))
            {
                excluded.insert(key);
            }
        }
        let target = self
            .pick_meshes
            .iter()
            .filter(|(key, _)| !excluded.contains(key))
            .filter_map(|(_, m)| m.nearest(self.camera, end))
            .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))?;
        Some(sub(target.2, source))
    }
}
const STEPS: usize = 96;
pub(super) struct Ring([[f64; 2]; STEPS]);
impl Ring {
    pub(super) fn new(
        map: &WorldMap,
        id: u32,
        gizmo: Gizmo,
        camera: OrbitRig,
        center: V,
        axis: usize,
    ) -> Self {
        let u = gizmo.direction(map, id, (axis + 1) % 3);
        let v = gizmo.direction(map, id, (axis + 2) % 3);
        let r = 54. / camera.scale_at(center).max(1e-6);
        Self(std::array::from_fn(|i| {
            let (s, c) = (i as f64 * std::f64::consts::TAU / STEPS as f64).sin_cos();
            camera.project(std::array::from_fn(|k| {
                center[k] + r * (u[k] * c + v[k] * s)
            }))
        }))
    }
    pub(super) fn path(&self) -> String {
        let mut path = String::new();
        for (i, [x, y]) in self.0.iter().enumerate() {
            let _ = write!(path, "{}{x:.2} {y:.2} ", if i == 0 { "M" } else { "L" });
        }
        path.push('Z');
        path
    }
    fn closest(&self, at: [f64; 2]) -> (f64, f64) {
        let mut best = (f64::INFINITY, 0.);
        for i in 0..STEPS {
            let [x, y] = self.0[i];
            let [u, v] = self.0[(i + 1) % STEPS];
            let (dx, dy) = (u - x, v - y);
            let t = (((at[0] - x) * dx + (at[1] - y) * dy) / (dx * dx + dy * dy).max(1e-12))
                .clamp(0., 1.);
            let distance = (x + dx * t - at[0]).hypot(y + dy * t - at[1]);
            if distance < best.0 {
                best = (distance, (i as f64 + t) * 360. / STEPS as f64);
            }
        }
        best
    }
    pub(super) fn angle(&self, a: [f64; 2], b: [f64; 2]) -> f64 {
        (self.closest(b).1 - self.closest(a).1 + 180.).rem_euclid(360.) - 180.
    }
}
pub(super) fn hit_ring(
    map: &WorldMap,
    id: u32,
    gizmo: Gizmo,
    camera: OrbitRig,
    at: V,
    cursor: [f64; 2],
) -> Option<usize> {
    (0..3)
        .map(|i| {
            (
                i,
                Ring::new(map, id, gizmo, camera, at, i).closest(cursor).0,
            )
        })
        .filter(|(_, d)| *d <= 6.)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|a| a.0)
}
