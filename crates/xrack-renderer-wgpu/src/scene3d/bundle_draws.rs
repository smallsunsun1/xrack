//! Resolve depth prepasses, compact program keys, and reusable mesh bundles.

use super::*;

pub(super) fn shaded_bundles() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("XRACK_SHADED_BUNDLES").is_none_or(|v| v != "0"))
}

pub(super) fn bundle_mesh_compatible(mesh: &Mesh3D) -> bool {
    mesh.model_blend().is_none()
        && !matches!(mesh, Mesh3D::Imported(data)
            if !data.item_sources().is_empty() || !data.capture_sources().is_empty())
        // A fragment-only program without extra bindings is immutable in
        // the mesh key. Instance data is uploaded for every replay. Texture
        // inputs and custom vertex programs still require live preparation.
        && mesh.materials().iter().all(|material| {
            material.shader.as_ref().is_none_or(|shader| {
                shader.textures.is_empty() && shader.vertex_program().is_none()
            })
        })
}

impl MeshColorDraws<'_> {
    pub(super) fn replays(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut RecordedRenderPass<'_>,
        stats: &mut SceneDrawStats,
        (output, requests, globals): (
            ColorOutput<'_>,
            &[(&extensions::ExtensionMeshDraw, Option<Arc<ColorPlan>>)],
            &wgpu::BindGroup,
        ),
        shading: (ColorEnvironments<'_>, Option<&LightmapBindings<'_>>),
    ) {
        for (request, plan) in requests {
            let material = request
                .material
                .as_ref()
                .map(|material| meshes.replay_material(device, queue, material));
            let replay = MeshColorDraws {
                triangles: None,
                visibility: &request.visibility,
                plan: plan.as_deref(),
                material_override: material.as_deref(),
                ..*self
            };
            pass.set_blend_constant(
                request
                    .state
                    .blend_constant
                    .map_or(wgpu::Color::TRANSPARENT, gpu_blend_constant),
            );
            pass.set_bind_group(0, globals, &[]);
            replay.batches(
                (meshes, pipelines),
                (device, queue),
                pass,
                stats,
                (
                    ColorOutput {
                        pipeline_state: request.state,
                        renderables: CaptureRenderables::Opaque,
                        ..output
                    },
                    None,
                ),
                shading,
            );
        }
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(2, shading.0.fallback, &[]);
    }

    pub(super) fn bind_instances(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        active: &mut Option<(bool, u32)>,
        draw: &instances::ColorDraw,
    ) {
        let indirect = self.plan.is_some_and(|plan| plan.indirect.is_some());
        let indirect = indirect && (draw.compacted || !instances::batch_materials());
        let offset = if indirect {
            draw.instances.start
        } else if draw.compacted {
            0
        } else {
            self.geometry.offset(draw.instances.start)
        };
        let state = (draw.compacted, offset);
        if *active == Some(state) {
            return;
        }
        if draw.compacted
            && let Some(plan) = self.plan
            && let Some(instances) = &plan.compact
        {
            let data = plan
                .compact_data
                .as_ref()
                .map_or(self.geometry.zero_data, |data| &data.buffer);
            if plan.indirect.is_some() {
                pass.set_vertex_buffer(1, instances.slice(u64::from(offset) * INSTANCE_STRIDE..));
                pass.set_vertex_buffer(4, data.slice(..));
            } else {
                deform::bind_instance_streams(pass, instances, data);
            }
        } else {
            self.geometry.bind_instances(pass, offset);
        }
        *active = Some(state);
    }

    pub(super) fn depth_prepass(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut DepthPipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        camera: &wgpu::Buffer,
        (stage, load): (DepthPass, wgpu::LoadOp<f32>),
    ) -> (u64, u64) {
        let globals = pipelines.camera_group(device, camera, self.point_extent);
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack 3D depth prepass"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: target,
                    depth_ops: Some(wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            },
        );
        if let Some((origin, size)) = self.inline_rect {
            set_inline_rect(&mut pass, origin, size);
        }
        if !self.region.clip(&mut pass) {
            return (0, 0);
        }
        pass.set_bind_group(0, &globals, &[]);
        let mut total = 0;
        let mut bound_instances = None;
        let mut active = None;
        // Color compaction may omit wholly translucent batches. Depth-writing
        // translucent materials need the original visible ranges for this pass.
        let raw = match stage {
            DepthPass::Material { explicit, .. } => explicit,
            _ => self.set.has_visible_blended_depth(self.visibility),
        };
        let color_batches = (!raw)
            .then(|| self.set.color_draws(self.plan, self.visibility))
            .into_iter()
            .flatten();
        let raw_batches = raw
            .then_some(self.set.draw_ranges().iter())
            .into_iter()
            .flatten()
            .flat_map(|range| self.visibility.runs(range.clone()))
            .map(|range| instances::ColorDraw {
                shared_skin: false,
                source: range.start,
                instances: range,
                compacted: false,
            });
        let mut shared = 0;
        for (ordinal, batch) in color_batches.chain(raw_batches).enumerate() {
            let object = &self.objects[batch.source as usize];
            let kind = self
                .plan
                .and_then(|p| p.indirect.as_ref())
                .and_then(|i| i.lod_meshes.get(ordinal))
                .unwrap_or(&object.mesh);
            let eligible = match stage {
                DepthPass::Material {
                    transmission,
                    scene_opaque,
                    explicit,
                    renderables,
                    ..
                } => {
                    scene_opaque && kind.has_opaque_depth_prepass()
                        || explicit
                            && instances::mesh_material_prepass(
                                kind,
                                renderables,
                                usize::from(transmission),
                            )
                }
                _ => kind.has_auxiliary_depth(),
            };
            if !eligible {
                continue;
            }
            self.bind_instances(&mut pass, &mut bound_instances, &batch);
            let indirect = self
                .plan
                .and_then(|p| p.indirect.as_ref())
                .filter(|_| batch.compacted)
                .map(|commands| (&commands.args, commands.starts[ordinal]));
            let calls = pipelines.draw(
                device,
                &mut pass,
                &mut active,
                meshes.get(device, queue, kind),
                (
                    batch.instances,
                    self.geometry.deformation(batch.source),
                    object.is_reflected(),
                    stage,
                    indirect,
                ),
                self.geometry.shader_constants,
            );
            total += calls;
            if indirect.is_some() {
                shared += calls;
            }
        }
        (total, shared)
    }

    pub(super) fn bundle_bindings(
        &self,
        globals: &wgpu::BindGroup,
        environment: &wgpu::BindGroup,
        output: ColorOutput<'_>,
    ) -> Option<MeshBundleBindings> {
        let indirect = match self.plan {
            Some(plan) if plan.indirect.is_some() => Some((
                plan.compact.as_ref()?.clone(),
                plan.indirect.as_ref()?.args.clone(),
            )),
            _ => None,
        };
        if !self.geometry.shader_constants.is_empty()
            || !self.geometry.offsets.is_empty()
            || self.material_override.is_some()
            || output.raster != RasterMode::Fill
        {
            return None;
        }
        Some(MeshBundleBindings {
            hdr: output.hdr,
            direct_lighting: output.direct_lighting,
            fog: output.fog,
            receiver: output.receiver,
            compact_stream: self.plan.and_then(|plan| plan.compact.clone()),
            instance_data: self.geometry.instance_data.cloned(),
            compact_data: self
                .plan
                .and_then(|plan| plan.compact_data.as_ref())
                .map(|data| data.buffer.clone()),
            compact_view: output.compact_view,
            light_ambient: output.light_ambient,
            no_sections: output.no_sections,
            depth_format: output.depth_format(),
            indirect,
            zero_data: self.geometry.zero_data.clone(),
            globals: globals.clone(),
            environment: environment.clone(),
            instances: self.geometry.instances.clone(),
            format: output.format(),
            samples: output.samples(),
            reverse_depth: output.reverse_depth,
            reverse_winding: output.reverse_winding,
            encode_srgb: output.encode_srgb,
            directional_lights: output.global_directional_count,
            projection: output.compact_projection,
            selection_highlight: output.selection_highlight,
        })
    }

    pub(super) fn transparent_bundle_key(
        &self,
        bindings: MeshBundleBindings,
        output: ColorOutput<'_>,
        camera: &SceneCamera,
        reflections: ColorEnvironments<'_>,
    ) -> Option<TransparentBundleKey> {
        let draws = self
            .transparent_batches(output, camera, reflections)
            .map(|batch| {
                if !bundle_mesh_compatible(&batch.mesh) {
                    return None;
                }
                // A changed morph or skin uses a different bind group and must be recorded again.
                let deformation = self
                    .geometry
                    .deformation_for(batch.instances.start, output.raster)
                    .map(|deformation| (deformation.mode, deformation.group.clone()));
                Some((batch, deformation))
            })
            .collect::<Option<Vec<_>>>()?;
        (!draws.is_empty()).then_some(TransparentBundleKey { bindings, draws })
    }

    #[cfg(target_os = "macos")]
    pub(super) fn visit_compact_pipeline_keys(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        meshes: &mut MeshCache,
        (opaque, transparent): (&OpaqueBundleKey, Option<&TransparentBundleKey>),
        (opaque_output, transparent_output): (ColorOutput<'_>, ColorOutput<'_>),
        visit: &mut dyn FnMut(pipeline::CompactPipelineKey),
    ) {
        let mut add = |mesh: &MeshBuffer,
                       part: &GpuPart,
                       mode: Deformation,
                       output: ColorOutput<'_>| {
            if !part.visible || part.vertices.is_empty() || part.material.program(false).is_some() {
                return;
            }
            let surface = mesh_color_surface(mesh, part.surface, mode, output);
            if let Some(key) = pipeline::CompactPipelineKey::new(surface, output, mode) {
                visit(key);
            }
        };
        if opaque_output.draws_geometry() {
            for draw in &opaque.draws {
                let mesh = meshes.get_for_raster(device, queue, &draw.mesh, opaque_output.raster);
                let output = ColorOutput {
                    reverse_winding: opaque_output.reverse_winding ^ draw.reflected,
                    compact_projection: draw.compact_projection,
                    ..opaque_output
                };
                for part in &mesh.parts {
                    if !part.surface.blend && !part.surface.transmission {
                        add(mesh, part, Deformation::Rigid, output);
                    }
                }
            }
        }
        if let Some(transparent) = transparent {
            for (draw, _) in &transparent.draws {
                let mesh =
                    meshes.get_for_raster(device, queue, &draw.mesh, transparent_output.raster);
                let mode = self
                    .geometry
                    .deformation_for(draw.instances.start, transparent_output.raster)
                    .map_or(Deformation::Rigid, |binding| binding.mode);
                let output = ColorOutput {
                    reverse_winding: transparent_output.reverse_winding ^ draw.reflected,
                    ..transparent_output
                };
                add(mesh, &mesh.parts[draw.part], mode, output);
            }
        }
    }

    pub(super) fn opaque_bundle_key(
        &self,
        (meshes, device, queue): (&mut MeshCache, &wgpu::Device, &wgpu::Queue),
        bindings: MeshBundleBindings,
        output: ColorOutput<'_>,
        view: Option<orthographic_indices::View>,
    ) -> Option<OpaqueBundleKey> {
        let mut draws = Vec::new();
        if self
            .plan
            .and_then(|p| p.indirect.as_ref())
            .is_some_and(|i| !i.lod_meshes.is_empty() || !i.part_rows.is_empty())
        {
            return None;
        }
        if output.compact_view
            && instances::batch_materials()
            && self.plan.is_some_and(|p| {
                p.indirect.as_ref().is_some_and(|i| i.palette)
                    && p.draws.iter().any(|d| {
                        d.compacted && self.objects[d.source as usize].mesh.parts().len() > 1
                    })
            })
        {
            return None;
        }
        let view = view.filter(|_| self.plan.is_none());
        for (ordinal, draw) in self.set.color_draws(self.plan, self.visibility).enumerate() {
            let object = &self.objects[draw.source as usize];
            if !object.mesh.has_opaque_parts() {
                continue;
            }
            let deformation = self.geometry.deformation_for(draw.source, output.raster);
            let shared_skin = draw.shared_skin
                && draw.compacted
                && self.plan.is_some_and(|p| p.indirect.is_none())
                && deformation.is_some_and(|binding| binding.mode == Deformation::Skin);
            if !bundle_mesh_compatible(&object.mesh)
                || deformation.is_some_and(|binding| binding.wide.is_some())
                || (deformation.is_some()
                    && (view.is_some() || (draw.instances.len() != 1 && !shared_skin)))
            {
                return None;
            }
            let reflected = object.is_reflected();
            let filtered = view.and_then(|view| {
                let range = draw.instances.start as usize..draw.instances.end as usize;
                if range.len() < orthographic_indices::MIN_INSTANCES
                    || !matches!(object.mesh, Mesh3D::Imported(_))
                {
                    return None;
                }
                let mesh = meshes.get(device, queue, &object.mesh);
                let (indices, uploaded, model_basis) = mesh.orthographic_indices.select(
                    device,
                    view,
                    (&object.mesh, &mesh.parts, &self.objects[range]),
                    output.reverse_winding ^ reflected,
                )?;
                meshes.transfers.index_bytes += uploaded;
                // A fully visible GPU batch can now take the direct path.
                // Keep its original shader math; only its index list changes.
                let projection = if self.set.supports_gpu_frustum() {
                    output.compact_projection
                } else if !reflected && model_basis {
                    CompactProjection::OrthographicModelBasis
                } else {
                    CompactProjection::Orthographic
                };
                Some((indices, projection))
            });
            let (indices, compact_projection) = match filtered {
                Some((indices, projection)) => (Some(indices), projection),
                None => (None, output.compact_projection),
            };
            let indirect_offset =
                if draw.compacted && self.plan.is_some_and(|p| p.indirect.is_some()) {
                    Some(*self.plan?.indirect.as_ref()?.starts.get(ordinal)?)
                } else {
                    None
                };
            draws.push(OpaqueBundleDraw {
                ordinal,
                compacted: draw.compacted,
                deformation: deformation.map(|d| (d.mode, d.group.clone())),
                packet: self
                    .triangles
                    .and_then(|packets| packets.get(&draw.source))
                    .map(|p| (p.args.clone(), p.elements.clone())),
                indirect_offset,
                source: draw.source,
                mesh: object.mesh.clone(),
                instances: draw.instances,
                reflected,
                indices,
                compact_projection,
                allow_flat_lighting: view.is_some(),
            });
        }
        if draws.is_empty() {
            return None;
        }
        Some(OpaqueBundleKey {
            region: self.region,
            bindings,
            draws,
            transparent: None,
        })
    }
}
