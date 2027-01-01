//! Upload frame data and translate canvas commands into pass operations.

use super::*;

impl FrameEncoder<'_> {
    /// Counts a render pass about to begin on the encoder, which must hold
    /// no open pass; with slicing on, an encoder that already holds the
    /// configured passes is submitted first.
    pub(super) fn begin_pass(&mut self) {
        if let Some(slicing) = self.slicing {
            if self.passes >= slicing.passes.max(1) {
                self.submit_slice();
            }
        }
        self.passes += 1;
    }

    fn submit_slice(&mut self) {
        let encoder = std::mem::replace(
            &mut self.encoder,
            self.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default()),
        );
        self.write_uniforms();
        // The first slice copies the image uploads staged while slicing was
        // off from the belt; its chunks come back once the slice has run.
        self.staging_belt.finish_and_recall_on_submit(&encoder);
        crate::renderer::graph::Submission::one(
            &self.queue,
            crate::renderer::graph::Stage::Canvas,
            Some(encoder.finish()),
        );
        self.slices.push(self.passes);
        self.passes = 0;
    }

    /// Stages one uniform slot.
    pub(super) fn stage_uniforms(&mut self, uniforms: &[u8]) {
        let stride = self.uniform_stride as usize;
        match &mut self.uniforms {
            FrameUniforms::Resident => (),
            FrameUniforms::Mapped { slots, bytes } => {
                let start = *bytes;
                *bytes += stride;
                debug_assert!(
                    *bytes <= slots.len(),
                    "a command recorded more than UNIFORM_SLOTS_PER_COMMAND uniform slots"
                );
                slots
                    .slice(start..start + uniforms.len())
                    .copy_from_slice(uniforms);
            }
            FrameUniforms::Staged { staging, .. } => {
                let end = staging.len() + stride;
                staging.extend_from_slice(uniforms);
                staging.resize(end, 0);
                debug_assert!(
                    staging.len() as u64 <= self.uniform_buffer.size(),
                    "a command recorded more than UNIFORM_SLOTS_PER_COMMAND uniform slots"
                );
            }
        }
    }

    /// The dynamic offset of the last staged slot.
    pub(super) fn current_uniform_offset(&self) -> u32 {
        let used = match &self.uniforms {
            FrameUniforms::Resident => return 0,
            FrameUniforms::Mapped { bytes, .. } => *bytes,
            FrameUniforms::Staged { staging, .. } => staging.len(),
        };
        self.uniform_base + (used - self.uniform_stride as usize) as u32
    }

    /// Uploads the slots staged since the previous upload, ordered ahead of
    /// the next submit; the frame's command buffer copies mapped ones itself.
    fn write_uniforms(&mut self) {
        if let FrameUniforms::Staged { staging, written } = &mut self.uniforms {
            let pending = &staging[*written..];
            if !pending.is_empty() {
                self.queue
                    .write_buffer(&self.uniform_buffer, *written as u64, pending);
                *written = staging.len();
            }
        }
    }

    /// Finishes the frame's last command buffer, and lists the passes of
    /// every command buffer, that one last.
    pub(super) fn seal(mut self) -> (wgpu::CommandEncoder, Vec<u32>) {
        self.write_uniforms();
        // The view goes before the belt unmaps its chunk, which comes back for
        // reuse once the command buffer has been submitted and run.
        self.uniforms = FrameUniforms::Staged {
            staging: Vec::new(),
            written: 0,
        };
        self.staging_belt.finish_and_recall_on_submit(&self.encoder);
        self.slices.push(self.passes);
        (self.encoder, self.slices)
    }
}

impl WGPURenderer {
    #[expect(
        clippy::expect_used,
        reason = "Commands retain referenced images until submission and admission validates each filter pass."
    )]
    pub(super) fn encode_canvas(
        &mut self,
        output: WGPURenderOutput,
        images: &ImageStore<Image>,
        verts: &[crate::renderer::Vertex],
        commands: &mut Vec<crate::renderer::Command>,
    ) -> Option<wgpu::CommandBuffer> {
        if commands.is_empty() {
            return None;
        }
        self.flush_count += 1;

        let needed_slots = commands.len() as u64 * UNIFORM_SLOTS_PER_COMMAND;
        let uniform_bytes = needed_slots * self.uniform_stride;
        if self.slicing.is_none()
            && u64::from(output.width) * u64::from(output.height) >= 1024 * 1024
        {
            *commands = layers::schedule(std::mem::take(commands), images, output.view.texture());
        }

        #[cfg(not(target_arch = "wasm32"))]
        self.publish_overlay_pipelines();

        self.screen_view[0] = output.width as f32;
        self.screen_view[1] = output.height as f32;

        let texture_view = output.view.clone();

        let plan = self
            .subtrees
            .prepare(&self.device, commands, verts, self.flush_count);
        let verts = plan.as_ref().map_or(verts, |p| p.stream.as_slice());
        let scroll = if plan.is_some() || cfg!(target_family = "wasm") || self.slicing.is_some() {
            None
        } else {
            self.retained_vertices
                .scroll(&self.device, commands, verts, self.direct_streams)
        };
        let compact = scroll.as_ref().and_then(|s| s.compact.as_ref());
        let vertex_bytes: &[u8] =
            bytemuck::cast_slice(&verts[..scroll.as_ref().map_or(verts.len(), |s| s.prefix)]);
        let tail: &[u8] = if let Some(draw) = compact {
            self.uploads.scroll_page_bytes += draw.uploaded;
            if draw.uploaded == 0 {
                self.uploads.scroll_glyphs += draw.resident.len() as u64;
            }
            bytemuck::cast_slice(&verts[draw.skipped.end..])
        } else {
            &[]
        };
        let payload = (vertex_bytes.len() + tail.len()) as u64;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.encode_pending_copies(&mut encoder);
        if let Some(plan) = &plan {
            plan.encode_patches(&mut self.staging_belt, &mut encoder);
        }
        let retained = if plan.is_none() && compact.is_none() {
            self.retained_vertices.resolve(
                &self.device,
                commands,
                vertex_bytes,
                self.flush_count,
                self.direct_streams,
            )
        } else {
            None
        };
        self.fan_indices.build(commands);
        let indices: &[u8] = bytemuck::cast_slice(self.fan_indices.indices());
        let direct = self.direct_streams
            && self.slicing.is_none()
            && uniform_bytes + payload + indices.len() as u64 <= STAGING_CHUNK_BYTES;
        if retained.is_none() {
            if direct {
                self.uploads.mapped_vertex_bytes += payload;
            } else {
                self.uploads.copied_vertex_bytes += payload;
            }
        }
        let mut vertex_base = 0;
        let mut index_base = 0;
        let mut uniform_base = 0;
        let mut vertex_buffer = retained
            .clone()
            .unwrap_or_else(|| self.vertex_buffer.clone());
        let mut index_buffer = self.fan_index_buffer.clone();
        let uniform_buffer;
        let uniforms;
        let immutable = (direct && retained.is_some() && indices.is_empty() && commands.len() <= 4)
            .then(|| single_paint(commands, verts, self.screen_view))
            .flatten();
        // A first sighting streams normally. Repeated geometry alone does
        // not establish stable paint (for example, an animated tint).
        let resident = immutable.and_then(|paint| {
            if let Some((previous, buffer)) = &mut self.retained_paint
                && previous == &paint
            {
                return Some(
                    buffer
                        .get_or_insert_with(|| {
                            self.device
                                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                    label: Some("XRack retained paint"),
                                    contents: bytemuck::cast_slice(paint.as_slice()),
                                    usage: wgpu::BufferUsages::UNIFORM
                                        | wgpu::BufferUsages::MAP_WRITE,
                                })
                        })
                        .clone(),
                );
            }
            self.retained_paint = Some((paint, None));
            None
        });
        if let Some(buffer) = resident {
            uniform_buffer = buffer;
            uniforms = FrameUniforms::Resident;
        } else if direct {
            // One allocation and one remap, even when all three streams change.
            // Bind uniforms at the beginning to preserve dynamic-offset alignment.
            let vertices = if retained.is_none() {
                vertex_bytes
            } else {
                &[]
            };
            let total = uniform_bytes + (vertices.len() + tail.len()) as u64 + indices.len() as u64;
            let slice = self.staging_belt.allocate(
                wgpu::BufferSize::new(total)?,
                wgpu::BufferSize::new(self.uniform_stride.next_power_of_two())?,
            );
            uniform_buffer = slice.buffer().clone();
            uniform_base = slice.offset() as u32;
            let mut slots = slice
                .get_mapped_range_mut()
                .unwrap_or_else(|e| panic!("mapped UI stream unavailable: {e}"));
            let start = uniform_bytes as usize;
            let split = start + vertices.len();
            let end = split + tail.len();
            // Pack the two live slices directly into their final mapping.
            // The removed middle is addressed in the resident page.
            if !vertices.is_empty() {
                slots.slice(start..split).copy_from_slice(vertices);
            }
            if !tail.is_empty() {
                slots.slice(split..end).copy_from_slice(tail);
            }
            if start != end {
                vertex_base = slice.offset() + uniform_bytes;
                vertex_buffer = uniform_buffer.clone();
            }
            if !indices.is_empty() {
                slots.slice(end..total as usize).copy_from_slice(indices);
                index_base = slice.offset() + end as u64;
                index_buffer = uniform_buffer.clone();
            }
            uniforms = FrameUniforms::Mapped { slots, bytes: 0 };
        } else {
            grow_buffer(
                &self.device,
                &mut self.uniform_buffer,
                uniform_bytes,
                UNIFORM_BUFFER_LABEL,
                UNIFORM_BUFFER_USAGE,
            );
            uniform_buffer = self.uniform_buffer.clone();
            let mut upload = |buffer: &mut wgpu::Buffer, data: &[u8], label, usage| {
                if let Some(size) = wgpu::BufferSize::new(data.len() as u64) {
                    grow_buffer(&self.device, buffer, size.get(), label, usage);
                    if self.slicing.is_some() {
                        self.queue.write_buffer(buffer, 0, data);
                    } else {
                        self.staging_belt
                            .write_buffer(&mut encoder, buffer, 0, size)
                            .copy_from_slice(data);
                    }
                }
            };
            if retained.is_none() {
                let packed;
                let bytes = if tail.is_empty() {
                    vertex_bytes
                } else {
                    packed = [vertex_bytes, tail].concat();
                    &packed
                };
                upload(
                    &mut self.vertex_buffer,
                    bytes,
                    VERTEX_BUFFER_LABEL,
                    VERTEX_BUFFER_USAGE,
                );
                vertex_buffer = self.vertex_buffer.clone();
            }
            upload(
                &mut self.fan_index_buffer,
                indices,
                FAN_INDEX_LABEL,
                FAN_INDEX_USAGE,
            );
            index_buffer = self.fan_index_buffer.clone();
            uniforms = if self.slicing.is_none() {
                FrameUniforms::Mapped {
                    slots: self.staging_belt.write_buffer(
                        &mut encoder,
                        &uniform_buffer,
                        0,
                        wgpu::BufferSize::new(uniform_bytes)?,
                    ),
                    bytes: 0,
                }
            } else {
                FrameUniforms::Staged {
                    staging: Vec::new(),
                    written: 0,
                }
            };
        }
        // A screen of another size starts over: its clip plane went with the old stencil.
        if self.screen_stencil.texture.as_ref().is_some_and(|stencil| {
            stencil.width() != output.width || stencil.height() != output.height
        }) {
            self.screen_stencil = TargetStencil::default();
        }
        let stencil_uses = commands.iter().map(StencilUse::of).collect();

        let frame = FrameEncoder {
            device: self.device.clone(),
            queue: self.queue.clone(),
            encoder,
            staging_belt: &mut self.staging_belt,
            uniform_base,
            uniform_buffer: uniform_buffer.clone(),
            uniform_stride: self.uniform_stride,
            uniforms,
            slicing: self.slicing,
            slices: Vec::new(),
            passes: 0,
        };
        let mut render_pass_builder = RenderPassBuilder::new(
            self.device.clone(),
            frame,
            output.format,
            self.screen_view,
            &mut self.viewport_bind_groups,
            self.flush_count,
            &mut self.screen_stencil,
            &mut self.stencil_buffer_for_textures,
            stencil_uses,
            texture_view,
            vertex_buffer,
            index_buffer,
        );
        render_pass_builder.vertex_base = vertex_base;
        render_pass_builder.index_base = index_base;
        // The screen is the target until a command sets another.
        render_pass_builder.scroll = scroll;
        render_pass_builder.set_render_target_screen();

        let mut pipeline_and_bindgroup_mapper = CommandToPipelineAndBindGroupMapper::new(
            self.device.clone(),
            self.empty_texture_view.clone(),
            self.sampler_cache.clone(),
            uniform_buffer,
            self.shader_module.clone(),
            self.draw_layouts.clone(),
            self.pipeline_cache.clone(),
            self.flush_count,
        );

        pipeline_and_bindgroup_mapper.bind_groups = self.draw_bindings.take(
            &pipeline_and_bindgroup_mapper.uniform_buffer,
            self.flush_count,
        );
        let mut current_render_target = RenderTarget::Screen;
        // Whether the last `StartBlur` drew.
        let mut sampled = false;
        for (index, (command, &fans)) in
            commands.drain(..).zip(&self.fan_indices.firsts).enumerate()
        {
            let fans = if let Some(plan) = &plan {
                let binding = plan.bindings[index].as_ref();
                render_pass_builder.select_geometry(binding);
                binding.map_or(fans, |b| b.first_index)
            } else {
                fans
            };
            render_pass_builder.command_index = index;
            render_pass_builder.set_clip_bounds(&command);
            match command.cmd_type {
                crate::renderer::CommandType::SetRenderTarget(render_target) => {
                    current_render_target = render_target;
                    match render_target {
                        RenderTarget::Screen => {
                            render_pass_builder.set_render_target_screen();
                        }
                        RenderTarget::Image(image_id) => {
                            render_pass_builder.set_render_target_image(
                                images,
                                image_id,
                                wgpu::LoadOp::Load,
                            );
                        }
                    }
                }
                crate::renderer::CommandType::ClearRect { color, keep_clip } => {
                    clear_rect(
                        images,
                        color,
                        &command,
                        keep_clip,
                        verts,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                    );
                }
                crate::renderer::CommandType::ConvexFill { ref params } => {
                    convex_fill(
                        &command,
                        fans,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        params,
                        images,
                    );
                }
                crate::renderer::CommandType::ConcaveFill {
                    ref stencil_params,
                    ref fill_params,
                } => {
                    concave_fill(
                        &command,
                        fans,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        stencil_params,
                        images,
                        fill_params,
                    );
                }
                crate::renderer::CommandType::Stroke { params } => {
                    stroke(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        params,
                        images,
                    );
                }
                crate::renderer::CommandType::StencilStroke { params1, params2 } => {
                    stencil_stroke(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        params2,
                        images,
                        params1,
                    );
                }
                crate::renderer::CommandType::Triangles { ref params } => {
                    if params.glyph_instances
                        && let Some((_, count)) = command.triangles_verts
                    {
                        if params.uses_color_quads() {
                            self.uploads.compact_color_quads += (count / 2) as u64;
                        } else {
                            self.uploads.compact_glyphs += (count / 2) as u64;
                        }
                    }
                    triangles(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        params,
                        images,
                    );
                }
                crate::renderer::CommandType::ClipFill => {
                    clip_fill(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        images,
                    );
                }
                crate::renderer::CommandType::ClipReset { visible } => {
                    clip_reset(
                        &command,
                        &mut pipeline_and_bindgroup_mapper,
                        &mut render_pass_builder,
                        images,
                        visible,
                    );
                }
                crate::renderer::CommandType::RenderFilteredImage {
                    target_image,
                    filter,
                } => match filter {
                    crate::ImageFilter::GaussianBlur { sigma_x, sigma_y } => {
                        let mut pass = FilterPass {
                            images,
                            current_render_target: &mut current_render_target,
                            render_pass_builder: &mut render_pass_builder,
                            pipeline_and_bindgroup_mapper: &mut pipeline_and_bindgroup_mapper,
                        };
                        gaussian_blur_filter(&mut pass, command, [sigma_x, sigma_y], target_image);
                    }
                    crate::ImageFilter::Morphology {
                        radius_x,
                        radius_y,
                        operator,
                    } => {
                        let mut pass = FilterPass {
                            images,
                            current_render_target: &mut current_render_target,
                            render_pass_builder: &mut render_pass_builder,
                            pipeline_and_bindgroup_mapper: &mut pipeline_and_bindgroup_mapper,
                        };
                        morphology_filter(
                            &mut pass,
                            command,
                            [radius_x, radius_y],
                            operator,
                            target_image,
                        );
                    }
                    single_pass => {
                        let target_info = images.get(target_image).expect("Commands retain referenced images until submission and admission validates each filter pass.").info;
                        let (shader_type, slots) = single_pass
                            .single_pass(target_info.width() as f32, target_info.height() as f32)
                            .expect("every filter but the Gaussian blur and the morphology runs as one pass");
                        let mut pass = FilterPass {
                            images,
                            current_render_target: &mut current_render_target,
                            render_pass_builder: &mut render_pass_builder,
                            pipeline_and_bindgroup_mapper: &mut pipeline_and_bindgroup_mapper,
                        };
                        single_pass_filter(&mut pass, command, shader_type, slots, target_image);
                    }
                },
                crate::renderer::CommandType::StartBlur {
                    target_image,
                    src,
                    sigma,
                    sample_transform,
                } => {
                    let mut pass = FilterPass {
                        images,
                        current_render_target: &mut current_render_target,
                        render_pass_builder: &mut render_pass_builder,
                        pipeline_and_bindgroup_mapper: &mut pipeline_and_bindgroup_mapper,
                    };
                    sampled = start_blur(
                        &mut pass,
                        &command,
                        &mut self.render_target_reader,
                        target_image,
                        src,
                        sigma,
                        sample_transform,
                    );
                }
                crate::renderer::CommandType::FinishBlur { stencil_params, .. } => {
                    // Its source is the first draw's image, or that image run
                    // down a pyramid: without that draw it would write back
                    // whatever the image held before.
                    if !sampled {
                        continue;
                    }
                    // The fills take their blend from the command.
                    let mut command = command;
                    for (composite_operation, params) in command.finish_blur_draws() {
                        command.composite_operation = composite_operation;
                        match &stencil_params {
                            Some(stencil_params) => concave_fill(
                                &command,
                                fans,
                                &mut pipeline_and_bindgroup_mapper,
                                &mut render_pass_builder,
                                stencil_params,
                                images,
                                &params,
                            ),
                            None => convex_fill(
                                &command,
                                fans,
                                &mut pipeline_and_bindgroup_mapper,
                                &mut render_pass_builder,
                                &params,
                                images,
                            ),
                        }
                    }
                }
            }
        }

        // Reuse the arena for regular frames without retaining a one-off
        // scene's command capacity indefinitely.
        if commands.capacity() * std::mem::size_of::<crate::renderer::Command>() > 2 * 1024 * 1024 {
            *commands = Vec::new();
        }
        let (encoder, slices) = render_pass_builder.finish();
        self.last_frame_slices = slices;

        let mapper = pipeline_and_bindgroup_mapper;
        crate::renderer::programs::PipelineActivity::ui_groups(mapper.reused, mapper.created);
        static CACHE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *CACHE.get_or_init(|| std::env::var_os("XRACK_UI_BIND_CACHE").is_none_or(|v| v != "0")) {
            // Carry just the hot set. Drop transient filter views, stale
            // images and oversized maps at the flush boundary.
            let mut live = mapper.bind_groups;
            if live.len() <= 256 {
                live.retain(|_, v| v.last == self.flush_count && v.resources.is_some());
                self.draw_bindings
                    .store(mapper.uniform_buffer, live, self.flush_count);
            }
        }
        self.viewport_bind_groups.evict(self.flush_count);
        evict_least_recently_used(
            &mut self.pipeline_cache.borrow_mut(),
            self.flush_count,
            PIPELINE_CACHE_CAPACITY,
            PIPELINE_RECENT_FLUSHES,
            |cached_pipeline| cached_pipeline.last_used,
        );

        Some(encoder.finish())
    }
}
