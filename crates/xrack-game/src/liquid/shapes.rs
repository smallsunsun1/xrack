//! Convex surfaces for the exact same poses, units and axes used for liquid
//! collisions. The planar view cuts these triangles at the active depth.
use super::*;
use crate::art2d::Mesh;
use xrack_runtime::scene3d::{Mesh3D, MeshPart, MeshTopology, MeshVertex};

impl Object {
    fn faces(self) -> Result<Vec<[V3; 3]>, String> {
        self.validate()?;
        let mut out = Vec::new();
        let transform = |v: V3| {
            let mut p = self.center;
            for (axis, coordinate) in self.axes.into_iter().zip(v) {
                p = add(p, scale(axis, coordinate));
            }
            p
        };
        let mut quad = |a: V3, b: V3, c: V3, d: V3| {
            for mut tri in [[a, b, c], [a, c, d]] {
                let n = cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]));
                if magnitude(n) < 1e-12 {
                    continue;
                }
                if dot(tri[0], n) < 0. {
                    tri.swap(0, 2);
                }
                out.push(tri.map(transform));
            }
        };
        if let Shape::Box { half } = self.shape {
            for axis in 0..3 {
                for sign in [-1., 1.] {
                    let corner = |u: f32, v: f32| {
                        let mut p = half;
                        p[axis] *= sign;
                        p[(axis + 1) % 3] *= u;
                        p[(axis + 2) % 3] *= v;
                        p
                    };
                    quad(
                        corner(-1., -1.),
                        corner(1., -1.),
                        corner(1., 1.),
                        corner(-1., 1.),
                    );
                }
            }
        } else {
            let (radius, extension) = match self.shape {
                Shape::Capsule {
                    radius,
                    half_length,
                } => (radius, half_length),
                Shape::Ball { radius } => (radius, 0.),
                Shape::Box { .. } => return Err("Expected a rounded primitive".into()),
            };
            const STEPS: usize = 10;
            const SIDES: usize = 48;
            let mut rings = vec![];
            for end in [-1., 1.] {
                for i in 0..=STEPS {
                    let segment = if end < 0. { STEPS - i } else { i };
                    let angle = std::f32::consts::FRAC_PI_2 * segment as f32 / STEPS as f32;
                    let (s, c) = angle.sin_cos();
                    let r = if segment == STEPS { 0. } else { c * radius };
                    let y = end * (extension + s * radius);
                    let ring: [V3; SIDES] = std::array::from_fn(|n| {
                        let (a, b) = (std::f32::consts::TAU * n as f32 / SIDES as f32).sin_cos();
                        [a * r, y, b * r]
                    });
                    rings.push(ring);
                }
            }
            for pair in rings.windows(2) {
                for i in 0..SIDES {
                    let j = (i + 1) % SIDES;
                    quad(pair[0][i], pair[0][j], pair[1][j], pair[1][i]);
                }
            }
        }
        Ok(out)
    }

    pub fn mesh(self) -> Result<Mesh3D, String> {
        let mut vertices = vec![];
        for [a, b, c] in self.faces()? {
            let n = cross(sub(b, a), sub(c, a));
            let length = magnitude(n);
            if length < 1e-12 {
                continue;
            }
            let normal = scale(n, 1. / length);
            for p in [a, b, c] {
                let n = if matches!(self.shape, Shape::Box { .. }) {
                    normal
                } else {
                    self.distance(p, 3).1
                };
                vertices.push(MeshVertex {
                    position: p,
                    normal: n,
                    color: [1.; 4],
                    uv: [0.; 2],
                    uv1: [0.; 2],
                });
            }
        }
        let part = MeshPart {
            vertices: 0..vertices.len(),
            topology: MeshTopology::Triangles,
            material: 0,
            lighting: Default::default(),
            volume_inverse: None,
        };
        Mesh3D::imported(
            vertices,
            vec![],
            vec![part],
            vec![crate::terrain::surface_material(None, false)],
        )
        .map_err(str::to_owned)
    }

    /// A convex section has a single boundary. Sort the face crossings around
    /// an interior point before triangulating so even tilted boxes cut cleanly.
    pub fn section(self, z: f32) -> Result<Option<Mesh>, String> {
        check(finite(z), "Invalid obstacle slice")?;
        if (self.center[2] - z).abs() > self.extent() {
            return Ok(None);
        }
        let mut points = vec![];
        for tri in self.faces()? {
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                let (a, b) = (tri[i], tri[j]);
                if a[2] == z {
                    points.push([a[0], a[1]]);
                }
                if (a[2] < z && b[2] > z) || (a[2] > z && b[2] < z) {
                    let t = (z - a[2]) / (b[2] - a[2]);
                    let p = add(a, scale(sub(b, a), t));
                    points.push([p[0], p[1]]);
                }
            }
        }
        if points.len() < 3 {
            return Ok(None);
        }
        let n = points.len() as f32;
        let center = std::array::from_fn(|k| points.iter().map(|v| v[k]).sum::<f32>() / n);
        let angle = |p: &[f32; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
        points.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
        let mut mesh = Mesh::default();
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            let area =
                (a[0] - center[0]) * (b[1] - center[1]) - (b[0] - center[0]) * (a[1] - center[1]);
            if area <= 1e-8 {
                continue;
            }
            let start = mesh.points.len() as u32;
            mesh.points.extend([center, a, b]);
            mesh.uv.extend([[0.5; 2]; 3]);
            mesh.indices.extend([start, start + 1, start + 2]);
        }
        if mesh.indices.is_empty() {
            return Ok(None);
        }
        mesh.validate()?;
        Ok(Some(mesh))
    }
}
