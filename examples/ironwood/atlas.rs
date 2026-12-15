//! Top-down workshop drawing. The river, bridge spans and contour lines
//! use the same functions as collision and visibility in the battle.
use crate::{
    battle::Pos,
    frontier::{BANK, BRIDGES, LIMIT_X, LIMIT_Z, channel},
    maps,
    skirmish::Side,
    terrain,
};
use std::sync::LazyLock;
use xrack_game::{
    map::Placement,
    terrain::{Surface, Terrain},
};
use xrack_runtime::{Image, LoadedImage};
const W: usize = 1800;
const H: usize = 1080;
const SCALE: f64 = 30.;
type Color = [u8; 3];
fn shade(c: Color, d: f64) -> Color {
    c.map(|v| (f64::from(v) * d) as u8)
}
static GROUND: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut pixels = Vec::with_capacity(W * H * 4);
    for y in 0..H {
        let z = (y as f64 - H as f64 * 0.5) / SCALE;
        let mid = channel(z);
        let span = BRIDGES
            .iter()
            .find(|(center, width)| (z - center).abs() <= *width);
        for x in 0..W {
            let a = (x as f64 - W as f64 * 0.5) / SCALE;
            let river = (a - mid).abs();
            let height = terrain::elevation(Pos(a, z));
            let grain = ((x * 113 + y * 37 + x * y * 23) % 71) as f64 / 670. - 0.05;
            let texture = 1.
                + grain
                + (a * 2.83 + z).sin() * (z * 2.72 - a).cos() * 0.055
                + (a * 0.54 + z).cos() * 0.045;
            let rgb = if let Some(&(center, width)) = span
                && river < 1.65
            {
                if (z - center).abs() > width - 0.15 {
                    [227, 194, 127]
                } else if x % 11 < 2 {
                    [91, 66, 45]
                } else {
                    [166, 123, 74]
                }
            } else if river < BANK {
                let light = (a * 29. + z * 10.).sin() * (z * 14.).sin() * 0.12;
                shade([44, 105, 123], 0.87 + light + 0.38 * river)
            } else if river < BANK + 0.13 {
                [188, 176, 116]
            } else if river < BANK + 0.38 {
                [117, 119, 81]
            } else if height > 0.04 {
                let ramp = if (height * 3.).fract() < 0.085 {
                    0.70
                } else {
                    1.
                };
                let slope = terrain::elevation(Pos(a + 0.09, z + 0.09)) - height;
                shade([110, 123, 81], (0.96 + height * 0.12 + slope * 1.6) * ramp)
            } else if (z - 0.96 * (a * 0.32).sin()).abs() < 0.7
                || (z.abs() - 10.).abs() < 0.43 && a.abs() < 11.
            {
                [142, 126, 83]
            } else {
                [77, 105, 77]
            };
            let edge = if a.abs() > LIMIT_X || z.abs() > LIMIT_Z {
                0.50
            } else {
                1.
            };
            pixels.extend(shade(rgb, texture * edge));
            pixels.push(255);
        }
    }
    pixels
});

// Only soften the visual boundary. Collision uses the exact water cells.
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

fn raster(t: &Terrain, preview: bool) -> Vec<u8> {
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
            if preview {
                let h = t.elevation(p);
                gain *= 0.91 + 0.10 * h + 1.75 * (t.elevation([x + 0.08, z + 0.08]) - h);
                if h.abs() > 0.02 && (h * 3.).fract().abs() < 0.09 {
                    gain *= 0.70
                }
                if x.abs() > LIMIT_X || z.abs() > LIMIT_Z {
                    gain *= 0.5
                }
            }
            rgba.extend(shade(color, gain));
            rgba.push(255);
        }
    }
    rgba
}

pub fn mesh(t: &Terrain) -> std::io::Result<xrack_runtime::MeshAsset3D> {
    t.textured_mesh([W as u32, H as u32], raster(t, false))
}

#[derive(Default)]
pub struct Backdrop(Option<(Terrain, Vec<u8>)>);
impl Backdrop {
    fn background(&mut self, grid: Option<&Terrain>) -> Vec<u8> {
        let Some(t) = grid else { return GROUND.clone() };
        if let Some((old, pixels)) = &self.0
            && old == t
        {
            return pixels.clone();
        }
        let pixels = raster(t, true);
        self.0 = Some((t.clone(), pixels.clone()));
        pixels
    }
}

struct Ink(Vec<u8>);
impl Ink {
    fn plot(&mut self, x: i32, y: i32, r: i32, color: Color, inside: impl Fn(i32, i32) -> bool) {
        for dy in -r..=r {
            for dx in -r..=r {
                if !(0..W as i32).contains(&(x + dx))
                    || !(0..H as i32).contains(&(y + dy))
                    || !inside(dx, dy)
                {
                    continue;
                }
                let i = ((x + dx) as usize + (y + dy) as usize * W) * 4;
                self.0[i..i + 3].copy_from_slice(&color);
            }
        }
    }
    fn disc(&mut self, x: i32, y: i32, r: i32, color: Color) {
        self.plot(x, y, r, color, |a, b| a * a + b * b <= r * r)
    }
    fn diamond(&mut self, x: i32, y: i32, r: i32, color: Color) {
        self.plot(x, y, r, color, |a, b| a.abs() + b.abs() <= r)
    }
    fn rect(&mut self, x: i32, y: i32, r: i32, color: Color) {
        self.plot(x, y, r, color, |_, _| true)
    }
    fn marker(&mut self, p: Pos, kind: &str, side: Side, selected: bool) {
        let (x, y) = (
            (W as f64 * 0.5 + p.0 * SCALE).round() as i32,
            (H as f64 * 0.5 + p.1 * SCALE).round() as i32,
        );
        let ink = [16, 28, 25];
        let ivory = [255, 238, 185];
        let team = if side == Side::West {
            [95, 199, 254]
        } else {
            [249, 119, 84]
        };
        if let Some(tier) = maps::tier(kind) {
            let color = [[123, 239, 171], [251, 177, 63], [255, 100, 72]][tier as usize];
            self.disc(x, y, 25, ink);
            self.disc(x, y, 22, color);
            self.disc(x, y, 17, [52, 40, 32]);
            for i in 0..=tier {
                self.disc(x + 10 * i32::from(i) - 5 * i32::from(tier), y, 4, color);
            }
        } else if maps::SITES.contains(&kind) {
            self.rect(x, y, 16, ink);
            self.rect(x, y, 14, ivory);
            self.rect(x, y, 10, [39, 48, 55]);
            self.diamond(x, y, 6, [203, 163, 87]);
        } else {
            match kind {
                "wood" => {
                    self.disc(x + 2, y + 3, 13, [34, 57, 43]);
                    self.disc(x, y, 12, [21, 63, 44]);
                    self.plot(x, y, 11, [79, 146, 78], |a, b| {
                        b <= 6 && a.abs() * 2 <= b + 11
                    });
                    self.plot(x, y, 8, [156, 192, 95], |a, b| {
                        b <= 3 && a <= 0 && a.abs() * 2 <= b + 9
                    });
                }
                "mine" => {
                    self.diamond(x, y, 25, ink);
                    self.diamond(x, y, 20, [248, 183, 53]);
                    self.diamond(x - 2, y - 3, 10, [255, 239, 156]);
                }
                "chest" => {
                    self.diamond(x, y, 17, [65, 30, 30]);
                    self.diamond(x, y, 13, [247, 141, 85]);
                    self.plot(x, y, 7, ivory, |a, b| a.abs() < 3 || b.abs() < 3);
                }
                "keep" => {
                    self.rect(x, y, 23, ink);
                    self.rect(x, y, 20, team);
                    self.rect(x, y, 15, ink);
                    self.plot(x, y, 11, team, |a, b| {
                        b >= -3 || a.abs() >= 7 || a.abs() <= 2
                    });
                }
                "tower" => {
                    self.rect(x, y, 14, ink);
                    self.rect(x, y, 10, team);
                }
                "hero" => {
                    self.diamond(x, y, 20, ink);
                    self.diamond(x, y, 16, team);
                    self.diamond(x, y, 9, ivory);
                }
                _ => {
                    self.disc(x, y, 10, ink);
                    self.disc(x, y, 7, team);
                    if kind == "worker" {
                        self.disc(x, y, 4, ink);
                    }
                }
            }
        }
        if selected {
            self.plot(x, y, 32, ivory, |a, b| {
                (840..=1024).contains(&(a * a + b * b))
            });
        }
    }
}
pub fn render(
    world: &xrack_ecs::World,
    selected: &[u32],
    grid: Option<&Terrain>,
    backdrop: &mut Backdrop,
    path: &[Pos],
    reached: bool,
) -> Image {
    let mut ink = Ink(backdrop.background(grid));
    for (_, point) in world.ordered::<Placement>() {
        for side in Side::ALL {
            ink.marker(
                side.position(maps::position(point)),
                &point.kind,
                side,
                selected.contains(&point.id),
            );
        }
    }
    for (i, p) in path.iter().enumerate() {
        let (x, y) = (
            (W as f64 * 0.5 + p.0 * SCALE).round() as i32,
            (H as f64 * 0.5 + p.1 * SCALE).round() as i32,
        );
        let r = if i == 0 || i + 1 == path.len() { 14 } else { 5 };
        ink.disc(x, y, r + 2, [13, 41, 46]);
        ink.disc(
            x,
            y,
            r,
            if reached {
                [130, 255, 237]
            } else {
                [255, 159, 75]
            },
        );
    }
    LoadedImage::from_rgba8([W as u32, H as u32], ink.0)
        .map(Image::Loaded)
        .unwrap_or_default()
}

// Low-poly clockwork bird. The keel, gilded spars, fan tail and overlapping
// flight feathers share one mesh. Vertex normals keep the facets crisp.
pub fn wing_mesh() -> std::io::Result<xrack_runtime::MeshAsset3D> {
    use xrack_runtime::{
        MeshAsset3D,
        scene3d::{
            Mesh3D, MeshAlphaMode, MeshAsset, MeshMaterial, MeshPart, MeshTopology, MeshVertex,
        },
    };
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
        cull_mode: Default::default(),
        depth_draw_mode: Default::default(),
        blend_mode: Default::default(),
        base_color: [1.; 4],
        alpha_mode: MeshAlphaMode::Opaque,
        base_texture: None,
        base_item: None,
        pbr: None,
    };
    let mesh = Mesh3D::imported(vertices, Vec::new(), vec![part], vec![material])
        .map_err(std::io::Error::other)?;
    Ok(MeshAsset3D::new(MeshAsset::Static(mesh)))
}
