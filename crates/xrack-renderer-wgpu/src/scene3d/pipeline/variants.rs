//! Create or reuse a pipeline for the selected scene pass and material variant.

use super::*;

impl Pipelines {
    pub(in crate::scene3d) fn get(
        &mut self,
        device: &wgpu::Device,
        surface: Surface,
        mut output: ColorOutput,
        deformation: Deformation,
        custom: Option<MaterialProgram<'_>>,
    ) -> (&wgpu::RenderPipeline, bool, bool) {
        output.raster = output.raster.for_topology(surface.topology);
        #[cfg(xrg_live)]
        if self.receiver_trials.active()
            && self.capture_augment.is_none()
            && self.capture_shader_constants.is_empty()
            && let Some(index) = self
                .receiver_trials
                .visit(surface, output, deformation, custom)
        {
            return self.receiver_trials.ready(index);
        }
        if self.specialize_materials
            && custom.is_none()
            && let Some(key) = CompactPipelineKey::new(surface, output, deformation)
        {
            if !self.compact_variants.contains_key(&key) {
                let shader = self.prepared_compact_shader(device).clone();
                let pipeline = key.create(device, &shader, self.compact_layout(device, key));
                self.compact_variants.insert(key, pipeline);
            }
            return (&self.compact_variants[&key], true, key.packed_vertices);
        }
        let coated = usize::from(surface.clearcoat);
        let mode = usize::from(output.multisampling())
            + 2 * coated
            + 4 * surface.volume as usize
            + 12 * usize::from(output.reverse_winding);
        let index = surface.index() + 8 * usize::from(output.hdr) + 16 * deformation as usize;
        let custom_slots = custom.map_or((0, ShaderTextureKinds::PLANAR), |program| {
            (program.slots, program.kinds)
        });
        let hooks = custom.map_or_else(MaterialHooks::default, |program| {
            MaterialHooks::from_source(program.source)
        });
        let data_formats = output.capture_geometry.map_or(
            [None; MATERIAL_DATA_ATTACHMENTS.len()],
            GeometryOutput::data_formats,
        );
        let mask = |predicate: fn(wgpu::TextureFormat) -> bool| {
            data_formats
                .iter()
                .enumerate()
                .fold(0u8, |mask, (index, format)| {
                    mask | (u8::from(format.is_some_and(predicate)) << index)
                })
        };
        let data_mask = mask(|_| true);
        let full_precision = mask(|format| {
            matches!(
                format,
                wgpu::TextureFormat::R32Float
                    | wgpu::TextureFormat::Rg32Float
                    | wgpu::TextureFormat::Rgba32Float
            )
        });
        let writes_material_data = data_mask != 0;
        let augment_color = self.capture_augment_color
            && output.capture_geometry.is_none_or(GeometryOutput::combined);
        let augment = self
            .capture_augment
            .as_ref()
            .filter(|_| writes_material_data || augment_color);

        let augment_slots = if augment.is_some() {
            self.capture_augment_slots
        } else {
            0
        };
        // A surface-only hook changes the PBR inputs, not the geometry,
        // light traversal or coverage. Keep the hook in the fragment program.
        // The variant key below includes the specialized lighting and all
        // coverage flags, including changes to sections between frames.
        let surface_only = custom.is_some_and(|program| {
            hooks.surface
                && !hooks.vertex
                && !hooks.light
                && !hooks.ambient
                && !hooks.capture_position
                && !hooks.has_data()
                && program.slots == 0
                && program.layout.is_none()
                && output.capture_geometry.is_none()
        });
        let specialize_materials =
            self.specialize_materials && (custom.is_none() || surface_only) && augment.is_none();
        let direct_lighting = specialize_materials && output.direct_lighting;
        let global_directional_count = if specialize_materials {
            output.global_directional_count
        } else {
            None
        };
        let texture_maps = !specialize_materials || surface.texture_maps;
        let alpha_mask = specialize_materials && surface.alpha_mask;
        let linear_tint = specialize_materials && surface.imported_material;
        // A missing discard in any of these cases changes coverage or depth.
        // This decision also belongs in the pipeline key for dynamic sections.
        let solid = specialize_materials
            && output.no_sections
            && !output.model_particles
            && !surface.blend
            && !surface.alpha_mask
            && !surface.clearcoat
            && !output.lod_fade
            && !output.transparent()
            && output.raster == RasterMode::Fill
            && surface.topology == MeshTopology::Triangles
            && output.capture_geometry.is_none()
            && !output.screen_data()
            && !output.linked_transparency
            && !output.depthless
            && !surface.transmission;
        let linked = output.linked_transparency;
        let vertex_colors = surface.vertex_colors;
        let globals = globals_layout(
            &self.globals,
            &self.augment_globals,
            self.linked_globals[usize::from(output.multisampling())].as_ref(),
            augment_slots,
            linked,
        );
        let wireframe = output.raster == RasterMode::ShaderLine;
        let linked_samples =
            linked.then(|| LinkedSamples::from_multisampling(output.multisampling()));
        let line_mode = surface.wide_lines.then_some(deformation);
        let shader = if let Some(line_mode) = line_mode {
            let binormals = surface.binormals != BinormalSource::Derived;
            let linked_slot = linked_samples.map_or(0, |samples| 1 + samples.slot());
            self.line_shaders
                .entry((line_mode, linked_slot, binormals, surface.reflection_map))
                .or_insert_with(|| {
                    mesh_shader(
                        device,
                        &MaterialHooks::default().prepare(""),
                        (0, ShaderTextureKinds::PLANAR),
                        (
                            false,
                            linked_samples,
                            binormals,
                            surface.reflection_map,
                            Some(line_mode),
                        ),
                        (None, 0),
                    )
                })
        } else if surface.reflection_map {
            let binormals = surface.binormals != BinormalSource::Derived;
            let index = 6 * usize::from(binormals)
                + usize::from(wireframe)
                + linked_samples.map_or(0, |samples| 2 + 2 * samples.slot());
            self.panorama_shaders[index].get_or_insert_with(|| {
                mesh_shader(
                    device,
                    &MaterialHooks::default().prepare(""),
                    (0, ShaderTextureKinds::PLANAR),
                    (wireframe, linked_samples, binormals, true, None),
                    (None, 0),
                )
            })
        } else if surface.binormals != BinormalSource::Derived {
            let mode =
                usize::from(wireframe) + linked_samples.map_or(0, |samples| 2 + 2 * samples.slot());
            self.binormal_shaders[mode].get_or_insert_with(|| {
                mesh_shader(
                    device,
                    &MaterialHooks::default().prepare(""),
                    (0, ShaderTextureKinds::PLANAR),
                    (wireframe, linked_samples, true, false, None),
                    (None, 0),
                )
            })
        } else if let Some(samples) = linked_samples {
            self.linked_shaders[usize::from(wireframe) + 2 * samples.slot()].get_or_insert_with(
                || {
                    mesh_shader(
                        device,
                        &MaterialHooks::default().prepare(""),
                        (0, ShaderTextureKinds::PLANAR),
                        (wireframe, Some(samples), false, false, None),
                        (None, 0),
                    )
                },
            )
        } else if wireframe {
            self.wire_shader.get_or_insert_with(|| {
                mesh_shader(
                    device,
                    &MaterialHooks::default().prepare(""),
                    (0, ShaderTextureKinds::PLANAR),
                    (true, None, false, false, None),
                    (None, 0),
                )
            })
        } else {
            if custom.is_none()
                && augment.is_none()
                && let Some(index) = [4, 8, 16].iter().position(|&n| n == output.receiver.taps)
            {
                let index = index
                    + 3 * usize::from(output.receiver.global)
                    + 6 * usize::from(output.receiver.single);
                self.receivers[index].get_or_init(|| receiver_shader(device, output.receiver))
            } else {
                self.shader.get_or_init(|| standard_mesh_shader(device))
            }
        };
        let material_layout = custom.and_then(|program| program.layout);
        #[cfg(xrg_live)]
        let tracked = self.receiver_trials.active();
        let create = |custom: Option<&wgpu::ShaderModule>,
                      augmented: bool,
                      material_constants: &ShaderValues,
                      augment_constants: &ShaderValues| {
            #[cfg(xrg_live)]
            if std::env::var_os("XRACK_XRG_TRACE").is_some() {
                eprintln!(
                    "xrg-mesh-build,taps={},tracked={tracked},material={},augmented={augmented},constants={},geometry={},blends={},linked={linked},mode={mode},index={index},xrs_worker={}",
                    output.receiver.taps,
                    custom.is_some(),
                    !self.capture_shader_constants.is_empty(),
                    output.capture_geometry.is_some(),
                    output.attachment_blends.is_some(),
                    std::thread::current().name() == Some("xrack-xrs-compile")
                );
            }
            let custom_fragment =
                custom.filter(|_| augmented || hooks.uses_fragment(writes_material_data));
            let layout = (surface.reflection_map
                || linked
                || material_layout.is_some()
                || augment_slots != 0)
                .then(|| {
                    let extra = self
                        .deformations
                        .get_for_line(deformation, surface.wide_lines);
                    let groups = [
                        Some(globals),
                        Some(material_layout.unwrap_or(&self.materials[coated])),
                        Some(if surface.reflection_map {
                            &self.panorama
                        } else {
                            &self.environment
                        }),
                        extra,
                    ];
                    device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("XRack 3D programmable material pipeline layout"),
                        bind_group_layouts: &groups[..if extra.is_some() { 4 } else { 3 }],
                        immediate_size: 0,
                    })
                });
            let mut buffers = [
                GEOMETRY_LAYOUTS[0].clone(),
                GEOMETRY_LAYOUTS[1].clone(),
                Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![10 => Snorm16x4],
                }),
                SKIN_LAYOUT.filter(|_| deformation.skin()),
                INSTANCE_DATA_LAYOUT,
                (surface.binormals == BinormalSource::Vertex).then_some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![12 => Snorm16x4],
                }),
            ];
            if !surface.vertex_tangents {
                buffers[2] = None;
            }
            if output.lightmapped {
                buffers[3] = Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![11 => Float32x2],
                });
            }
            let state = output.pipeline_state;
            let material_prepass = !output.stenciled() && uses_material_prepass(state);
            let default_blend = surface.blend.then(|| blend_state(surface.blend_mode));
            let color = wgpu::ColorTargetState {
                format: output.format(),
                blend: state.blend.map_or(default_blend, override_blend),
                write_mask: color_writes(state),
            };
            let apply_blend =
                |attachment: CaptureAttachment, target: &mut Option<wgpu::ColorTargetState>| {
                    if let Some(target) = target
                        && let Some(blend) = output.attachment_blends.and_then(|blends| {
                            blends.iter().find(|blend| blend.attachment == attachment)
                        })
                    {
                        target.write_mask =
                            wgpu::ColorWrites::from_bits_truncate(u32::from(blend.write_mask));
                        target.blend = blend
                            .blending()
                            .then(|| override_blend(blend.blend))
                            .flatten();
                    }
                };
            let geometry_targets = output.capture_geometry.map(|geometry| {
                let mut targets = geometry.geometry_targets(wgpu::ColorWrites::ALL);
                for (attachment, target) in NAMED_GEOMETRY_ATTACHMENTS.into_iter().zip(&mut targets)
                {
                    apply_blend(attachment, target);
                }
                targets
            });
            let data_targets = output.capture_geometry.map(|geometry| {
                let mut targets = geometry.data_targets(wgpu::ColorWrites::ALL);
                for (attachment, target) in MATERIAL_DATA_ATTACHMENTS.into_iter().zip(&mut targets)
                {
                    apply_blend(attachment, target);
                }
                targets
            });
            let combined = output
                .capture_geometry
                .is_some_and(GeometryOutput::combined);
            let geometry_mrt =
                combined || matches!(output.capture_geometry, Some(GeometryOutput::Sampled(..)));
            let combined_targets = geometry_mrt.then(|| {
                let [normal, base, emissive, depth] =
                    geometry_targets.clone().unwrap_or([None, None, None, None]);
                let [data0, data1, data2] = data_targets.clone().unwrap_or([None, None, None]);
                let targets = [
                    normal,
                    base,
                    emissive,
                    depth,
                    combined.then(|| color.clone()),
                    data0,
                    data1,
                    data2,
                ];
                let len = targets
                    .iter()
                    .rposition(Option::is_some)
                    .map_or(0, |index| index + 1);
                (targets, len)
            });
            let data_targets = data_targets
                .filter(|_| matches!(output.capture_geometry, Some(GeometryOutput::Data(_))));
            let ordinary = [Some(color)];
            let reflection_targets =
                surface_targets(output.multisampling(), output.screen_indirect_light);
            let volume = f64::from(u8::from(surface.volume != VolumeMode::Off));
            let dispersion = f64::from(u8::from(surface.volume == VolumeMode::Dispersion));
            let constants = [
                ("VOLUME_MATERIAL", volume),
                ("DISPERSION_MATERIAL", dispersion),
                ("LOD_FADE", f64::from(output.lod_fade)),
                ("ENCODE_SRGB", f64::from(output.encode_srgb)),
                ("DIRECT_LIGHTING", f64::from(direct_lighting)),
                (
                    "GLOBAL_DIRECTIONAL_COUNT",
                    f64::from(global_directional_count.unwrap_or(u8::MAX)),
                ),
                ("LINEAR_INSTANCE_TINT", f64::from(linear_tint)),
                ("MATERIAL_TEXTURE_MAPS", f64::from(texture_maps)),
                (
                    "ALPHA_COVERAGE",
                    f64::from(
                        !specialize_materials
                            || alpha_mask
                            || surface.blend
                            || output.model_particles,
                    ),
                ),
                (
                    "CAPTURE_EFFECT_SURFACE",
                    f64::from(output.capture_geometry.is_some() && !combined),
                ),
                ("CAPTURE_LIT_SURFACE", f64::from(combined)),
                (
                    "CAPTURE_MATERIAL_DATA",
                    f64::from(
                        if (hooks.has_data() || augmented) && custom_fragment.is_some() {
                            data_mask
                        } else {
                            0
                        },
                    ),
                ),
                ("CAPTURE_FULL_PRECISION_DATA", f64::from(full_precision)),
                (
                    "CAPTURE_AUGMENT",
                    f64::from(augmented && custom_fragment.is_some()),
                ),
                (
                    "CAPTURE_AUGMENT_COLOR",
                    f64::from(augment_color && augmented && custom_fragment.is_some()),
                ),
                (
                    "RAY_PROFILE_OUTPUT",
                    f64::from(
                        !output.named_geometry
                            && output.capture_geometry.is_some_and(|geometry| {
                                geometry.has_attachment(CaptureAttachment::BaseColorMetalness)
                            }),
                    ),
                ),
                (
                    "CAPTURE_MATERIAL_OCCLUSION",
                    f64::from(output.capture_geometry.is_some_and(|geometry| {
                        geometry.has_attachment(CaptureAttachment::EmissiveOcclusion)
                    })),
                ),
                (
                    "CUSTOM_MATERIAL",
                    f64::from(u8::from(custom_fragment.is_some() && hooks.surface)),
                ),
                (
                    "ANISOTROPIC_MATERIAL",
                    f64::from(u8::from(surface.anisotropy)),
                ),
                ("SCATTERING_MATERIAL", f64::from(surface.scattering)),
                ("UNLIT_PRIMITIVE", f64::from(surface.unlit_primitive)),
                (
                    "NON_TRIANGLE_PRIMITIVE",
                    f64::from(surface.topology != MeshTopology::Triangles),
                ),
                ("HEIGHT_MAPPED", f64::from(surface.height_mapped)),
                ("TINTED_DIELECTRIC", f64::from(surface.tinted_dielectric)),
                ("IRIDESCENT_MATERIAL", f64::from(surface.iridescent)),
                ("SHEEN_MATERIAL", f64::from(surface.sheen)),
                (
                    "DIFFUSE_TRANSMISSION_MATERIAL",
                    f64::from(surface.diffuse_transmission),
                ),
                (
                    "SEPARATE_SURFACE_MAPS",
                    f64::from(surface.separate_surface_maps),
                ),
                (
                    "REMAP_MATERIAL_CHANNELS",
                    f64::from(u8::from(surface.channel_remapping)),
                ),
                (
                    "USE_VERTEX_COLORS",
                    f64::from(u8::from(surface.vertex_colors)),
                ),
                (
                    "APPLY_VERTEX_MASKS",
                    f64::from(u8::from(surface.vertex_masks)),
                ),
                (
                    "CUSTOM_BASE_FRESNEL",
                    f64::from(u8::from(surface.custom_base_fresnel)),
                ),
                (
                    "CUSTOM_COAT_FRESNEL",
                    f64::from(u8::from(surface.custom_coat_fresnel)),
                ),
                (
                    "NO_DEPTH_EFFECTS",
                    f64::from(u8::from(surface.depth_draw == MeshDepthDraw::Never)),
                ),
                (
                    "LIMIT_BLEND_TINT",
                    f64::from(u8::from(state.blend.map_or(
                        surface.blend_mode != MeshBlendMode::SourceOver,
                        |mode| matches!(mode, CaptureBlend::Multiply | CaptureBlend::Screen),
                    ))),
                ),
                ("DEPTHLESS_VIEW", f64::from(output.depthless)),
                ("LIGHT_AMBIENT", f64::from(output.light_ambient)),
                ("BAKED_LIGHTMAP", f64::from(u8::from(output.lightmapped))),
                ("DEBUG_MATERIAL", f64::from(u8::from(output.debug_material))),
                (
                    "MODEL_PARTICLES",
                    f64::from(u8::from(output.model_particles)),
                ),
                (
                    "VOLUMETRIC_FOG",
                    f64::from(u8::from(output.fog != FogMode::Off)),
                ),
                (
                    "TANGENT_VERTEX",
                    f64::from(u8::from(surface.vertex_tangents)),
                ),
                ("FOG_SCATTERING", f64::from(u8::from(output.fog.lit()))),
                (
                    "FOG_HEIGHT_PROFILE",
                    f64::from(u8::from(output.fog.profiled())),
                ),
                ("FOG_DENSITY_NOISE", f64::from(u8::from(output.fog.noisy()))),
                (
                    "SCREEN_INDIRECT_LIGHT",
                    f64::from(output.screen_indirect_light.enabled()),
                ),
                (
                    "COMPACT_INDIRECT",
                    f64::from(output.screen_indirect_light == IndirectLayout::Diffuse),
                ),
                (
                    "PACK_REFLECTION_ATTRIBUTES",
                    f64::from(u8::from(output.multisampling())),
                ),
                (
                    "SCREEN_REFLECTIONS",
                    if output.screen_reflections { 1.0 } else { 0.0 },
                ),
            ];
            let has_overrides = !material_constants.is_empty() || !augment_constants.is_empty();
            let extra_fragments = custom_fragment.is_some() && has_overrides;
            let additional_fragments;
            let fragment_constants = if linked || extra_fragments {
                additional_fragments = constants
                    .into_iter()
                    .chain(
                        linked
                            .then_some([
                                ("XR_LINKED_REVERSE_DEPTH", f64::from(output.reverse_depth)),
                                (
                                    "XR_LINKED_EQUAL_DEPTH",
                                    f64::from(
                                        surface.depth_draw == MeshDepthDraw::OpaquePrepass
                                            && material_prepass,
                                    ),
                                ),
                            ])
                            .into_iter()
                            .flatten(),
                    )
                    .chain(
                        extra_fragments
                            .then(|| {
                                material_constants
                                    .entries()
                                    .chain(augment_constants.entries())
                            })
                            .into_iter()
                            .flatten(),
                    )
                    .collect::<Vec<_>>();
                additional_fragments.as_slice()
            } else {
                &constants
            };
            let vertex_constants = [
                ("WIDE_POINTS", f64::from(surface.wide_points)),
                ("LINEAR_INSTANCE_TINT", f64::from(linear_tint)),
                (
                    "REPLACE_INSTANCE_RGB",
                    f64::from(surface.replace_instance_rgb),
                ),
                ("VOLUME_MATERIAL", volume),
                (
                    "ANISOTROPIC_MATERIAL",
                    f64::from(u8::from(surface.anisotropy)),
                ),
                ("SCATTERING_MATERIAL", f64::from(surface.scattering)),
            ];
            let custom_vertex = custom.filter(|_| hooks.vertex);
            let additional_vertices;
            let vertex_constants = if custom_vertex.is_some() && has_overrides {
                additional_vertices = vertex_constants
                    .into_iter()
                    .chain(material_constants.entries())
                    .chain(augment_constants.entries())
                    .collect::<Vec<_>>();
                additional_vertices.as_slice()
            } else {
                &vertex_constants
            };
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if surface.blend {
                    "XRack 3D blended meshes"
                } else {
                    "XRack 3D depth-writing meshes"
                }),
                layout: Some(layout.as_ref().unwrap_or_else(|| {
                    self.layouts[coated][deformation.pipeline_index(surface.wide_lines)]
                        .get_or_init(|| {
                            let extra = self
                                .deformations
                                .get_for_line(deformation, surface.wide_lines);
                            let groups = [
                                Some(&self.globals),
                                Some(&self.materials[coated]),
                                Some(&self.environment),
                                extra,
                            ];
                            device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                                label: Some("XRack 3D pipeline layout"),
                                bind_group_layouts: &groups[..if extra.is_some() { 4 } else { 3 }],
                                immediate_size: 0,
                            })
                        })
                })),
                vertex: wgpu::VertexState {
                    module: custom_vertex.unwrap_or(shader),
                    entry_point: Some(
                        match (deformation, surface.vertex_tangents, output.lightmapped) {
                            (Deformation::Rigid, true, _)
                                if surface.binormals == BinormalSource::Vertex =>
                            {
                                "vertex_tangent_binormal"
                            }
                            (Deformation::Rigid, false, true) => "vertex_lightmapped",
                            (Deformation::Rigid, true, true) => "vertex_lightmapped_tangent",
                            (Deformation::Rigid, false, false) => "vertex_main",
                            (Deformation::Rigid, true, _) => "vertex_tangent",
                            (Deformation::Skin, false, _) => "vertex_skin",
                            (Deformation::Skin, true, _) => "vertex_skin_tangent",
                            (Deformation::Morph, false, _) => "vertex_morph",
                            (Deformation::Morph, true, _) => "vertex_morph_tangent",
                            (Deformation::SkinMorph, false, _) => "vertex_skin_morph",
                            (Deformation::SkinMorph, true, _) => "vertex_skin_morph_tangent",
                        },
                    ),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: vertex_constants,
                        ..Default::default()
                    },
                    buffers: &buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: custom_fragment.unwrap_or(shader),
                    entry_point: Some(match output.capture_geometry {
                        Some(GeometryOutput::Named(mask))
                            if mask == 1 << CaptureAttachment::Depth.index() =>
                        {
                            "fragment_capture_depth"
                        }
                        Some(GeometryOutput::Sampled(mask, _))
                            if mask == 1 << CaptureAttachment::Depth.index() =>
                        {
                            "fragment_capture_depth_msaa"
                        }
                        Some(GeometryOutput::Named(_)) => "fragment_capture_geometry",
                        Some(GeometryOutput::Data(_)) => "fragment_capture_data",
                        Some(GeometryOutput::Sampled(..)) => "fragment_capture_lit_msaa",
                        Some(GeometryOutput::Combined(..)) if output.multisampling() => {
                            if surface.clearcoat {
                                "fragment_capture_lit_msaa_coat"
                            } else {
                                "fragment_capture_lit_msaa"
                            }
                        }
                        Some(GeometryOutput::Combined(..)) => {
                            match (writes_material_data, surface.clearcoat) {
                                (false, false) => "fragment_capture_lit",
                                (false, true) => "fragment_capture_lit_coat",
                                (true, false) => "fragment_capture_lit_data",
                                (true, true) => "fragment_capture_lit_data_coat",
                            }
                        }
                        Some(GeometryOutput::Surface) => "fragment_main",
                        None => match (
                            output.screen_indirect_light.enabled(),
                            output.screen_reflections,
                            output.weighted(),
                            surface.clearcoat,
                        ) {
                            (true, _, _, false) => "fragment_indirect",
                            (true, _, _, true) => "fragment_indirect_coat",
                            (false, true, _, false) => "fragment_screen",
                            (false, true, _, true) => "fragment_screen_coat",
                            (false, false, false, false) if solid => "fragment_solid",
                            (false, false, false, false) => "fragment_main",
                            (false, false, false, true) => "fragment_coated",
                            (false, false, true, false) => "fragment_weighted",
                            (false, false, true, true) => "fragment_weighted_coated",
                        },
                    }),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: fragment_constants,
                        ..Default::default()
                    },
                    targets: if let Some((targets, len)) = &combined_targets {
                        &targets[..*len]
                    } else if let Some(targets) = &data_targets {
                        let len = targets
                            .iter()
                            .rposition(Option::is_some)
                            .map_or(0, |index| index + 1);
                        &targets[..len]
                    } else if let Some(targets) = &geometry_targets
                        && matches!(output.capture_geometry, Some(GeometryOutput::Named(_)))
                    {
                        targets
                    } else if output.screen_data() {
                        &reflection_targets
                    } else if output.weighted() {
                        &WEIGHTED_TARGETS
                    } else {
                        &ordinary
                    },
                }),
                primitive: mesh_primitive(
                    surface.topology,
                    surface.expanded(),
                    output.raster,
                    output.reverse_winding,
                    state.cull.unwrap_or(surface.cull),
                ),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: output.depth_format(),
                    depth_write_enabled: Some(state.depth_write.unwrap_or_else(|| {
                        output.capture_geometry.is_some()
                            || if surface.depth_draw == MeshDepthDraw::OpaquePrepass
                                && !material_prepass
                            {
                                !surface.blend
                            } else {
                                surface.depth_draw.writes_color_depth(surface.blend)
                            }
                    })),
                    depth_compare: Some(depth_compare(
                        state,
                        if output.capture_geometry.is_none()
                            && surface.depth_draw == MeshDepthDraw::OpaquePrepass
                            && material_prepass
                        {
                            wgpu::CompareFunction::LessEqual
                        } else {
                            wgpu::CompareFunction::Less
                        },
                        output.reverse_depth,
                    )),
                    stencil: stencil_state(state),
                    bias: Default::default(),
                }),
                multisample: output.multisample_state(),
                multiview_mask: None,
                cache: None,
            })
        };
        let format = if output.weighted() {
            None
        } else {
            output.format_override
        };
        let key = (
            (mode, output.sample_count),
            index,
            output.screen_reflections,
            output.screen_indirect_light,
            output.lightmapped,
            output.weighted(),
            output.model_particles,
            output.fog,
            surface.blend_mode,
            surface.depth_draw,
            surface.cull,
            (
                (
                    (
                        direct_lighting,
                        global_directional_count,
                        output.receiver,
                        solid,
                    ),
                    texture_maps,
                    alpha_mask,
                    linear_tint,
                    surface.channel_remapping,
                    surface.separate_surface_maps,
                    surface.reflection_map,
                    surface.height_mapped,
                    surface.tinted_dielectric,
                    LayerFeatures {
                        iridescence: surface.iridescent,
                        sheen: surface.sheen,
                        scattering: surface.scattering,
                        diffuse_transmission: surface.diffuse_transmission,
                    },
                ),
                vertex_colors,
                surface.vertex_masks,
                surface.custom_base_fresnel,
                surface.custom_coat_fresnel,
                surface.anisotropy,
                output.capture_geometry,
                (
                    fixed_state(output.pipeline_state),
                    output.attachment_blends.cloned(),
                ),
                output.depth_format(),
                output.raster,
                format,
                (
                    output.reverse_depth,
                    output.lod_fade,
                    output.encode_srgb,
                    output.debug_material,
                    (output.depthless, output.light_ambient),
                    linked,
                    surface.binormals,
                    surface.topology,
                    surface.unlit_primitive,
                    surface.wide_points,
                    surface.wide_lines,
                    surface.replace_instance_rgb,
                ),
            ),
        );
        if (custom.is_some() || augment.is_some())
            && let Some(pipeline) = self.custom.get(
                device,
                (custom.map(|program| program.source), augment),
                (custom_slots, augment_slots),
                (
                    wireframe,
                    linked_samples,
                    surface.binormals != BinormalSource::Derived,
                    surface.reflection_map,
                    line_mode,
                ),
                (surface_only
                    && specialize_materials
                    && !wireframe
                    && !linked
                    && surface.binormals == BinormalSource::Derived
                    && !surface.reflection_map
                    && line_mode.is_none()
                    && matches!(output.receiver.taps, 4 | 8 | 16))
                .then_some(output.receiver),
                key.clone(),
                &self.capture_shader_constants,
                create,
            )
        {
            return (pipeline, false, false);
        }
        let default = || {
            create(
                None,
                false,
                &ShaderValues::default(),
                &ShaderValues::default(),
            )
        };
        let pipeline = if linked
            || solid
            || !output.sample_count.default_pipeline()
            || surface.unlit_primitive
            || surface.replace_instance_rgb
            || surface.topology != MeshTopology::Triangles
            || surface.binormals != BinormalSource::Derived
            || output.depth_format() != DEPTH_FORMAT
            || output.reverse_depth
            || output.lod_fade
            || format.is_some()
            || output.pipeline_state != CapturePipelineState::default()
            || output.screen_data()
            || output.capture_geometry.is_some()
            || output.lightmapped
            || output.debug_material
            || output.light_ambient
            || output.model_particles
            || output.fog != FogMode::Off
            || surface.blend_mode != MeshBlendMode::SourceOver
            || surface.depth_draw != MeshDepthDraw::OpaqueOnly
            || surface.cull == MeshCullMode::Front
            || !direct_lighting
            || global_directional_count.is_some()
            || linear_tint
            || texture_maps
            || alpha_mask
            || surface.channel_remapping
            || surface.separate_surface_maps
            || surface.reflection_map
            || surface.height_mapped
            || surface.tinted_dielectric
            || surface.iridescent
            || surface.sheen
            || surface.scattering
            || surface.diffuse_transmission
            || !surface.vertex_colors
            || surface.vertex_masks
            || surface.custom_base_fresnel
            || surface.custom_coat_fresnel
            || surface.anisotropy
        {
            self.specialized.entry(key).or_insert_with(default)
        } else if output.weighted() {
            self.weighted[mode][surface.index() + 8 * deformation as usize]
                .get_or_insert_with(default)
        } else {
            self.variants[mode][index].get_or_insert_with(default)
        };
        (pipeline, false, false)
    }

    pub(in crate::scene3d) fn material_shader_builds(&self) -> u64 {
        self.custom.builds
    }

    pub(in crate::scene3d) fn cached_draw_pipelines(&self) -> usize {
        let programs = self
            .variants
            .iter()
            .flatten()
            .chain(self.weighted.iter().flatten())
            .chain(self.skybox.iter())
            .flatten()
            .chain(self.skybox_formats.values())
            .chain(self.specialized.values())
            .chain(self.compact_variants.values())
            .chain(
                self.custom
                    .programs
                    .iter()
                    .flat_map(|program| program.pipelines.values()),
            );
        #[cfg(xrg_live)]
        let programs = programs.chain(self.receiver_trials.pipelines());
        programs.collect::<std::collections::HashSet<_>>().len()
    }

    pub(in crate::scene3d) fn skybox(
        &mut self,
        device: &wgpu::Device,
        output: ColorOutput,
        ignore_depth: bool,
        screen_sky: bool,
        ordered: Option<CapturePipelineState>,
    ) -> &wgpu::RenderPipeline {
        let ordered = ordered.map(|state| CapturePipelineState {
            depth_compare: state.depth_compare,
            stencil: state.stencil.map(|mut stencil| {
                stencil.reference = 0;
                stencil.write_mask = 0;
                stencil.fail = CaptureStencilOp::Keep;
                stencil.depth_fail = CaptureStencilOp::Keep;
                stencil.pass = CaptureStencilOp::Keep;
                stencil
            }),
            color_write_mask: state.color_write_mask,
            ..CapturePipelineState::default()
        });
        let stage = if output.screen_indirect_light == IndirectLayout::Diffuse {
            3
        } else if output.screen_indirect_light.enabled() {
            2
        } else {
            usize::from(output.screen_reflections)
        };
        let ignore_depth = ignore_depth && output.fog != FogMode::Off;
        let index = 2 * (stage + 4 * output.fog as usize)
            + usize::from(output.multisampling())
            + 8 * FogMode::COUNT * usize::from(output.hdr)
            + 16 * FogMode::COUNT * usize::from(ignore_depth)
            + 32 * FogMode::COUNT * usize::from(output.stenciled())
            + 64 * FogMode::COUNT * usize::from(output.reverse_depth);
        let create = || {
            let targets = surface_targets(output.multisampling(), output.screen_indirect_light);
            let ordinary = [Some(wgpu::ColorTargetState {
                format: output.format(),
                blend: None,
                write_mask: ordered.map_or(wgpu::ColorWrites::ALL, |state| {
                    wgpu::ColorWrites::from_bits_truncate(u32::from(state.color_write_mask))
                }),
            })];
            let mut stencil = ordered.map_or_else(wgpu::StencilState::default, stencil_state);
            stencil.write_mask = 0;
            let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("XRack skybox pipeline layout"),
                bind_group_layouts: &[Some(&self.globals), None, Some(&self.environment)],
                immediate_size: 0,
            });
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("XRack skybox"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: self.shader.get_or_init(|| standard_mesh_shader(device)),
                    entry_point: Some("sky_vertex"),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &[("REVERSE_DEVICE_DEPTH", f64::from(output.reverse_depth))],
                        ..Default::default()
                    },
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: self.shader.get_or_init(|| standard_mesh_shader(device)),
                    entry_point: Some(if output.screen_indirect_light.enabled() {
                        "sky_with_indirect"
                    } else if output.screen_reflections {
                        "sky_with_surfaces"
                    } else {
                        "sky_fragment"
                    }),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &[
                            ("SCREEN_SPACE_SKY", f64::from(screen_sky)),
                            (
                                "VOLUMETRIC_FOG",
                                f64::from(u8::from(output.fog != FogMode::Off)),
                            ),
                            ("FOG_SCATTERING", f64::from(u8::from(output.fog.lit()))),
                            (
                                "FOG_HEIGHT_PROFILE",
                                f64::from(u8::from(output.fog.profiled())),
                            ),
                            ("FOG_DENSITY_NOISE", f64::from(u8::from(output.fog.noisy()))),
                        ],
                        ..Default::default()
                    },
                    targets: if output.screen_data() {
                        &targets
                    } else {
                        &ordinary
                    },
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: output.depth_format(),
                    depth_write_enabled: Some(false),
                    depth_compare: Some(ordered.map_or_else(
                        || {
                            if output.fog != FogMode::Off && !ignore_depth {
                                wgpu::CompareFunction::Equal
                            } else {
                                wgpu::CompareFunction::Always
                            }
                        },
                        |state| {
                            depth_compare(state, wgpu::CompareFunction::Equal, output.reverse_depth)
                        },
                    )),
                    stencil,
                    bias: Default::default(),
                }),
                multisample: output.multisample_state(),
                multiview_mask: None,
                cache: None,
            })
        };
        if let Some(format) = output.format_override.or_else(|| {
            (ordered.is_some()
                || output.depth_format() != DEPTH_FORMAT
                || output.reverse_depth
                || screen_sky
                || !output.sample_count.default_pipeline())
            .then(|| output.format())
        }) {
            self.skybox_formats
                .entry((
                    index,
                    format,
                    output.depth_format(),
                    screen_sky,
                    output.sample_count,
                    ordered,
                ))
                .or_insert_with(create)
        } else {
            self.skybox[index].get_or_insert_with(create)
        }
    }
}
