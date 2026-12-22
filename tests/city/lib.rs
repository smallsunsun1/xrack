//! Deterministic urban render workload. No input, game rules or networking.
use xrack_renderer_wgpu::gpu_world::*;
mod mesh;

pub const POPULATION: usize = 100_000;
pub const LIGHTS: usize = 128;

/// Enhanced lighting keeps the exact per-pixel fallback for uncertain rays.
/// Zero selects the no-cache reference for memory and image comparisons.
pub fn parse_shadow_bins(value: &str) -> Result<u8, String> {
    value
        .parse::<u8>()
        .ok()
        .filter(|&n| n == 0 || (4..=16).contains(&n))
        .ok_or_else(|| "Use 0 for direct traversal or 4 through 16 for shadow bounds".to_owned())
}
pub fn shadow_bins(explicit: Option<u8>, enhanced: bool, alternate: bool) -> Option<u8> {
    explicit
        .or_else(|| (enhanced && !alternate).then_some(12))
        .filter(|&n| n != 0)
}

pub struct City {
    pub groups: Vec<Group>,
}
pub struct Group {
    pub kind: Kind,
    pub name: &'static str,
    pub gpu: GpuWorld,
    pub triangles: Vec<usize>,
    pub frame: Frame,
}
fn tint(rgb: Float3, metallic: f32, roughness: f32) -> WorldMaterial {
    WorldMaterial {
        albedo: rgb,
        pbr: Some(MetallicRoughness {
            metallic,
            roughness,
        }),
        ..Default::default()
    }
}
fn matte(rgb: Float3) -> WorldMaterial {
    tint(rgb, 0., 0.75)
}
fn lamp(emission: Float3) -> WorldMaterial {
    WorldMaterial {
        emission,
        ..matte([0.11, 0.15, 0.2])
    }
}
#[derive(Clone, Copy)]
pub enum Kind {
    Car,
    Near,
    Crowd,
    Tower,
    Tree,
    Bed(u8),
}
fn random(mut v: u32) -> f32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846ca68b);
    ((v ^ (v >> 16)) >> 8) as f32 / 16777216.
}
impl Kind {
    fn setup(self) -> (&'static str, u32, u8, Vec<f32>, f32) {
        match self {
            Self::Car => ("traffic", 500, 0, vec![52.], 2.5),
            Self::Near => ("pedestrians", 12, 0, vec![], 1.96),
            Self::Crowd => ("crowd", 1012, 1, vec![105., 44.], 1.96),
            Self::Tower => ("towers", 768, 0, vec![365., 202.], 38.),
            Self::Tree => ("trees", 2048, 0, vec![160., 53.], 7.4),
            Self::Bed(i) => (
                if i == 0 { "west_garden" } else { "east_garden" },
                48080,
                0,
                vec![18., 6.],
                0.55,
            ),
        }
    }
    pub fn register(self, prefix: &str) -> Result<GpuWorld, String> {
        self.register_capacity(prefix, self.setup().1)
    }
    pub fn register_capacity(self, prefix: &str, capacity: u32) -> Result<GpuWorld, String> {
        Ok(self.geometry(prefix, capacity)?.0)
    }
    fn geometry(self, prefix: &str, count: u32) -> Result<(GpuWorld, Vec<usize>), String> {
        let (name, _, base, levels, _) = self.setup();
        let animated = matches!(self, Self::Near | Self::Crowd);
        let make = |detail| match self {
            Self::Near | Self::Crowd => mesh::pedestrian(detail),
            Self::Car => mesh::car(detail),
            Self::Tower => mesh::tower(detail),
            Self::Tree => mesh::tree(detail),
            Self::Bed(_) => mesh::grass(detail),
        };
        let surfaces = match self {
            Self::Car => vec![
                tint([0.28, 0.41, 0.68], 0.35, 0.27),
                tint([0.065, 0.1, 0.16], 0.32, 0.19),
                matte([0.04; 3]),
                lamp([1., 0.72, 0.39]),
            ],
            Self::Near | Self::Crowd => vec![
                matte([0.94, 0.76, 0.61]),
                matte([0.076, 0.105, 0.165]),
                matte([0.053, 0.046, 0.041]),
                matte([0.85, 0.54, 0.36]),
                matte([0.048, 0.026, 0.021]),
                matte([0.72, 0.24, 0.085]),
                tint([0.92, 0.84, 0.65], 0.6, 0.32),
            ],
            Self::Tower => vec![
                matte([0.36, 0.44, 0.53]),
                tint([0.56, 0.59, 0.66], 0.28, 0.53),
                tint([0.13, 0.24, 0.34], 0.32, 0.24),
                lamp([0.94, 0.58, 0.22]),
                lamp([0.24, 0.48, 0.73]),
            ],
            Self::Tree => vec![
                matte([0.22, 0.115, 0.057]),
                matte([0.065, 0.28, 0.089]),
                matte([0.115, 0.37, 0.135]),
                matte([0.25, 0.45, 0.12]),
            ],
            Self::Bed(_) => vec![matte([0.15, 0.38, 0.085]), matte([0.4, 0.5, 0.1])],
        };
        let mut spans = vec![];
        let vertices = make(base).finish(0, &mut spans);
        let mut triangles = vec![vertices.len() / 3];
        let lods = levels
            .into_iter()
            .enumerate()
            .map(|(i, below_pixels)| {
                let vertices = make(base + i as u8 + 1).finish(i as u32 + 1, &mut spans);
                triangles.push(vertices.len() / 3);
                GeometryLod {
                    below_pixels,
                    vertices,
                }
            })
            .collect();
        let batch = Batch {
            capacity: count,
            vertices,
            skin: if animated {
                mesh::gait()
            } else {
                Skin::Baked {
                    joints: 1,
                    palette: vec![Joint::default()],
                }
            },
            volume: Volume {
                origin: [-32., -2., -58.],
                size: [48, 20, 48],
                spacing: 1.35,
                bounces: 3,
                reflectance: 0.69,
            },
            texture: VirtualTexture {
                edge: 1,
                side: 1,
                slots: 2,
                uploads_per_frame: 1,
                root: vec![255; 4],
            },
        };
        let gpu = GpuWorld::register_scene(
            &format!("{prefix}/{name}"),
            batch,
            GpuScene {
                lods,
                include_view: false,
                light_levels: 2,
                ..Default::default()
            },
            |_| Ok(None),
        )?;
        gpu.set_native_shadows(true)?;
        gpu.set_single_sided(!matches!(self, Self::Bed(_)))?;
        gpu.set_light_group(Some(prefix))?;
        gpu.set_materials(surfaces, &spans)?;
        if triangles.len() > 1 {
            gpu.set_voxel_lod((triangles.len() - 1) as u8)?;
        }
        Ok((gpu, triangles))
    }
    pub fn radius(self) -> f32 {
        self.setup().4
    }
    pub fn seed(self) -> Frame {
        let (_, count, _, _, radius) = self.setup();
        let animated = matches!(self, Self::Near | Self::Crowd);
        let mut frame = Frame {
            ambient: [0.43, 0.52, 0.68],
            indirect_gain: 0.48,
            history: 0.,
            ..Default::default()
        };
        for i in 0..count {
            let seed = i + if let Self::Bed(1) = self { 70000 } else { 0 };
            let rand = |k| random(seed * 13 + k);
            let (x, depth, scale, yaw) = match self {
                Self::Car => {
                    let sign = if i % 2 == 0 { 1. } else { -1. };
                    (
                        sign * (5.5 + (i / 2 % 4) as f32 * 3.),
                        12. + (i / 8) as f32 * 6.,
                        1.,
                        if sign > 0. { 0. } else { std::f32::consts::PI },
                    )
                }
                Self::Near => {
                    let points = [
                        (-1.4, 5.8),
                        (1.95, 6.7),
                        (0.45, 8.4),
                        (-2.8, 9.5),
                        (3., 10.8),
                        (-0.7, 12.),
                        (1.2, 13.),
                        (-1.7, 16.),
                        (2.1, 17.),
                        (0., 19.),
                        (-3., 20.),
                        (3., 21.),
                    ];
                    let (x, d) = points[i as usize];
                    (
                        x,
                        d,
                        0.95 + rand(1) * 0.12,
                        if i % 3 == 0 { 3.42 } else { rand(4) - 0.5 },
                    )
                }
                Self::Crowd => {
                    let d = 23. + (i / 6) as f32 * 1.98 + rand(3) * 1.1;
                    (
                        -3.15 + (i % 6) as f32 * 1.18 + rand(4) * 0.46,
                        d,
                        0.9 + rand(1) * 0.24,
                        if i % 2 == 0 { 0.12 } else { 3.26 },
                    )
                }
                Self::Tower => {
                    // Two facing blocks flanking a central avenue.
                    let row = (i / 32) as f32;
                    let column = ((i / 2) % 16) as f32;
                    let width = if column == 0. {
                        0.86 + rand(0) * 0.59
                    } else {
                        0.85 + rand(1) * 0.68
                    };
                    (
                        (if i % 2 == 0 { 1. } else { -1. }) * (25. + column * 18.),
                        41. + row * 18. + rand(3),
                        width,
                        0.,
                    )
                }
                Self::Tree => {
                    let d = 9. + (i / 2 % 64) as f32 * 5.85 + rand(0);
                    let side = if i % 2 == 0 { 1. } else { -1. };
                    let lane = (i / 128) as f32;
                    (
                        side * (7. + lane * 0.2 * d.min(70.) + rand(5)),
                        d,
                        0.68 + rand(4) * 0.66,
                        rand(6) * 6.28,
                    )
                }
                Self::Bed(j) => {
                    let d = 4.6 + rand(1) * 219.;
                    let side = if j == 0 { -1. } else { 1. };
                    (
                        side * (4. + rand(0) * (d * 0.39).min(14.)),
                        d,
                        0.43 + rand(5) * 1.15,
                        rand(3) * 6.28,
                    )
                }
            };
            let tint = if animated {
                [
                    [1., 0.52, 0.25],
                    [0.35, 0.65, 1.],
                    [1., 0.85, 0.64],
                    [0.2, 0.5, 0.42],
                    [0.88, 0.26, 0.17],
                ][i as usize % 5]
            } else {
                [
                    0.7 + rand(6) * 0.52,
                    0.72 + rand(7) * 0.38,
                    0.78 + rand(8) * 0.4,
                ]
            };
            let (s, c) = (yaw * 0.5).sin_cos();
            frame.actors.push(Actor {
                position: [x, 0., 8. - depth],
                orientation: [0., s, 0., c],
                scale,
                tint,
                radius,
                samples: if animated { 48 } else { 1 },
                fps: if animated { 29. + rand(7) * 13. } else { 0. },
                phase: if animated { rand(8) * 48. } else { 0. },
                ..Default::default()
            });
        }
        frame
    }
    fn create(self, prefix: &str) -> Result<Group, String> {
        let name = self.setup().0;
        let (gpu, triangles) = self.geometry(prefix, self.setup().1)?;
        let frame = self.seed();
        gpu.submit(frame.clone())?;
        Ok(Group {
            kind: self,
            name,
            gpu,
            triangles,
            frame,
        })
    }
}
pub fn lights(seconds: f32) -> Vec<PointLight> {
    (0..LIGHTS)
        .map(|i| {
            let phase = seconds * (0.51 + random(i as u32) * 0.91) + i as f32 * 2.39996;
            let (s, c) = phase.sin_cos();
            let z = 5. - (i / 4) as f32 * 3.75;
            let side = if i % 2 == 0 { 1. } else { -1. };
            let x = if i % 4 < 2 { 3.8 } else { 11.8 };
            PointLight {
                position: [side * x + 1.55 * s, 3.55 + 0.7 * c, z + 1.85 * c],
                radius: 8.6,
                power: if i % 4 < 2 {
                    [42., 27., 13.]
                } else {
                    [17., 33., 48.]
                },
            }
        })
        .collect()
}
impl City {
    pub fn new(prefix: &str) -> Result<Self, String> {
        let groups = [
            Kind::Near,
            Kind::Crowd,
            Kind::Tower,
            Kind::Tree,
            Kind::Bed(0),
            Kind::Bed(1),
        ]
        .into_iter()
        .map(|k| k.create(prefix))
        .collect::<Result<Vec<_>, _>>()?;
        if groups.iter().map(|g| g.frame.actors.len()).sum::<usize>() != POPULATION {
            return Err("unexpected city population".into());
        }
        Ok(Self { groups })
    }
    pub fn names(&self) -> Vec<String> {
        self.groups
            .iter()
            .map(|g| g.gpu.name().to_owned())
            .collect()
    }
    pub fn update(&mut self, t: f32) -> Result<(f64, f64), String> {
        self.update_lit(t, LIGHTS)
    }
    pub fn update_lit(&mut self, t: f32, count: usize) -> Result<(f64, f64), String> {
        if count > LIGHTS {
            return Err("light count exceeds the scene capacity".into());
        }
        let mut lights = lights(t);
        lights.truncate(count);
        for g in &mut self.groups {
            g.gpu.set_time(t)?;
            g.gpu.set_lights(&lights)?;
        }
        Ok((
            (t * 0.49).sin() as f64 * 1.65,
            (t * 0.68).sin() as f64 * 3.7,
        ))
    }
}

/// Offline proxy fixtures reuse the exact high-detail source mesh.
pub fn tower_vertices() -> Vec<Vertex> {
    mesh::tower(0).finish(0, &mut vec![])
}

/// Keep the deterministic offscreen fixture and the driving window on
/// identical material settings. Probe visibility remains opt-in.
#[derive(Clone, Copy)]
pub struct Effects {
    pub wind: bool,
    pub transmission: bool,
    pub sheen: bool,
    pub indirect: bool,
    pub soft_shadows: bool,
}
impl Effects {
    pub const ALL: Self = Self {
        wind: true,
        transmission: true,
        sheen: true,
        indirect: true,
        soft_shadows: true,
    };
    pub fn apply(self, gpu: &GpuWorld, kind: Option<Kind>, t: f32) -> Result<(), String> {
        let mut settings = SurfaceResponse::default();
        if self.indirect {
            settings.indirect_response = 0.95;
            gpu.set_indirect_history(0.65)?;
        }
        if matches!(kind, Some(Kind::Near | Kind::Crowd)) && self.sheen {
            settings.sheen = 0.35;
        }
        if self.soft_shadows {
            settings.light_radius = match kind {
                Some(Kind::Car) => 0.15,
                Some(Kind::Near | Kind::Crowd) => 0.2,
                _ => 0.,
            };
        }
        if matches!(kind, Some(Kind::Tree | Kind::Bed(_))) {
            if self.wind {
                let tree = matches!(kind, Some(Kind::Tree));
                settings.wind_xz = if tree { [0.12, 0.06] } else { [0.06, 0.03] };
                settings.bend_height = if tree { 6. } else { 0.4 };
                settings.wind_hz = 0.45;
                gpu.set_time(t)?;
            }
            if self.transmission {
                settings.transmission = 0.42;
            }
        }
        gpu.set_surface_response(settings)
    }
}
