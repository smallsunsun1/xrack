//! Reference integrator data shared by query, compute and skinned geometry.
use super::{
    PATH,
    scene::{Scene, floats},
};
use xrack_runtime::scene3d::MeshMaterial;

pub(super) fn enabled() -> bool {
    super::settings().flags & PATH != 0
}

// These bits describe records actually present in the sparse table.
// Keep them with the buffer when a new pose reuses the same UV stream.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Features {
    pub textures: bool,
    pub clearcoat: bool,
    pub anisotropy: bool,
    pub sheen: bool,
    pub iridescence: bool,
}

// Check all potentially visible surfaces, including secondary rays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Shading {
    Plain,
    Surface { opaque: bool, features: Features },
}

impl Shading {
    pub fn classify(
        materials: impl Iterator<Item = (f32, [f32; 3])>,
        maps: Option<Features>,
    ) -> Self {
        let mut plain = maps.is_none();
        for (transmission, emission) in materials {
            if transmission != 0. {
                return Self::Surface {
                    opaque: false,
                    features: maps.unwrap_or_default(),
                };
            }
            plain &= emission == [0.; 3];
        }
        if plain {
            Self::Plain
        } else {
            Self::Surface {
                opaque: true,
                features: maps.unwrap_or_default(),
            }
        }
    }

    /// Share only the optional layer code. Opaque, textured and plain
    /// paths retain their fast paths. Record flags select each lobe.
    pub fn program(self, shared_layers: bool) -> Self {
        if let Self::Surface {
            opaque,
            features: f,
        } = self
            && shared_layers
            && (f.clearcoat || f.anisotropy || f.sheen || f.iridescence)
        {
            Self::Surface {
                opaque,
                features: Features {
                    textures: f.textures,
                    clearcoat: true,
                    anisotropy: true,
                    sheen: true,
                    iridescence: true,
                },
            }
        } else {
            self
        }
    }

    pub fn features(self) -> Features {
        match self {
            Self::Surface { features, .. } => features,
            Self::Plain => Features::default(),
        }
    }

    pub fn opaque(self) -> bool {
        !matches!(self, Self::Surface { opaque: false, .. })
    }
}

#[test]
fn shader_selection_retains_transmission_emitters_and_sparse_color_tables() {
    let empty = (0., [0.; 3]);
    let emitter = (0., [0., 1., 0.]);
    let glass = (0.7, [0.; 3]);
    let plain = Shading::classify([empty].into_iter(), None);
    assert_eq!(plain, Shading::Plain);
    let mesh_light = Shading::classify([empty, emitter].into_iter(), None);
    let colors = Shading::classify([empty].into_iter(), Some(Features::default()));
    assert_ne!(plain, colors);
    assert_eq!(mesh_light, colors);
    let mut materials = std::collections::HashSet::from([plain]);
    for mask in 0..32 {
        let f = Features {
            textures: mask & 1 != 0,
            clearcoat: mask & 2 != 0,
            anisotropy: mask & 4 != 0,
            sheen: mask & 8 != 0,
            iridescence: mask & 16 != 0,
        };
        let solid = Shading::classify([empty, emitter].into_iter(), Some(f));
        let transparent = Shading::classify([empty, emitter, glass].into_iter(), Some(f));
        assert!(solid.opaque() && !transparent.opaque());
        for shading in [solid, transparent] {
            assert_eq!(shading.features(), f);
            assert!(materials.insert(shading));
        }
    }
    assert_eq!(materials.len(), 65);
    let mut programs = std::collections::HashSet::new();
    for material in materials {
        assert_eq!(material.program(false), material);
        let shared = material.program(true);
        assert_eq!(shared.opaque(), material.opaque());
        assert_eq!(shared.features().textures, material.features().textures);
        assert_eq!(shared.program(true), shared);
        let f = material.features();
        if !(f.clearcoat || f.anisotropy || f.sheen || f.iridescence) {
            assert_eq!(shared, material);
        } else {
            let enabled = shared.features();
            assert!(
                enabled.clearcoat && enabled.anisotropy && enabled.sheen && enabled.iridescence
            );
        }
        programs.insert(shared);
    }
    assert_eq!(programs.len(), 9);
}

// The acceleration geometry uses XYZ only. Each spare W lane holds
// one emission channel and an octahedral vertex normal. Pack scalar PBR factors in the existing fourth color word.
// The positive exponent stays finite and normal even for zero roughness.
pub(super) fn material(m: Option<&MeshMaterial>) -> ([f32; 4], [f32; 3]) {
    let mut c = m.map_or([1.; 4], |v| v.base_color);
    let pbr = m.and_then(|v| v.pbr.as_ref());
    c[3] = pbr.map_or(0.8, |p| p.roughness);
    if !enabled() {
        return (c, [0.; 3]);
    }
    let metallic = pbr.map_or(0., |p| p.metallic);
    let transmission = pbr
        .and_then(|p| p.transmission.as_ref())
        .map_or(0., |t| t.factor);
    let ior = pbr
        .and_then(|p| p.dielectric.as_ref())
        .map_or(1.5, |d| d.ior);
    c[3] = pack(c[3], metallic, transmission, ior);
    if m.is_some() && pbr.is_none() {
        // IOR codes end at 121. An unlit material carries its own radiance.
        c[3] = f32::from_bits((c[3].to_bits() & 0x00ff_ffff) | (125 << 24));
    }
    (c, pbr.map_or([0.; 3], |p| p.emissive))
}

fn pack(roughness: f32, metal: f32, transmission: f32, ior: f32) -> f32 {
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    let index = 1 + ((ior.clamp(1., 4.) - 1.) * 40.).round() as u32;
    f32::from_bits(
        byte(roughness) | (byte(metal) << 8) | (byte(transmission) << 16) | (index << 24),
    )
}

// A positive, normal exponent prevents drivers from flushing a packed
// black channel to zero. Code 0 requests the geometric normal.
pub(super) fn vertex_data(emission: f32, normal: Option<[f32; 3]>) -> f32 {
    let radiance = (emission.max(0.) + 1. / 65536.).to_bits() & 0xffff0000;
    let Some([x, y, z]) = normal else {
        return f32::from_bits(radiance);
    };
    let len = x.abs() + y.abs() + z.abs();
    if len < 1e-8 || !len.is_finite() {
        return f32::from_bits(radiance);
    }
    let [x, y] = [x / len, y / len];
    let pair = if z >= 0. {
        [x, y]
    } else {
        [(1. - y.abs()) * x.signum(), (1. - x.abs()) * y.signum()]
    };
    let [u, v] = pair.map(|a| ((a * 0.5 + 0.5) * 254.).round() as u32 + 1);
    f32::from_bits(radiance | (v << 8) | u)
}
const MAX_AREA: usize = 32;
type Emitter = [[f32; 4]; 4];

fn power(tri: &Emitter) -> f32 {
    let [a, b, c, [r, g, blue, _]] = *tri;
    let x = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let y = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let twice_area = [
        x[1] * y[2] - x[2] * y[1],
        x[2] * y[0] - x[0] * y[2],
        x[0] * y[1] - x[1] * y[0],
    ];
    0.5 * twice_area.iter().map(|v| v * v).sum::<f32>().sqrt()
        * (r * 0.2126 + g * 0.7152 + blue * 0.0722)
}

// A fixed-size stratified draw from the emitted power CDF. Subdividing
// a lamp must not give it more samples than an equally bright quad.
fn stratify(cdf: &[(f64, Emitter)], frame: u32) -> [Emitter; MAX_AREA] {
    let mut samples = [[[0.; 4]; 4]; MAX_AREA];
    let Some(&(total, _)) = cdf.last() else {
        return samples;
    };
    let mut state = u64::from(frame) + 1;
    for (i, entry) in samples.iter_mut().enumerate() {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let u = (state >> 32) as f64 / 4294967296.;
        let target = total * (i as f64 + u) / MAX_AREA as f64;
        let slot = cdf
            .partition_point(|&(v, _)| v <= target)
            .min(cdf.len() - 1);
        *entry = cdf[slot].1;
    }
    samples
}

/// Expected old UV minus current UV for an unmoving surface. Raster offsets
/// use NDC, while a texture has its origin at the top left.
pub(super) fn history_shift(previous: [f32; 2], current: [f32; 2]) -> Option<[f32; 2]> {
    (previous != current).then_some([
        (previous[0] - current[0]) * 0.5,
        (current[1] - previous[1]) * 0.5,
    ])
}

#[test]
fn path_reprojection_separates_subpixel_jitter_from_real_camera_motion() {
    let old = [-0.5 / 2560., -0.5 / 1440.];
    let new = old.map(|v| -v);
    assert_eq!(history_shift(old, old), None);
    let forward = history_shift(old, new).unwrap();
    assert_eq!(forward, [-0.5 / 2560., 0.5 / 1440.]);
    assert_eq!(history_shift(new, old), Some(forward.map(|v| -v)));
    // The residual after compensating the raster shift is measured in pixels.
    let movement = (forward[0] + 4. / 2560. - forward[0]) * 2560.;
    assert!((movement - 4.).abs() < 1e-5);
}

pub(super) fn append_emitters(
    out: &mut Vec<u8>,
    scene: &Scene,
    frame: u32,
    shift: Option<[f32; 2]>,
) -> usize {
    let mut cdf = Vec::new();
    let mut total = 0.;
    let mut count = 0usize;
    if enabled() {
        for (object, world, _) in scene.visible_instances() {
            if !object
                .mesh
                .materials()
                .iter()
                .any(|m| m.pbr.as_ref().is_some_and(|p| p.emissive != [0.; 3]))
            {
                continue;
            }
            for (tri, material) in object.ray_section_triangles(true) {
                let Some(p) = material.and_then(|m| m.pbr.as_ref()) else {
                    continue;
                };
                if p.emissive == [0.; 3] {
                    continue;
                }
                let mut light = [[0.; 4]; 4];
                for (i, [x, y, z]) in tri.into_iter().enumerate() {
                    for (j, [a, b, c, d]) in world.into_iter().enumerate() {
                        light[i][j] = a * x + b * y + c * z + d;
                    }
                }
                light[3][..3].copy_from_slice(&p.emissive);
                let weight = power(&light);
                if weight > 0. && weight.is_finite() {
                    total += f64::from(weight);
                    cdf.push((total, light));
                    count += 1;
                    // Instanced lights can far outnumber unique BLAS faces.
                    // Bound temporary storage, keeping each stratum's mass.
                    if cdf.len() == 4096 {
                        let batch = stratify(&cdf, frame.wrapping_add(count as u32));
                        cdf.clear();
                        for (idx, sample) in batch.into_iter().enumerate() {
                            cdf.push((total * (idx + 1) as f64 / MAX_AREA as f64, sample));
                        }
                    }
                }
            }
        }
    }
    let [du, dv] = shift.unwrap_or_default();
    floats(out, [total as f32, f32::from(shift.is_some()), du, dv]);
    floats(out, stratify(&cdf, frame).into_iter().flatten().flatten());
    count
}

#[test]
fn area_samples_follow_world_area_and_radiance() {
    let mut a = [[0.; 4]; 4];
    a[1][0] = 2.;
    a[2][1] = 1.;
    a[3] = [1.; 4];
    let mut b = a;
    b[1][0] *= 1.5;
    b[3] = [2.; 4];
    assert_eq!(power(&a), 1.);
    assert_eq!(power(&b), 3.);
    for f in 0..20 {
        let samples = stratify(&[(1., a), (4., b)], f);
        assert_eq!(samples.iter().filter(|&&t| t == a).count(), 8);
    }
    b[2][1] = 0.;
    assert_eq!(power(&b), 0.);
    assert_eq!(stratify(&[], 0), [[[0.; 4]; 4]; MAX_AREA]);
}

#[test]
fn packed_pbr_factors_are_finite_and_round_trip() {
    for (r, m, t, n) in [(0., 0., 0., 1.), (0.05, 0., 1., 1.5), (1., 1., 1., 4.)] {
        let packed = pack(r, m, t, n);
        assert!(packed.is_normal());
        let bits = packed.to_bits();
        for (k, v) in [r, m, t].into_iter().enumerate() {
            assert!((((bits >> (8 * k)) & 255) as f32 / 255. - v).abs() < 0.002);
        }
        assert_eq!(1. + ((bits >> 24) - 1) as f32 / 40., n);
    }
}

#[test]
fn vertex_words_preserve_black_and_separate_missing_normals() {
    let a = vertex_data(0., Some([0., 0., 1.]));
    assert!(a.is_normal());
    assert_eq!(a.to_bits() & 0xffff, 0x8080);
    assert_eq!(vertex_data(0., None).to_bits() & 0xffff, 0);
    let b = vertex_data(6., Some([1., 0., 0.]));
    assert_eq!(
        f32::from_bits(b.to_bits() & 0xffff0000) - 1. / 65536.,
        6. - 1. / 65536.
    );
}

// Path mode has no world-radiance writes. Use the first four words
// of the unused destination buffer for diagnostics on explicit request.
pub(super) fn audit(
    d: &wgpu::Device,
    e: &mut wgpu::CommandEncoder,
    source: &wgpu::Buffer,
    frame: u32,
) {
    let buffer = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Path replay audit"),
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    e.copy_buffer_to_buffer(source, 0, &buffer, 0, 16);
    let read = buffer.clone();
    e.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |result| {
        if result.is_ok()
            && let Ok(bytes) = read.slice(..).get_mapped_range()
            && let [primary, cached, temporal, spatial] = bytes.as_chunks::<4>().0
        {
            eprintln!(
                "XRack PT audit frame={frame} primary={} cache_hits={} temporal={} spatial={}",
                u32::from_le_bytes(*primary),
                u32::from_le_bytes(*cached),
                u32::from_le_bytes(*temporal),
                u32::from_le_bytes(*spatial)
            );
        }
    });
}
