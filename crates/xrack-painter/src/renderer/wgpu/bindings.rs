//! Reuse texture, buffer, and viewport bindings across draw commands.

use super::*;

impl BindingCache {
    pub(super) fn take(&mut self, buffer: &wgpu::Buffer, frame: u64) -> DrawBindings {
        self.slots
            .retain(|slot| frame.wrapping_sub(slot.frame) <= 3);
        if let Some(i) = self.slots.iter().position(|slot| &slot.buffer == buffer) {
            return self.slots.remove(i).groups;
        }
        DrawBindings::default()
    }

    pub(super) fn store(&mut self, buffer: wgpu::Buffer, groups: DrawBindings, frame: u64) {
        if groups.is_empty() {
            return;
        }
        // Keep the original aggregate binding budget across all slots.
        let mut total = groups.len();
        self.slots.retain(|slot| {
            if frame.wrapping_sub(slot.frame) >= 3 || total + slot.groups.len() > 256 {
                return false;
            }
            total += slot.groups.len();
            true
        });
        self.slots.insert(
            0,
            BufferBindings {
                buffer,
                groups,
                frame,
            },
        );
    }

    pub(super) fn forget(&mut self, id: ImageId) {
        for slot in &mut self.slots {
            slot.groups
                .retain(|state, _| !state.ids().contains(&Some(id)));
        }
    }
}

impl DrawBinding {
    pub(super) fn matches(&self, key: &BindGroupState, images: &ImageStore<Image>) -> bool {
        let Some(cached) = &self.resources else {
            return false;
        };
        key.ids()
            .into_iter()
            .zip(cached)
            .all(|(id, was)| match (id, was) {
                (None, None) => true,
                (Some(id), Some((texture, flags))) => images.get(id).is_some_and(|image| {
                    matches!(&image.texture,Texture::Internal(t) if t==texture)
                        && image.info.flags() == *flags
                }),
                _ => false,
            })
    }
}

impl BindGroupState {
    pub(super) fn ids(&self) -> [Option<ImageId>; 3] {
        [
            match self.image {
                MainTexture::Image(id) => id,
                MainTexture::View(_) => None,
            },
            self.glyph_texture.image_id(),
            self.clip_mask,
        ]
    }
    pub(super) fn snapshot(
        &self,
        images: &ImageStore<Image>,
    ) -> Option<[Option<(wgpu::Texture, crate::ImageFlags)>; 3]> {
        if matches!(self.image, MainTexture::View(_)) {
            return None;
        }
        let mut saved = [None, None, None];
        for (slot, id) in saved.iter_mut().zip(self.ids()) {
            if let Some(id) = id {
                let image = images.get(id)?;
                let Texture::Internal(t) = &image.texture else {
                    return None;
                };
                *slot = Some((t.clone(), image.info.flags()));
            }
        }
        Some(saved)
    }

    pub(super) fn materialize(
        &self,
        device: &wgpu::Device,
        images: &ImageStore<Image>,
        bind_group_layout: &wgpu::BindGroupLayout,
        empty_texture_view: &wgpu::TextureView,
        sampler_cache: &RefCell<HashMap<crate::ImageFlags, wgpu::Sampler>>,
        uniform_buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let (main_texture_view, main_sampler) = match &self.image {
            MainTexture::Image(image) => RenderPassBuilder::create_binding_resource_and_sampler(
                device,
                images,
                image.as_ref(),
                empty_texture_view,
                sampler_cache,
            ),
            MainTexture::View(view) => {
                // No image is the default sampler: bilinear, clamped to the edge.
                let (_, sampler) = RenderPassBuilder::create_binding_resource_and_sampler(
                    device,
                    images,
                    None,
                    empty_texture_view,
                    sampler_cache,
                );
                (OwnedBindingResource::TextureView(view.clone()), sampler)
            }
        };
        let (glyph_texture_view, glyph_sampler) =
            RenderPassBuilder::create_binding_resource_and_sampler(
                device,
                images,
                self.glyph_texture.image_id().as_ref(),
                empty_texture_view,
                sampler_cache,
            );

        // The empty texture stands in for no mask, and the layout without a
        // mask takes no entry for it.
        let (clip_mask_view, _) = RenderPassBuilder::create_binding_resource_and_sampler(
            device,
            images,
            self.clip_mask.as_ref(),
            empty_texture_view,
            sampler_cache,
        );

        if main_texture_view.is_external()
            || glyph_texture_view.is_external()
            || clip_mask_view.is_external()
        {
            unimplemented!("External texture shaders and bind groups are not implemented yet");
        }

        let entries = [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: uniform_buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(UNIFORM_BYTES),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: (&main_texture_view).into(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&main_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: (&glyph_texture_view).into(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&glyph_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: (&clip_mask_view).into(),
            },
        ];
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: bind_group_layout,
            entries: &entries[..if self.clip_mask.is_some() { 6 } else { 5 }],
            label: None,
        })
    }
}

impl ViewportBindGroups {
    pub(super) fn new(layout: wgpu::BindGroupLayout) -> Self {
        Self {
            layout,
            groups: HashMap::new(),
        }
    }

    pub(super) fn get(
        &mut self,
        device: &wgpu::Device,
        viewport: [f32; 2],
        flush: u64,
    ) -> wgpu::BindGroup {
        let (group, last_used) = self
            .groups
            .entry(viewport.map(|extent| extent as u32))
            .or_insert_with(|| (Self::create(device, &self.layout, viewport), flush));
        *last_used = flush;
        group.clone()
    }

    pub(super) fn evict(&mut self, flush: u64) {
        evict_least_recently_used(
            &mut self.groups,
            flush,
            VIEWPORT_BIND_GROUP_CAPACITY,
            0,
            |(_, last_used)| *last_used,
        );
    }

    fn create(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        viewport: [f32; 2],
    ) -> wgpu::BindGroup {
        // WebGL requires 16 byte alignment for uniforms, so pad accordingly.
        let viewport_padded: [f32; 4] = [viewport[0], viewport[1], 0.0, 0.0];

        let view_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Vertex Uniform Buffer for Viewport"),
            contents: bytemuck::cast_slice(&viewport_padded),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view_buf.as_entire_binding(),
            }],
            label: None,
        })
    }
}

impl CommandToPipelineAndBindGroupMapper {
    pub(super) fn new(
        device: wgpu::Device,
        empty_texture_view: wgpu::TextureView,
        sampler_cache: SamplerCache,
        uniform_buffer: wgpu::Buffer,
        shader_module: Rc<wgpu::ShaderModule>,
        draw_layouts: [DrawLayout; 2],
        pipeline_cache: Rc<RefCell<HashMap<PipelineState, CachedPipeline>>>,
        flush_count: u64,
    ) -> Self {
        Self {
            device: device.clone(),
            empty_texture_view,
            sampler_cache,
            uniform_buffer,
            current_uniforms: None,
            shader_module,
            current_bind_group_state: None,
            current_bind_group: None,
            bind_groups: FnvHashMap::default(),
            reused: 0,
            created: 0,
            draw_layouts,
            pipeline_cache,
            flush_count,
        }
    }

    pub(super) fn update_renderpass<'a>(
        &mut self,
        render_pass_builder: &'a mut RenderPassBuilder<'_>,
        color_blend: Option<wgpu::BlendState>,
        primitive_topology: wgpu::PrimitiveTopology,
        stencil_test: StencilTest,
        cull_mode: Option<wgpu::Face>,
        params: &Params,
        images: &'a ImageStore<Image>,
        image: Option<ImageId>,
        glyph_texture: GlyphTexture,
    ) {
        self.update_renderpass_sampling(
            render_pass_builder,
            color_blend,
            primitive_topology,
            stencil_test,
            cull_mode,
            params,
            images,
            MainTexture::Image(image),
            glyph_texture,
        );
    }

    /// [`update_renderpass`](Self::update_renderpass) for a draw that may
    /// sample a view the renderer holds rather than an image.
    #[expect(
        clippy::expect_used,
        reason = "Pass setup starts a pass and populates its first uniform binding before reuse."
    )]
    pub(super) fn update_renderpass_sampling<'a>(
        &mut self,
        render_pass_builder: &'a mut RenderPassBuilder<'_>,
        color_blend: Option<wgpu::BlendState>,
        primitive_topology: wgpu::PrimitiveTopology,
        stencil_test: StencilTest,
        cull_mode: Option<wgpu::Face>,
        params: &Params,
        images: &'a ImageStore<Image>,
        image: MainTexture,
        glyph_texture: GlyphTexture,
    ) {
        render_pass_builder.ensure_pass();
        debug_assert!(
            render_pass_builder.stencil_buffer.is_some() || stencil_test == StencilTest::Disabled,
            "a draw tests or writes the stencil in a pass that attaches none: StencilUse::of misses its command"
        );
        let render_pass = render_pass_builder.rpass.as_mut().expect(
            "Pass setup starts a pass and populates its first uniform binding before reuse.",
        );

        let stencil_reference = match &stencil_test {
            StencilTest::Enabled {
                stencil_reference, ..
            } => *stencil_reference,
            _ => 0,
        };
        if render_pass_builder.current_stencil_reference != Some(stencil_reference) {
            render_pass.set_stencil_reference(stencil_reference);
            render_pass_builder.current_stencil_reference = Some(stencil_reference);
        }

        let solid_instances = params.atlas_instances && matches!(&image, MainTexture::Image(None));
        let bind_group_state = BindGroupState {
            image,
            glyph_texture,
            clip_mask: params.clip_mask.map(|mask| mask.image),
        };

        let bind_group_changed = self.current_bind_group_state.as_ref() != Some(&bind_group_state);
        if bind_group_changed {
            let make = || DrawBinding {
                group: bind_group_state.materialize(
                    &self.device,
                    images,
                    &self.draw_layouts[usize::from(bind_group_state.clip_mask.is_some())]
                        .bind_group,
                    &self.empty_texture_view,
                    &self.sampler_cache,
                    &self.uniform_buffer,
                ),
                resources: bind_group_state.snapshot(images),
                last: self.flush_count,
            };
            use std::collections::hash_map::Entry;
            let binding = match self.bind_groups.entry(bind_group_state.clone()) {
                Entry::Vacant(slot) => {
                    self.created += 1;
                    slot.insert(make())
                }
                Entry::Occupied(slot) => {
                    let entry = slot.into_mut();
                    if entry.last != self.flush_count {
                        if entry.matches(&bind_group_state, images) {
                            self.reused += 1;
                            entry.last = self.flush_count;
                        } else {
                            self.created += 1;
                            *entry = make();
                        }
                    }
                    entry
                }
            };
            self.current_bind_group = Some(binding.group.clone());
            self.current_bind_group_state = Some(bind_group_state);
        }

        let uniforms = UniformArray::from(params);
        if self.current_uniforms.as_ref() != Some(&uniforms) {
            render_pass_builder
                .frame
                .stage_uniforms(bytemuck::cast_slice(uniforms.as_slice()));
            self.current_uniforms = Some(uniforms);
        }
        // The current command's slot is the last one staged.
        let offset = render_pass_builder.frame.current_uniform_offset();
        if bind_group_changed || render_pass_builder.current_bound_offset != Some(offset) {
            render_pass.set_bind_group(1,self.current_bind_group.as_ref().expect("Pass setup starts a pass and populates its first uniform binding before reuse."), &[offset]);
            render_pass_builder.current_bound_offset = Some(offset);
        }

        let mut pipeline_state = PipelineState::new(
            color_blend,
            stencil_test,
            render_pass_builder.surface_format,
            render_pass_builder.rendering_to_texture,
            primitive_topology,
            cull_mode,
            render_pass_builder.stencil_buffer.is_some(),
        );
        // Set in place: a copy of the state with the flags changed was slower
        // to hash, by 1.3 % of the time 600 unclipped fills take to encode.
        pipeline_state.subtree = render_pass_builder.subtree.is_some();
        pipeline_state.position_stream = render_pass_builder
            .subtree
            .as_ref()
            .is_some_and(|b| b.positions.is_some());
        pipeline_state.program = if params.indexed_mesh {
            render_pass_builder
                .subtree
                .as_ref()
                .and_then(|b| b.shader.as_ref())
                .map_or(DrawProgram::IndexedMesh, |shader| {
                    DrawProgram::IndexedShader(shader.id)
                })
        } else if render_pass_builder
            .subtree
            .as_ref()
            .is_some_and(|b| b.color_base.is_some())
        {
            DrawProgram::FrozenFills
        } else if params.glyph_instances && params.uses_color_quads() {
            DrawProgram::ColorInstances
        } else if params.glyph_instances {
            DrawProgram::GlyphInstances
        } else if params.atlas_instances {
            // Both share a three-vector instance stream. Only the textured
            // command has an image binding.
            if solid_instances {
                DrawProgram::SolidInstances
            } else {
                DrawProgram::AtlasInstances
            }
        } else if params.uses_color_quads()
            && matches!(params.shader_type, ShaderType::FillColor)
            // Filtering and premultiplication order matter for overlapping
            // translucent images. Only specialize unfiltered atlas reads.
            && glyph_texture.image_id().and_then(|id| images.get(id))
                .is_some_and(|image| image.info.is_nearest_atlas())
        {
            DrawProgram::ColorQuads
        } else if matches!(params.shader_type, ShaderType::FillImage) && params.paint_mat[11] > 0.0
        {
            DrawProgram::MaskLayer
        } else if params.resolve_canvas_coverage
            && matches!(
                render_pass_builder.surface_format,
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            )
        {
            DrawProgram::CanvasResolve
        } else if matches!(
            params.shader_type,
            ShaderType::FillImage | ShaderType::TextureCopyUnclipped
        ) && params.extent[0] * params.extent[1] >= 512. * 512.
            && params.tex_type == 0.
            && params.inner_col == [1.; 4]
            && params.glyph_texture_type == 0
            && params.image_transfer.is_none()
            && params.clip.is_none()
            && params.clip_mask.is_none()
            && !render_pass_builder.rendering_to_texture
            && fast_display_image()
        {
            DrawProgram::DisplayImage
        } else {
            DrawProgram::Paint
        };
        pipeline_state.clip_shape = params.clip.is_some();
        pipeline_state.clip_mask = params.clip_mask.is_some();

        // An unchanged pipeline was looked up, and stamped with this flush, when it was bound.
        if render_pass_builder.current_pipeline_state.as_ref() != Some(&pipeline_state) {
            let mut pipeline_cache = self.pipeline_cache.borrow_mut();
            let render_pipeline =
                pipeline_cache
                    .entry(pipeline_state.clone())
                    .or_insert_with(|| {
                        let layout =
                            &self.draw_layouts[usize::from(pipeline_state.clip_mask)].pipeline;
                        let trace = std::env::var_os("XRACK_PIPELINE_TRACE")
                            .is_some()
                            .then(std::time::Instant::now);
                        let custom=render_pass_builder.subtree.as_ref().and_then(|b|b.shader.as_ref()).map(|shader|
                            self.device.cached_shader_module(wgpu::ShaderModuleDescriptor{
                                label:Some("XRack indexed material"),
                                source:wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(&shader.source)),
                            })
                        );
                        let pipeline = pipeline_state.materialize(&self.device, layout, custom.as_ref().unwrap_or(&self.shader_module));
                        if let Some(start) = trace {
                            eprintln!(
                                "painter pipeline flush={} us={} {:?} target={:?} offscreen={} topo={:?} stencil={} cull={:?} clip={} mask={} state={:?}",
                                self.flush_count,
                                start.elapsed().as_micros(),
                                pipeline_state.program,
                                pipeline_state.color_target_state.format,
                                pipeline_state.render_to_texture,
                                pipeline_state.primitive_topology,
                                pipeline_state.stencil_state.is_some(),
                                pipeline_state.cull_mode,
                                pipeline_state.clip_shape,
                                pipeline_state.clip_mask,
                                pipeline_state.stencil_state
                            );
                        }
                        CachedPipeline {
                            pipeline,
                            last_used: self.flush_count,
                        }
                    });
            render_pipeline.last_used = self.flush_count;
            render_pass.set_pipeline(&render_pipeline.pipeline);
            render_pass_builder.current_pipeline_state = Some(pipeline_state);
        }
    }
}
