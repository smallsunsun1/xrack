//! Sparse material table for off-screen intersections. Keep the triangle
//! and BLAS layouts unchanged. Offsets in the shader are in 32-bit words.
use super::super::path::Features;
use super::{Mesh, Rc, path_tangents, storage, w};
use std::collections::HashMap;
use xrack_runtime::scene3d::{
    MaterialChannel, MeshAnisotropy, MeshClearcoat, MeshImage, MeshMaterial, MeshTexture,
    MeshWorkflow, TextureChannel, TextureFilter, TextureWrap,
};

fn wrap(mode: TextureWrap) -> u32 {
    match mode {
        TextureWrap::Clamp => 0,
        TextureWrap::Repeat => 1,
        TextureWrap::Mirror => 2,
    }
}

fn absorption(material: &MeshMaterial) -> u32 {
    let Some(volume) = material.pbr.as_ref().and_then(|p| p.volume()) else {
        return u32::MAX;
    };
    let Some(distance) = volume.attenuation_distance.filter(|v| *v > 0.) else {
        return u32::MAX;
    };
    let tint = volume
        .attenuation_color
        .map(|v| (v.clamp(0., 1.).powf(volume.thickness / distance) * 255.).round() as u8);
    u32::from_le_bytes([tint[0], tint[1], tint[2], 255])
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
const FACE_WORDS: usize = 16;
type Images = HashMap<*const MeshImage, u32>;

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
) -> [u32; 9] {
    let [width, height] = t.image.size();
    if width == 0 || height == 0 || width > 65535 || height > 65535 {
        return [0; 9];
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
        return [0; 9];
    }
    let flags = wrap(t.sampling.wrap[0])
        | (wrap(t.sampling.wrap[1]) << 2)
        | (u32::from(t.sampling.mag_filter == TextureFilter::Linear) << 4)
        | (u32::from(t.uv_slot != 0) << 5)
        | (channel << 6);
    let [[a, b, c], [d, e, f]] = t.transform.rows;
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
    ]
}

fn needed(m: &MeshMaterial) -> bool {
    map_slots(m).iter().any(Option::is_some)
        || coating(m).is_some()
        || brushing(m).is_some()
        || absorption(m) != u32::MAX
        || (m.vertex_colors && m.shader.is_none())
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
            let smooth = brush.is_some() && path_tangents::rigid(o);
            let retain_color =
                mat.vertex_colors && (mat.shader.is_none() || mat.vertex_masks.uses_vertex_masks());
            let reserve = (MATERIAL_WORDS
                + FACE_WORDS
                + usize::from(smooth && retain_color) * 3
                + usize::from(coat.is_some()) * COAT_WORDS
                + usize::from(brush.is_some()) * BRUSH_WORDS)
                * 4;
            if reserve > limit - data.len() {
                break;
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
            let mut maps = [[0u32; 9]; MAPS];
            for (i, slot) in slots.iter().enumerate() {
                if let Some(tex) = slot {
                    maps[i] = map_record(&mut data, &mut images, limit - reserve, tex, channels[i]);
                }
            }
            let mut coat_maps = [[0u32; 9]; 3];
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
                .map_or([0u32; 9], |texture| {
                    map_record(&mut data, &mut images, limit - reserve, texture, 4)
                });
            let textured =
                brush_map[0] != 0 || maps.iter().chain(coat_maps.iter()).any(|t| t[0] != 0);
            let attenuation = absorption(mat);
            if coat.is_none() && brush.is_none() && !tint && attenuation == u32::MAX && !textured {
                continue;
            }
            let tangents = if smooth {
                let tex = brush
                    .and_then(|b| b.texture.as_ref())
                    .filter(|_| brush_map[0] != 0);
                path_tangents::prepare(&o.mesh, range.clone(), tex)
            } else {
                Vec::new()
            };
            let extra_tangents = !tangents.is_empty() && retain_color;
            // Select only the features encoded within the table budget.
            features.textures |= textured;
            features.clearcoat |= coat.is_some();
            features.anisotropy |= brush.is_some();
            let material = (data.len() / 4) as u32;
            let normal_scale = p
                .and_then(|p| p.normal_map.as_ref())
                .map_or(1., |n| n.scale);
            for word in [
                attenuation,
                normal_scale.to_bits(),
                u32::from(glossy),
                u32::from(tint)
                    | (u32::from(coat.is_some()) << 1)
                    | (u32::from(brush.is_some()) << 2)
                    | (u32::from(!tangents.is_empty()) << 3)
                    | (u32::from(extra_tangents) << 4),
            ]
            .into_iter()
            .chain(maps.into_iter().flatten())
            {
                put(&mut data, word);
            }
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
                ]
                .into_iter()
                .chain(coat_maps.into_iter().flatten())
                {
                    put(&mut data, word);
                }
                // A uniform coat needs no UVs or vertex colors. Reuse one neutral
                // record for all triangles in this span instead of spending 64 B each.
                if brush.is_none() && !tint && !mat.vertex_masks.uses_vertex_masks() && !textured {
                    records[first..index].fill((data.len() / 4) as u32);
                    put(&mut data, material);
                    data.resize(data.len() + 4 * (FACE_WORDS - 1), 0);
                    continue;
                }
            }
            if let Some(brush) = brush {
                let (sine, cosine) = brush.rotation.sin_cos();
                for word in [brush.strength.to_bits(), cosine.to_bits(), sine.to_bits()]
                    .into_iter()
                    .chain(brush_map)
                {
                    put(&mut data, word);
                }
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
                anisotropy: false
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
                anisotropy: true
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
