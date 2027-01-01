//! Record color and depth captures and publish exported textures.

use super::*;

pub(super) fn capture_store(discard: bool) -> wgpu::StoreOp {
    if discard {
        wgpu::StoreOp::Discard
    } else {
        wgpu::StoreOp::Store
    }
}

pub(super) fn record_capture_depth_discard(
    stats: &mut SceneDrawStats,
    stencil: Option<&StencilPass>,
) {
    stats.scene_capture_depth_discards += 1;
    stats.scene_capture_stencil_discards += u64::from(stencil.is_some_and(|pass| !pass.read_only));
}

impl SceneRenderer {
    pub(super) fn draw_color_captures(
        &mut self,
        node: &Node,
        context: CaptureContext<'_>,
        cubes: Option<&[ProbeCube]>,
        stages: Vec<CaptureStage>,
        views: &mut CaptureViews,
    ) -> bool {
        if stages.is_empty() {
            return false;
        }
        let animate_effects = node.boolean("scene-effect-animate", false);
        let mut animated = false;
        let CaptureContext {
            synchronize_clock,
            device,
            queue,
            encoder,
            owner,
            paint,
            panels,
        } = context;
        let model_items = if self.item_textures.is_empty() {
            BTreeSet::new()
        } else {
            item_textures::model_item_sources(node).collect()
        };
        let particle_instances = item_textures::has_particle_instances(node);
        let static_probes = cubes.is_none();
        let cubes = cubes.unwrap_or_default();
        let cubes_stamp = cube_revisions(cubes);
        let definitions = match node.properties.get("scene-captures") {
            Some(xrack_runtime::PropertyRef::SceneCaptures(definitions)) => Some(definitions),
            _ => None,
        };
        // A feed can export colors, stencil and sampled depth through
        // separate stages. Keep their hardware depth precision consistent.
        let stencil_captures: BTreeSet<_> = stages
            .iter()
            .flat_map(|stage| stage.outputs.iter())
            .filter(|read| read.attachment == CaptureAttachment::Stencil)
            .map(|read| read.name.clone())
            .collect();
        for stage in stages {
            let target = stage.target;
            let items = &self.item_textures;
            let extensions = extensions::ViewExtensions::for_names(&stage.extensions);
            let inputs = stage.inputs(views, items, extensions.capture_reads());
            let direct_effect_input = extensions.is_empty()
                && !target.retention.enabled()
                && !target.skybox
                && stage.effects.is_some()
                && target.renderables == CaptureRenderables::None
                && stage.subpasses.is_empty()
                && target.background == Color(0)
                && !stage.has_geometry()
                && stage.composition.stencil.is_none()
                && target.pipeline_state.stencil.is_none()
                && stage.attachments() & (1 << CaptureAttachment::Stencil.index()) == 0;
            let scene = if direct_effect_input {
                Node::new("SceneView3D", None)
            } else if target.geometry {
                if !stage.draws_materials() {
                    Node::new("SceneView3D", None)
                } else {
                    geometry_scene(node)
                }
            } else {
                capture_scene(node, target, static_probes)
            };
            let Some(primary) = stage.outputs.first() else {
                continue;
            };
            let attachments = stage.attachments();
            let has_color = attachments & (1 << CaptureAttachment::Color.index()) != 0;
            let panel_filters: Vec<_> = stage
                .renderable_stages()
                .filter(|_| !panels.is_empty())
                .map(|draw| {
                    let mask = draw.camera.layer_mask();
                    let enabled = has_color
                        && draw.renderables.includes_item_2d()
                        && draw.pipeline_state.color_write_mask != 0;
                    let filter = match node.properties.get("model") {
                        Some(xrack_runtime::PropertyRef::SceneObjects(model)) if enabled => {
                            Some(model.spatial_item_filter(&draw.camera, Some(draw.models)))
                        }
                        _ => None,
                    };
                    move |panel: &spatial_capture::Panel| {
                        enabled
                            && panel.layers & mask != 0
                            && filter
                                .as_ref()
                                .is_none_or(|filter| filter(&panel.name, &panel.source_name))
                    }
                })
                .collect();
            let panel_stamps = panels
                .iter()
                .filter(|panel| panel_filters.iter().any(|filter| filter(panel)))
                .map(|panel| panel.stamp.clone())
                .collect();
            let color_format = if !has_color {
                HDR_FORMAT
            } else {
                target.color_format
            };
            let capture_owner = effect_history::Owner {
                capture: Some(primary.name.as_ref()),
                ..owner
            };
            let history = stage.has_effect_history();
            let clocked = stage.has_effect_clock();
            let advance_effect = (history || clocked) && animate_effects;
            let advance_extension = self.extension_redraws.requested(capture_owner);
            let stencil_input = stage
                .composition
                .stencil
                .as_ref()
                .and_then(|read| inputs.get(read));
            let published_stencil = stage
                .outputs
                .iter()
                .any(|read| stencil_captures.contains(&read.name));
            let uses_stencil = published_stencil
                || stencil_input.is_some()
                || target.pipeline_state.stencil.is_some()
                || stage
                    .subpasses
                    .iter()
                    .any(|stage| stage.pipeline_state.stencil.is_some());
            let depth_format = target.hardware_depth_format(uses_stencil);
            let uses_stencil = depth_format.has_stencil_aspect();
            let samples = if !extensions.is_empty()
                || published_stencil && target.retention.depth_stencil
                || (published_stencil || stencil_input.is_some() || target.sampled_depth)
                    && !self.per_sample_shading
            {
                multisampling::SampleCount::Single
            } else if target.sampled_depth {
                color_capture::geometry_samples(
                    &device.limits(),
                    &self.sample_support,
                    depth_format,
                    target,
                    attachments,
                )
            } else if !stage.has_geometry() {
                self.sample_support.select_capture(
                    target.requested_samples,
                    color_format,
                    depth_format,
                    node.boolean("order-independent-transparency", false)
                        && stage
                            .renderable_stages()
                            .any(|draw| draw.renderables.includes(true)),
                )
            } else {
                multisampling::SampleCount::Single
            };
            let work = self.color_captures.prepare(
                (device, encoder),
                owner,
                primary.name.as_ref(),
                CaptureInput {
                    camera: target.raster_camera(),
                    scene: scene.clone(),
                    size: target.size,
                    color_format,
                    mipmaps: target.mipmaps,
                    material_data_formats: std::array::from_fn(|index| {
                        if attachments & (1 << MATERIAL_DATA_ATTACHMENTS[index].index()) != 0 {
                            target.material_data_formats[index]
                        } else {
                            HDR_FORMAT
                        }
                    }),
                    cubes: if target.geometry || direct_effect_input {
                        Vec::new()
                    } else {
                        cubes_stamp.clone()
                    },
                    dependencies: inputs
                        .iter()
                        .map(|(read, capture)| {
                            (read.clone(), capture.revision, capture.output_name.clone())
                        })
                        .collect(),
                    attachments,
                    sampled_depth: target.sampled_depth,
                    composition: stage.composition.clone(),
                    subpasses: stage.subpasses.clone(),
                    shader_constants: stage.shader_constants.clone(),
                    models: stage.models.clone(),
                    attachment_blends: stage.attachment_blends.clone(),
                    renderables: target.renderables,
                    override_material: stage.override_material.clone(),
                    items: stage.item_versions(items, &model_items, particle_instances),
                    augments: stage.augments.clone(),
                    effects: stage.effects.clone(),
                    effect_revision: (history || clocked).then_some(owner.revision),
                    panels: panel_stamps,
                    extension_versions: extensions.versions(),
                    extension_revision: stage.extension_revision,
                    pipeline_state: target.pipeline_state,
                    region: target.region,
                    depth_clear: target.depth_clear,
                    stencil_clear: target.stencil_clear,
                    retention: target.retention,
                    depth_format,
                    samples,
                },
                advance_effect || advance_extension || synchronize_clock && clocked,
            );
            if attachments & (1 << CaptureAttachment::Color.index()) != 0
                && (history || work.render)
            {
                self.postprocess
                    .effects
                    .history
                    .visit(capture_owner, history);
            }
            if has_color && clocked {
                self.postprocess.effects.clocks.visit(capture_owner);
            }
            animated |= advance_effect;
            self.stats.scene_capture_bytes_allocated += work.allocated_bytes;
            if work.render {
                let output_view = if target.geometry {
                    let Some(primary) = &work.views[primary.attachment.index()] else {
                        continue;
                    };
                    primary.render_view().clone()
                } else {
                    work.views[CaptureAttachment::Color.index()]
                        .as_ref()
                        .map_or_else(
                            || self.stencil_buffers.color(device, target.size),
                            |target| target.render_view().clone(),
                        )
                };
                let stencil_output = work.views[CaptureAttachment::Stencil.index()].as_ref();
                let stencil = uses_stencil.then(|| {
                    let (pass, copied) = self.stencil_buffers.prepare(
                        (device, encoder),
                        (target.size, samples.get()),
                        stencil_output
                            .map(|output| &output.view)
                            .or(work.retained_depth.as_ref()),
                        stencil_input.map(|input| &input.view),
                        (
                            target.stencil_clear,
                            target.pipeline_state,
                            work.loads.depth_stencil,
                        ),
                        !stage.subpasses.is_empty()
                            || stencil_input.is_some_and(|source| source.retains_hardware_depth),
                    );
                    self.stats.scene_capture_stencil_copies +=
                        u64::from(copied != StencilCopy::None);
                    self.stats.scene_capture_stencil_gpu_copies +=
                        u64::from(copied == StencilCopy::Gpu);
                    self.stats.scene_capture_stencil_reuses += u64::from(pass.read_only);
                    pass
                });
                let mut path = owner.path.to_vec();
                path.extend([usize::MAX, work.slot]);
                let depth_output = work.views[CaptureAttachment::Depth.index()].as_ref();
                let sampled = target.sampled_depth && samples.multisampled();
                let sampled_mask = if sampled {
                    color_capture::sampled_geometry_mask(attachments)
                } else {
                    0
                };
                let geometry_samples = std::array::from_fn(|index| {
                    (sampled_mask & (1 << index) != 0).then(|| {
                        let attachment = CaptureAttachment::ALL[index];
                        work.retained_geometry_samples[index]
                            .clone()
                            .unwrap_or_else(|| {
                                Attachment::get(
                                    &mut self.capture_msaa_geometry[index],
                                    device,
                                    target.size,
                                    color_capture::geometry_format(
                                        attachment,
                                        target.material_data_formats,
                                    ),
                                    samples.get(),
                                    true,
                                )
                                .clone()
                            })
                    })
                });
                let geometry_view = |attachment: CaptureAttachment| {
                    let index = attachment.index();
                    geometry_samples[index]
                        .as_ref()
                        .or_else(|| work.views[index].as_ref().map(|capture| &capture.view))
                };
                let geometry = stage.has_geometry().then(|| NamedGeometry {
                    views: NAMED_GEOMETRY_ATTACHMENTS.map(geometry_view),
                    data: MATERIAL_DATA_ATTACHMENTS.map(geometry_view),
                    mask: attachments | sampled_mask,
                    combined: !target.geometry,
                    sampled,
                });
                let need_input_draw = !direct_effect_input;
                let target_view = if let Some(retained) = work.retained_effect_input {
                    retained
                } else if need_input_draw && stage.effects.is_some() {
                    Attachment::get(
                        &mut self.capture_effect_input,
                        device,
                        target.size,
                        output_view.texture().format(),
                        1,
                        true,
                    )
                    .clone()
                } else {
                    output_view.clone()
                };
                if need_input_draw {
                    if has_color {
                        self.stats.last_capture_sample_count = samples.get();
                        self.stats.scene_capture_msaa_passes += u64::from(samples.multisampled());
                    }
                    let msaa_color = ((has_color || geometry.is_none()) && samples.multisampled())
                        .then(|| {
                            Attachment::get(
                                &mut self.capture_msaa_color,
                                device,
                                target.size,
                                color_format,
                                samples.get(),
                                true,
                            )
                            .clone()
                        });
                    let reload_samples = std::cell::Cell::new(work.loads.color);
                    let redraw = std::cell::Cell::new(false);
                    let discard_after = if target.discard_depth_stencil
                        && !target.retention.depth_stencil
                        && stencil_output.is_none()
                        && stencil.as_ref().is_none_or(|pass| !pass.read_only)
                        && extensions.is_empty()
                    {
                        Some(stage.subpasses.len())
                    } else {
                        None
                    };
                    let shared_depth = (target.retention.depth_stencil
                        || !stage.subpasses.is_empty())
                    .then(|| {
                        stencil
                            .as_ref()
                            .map(|stencil| stencil.view.clone())
                            .or(work.retained_depth)
                            .unwrap_or_else(|| {
                                Attachment::get(
                                    &mut self.capture_stage_depth,
                                    device,
                                    target.size,
                                    depth_format,
                                    samples.get(),
                                    true,
                                )
                                .clone()
                            })
                    });
                    for (index, draw) in stage.renderable_stages().enumerate() {
                        let first = index == 0;
                        // Clear all outputs in the first pass. A later color
                        // stage can test shared depth without writing geometry.
                        let draw_geometry = geometry.filter(|named| {
                            !named.combined
                                || first
                                || (draw.renderables != CaptureRenderables::Skybox
                                    && draw.pipeline_state.depth_write != Some(false))
                        });
                        let stage_panels =
                            panel_filters.get(index).map_or_else(Vec::new, |select| {
                                panels.iter().filter(|panel| select(panel)).collect()
                            });
                        let shared = shared_depth.as_ref().map(|depth| SharedCaptureStage {
                            depth,
                            load: !first,
                        });
                        let stencil = stencil
                            .as_ref()
                            .map(|stencil| stencil.with_reference(draw.pipeline_state));
                        self.draw_target(
                            &scene,
                            GpuPaintContext {
                                paint,
                                device,
                                encoder: &mut *encoder,
                                target: &target_view,
                                size: target.size,
                                format: target_view.texture().format(),
                            },
                            queue,
                            &path,
                            Some(draw.camera),
                            DrawTarget {
                                cubes,
                                captures: &inputs,
                                panels: &stage_panels,
                                output: Destination::ColorCapture(&target::ColorCapture {
                                    geometry: draw_geometry,
                                    renderables: draw.renderables,
                                    models: draw.models,
                                    override_material: draw.material,
                                    augment: draw.augment,
                                    shader_constants: draw.shader_constants,
                                    pipeline_state: draw.pipeline_state,
                                    region: target.region,
                                    depth_clear: target.depth_clear,
                                    depth_format,
                                    stencil: stencil.as_ref(),
                                    composite: first
                                        .then(|| {
                                            CompositeInput::from_reads(
                                                &stage.composition,
                                                target.raster_camera(),
                                                &inputs,
                                            )
                                        })
                                        .flatten(),
                                    extension: (first && !extensions.is_empty()).then_some(
                                        CaptureExtension {
                                            extensions: &extensions,
                                            owner: capture_owner,
                                            revision: stage.extension_revision,
                                            redraw: &redraw,
                                        },
                                    ),
                                    shared,
                                    samples,
                                    multisample: msaa_color.as_ref().map(|color| {
                                        CaptureMultisample {
                                            color,
                                            samples,
                                            reload: &reload_samples,
                                            keep_samples: index < stage.subpasses.len(),
                                        }
                                    }),
                                    loads: work.loads,
                                    discard_depth_stencil: discard_after == Some(index),
                                    attachment_blends: draw_geometry
                                        .is_some()
                                        .then_some(draw.attachment_blends)
                                        .filter(|blends| !blends.is_empty()),
                                }),
                            },
                        );
                        if !first {
                            self.stats.scene_capture_subpasses += 1;
                        }
                    }
                    if redraw.get() {
                        self.extension_redraws.request(capture_owner, node);
                    }
                }
                if depth_output.is_some() {
                    self.stats.last_capture_depth_sample_count = samples.get();
                    self.stats.scene_capture_depth_resolves += u64::from(sampled);
                }
                if sampled {
                    self.capture_geometry_resolve.record(
                        device,
                        encoder,
                        &geometry_samples,
                        &work.views,
                        target.camera.reverse_depth(),
                    );
                }
                if let Some(effects) = &stage.effects {
                    let source = if need_input_draw {
                        &target_view
                    } else if let Some(input) = stage
                        .composition
                        .color
                        .as_ref()
                        .and_then(|read| inputs.get(read))
                    {
                        &input.view
                    } else {
                        self.postprocess.transparent_source(device)
                    }
                    .clone();
                    let (work, resolved) = self.postprocess.capture_effects(
                        &mut GpuPaintContext {
                            paint,
                            device,
                            encoder: &mut *encoder,
                            target: &output_view,
                            size: target.size,
                            format: output_view.texture().format(),
                        },
                        &source,
                        target.raster_camera(),
                        effects,
                        capture_owner,
                        (queue, &self.item_textures, Some(&inputs)),
                    );
                    self.stats.scene_capture_effect_passes += work.passes;
                    self.stats.scene_capture_effect_resolves += u64::from(resolved);
                    self.stats.custom_effect_passes += work.passes;
                    self.stats.custom_effect_pipelines += work.pipelines;
                    self.stats.custom_effect_pixels += work.pixels;
                    self.stats.custom_effect_target_allocations += work.allocations;
                    self.stats.custom_effect_history_allocations += work.history_allocations;
                    self.stats.custom_effect_bytes_allocated += work.allocated_bytes;
                }
                if let Some(levels) = work.views[CaptureAttachment::Color.index()]
                    .as_ref()
                    .and_then(|color| color.mip_views.as_deref())
                {
                    self.postprocess.area_filter(device).resolve_mips(
                        device,
                        encoder,
                        levels,
                        target.size,
                        color_format,
                    );
                    self.stats.scene_capture_mip_passes += (levels.len() - 1) as u64;
                }
                self.stats.scene_capture_passes += 1;
                self.stats.scene_capture_mrt_passes +=
                    u64::from(!target.geometry && geometry.is_some());
            }
            let outputs = work.views.iter().flatten().count();
            self.stats.scene_capture_reuses +=
                (stage.outputs.len() - outputs * usize::from(work.render)) as u64;
            drop(panel_filters);
            for output in stage.outputs {
                if let Some(view) = &work.views[output.attachment.index()] {
                    let mut view = view.clone();
                    view.output_name = definitions
                        .and_then(|definitions| definitions.get(output.name.as_ref()))
                        .and_then(|capture| capture.output_name(output.attachment))
                        .cloned();
                    views.insert(output, view);
                }
            }
        }
        self.animated_effects |= animated;
        animated
    }

    pub(crate) fn prepare_capture_exports(
        &mut self,
        node: &Node,
        (device, queue, encoder): (&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder),
        (owner, size, camera, paint): (
            effect_history::Owner<'_>,
            [u32; 2],
            Option<SceneCamera>,
            crate::PaintContext<'_>,
        ),
        reflections: &mut ReflectionFrame,
        (additional, panels): (&BTreeSet<CaptureRead>, &[spatial_capture::Panel]),
    ) -> CaptureViews {
        let captures = &mut reflections.captures;
        let mut plan = captures.plan.take().unwrap_or_else(|| {
            CapturePlan::for_view(
                node,
                (
                    device,
                    self.postprocess.effects.formats,
                    &self.item_textures,
                ),
                (size, [paint.bounds.width, paint.bounds.height]),
                camera,
                additional,
                (&self.sample_support, self.per_sample_shading),
            )
        });
        let stages = plan.take_dependencies(additional);
        captures.record_extensions(&stages);
        captures.animated_effects |= self.draw_color_captures(
            node,
            CaptureContext {
                synchronize_clock: false,
                device,
                queue,
                encoder,
                owner,
                paint,
                panels,
            },
            (!node.scene_internal_passes_disabled() || !reflections.cubes.is_empty())
                .then_some(reflections.cubes.as_slice()),
            stages,
            &mut captures.ready,
        );
        captures.plan = Some(plan);
        additional
            .iter()
            .filter_map(|read| Some((read.clone(), captures.ready.get(read)?.clone())))
            .collect()
    }
}

pub(super) fn attachment_usage(readable: bool) -> wgpu::TextureUsages {
    wgpu::TextureUsages::RENDER_ATTACHMENT
        | if readable {
            wgpu::TextureUsages::TEXTURE_BINDING
        } else {
            wgpu::TextureUsages::TRANSIENT_ATTACHMENT
        }
}

pub(super) fn attachment_view(
    device: &wgpu::Device,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
    sample_count: u32,
    usage: wgpu::TextureUsages,
    label: &str,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}
