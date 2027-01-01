//! Allocate opacity atlas regions and pack composited images.

use super::*;

impl WindowOpacityAtlas {
    pub(super) fn image(device: &wgpu::Device, edge: u32) -> Rc<CachedLayerImage> {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack compositor opacity atlas"),
            size: wgpu::Extent3d {
                width: edge,
                height: edge,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Rc::new(CachedLayerImage {
            texture,
            binding: OnceCell::new(),
        })
    }

    pub(super) fn new(device: &wgpu::Device, edge: u32, frame: u64) -> Self {
        Self {
            image: Self::image(device, edge),
            packing: Atlas::new(edge as usize, edge as usize),
            tiles: HashMap::new(),
            retained: Vec::new(),
            last_frame: frame,
            grow_next_frame: false,
            canvas_image: None,
        }
    }

    pub(super) fn bytes(edge: u32) -> u64 {
        u64::from(edge) * u64::from(edge) * 4
    }

    pub(super) fn take_dead_slot(
        &mut self,
        width: u32,
        height: u32,
        frame: u64,
    ) -> Option<([u32; 2], [u32; 2])> {
        let key = self
            .tiles
            .iter()
            .filter(|(_, tile)| {
                tile.last_frame != frame
                    && tile.source.strong_count() == 0
                    && width <= tile.slot[0]
                    && height <= tile.slot[1]
            })
            .min_by_key(|(_, tile)| u64::from(tile.slot[0]) * u64::from(tile.slot[1]))
            .map(|(key, _)| *key)?;
        self.tiles.remove(&key).map(|tile| (tile.origin, tile.slot))
    }

    pub(super) fn tile(
        &mut self,
        source: &Rc<CachedLayerImage>,
        device: &wgpu::Device,
        encoder: &mut Option<wgpu::CommandEncoder>,
        frame: u64,
    ) -> Option<[u32; 2]> {
        let key = Rc::as_ptr(source);
        if let Some(tile) = self.tiles.get_mut(&key) {
            tile.last_frame = frame;
            return Some(tile.origin);
        }
        let width = source.texture.width();
        let height = source.texture.height();
        let allocation = (self.tiles.len() < MAX_LAYERS)
            .then(|| {
                self.packing
                    .add_rect((width + 2) as usize, (height + 2) as usize)
            })
            .flatten()
            .map(|(x, y)| ([x as u32 + 1, y as u32 + 1], [width, height]));
        let (origin, slot) = allocation
            .or_else(|| self.take_dead_slot(width, height, frame))
            .or_else(|| {
                self.grow_next_frame |= !self.retained.is_empty()
                    && self.tiles.len() < MAX_LAYERS
                    && self.image.texture.width() < MAX_OPACITY_ATLAS_EDGE;
                None
            })?;
        let encoder = encoder.get_or_insert_with(|| {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("XRack compositor atlas copies"),
            })
        });
        // Replicate the edge texels into the gutter so bilinear sampling
        // matches the source texture's clamp-to-edge sampler.
        let spans = |start, extent| {
            [
                (0, start - 1, 1),
                (0, start, extent),
                (extent - 1, start + extent, 1),
            ]
        };
        for (sy, dy, height) in spans(origin[1], height) {
            for (sx, dx, width) in spans(origin[0], width) {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &source.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: sx, y: sy, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.image.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: dx, y: dy, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        self.tiles.insert(
            key,
            WindowAtlasTile {
                source: Rc::downgrade(source),
                origin,
                slot,
                last_frame: frame,
            },
        );
        Some(origin)
    }
}

impl Renderer {
    pub(crate) fn grow_window_opacity_atlas(&mut self) {
        let cache = &mut self.retained_layers;
        if cache.opacity_atlas_disabled
            || !cache
                .window_opacity_atlas
                .as_ref()
                .is_some_and(|atlas| atlas.grow_next_frame)
        {
            return;
        }
        let budget = cache.budget.saturating_sub(cache.resident_bytes());
        let Some(atlas) = &mut cache.window_opacity_atlas else {
            return;
        };
        atlas.grow_next_frame = false;
        let old = &atlas.image.texture;
        let limit = MAX_OPACITY_ATLAS_EDGE.min(self.device.limits().max_texture_dimension_2d);
        let Some(edge) = [MAX_WINDOW_ATLAS_EDGE, limit].into_iter().find(|&edge| {
            old.width() < edge && edge <= limit && WindowOpacityAtlas::bytes(edge) <= budget
        }) else {
            return;
        };
        let image = WindowOpacityAtlas::image(&self.device, edge);
        let encoder = self.custom_encoder.get_or_insert_with(|| {
            self.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("XRack compositor atlas growth"),
                })
        });
        // Grow before collecting the frame's layers so all UVs use the new
        // texture size. Existing allocations keep their pixel coordinates.
        encoder.copy_texture_to_texture(
            old.as_image_copy(),
            image.texture.as_image_copy(),
            old.size(),
        );
        atlas.packing.expand(edge as usize, edge as usize);
        if let Some(previous) = atlas.canvas_image.take() {
            self.canvas.delete_image(previous);
        }
        atlas.image = image;
    }

    pub(crate) fn pack_composited_opacity_layers(&mut self, layers: &mut [WindowLayer]) {
        fn source<'a>(
            layer: &'a WindowLayer,
            transient: Option<&Rc<CachedLayerImage>>,
        ) -> Option<&'a Rc<CachedLayerImage>> {
            let WindowLayerSource::Texture(image) = &layer.source else {
                return None;
            };
            let texture = &image.texture;
            (!layer.surface_only
                && transient.is_none_or(|transient| !Rc::ptr_eq(transient, image))
                && texture.format() == wgpu::TextureFormat::Rgba8Unorm
                && texture.usage().contains(wgpu::TextureUsages::COPY_SRC)
                && texture.width() + 2 <= MIN_WINDOW_ATLAS_EDGE
                && texture.height() + 2 <= MIN_WINDOW_ATLAS_EDGE)
                .then_some(image)
        }

        let cache = &mut self.retained_layers;
        if cache.opacity_atlas_disabled {
            return;
        }
        let transient = cache
            .opacity_atlas
            .as_ref()
            .and_then(|atlas| atlas.composited.get());
        if let Some(atlas) = &mut cache.window_opacity_atlas
            && atlas.retained.is_empty()
            && !atlas.tiles.is_empty()
            && atlas
                .tiles
                .values()
                .all(|tile| tile.source.strong_count() == 0)
        {
            atlas.tiles.clear();
            let edge = atlas.image.texture.width() as usize;
            atlas.packing.reset(edge, edge);
        }
        if cache.window_opacity_atlas.is_none() {
            let mut demand = OpacityDemand::default();
            let mut sources = HashSet::new();
            for image in layers.iter().filter_map(|layer| source(layer, transient)) {
                if sources.insert(Rc::as_ptr(image)) {
                    demand.record(image.texture.width() + 2, image.texture.height() + 2);
                }
            }
            if demand.groups < 2 {
                return;
            }
            let limit = self
                .device
                .limits()
                .max_texture_dimension_2d
                .min(MAX_WINDOW_ATLAS_EDGE);
            let desired = demand.atlas_edge(0, 0, limit).max(MIN_WINDOW_ATLAS_EDGE);
            let available = cache.budget.saturating_sub(cache.resident_bytes());
            let Some(edge) = [desired, MIN_WINDOW_ATLAS_EDGE]
                .into_iter()
                .find(|&edge| edge <= limit && WindowOpacityAtlas::bytes(edge) <= available)
            else {
                return;
            };
            cache.window_opacity_atlas = Some(WindowOpacityAtlas::new(
                &self.device,
                edge,
                cache.frame_number,
            ));
        }
        let Some(atlas) = &mut cache.window_opacity_atlas else {
            return;
        };
        let edge = atlas.image.texture.width() as f32;
        for layer in layers {
            let Some(image) = source(layer, transient) else {
                continue;
            };
            let Some([x, y]) = atlas.tile(
                image,
                &self.device,
                self.custom_encoder.commands(),
                cache.frame_number,
            ) else {
                continue;
            };
            let [u, v, right, bottom] = layer.uv;
            let width = image.texture.width() as f32;
            let height = image.texture.height() as f32;
            layer.uv = [
                (x as f32 + u * width) / edge,
                (y as f32 + v * height) / edge,
                (x as f32 + right * width) / edge,
                (y as f32 + bottom * height) / edge,
            ];
            layer.source = WindowLayerSource::Texture(atlas.image.clone());
            atlas.last_frame = cache.frame_number;
        }
    }

    #[doc(hidden)]
    pub fn stack_layer_stats(&self) -> LayerStats {
        self.retained_layers.stats
    }

    #[doc(hidden)]
    pub fn set_layer_budget(&mut self, bytes: u64) {
        self.submit_opacity_atlas();
        self.retained_layers.budget = bytes;
        self.retained_layers.clear_images(&mut self.canvas);
        if bytes == 0 {
            self.retained_layers.capture = None;
            self.retained_layers.capture_rectangles = Default::default();
            self.rectangle_batches.reset_capture_canvas();
        }
    }

    #[doc(hidden)]
    pub fn opacity_layer_stats(&self) -> LayerStats {
        self.retained_layers.opacity_stats
    }

    #[doc(hidden)]
    pub fn set_opacity_atlas_enabled(&mut self, enabled: bool) {
        self.retained_layers.opacity_atlas_disabled = !enabled;
    }

    /// Compares direct fractional rounded fills with the retained painter.
    #[doc(hidden)]
    pub fn set_direct_rounded_fills_enabled(&mut self, enabled: bool) {
        let _ = enabled;
    }

    pub(crate) fn direct_rounded_fills_enabled(&self) -> bool {
        false
    }

    #[doc(hidden)]
    pub fn opacity_atlas_stats(&self) -> OpacityAtlasStats {
        self.retained_layers.opacity_atlas_stats
    }

    #[doc(hidden)]
    pub fn opacity_atlas_extent(&self) -> Option<u32> {
        self.retained_layers
            .opacity_atlas
            .as_ref()
            .map(|atlas| atlas.texture.width())
    }

    #[doc(hidden)]
    pub fn set_opacity_tile_sharing_enabled(&mut self, enabled: bool) {
        self.retained_layers.opacity_tile_sharing = enabled;
    }

    #[doc(hidden)]
    pub fn set_hinted_layer_sharing_enabled(&mut self, enabled: bool) {
        self.retained_layers.hinted_layer_sharing = enabled;
    }

    #[doc(hidden)]
    pub fn shadow_mask_stats(&self) -> LayerStats {
        self.retained_layers.shadow_mask_stats
    }

    pub(super) fn create_opacity_atlas(&mut self, edge: u32) {
        let bytes = u64::from(edge) * u64::from(edge) * 4;
        if bytes > self.opacity_atlas_replacement_budget() {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack transient opacity atlas"),
            size: wgpu::Extent3d {
                width: edge,
                height: edge,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let edge = edge as usize;
        let info = ImageInfo::new(
            ImageFlags::PREMULTIPLIED | ImageFlags::NEAREST,
            edge,
            edge,
            PixelFormat::Rgba8,
        );
        let Ok(image) = self
            .canvas
            .create_image_from_native_texture(texture.clone(), info)
        else {
            return;
        };
        self.retained_layers.clear_opacity_atlas(&mut self.canvas);
        self.retained_layers.opacity_atlas = Some(OpacityAtlas {
            image,
            texture,
            slots: Atlas::new(edge, edge),
            allocations: Vec::new(),
            tiles: Vec::new(),
            previous_tiles: Vec::new(),
            composited: OnceCell::new(),
            pending: false,
            cleared: false,
            last_frame: self.retained_layers.frame_number,
        });
    }

    pub(crate) fn submit_opacity_atlas(&mut self) {
        let opacity = self.take_opacity_atlas_commands();
        if opacity.iter().any(Option::is_some) {
            xrack_runtime::update_profile::submit_gpu();
            let rounded = self.rectangle_batches.take_rounded_commands();
            use crate::render_graph::{Stage, Submission};
            let [source, mask] = opacity;
            Submission::default()
                .set(Stage::Rounded, rounded)
                .set(Stage::OpacitySource, source)
                .set(Stage::Opacity, mask)
                .submit(&self.queue);
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn sync_capture_worker(&mut self) {
        if let Some((capture, _)) = &mut self.retained_layers.capture {
            capture
                .renderer_mut()
                .share_render_thread(self.canvas.renderer());
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn take_opacity_packet(
        &mut self,
    ) -> (
        Option<crate::image::image_coverage::CoverageDraw>,
        Option<xrack_painter::renderer::CanvasPacket>,
    ) {
        let Some((atlas, (canvas, images))) = self
            .retained_layers
            .opacity_atlas
            .as_mut()
            .zip(self.retained_layers.capture.as_mut())
        else {
            return (None, None);
        };
        if !std::mem::take(&mut atlas.pending) {
            return (None, None);
        }
        let coverage = images.prepare_coverage();
        canvas.renderer_mut().arm_window_flush();
        let inline = canvas.flush_to_output(&atlas.texture);
        debug_assert!(inline.is_none());
        let packet = canvas.renderer_mut().take_window_packet();
        images.end_frame(canvas);
        self.retained_layers.opacity_atlas_stats.submissions += 1;
        (coverage, packet)
    }

    pub(crate) fn take_opacity_atlas_commands(&mut self) -> [Option<wgpu::CommandBuffer>; 2] {
        let Some((atlas, (canvas, images))) = self
            .retained_layers
            .opacity_atlas
            .as_mut()
            .zip(self.retained_layers.capture.as_mut())
        else {
            return [None, None];
        };
        if !atlas.pending {
            return [None, None];
        }
        atlas.pending = false;
        let coverage = images.encode_coverage(&self.device, &self.queue);
        let commands = canvas.flush_to_output(&atlas.texture);
        images.end_frame(canvas);
        self.retained_layers.opacity_atlas_stats.submissions += 1;
        [coverage, commands]
    }
}
