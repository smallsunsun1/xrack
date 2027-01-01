//! Upload solid patches, encode viewport blits, and copy retained window textures.

use super::*;

#[cfg(not(target_family = "wasm"))]
impl WindowTransfer {
    pub(crate) fn output(&self) -> Option<&wgpu::Texture> {
        // Patch copies and solid fills modify the backing image inside
        // the packet. Keep that work opaque until split into typed passes.
        (self.patches.is_empty() && self.updates.is_empty()).then_some(&self.target)
    }
    pub(crate) fn encode(self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::CommandBuffer {
        self.resources
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .encode_transfer(device, queue, &self.target, &self.patches, &self.updates)
    }
}

impl WindowSolidFill {
    const MAX_RECORDS: usize = MAX_REGIONS * MAX_FILL_PIECES;
    // A WGSL vec4u and a color word, padded to the array element alignment.
    const RECORD_BYTES: usize = 32;

    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = include_str!("../solid_damage.wgsl");
        let source = if format == wgpu::TextureFormat::Bgra8Unorm {
            shader.replace("rgba8unorm", "bgra8unorm").into()
        } else {
            shader.into()
        };
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack solid window damage"),
            source: wgpu::ShaderSource::Wgsl(source),
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("XRack solid window damage"),
            layout: None,
            module: &shader,
            entry_point: Some("fill_damage"),
            compilation_options: Default::default(),
            cache: None,
        });
        let updates = Self::new_updates(device, (MAX_REGIONS * Self::RECORD_BYTES) as u64);
        Self {
            format,
            pipeline,
            updates,
        }
    }

    fn new_updates(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("XRack solid damage rectangles"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn bind_target(&self, device: &wgpu::Device, texture: &wgpu::Texture) -> wgpu::BindGroup {
        let view = texture.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack solid damage target"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.updates.as_entire_binding(),
                },
            ],
        })
    }
}

impl ViewportBlit {
    pub(crate) fn release_source(&mut self) {
        self.input = None;
    }

    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: wgpu::Texture,
        target: &wgpu::Texture,
    ) -> bool {
        let format = target.format();
        if source.format() == format
            && source.usage().contains(wgpu::TextureUsages::COPY_SRC)
            && target.usage().contains(wgpu::TextureUsages::COPY_DST)
        {
            self.release_source();
            encoder.copy_texture_to_texture(
                source.as_image_copy(),
                target.as_image_copy(),
                target.size(),
            );
            return true;
        }
        if self.pipeline.as_ref().is_some_and(|p| p.format != format) {
            self.pipeline = None;
            self.input = None;
        }
        let pipeline = self
            .pipeline
            .get_or_insert_with(|| WindowBlitter::new(device, format));
        if self.input.as_ref().is_some_and(|(old, _)| *old != source) {
            self.input = None;
        }
        let (_, input) = self.input.get_or_insert_with(|| {
            let input = pipeline.bind_source(device, &source);
            (source, input)
        });
        pipeline.copy(encoder, input, target);
        false
    }
}

impl WindowBlitter {
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack window image input"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("XRack window image transfer"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack window image transfer"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../pixel_blit.wgsl").into()),
        });
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack window image transfer"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            format,
            layout,
            pipeline,
        }
    }

    fn bind_source(&self, device: &wgpu::Device, source: &wgpu::Texture) -> wgpu::BindGroup {
        let view = source.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack window image input"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        })
    }

    pub(super) fn copy(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::BindGroup,
        target: &wgpu::Texture,
    ) {
        let view = target.create_view(&Default::default());
        let mut pass = xrack_painter::renderer::timing::render(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack transfer window image"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // The full-screen triangle replaces the previous image.
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, source, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl TransferResources {
    fn upload_solid_updates(&mut self, queue: &wgpu::Queue, updates: &[SolidUpdate]) {
        let bgra = self.texture.format() == wgpu::TextureFormat::Bgra8Unorm;
        for update in updates {
            let rect = update.region;
            let stride = rect.width as usize * 4;
            let size = stride * rect.height as usize;
            self.upload.resize(size, 0);
            update.write_pixels(&mut self.upload, stride, bgra);
            queue.write_texture(
                update.destination(&self.texture),
                &self.upload,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(rect.width * 4),
                    rows_per_image: None,
                },
                update.extent(),
            );
            xrack_runtime::update_profile::texture_upload(size);
        }
    }

    fn compute_solid_updates(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        fill_pipeline: &mut Option<WindowSolidFill>,
        updates: &[SolidUpdate],
    ) -> bool {
        if !self
            .texture
            .usage()
            .contains(wgpu::TextureUsages::STORAGE_BINDING)
        {
            return false;
        }
        self.upload.clear();
        let mut extent = [0, 0];
        let mut append = |rect: DamageRect, color: [u8; 4]| {
            let DamageRect {
                x,
                y,
                width,
                height,
            } = rect;
            // Keep wasted work bounded when a long strip is mixed with small tiles.
            if width > 128
                || height > 128
                || self.upload.len() == WindowSolidFill::MAX_RECORDS * WindowSolidFill::RECORD_BYTES
            {
                return false;
            }
            extent[0] = extent[0].max(width);
            extent[1] = extent[1].max(height);
            for word in [x, y, width, height, u32::from_le_bytes(color)] {
                self.upload.extend_from_slice(&word.to_le_bytes());
            }
            self.upload.extend_from_slice(&[0; 12]);
            true
        };
        if !updates.iter().all(|update| match &update.pixels {
            SolidPixels::Single(color) => append(update.region, *color),
            SolidPixels::Pieces(pieces) => pieces.iter().all(|&(rect, color)| append(rect, color)),
        }) {
            return false;
        }
        let format = self.texture.format();
        if fill_pipeline
            .as_ref()
            .is_some_and(|fill| fill.format != format)
        {
            *fill_pipeline = None;
        }
        let fill = fill_pipeline.get_or_insert_with(|| WindowSolidFill::new(device, format));
        let bytes = self.upload.len() as u64;
        if bytes > fill.updates.size() {
            let limits = device.limits();
            let limit = limits
                .max_buffer_size
                .min(limits.max_storage_buffer_binding_size)
                .min(
                    u64::from(limits.max_compute_workgroups_per_dimension)
                        * WindowSolidFill::RECORD_BYTES as u64,
                );
            if bytes > limit {
                return false;
            }
            fill.updates =
                WindowSolidFill::new_updates(device, bytes.next_power_of_two().min(limit));
            self.solid_fill_target = None;
        }
        let target = self
            .solid_fill_target
            .get_or_insert_with(|| fill.bind_target(device, &self.texture));
        let data = &self.upload;
        queue.write_buffer(&fill.updates, 0, data);
        xrack_runtime::update_profile::geometry_upload(data.len());
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("XRack solid window damage"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&fill.pipeline);
        pass.set_bind_group(0, &*target, &[]);
        pass.dispatch_workgroups(
            extent[0].div_ceil(8),
            extent[1].div_ceil(8),
            (data.len() / WindowSolidFill::RECORD_BYTES) as u32,
        );
        true
    }

    fn stage_solid_updates(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        updates: &[SolidUpdate],
    ) -> bool {
        let layout = |update: &SolidUpdate| {
            let stride =
                (update.region.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let len = stride as usize * update.region.height as usize;
            (stride, len)
        };
        let len = updates.iter().map(|update| layout(update).1).sum::<usize>();
        let Some(size) = wgpu::BufferSize::new(len as u64) else {
            return false;
        };
        if size.get() > device.limits().max_buffer_size {
            return false;
        }
        self.upload.resize(len, 0);
        let staging = self
            .staging
            .get_or_insert_with(|| wgpu::util::StagingBelt::new(device.clone(), 8192));
        let bgra = self.texture.format() == wgpu::TextureFormat::Bgra8Unorm;
        let encoded = {
            let slice = staging.allocate(size, wgpu::BufferSize::MIN);
            if let Ok(mut bytes) = slice.get_mapped_range_mut() {
                let mut offset = 0;
                for update in updates {
                    let (stride, len) = layout(update);
                    update.write_pixels(
                        &mut self.upload[offset..offset + len],
                        stride as usize,
                        bgra,
                    );
                    encoder.copy_buffer_to_texture(
                        wgpu::TexelCopyBufferInfo {
                            buffer: slice.buffer(),
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: slice.offset() + offset as u64,
                                bytes_per_row: Some(stride),
                                rows_per_image: None,
                            },
                        },
                        update.destination(&self.texture),
                        update.extent(),
                    );
                    xrack_runtime::update_profile::texture_upload(
                        update.region.width as usize * update.region.height as usize * 4,
                    );
                    offset += len;
                }
                bytes.copy_from_slice(&self.upload);
                true
            } else {
                false
            }
        };
        staging.finish_and_recall_on_submit(encoder);
        encoded
    }
}

impl TransferResources {
    pub(super) fn encode_transfer(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::Texture,
        patches: &[PatchCopy],
        solid_updates: &[SolidUpdate],
    ) -> wgpu::CommandBuffer {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("XRack transfer window image"),
        });
        let filled = solid_updates.len() >= 12 && {
            let mut fill = self.fill.take();
            let applied =
                self.compute_solid_updates(device, queue, &mut encoder, &mut fill, solid_updates);
            self.fill = fill;
            applied
        };
        // Small batches take the existing texture copy paths.
        if !filled
            && !solid_updates.is_empty()
            && (solid_updates.len() < 8
                || !self.stage_solid_updates(device, &mut encoder, solid_updates))
        {
            self.upload_solid_updates(queue, solid_updates);
        }
        for patch in patches {
            let region = patch.region;
            let window = wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: region.x,
                    y: region.y,
                    z: 0,
                },
                ..self.texture.as_image_copy()
            };
            let patch_source = patch.texture.as_image_copy();
            let (source, destination) = if patch.restore {
                (patch_source, window)
            } else {
                (window, patch_source)
            };
            encoder.copy_texture_to_texture(source, destination, patch.texture.size());
        }
        if target.usage().contains(wgpu::TextureUsages::COPY_DST) {
            encoder.copy_texture_to_texture(
                self.texture.as_image_copy(),
                target.as_image_copy(),
                target.size(),
            );
        } else {
            let format = target.format();
            let transfer_pipeline = &mut self.blitter;
            if transfer_pipeline
                .as_ref()
                .is_some_and(|blitter| blitter.format != format)
            {
                *transfer_pipeline = None;
            }
            let blitter =
                transfer_pipeline.get_or_insert_with(|| WindowBlitter::new(device, format));
            let source = self
                .transfer_source
                .get_or_insert_with(|| blitter.bind_source(device, &self.texture));
            blitter.copy(&mut encoder, source, target);
        }
        encoder.finish()
    }
}
