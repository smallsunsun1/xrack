//! Sparse material table for off-screen intersections. Keep the triangle
//! and BLAS layouts unchanged. Offsets in the shader are in 32-bit words.
use super::{Mesh, Rc, storage, w};
use std::collections::HashMap;
use xrack_runtime::scene3d::{
    MaterialChannel, MeshImage, MeshMaterial, MeshTexture, MeshWorkflow, TextureChannel,
    TextureFilter, TextureWrap,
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

pub(super) fn upload(d: &w::Device, meshes: &[Rc<Mesh>], count: usize) -> Option<w::Buffer> {
    let limit = (96 << 20)
        .min(d.limits().max_storage_buffer_binding_size as usize)
        .min(d.limits().max_buffer_size as usize);
    encode(meshes, count, limit).map(|data| storage(d, "Path material maps", &data))
}

// A material stores five map descriptors (base, emissive, roughness,
// metalness, normal) and one for transmission. Each descriptor carries
// an independent sampler, UV set, channel and two rows of UV transform.
const MAPS: usize = 6;
const MATERIAL_WORDS: usize = 4 + 9 * MAPS;
const FACE_WORDS: usize = 16;
type Images = HashMap<*const MeshImage, u32>;

pub(super) fn has_textures(meshes: &[Rc<Mesh>]) -> bool {
    meshes.iter().any(|m| {
        m.source
            .mesh
            .materials()
            .iter()
            .any(|mat| map_slots(mat).iter().any(Option::is_some))
    })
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

fn channels(mat: &MeshMaterial, glossy: bool) -> [u32; MAPS] {
    use MaterialChannel as M;
    let channel = |role| match mat.channels.channel(role) {
        TextureChannel::Red => 0,
        TextureChannel::Green => 1,
        TextureChannel::Blue => 2,
        TextureChannel::Alpha => 3,
        TextureChannel::Rgb => 4,
    };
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
        || absorption(m) != u32::MAX
        || (m.vertex_colors && m.shader.is_none())
}

pub(super) fn compatible(old: &super::SceneObject, new: &super::SceneObject) -> bool {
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

fn encode(meshes: &[Rc<Mesh>], count: usize, limit: usize) -> Option<Vec<u8>> {
    if count * 4 >= limit
        || !meshes
            .iter()
            .any(|m| m.source.mesh.materials().iter().any(needed))
    {
        return None;
    }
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
            let reserve = (MATERIAL_WORDS + FACE_WORDS) * 4;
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
            let attenuation = absorption(mat);
            if !tint && attenuation == u32::MAX && maps.iter().all(|t| t[0] == 0) {
                continue;
            }
            let material = (data.len() / 4) as u32;
            let normal_scale = p
                .and_then(|p| p.normal_map.as_ref())
                .map_or(1., |n| n.scale);
            for word in [
                attenuation,
                normal_scale.to_bits(),
                u32::from(glossy),
                u32::from(tint),
            ]
            .into_iter()
            .chain(maps.into_iter().flatten())
            {
                put(&mut data, word);
            }
            for (slot, i) in range.step_by(3).enumerate() {
                if FACE_WORDS * 4 > limit - data.len() {
                    break;
                }
                let Some(tri) = vertices.get(i..i + 3) else {
                    continue;
                };
                records[first + slot] = (data.len() / 4) as u32;
                put(&mut data, material);
                for v in tri {
                    for a in v.uv.into_iter().chain(v.uv1) {
                        put(&mut data, a.to_bits());
                    }
                    put(
                        &mut data,
                        u32::from_le_bytes(v.color.map(|a| (a.clamp(0., 1.) * 255.).round() as u8)),
                    );
                }
            }
        }
        for i in 0..m.count {
            let source = m.hierarchy.order.get(i).copied().unwrap_or(i);
            let offset = (start + i) * 4;
            data[offset..offset + 4].copy_from_slice(&records[source].to_le_bytes());
        }
    }
    (data.len() > count * 4).then_some(data)
}

#[cfg(test)]
fn mapped_object() -> Result<super::SceneObject, Box<dyn std::error::Error>> {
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
    let material = MeshMaterial {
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
    let mesh = Mesh3D::imported(
        [vertices, vertices].concat(),
        vec![],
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
    let bytes = encode(&meshes, 4, size).ok_or("missing map data")?;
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
