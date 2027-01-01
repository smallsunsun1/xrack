//! Implement the renderer interface and manage image storage.

use super::*;

impl Renderer for WGPURenderer {
    type Image = Image;
    type NativeTexture = wgpu::Texture;
    type ExternalTexture = wgpu::ExternalTexture;
    type RenderOutput = WGPURenderOutput;
    type CommandBuffer = Option<wgpu::CommandBuffer>;

    fn set_size(&mut self, _width: u32, _height: u32, _dpi: f32) {}

    fn render(
        &mut self,
        output: impl Into<Self::RenderOutput>,
        images: &mut ImageStore<Image>,
        verts: &[crate::renderer::Vertex],
        mut commands: Vec<crate::renderer::Command>,
    ) -> Self::CommandBuffer {
        #[cfg(not(target_family = "wasm"))]
        if self.worker.is_some() {
            return self.render_frame(output, images, &mut verts.to_vec(), &mut commands);
        }
        self.encode_canvas(output.into(), images, verts, &mut commands)
    }

    fn accepts_glyph_instances(&self) -> bool {
        self.direct_streams
    }

    fn accepts_color_instances(&self) -> bool {
        self.color_instances
    }

    fn accepts_quads(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.worker.is_some()
        }
        #[cfg(target_family = "wasm")]
        {
            false
        }
    }

    fn render_frame(
        &mut self,
        output: impl Into<Self::RenderOutput>,
        images: &mut ImageStore<Image>,
        verts: &mut Vec<crate::renderer::Vertex>,
        commands: &mut Vec<crate::renderer::Command>,
    ) -> Self::CommandBuffer {
        #[cfg(not(target_family = "wasm"))]
        if let Some(worker) = &self.worker {
            let defer = std::mem::take(&mut self.window_flush);
            if commands.is_empty() {
                return None;
            }
            let packet = worker::CanvasPacket {
                slot: worker.slot,
                stats: worker.stats.clone(),
                output: output.into(),
                images: images.snapshot(),
                vertices: if defer {
                    worker.exchange_vertices(verts)
                } else {
                    std::mem::take(verts)
                },
                commands: std::mem::take(commands),
                uploads: std::mem::take(&mut self.pending_copies),
                expired: std::mem::take(&mut self.expired),
                slicing: self.slicing,
                timing: crate::renderer::timing::snapshot(),
            };
            if defer {
                self.window_packet = Some(packet);
                return None;
            }
            let reply = worker.render(packet);
            self.last_frame_slices = reply.slices;
            *verts = reply.vertices;
            *commands = reply.commands;
            return reply.buffer;
        }
        self.encode_canvas(output.into(), images, verts, commands)
    }

    fn alloc_image(&mut self, info: crate::ImageInfo) -> Result<Self::Image, crate::ErrorKind> {
        Ok(Image {
            texture: Texture::Internal(self.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: info.width() as u32,
                    height: info.height() as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: mip_level_count(&info),
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: match info.format() {
                    crate::PixelFormat::Rgb8 => wgpu::TextureFormat::Rgba8Unorm,
                    crate::PixelFormat::Rgba8 => wgpu::TextureFormat::Rgba8Unorm,
                    crate::PixelFormat::Gray8 => wgpu::TextureFormat::R8Unorm,
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })),
            info,
            owned: true,
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            flushes_at_alloc: self.flush_count,
        })
    }

    fn create_image_from_native_texture(
        &mut self,
        native_texture: Self::NativeTexture,
        info: crate::ImageInfo,
    ) -> Result<Self::Image, crate::ErrorKind> {
        Ok(Image {
            texture: Texture::Internal(native_texture),
            info,
            owned: false,
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            flushes_at_alloc: self.flush_count,
        })
    }

    fn create_image_from_external_texture(
        &mut self,
        external_texture: Self::ExternalTexture,
        info: crate::ImageInfo,
    ) -> Result<Self::Image, crate::ErrorKind> {
        Ok(Image {
            texture: Texture::External(external_texture),
            info,
            owned: false,
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            flushes_at_alloc: self.flush_count,
        })
    }

    #[expect(
        clippy::expect_used,
        reason = "The staging alignment is taken from nonzero GPU alignment constants."
    )]
    fn update_image(
        &mut self,
        image: &mut Self::Image,
        data: crate::ImageSource,
        x: usize,
        y: usize,
    ) -> Result<(), crate::ErrorKind> {
        use rgb::ComponentBytes;

        data.check_update(&image.info, x, y)?;

        let converted_rgba;
        let (bytes, bpp) = match data {
            crate::ImageSource::Rgb(img) => {
                converted_rgba = img
                    .pixels()
                    .map(|rgb| rgb::Rgba {
                        r: rgb.r,
                        g: rgb.g,
                        b: rgb.b,
                        a: 255,
                    })
                    .collect::<Vec<_>>();
                (converted_rgba.as_bytes(), 4)
            }
            crate::ImageSource::Rgba(img) => (img.buf().as_bytes(), 4),
            crate::ImageSource::Gray(img) => (img.buf().as_bytes(), 1),
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            crate::ImageSource::HtmlImageElement(element) => {
                let size = data.dimensions();
                // WebGPU copies from the natural size, so attribute sizes would overflow or crop the rect.
                let resized = element.width() != element.natural_width()
                    || element.height() != element.natural_height();
                let source = if resized {
                    wgpu::ExternalImageSource::HTMLCanvasElement(rasterize_to_canvas(
                        element, size,
                    )?)
                } else {
                    wgpu::ExternalImageSource::HTMLImageElement(element.clone())
                };
                return self.copy_external_image(image, source, size, x, y);
            }
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            crate::ImageSource::HtmlCanvasElement(element) => {
                let source = wgpu::ExternalImageSource::HTMLCanvasElement(element.clone());
                return self.copy_external_image(image, source, data.dimensions(), x, y);
            }
        };

        if let Texture::Internal(texture) = &image.texture {
            // An image without mip levels is copied at the start of the next frame's own command buffer,
            // every upload in the order it was made, so that a frame draws the image as it was when the frame
            // was flushed: from staging the belt reuses, or, for an upload larger than a chunk, from a buffer of
            // its own, which the belt would keep once recalled. write_texture would copy an upload before every
            // one staged before it. An image with mip levels keeps write_texture: the levels are generated
            // from it at once; so does a caller's texture (`create_image_from_native_texture`), which takes the
            // caller's own writes through the queue and may be destroyed by the caller. With slicing on, frames
            // are submitted during their flush and upload through the queue, as they did before (see
            // `SubmissionSlicing`).
            let size = data.dimensions();
            if self.stages_uploads(image) {
                let row = bpp as u64 * size.width as u64;
                let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as u64;
                let padded = row.div_ceil(align) * align;
                let total = padded * size.height as u64;
                let Some(bytes_needed) = wgpu::BufferSize::new(total) else {
                    return Ok(());
                };
                #[cfg(not(target_family = "wasm"))]
                if self.worker.is_some() {
                    self.pending_copies.push(PendingCopy {
                        source: CopySource::Pixels {
                            bytes: bytes.into(),
                            row: row as u32,
                            padded: padded as u32,
                        },
                        texture: texture.clone(),
                        origin: [x as u32, y as u32],
                        size: [size.width as u32, size.height as u32],
                    });
                    return Ok(());
                }
                let write = |mut view: wgpu::BufferViewMut| {
                    let (row, padded) = (row as usize, padded as usize);
                    for (line, source) in bytes.chunks_exact(row).take(size.height).enumerate() {
                        view.slice(line * padded..line * padded + row)
                            .copy_from_slice(source);
                    }
                };
                let staged = (total <= STAGING_CHUNK_BYTES)
                    .then(|| {
                        let slice = self.staging_belt.allocate(
                            bytes_needed,
                            wgpu::BufferSize::new(align).expect("not zero"),
                        );
                        let view = slice.get_mapped_range_mut().ok()?;
                        write(view);
                        Some((slice.buffer().clone(), slice.offset()))
                    })
                    .flatten();
                let (buffer, offset) = match staged {
                    Some(staged) => staged,
                    None => {
                        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("XRack painter image upload"),
                            size: total,
                            usage: wgpu::BufferUsages::COPY_SRC,
                            mapped_at_creation: true,
                        });
                        let view = buffer.get_mapped_range_mut(..).map_err(|error| {
                            crate::ErrorKind::GeneralError(format!(
                                "mapping an image upload: {error}"
                            ))
                        })?;
                        write(view);
                        buffer.unmap();
                        (buffer, 0)
                    }
                };
                self.pending_copies.push(PendingCopy {
                    source: CopySource::Buffer {
                        buffer,
                        offset,
                        bytes_per_row: padded as u32,
                    },
                    texture: texture.clone(),
                    origin: [x as u32, y as u32],
                    size: [size.width as u32, size.height as u32],
                });
                return Ok(());
            }
            self.submit_pending_copies_of(texture);
            let mut target = texture.as_image_copy();
            target.origin.x = x as _;
            target.origin.y = y as _;

            self.queue.write_texture(
                target,
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpp * data.dimensions().width as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: data.dimensions().width as _,
                    height: data.dimensions().height as _,
                    depth_or_array_layers: 1,
                },
            );
            self.generate_mipmaps(texture);
        }
        Ok(())
    }

    fn delete_image(&mut self, image: Self::Image, id: crate::ImageId) {
        #[cfg(not(target_family = "wasm"))]
        if self.worker.is_some() {
            self.expired.push((id, image.clone()));
        }
        self.draw_bindings.forget(id);
        if let Texture::Internal(texture) = &image.texture {
            self.stencil_buffer_for_textures.remove(texture);
        }
        drop(image);
    }

    fn max_texture_size(&self) -> usize {
        self.device.limits().max_texture_dimension_2d as usize
    }

    fn transient_image_cost(&self, info: crate::ImageInfo) -> usize {
        wgpu_transient_image_cost(info)
    }

    fn screenshot(&mut self) -> Result<imgref::ImgVec<rgb::RGBA8>, crate::ErrorKind> {
        return Err(crate::ErrorKind::UnsupportedOperation);
    }
}

fn wgpu_transient_image_cost(info: crate::ImageInfo) -> usize {
    let color_bytes = match info.format() {
        crate::PixelFormat::Gray8 => 1,
        crate::PixelFormat::Rgb8 | crate::PixelFormat::Rgba8 => 4,
    };
    // Color plus the target's Stencil8 attachment. Gaussian blur scratch is
    // a separate transient image and is charged independently.
    info.width()
        .saturating_mul(info.height())
        .saturating_mul(color_bytes + 1)
}
