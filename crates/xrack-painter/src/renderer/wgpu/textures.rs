//! Stage texture copies, produce mip chains, and read canvas targets.

use super::*;

impl WGPURenderer {
    /// Uploads a browser-side image source into an image's texture, staged
    /// through a texture of its own when the image stages uploads.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(super) fn copy_external_image(
        &mut self,
        image: &Image,
        source: wgpu::ExternalImageSource,
        size: crate::image::Size,
        x: usize,
        y: usize,
    ) -> Result<(), crate::ErrorKind> {
        let Texture::Internal(texture) = &image.texture else {
            return Err(crate::ErrorKind::UnsupportedOperation);
        };
        let extent = wgpu::Extent3d {
            width: size.width as _,
            height: size.height as _,
            depth_or_array_layers: 1,
        };
        if extent.width == 0 || extent.height == 0 {
            return Ok(());
        }
        // An image no frame has drawn yet (`Canvas::create_image` from an
        // element) cannot be overwritten by a frame's staged copies: the copy
        // goes straight into it, after any upload staged before.
        if self.stages_uploads(image) && image.flushes_at_alloc < self.flush_count {
            // Staged as a byte upload is. The queue copies the source now,
            // and copying it straight into the image would run before a frame
            // flushed earlier and submitted later, whose own staged copies
            // would then land over it for good. So the queue copies it into a
            // texture of its own, and the next frame's command buffer copies
            // that into the image after the uploads staged before it.
            let staging = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("XRack painter image source"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: texture.format(),
                // copy_external_image_to_texture needs COPY_DST and RENDER_ATTACHMENT.
                usage: wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.queue.copy_external_image_to_texture(
                &wgpu::CopyExternalImageSourceInfo {
                    source,
                    origin: wgpu::Origin2d::ZERO,
                    flip_y: false,
                },
                wgpu::CopyExternalImageDestInfo {
                    texture: &staging,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                    color_space: wgpu::PredefinedColorSpace::Srgb,
                    premultiplied_alpha: true,
                },
                extent,
            );
            self.pending_copies.push(PendingCopy {
                source: CopySource::Texture(staging),
                texture: texture.clone(),
                origin: [x as u32, y as u32],
                size: [extent.width, extent.height],
            });
            return Ok(());
        }
        self.submit_pending_copies_of(texture);
        self.queue.copy_external_image_to_texture(
            &wgpu::CopyExternalImageSourceInfo {
                source,
                origin: wgpu::Origin2d::ZERO,
                flip_y: false,
            },
            wgpu::CopyExternalImageDestInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: x as u32,
                    y: y as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
                color_space: wgpu::PredefinedColorSpace::Srgb,
                premultiplied_alpha: true,
            },
            extent,
        );
        self.generate_mipmaps(texture);
        Ok(())
    }

    /// Whether an upload to `image` waits for the next frame's command buffer
    /// (see `update_image`): an image the renderer made, without mip levels,
    /// with slicing off.
    pub(super) fn stages_uploads(&self, image: &Image) -> bool {
        matches!(&image.texture, Texture::Internal(texture) if texture.mip_level_count() == 1)
            && image.owned
            && self.slicing.is_none()
    }

    /// Submits the uploads staged since the last frame if any of them is to
    /// `texture`: the queue copies an upload it is given before the next
    /// frame's command buffer runs, so the ones staged before go first, and do
    /// not land on what it copies.
    pub(super) fn submit_pending_copies_of(&mut self, texture: &wgpu::Texture) {
        if self
            .pending_copies
            .iter()
            .any(|copy| copy.texture == *texture)
        {
            self.submit_pending_copies();
        }
    }

    /// Submits every upload staged since the last frame on its own.
    pub(super) fn submit_pending_copies(&mut self) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.encode_pending_copies(&mut encoder);
        self.staging_belt.finish_and_recall_on_submit(&encoder);
        crate::renderer::graph::Submission::one(
            &self.queue,
            crate::renderer::graph::Stage::Upload,
            Some(encoder.finish()),
        );
    }

    /// Copies the uploads staged since the last frame into their images, in
    /// the order they were made.
    pub(super) fn encode_pending_copies(&mut self, encoder: &mut wgpu::CommandEncoder) {
        for copy in self.pending_copies.drain(..) {
            let destination = wgpu::TexelCopyTextureInfo {
                texture: &copy.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: copy.origin[0],
                    y: copy.origin[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            };
            let size = wgpu::Extent3d {
                width: copy.size[0],
                height: copy.size[1],
                depth_or_array_layers: 1,
            };
            match &copy.source {
                #[cfg(not(target_family = "wasm"))]
                CopySource::Pixels { bytes, row, padded } => {
                    let Some(n) =
                        wgpu::BufferSize::new(u64::from(*padded) * u64::from(size.height))
                    else {
                        continue;
                    };
                    let align =
                        wgpu::BufferSize::new(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT))
                            .unwrap_or(std::num::NonZeroU64::MIN);
                    let slice = self.staging_belt.allocate(n, align);
                    {
                        let Ok(mut view) = slice.get_mapped_range_mut() else {
                            panic!("painter upload belt must be mapped")
                        };
                        for (line, data) in bytes
                            .chunks_exact(*row as usize)
                            .take(size.height as usize)
                            .enumerate()
                        {
                            let start = line * (*padded as usize);
                            view.slice(start..start + data.len()).copy_from_slice(data);
                        }
                    }
                    encoder.copy_buffer_to_texture(
                        wgpu::TexelCopyBufferInfo {
                            buffer: slice.buffer(),
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: slice.offset(),
                                bytes_per_row: Some(*padded),
                                rows_per_image: None,
                            },
                        },
                        destination,
                        size,
                    );
                }
                CopySource::Buffer {
                    buffer,
                    offset,
                    bytes_per_row,
                } => encoder.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: *offset,
                            bytes_per_row: Some(*bytes_per_row),
                            rows_per_image: None,
                        },
                    },
                    destination,
                    size,
                ),
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                CopySource::Texture(source) => {
                    encoder.copy_texture_to_texture(source.as_image_copy(), destination, size)
                }
            }
        }
    }

    /// Fills the levels below the base of an image created with
    /// `GENERATE_MIPMAPS`, after each upload as the OpenGL backend does.
    pub(super) fn generate_mipmaps(&mut self, texture: &wgpu::Texture) {
        if texture.mip_level_count() < 2
            || !texture
                .usage()
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        {
            return;
        }
        let (device, queue) = (&self.device, &self.queue);
        self.mipmaps
            .get_or_insert_with(|| MipmapGenerator::new(device))
            .generate(device, queue, texture);
    }
}

/// A view of a texture's base level alone: what a render pass attaches,
/// since an attachment holds one level while a sampled view holds them all.
pub(super) fn base_level() -> wgpu::TextureViewDescriptor<'static> {
    wgpu::TextureViewDescriptor {
        mip_level_count: Some(1),
        ..Default::default()
    }
}

/// The mip levels an image gets: every halving down to one texel with
/// `GENERATE_MIPMAPS`, the base level alone without.
pub(super) fn mip_level_count(info: &crate::ImageInfo) -> u32 {
    if info.flags().contains(crate::ImageFlags::GENERATE_MIPMAPS) {
        1 + (info.width().max(info.height()).max(1) as u32).ilog2()
    } else {
        1
    }
}

impl MipmapGenerator {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.cached_shader_module(wgpu::include_wgsl!("mipmap.wgsl"));
        let bind_group_layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack painter mipmap"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("XRack painter mipmap"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("XRack painter mipmap"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            module,
            bind_group_layout,
            pipeline_layout,
            sampler,
            pipelines: HashMap::new(),
        }
    }

    fn generate(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) {
        let Self {
            module,
            bind_group_layout,
            pipeline_layout,
            sampler,
            pipelines,
        } = self;
        let pipeline = pipelines.entry(texture.format()).or_insert_with(|| {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("XRack painter mipmap"),
                layout: Some(pipeline_layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_mipmap"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_mipmap"),
                    compilation_options: Default::default(),
                    targets: &[Some(texture.format().into())],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        let level = |level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("XRack painter mipmap"),
        });
        for target in 1..texture.mip_level_count() {
            let (source, target) = (level(target - 1), level(target));
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("XRack painter mipmap"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        crate::renderer::graph::Submission::one(
            queue,
            crate::renderer::graph::Stage::Transfer,
            Some(encoder.finish()),
        );
    }
}

impl RenderTargetReader {
    pub(super) fn warn_skipped(&mut self, reason: &str) {
        if !std::mem::replace(&mut self.warned, true) {
            log::warn!("blur skipped: {reason}");
        }
    }

    /// Copies `src` of the screen `render_pass_builder` draws on into the
    /// screen copy at the same place, ending the open render pass, and
    /// returns a view of the copy.
    pub(super) fn copy_screen(
        &mut self,
        render_pass_builder: &mut RenderPassBuilder<'_>,
        [x, y, width, height]: [u32; 4],
    ) -> Option<wgpu::TextureView> {
        let surface = render_pass_builder.surface_view.texture().clone();
        if !surface.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            self.warn_skipped("the output texture lacks COPY_SRC usage");
            return None;
        }
        // A view's mip level and array layer can't be queried. The copy
        // reads mip 0, layer 0, so it only trusts an output that spans the
        // whole of a single-layer texture.
        let size = surface.size();
        if surface.depth_or_array_layers() != 1
            || [size.width as f32, size.height as f32] != render_pass_builder.screen_view
        {
            self.warn_skipped("the output isn't mip 0 of a single-layer texture");
            return None;
        }
        // The canvas size can differ from the output's.
        let width = width.min(size.width.saturating_sub(x));
        let height = height.min(size.height.saturating_sub(y));
        if width == 0 || height == 0 {
            return None;
        }
        // Draws through an sRGB view are encoded on write, so the copy
        // decodes on read: drawing it back then encodes once.
        let format = if render_pass_builder.screen_surface_format.is_srgb() {
            surface.format().add_srgb_suffix()
        } else {
            surface.format().remove_srgb_suffix()
        };
        if self
            .screen_copy
            .as_ref()
            .is_some_and(|copy| copy.format() != format || copy.size() != size)
        {
            self.screen_copy = None;
        }
        let device = &render_pass_builder.device;
        let copy = self.screen_copy.get_or_insert_with(|| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("XRack painter screen copy"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        });
        let origin = wgpu::Origin3d { x, y, z: 0 };
        render_pass_builder
            .end_render_pass()
            .copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &surface,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: copy,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        Some(copy.create_view(&Default::default()))
    }
}
