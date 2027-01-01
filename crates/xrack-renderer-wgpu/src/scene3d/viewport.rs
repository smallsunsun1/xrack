//! Prepare a viewport and select the inline or offscreen draw path.

use super::*;

impl NamedGeometry<'_> {
    pub(super) fn output(self) -> GeometryOutput {
        let data = self
            .data
            .map(|view| view.map(|view| view.texture().format()));
        if self.combined {
            GeometryOutput::Combined(self.mask, data)
        } else if self.sampled {
            GeometryOutput::Sampled(self.mask, data)
        } else if data.iter().any(Option::is_some) {
            GeometryOutput::Data(data)
        } else {
            GeometryOutput::Named(self.mask)
        }
    }

    pub(super) fn begin<'a>(
        self,
        encoder: &'a mut wgpu::CommandEncoder,
        depth: Option<&wgpu::TextureView>,
        (depth_clear, shared, history, sample_depth, discard): (
            f32,
            Option<SharedCaptureStage<'_>>,
            CaptureLoads,
            bool,
            bool,
        ),
        stencil: Option<&StencilPass>,
        color: Option<(
            &wgpu::TextureView,
            wgpu::Color,
            Option<CaptureMultisample<'_>>,
        )>,
    ) -> RecordedRenderPass<'a> {
        let continuing = shared.is_some_and(|stage| stage.load);
        let load_color = continuing || history.color;
        let load_depth = continuing || history.depth_stencil;
        let load_geometry = load_color || self.sampled && history.depth_stencil;
        fn color_attachment(
            view: &wgpu::TextureView,
            color: wgpu::Color,
            load: bool,
        ) -> wgpu::RenderPassColorAttachment<'_> {
            wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if load {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(color)
                    },
                    store: wgpu::StoreOp::Store,
                },
            }
        }
        let [normal, base, emissive, captured_depth] = std::array::from_fn(|index| {
            let is_depth = NAMED_GEOMETRY_ATTACHMENTS[index] == CaptureAttachment::Depth;
            let color = if is_depth {
                wgpu::Color {
                    r: encode_capture_depth_clear(depth_clear),
                    ..wgpu::Color::TRANSPARENT
                }
            } else {
                wgpu::Color::TRANSPARENT
            };
            self.views[index].map(|view| {
                color_attachment(
                    view,
                    color,
                    if is_depth { load_depth } else { load_geometry },
                )
            })
        });
        let [data0, data1, data2] = self.data.map(|view| {
            view.map(|view| color_attachment(view, wgpu::Color::TRANSPARENT, load_geometry))
        });
        let targets = [
            normal,
            base,
            emissive,
            captured_depth,
            color.map(|(view, value, msaa)| {
                let mut attachment = color_attachment(
                    msaa.map_or(view, |capture| capture.color),
                    value,
                    load_color,
                );
                attachment.resolve_target = msaa.map(|_| view);
                attachment
            }),
            data0,
            data1,
            data2,
        ];
        crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some(if self.combined {
                    "XRack named scene color and geometry"
                } else {
                    "XRack named scene geometry"
                }),
                color_attachments: {
                    let data_start = NAMED_GEOMETRY_ATTACHMENTS.len() + 1;
                    let data_len = self
                        .data
                        .iter()
                        .rposition(Option::is_some)
                        .map_or(0, |index| index + 1);
                    if self.combined || self.sampled && data_len != 0 {
                        &targets[..data_start + data_len]
                    } else if data_len != 0 {
                        &targets[data_start..data_start + data_len]
                    } else {
                        &targets[..NAMED_GEOMETRY_ATTACHMENTS.len()]
                    }
                },
                depth_stencil_attachment: depth.map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: if load_depth {
                                wgpu::LoadOp::Load
                            } else {
                                wgpu::LoadOp::Clear(depth_clear)
                            },
                            store: capture_store(discard || shared.is_none() && !sample_depth),
                        }),
                        stencil_ops: stencil.and_then(|pass| {
                            pass.operations_with_store(!continuing, capture_store(discard))
                        }),
                    }
                }),
                ..Default::default()
            },
        )
    }
}

impl PreparedCaptures {
    pub(super) fn record_extensions(&mut self, stages: &[CaptureStage]) {
        self.early_extensions.extend(
            stages
                .iter()
                .filter(|stage| stage.feeds_viewport && !stage.extensions.is_empty())
                .filter_map(|stage| {
                    Some((
                        stage.outputs.first()?.name.clone(),
                        stage.extensions.clone(),
                    ))
                }),
        );
    }

    pub(crate) fn extension_inputs(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.early_extensions
            .iter()
            .map(|(capture, names)| (capture.as_ref(), names.as_ref()))
            .chain(self.plan.iter().flat_map(|plan| {
                plan.stages
                    .iter()
                    .filter(|stage| stage.feeds_viewport && !stage.extensions.is_empty())
                    .filter_map(|stage| {
                        Some((
                            stage.outputs.first()?.name.as_ref(),
                            stage.extensions.as_ref(),
                        ))
                    })
            }))
    }
}

pub(crate) fn has_capture_feedback(node: &Node) -> bool {
    matches!(node.properties.get("scene-captures"), Some(xrack_runtime::PropertyRef::SceneCaptures(captures))
        if captures.values().filter_map(|capture| capture.effects.as_ref())
            .any(|effects| !effects.history_writers().is_empty() || effects.uses_effect_clock()))
}

pub(crate) fn contains_animated_effects(node: &Node) -> bool {
    node.contains_scene_feature(xrack_runtime::SceneFeature::SceneViewport)
        && (node.boolean("scene-effect-animate", false)
            && (has_effect_history(node) || has_effect_clock(node) || has_capture_feedback(node))
            || node.int("path-accumulation-frames").is_some_and(|n| n > 1)
            || node.children.iter().any(contains_animated_effects))
}

pub(crate) fn has_scene_reflections(node: &Node) -> bool {
    matches!(node.properties.get("reflection-probes"), Some(xrack_runtime::PropertyRef::SceneReflections(probes))
        if probes.iter().any(|probe| matches!(probe.source, ReflectionSource::Scene(_))))
        || matches!(node.properties.get("model"), Some(xrack_runtime::PropertyRef::SceneObjects(model))
            if model.has_spatial_live_reflections())
}

impl SceneRenderer {
    pub(crate) fn prepare_program_sky(
        &mut self,
        node: &Node,
        (device, queue, encoder): (&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder),
        owner: effect_history::Owner<'_>,
    ) -> (Option<Node>, bool) {
        let scene = self.scene.get_or_insert_with(|| {
            SceneGpu::new(
                device,
                queue,
                &self.item_textures,
                (
                    self.postprocess.effects.images.clone(),
                    self.postprocess.effects.projections.clone(),
                    self.native_anisotropy,
                ),
                (self.compute_instances, self.storage_geometry),
            )
        });
        scene
            .environment
            .prepare_program((device, queue, encoder), node, owner)
    }

    pub(crate) fn keep_view_capture_history(
        &mut self,
        owner: effect_history::Owner<'_>,
        node: &Node,
    ) {
        if let Some(xrack_runtime::PropertyRef::SceneCaptures(captures)) =
            node.properties.get("scene-captures")
        {
            self.color_captures.keep_effect_history(
                owner,
                captures,
                &mut self.postprocess.effects.history,
            );
        }
    }

    fn viewport_capture_plan<'a>(
        &self,
        node: &Node,
        device: &wgpu::Device,
        (size, logical, camera): ([u32; 2], [f32; 2], Option<SceneCamera>),
        captures: &'a mut PreparedCaptures,
    ) -> &'a CapturePlan {
        captures.plan.get_or_insert_with(|| {
            CapturePlan::for_view(
                node,
                (
                    device,
                    self.postprocess.effects.formats,
                    &self.item_textures,
                ),
                (size, logical),
                camera,
                &BTreeSet::new(),
                (&self.sample_support, self.per_sample_shading),
            )
        })
    }

    pub(crate) fn animate_view_captures(
        &self,
        node: &Node,
        device: &wgpu::Device,
        view: ([u32; 2], [f32; 2], Option<SceneCamera>),
        captures: &mut PreparedCaptures,
    ) -> bool {
        captures.animated_effects
            || self
                .viewport_capture_plan(node, device, view, captures)
                .stages
                .iter()
                .any(CaptureStage::has_effect_feedback)
    }

    pub(crate) fn prepare_view_capture_extensions(
        &self,
        node: &Node,
        device: &wgpu::Device,
        view: ([u32; 2], [f32; 2], Option<SceneCamera>),
        captures: &mut PreparedCaptures,
    ) {
        if matches!(node.properties.get("scene-captures"), Some(xrack_runtime::PropertyRef::SceneCaptures(definitions))
            if definitions.values().any(|capture| !capture.render_extensions.is_empty()))
        {
            self.viewport_capture_plan(node, device, view, captures);
        }
    }

    pub(crate) fn draw(
        &mut self,
        node: &Node,
        mut ctx: GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        owner: effect_history::Owner<'_>,
        camera: Option<SceneCamera>,
        (cubes, sample, mut captures): (&[ProbeCube], Option<&AaSample>, PreparedCaptures),
        (retain_display, scissor, panels): (bool, Option<[f64; 4]>, &[spatial_capture::Panel]),
    ) -> (Option<Rc<DisplayFrame>>, bool) {
        let extension_redraw = std::cell::Cell::new(false);
        self.stats.viewport_renders = self.stats.viewport_renders.saturating_add(1);
        let plan = captures.plan.take().unwrap_or_else(|| {
            CapturePlan::for_view(
                node,
                (
                    ctx.device,
                    self.postprocess.effects.formats,
                    &self.item_textures,
                ),
                (ctx.size, [ctx.paint.bounds.width, ctx.paint.bounds.height]),
                camera,
                &BTreeSet::new(),
                (&self.sample_support, self.per_sample_shading),
            )
        });
        self.stats.scene_capture_feedback_edges += plan.feedback_edges;
        let internal_passes = !node.scene_internal_passes_disabled();
        self.draw_color_captures(
            node,
            CaptureContext {
                synchronize_clock: true,
                device: ctx.device,
                queue,
                encoder: &mut *ctx.encoder,
                owner,
                paint: ctx.paint,
                panels,
            },
            (internal_passes || !cubes.is_empty()).then_some(cubes),
            plan.stages,
            &mut captures.ready,
        );
        captures
            .ready
            .extend(
                item_textures::viewport_capture_requests(node).filter_map(|request| {
                    let (read, view) =
                        item_textures::published_capture_request(&self.item_textures, request)?;
                    Some((read, view.clone()))
                }),
            );
        if !internal_passes {
            self.draw_custom_pipeline(node, &mut ctx, queue, owner, camera, &captures.ready);
            return (None, false);
        }
        extensions::visit_capture_inputs(node.strings("render-extensions"), |_, read| {
            if let Some(input) = item_textures::published_capture(&self.item_textures, read) {
                captures.ready.insert(read.clone(), input.clone());
            }
        });
        let viewport_panels: Vec<_> = if spatial_capture::uses_scene_composition(node) {
            let filter = match (node.properties.get("model"), camera) {
                (Some(xrack_runtime::PropertyRef::SceneObjects(model)), Some(camera)) => {
                    Some(model.spatial_item_filter(&camera, viewport_models(node)))
                }
                _ => None,
            };
            panels
                .iter()
                .filter(|panel| {
                    camera.is_some_and(|camera| {
                        panel.layers & camera.layer_mask() != 0
                            && filter
                                .as_ref()
                                .is_none_or(|filter| filter(&panel.name, &panel.source_name))
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let prepared = self.draw_target(
            node,
            GpuPaintContext {
                encoder: &mut *ctx.encoder,
                ..ctx
            },
            queue,
            owner.path,
            camera,
            DrawTarget {
                cubes,
                captures: &captures.ready,
                panels: &viewport_panels,
                output: Destination::Viewport(&target::Viewport {
                    sample,
                    owner,
                    inline: None,
                    retain_display: retain_display
                        && !node.boolean("collision-debug", false)
                        && !node.properties.contains_key("__xr-physics-debug-lines"),
                    scissor,
                    extension_redraw: Some(&extension_redraw),
                }),
            },
        );
        let region = CaptureRegion::scissor(scissor, ctx.size);
        if node.boolean("collision-debug", false)
            && let (Some(camera), Some(xrack_runtime::PropertyRef::SceneObjects(model))) =
                (camera, node.properties.get("model"))
            && let Some(lines) = model.collision_debug_lines(camera.layer_mask())
            && let Some((lines, uploaded)) =
                self.debug_lines
                    .draw(&mut ctx, camera, lines.vertices(), region, true)
        {
            self.stats.collision_debug_draws += 1;
            self.stats.collision_debug_lines += u64::from(lines);
            self.stats.collision_debug_uploads += u64::from(uploaded);
        }
        if let (Some(camera), Some(xrack_runtime::PropertyRef::PhysicsDebugLines(lines))) =
            (camera, node.properties.get("__xr-physics-debug-lines"))
            && let Some((lines, uploaded)) =
                self.debug_lines
                    .draw(&mut ctx, camera, lines.vertices(), region, false)
        {
            self.stats.physics_debug_draws += 1;
            self.stats.physics_debug_lines += u64::from(lines);
            self.stats.physics_debug_uploads += u64::from(uploaded);
        }
        (prepared, extension_redraw.get())
    }

    fn draw_custom_pipeline(
        &mut self,
        node: &Node,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        owner: effect_history::Owner<'_>,
        camera: Option<SceneCamera>,
        captures: &CaptureViews,
    ) {
        self.stats.last_texture_size = ctx.size;
        self.stats.last_raster_size = [0; 2];
        self.stats.last_sample_count = 0;
        let settings = PostSettings::custom(node);
        let source = composite_input::capture_reads(node)
            .color
            .and_then(|read| composite_input::capture_input(&read, captures, &self.item_textures));
        let source = match source {
            Some(capture) => capture.view.clone(),
            None if settings.has_effects() => {
                self.postprocess.transparent_source(ctx.device).clone()
            }
            None => {
                drop(viewport_pass(
                    ctx.encoder,
                    ctx.target,
                    None,
                    None,
                    false,
                    (
                        Some(wgpu::Color::TRANSPARENT),
                        wgpu::LoadOp::Clear(1.0),
                        None,
                    ),
                    false,
                ));
                return;
            }
        };
        self.resolve_postprocessing(
            ctx,
            queue,
            (&source, None),
            (None, None, Some(captures), camera),
            (settings, None, None, Some(owner), false),
        );
    }

    pub(crate) fn draw_inline(
        &mut self,
        node: &Node,
        ctx: GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        owner: effect_history::Owner<'_>,
        camera: SceneCamera,
        (origin, geometry, scissor): ([u32; 2], &Arc<SceneGeometry>, Option<[f64; 4]>),
    ) {
        self.stats.viewport_renders = self.stats.viewport_renders.saturating_add(1);
        self.stats.viewport_inline_renders = self.stats.viewport_inline_renders.saturating_add(1);
        self.draw_target(
            node,
            ctx,
            queue,
            owner.path,
            Some(camera),
            DrawTarget {
                cubes: &[],
                captures: &CaptureViews::default(),
                panels: &[],
                output: Destination::Viewport(&target::Viewport {
                    sample: None,
                    owner,
                    inline: Some(InlineViewport { origin, geometry }),
                    retain_display: false,
                    scissor,
                    extension_redraw: None,
                }),
            },
        );
    }
}

pub(super) fn set_inline_rect(
    pass: &mut RecordedRenderPass<'_>,
    [x, y]: [u32; 2],
    [w, h]: [u32; 2],
) {
    pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
    pass.set_scissor_rect(x, y, w, h);
}

pub(super) fn viewport_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    resolve: Option<&wgpu::TextureView>,
    depth: Option<&wgpu::TextureView>,
    keep_depth: bool,
    (clear, depth_load, stencil_ops): (
        Option<wgpu::Color>,
        wgpu::LoadOp<f32>,
        Option<wgpu::Operations<u32>>,
    ),
    keep_multisampled: bool,
) -> RecordedRenderPass<'a> {
    crate::viewport_gpu_timing::render_pass(
        encoder,
        &wgpu::RenderPassDescriptor {
            label: Some("XRack 3D viewport"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations {
                    load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                    store: if resolve.is_some() && !keep_multisampled {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })],
            depth_stencil_attachment: depth.map(|depth| wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: depth_load,
                    store: if keep_depth {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                }),
                stencil_ops,
            }),
            ..Default::default()
        },
    )
}

pub(crate) fn is_opaque_viewport(node: &Node) -> bool {
    background(node).0 as u8 == 255
        && composite_input::viewport_sources(node).next().is_none()
        && extensions::preserves_background(node.strings("render-extensions"))
        && custom_effect::EffectList::from_node(node).is_empty()
}

pub(crate) fn background(node: &Node) -> Color {
    if node.scene_internal_passes_disabled() {
        Color(0)
    } else {
        node.color("scene-background").unwrap_or(Color(0x202a38ff))
    }
}

pub(super) fn linear_rgb(color: Color) -> [f64; 3] {
    let [r, g, b, _] = color.0.to_be_bytes();
    [r, g, b].map(|channel| {
        let encoded = f64::from(channel) / 255.0;
        if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    })
}

pub(super) fn gpu_blend_constant(color: Color) -> wgpu::Color {
    let [r, g, b] = linear_rgb(color);
    let a = f64::from(color.0 as u8) / 255.0;
    wgpu::Color { r, g, b, a }
}
