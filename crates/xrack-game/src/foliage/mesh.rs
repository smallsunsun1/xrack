//! Shared low-poly meshes. The origin is at the soil, one unit is the
//! diameter of a standard plant. Draw many placements using an instance table.
use super::Species;
use std::{f32::consts::TAU, io};
use xrack_runtime::{MeshAsset3D, scene3d::MeshVertex};

type V = [f32; 3];
struct Geometry(Vec<MeshVertex>);
impl Geometry {
    fn face(&mut self, a: V, b: V, c: V, rgb: V) {
        let d: V = std::array::from_fn(|i| b[i] - a[i]);
        let e: V = std::array::from_fn(|i| c[i] - a[i]);
        let normal: V = std::array::from_fn(|i| {
            d[(i + 1) % 3] * e[(i + 2) % 3] - d[(i + 2) % 3] * e[(i + 1) % 3]
        });
        let length = normal[0].hypot(normal[1]).hypot(normal[2]);
        if length < 1e-7 {
            return;
        }
        let normal = normal.map(|v| v / length);
        for position in [a, b, c] {
            self.0.push(MeshVertex {
                position,
                normal,
                uv: [position[0] + 0.5, position[2] + 0.5],
                uv1: [0.; 2],
                color: [rgb[0], rgb[1], rgb[2], 1.],
            });
        }
    }
    fn rings(&mut self, offset: V, profile: &[[f32; 2]], segments: usize, color: V) {
        let point = |i: usize, [h, r]: [f32; 2]| {
            let (x, z) = (TAU * (i % segments) as f32 / segments as f32).sin_cos();
            let radius = r * (0.94 + 0.06 * ((i % segments) as f32 * 3.7).cos());
            [
                offset[0] + radius * x,
                h + offset[1],
                offset[2] + radius * z,
            ]
        };
        for (j, edge) in profile.windows(2).enumerate() {
            for i in 0..segments {
                let (a, b) = (point(i, edge[0]), point(i + 1, edge[0]));
                let (c, d) = (point(i, edge[1]), point(i + 1, edge[1]));
                let value = 0.76
                    + 0.26 * (j as f32 / profile.len() as f32)
                    + 0.12 * ((i * 13 + j * 7) % 5) as f32 / 4.;
                let tint = color.map(|v| v * value);
                self.face(a, b, c, tint);
                self.face(b, d, c, tint);
            }
        }
    }
}

pub fn model(kind: Species, proxy: bool) -> io::Result<MeshAsset3D> {
    let mut g = Geometry(Vec::new());
    let color = match kind {
        Species::Fir => [0.045, 0.31, 0.225],
        Species::Oak => [0.21, 0.49, 0.115],
        Species::Grass => [0.34, 0.58, 0.13],
        Species::Rock => [0.31, 0.34, 0.4],
    };
    if proxy {
        match kind {
            Species::Fir => {
                g.rings(
                    [0.; 3],
                    &[[-0.06, 0.16], [0.45, 0.53], [1.46, 0.]],
                    5,
                    color.map(|c| c * 0.8),
                );
                g.rings([0.; 3], &[[0.96, 0.37], [2.05, 0.]], 5, color);
            }
            Species::Oak => g.rings(
                [0.; 3],
                &[[-0.04, 0.10], [0.76, 0.57], [1.19, 0.4], [1.39, 0.]],
                6,
                color,
            ),
            Species::Rock => g.rings(
                [0.; 3],
                &[[-0.08, 0.38], [0.25, 0.46], [0.49, 0.]],
                5,
                color,
            ),
            Species::Grass => {
                for i in 0..4 {
                    let (x, z) = (i as f32 * 1.57).sin_cos();
                    g.rings(
                        [x * 0.23, 0., z * 0.23],
                        &[[-0.08, 0.21], [0.56, 0.]],
                        3,
                        color,
                    );
                }
            }
        }
    } else {
        if matches!(kind, Species::Fir | Species::Oak) {
            g.rings(
                [0.; 3],
                &[[-0.15, 0.10], [0.18, 0.066], [1., 0.036]],
                7,
                [0.22, 0.112, 0.056],
            );
        }
        match kind {
            Species::Fir => {
                for i in 0..4 {
                    let y = i as f32 * 0.316;
                    let r = 0.55 - i as f32 * 0.087;
                    g.rings(
                        [0., y, 0.],
                        &[[0.31, 0.04], [0.37, r], [0.56, r * 0.73], [1.13, 0.]],
                        9,
                        color.map(|c| c * (0.7 + i as f32 * 0.14)),
                    );
                }
            }
            Species::Oak => {
                for i in 0..5 {
                    let (x, z) = (i as f32 * 1.57).sin_cos();
                    let r = if i == 4 { 0. } else { 0.245 };
                    let y = if i == 4 {
                        1.14
                    } else {
                        0.76 + 0.051 * i as f32
                    };
                    g.rings(
                        [r * x, y, r * z],
                        &[
                            [-0.30, 0.],
                            [-0.22, 0.26],
                            [0.035, 0.34],
                            [0.237, 0.236],
                            [0.33, 0.],
                        ],
                        7,
                        color.map(|v| v * (0.75 + i as f32 * 0.08)),
                    );
                }
            }
            Species::Grass => {
                for i in 0..14 {
                    let (x, z) = (i as f32 * 2.4).sin_cos();
                    let r = 0.08 + (i % 4) as f32 * 0.065;
                    let a = [x * r - 0.048 * z, -0.035, z * r + 0.048 * x];
                    let b = [x * r + 0.048 * z, -0.035, z * r - 0.048 * x];
                    let c = [x * (r + 0.19), 0.74 - r * 1.6, z * (r + 0.19)];
                    let tint = color.map(|v| v * (0.67 + (i % 5) as f32 * 0.075));
                    g.face(a, b, c, tint);
                    g.face(b, a, c, tint);
                }
            }
            Species::Rock => g.rings(
                [0.; 3],
                &[
                    [-0.12, 0.33],
                    [0.10, 0.55],
                    [0.37, 0.43],
                    [0.49, 0.22],
                    [0.51, 0.],
                ],
                7,
                color,
            ),
        }
    }
    crate::terrain::surface_mesh(g.0, None)
}
