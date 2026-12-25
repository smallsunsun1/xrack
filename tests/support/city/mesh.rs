//! Procedural test assets, in metres. Input triangles stay addressable for
//! GPU picking. Shared vertices are indexed by the renderer.
use super::*;
use std::{
    collections::BTreeMap,
    f32::consts::{PI, TAU},
};

#[derive(Default)]
pub struct Mesh(BTreeMap<usize, Vec<Vertex>>);
fn vert(position: Float3, normal: Float3, uv: [f32; 2], bone: u32) -> Vertex {
    Vertex {
        position,
        normal,
        uv,
        bones: [bone, 0, 0, 0, 0, 0, 0, 0],
        weights: [1., 0., 0., 0., 0., 0., 0., 0.],
    }
}
fn unit(v: Float3) -> Float3 {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-10);
    v.map(|x| x / norm)
}
impl Mesh {
    pub fn finish(self, lod: u32, spans: &mut Vec<MaterialRange>) -> Vec<Vertex> {
        let mut result = Vec::new();
        for (material, vertices) in self.0 {
            let first = result.len() as u32 / 3;
            result.extend(vertices);
            spans.push(MaterialRange {
                mesh: 0,
                lod,
                material,
                triangles: first..result.len() as u32 / 3,
            });
        }
        result
    }
    fn quad(&mut self, points: [Float3; 4], norm: Float3, m: usize, bone: u32) {
        let vertices = [0, 1, 2, 3].map(|i| {
            vert(
                points[i],
                norm,
                [[0., 0.], [1., 0.], [1., 1.], [0., 1.]][i],
                bone,
            )
        });
        self.0
            .entry(m)
            .or_default()
            .extend([0, 1, 2, 0, 2, 3].map(|i| vertices[i]));
    }
    fn block(&mut self, c: Float3, d: Float3, m: usize, b: u32) {
        for k in 0..3 {
            let u = (k + 1) % 3;
            let v = (k + 2) % 3;
            for sign in [-1., 1.] {
                let mut n = [0.; 3];
                n[k] = sign;
                let points = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[x, y]| {
                    let mut p = c;
                    p[k] += sign * d[k] * 0.5;
                    p[u] += sign * d[u] * x * 0.5;
                    p[v] += d[v] * y * 0.5;
                    p
                });
                self.quad(points, n, m, b);
            }
        }
    }
    fn oval(&mut self, c: Float3, r: Float3, m: usize, bone: u32, segments: u32) {
        let rings = (segments / 2).max(2);
        let point = |i: u32, j: u32| {
            let uv = [i as f32 / segments as f32, j as f32 / rings as f32];
            let (a, b) = (TAU * (i % segments) as f32 / segments as f32).sin_cos();
            let (y, h) = if j == 0 {
                (-1., 0.)
            } else if j == rings {
                (1., 0.)
            } else {
                ((uv[1] - 0.5) * PI).sin_cos()
            };
            let n = [a * h, y, b * h];
            let p = std::array::from_fn(|k| c[k] + n[k] * r[k]);
            let mut v = vert(p, unit(std::array::from_fn(|k| n[k] / r[k])), uv, bone);
            // Blend two joints across the elbow, knee and shoulder seams.
            if (2..=9).contains(&bone) {
                v.bones[1] = if bone % 2 == 1 { bone - 1 } else { 1 };
                v.weights[1] = (uv[1] - 0.69).max(0.) * 1.25;
                v.weights[0] = 1. - v.weights[1];
            }
            v
        };
        let out = self.0.entry(m).or_default();
        for j in 0..rings {
            for i in 0..segments {
                let v = [
                    point(i, j),
                    point(i + 1, j),
                    point(i + 1, j + 1),
                    point(i, j + 1),
                ];
                if j != 0 {
                    out.extend([v[0], v[1], v[2]]);
                }
                if j + 1 != rings {
                    out.extend([v[2], v[3], v[0]]);
                }
            }
        }
    }
}

// Jacket, trousers, boots, face, hair, trim and a metallic buckle.
pub fn pedestrian(detail: u8) -> Mesh {
    let mut m = Mesh::default();
    let high = detail == 0;
    let sides = match detail {
        0 => 48,
        1 => 12,
        2 => 6,
        _ => 4,
    };
    m.oval([0., 1.215, 0.], [0.222, 0.324, 0.142], 0, 1, sides);
    m.oval([0., 0.963, 0.], [0.187, 0.154, 0.136], 1, 0, sides);
    m.oval([0., 1.681, 0.018], [0.112, 0.149, 0.118], 3, 10, sides);
    if detail <= 2 {
        m.oval([0., 1.764, -0.005], [0.121, 0.094, 0.132], 4, 10, sides);
        m.oval([0., 1.531, 0.], [0.083, 0.107, 0.078], 3, 1, sides);
    }
    for (s, arm, leg) in [(-1., 2, 6), (1., 4, 8)] {
        m.oval([s * 0.234, 1.321, 0.], [0.079, 0.204, 0.091], 0, arm, sides);
        m.oval(
            [s * 0.25, 1.029, 0.032],
            [0.065, 0.164, 0.072],
            0,
            arm + 1,
            sides,
        );
        m.oval([s * 0.098, 0.715, 0.], [0.103, 0.281, 0.116], 1, leg, sides);
        m.oval(
            [s * 0.102, 0.304, -0.013],
            [0.078, 0.25, 0.079],
            1,
            leg + 1,
            sides,
        );
        if detail <= 2 {
            m.oval(
                [s * 0.254, 0.833, 0.055],
                [0.045, 0.075, 0.05],
                3,
                arm + 1,
                sides,
            );
            m.oval(
                [s * 0.102, 0.087, 0.047],
                [0.084, 0.085, 0.15],
                2,
                leg + 1,
                sides,
            );
        }
        if high {
            m.oval([s * 0.11, 1.68, 0.01], [0.022, 0.04, 0.026], 3, 10, 20);
            m.oval([s * 0.045, 1.70, 0.127], [0.026, 0.009, 0.008], 4, 10, 20);
            m.oval([s * 0.044, 1.722, 0.124], [0.035, 0.006, 0.007], 4, 10, 16);
            m.oval(
                [s * 0.103, 0.041, 0.041],
                [0.089, 0.028, 0.16],
                4,
                leg + 1,
                24,
            );
            for i in 0..5 {
                m.oval(
                    [s * (0.226 + 0.014 * i as f32), 0.779, 0.064],
                    [0.009, 0.044, 0.015],
                    3,
                    arm + 1,
                    14,
                );
            }
            m.oval([s * 0.117, 1.271, 0.122], [0.068, 0.065, 0.021], 5, 1, 20);
            m.oval(
                [s * 0.247, 0.93, 0.05],
                [0.064, 0.025, 0.069],
                5,
                arm + 1,
                20,
            );
            m.oval([s * 0.119, 1.332, -0.024], [0.032, 0.212, 0.146], 2, 1, 24);
        }
    }
    if high {
        m.oval([0., 1.664, 0.133], [0.021, 0.037, 0.017], 3, 10, 24);
        m.oval([0., 1.622, 0.124], [0.029, 0.006, 0.008], 5, 10, 20);
        m.oval([0., 1.498, 0.], [0.153, 0.088, 0.147], 5, 1, 36);
        m.oval([0., 1.234, -0.15], [0.173, 0.251, 0.095], 2, 1, 32);
        m.oval([0., 1.007, 0.], [0.199, 0.04, 0.14], 2, 0, 36);
        m.block([0., 1.006, 0.141], [0.076, 0.041, 0.012], 6, 0);
        for i in 0..6 {
            m.oval([0., 1.105 + i as f32 * 0.061, 0.142], [0.012; 3], 6, 1, 14);
        }
    }
    m
}

// Baked skin-space joint transforms. The distal pivot moves with its parent.
fn bend(angle: f32, pivot: [f32; 2], parent: Joint) -> Joint {
    let (s, c) = angle.sin_cos();
    let [y, z] = pivot;
    let [x0, y0, z0] = parent.translation;
    let before = 2. * parent.rotation[0].atan2(parent.rotation[3]);
    let (ps, pc) = before.sin_cos();
    let (qs, qc) = (angle * 0.5).sin_cos();
    Joint {
        rotation: [qs, 0., 0., qc],
        translation: [
            x0,
            y0 + (pc - c) * y - (ps - s) * z,
            z0 + (ps - s) * y + (pc - c) * z,
        ],
    }
}
pub fn gait() -> Skin {
    let mut palette = Vec::new();
    for i in 0..48 {
        let t = TAU * i as f32 / 48.;
        let root = Joint {
            translation: [0., 0.025 * (2. * t).sin().abs(), 0.],
            ..Default::default()
        };
        let mut joints = [root; 11];
        joints[1] = bend(0.045 * t.sin(), [1., 0.], root);
        for (s, arm, leg) in [(-1., 2, 6), (1., 4, 8)] {
            let a = s * t.sin() * 0.44;
            joints[arm] = bend(a, [1.44, 0.], joints[1]);
            joints[arm + 1] = bend(a - 0.32, [1.15, 0.], joints[arm]);
            joints[leg] = bend(-a, [0.93, 0.], root);
            joints[leg + 1] = bend(-a + 0.53 * (s * t.cos()).max(0.), [0.5, 0.], joints[leg]);
        }
        joints[10] = bend(-0.02 * t.sin(), [1.55, 0.], joints[1]);
        palette.extend(joints);
    }
    Skin::Baked {
        joints: 11,
        palette,
    }
}

pub fn tower(detail: u8) -> Mesh {
    let mut m = Mesh::default();
    m.block([0., 15., 0.], [10., 30., 10.], 0, 0);
    if detail >= 2 {
        return m;
    }
    m.block([0., 30.7, 0.], [8.8, 1.4, 8.8], 1, 0);
    m.block([-1., 32., 1.], [4., 1.4, 3.], 0, 0);
    m.block([1., 34., 0.], [0.16, 6., 0.16], 1, 0);
    let floors = if detail == 0 { 14 } else { 7 };
    let bays = if detail == 0 { 8 } else { 3 };
    for i in 0..floors {
        let y = 1.45 + (i as f32 + 0.5) * 28.2 / floors as f32;
        if detail == 0 {
            m.block([0., y - 0.81, 0.], [10.35, 0.125, 10.35], 1, 0);
        }
        for j in 0..bays {
            let x = ((j as f32 + 0.5) / bays as f32 - 0.5) * 9.8;
            let w = 4.34 / bays as f32;
            let h = 9.3 / floors as f32;
            for side in 0..4 {
                let (sin, cos) = [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)][side];
                let p = |u: f32, v: f32| [cos * u + sin * 5.012, v, cos * 5.012 - sin * u];
                let mat = match (i * 23 + j * 19 + side * 5 + i * j) % 13 {
                    0..=2 => 3,
                    3 => 4,
                    _ => 2,
                };
                m.quad(
                    [
                        p(x - w, y - h),
                        p(x + w, y - h),
                        p(x + w, y + h),
                        p(x - w, y + h),
                    ],
                    [sin, 0., cos],
                    mat,
                    0,
                );
            }
        }
    }
    m
}
pub fn tree(detail: u8) -> Mesh {
    let mut m = Mesh::default();
    m.block([0., 1.5, 0.], [0.24, 3., 0.24], 0, 0);
    if detail >= 2 {
        m.oval([0., 4., 0.], [1.7, 2.1, 1.7], 1, 0, 4);
    } else {
        let n = if detail == 0 { 11 } else { 4 };
        for i in 0..n {
            let a = i as f32 * 2.4;
            let r = 1.28 * (1. - i as f32 / n as f32);
            m.oval(
                [a.cos() * r, 3.3 + i as f32 * 2.35 / n as f32, a.sin() * r],
                [1.24, 1.38, 1.31],
                1 + i % 3,
                0,
                if detail == 0 { 10 } else { 6 },
            );
        }
    }
    m
}

pub fn grass(detail: u8) -> Mesh {
    let mut m = Mesh::default();
    let n = match detail {
        0 => 10,
        1 => 4,
        _ => 2,
    };
    for i in 0..n {
        let a = TAU * i as f32 / n as f32 + 0.24;
        let (s, c) = a.sin_cos();
        let p = |x: f32, y: f32, z: f32| [x * c + z * s, y, z * c - x * s];
        let h = 0.27 + 0.062 * (i % 4) as f32;
        let w = if detail == 0 { 0.035 } else { 0.08 };
        let normal = unit([-s, 0.52, -c]);
        let vertices =
            [p(-w, 0., 0.05), p(w, 0., 0.05), p(0., h, 0.25)].map(|v| vert(v, normal, [0.5; 2], 0));
        m.0.entry(i % 2).or_default().extend(vertices);
    }
    m
}

pub fn car(detail: u8) -> Mesh {
    let mut m = Mesh::default();
    m.block([0., 0., 0.], [1.86, 0.63, 4.3], 0, 0);
    m.block([0., 0.55, -0.19], [1.62, 0.56, 2.39], 1, 0);
    if detail == 0 {
        m.block([0., 0.85, -0.19], [1.66, 0.07, 2.42], 0, 0);
        for sign in [-1., 1.] {
            m.block([sign * 0.66, 0.1, 2.16], [0.39, 0.15, 0.04], 3, 0);
            for z in [-1.3, 1.3] {
                m.block([sign * 0.85, -0.32, z], [0.23, 0.57, 0.57], 2, 0);
            }
        }
    }
    m
}
