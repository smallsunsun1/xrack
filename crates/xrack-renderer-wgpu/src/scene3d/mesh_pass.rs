//! Select a reusable bundle only when the pass can be replayed with identical
//! bindings and order. Command observers always see the individual draw calls.
use super::*;

/// Only present if transparent meshes need a separate draw. Direct draws
/// have no cache key. The key stays on the stack even on a cache miss.
#[derive(Default)]
pub(super) struct TransparentDraw {
    key: Option<TransparentBundleKey>,
}

pub(super) struct MeshPass<'a> {
    pub(super) bundle: MeshBundlePass<'a>,
    pub(super) queue: &'a wgpu::Queue,
    pub(super) output: ColorOutput<'a>,
    pub(super) camera: &'a SceneCamera,
    pub(super) raster_camera: &'a SceneCamera,
    pub(super) reflections: ColorEnvironments<'a>,
    pub(super) lightmaps: Option<&'a LightmapBindings<'a>>,
}

pub(super) struct ReplayPolicy {
    pub(super) standalone: bool,
    pub(super) shaded_replay: bool,
    pub(super) has_shadows: bool,
    pub(super) has_occlusion: bool,
    pub(super) sorted_without_grid: bool,
}

impl MeshPass<'_> {
    fn reusable_bindings(
        &self,
        draws: &MeshColorDraws<'_>,
        policy: &ReplayPolicy,
        shaded: bool,
    ) -> Option<MeshBundleBindings> {
        let output = self.bundle.output;
        let ordinary = draws.triangles.is_none()
            && (output.compact_view
                || (draws.plan.is_some_and(|p| p.indirect.is_some())
                    && !self.raster_camera.has_custom_projection()
                    && output.no_sections))
            && output.direct_lighting
            && output.global_directional_count.is_some()
            && !policy.has_shadows
            && !policy.has_occlusion;
        let compatible = (ordinary || shaded)
            && SceneUploads::supported(self.bundle.device)
            && policy.standalone
            && (shaded || draws.region == CaptureRegion::Full)
            && self.lightmaps.is_none()
            && !output.stenciled()
            && output.pipeline_state == CapturePipelineState::default()
            && output.capture_geometry.is_none()
            && !output.lod_fade
            && !output.debug_material
            && output.attachment_blends.is_none();
        if !compatible {
            return None;
        }
        let (globals, environment) = self.bundle.bindings;
        draws.bundle_bindings(globals, environment, output)
    }

    fn transparent_draw(
        &self,
        draws: &MeshColorDraws<'_>,
        bindings: Option<MeshBundleBindings>,
        bundle_key: Option<&mut OpaqueBundleKey>,
    ) -> Option<TransparentDraw> {
        if self.raster_camera.is_orthographic()
            && let Some(key) = bundle_key
        {
            let alpha: Vec<_> = draws
                .transparent_batches(self.output, self.camera, self.reflections)
                .collect();
            if alpha.iter().all(|draw| {
                bundle_mesh_compatible(&draw.mesh)
                    && draws
                        .geometry
                        .deformation_for(draw.instances.start, self.output.raster)
                        .is_none()
            }) {
                key.transparent = Some(alpha);
                return None;
            }
        }
        let key = bindings.and_then(|bindings| {
            draws.transparent_bundle_key(bindings, self.output, self.camera, self.reflections)
        });
        Some(TransparentDraw { key })
    }

    pub(super) fn opaque(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        draws: &MeshColorDraws<'_>,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        cache: &mut VecDeque<MeshBundle<OpaqueBundleKey>>,
        stats: &mut SceneDrawStats,
        policy: ReplayPolicy,
    ) -> Option<TransparentDraw> {
        let opaque_output = self.bundle.output;
        let output = self.output;
        let reflections = self.reflections;
        let use_bundle = !pass.records_commands();
        let shaded = policy.shaded_replay
            && use_bundle
            && opaque_output.no_sections
            && opaque_output.draws_geometry()
            && !opaque_output.linked_transparency
            && !opaque_output.model_particles
            && reflections.local.is_none();
        let bindings = self.reusable_bindings(draws, &policy, shaded);
        let mut bundle_key = bindings.as_ref().and_then(|bindings| {
            draws.opaque_bundle_key(
                (meshes, self.bundle.device, self.queue),
                bindings.clone(),
                opaque_output,
                orthographic_indices::View::new(self.raster_camera, draws.point_extent)
                    // Only the camera color pass uses these indices. Shadow
                    // casters must keep the full mesh seen from the light.
                    .filter(|_| {
                        !shaded
                            || (draws.region == CaptureRegion::Full
                                && draws.triangles.is_none()
                                && draws.geometry.deformations.iter().all(Option::is_none))
                    }),
            )
        });
        let transparent =
            if !shaded && use_bundle && policy.sorted_without_grid && draws.plan.is_none() {
                self.transparent_draw(draws, bindings, bundle_key.as_mut())
            } else {
                Some(TransparentDraw::default())
            };
        #[cfg(target_os = "macos")]
        if !shaded
            && use_bundle
            && opaque_output.compact_projection == CompactProjection::Perspective
            && pipelines.can_prepare_compact_pipelines()
            && let Some(key) = &bundle_key
        {
            let alpha = transparent.as_ref().and_then(|draw| draw.key.as_ref());
            pipelines.prepare_compact_pipelines(self.bundle.device, |add| {
                draws.visit_compact_pipeline_keys(
                    self.bundle.device,
                    self.queue,
                    meshes,
                    (key, alpha),
                    (opaque_output, output),
                    add,
                );
            });
        }
        let tracked = shaded && policy.has_shadows && policy.has_occlusion && bundle_key.is_some();
        let animated = tracked
            && bundle_key
                .as_ref()
                .is_some_and(|k| k.draws.iter().any(|draw| draw.deformation.is_some()));
        stats.shaded_bundle_candidates += u64::from(tracked);
        // Small views and sorted alpha retain the single-bundle fast path.
        // Paged replay is bounded independently of scene size. Each page
        // starts with fresh vertex/material state and both global bindings.
        const PAGE: usize = 32;
        const MAX_PAGES: usize = 32;
        if use_bundle
            && animated
            && let Some(key) = bundle_key.as_ref()
            && key.transparent.is_none()
            && (PAGE * 3..=PAGE * MAX_PAGES).contains(&key.draws.len())
            && let Some(mut page) = bundle_key.take()
        {
            let mut commands = std::mem::take(&mut page.draws).into_iter();
            let mut complete = true;
            while commands.len() != 0 {
                let mut page_key = OpaqueBundleKey {
                    region: page.region,
                    bindings: page.bindings.clone(),
                    draws: Vec::with_capacity(PAGE),
                    transparent: None,
                };
                page_key.draws.extend(commands.by_ref().take(PAGE));
                let before = stats.color_draws;
                stats.opaque_page_candidates += 1;
                let hit = self.bundle.draw(
                    pass,
                    cache,
                    MAX_PAGES * 2,
                    Some(page_key),
                    stats,
                    |pass, stats, key| {
                        draws.batches(
                            (meshes, pipelines),
                            (self.bundle.device, self.queue),
                            pass,
                            stats,
                            (opaque_output, key.map(|k| k.draws.as_slice())),
                            (reflections, self.lightmaps),
                        );
                    },
                );
                if hit {
                    stats.opaque_page_hits += 1;
                    stats.opaque_page_draws += stats.color_draws - before;
                    stats.bundled_shaded_draws += stats.color_draws - before;
                }
                complete &= hit;
            }
            if complete {
                stats.viewport_bundle_hits += 1;
                stats.shaded_bundle_hits += 1;
                stats.animated_bundle_hits += 1;
            }
            return transparent;
        }
        let prior_draws = stats.color_draws;
        let hit = self.bundle.draw(
            pass,
            cache,
            RETAINED_MESH_VIEWS,
            bundle_key,
            stats,
            |pass, stats, key| {
                draws.batches(
                    (meshes, pipelines),
                    (self.bundle.device, self.queue),
                    pass,
                    stats,
                    (opaque_output, key.map(|key| key.draws.as_slice())),
                    (reflections, self.lightmaps),
                );
                if let Some(alpha) = key.and_then(|key| key.transparent.as_deref()) {
                    draws.paint_sorted_batches(
                        (meshes, pipelines),
                        (self.bundle.device, self.queue),
                        pass,
                        stats,
                        (output, self.camera, reflections, None),
                        alpha.iter().cloned(),
                    );
                }
            },
        );
        stats.viewport_bundle_hits += u64::from(hit);
        if hit && tracked {
            stats.shaded_bundle_hits += 1;
            stats.animated_bundle_hits += u64::from(animated);
            stats.bundled_shaded_draws += stats.color_draws - prior_draws;
        }
        transparent
    }

    pub(super) fn transparent(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        draws: &MeshColorDraws<'_>,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        cache: &mut VecDeque<MeshBundle<TransparentBundleKey>>,
        stats: &mut SceneDrawStats,
        draw: TransparentDraw,
    ) {
        let output = self.output;
        let reflections = self.reflections;
        if self.lightmaps.is_some() {
            pass.set_bind_group(0, self.bundle.bindings.0, &[]);
        }
        let hit = self.bundle.draw(
            pass,
            cache,
            RETAINED_MESH_VIEWS,
            draw.key,
            stats,
            |pass, stats, key| {
                if let Some(key) = key {
                    draws.paint_sorted_batches(
                        (meshes, pipelines),
                        (self.bundle.device, self.queue),
                        pass,
                        stats,
                        (output, self.camera, reflections, None),
                        key.draws.iter().map(|(batch, _)| batch.clone()),
                    );
                } else {
                    draws.sorted_transparency(
                        (meshes, pipelines),
                        (self.bundle.device, self.queue),
                        pass,
                        stats,
                        output,
                        self.camera,
                        reflections,
                    );
                }
            },
        );
        stats.viewport_transparent_bundle_hits += u64::from(hit);
    }
}

/// The same one-based triangle-to-material convention as the streamed
/// world. A vertex shared across slots cannot be given one unambiguous ID.
pub(super) struct Palette {
    slots: wgpu::Buffer,
    textures: Option<wgpu::BindGroup>,
    materials: wgpu::BindGroup,
}

impl Palette {
    fn build(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        textures: Option<&wgpu::BindGroupLayout>,
        kind: &Mesh3D,
        mesh: &MeshBuffer,
    ) -> Option<Self> {
        use xrack_runtime::scene3d::MeshIndexElements;
        let indices = kind.draw_indices()?;
        let textures = if let Some(layout) = textures {
            let mut samplers = Vec::new();
            let mut views = Vec::new();
            for p in &mesh.parts {
                let (view, s) = p.material.indexed_base.as_ref()?;
                samplers.push(s);
                views.push(view);
            }
            // No partially-bound descriptor feature is required.
            let slots = super::texture_slots(&device.limits()) as usize;
            views.resize(slots, views[0]);
            samplers.resize(slots, samplers[0]);
            Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Resident base texture palette"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureViewArray(&views),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::SamplerArray(&samplers),
                    },
                ],
            }))
        } else {
            None
        };
        let mut triangles = vec![0; kind.vertices().len() / 3];
        let mut bytes = Vec::with_capacity(64 * 80);
        for (slot, part) in mesh.parts.iter().enumerate() {
            let span = &part.vertices;
            if span.start % 3 != 0 || span.end % 3 != 0 {
                return None;
            }
            render_world::draws::assign_material(
                &mut triangles,
                (span.start / 3) as usize..(span.end / 3) as usize,
                slot,
            )
            .ok()?;
            append_floats(
                &mut bytes,
                part.material.compact_words.into_iter().flatten(),
            );
        }
        bytes.resize(64 * 80, 0);
        let mut slots = vec![0u32; indices.rows.len()];
        for (i, id) in triangles.into_iter().enumerate() {
            if id == 0 {
                return None;
            }
            for j in i * 3..i * 3 + 3 {
                let vertex = match &indices.elements {
                    MeshIndexElements::U16(elements) => usize::from(*elements.get(j)?),
                    MeshIndexElements::U32(elements) => *elements.get(j)? as usize,
                };
                let dst = slots.get_mut(vertex)?;
                if *dst != 0 && *dst != id {
                    return None;
                }
                *dst = id;
            }
        }
        let slot_bytes: Vec<_> = slots
            .into_iter()
            .flat_map(|id| id.saturating_sub(1).to_ne_bytes())
            .collect();
        let slots = buffer(
            device,
            "Resident material IDs",
            &slot_bytes,
            wgpu::BufferUsages::VERTEX,
        );
        let uniform = buffer(
            device,
            "Resident material factors",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        let materials = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Indexed material palette"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            }],
        });
        Some(Self {
            slots,
            materials,
            textures,
        })
    }
}

impl MeshBuffer {
    pub(super) fn draw_palette(
        &self,
        (device, pipelines, pass): (&wgpu::Device, &mut Pipelines, &mut RecordedRenderPass<'_>),
        kind: &Mesh3D,
        (commands, ordinal, start): (&instance_compact::Indirect, usize, u32),
        output: ColorOutput<'_>,
        stats: &mut SceneDrawStats,
    ) -> bool {
        use render_world::draws::DrawTable;
        if !commands.palette
            || !(2..=64).contains(&self.parts.len())
            || self.index.is_none()
            || !instances::batch_materials()
            || !pass.allows_multi_draw()
            // A LOD command uses that level's mesh and its own material
            // span. Reject mismatched dispatches before looking up the palette.
            || (!commands.lod_meshes.is_empty() && commands.lod_meshes.get(ordinal)!=Some(kind))
            || !output.no_sections
        {
            return false;
        }
        let Some(&offset) = commands.starts.get(ordinal) else {
            return false;
        };
        let end = commands
            .starts
            .get(ordinal + 1)
            .copied()
            .unwrap_or(commands.args.size());
        if offset + DrawTable::PARTS.offset(self.parts.len() as u64) != end {
            return false;
        }
        if !commands.part_rows.is_empty() {
            let first = DrawTable::part_index(offset as usize) as usize;
            if commands.part_rows[first..first + self.parts.len()]
                .iter()
                .any(|&r| r != start)
            {
                return false;
            }
        }
        let first = &self.parts[0];
        if self.parts.iter().any(|p| {
            !p.visible
                || p.joined
                || p.surface != first.surface
                || p.material.program(false).is_some()
                || p.material.vertex.is_some()
        }) {
            return false;
        }
        let mut surface = mesh_color_surface(self, first.surface, Deformation::Rigid, output);
        let textured = surface.texture_maps;
        if textured
            && (pipelines.texture_palette.is_none()
                || self.parts.len() > super::texture_slots(&device.limits()) as usize)
        {
            return false;
        }
        surface.texture_maps = false;
        let Some(key) = pipeline::CompactPipelineKey::new(surface, output, Deformation::Rigid)
            .and_then(|key| key.as_palette(textured))
        else {
            return false;
        };
        let Some(palette) = self.palette.get_or_init(|| {
            let palette = Palette::build(
                device,
                &pipelines.palette_material,
                if textured {
                    pipelines.texture_palette.as_ref()
                } else {
                    None
                },
                kind,
                self,
            )?;
            stats.texture_palette_uploads += u64::from(palette.textures.is_some());
            stats.material_palette_uploads += 1;
            Some(palette)
        }) else {
            return false;
        };
        let Some(pipeline) = pipelines.palette_pipeline(device, key) else {
            return false;
        };
        pass.set_pipeline(pipeline);
        if !textured && let Some(vertices) = &self.packed_vertices {
            pass.set_vertex_buffer(0, vertices.slice(..));
        }
        pass.set_vertex_buffer(2, palette.slots.slice(..));
        pass.set_bind_group(1, &palette.materials, &[]);
        if let Some(textures) = &palette.textures {
            pass.set_bind_group(3, textures, &[]);
            stats.texture_palette_binds += 1;
        }
        pass.observe_mesh(
            self.label,
            &self.vertices,
            self.index.as_ref().map(|i| &i.0),
        );
        let count = self.parts.len() as u32;
        pass.indirect_group(|native| {
            DrawTable::PARTS
                .starting_at(offset)
                .draw(native, &commands.args, count, true)
        });
        stats.material_palette_binds += 1;
        stats.multi_draw_calls += 1;
        stats.multi_draw_commands += u64::from(count);
        stats.color_draws += u64::from(count);
        stats.gpu_indirect_draws += u64::from(count);
        true
    }
}
