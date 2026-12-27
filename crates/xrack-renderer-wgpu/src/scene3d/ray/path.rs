//! Reference integrator data shared by query, compute and skinned geometry.
use super::{
    PATH,
    scene::{Scene, floats},
};
use xrack_runtime::scene3d::MeshMaterial;

pub(super) fn enabled() -> bool {
    super::settings().flags & PATH != 0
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
/// The last uniform block holds up to 32 uniformly selected world triangles.
/// For larger meshes use reservoir sampling and compensate by the true count.
pub(super) fn append_emitters(
    out: &mut Vec<u8>,
    scene: &Scene,
    frame: u32,
    sun: [f32; 3],
) -> usize {
    let mut areas = [[[0f32; 4]; 4]; MAX_AREA];
    let mut count = 0usize;
    let mut state = u64::from(frame) + 1;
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
                if p.emissive == [0.; 3] || !tri.iter().flatten().all(|v| v.is_finite()) {
                    continue;
                }
                count += 1;
                let slot = if count <= MAX_AREA {
                    count - 1
                } else {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    ((u128::from(state) * count as u128) >> 64) as usize
                };
                if slot >= MAX_AREA {
                    continue;
                }
                for (i, [x, y, z]) in tri.into_iter().enumerate() {
                    for (j, [a, b, c, d]) in world.into_iter().enumerate() {
                        areas[slot][i][j] = a * x + b * y + c * z + d;
                    }
                }
                areas[slot][3][..3].copy_from_slice(&p.emissive);
            }
        }
    }
    floats(out, sun);
    floats(out, [count as f32]);
    floats(out, areas.into_iter().flatten().flatten());
    count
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
