//! Convert the rigid, uniform-opacity subset of native Scene3D into a render asset.
//! Materials outside the explicit world palette stay on the native path.
use super::*;
use crate::{
    game::transform::decompose,
    renderer::gpu_world::{
        Batch, GpuScene, GpuWorld, Instance, Joint, MaterialRange, MetallicRoughness, Skin, Vertex,
        VirtualTexture, Volume, WorldMaterial,
    },
    runtime::scene3d::{
        Mesh3D, MeshAlphaMode, MeshBlendMode, MeshTopology, MeshWorkflow, SceneObject, Transform3D,
    },
};

/// Translate native placement, tint, layer membership and interaction flags.
/// The caller can attach the pair to an existing entity or move the transform
/// into LocalTransform for hierarchy and physics participation.
pub fn native_model(key: u32, object: &SceneObject) -> Result<(Model, RenderStyle), String> {
    if object.tint_alpha() < 1.
        || object.skin_palette().is_some()
        || object.morph_weights().is_some()
    {
        return Err("expected an opaque rigid placement".into());
    }
    let [a, b, c] = object.transform_rows();
    let transform = Transform3D::from_coefficients(
        [
            a[0], b[0], c[0], a[1], b[1], c[1], a[2], b[2], c[2], a[3], b[3], c[3],
        ]
        .map(f64::from),
    );
    let (_, scale) = decompose(transform).ok_or("invalid native placement")?;
    if scale.x <= 0.
        || (scale.x - scale.y).abs() > scale.x * 1e-6
        || (scale.z - scale.y).abs() > scale.y * 1e-6
    {
        return Err("native placement requires a positive uniform scale".into());
    }
    let (low, high) = object.render_bounds();
    let radius = (0..3)
        .map(|i| low[i].abs().max(high[i].abs()).powi(2))
        .sum::<f32>()
        .sqrt();
    let [r, g, b, _] = object.color.0.to_be_bytes();
    Ok((
        Model {
            prefab: key,
            transform,
        },
        RenderStyle {
            radius,
            tint: [r, g, b].map(|v| f32::from(v) / 255.),
            layers: object.layers,
            pickable: object.is_pickable(),
            binding: Instance {
                voxelize: object.casts_shadow,
                ..Default::default()
            },
            ..Default::default()
        },
    ))
}

impl RenderWorld {
    /// A lazy, position-only skin over an ordinary native mesh. Use register()
    /// for glTF animation, texture atlas packing, particles and custom LODs.
    pub fn register_rigid(
        &mut self,
        key: u32,
        name: impl Into<String>,
        mesh: Mesh3D,
        capacity: u32,
        volume: Volume,
    ) -> Result<(), String> {
        let name = name.into();
        if name.trim().is_empty()
            || !(1..=65_535).contains(&capacity)
            || mesh.model_blend().is_some()
            || mesh.morph_geometry().is_some()
            || mesh.influences().is_some()
            || mesh
                .parts()
                .iter()
                .any(|p| p.topology != MeshTopology::Triangles)
        {
            return Err("expected a rigid triangle mesh, a name and valid capacity".into());
        }
        let mut palette = Vec::new();
        let mut spans = Vec::new();
        let mut opacity = None;
        for (range, material) in mesh.triangle_sections() {
            let alpha = material.as_ref().map_or(1., |m| match m.alpha_mode {
                MeshAlphaMode::Opaque => m.opacity,
                _ => m.opacity * m.base_color[3],
            });
            if !(0. < alpha && alpha <= 1.) || opacity.replace(alpha).is_some_and(|a| a != alpha) {
                return Err(
                    "split surfaces with different opacity into separate GPU batches".into(),
                );
            }
            let Some(m) = material else { continue };
            if m.blend_mode != MeshBlendMode::SourceOver
                || !matches!(
                    m.alpha_mode,
                    MeshAlphaMode::Opaque | MeshAlphaMode::Default | MeshAlphaMode::Blend
                )
                || m.shader.is_some()
                || m.base_texture.is_some()
                || m.base_item.is_some()
                || m.opacity_texture.is_some()
                || m.vertex_colors
                || m.pbr.as_ref().is_some_and(|p| {
                    p.workflow != MeshWorkflow::MetallicRoughness
                        || p.fresnel != Default::default()
                        || p.anisotropy.is_some()
                        || p.surface_texture.is_some()
                        || p.height_map.is_some()
                        || p.iridescence.is_some()
                        || p.sheen.is_some()
                        || p.diffuse_transmission.is_some()
                        || p.specular_reflection.is_some()
                        || p.light_probe.is_some()
                        || p.separate_surface_maps.is_some()
                        || p.emissive_texture.is_some()
                        || p.occlusion_texture.is_some()
                        || p.normal_map.is_some()
                        || p.clearcoat.is_some()
                        || p.dielectric.is_some()
                        || p.transmission.is_some()
                })
            {
                return Err(
                    "native surface requires a custom world asset or the native material pipeline"
                        .into(),
                );
            }
            let [r, g, b, _] = m.base_color;
            let surface = WorldMaterial {
                albedo: [r, g, b],
                pbr: m.pbr.as_ref().map(|p| MetallicRoughness {
                    metallic: p.metallic,
                    roughness: p.roughness,
                }),
                emission: m.pbr.as_ref().map_or([0.; 3], |p| p.emissive),
                ..Default::default()
            };
            if range.start % 3 != 0 || range.end % 3 != 0 {
                return Err("unaligned triangle section".into());
            }
            spans.push(MaterialRange {
                mesh: 0,
                lod: 0,
                triangles: (range.start / 3) as u32..(range.end / 3) as u32,
                material: palette.len(),
            });
            palette.push(surface);
        }
        self.register(key, move |index| {
            let batch = Batch {
                vertices: mesh
                    .vertices()
                    .iter()
                    .map(|v| Vertex {
                        position: v.position,
                        normal: v.normal,
                        uv: v.uv,
                        bones: [0; 8],
                        weights: [1., 0., 0., 0., 0., 0., 0., 0.],
                    })
                    .collect(),
                capacity,
                skin: Skin::Baked {
                    joints: 1,
                    palette: vec![Joint::default()],
                },
                volume,
                texture: VirtualTexture {
                    edge: 1,
                    side: 1,
                    slots: 2,
                    uploads_per_frame: 1,
                    root: vec![255; 4],
                },
            };
            let gpu = GpuWorld::register_scene(
                &format!("{name}/{index}"),
                batch,
                GpuScene::default(),
                |_| Ok(None),
            )?;
            gpu.set_opacity(opacity.unwrap_or(1.))?;
            if !palette.is_empty() {
                gpu.set_materials(palette.clone(), &spans)?;
            }
            Ok(gpu)
        })
    }
}
