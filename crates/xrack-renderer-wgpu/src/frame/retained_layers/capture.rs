//! Budget and record offscreen captures and stack layer images.

use super::*;

pub(super) fn capture_bytes(width: u32, height: u32, format: wgpu::TextureFormat) -> u64 {
    let texel_bytes = match format {
        wgpu::TextureFormat::Rgba16Float => 8,
        wgpu::TextureFormat::R16Float => 2,
        _ => 4,
    };
    (u64::from(width) * u64::from(height)).saturating_mul(texel_bytes)
}

impl CapturedTexture {
    pub(super) fn allocate(
        device: &wgpu::Device,
        physical: Rect,
        scale: f32,
        format: wgpu::TextureFormat,
        budget: u64,
    ) -> Option<Self> {
        let Rect { width, height, .. } = physical;
        let limit = device.limits().max_texture_dimension_2d as f32;
        if !(width > 0.0 && width <= limit && height > 0.0 && height <= limit) {
            return None;
        }
        let (width, height) = (width as u32, height as u32);
        let bytes = capture_bytes(width, height, format);
        if bytes > budget {
            return None;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack retained layer"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Some(Self {
            texture,
            bounds: logical_bounds(physical, scale),
            bytes,
        })
    }

    pub(super) fn register(
        &self,
        canvas: &mut Canvas<WGPURenderer>,
        flags: ImageFlags,
    ) -> Option<Raster> {
        let info = ImageInfo::new(
            ImageFlags::PREMULTIPLIED | flags,
            self.texture.width() as usize,
            self.texture.height() as usize,
            PixelFormat::Rgba8,
        );
        let image = canvas
            .create_image_from_native_texture(self.texture.clone(), info)
            .ok()?;
        Some(Raster {
            image,
            bounds: self.bounds,
            bytes: self.bytes,
        })
    }
}

impl Renderer {
    pub(super) fn stack_layer_image(
        &mut self,
        page: &Rc<(Node, LayoutNode)>,
        bounds: Rect,
        frame: PaintFrame<'_>,
    ) -> Result<Option<Raster>, String> {
        let page_ref = Rc::downgrade(page);
        if let Some(layer) = self.retained_layers.layers.iter().find(|layer| {
            layer.page.ptr_eq(&page_ref)
                && layer.bounds == bounds
                && layer.scale == frame.scale
                && layer.palette == frame.theme
        }) {
            self.retained_layers.stats.reused += 1;
            return Ok(Some(layer.raster));
        }
        let Some(raster) = self.capture_layer(
            bounds,
            frame.scale,
            wgpu::TextureFormat::Rgba8Unorm,
            ImageFlags::empty(),
            |renderer| renderer.paint(&page.0, &page.1, &mut Vec::new(), frame, false),
        )?
        else {
            return Ok(None);
        };
        self.retained_layers.layers.push(Layer {
            page: page_ref,
            raster,
            bounds,
            scale: frame.scale,
            palette: frame.theme,
        });
        self.retained_layers.stats.rasterized += 1;
        Ok(Some(raster))
    }

    pub(crate) fn capture_layer(
        &mut self,
        bounds: Rect,
        scale: f32,
        format: wgpu::TextureFormat,
        flags: ImageFlags,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<Raster>, String> {
        Ok(self
            .capture_texture(bounds, scale, format, draw)?
            .and_then(|texture| texture.register(&mut self.canvas, flags)))
    }

    /// Capture pre-aligned pixels without rounding a logical rectangle again.
    pub(crate) fn capture_layer_pixels(
        &mut self,
        physical: Rect,
        scale: f32,
        format: wgpu::TextureFormat,
        flags: ImageFlags,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<Raster>, String> {
        Ok(self
            .capture_device_texture_with_format(physical, scale, format, draw)?
            .and_then(|texture| texture.register(&mut self.canvas, flags)))
    }

    pub(super) fn capture_texture(
        &mut self,
        bounds: Rect,
        scale: f32,
        format: wgpu::TextureFormat,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<CapturedTexture>, String> {
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return Ok(None);
        }
        self.capture_device_texture_with_format(device_bounds(bounds, scale), scale, format, draw)
    }

    pub(super) fn capture_device_texture(
        &mut self,
        physical: Rect,
        scale: f32,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<CapturedTexture>, String> {
        self.capture_device_texture_with_format(
            physical,
            scale,
            wgpu::TextureFormat::Rgba8Unorm,
            draw,
        )
    }

    pub(super) fn capture_device_texture_with_format(
        &mut self,
        physical: Rect,
        scale: f32,
        format: wgpu::TextureFormat,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<CapturedTexture>, String> {
        let mut budget = self
            .retained_layers
            .budget
            .saturating_sub(self.retained_layers.resident_bytes());
        if !self.retained_layers.hinted_history.is_empty()
            && (self.retained_capture_slots() == 0
                || capture_bytes(physical.width as u32, physical.height as u32, format) > budget)
        {
            self.retained_layers.clear_hinted_history(&mut self.canvas);
            budget = self
                .retained_layers
                .budget
                .saturating_sub(self.retained_layers.resident_bytes());
        }
        if self.retained_capture_slots() == 0 {
            return Ok(None);
        }
        self.capture_in_budget(physical, scale, format, budget, draw)
    }

    fn capture_in_budget(
        &mut self,
        physical: Rect,
        scale: f32,
        format: wgpu::TextureFormat,
        budget: u64,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<CapturedTexture>, String> {
        let Some(texture) =
            CapturedTexture::allocate(&self.device, physical, scale, format, budget)
        else {
            return Ok(None);
        };
        self.submit_opacity_atlas();
        let rendered = self.paint_capture_target(&texture.texture, texture.bounds, scale, draw)?;
        Ok(rendered.map(|()| texture))
    }

    pub(super) fn retained_capture_slots(&self) -> usize {
        MAX_LAYERS.saturating_sub(
            self.retained_layers.layers.len()
                + self.retained_layers.opacity.len()
                + self.retained_layers.alternate_opacity.len()
                + self.retained_layers.hinted_history.len()
                + self.retained_layers.shadow_masks.len()
                + self.retained_layers.window_clip_masks.len(),
        )
    }

    pub(crate) fn available_retained_capture_budget(&self) -> u64 {
        if self.retained_capture_slots() == 0 {
            return 0;
        }
        self.retained_layers
            .budget
            .saturating_sub(self.retained_layers.resident_bytes())
    }

    pub(crate) fn capture_scene_item(
        &mut self,
        bounds: Rect,
        scale: f32,
        previous: Option<&wgpu::Texture>,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<wgpu::Texture>, String> {
        self.capture_admitted_item(bounds, scale, None, previous, draw)
    }

    // Required material inputs already reserved storage in their own
    // working set. Keep them independent from optional retained UI layers.
    pub(crate) fn capture_admitted_item(
        &mut self,
        bounds: Rect,
        scale: f32,
        reserved_bytes: Option<u64>,
        previous: Option<&wgpu::Texture>,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<wgpu::Texture>, String> {
        let physical = device_bounds(bounds, scale);
        if let Some(texture) = previous.filter(|texture| {
            texture.width() == physical.width as u32 && texture.height() == physical.height as u32
        }) {
            return Ok(self
                .paint_capture_target(texture, logical_bounds(physical, scale), scale, draw)?
                .map(|()| texture.clone()));
        }
        let captured = match reserved_bytes {
            Some(bytes) => self.capture_in_budget(
                physical,
                scale,
                wgpu::TextureFormat::Rgba8Unorm,
                bytes,
                draw,
            )?,
            None => self.capture_device_texture(physical, scale, draw)?,
        };
        Ok(captured.map(|captured| captured.texture))
    }

    pub(crate) fn paint_capture_target(
        &mut self,
        texture: &wgpu::Texture,
        bounds: Rect,
        scale: f32,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Option<()>, String> {
        let (width, height) = (texture.width(), texture.height());
        let origin = [(bounds.x * scale).round(), (bounds.y * scale).round()];
        self.with_capture_canvas(|renderer| {
            renderer.canvas.set_size(width, height, scale);
            renderer.canvas.reset();
            renderer
                .canvas
                .clear_rect(0, 0, width, height, Color::rgba(0, 0, 0, 0));
            renderer.canvas.set_transform(&xrack_painter::Transform2D([
                scale, 0.0, 0.0, scale, -origin[0], -origin[1],
            ]));
            renderer.images.begin_frame();
            let result = renderer.with_canvas_pixel_offset(origin, draw);
            renderer.submit_canvas(texture);
            renderer.images.end_frame(&mut renderer.canvas);
            result
        })
    }

    pub(crate) fn with_capture_canvas<T>(
        &mut self,
        draw: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        if self.retained_layers.capturing {
            return Ok(None);
        }
        if self.retained_layers.capture.is_none() {
            let Ok(canvas) = self.create_auxiliary_canvas() else {
                return Ok(None);
            };
            self.retained_layers.capture = Some((canvas, Default::default()));
        }
        let Some(mut capture) = self.retained_layers.capture.take() else {
            return Ok(None);
        };
        self.retained_layers.capturing = true;
        let gradient_origin = self.canvas.gradient_dither_origin();
        std::mem::swap(&mut self.canvas, &mut capture.0);
        std::mem::swap(&mut self.images, &mut capture.1);
        let previous_gradient_origin = self.canvas.set_gradient_dither_origin(gradient_origin);
        let previous_text_context = self.canvas.use_text_context(self.text.context());
        let inline_target = self.inline_target.take();
        let result = draw(self);
        self.inline_target = inline_target;
        if let Some(context) = previous_text_context {
            self.canvas.restore_text_context(context);
        }
        self.canvas
            .set_gradient_dither_origin(previous_gradient_origin);
        std::mem::swap(&mut self.canvas, &mut capture.0);
        std::mem::swap(&mut self.images, &mut capture.1);
        self.retained_layers.capture = Some(capture);
        self.retained_layers.capturing = false;
        result.map(Some)
    }
}
