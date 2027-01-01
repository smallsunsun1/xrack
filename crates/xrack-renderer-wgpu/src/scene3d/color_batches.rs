//! Schedule opaque, transparent, and painter-ordered batches.

use super::*;

impl MeshColorDraws<'_> {
    pub(super) fn batches(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut RecordedRenderPass<'_>,
        stats: &mut SceneDrawStats,
        (output, bundle_draws): (ColorOutput, Option<&[OpaqueBundleDraw]>),
        (reflections, lightmaps): (ColorEnvironments<'_>, Option<&LightmapBindings<'_>>),
    ) {
        if !output.draws_geometry() {
            return;
        }
        let mut bound_instances = None;
        let mut active = MeshDrawState::default();
        let mut active_environment = reflections.fallback.clone();
        let mut active_lightmap = None;
        // A validated opaque key already contains the ordered, filtered
        // commands. Do not walk the entire draw list again or linearly scan
        // the key once per source. Keep the original indirect ordinal.
        let retained = bundle_draws.into_iter().flatten().map(|cmd| {
            (
                cmd.ordinal,
                instances::ColorDraw {
                    shared_skin: false,
                    source: cmd.source,
                    compacted: cmd.compacted,
                    instances: cmd.instances.clone(),
                },
                Some(cmd),
            )
        });
        let direct = self
            .set
            .color_draws(self.plan, self.visibility)
            .take(if bundle_draws.is_none() {
                usize::MAX
            } else {
                0
            })
            .enumerate()
            .map(|(i, d)| (i, d, None));
        for (ordinal, draw, bundle_draw) in retained.chain(direct) {
            let object = &self.objects[draw.source as usize];
            let kind = self
                .plan
                .and_then(|p| p.indirect.as_ref())
                .and_then(|i| i.lod_meshes.get(ordinal))
                .unwrap_or(&object.mesh);
            let has_parts = match output.pass {
                ColorPass::Opaque => kind.has_opaque_parts(),
                ColorPass::Transmission => kind.has_depth_writing_transmission(),
                ColorPass::Transparent | ColorPass::Weighted => !kind.blended_parts().is_empty(),
            };
            if !has_parts {
                continue;
            }
            let packet = self
                .triangles
                .filter(|_| matches!(output.pass, ColorPass::Opaque))
                .and_then(|packets| packets.get(&draw.source));
            if packet.is_some() {
                self.geometry.bind_instances(pass, draw.instances.start);
                bound_instances = None;
            } else {
                self.bind_instances(pass, &mut bound_instances, &draw);
            }
            let mesh = meshes.get_for_raster(device, queue, kind, output.raster);
            mesh.bind(pass);
            let filtered = bundle_draw.and_then(|draw| draw.indices.as_deref());
            let output = ColorOutput {
                compact_projection: bundle_draw
                    .map_or(output.compact_projection, |draw| draw.compact_projection),
                ..output
            };
            if let Some(packet) = packet {
                pass.set_index_buffer(packet.elements.slice(..), wgpu::IndexFormat::Uint32);
                stats.gpu_triangle_batches += 1;
            } else if let Some(indices) = filtered {
                pass.set_index_buffer(indices.buffer.slice(..), wgpu::IndexFormat::Uint16);
            }
            active.packed_vertices = false;
            let mut lightmapped = false;
            if let Some(bindings) = lightmaps {
                let map = object
                    .lightmap
                    .as_ref()
                    .map(|map| (map.identity(), draw.compacted));
                let mapped = map.and_then(|key| bindings.mapped.get(&key));
                lightmapped = mapped.is_some();
                if active_lightmap != map {
                    pass.set_bind_group(0, mapped.unwrap_or(bindings.base), &[]);
                    active_lightmap = map;
                }
                if lightmapped {
                    mesh.bind_lightmap_uv(device, pass, kind);
                }
            }
            if packet.is_none()
                && filtered.is_none()
                && lightmaps.is_none()
                && self.material_override.is_none()
                && draw.compacted
                && matches!(output.pass, ColorPass::Opaque)
                && let Some(commands) = self.plan.and_then(|p| p.indirect.as_ref())
                && mesh.draw_palette(
                    (device, pipelines, pass),
                    kind,
                    (commands, ordinal, draw.instances.start),
                    ColorOutput {
                        reverse_winding: output.reverse_winding ^ object.is_reflected(),
                        ..output
                    },
                    stats,
                )
            {
                active.pipeline = None;
                active.batch = None;
                continue;
            }
            // A single instance preserves primitive order when extending the
            // vertex range. Reordering parts across instances could change
            // equal-depth winners. Indirect commands already encode their runs.
            let merge_direct = mesh.parts.len() > 1
                && draw.instances.len() == 1
                && instances::batch_materials()
                && matches!(output.pass, ColorPass::Opaque)
                && output.raster == RasterMode::Fill
                && !output.stenciled()
                && output.capture_geometry.is_none()
                && self.material_override.is_none()
                && packet.is_none()
                && filtered.is_none()
                && !(draw.compacted && self.plan.is_some_and(|p| p.indirect.is_some()));
            for (part_index, part) in mesh.parts.iter().enumerate().filter(|(_, part)| {
                part.visible
                    && match output.pass {
                        ColorPass::Opaque => !part.surface.blend && !part.surface.transmission,
                        ColorPass::Transmission => !part.surface.blend && part.surface.transmission,
                        ColorPass::Transparent | ColorPass::Weighted => part.surface.blend,
                    }
            }) {
                if part.joined && draw.compacted && self.plan.is_some_and(|p| p.indirect.is_some())
                {
                    stats.gpu_material_ranges_saved += 1;
                    continue;
                }
                let elements = packet.map(|p| (&p.elements, &part.vertices)).or_else(|| {
                    filtered.map(|indices| (&indices.buffer, &indices.parts[part_index]))
                });
                let merged;
                let vertices = if merge_direct {
                    let Some(range) = direct_material_run(&mesh.parts, part_index) else {
                        stats.gpu_material_ranges_saved += 1;
                        continue;
                    };
                    merged = range;
                    &merged
                } else {
                    elements.map_or(&part.vertices, |(_, v)| v)
                };
                if vertices.is_empty() {
                    continue;
                }
                if output.capture_geometry.is_some() {
                    let coverage = self
                        .material_override
                        .map_or(part.depth_coverage, |material| material.depth_coverage);
                    if coverage.is_none() && output.pipeline_state.depth_write != Some(true) {
                        continue;
                    }
                    if output.named_geometry {
                        stats.scene_capture_geometry_draws += 1;
                    } else {
                        stats.custom_effect_surface_draws += 1;
                    }
                }
                let indirect = self.plan.and_then(|p| p.indirect.as_ref());
                let indirect = indirect.filter(|_| draw.compacted);
                if let Some(commands) = indirect.filter(|i| !i.part_rows.is_empty())
                    && let Some(buffer) = self.plan.and_then(|p| p.compact.as_ref())
                {
                    let command = render_world::draws::DrawTable::part_index(
                        commands.starts[ordinal] as usize,
                    ) as usize
                        + part_index;
                    let row = commands.part_rows[command];
                    if bound_instances != Some((true, row)) {
                        pass.set_vertex_buffer(1, buffer.slice(u64::from(row) * INSTANCE_STRIDE..));
                        bound_instances = Some((true, row));
                    }
                }
                let indirect = packet.map(|p| (&p.args, 0)).or_else(|| {
                    indirect.map(|commands| {
                        (
                            &commands.args,
                            commands.starts[ordinal]
                                + render_world::draws::DrawTable::PARTS.offset(part_index as u64),
                        )
                    })
                });
                if indirect.is_some() {
                    stats.color_draws += 1;
                    stats.gpu_indirect_draws += 1;
                    // Unlike instance compaction, triangle compaction always
                    // submits exactly one instance, even for an empty cut.
                    stats.color_instances += u64::from(packet.is_some());
                } else if output.capture_geometry.is_none_or(GeometryOutput::combined) {
                    stats.submit(&draw.instances, vertices);
                }
                if lightmapped {
                    stats.lightmapped_draws += 1;
                }
                reflections.bind(
                    pass,
                    &mut active_environment,
                    Some(draw.source),
                    self.material_override
                        .map_or(&part.material, |material| &material.binding),
                );
                draw_part(
                    device,
                    pipelines,
                    pass,
                    &mut active,
                    (
                        mesh,
                        part,
                        self.material_override,
                        elements.map(|(buffer, _)| buffer),
                        vertices,
                    ),
                    (
                        draw.instances.clone(),
                        self.geometry.deformation_for(draw.source, output.raster),
                        indirect,
                    ),
                    ColorOutput {
                        lightmapped,
                        reverse_winding: output.reverse_winding ^ object.is_reflected(),
                        compact_projection: if bundle_draw
                            .is_some_and(|draw| draw.allow_flat_lighting)
                            && part.flat_lighting
                            && part.surface.cull == MeshCullMode::Back
                            && !part.surface.alpha_mask
                            && part.surface.pbr_material
                        {
                            CompactProjection::FlatOrthographic
                        } else {
                            output.compact_projection
                        },
                        ..output
                    },
                );
            }
        }
        {
            stats.xrg_material_reuses += active.material_reuses;
        }
        reflections.restore(pass, &active_environment);
    }

    pub(super) fn sorted_transparency(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut RecordedRenderPass<'_>,
        stats: &mut SceneDrawStats,
        output: ColorOutput,
        camera: &SceneCamera,
        reflections: ColorEnvironments<'_>,
    ) {
        self.paint_sorted_batches(
            (meshes, pipelines),
            (device, queue),
            pass,
            stats,
            (output, camera, reflections, None),
            self.transparent_batches(output, camera, reflections),
        );
    }

    pub(super) fn transparent_batches<'a>(
        &'a self,
        output: ColorOutput<'a>,
        camera: &'a SceneCamera,
        reflections: ColorEnvironments<'a>,
    ) -> impl Iterator<Item = SortedMeshBatch> + 'a {
        let mut draws = self
            .set
            .transparent_draws(
                camera,
                self.objects,
                self.visibility,
                output.raster == RasterMode::Fill
                    && output.capture_geometry.is_none()
                    && !output.stenciled()
                    && self.material_override.is_none()
                    && self.inline_rect.is_none(),
            )
            .peekable();

        std::iter::from_fn(move || {
            let draw = draws.next()?;
            let object = &self.objects[draw.instance as usize];
            let mut range = draw.instance..draw.instance + 1;
            let deformation = self.geometry.deformation_for(draw.instance, output.raster);
            if deformation.is_none()
                && let Some(order) = object.instance_order()
            {
                let offset = self.geometry.offset(draw.instance);
                while draws.peek().is_some_and(|next| {
                    if next.instance != range.end || next.part != draw.part {
                        return false;
                    }
                    let next_object = &self.objects[next.instance as usize];
                    next_object.mesh == object.mesh
                        && next_object.is_reflected() == object.is_reflected()
                        && next_object
                            .instance_order()
                            .is_some_and(|next| next.group == order.group)
                        && self.geometry.deformation(next.instance).is_none()
                        && self.geometry.offset(next.instance) == offset
                        && reflections.local.is_none_or(|local| {
                            local.slot(next.instance) == local.slot(draw.instance)
                        })
                }) {
                    range.end += 1;
                    draws.next();
                }
            }
            Some(SortedMeshBatch {
                instances: range,
                mesh: object.mesh.clone(),
                part: draw.part,
                reflected: object.is_reflected(),
            })
        })
    }

    pub(super) fn painter_batches(
        &self,
        camera: &SceneCamera,
    ) -> impl Iterator<Item = SortedMeshBatch> + '_ {
        let mut order = Vec::new();
        for instance in self.visibility.runs(0..self.objects.len() as u32).flatten() {
            let object = &self.objects[instance as usize];
            let transform = object.transform_rows();
            let posed = object.blended_parts();
            for (part, &center) in object.mesh.part_centers().iter().enumerate() {
                let [x, y, z] = posed
                    .binary_search_by_key(&part, |&(index, _)| index)
                    .map_or(center, |index| posed[index].1);
                let world = transform.map(|[a, b, c, d]| a * x + b * y + c * z + d);
                let depth = f64::from(camera.view_depth(world)) + object.depth_bias();
                if depth.is_finite() {
                    order.push((depth, instance, part));
                }
            }
        }
        order.sort_unstable_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        order.into_iter().map(|(_, instance, part)| {
            let object = &self.objects[instance as usize];
            SortedMeshBatch {
                instances: instance..instance + 1,
                mesh: object.mesh.clone(),
                part,
                reflected: object.is_reflected(),
            }
        })
    }

    pub(super) fn paint_sorted_batches(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut RecordedRenderPass<'_>,
        stats: &mut SceneDrawStats,
        (output, camera, reflections, lightmaps): (
            ColorOutput,
            &SceneCamera,
            ColorEnvironments<'_>,
            Option<&LightmapBindings<'_>>,
        ),
        batches: impl IntoIterator<Item = SortedMeshBatch>,
    ) {
        let mut batches = batches.into_iter().peekable();
        if batches.peek().is_none() {
            return;
        }
        let mut bound_instances = None;
        let mut active_mesh = None;
        let mut active = MeshDrawState::default();
        let mut active_environment = reflections.fallback.clone();
        let mut active_lightmap = None;
        while let Some(first) = batches.next() {
            let kind = &self.objects[first.instances.start as usize].mesh;
            let mesh = meshes.get_for_raster(device, queue, kind, output.raster);
            if active_mesh != Some(kind) {
                mesh.bind(pass);
                active.packed_vertices = false;
                active_mesh = Some(kind);
            }
            // Preserve the sorted order and reuse only the same GPU cache entry.
            let adjacent = std::iter::from_fn(|| {
                batches.next_if(|draw| {
                    let next = &self.objects[draw.instances.start as usize].mesh;
                    match (kind, next) {
                        (Mesh3D::Imported(left), Mesh3D::Imported(right)) => {
                            Arc::ptr_eq(left, right)
                        }
                        (Mesh3D::Box, Mesh3D::Box) | (Mesh3D::Sphere, Mesh3D::Sphere) => true,
                        _ => false,
                    }
                })
            });
            for draw in std::iter::once(first).chain(adjacent) {
                let source = draw.instances.start;
                self.geometry
                    .bind_instance_range(pass, &mut bound_instances, source);
                let part = &mesh.parts[draw.part];
                if !part.visible {
                    continue;
                }
                let mut lightmapped = false;
                if let Some(bindings) = lightmaps {
                    let key = self.objects[source as usize]
                        .lightmap
                        .as_ref()
                        .map(|map| (map.identity(), false));
                    let mapped = key.and_then(|key| bindings.mapped.get(&key));
                    lightmapped = mapped.is_some();
                    if active_lightmap != key {
                        pass.set_bind_group(0, mapped.unwrap_or(bindings.base), &[]);
                        active_lightmap = key;
                    }
                    if lightmapped {
                        mesh.bind_lightmap_uv(device, pass, kind);
                        stats.lightmapped_draws += 1;
                    }
                }
                let deformation = self.geometry.deformation_for(source, output.raster);
                stats.submit(&draw.instances, &part.vertices);
                reflections.bind(pass, &mut active_environment, Some(source), &part.material);
                draw_part(
                    device,
                    pipelines,
                    pass,
                    &mut active,
                    (mesh, part, None, None, &part.vertices),
                    (draw.instances, deformation, None),
                    ColorOutput {
                        lightmapped,
                        reverse_winding: output.reverse_winding ^ draw.reflected,
                        compact_projection: if camera.is_orthographic()
                            && !camera.has_custom_projection()
                            && !output.stenciled()
                            && output.raster == RasterMode::Fill
                            && output.pipeline_state == CapturePipelineState::default()
                            && part.flat_lighting
                            && !part.surface.pbr_material
                            && !part.surface.alpha_mask
                            && part.surface.cull == MeshCullMode::Back
                            && part.surface.blend_mode
                                == xrack_runtime::scene3d::MeshBlendMode::SourceOver
                            && deformation.is_none()
                        {
                            CompactProjection::FlatOrthographic
                        } else {
                            output.compact_projection
                        },
                        ..output
                    },
                );
            }
        }
        if let Some(bindings) = lightmaps {
            pass.set_bind_group(0, bindings.base, &[]);
        }
        reflections.restore(pass, &active_environment);
    }
}

pub(super) fn transparency_weight_scale(camera: &SceneCamera) -> f32 {
    let [near, far] = camera.depth_limits();
    // Weighting remains bounded when the projection reaches infinity.
    let far = if far.is_finite() {
        far
    } else {
        (near + 100.0).max(100.0)
    };
    (near.max(0.001).sqrt() * far.sqrt()).recip()
}

pub(super) fn linked_texture_budget(
    device: &wgpu::Device,
    objects: Option<&Arc<[SceneObject]>>,
    visibility: &SceneVisibility,
    particles: Option<&ParticleDraw<'_>>,
) -> bool {
    let limits = device.limits();
    if limits.max_storage_buffers_per_shader_stage < 5 + material::SCALAR_MAP_SLOTS {
        return false;
    }
    let slots = limits.max_sampled_textures_per_shader_stage;
    if slots > material::FULL_MATERIAL_TEXTURES {
        return true;
    }
    let fits = |material| material::capture_material_texture_count(device, material) < slots;
    objects.is_none_or(|objects| {
        objects.iter().enumerate().all(|(index, object)| {
            !visibility.contains(index as u32)
                || object
                    .mesh
                    .materials()
                    .iter()
                    .filter(|material| material.is_blended())
                    .all(fits)
        })
    }) && particles.is_none_or(|draw| {
        draw.model_meshes()
            .all(|mesh| mesh.materials().iter().all(fits))
    })
}

pub(super) fn receives_occlusion(mesh: &Mesh3D) -> bool {
    mesh.parts().is_empty()
        || mesh.sections().any(|(_, material)| {
            material.is_some_and(|material| {
                !material.is_blended()
                    && material.depth_draw_mode != MeshDepthDraw::Never
                    && material.pbr.is_some()
                    && material.transmission_blur().is_none()
            })
        })
}

pub(super) fn draw_model_particles(
    reflections: ColorEnvironments<'_>,
    (batches, zero_data): (&[ModelParticleBatch], &wgpu::Buffer),
    (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pass: &mut RecordedRenderPass<'_>,
    stats: &mut SceneDrawStats,
    output: ColorOutput,
) {
    if !output.draws_geometry() {
        return;
    }
    let output = ColorOutput {
        model_particles: true,
        lod_fade: false,
        ..output
    };
    let mut active = MeshDrawState::default();
    let mut active_environment = reflections.fallback.clone();
    for batch in batches {
        deform::bind_instance_streams(pass, &batch.instances, zero_data);
        for prototype in batch.meshes.iter() {
            let mesh = meshes.get_for_raster(device, queue, prototype, output.raster);
            mesh.bind(pass);
            active.packed_vertices = false;
            for part in mesh.parts.iter().filter(|part| part.visible) {
                let translucent = batch.fading || part.surface.blend;
                let draw = match output.pass {
                    ColorPass::Opaque => {
                        !translucent && (output.depthless || !part.surface.transmission)
                    }
                    ColorPass::Transmission => !translucent && part.surface.transmission,
                    ColorPass::Transparent | ColorPass::Weighted => translucent,
                };
                if !draw {
                    continue;
                }
                let range = 0..batch.count;
                if output.capture_geometry.is_some() {
                    if part.depth_coverage.is_none()
                        && output.pipeline_state.depth_write != Some(true)
                    {
                        continue;
                    }
                    if output.named_geometry {
                        stats.scene_capture_geometry_draws += 1;
                    } else {
                        stats.custom_effect_surface_draws += 1;
                    }
                }
                if output.capture_geometry.is_none_or(GeometryOutput::combined) {
                    stats.submit(&range, &part.vertices);
                    stats.particle_model_draws += 1;
                }
                reflections.bind(pass, &mut active_environment, None, &part.material);
                draw_part(
                    device,
                    pipelines,
                    pass,
                    &mut active,
                    (mesh, part, None, None, &part.vertices),
                    (range, None, None),
                    output,
                );
            }
        }
    }
    reflections.restore(pass, &active_environment);
}

pub(super) fn mesh_color_surface(
    mesh: &MeshBuffer,
    surface: Surface,
    mode: Deformation,
    output: ColorOutput,
) -> Surface {
    let binormals = if !surface.vertex_tangents {
        BinormalSource::Derived
    } else if mode.morph() && mesh.morph.as_ref().is_some_and(|morph| morph.binormals) {
        BinormalSource::Morph
    } else if mode == Deformation::Rigid && mesh.binormals.is_some() {
        BinormalSource::Vertex
    } else {
        BinormalSource::Derived
    };
    Surface {
        blend: surface.blend || output.model_particles && output.transparent(),
        all_white_colors: mode == Deformation::Rigid && mesh.all_white_colors,
        packed_vertices: mode == Deformation::Rigid && mesh.packed_vertices.is_some(),
        binormals,
        ..surface
    }
}

fn draw_part(
    device: &wgpu::Device,
    pipelines: &mut Pipelines,
    pass: &mut RecordedRenderPass<'_>,
    active: &mut MeshDrawState,
    (mesh, part, replacement, filtered_index, vertices): (
        &MeshBuffer,
        &GpuPart,
        Option<&GpuReplayMaterial>,
        Option<&wgpu::Buffer>,
        &Range<u32>,
    ),
    (instances, deformation, indirect): (
        Range<u32>,
        Option<&DeformationBinding>,
        Option<(&wgpu::Buffer, u64)>,
    ),
    output: ColorOutput,
) {
    if !part.visible {
        return;
    }
    let mode = deformation.map_or(Deformation::Rigid, |binding| binding.mode);
    let (material, surface) = replacement.map_or((&part.material, part.surface), |replacement| {
        (
            &replacement.binding,
            Surface {
                topology: part.surface.topology,
                wide_points: part.surface.wide_points,
                wide_lines: part.surface.wide_lines,
                ..replacement.surface
            },
        )
    });
    let surface = mesh_color_surface(mesh, surface, mode, output);
    let shader =
        material.program(output.writes_material_data() && pipelines.capture_augment.is_none());
    let selection = MeshPipelineKey {
        surface,
        deformation: mode,
        lightmapped: output.lightmapped,
        reverse_winding: output.reverse_winding,
        compact_projection: output.compact_projection,
        selection_highlight: output.selection_highlight,
        shader: shader.map(|program| {
            (
                Arc::as_ptr(program.source) as *const () as usize,
                program.slots,
                program.kinds,
            )
        }),
    };
    if active
        .pipeline
        .as_ref()
        .is_none_or(|(key, _, _)| *key != selection)
    {
        let (pipeline, compact, packed) =
            pipelines.get(device, surface, output, selection.deformation, shader);
        pass.set_pipeline(pipeline);
        active.pipeline = Some((selection, compact, packed));
        {
            active.batch = None;
        }
    }
    let compact = active.pipeline.is_some_and(|(_, compact, _)| compact);
    let packed = active.pipeline.is_some_and(|(_, _, packed)| packed);
    if active.packed_vertices != packed {
        let vertices = if packed {
            mesh.packed_vertices.as_ref().unwrap_or(&mesh.vertices)
        } else {
            &mesh.vertices
        };
        pass.set_vertex_buffer(0, vertices.slice(..));
        active.packed_vertices = packed;
    }
    mesh.bind_deformation(pass, deformation, surface.wide_lines);
    if compact {
        material.bind_compact(device, &pipelines.compact_material, pass);
    } else {
        let group = material.color(device, shader.map_or(0, |program| program.slots));
        let reused = instances::batch_materials() && group.reuse(&mut active.batch, pass);
        if !reused {
            group.bind(pass);
        }
        if reused {
            active.material_reuses += 1;
        }
    }
    let index = filtered_index.or_else(|| mesh.index.as_ref().map(|(buffer, _)| buffer));
    if let Some((args, offset)) = indirect {
        pass.observe_mesh(mesh.label, &mesh.vertices, index);
        pass.indirect(args, offset, index.is_some());
    } else {
        mesh.draw_elements(pass, index, vertices.clone(), instances);
    }
}
