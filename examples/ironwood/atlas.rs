//! Terrain and animated unit mesh generation for the Ironwood viewport.
use crate::terrain;
use xrack_runtime::{
    MeshAsset3D,
    scene3d::{
        Mesh3D, MeshAlphaMode, MeshAsset, MeshCullMode, MeshMaterial, MeshPart, MeshPbr,
        MeshTopology, MeshVertex,
    },
};

use xrack_game::terrain::{Surface, Terrain};
const W: usize = 1800;
const H: usize = 1080;
const SCALE: f64 = 30.;
type Color = [u8; 3];
fn shade(c: Color, d: f64) -> Color {
    c.map(|v| (f64::from(v) * d) as u8)
}
// Blend around cell centres with irregular edges for worn paths and soil.
fn pigment(grid: &Terrain, x: f64, z: f64, grain: f64) -> Color {
    let sample = |p: f64| {
        let q = p / grid.spacing() - 0.5;
        let centre = (q.floor() + 0.5) * grid.spacing();
        let t = ((q - q.floor() - 0.14) / 0.72).clamp(0., 1.);
        (centre, t * t * (3. - 2. * t))
    };
    let (a, u) = sample(x + grain * 0.13);
    let (b, v) = sample(z + grain * 0.09);
    let color = |x, z| terrain::palette(grid.surface([x, z]));
    let mix = |a: Color, b: Color, t: f64| {
        std::array::from_fn(|i| (f64::from(a[i]) * (1. - t) + f64::from(b[i]) * t) as u8)
    };
    let dx = grid.spacing();
    mix(
        mix(color(a, b), color(a + dx, b), u),
        mix(color(a, b + dx), color(a + dx, b + dx), u),
        v,
    )
}

fn raster(t: &Terrain) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(W * H * 4);
    for j in 0..H {
        let z = (j as f64 + 0.5) / SCALE - 18.;
        for i in 0..W {
            let x = (i as f64 + 0.5) / SCALE - 30.;
            let p = [x, z];
            let surface = t.surface(p);

            let mut hash =
                (i as u32).wrapping_mul(0x51e57acb) ^ (j as u32).wrapping_mul(0x8da6b343);
            hash = (hash ^ (hash >> 16)).wrapping_mul(0x7feb352d);
            let noise = f64::from((hash ^ (hash >> 15)) & 255) / 970. - 0.13;
            let mut color = pigment(
                t,
                x,
                z,
                noise * 2.5 + (x * 2.57 + z).cos() * (z * 4.53 + x).sin(),
            );
            let detail = (x * 6.7 - z * 4.1).sin() * (x * 3.1 + z * 7.3).cos();
            let mut gain = 0.94
                + noise
                + 0.075 * detail
                + 0.08 * (x * 1.13 + z).cos()
                + 0.085 * (x * 0.47 - z * 0.9).sin() * (z * 1.3 + x).cos();
            match surface {
                Surface::Water => {
                    gain += 0.11 * (x * 27. + z * 16. + detail).sin();
                    if [[x - 0.10, z], [x + 0.10, z], [x, z + 0.10], [x, z - 0.10]]
                        .iter()
                        .any(|&q| t.surface(q) != surface)
                    {
                        color = [92, 164, 166];
                    }
                }
                Surface::Bridge => {
                    if i % 11 < 2 {
                        gain *= 0.54
                    }
                    if t.surface([x, z + 0.13]) != surface || t.surface([x, z - 0.13]) != surface {
                        gain *= 1.35
                    }
                }
                Surface::Rock => {
                    gain += 0.09 * (x * 19. + z * 17.).cos();
                }
                Surface::Road | Surface::Earth => {
                    gain += 0.05 * (x * 31. + z * 7.).sin();
                    if surface == Surface::Road {
                        // Staggered slabs with a worn bevel along the seams.
                        let row = (z * 2.7 + detail * 0.025).floor();
                        let u = (x * 1.6 + 0.5 * row + noise * 0.35).rem_euclid(1.);
                        let v = (z * 2.7 + detail * 0.025).rem_euclid(1.);
                        gain *= if u.min(v) < 0.06 {
                            0.71
                        } else if u.max(v) > 0.91 {
                            1.09
                        } else {
                            1.
                        };
                    }
                }
                Surface::Grass => {
                    let blade = (x * 41. - z * 14. + detail * 3.).sin();
                    gain += 0.05 * blade;
                    if blade > 0.78 && detail > 0.1 && noise > 0.03 {
                        gain *= 1.16;
                    }
                }
            }
            rgba.extend(shade(color, gain));
            rgba.push(255);
        }
    }
    rgba
}

pub fn mesh(t: &Terrain) -> std::io::Result<xrack_runtime::MeshAsset3D> {
    t.textured_mesh([W as u32, H as u32], raster(t))
}

/// Bake only the water footprint. Heights share the terrain's cell diagonal.
/// UV0 stores shore proximity and the local river tangent for GPU shading.
pub fn river(terrain: Option<&Terrain>) -> std::io::Result<MeshAsset3D> {
    use crate::frontier::{BANK, BRIDGES, channel};
    let mut vertices = Vec::new();
    let vertex = |x: f64, y: f64, z: f64, edge: f32, tangent: f32| MeshVertex {
        position: [x as f32, y as f32 + 0.018, z as f32],
        normal: [0., 1., 0.],
        uv: [edge, tangent],
        uv1: [0.; 2],
        color: [1.; 4],
    };
    let mut quad = |points: [MeshVertex; 4]| vertices.extend([0, 2, 1, 1, 2, 3].map(|i| points[i]));
    if let Some(grid) = terrain {
        let [w, h] = grid.size();
        let step = grid.spacing();
        for (i, cell) in grid.surfaces().iter().enumerate() {
            if *cell != Surface::Water {
                continue;
            }
            let (x, z) = (i % w, i / w);
            quad(
                [(x, z), (x + 1, z), (x, z + 1), (x + 1, z + 1)].map(|(u, v)| {
                    let px = (u as f64 - w as f64 * 0.5) * step;
                    let pz = (v as f64 - h as f64 * 0.5) * step;
                    let near =
                        |a, b| grid.surface([px + a * step, pz + b * step]) != Surface::Water;
                    let edge = [-0.5, 0.5]
                        .into_iter()
                        .any(|a| [-0.5, 0.5].into_iter().any(|b| near(a, b)));
                    vertex(
                        px,
                        grid.elevation([px, pz]),
                        pz,
                        if edge { 1. } else { 0. },
                        0.,
                    )
                }),
            );
        }
    } else {
        // The analytic map bends on 20 cm stations. Its three decks cover
        // the channel completely and must never receive a water layer.
        for line in -90..90 {
            let z = f64::from(line) * 0.2;
            if BRIDGES
                .iter()
                .any(|(centre, width)| (z + 0.1 - centre).abs() < *width)
            {
                continue;
            }
            for strip in -4..4 {
                quad(
                    [
                        (strip, z),
                        (strip + 1, z),
                        (strip, z + 0.2),
                        (strip + 1, z + 0.2),
                    ]
                    .map(|(i, depth)| {
                        let across = f64::from(i) * 0.25;
                        let slope = (channel(depth + 0.1) - channel(depth - 0.1)) * 5.;
                        vertex(
                            channel(depth) + BANK * across,
                            0.,
                            depth,
                            across.abs().powi(3) as f32,
                            slope as f32,
                        )
                    }),
                );
            }
        }
    }
    if vertices.is_empty() {
        return Ok(Default::default());
    }
    finish_mesh(vertices, None)
}

// Low-poly clockwork bird. The keel, gilded spars, fan tail and overlapping
// flight feathers share one mesh. Vertex normals keep the facets crisp.
pub fn wing_mesh() -> std::io::Result<xrack_runtime::MeshAsset3D> {
    type V = [f32; 3];
    let mut vertices = Vec::new();
    let mut facet = |a: V, b: V, c: V, color: V| {
        let [x, y, z] = std::array::from_fn(|i| b[i] - a[i]);
        let [u, v, w] = std::array::from_fn(|i| c[i] - a[i]);
        let n = [y * w - z * v, z * u - x * w, x * v - y * u];
        let len = n[0].hypot(n[1]).hypot(n[2]).max(1e-6);
        for (triangle, sign) in [([a, b, c], 1.), ([a, c, b], -1.)] {
            vertices.extend(triangle.map(|position| MeshVertex {
                position,
                normal: n.map(|q| q * sign / len),
                uv: [0.; 2],
                uv1: [0.; 2],
                color: [color[0], color[1], color[2], 1.],
            }));
        }
    };
    let gold = [1., 0.65, 0.24];
    let iron = [0.24, 0.32, 0.42];
    let ivory = [0.86, 0.98, 1.];
    for sign in [-1., 1.] {
        let shoulder = [0.18 * sign, 0.1, 0.08];
        let tip = [1.21 * sign, 0.29, -0.22];
        let elbow = [0.53 * sign, 0.37, 0.48];
        facet(shoulder, tip, elbow, gold);
        facet(shoulder, elbow, [0., 0.22, 0.4], iron);
        facet([0., 0.22, 0.4], shoulder, [0., 0.41, 0.03], ivory);
        facet(shoulder, [0., 0.41, 0.03], [0., 0.09, -0.68], gold);
        facet(shoulder, [0., -0.14, -0.04], [0., 0.09, -0.68], iron);
        facet([0., 0.22, 0.4], shoulder, [0., 0.09, 0.77], gold);
        facet(shoulder, [0., -0.14, -0.04], [0., 0.09, 0.77], iron);
        facet(
            [0., 0.08, -0.4],
            [0.39 * sign, 0.06, -1.05],
            [0., 0.21, -0.87],
            ivory,
        );
        for i in 0..7 {
            let t = i as f32 / 7.;
            let point = |s: f32| [sign * (0.21 + 0.99 * s), 0.09 + 0.21 * s, 0.12 - 0.34 * s];
            let vane = [sign * (0.41 + t * 0.97), -0.17 + 0.31 * t, -0.55 - 0.25 * t];
            let crease = [sign * (0.34 + t * 0.99), 0.13 + 0.23 * t, -0.29 - 0.22 * t];
            facet(point(t), vane, crease, if i % 2 == 0 { iron } else { gold });
            facet(point(t + 1. / 7.), crease, vane, ivory);
            facet(point(t), point(t + 1. / 7.), crease, ivory);
        }
    }
    finish_mesh(vertices, None)
}

fn finish_mesh(
    vertices: Vec<MeshVertex>,
    radiance: Option<[f32; 3]>,
) -> std::io::Result<MeshAsset3D> {
    let part = MeshPart {
        lighting: Default::default(),
        topology: MeshTopology::Triangles,
        vertices: 0..vertices.len(),
        material: 0,
        volume_inverse: None,
    };
    let material = MeshMaterial {
        point_size: 1.,
        line_width: 1.,
        opacity: 1.,
        opacity_texture: None,
        invert_opacity_map_value: false,
        shader: None,
        channels: Default::default(),
        vertex_colors: true,
        vertex_masks: Default::default(),
        cull_mode: if radiance.is_some() {
            MeshCullMode::None
        } else {
            Default::default()
        },
        depth_draw_mode: Default::default(),
        blend_mode: Default::default(),
        base_color: [1.; 4],
        alpha_mode: if radiance.is_some() {
            MeshAlphaMode::Blend
        } else {
            MeshAlphaMode::Opaque
        },
        base_texture: None,
        base_item: None,
        pbr: radiance.map(|emissive| MeshPbr {
            scattering: None,
            emissive,
            metallic: 0.18,
            roughness: 0.32,
            occlusion_strength: 1.,
            workflow: Default::default(),
            fresnel: Default::default(),
            anisotropy: None,
            surface_texture: None,
            height_map: None,
            iridescence: None,
            sheen: None,
            diffuse_transmission: None,
            specular_reflection: None,
            light_probe: None,
            separate_surface_maps: None,
            emissive_texture: None,
            occlusion_texture: None,
            normal_map: None,
            clearcoat: None,
            dielectric: None,
            transmission: None,
        }),
    };
    let mesh = Mesh3D::imported(vertices, Vec::new(), vec![part], vec![material])
        .map_err(std::io::Error::other)?;
    Ok(MeshAsset3D::new(MeshAsset::Static(mesh)))
}

/// Build once per shape and reuse the immutable vertex buffers across casts.
/// Geometry lives in a unit disc. The scene expands it at the simulation clock,
/// so pause, replay and an isolated Studio frame all sample the same instant.
pub fn spell_mesh(kind: i64) -> std::io::Result<MeshAsset3D> {
    use std::f32::consts::TAU;
    let mut vertices = Vec::new();
    let glow = match kind {
        2 | 9 => [3.7, 0.86, 0.08],
        3 => [0.12, 2.5, 1.65],
        4 => [0.16, 1.35, 3.9],
        6 | 8 | 11 => [0.55, 2.1, 0.13],
        7 => [0.22, 0.64, 2.9],
        10 => [1.1, 0.32, 3.5],
        _ => return Err(std::io::Error::other("Unknown spell geometry")),
    };
    let point = |angle: f32, r: f32, y: f32, alpha: f32| {
        let (s, c) = angle.sin_cos();
        MeshVertex {
            position: [c * r, y, s * r],
            normal: [c * 0.6, 0.8, s * 0.6],
            uv: [0., 0.],
            uv1: [0., 0.],
            color: [0.36 * alpha, 0.48 * alpha, 0.57 * alpha, alpha],
        }
    };
    // Vary the envelope deterministically. Separate the spokes from the
    // spiral strips so that the target beneath the centre stays readable.
    let count = match kind {
        4 | 10 => 18,
        6 => 9,
        7 => 12,
        _ => 32,
    };
    for i in 0..count {
        let a = TAU * (i as f32) / count as f32;
        let noise = (a * 37.1).sin() * 0.5 + 0.5;
        let r = 0.52 + noise * 0.39;
        let h = 0.31 + noise * 0.65;
        if matches!(kind, 4 | 10) {
            // Ice splinters have overlapping pale and dark facets.
            let base = point(a, r * 0.72, 0., 0.17);
            let tip = point(a + 0.024, r, h, 0.95);
            let ridge = point(a, r * 0.96, 0.23 * h, 0.72);
            for side in [-1., 1.] {
                let edge = point(a + side * 0.077, r * 0.84, 0.12 * h, 0.42 + side * 0.24);
                vertices.extend([base, edge, ridge, ridge, edge, tip]);
            }
        } else if matches!(kind, 2 | 9) {
            // Short, off-axis sparks emerge at different radii. A few
            // wider veils catch the glow between the bright cores.
            let offset = (noise - 0.5) * 0.14;
            let angle = a + offset;
            let apex = h * (0.16 + 0.58 * (a * 13.6).cos().abs());
            let width = 0.006 + noise * 0.019;
            vertices.extend([
                point(a, r * (0.44 + 0.41 * noise), apex * 0.36, 0.),
                point(angle - width, r, apex, 0.61),
                point(angle + width, r, apex, 0.91),
                point(angle - width, r, apex, 0.61),
                point(angle, r + 0.045, apex + 0.025, 1.),
                point(angle + width, r, apex, 0.91),
            ]);
            if i % 3 == 0 {
                vertices.extend([
                    point(angle - 0.09, 0.13, 0.04, 0.11),
                    point(angle + 0.14, 0.22, 0.03, 0.29),
                    point(a + 0.27, r * 0.76, apex, 0.),
                ]);
            }
            for n in 0..3 {
                let seed = (a * 53. + n as f32 * 7.17).sin();
                let drift = angle + seed * 0.26;
                let d = 0.56 + 0.48 * seed;
                let lift = 0.13 + apex * (0.81 + 0.3 * seed);
                let w = 0.014 + 0.013 * noise;
                vertices.extend([
                    point(drift - w, d, lift, 0.27),
                    point(drift, d + w, lift + w, 0.85),
                    point(drift + w, d, lift, 0.5),
                ]);
            }
        } else {
            let curve = |t: f32, edge: f32| {
                let (angle, rad, height) = match kind {
                    6 => (a + t * 1.52, 0.88 - 0.69 * t, t * h),
                    7 => (a + 0.67 * t, (1. - t * t).sqrt() * 0.94, t),
                    8 => (a + 2.1 * t, r * (0.36 + 0.62 * t), 0.22 * h + t * 0.28),
                    _ => (a + 0.85 * t, r * (1. - 0.39 * t), h * t),
                };
                let width = if kind == 6 { 0.076 } else { 0.017 };
                point(
                    angle + width * edge * (1. - t),
                    rad,
                    height,
                    (1. - t * t) * (0.42 + 0.26 * edge),
                )
            };
            for step in 0..12 {
                let u = step as f32 / 12.;
                let v = (step + 1) as f32 / 12.;
                vertices.extend([
                    curve(u, -1.),
                    curve(u, 1.),
                    curve(v, -1.),
                    curve(v, -1.),
                    curve(u, 1.),
                    curve(v, 1.),
                ]);
            }
        }
    }
    // Short curling arcs at the edge fade at both ends.
    for arm in 0..5 {
        let edge = |t: f32, w: f32| {
            point(
                arm as f32 * TAU / 5. + t * 1.11,
                0.91 + t * 0.085 + w * 0.015,
                0.05 + 0.11 * t,
                (t * TAU * 0.5).sin().max(0.) * 0.65,
            )
        };
        for step in 0..20 {
            let a = step as f32 / 20.;
            let b = (step + 1) as f32 / 20.;
            vertices.extend([
                edge(a, 0.),
                edge(a, 1.),
                edge(b, 0.),
                edge(b, 0.),
                edge(a, 1.),
                edge(b, 1.),
            ]);
        }
    }
    finish_mesh(vertices, Some(glow))
}
