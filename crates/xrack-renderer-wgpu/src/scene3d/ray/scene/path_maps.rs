//! Sparse material table for off-screen intersections. Keep the triangle
//! and BLAS layouts unchanged. Offsets in the shader are in 32-bit words.
use super::super::path::Features;
use super::path_mips::{Chains, Map};
use super::{Mesh, Rc, path_tangents, storage, w};
use std::collections::HashMap;
use xrack_runtime::scene3d::{
    MaterialChannel, MeshAnisotropy, MeshClearcoat, MeshImage, MeshIridescence, MeshMaterial,
    MeshSheen, MeshTexture, MeshWorkflow, TextureChannel, TextureFilter, TextureWrap,
};

fn wrap(mode: TextureWrap) -> u32 {
    match mode {
        TextureWrap::Clamp => 0,
        TextureWrap::Repeat => 1,
        TextureWrap::Mirror => 2,
    }
}

// Store optical depth per unit of travel, not a tint baked at a single
// thickness. The fourth word supplies a finite distance for an open shell
// whose transmitted ray reaches the environment without another hit.
fn extinction(material: &MeshMaterial) -> Option<[f32; 4]> {
    let volume = material.pbr.as_ref()?.volume()?;
    let distance = volume.attenuation_distance?;
    if !(volume.thickness > 0. && distance > 0. && distance.is_finite())
        || volume.attenuation_color == [1.; 3]
    {
        return None;
    }
    let [r, g, b] = volume
        .attenuation_color
        .map(|t| (-t.clamp(1e-30, 1.).log2() / distance).min(f32::MAX));
    Some([r, g, b, volume.thickness])
}

fn put(bytes: &mut Vec<u8>, word: u32) {
    bytes.extend_from_slice(&word.to_le_bytes());
}

pub(super) fn upload(
    d: &w::Device,
    meshes: &[Rc<Mesh>],
    count: usize,
) -> Option<(w::Buffer, Features)> {
    let limit = (96 << 20)
        .min(d.limits().max_storage_buffer_binding_size as usize)
        .min(d.limits().max_buffer_size as usize);
    encode(meshes, count, limit)
        .map(|(data, features)| (storage(d, "Path material maps", &data), features))
}

// A material stores five map descriptors (base, emissive, roughness,
// metalness, normal) and one for transmission. Each descriptor carries
// an independent sampler, UV set, channel and two rows of UV transform.
const MAPS: usize = 6;
const MATERIAL_WORDS: usize = 4 + 9 * MAPS;
// An optional extension follows the unchanged base descriptors. The
// high-level flags in word three are also consumed by path.wgsl.
const COAT_WORDS: usize = 7 + 9 * 3;
// Strength, the tangent-space rotation and a directional texture.
const BRUSH_WORDS: usize = 3 + 9;
// Each optical layer stores four factors and two independent map records.
const LAYER_WORDS: usize = 4 + 9 * 2;
const FACE_WORDS: usize = 16;
type Images = HashMap<*const MeshImage, u32>;

fn fabric(mat: &MeshMaterial) -> Option<&MeshSheen> {
    mat.pbr.as_ref()?.sheen.as_deref().filter(|s| s.is_active())
}

fn film(mat: &MeshMaterial) -> Option<&MeshIridescence> {
    mat.pbr
        .as_ref()?
        .iridescence
        .as_deref()
        .filter(|f| f.is_active())
}

fn brushing(mat: &MeshMaterial) -> Option<&MeshAnisotropy> {
    mat.pbr
        .as_ref()?
        .anisotropy
        .as_deref()
        .filter(|brush| brush.strength > 0.)
}

fn coating(mat: &MeshMaterial) -> Option<&MeshClearcoat> {
    mat.pbr
        .as_ref()?
        .clearcoat
        .as_ref()
        .filter(|coat| coat.amount > 0.)
}

fn coat_slots(coat: &MeshClearcoat) -> [Option<&MeshTexture>; 3] {
    [
        coat.amount_texture.as_ref(),
        coat.roughness_texture.as_ref(),
        coat.normal_map.as_ref().map(|n| &n.texture),
    ]
}

fn map_slots(mat: &MeshMaterial) -> [Option<&MeshTexture>; MAPS] {
    let p = mat.pbr.as_ref();
    let separate = p.and_then(|p| p.separate_surface_maps.as_deref());
    let mr = p.and_then(|p| p.surface_texture.as_ref());
    let glossy = p.is_some_and(|p| p.workflow == MeshWorkflow::SpecularGlossiness);
    [
        mat.base_texture.as_ref(),
        p.and_then(|p| p.emissive_texture.as_ref()),
        separate.and_then(|s| s.roughness.as_ref()).or(mr),
        separate
            .and_then(|s| s.metalness.as_ref())
            .or(if glossy { None } else { mr }),
        p.and_then(|p| p.normal_map.as_ref()).map(|n| &n.texture),
        p.and_then(|p| p.transmission.as_ref())
            .and_then(|x| x.texture.as_ref()),
    ]
}

fn map_channel(mat: &MeshMaterial, role: MaterialChannel) -> u32 {
    match mat.channels.channel(role) {
        TextureChannel::Red => 0,
        TextureChannel::Green => 1,
        TextureChannel::Blue => 2,
        TextureChannel::Alpha => 3,
        TextureChannel::Rgb => 4,
    }
}

fn channels(mat: &MeshMaterial, glossy: bool) -> [u32; MAPS] {
    use MaterialChannel as M;
    let channel = |role| map_channel(mat, role);
    [
        channel(M::BaseColor),
        channel(M::Emissive),
        channel(if glossy { M::Glossiness } else { M::Roughness }),
        channel(M::Metalness),
        4, // Tangent normals always use RGB, independent of the base map.
        channel(M::Transmission),
    ]
}

fn map_record(
    data: &mut Vec<u8>,
    images: &mut Images,
    limit: usize,
    t: &MeshTexture,
    channel: u32,
) -> Map {
    let [width, height] = t.image.size();
    if width == 0 || height == 0 || width > 65535 || height > 65535 {
        return Map::default();
    }
    let key = std::sync::Arc::as_ptr(&t.image);
    let pixels = *images.entry(key).or_insert_with(|| {
        let len = width as usize * height as usize * 4;
        if len > limit - data.len() {
            return 0;
        }
        let rgba = t.image.rgba();
        if rgba.len() != len {
            return 0;
        }
        let offset = data.len() / 4;
        data.extend_from_slice(rgba);
        offset as u32
    });
    if pixels == 0 {
        return Map::default();
    }
    let flags = wrap(t.sampling.wrap[0])
        | (wrap(t.sampling.wrap[1]) << 2)
        | (u32::from(t.sampling.mag_filter == TextureFilter::Linear) << 4)
        | (u32::from(t.uv_slot != 0) << 5)
        | (channel << 6)
        | (u32::from(t.sampling.mag_filter != t.sampling.min_filter) << 9);
    let [[a, b, c], [d, e, f]] = t.transform.rows;
    Map::new(
        [
            pixels,
            width | (height << 16),
            flags,
            a.to_bits(),
            b.to_bits(),
            c.to_bits(),
            d.to_bits(),
            e.to_bits(),
            f.to_bits(),
        ],
        t,
    )
}

pub(super) fn scattering(m: &MeshMaterial) -> Option<[f32; 4]> {
    let words = m.pbr.as_ref()?.scattering.as_deref()?.shader_words();
    (words[3] != 0.).then_some(words)
}

fn layered(m: &MeshMaterial) -> bool {
    coating(m).is_some()
        || brushing(m).is_some()
        || fabric(m).is_some()
        || film(m).is_some()
        || scattering(m).is_some()
        || m.pbr.as_ref().and_then(|p| p.volume()).is_some()
}

fn needed(m: &MeshMaterial) -> bool {
    map_slots(m).iter().any(Option::is_some)
        || layered(m)
        || (m.vertex_colors && m.shader.is_none())
}

/// Depth and normal history cannot detect an edited coating. Rebinding
/// the same material for an animated mesh must still preserve history.
pub(super) fn layer_edit(old: &super::SceneObject, new: &super::SceneObject) -> bool {
    old.mesh != new.mesh
        && super::reuse::shared_geometry(old, new)
        && !old
            .ray_sections(true)
            .filter(|(_, m)| m.is_some_and(layered))
            .eq(new
                .ray_sections(true)
                .filter(|(_, m)| m.is_some_and(layered)))
}

pub(super) fn compatible(old: &super::SceneObject, new: &super::SceneObject) -> bool {
    if path_tangents::rigid(old) != path_tangents::rigid(new) {
        return false;
    }
    if old.mesh == new.mesh {
        return true;
    }
    // The sparse table stores no record for an unmapped section. Preserve
    // the complete order of the selected spans and all mapped descriptors.
    super::reuse::shared_geometry(old, new)
        && old
            .ray_sections(true)
            .map(|(span, mat)| (span, mat.filter(|m| needed(m))))
            .eq(new
                .ray_sections(true)
                .map(|(span, mat)| (span, mat.filter(|m| needed(m)))))
}

fn encode(meshes: &[Rc<Mesh>], count: usize, limit: usize) -> Option<(Vec<u8>, Features)> {
    if count.checked_mul(4)? >= limit
        || !meshes
            .iter()
            .any(|m| m.source.mesh.materials().iter().any(needed))
    {
        return None;
    }
    let mut features = Features::default();
    let mut data = vec![0; count * 4];
    let mut images = Images::new();
    let mut chains = Chains::default();
    let mut base = 0;
    for m in meshes {
        let o = &m.source;
        let vertices = o.mesh.vertices();
        let start = base;
        base += m.count;
        // A skipped non-finite face would shift all following UVs.
        if o.ray_sections(true)
            .map(|(r, _)| r.len() / 3)
            .sum::<usize>()
            != m.count
        {
            continue;
        }
        let mut records = vec![0u32; m.count];
        let mut index = 0;
        for (range, material) in o.ray_sections(true) {
            let first = index;
            index += range.len() / 3;
            let Some(mat) = material.filter(|m| needed(m)) else {
                continue;
            };
            let coat = coating(mat);
            let brush = brushing(mat);
            let sheen = fabric(mat);
            let film = film(mat);
            let smooth = brush.is_some() && path_tangents::rigid(o);
            let retain_color =
                mat.vertex_colors && (mat.shader.is_none() || mat.vertex_masks.uses_vertex_masks());
            let attenuation = extinction(mat);
            let optical = scattering(mat);
            let reserve = (MATERIAL_WORDS
                + usize::from(optical.is_some()) * 4
                + usize::from(attenuation.is_some()) * 4
                + FACE_WORDS
                + usize::from(smooth && retain_color) * 3
                + usize::from(coat.is_some()) * COAT_WORDS
                + usize::from(brush.is_some()) * BRUSH_WORDS
                + (usize::from(sheen.is_some()) + usize::from(film.is_some())) * LAYER_WORDS)
                * 4;
            if reserve > limit - data.len() {
                // A smaller section may still fit later in this mesh.
                continue;
            }
            let p = mat.pbr.as_ref();
            let glossy = p.is_some_and(|p| {
                p.workflow == MeshWorkflow::SpecularGlossiness
                    && p.separate_surface_maps
                        .as_ref()
                        .is_none_or(|s| s.roughness.is_none())
            });
            let tint = mat.vertex_colors && mat.shader.is_none();
            let slots = map_slots(mat);
            let channels = channels(mat, glossy);
            let mut maps: [Map; MAPS] = Default::default();
            for (i, slot) in slots.iter().enumerate() {
                if let Some(tex) = slot {
                    maps[i] = map_record(&mut data, &mut images, limit - reserve, tex, channels[i]);
                }
            }
            let mut coat_maps: [Map; 3] = Default::default();
            if let Some(coat) = coat {
                let swizzles = [
                    map_channel(mat, MaterialChannel::Clearcoat),
                    map_channel(mat, MaterialChannel::ClearcoatRoughness),
                    4,
                ];
                for (i, slot) in coat_slots(coat).into_iter().enumerate() {
                    if let Some(texture) = slot {
                        coat_maps[i] = map_record(
                            &mut data,
                            &mut images,
                            limit - reserve,
                            texture,
                            swizzles[i],
                        );
                    }
                }
            }
            let brush_map = brush
                .and_then(|b| b.texture.as_ref())
                .map_or_else(Map::default, |texture| {
                    map_record(&mut data, &mut images, limit - reserve, texture, 4)
                });
            let mut layer_map = |tex: Option<&MeshTexture>, channel| {
                tex.map_or_else(Map::default, |t| {
                    map_record(&mut data, &mut images, limit - reserve, t, channel)
                })
            };
            let sheen_maps = sheen.map_or_else(Default::default, |v| {
                [
                    layer_map(v.color_texture.as_ref(), 4),
                    layer_map(
                        v.roughness_texture.as_ref(),
                        map_channel(mat, MaterialChannel::SheenRoughness),
                    ),
                ]
            });
            let film_maps = film.map_or_else(Default::default, |v| {
                [
                    layer_map(
                        v.factor_texture.as_ref(),
                        map_channel(mat, MaterialChannel::Iridescence),
                    ),
                    layer_map(
                        v.thickness_texture.as_ref(),
                        map_channel(mat, MaterialChannel::IridescenceThickness),
                    ),
                ]
            });
            let filtered = brush_map.filtered()
                || maps
                    .iter()
                    .chain(&coat_maps)
                    .chain(&sheen_maps)
                    .chain(&film_maps)
                    .any(Map::filtered);
            let textured = brush_map.words[0] != 0
                || maps
                    .iter()
                    .chain(&coat_maps)
                    .chain(&sheen_maps)
                    .chain(&film_maps)
                    .any(|t| t.words[0] != 0);
            if coat.is_none()
                && brush.is_none()
                && sheen.is_none()
                && film.is_none()
                && !tint
                && attenuation.is_none()
                && optical.is_none()
                && !textured
            {
                continue;
            }
            let tangents = if smooth {
                let tex = brush
                    .and_then(|b| b.texture.as_ref())
                    .filter(|_| brush_map.words[0] != 0);
                path_tangents::prepare(&o.mesh, range.clone(), tex)
            } else {
                Vec::new()
            };
            let extra_tangents = !tangents.is_empty() && retain_color;
            // Select only the features encoded within the table budget.
            features.textures |= textured;
            features.clearcoat |= coat.is_some();
            features.anisotropy |= brush.is_some();
            features.sheen |= sheen.is_some();
            features.iridescence |= film.is_some();
            let medium = attenuation.map_or(0, |params| {
                let start = (data.len() / 4) as u32;
                for value in params {
                    put(&mut data, value.to_bits());
                }
                start
            });
            // A uniform optical profile precedes its descriptor. The
            // preceding medium, if any, has its own absolute offset.
            if let Some(profile) = optical {
                for value in profile {
                    put(&mut data, value.to_bits());
                }
            }
            let material = (data.len() / 4) as u32;
            let normal_scale = p
                .and_then(|p| p.normal_map.as_ref())
                .map_or(1., |n| n.scale);
            for word in [
                medium,
                normal_scale.to_bits(),
                u32::from(glossy),
                u32::from(tint)
                    | (u32::from(coat.is_some()) << 1)
                    | (u32::from(brush.is_some()) << 2)
                    | (u32::from(!tangents.is_empty()) << 3)
                    | (u32::from(extra_tangents) << 4)
                    | (u32::from(sheen.is_some()) << 5)
                    | (u32::from(film.is_some()) << 6)
                    | (u32::from(filtered) << 7)
                    | (u32::from(optical.is_some()) << 8),
            ] {
                put(&mut data, word);
            }
            chains.write(&mut data, maps, 0b11);
            if let Some(coat) = coat {
                let [power, scale, bias, _] = coat.fresnel.gpu_factors();
                let normal_scale = coat.normal_map.as_ref().map_or(1., |n| n.scale);
                for word in [
                    coat.amount.to_bits(),
                    coat.roughness.to_bits(),
                    normal_scale.to_bits(),
                    mat.vertex_masks.gpu_word(mat.vertex_colors),
                    power.to_bits(),
                    scale.to_bits(),
                    bias.to_bits(),
                ] {
                    put(&mut data, word);
                }
                chains.write(&mut data, coat_maps, 0);
            }
            if let Some(brush) = brush {
                let (sine, cosine) = brush.rotation.sin_cos();
                for word in [brush.strength.to_bits(), cosine.to_bits(), sine.to_bits()] {
                    put(&mut data, word);
                }
                chains.write(&mut data, [brush_map], 0);
            }
            let layers = [
                sheen.map(|v| {
                    (
                        [v.color[0], v.color[1], v.color[2], v.roughness],
                        sheen_maps,
                        1,
                    )
                }),
                film.map(|v| {
                    (
                        [v.factor, v.ior, v.thickness_nm[0], v.thickness_nm[1]],
                        film_maps,
                        0,
                    )
                }),
            ];
            for (factors, maps, color_mask) in layers.into_iter().flatten() {
                for word in factors.map(f32::to_bits) {
                    put(&mut data, word);
                }
                chains.write(&mut data, maps, color_mask);
            }
            // Reuse a single neutral face when no layer reads UVs,
            // tangents or painted vertices. The table is scene-budgeted.
            if (coat.is_some()
                || sheen.is_some()
                || film.is_some()
                || optical.is_some()
                || attenuation.is_some())
                && brush.is_none()
                && !tint
                && !mat.vertex_masks.uses_vertex_masks()
                && !textured
            {
                records[first..index].fill((data.len() / 4) as u32);
                put(&mut data, material);
                data.resize(data.len() + 4 * (FACE_WORDS - 1), 0);
                continue;
            }
            for (slot, i) in range.step_by(3).enumerate() {
                if (FACE_WORDS + usize::from(extra_tangents) * 3) * 4 > limit - data.len() {
                    break;
                }
                let Some(tri) = vertices.get(i..i + 3) else {
                    continue;
                };
                records[first + slot] = (data.len() / 4) as u32;
                put(&mut data, material);
                // Brushed faces can reuse all three color words when the
                // surface has neither vertex tint nor a vertex mask.
                let frame = tangents.get(3 * slot..3 * slot + 3).unwrap_or_default();
                for (corner, v) in tri.iter().enumerate() {
                    for a in v.uv.into_iter().chain(v.uv1) {
                        put(&mut data, a.to_bits());
                    }
                    let color = if !frame.is_empty() && !retain_color {
                        frame[corner]
                    } else {
                        u32::from_le_bytes(v.color.map(|a| (a.clamp(0., 1.) * 255.).round() as u8))
                    };
                    put(&mut data, color);
                }
                if extra_tangents {
                    for &axis in frame {
                        put(&mut data, axis);
                    }
                }
            }
        }
        for i in 0..m.count {
            let source = m.hierarchy.order.get(i).copied().unwrap_or(i);
            let offset = (start + i) * 4;
            data[offset..offset + 4].copy_from_slice(&records[source].to_le_bytes());
        }
    }
    chains.finish(&mut data, limit);
    (data.len() > count * 4).then_some((data, features))
}

#[cfg(test)]
fn mapped_object() -> Result<super::SceneObject, Box<dyn std::error::Error>> {
    object_with_material(|_| {})
}

#[cfg(test)]
fn object_with_material(
    edit: impl FnOnce(&mut MeshMaterial),
) -> Result<super::SceneObject, Box<dyn std::error::Error>> {
    use xrack_runtime::{
        Color,
        scene3d::{
            Mesh3D, MeshAlphaMode, MeshImage, MeshPart, MeshTexture, MeshTopology, MeshVertex,
            SceneObject, TextureSampling, TextureTransform,
        },
    };
    let texture = MeshTexture {
        image: MeshImage::new([1, 1], vec![19, 29, 71, 255])
            .ok_or("image")?
            .into(),
        sampling: TextureSampling {
            wrap: [TextureWrap::Mirror, TextureWrap::Repeat],
            min_filter: TextureFilter::Linear,
            mag_filter: TextureFilter::Linear,
            mip_filter: None,
            max_anisotropy: 1,
        },
        uv_slot: 1,
        transform: TextureTransform {
            rows: [[2., 0., 0.25], [0., 1., 0.]],
        },
    };
    let vertices = [[-1., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| MeshVertex {
        position,
        normal: [0., 0., 1.],
        uv: [0.; 2],
        uv1: [0.5, 0.75],
        color: [1.; 4],
    });
    let mut material = MeshMaterial {
        point_size: 1.,
        line_width: 1.,
        opacity: 1.,
        opacity_texture: None,
        invert_opacity_map_value: false,
        shader: None,
        base_item: None,
        channels: Default::default(),
        vertex_colors: false,
        vertex_masks: Default::default(),
        cull_mode: Default::default(),
        depth_draw_mode: Default::default(),
        blend_mode: Default::default(),
        base_color: [1.; 4],
        base_texture: Some(texture),
        alpha_mode: MeshAlphaMode::Opaque,
        pbr: None,
    };
    edit(&mut material);
    let mesh = Mesh3D::imported(
        [vertices, vertices].concat(),
        vec![[i16::MAX, 0, 0, i16::MAX]; 6],
        vec![MeshPart {
            lighting: Default::default(),
            topology: MeshTopology::Triangles,
            vertices: 0..6,
            material: 0,
            volume_inverse: None,
        }],
        vec![material],
    )?;
    let source = SceneObject::from_mesh(
        "mapped".into(),
        mesh,
        [0.; 3],
        [1.; 3],
        [0.; 3],
        Color(0xffffffff),
    )
    .ok_or("scene")?;
    Ok(source)
}

#[test]
fn bind_input_uses_owned_geometry_and_sections_across_mesh_wrappers()
-> Result<(), Box<dyn std::error::Error>> {
    use super::reuse::same_inputs;
    use std::sync::Arc;
    use xrack_runtime::scene3d::Mesh3D;
    let source = mapped_object()?;
    let mut edited = source.clone();
    let Mesh3D::Imported(data) = &mut edited.mesh else {
        unreachable!()
    };
    // A new wrapper refers to the same immutable geometry.
    Arc::make_mut(data);
    assert!(source.mesh != edited.mesh);
    let separate = mapped_object()?;
    assert!(same_inputs(&source, &edited));
    assert!(!same_inputs(&source, &separate));
    assert!(compatible(&source, &edited));
    assert!(!compatible(&source, &separate));
    Ok(())
}

#[test]
fn uv_table_respects_bvh_order_shared_pixels_and_budget() -> Result<(), Box<dyn std::error::Error>>
{
    let source = mapped_object()?;
    let material = &source.mesh.materials()[0];
    let mut swizzled = material.clone();
    swizzled.channels = xrack_runtime::scene3d::MaterialChannels::from_fields([
        ("base-color-channel", "a"),
        ("roughness-channel", "r"),
    ]);
    assert_eq!(channels(&swizzled, false), [3, 4, 0, 2, 4, 0]);
    assert_eq!(channels(&swizzled, true), [3, 4, 3, 2, 4, 0]);
    let mut hierarchy = super::Hierarchy::default();
    hierarchy.order = vec![1, 0];
    let mesh = Rc::new(Mesh {
        source,
        packed: None,
        pose: None,
        count: 2,
        hierarchy,
        blas: None,
    });
    let meshes = [mesh.clone(), mesh];
    // Four indices, shared texel, two descriptors and four faces.
    let size = 4 * (4 + 1 + MATERIAL_WORDS * 2 + FACE_WORDS * 4);
    assert!(encode(&meshes, 4, 4 * (4 + 1 + MATERIAL_WORDS + FACE_WORDS) - 1).is_none());
    let (bytes, features) = encode(&meshes, 4, size).ok_or("missing map data")?;
    assert_eq!(
        features,
        Features {
            textures: true,
            ..Default::default()
        }
    );
    let words: Vec<_> = bytes
        .chunks_exact(4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
        .collect();
    assert_eq!(bytes.len(), size);
    assert_eq!(&words[..4], &[79, 63, 169, 153]);
    assert_eq!(words[4].to_le_bytes(), [19, 29, 71, 255]);
    for &index in &words[..4] {
        let face = index as usize;
        let map = words[face] as usize + 4;
        assert_eq!(&words[map..map + 3], &[4, 65537, 22 | 32 | (4 << 6)]);
        assert_eq!(f32::from_bits(words[map + 3]), 2.);
        assert_eq!(f32::from_bits(words[map + 5]), 0.25);
        assert_eq!(f32::from_bits(words[face + 3]), 0.5);
        assert_eq!(f32::from_bits(words[face + 4]), 0.75);
    }
    Ok(())
}

#[cfg(test)]
fn sample_pbr() -> xrack_runtime::scene3d::MeshPbr {
    use xrack_runtime::scene3d::MeshPbr;
    MeshPbr {
        scattering: None,
        workflow: Default::default(),
        anisotropy: None,
        fresnel: Default::default(),
        metallic: 0.,
        roughness: 0.7,
        emissive: [0.; 3],
        occlusion_strength: 1.,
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
    }
}

#[test]
fn clearcoat_only_adds_descriptors_to_coated_sections() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::scene3d::{MaterialChannels, MeshNormalMap, MeshPbr};
    for textured in [false, true] {
        let source = object_with_material(|mat| {
            let tex = mat.base_texture.take().unwrap();
            mat.channels = MaterialChannels::from_fields([
                ("clearcoat-channel", "b"),
                ("clearcoat-roughness-channel", "a"),
            ]);
            let mut coat = MeshClearcoat {
                fresnel: Default::default(),
                amount: 0.75,
                roughness: 0.125,
                amount_texture: textured.then(|| tex.clone()),
                roughness_texture: textured.then(|| tex.clone()),
                normal_map: textured.then_some(MeshNormalMap {
                    texture: tex,
                    scale: 0.5,
                }),
            };
            coat.fresnel.power = 3.;
            coat.fresnel.scale_bias_enabled = true;
            coat.fresnel.scale = 0.75;
            coat.fresnel.bias = 0.125;
            mat.pbr = Some(MeshPbr {
                clearcoat: Some(coat),
                ..sample_pbr()
            });
        })?;
        let meshes = [Rc::new(Mesh {
            source,
            packed: None,
            pose: None,
            count: 2,
            hierarchy: Default::default(),
            blas: None,
        })];
        let minimum = 4 * (2 + MATERIAL_WORDS + COAT_WORDS + FACE_WORDS);
        assert!(encode(&meshes, 2, minimum - 1).is_none());
        let (bytes, features) =
            encode(&meshes, 2, minimum + 4 * (1 + FACE_WORDS)).ok_or("coat missing")?;
        assert_eq!(
            features,
            Features {
                textures: textured,
                clearcoat: true,
                anisotropy: false,
                ..Default::default()
            }
        );
        let words = bytes
            .chunks_exact(4)
            .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(words[0] == words[1], !textured);
        let descriptor = words[words[0] as usize] as usize;
        assert_eq!(words[descriptor + 3], 2);
        let start = descriptor + MATERIAL_WORDS;
        assert_eq!(f32::from_bits(words[start]), 0.75);
        assert_eq!(f32::from_bits(words[start + 1]), 0.125);
        assert_eq!(
            f32::from_bits(words[start + 2]),
            if textured { 0.5 } else { 1. }
        );
        assert_eq!(
            &words[start + 4..start + 7],
            &[3f32.to_bits(), 0.75f32.to_bits(), 0.125f32.to_bits()]
        );
        for (slot, channel) in [2u32, 3, 4].into_iter().enumerate() {
            let map = start + 7 + 9 * slot;
            if textured {
                assert_eq!(words[map], 2);
                assert_eq!(words[map + 2] >> 6, channel);
                assert_ne!(words[map + 2] & 32, 0);
                assert_eq!(f32::from_bits(words[map + 3]), 2.);
            } else {
                assert_eq!(words[map], 0);
            }
        }
        if !textured {
            assert_eq!(bytes.len(), minimum);
        }
    }
    Ok(())
}

#[test]
fn brush_feature_bits_follow_uploaded_maps_and_preserve_scalar_fallback()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::scene3d::MeshPbr;
    let source = object_with_material(|mat| {
        let tex = mat.base_texture.take().unwrap();
        mat.pbr = Some(MeshPbr {
            workflow: Default::default(),
            anisotropy: Some(Box::new(MeshAnisotropy {
                strength: 0.8,
                rotation: std::f32::consts::FRAC_PI_2,
                texture: Some(tex),
            })),
            ..sample_pbr()
        });
    })?;
    let meshes = [Rc::new(Mesh {
        source,
        packed: None,
        pose: None,
        count: 2,
        hierarchy: Default::default(),
        blas: None,
    })];
    let minimum = 4 * (2 + MATERIAL_WORDS + BRUSH_WORDS + FACE_WORDS);
    assert!(encode(&meshes, 2, minimum - 1).is_none());
    for (size, textured) in [(minimum, false), (minimum + 4 * (1 + FACE_WORDS), true)] {
        let (data, features) = encode(&meshes, 2, size).ok_or("missing directional material")?;
        assert_eq!(
            features,
            Features {
                textures: textured,
                clearcoat: false,
                anisotropy: true,
                ..Default::default()
            }
        );
        let words = data
            .chunks_exact(4)
            .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
            .collect::<Vec<_>>();
        let descriptor = words[words[0] as usize] as usize;
        // The transformed UV1 map uses face derivatives. Without that
        // map the authored tangent is stored in the spare color words.
        assert_eq!(words[descriptor + 3], if textured { 4 } else { 12 });
        let angle = descriptor + MATERIAL_WORDS;
        assert_eq!(f32::from_bits(words[angle]), 0.8);
        assert!(f32::from_bits(words[angle + 1]).abs() < 1e-6);
        assert!((f32::from_bits(words[angle + 2]) - 1.).abs() < 1e-6);
        if textured {
            assert_eq!(words[angle + 3], 2);
            assert_eq!(words[angle + 5] >> 6, 4);
            assert_eq!(words[angle + 5] & 32, 32);
            assert_ne!(words[0], words[1]);
        } else {
            assert_eq!(words[angle + 3], 0);
            assert_eq!(words[1], 0);
        }
        assert_eq!(data.len(), size);
    }
    Ok(())
}

#[test]
fn painted_brush_faces_keep_color_and_tangent_separate() -> Result<(), Box<dyn std::error::Error>> {
    let source = object_with_material(|mat| {
        mat.base_texture = None;
        mat.vertex_colors = true;
        let mut pbr = sample_pbr();
        pbr.anisotropy = Some(Box::new(MeshAnisotropy {
            strength: 0.55,
            ..Default::default()
        }));
        mat.pbr = Some(pbr);
    })?;
    let meshes = [Rc::new(Mesh {
        source,
        packed: None,
        pose: None,
        count: 2,
        hierarchy: Default::default(),
        blas: None,
    })];
    let size = 4 * (2 + MATERIAL_WORDS + BRUSH_WORDS + 2 * (FACE_WORDS + 3));
    let (data, features) = encode(&meshes, 2, size).ok_or("missing brushed paint")?;
    assert_eq!(data.len(), size);
    assert!(features.anisotropy && !features.textures);
    let words = data
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect::<Vec<_>>();
    for offset in [words[0] as usize, words[1] as usize] {
        let flags = words[words[offset] as usize + 3];
        assert_eq!(flags, 0b1_1101);
        for i in 0..3 {
            assert_eq!(words[offset + 5 + 5 * i], u32::MAX);
            let tangent = words[offset + FACE_WORDS + i];
            assert_eq!(tangent & 1023, 1023);
            assert_eq!(tangent >> 31, 0);
        }
    }
    Ok(())
}

#[test]
fn fabric_uses_a_budgeted_section_record_and_shared_color_and_scalar_texels()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::scene3d::{MaterialChannels, MeshPbr};
    for active in [false, true] {
        let source = object_with_material(|mat| {
            let color_texture = mat.base_texture.take();
            mat.channels = MaterialChannels::from_fields([("sheen-roughness-channel", "g")]);
            let layer = MeshSheen {
                color: if active {
                    [0.125, 0.375, 0.75]
                } else {
                    [0.; 3]
                },
                roughness: 0.5,
                roughness_texture: color_texture.clone(),
                color_texture,
            };
            mat.pbr = Some(MeshPbr {
                sheen: Some(Box::new(layer)),
                ..sample_pbr()
            });
        })?;
        let meshes = [Rc::new(Mesh {
            source,
            packed: None,
            pose: None,
            count: 2,
            hierarchy: Default::default(),
            blas: None,
        })];
        let reserved = 4 * (2 + MATERIAL_WORDS + LAYER_WORDS + FACE_WORDS);
        assert!(encode(&meshes, 2, reserved - 1).is_none());
        let full = reserved + 4 * (1 + FACE_WORDS);
        if !active {
            assert!(encode(&meshes, 2, full).is_none());
            continue;
        }
        for (limit, textured) in [(reserved, false), (full, true)] {
            let (data, features) = encode(&meshes, 2, limit).ok_or("missing fabric table")?;
            assert_eq!(
                features,
                Features {
                    textures: textured,
                    sheen: true,
                    ..Default::default()
                }
            );
            assert_eq!(data.len(), limit);
            let words = data
                .chunks_exact(4)
                .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                .collect::<Vec<_>>();
            assert_eq!(words[0] != words[1], textured);
            let descriptor = words[words[0] as usize] as usize;
            assert_eq!(words[descriptor + 3], 1 << 5);
            let start = descriptor + MATERIAL_WORDS;
            assert_eq!(
                &words[start..start + 4],
                &[0.125f32, 0.375, 0.75, 0.5].map(f32::to_bits)
            );
            for (offset, channel) in [(4, 4), (13, 1)] {
                assert_eq!(words[start + offset], if textured { 2 } else { 0 });
                if textured {
                    let flags = words[start + offset + 2];
                    assert_eq!(flags >> 6, channel);
                    assert_ne!(flags & 32, 0);
                    assert_eq!(words[start + offset + 3], 2f32.to_bits());
                }
            }
        }
    }
    Ok(())
}

#[test]
fn both_optical_layers_follow_the_brush_and_share_the_same_image()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::scene3d::{MaterialChannels, MeshPbr};
    let source = object_with_material(|mat| {
        let texture = mat.base_texture.take();
        mat.channels = MaterialChannels::from_fields([
            ("iridescence-channel", "a"),
            ("iridescence-thickness-channel", "b"),
        ]);
        mat.pbr = Some(MeshPbr {
            sheen: Some(Box::new(MeshSheen {
                color: [1.; 3],
                roughness: 0.15,
                color_texture: texture.clone(),
                ..Default::default()
            })),
            anisotropy: Some(Box::new(MeshAnisotropy {
                strength: 0.75,
                texture: None,
                rotation: 0.,
            })),
            iridescence: Some(Box::new(MeshIridescence {
                factor: 0.8,
                ior: 1.6,
                thickness_nm: [50., 340.],
                factor_texture: texture.clone(),
                thickness_texture: texture,
            })),
            ..sample_pbr()
        });
    })?;
    let meshes = [Rc::new(Mesh {
        source,
        packed: None,
        pose: None,
        count: 2,
        hierarchy: Default::default(),
        blas: None,
    })];
    let minimum = 4 * (2 + MATERIAL_WORDS + BRUSH_WORDS + 2 * LAYER_WORDS + FACE_WORDS);
    assert!(encode(&meshes, 2, minimum - 1).is_none());
    for (limit, textured) in [(minimum, false), (minimum + 4 * (FACE_WORDS + 1), true)] {
        let (data, features) = encode(&meshes, 2, limit).ok_or("missing optical layers")?;
        assert_eq!(
            features,
            Features {
                textures: textured,
                clearcoat: false,
                anisotropy: true,
                sheen: true,
                iridescence: true
            }
        );
        assert_eq!(data.len(), limit);
        let word = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
        let descriptor = word(word(0) as usize) as usize;
        assert_eq!(word(descriptor + 3) & 0b1100111, 0b1100100);
        let fiber = descriptor + MATERIAL_WORDS + BRUSH_WORDS;
        let film = fiber + LAYER_WORDS;
        assert_eq!(word(fiber + 3), 0.15f32.to_bits());
        for (i, factor) in [0.8f32, 1.6, 50., 340.].into_iter().enumerate() {
            assert_eq!(word(film + i), factor.to_bits());
        }
        for (slot, channel) in [(fiber + 4, 4), (film + 4, 3), (film + 13, 2)] {
            assert_eq!(word(slot), if textured { 2 } else { 0 });
            if textured {
                assert_eq!(word(slot + 2) >> 6, channel);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
fn textured_mesh_for_mips(
    image: MeshImage,
    mip_filter: Option<TextureFilter>,
) -> Result<[Rc<Mesh>; 1], Box<dyn std::error::Error>> {
    let source = object_with_material(|mat| {
        let base = mat.base_texture.as_mut().unwrap();
        base.image = image.into();
        base.sampling.mip_filter = mip_filter;
        base.sampling.min_filter = TextureFilter::Nearest;
        let mut emission = base.clone();
        emission.sampling.mip_filter = mip_filter.map(|_| TextureFilter::Nearest);
        let mut pbr = sample_pbr();
        pbr.emissive_texture = Some(emission);
        pbr.surface_texture = Some(base.clone());
        mat.pbr = Some(pbr);
    })?;
    Ok([Rc::new(Mesh {
        source,
        packed: None,
        pose: None,
        count: 2,
        hierarchy: Default::default(),
        blas: None,
    })])
}

#[test]
fn path_mips_share_pixels_and_keep_colour_and_data_separate()
-> Result<(), Box<dyn std::error::Error>> {
    let pixels = [[0, 0, 0, 0], [255, 255, 255, 255]].concat().repeat(8);
    let meshes = textured_mesh_for_mips(
        MeshImage::new([4, 4], pixels).ok_or("image")?,
        Some(TextureFilter::Linear),
    )?;
    let base_size = 4 * (2 + 16 + MATERIAL_WORDS + 2 * FACE_WORDS);
    for (extra, first) in [(0, 0), (11, 0), (24, 2), (64, 1)] {
        let (bytes, features) = encode(&meshes, 2, base_size + extra).ok_or("maps")?;
        assert!(features.textures);
        assert_eq!(bytes.len(), base_size + if first == 0 { 0 } else { extra });
        let word = |i: usize| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        let map = word(word(0) as usize) as usize + 4;
        assert_ne!(word(1), 0, "an optional level displaced a face");
        assert_eq!(word(map), word(map + 9));
        assert_eq!(word(map + 18), word(map + 27));
        assert_ne!(word(map + 2) & 512, 0);
        if first == 0 {
            assert_eq!(word(map), 2);
            assert_eq!(word(map + 2) >> 10, 0);
            continue;
        }
        assert_ne!(word(map + 2) & 16384, 0);
        assert_eq!(word(map + 11) & 16384, 0);
        assert_ne!(word(map), word(map + 18));
        for (slot, expected) in [(map, 188u8), (map + 18, 128u8)] {
            let table = word(slot) as usize;
            assert_eq!(word(slot + 2) >> 15, first);
            assert_eq!(word(slot + 2) >> 10 & 15, 2);
            assert_eq!(word(table), 2);
            let last = word(table + 3 - first as usize) as usize;
            assert_eq!(
                word(last).to_le_bytes(),
                [expected, expected, expected, 128]
            );
        }
    }
    Ok(())
}

#[test]
fn partial_authored_odd_chain_and_base_only_sampler() -> Result<(), Box<dyn std::error::Error>> {
    let base_size = 4 * (2 + 15 + MATERIAL_WORDS + 2 * FACE_WORDS);
    for filter in [None, Some(TextureFilter::Nearest)] {
        let mut rgba = vec![42; 15 * 4];
        rgba.extend_from_slice(&[11, 12, 13, 14, 15, 16, 17, 18]);
        let meshes = textured_mesh_for_mips(
            MeshImage::from_rgba_levels([5, 3], 2, rgba).ok_or("authored")?,
            filter,
        )?;
        let (bytes, _) = encode(&meshes, 2, base_size + 512).ok_or("maps")?;
        assert_eq!(
            bytes.len(),
            base_size + if filter.is_some() { 16 } else { 0 }
        );
        let word = |i: usize| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        let map = word(word(0) as usize) as usize + 4;
        assert_eq!(
            word(map),
            word(map + 18),
            "authored data is never regenerated"
        );
        if filter.is_some() {
            let table = word(map) as usize;
            assert_eq!(word(map + 2) >> 10 & 15, 1);
            assert_eq!(word(table), 2);
            assert_eq!(
                word(word(table + 1) as usize + 1).to_le_bytes(),
                [15, 16, 17, 18]
            );
        } else {
            assert_eq!(word(map), 2);
        }
    }
    Ok(())
}

#[test]
fn path_volume_records_store_distance_coefficients_and_invalidate_changed_glass()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::scene3d::{MeshPbr, MeshTransmission, MeshVolume};
    let glass = |tint| {
        object_with_material(|mat| {
            mat.base_texture = None;
            mat.pbr = Some(MeshPbr {
                transmission: Some(Box::new(MeshTransmission {
                    factor: 1.,
                    texture: None,
                    volume: Some(Box::new(MeshVolume {
                        thickness: 0.4,
                        thickness_in_prepared_space: false,
                        dispersion: 0.,
                        texture: None,
                        attenuation_distance: Some(2.),
                        attenuation_color: tint,
                    })),
                })),
                ..sample_pbr()
            });
        })
    };
    let source = glass([0.25, 0.5, 1.])?;
    let meshes = [Rc::new(Mesh {
        source,
        packed: None,
        pose: None,
        count: 2,
        hierarchy: Default::default(),
        blas: None,
    })];
    let minimum = 4 * (2 + 4 + MATERIAL_WORDS + FACE_WORDS);
    assert!(encode(&meshes, 2, minimum - 1).is_none());
    let (bytes, _) = encode(&meshes, 2, minimum).ok_or("missing medium")?;
    let words = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_le_bytes(*v))
        .collect::<Vec<_>>();
    let descriptor = words[words[0] as usize] as usize;
    let optics = words[descriptor] as usize;
    assert_eq!(optics, 2);
    assert_eq!(descriptor, optics + 4);
    let coeff = [0, 1, 2, 3].map(|i| f32::from_bits(words[optics + i]));
    assert_eq!(coeff, [1., 0.5, 0., 0.4]);
    assert_eq!(words[words[1] as usize] as usize, descriptor);
    assert!(extinction(&glass([1.; 3])?.mesh.materials()[0]).is_none());
    Ok(())
}
