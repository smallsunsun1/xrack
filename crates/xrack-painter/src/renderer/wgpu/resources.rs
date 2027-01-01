//! Create and share device resources, including warmed overlay pipelines.

use super::*;

/// Evicts the entries whose `last_used` flush is oldest until at most `capacity` remain, but none used within the
/// last `recent_flushes` flushes: a frame that binds more states than that keeps them all.
pub(super) fn evict_least_recently_used<K: Clone + Eq + std::hash::Hash, V>(
    cache: &mut HashMap<K, V>,
    flush: u64,
    capacity: usize,
    recent_flushes: u64,
    last_used: impl Fn(&V) -> u64,
) {
    if cache.len() <= capacity {
        return;
    }
    let excess = cache.len() - capacity;
    let mut unused: Vec<(u64, K)> = cache
        .iter()
        .filter(|(_, value)| flush.saturating_sub(last_used(value)) > recent_flushes)
        .map(|(key, value)| (last_used(value), key.clone()))
        .collect();
    unused.sort_unstable_by_key(|&(stamp, _)| stamp);
    for (_, key) in unused.into_iter().take(excess) {
        cache.remove(&key);
    }
}

impl WGPURenderer {
    /// Return at most one background job per output format. Only immutable
    /// device objects cross the thread boundary. The render thread remains
    /// the sole owner of the pipeline cache and never waits for this job.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn prepare_overlay_pipelines(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> Option<Box<dyn FnOnce() + Send + 'static>> {
        if self
            .overlay_warmup
            .as_ref()
            .is_some_and(|p| p.format == format)
        {
            return None;
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(worker) = &self.worker {
            // Warm the worker's own layouts and shader, not a second set
            // created by the GUI-side resource front end.
            self.overlay_warmup = Some(OverlayWarmup { format, rx: None });
            return Some(worker.prepare_overlay(format));
        }
        let mut keys = Vec::new();
        for stencil in [true, false] {
            for (program, topology) in [
                (DrawProgram::AtlasInstances, atlas_topology()),
                (
                    DrawProgram::DisplayImage,
                    wgpu::PrimitiveTopology::TriangleList,
                ),
                (
                    DrawProgram::DisplayImage,
                    wgpu::PrimitiveTopology::TriangleStrip,
                ),
                (
                    DrawProgram::MaskLayer,
                    wgpu::PrimitiveTopology::TriangleList,
                ),
                (
                    DrawProgram::MaskLayer,
                    wgpu::PrimitiveTopology::TriangleStrip,
                ),
            ] {
                if program == DrawProgram::DisplayImage && !fast_display_image() {
                    continue;
                }
                let mut key = PipelineState::new(
                    Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    StencilTest::Disabled,
                    format,
                    false,
                    topology,
                    Some(wgpu::Face::Back),
                    stencil,
                );
                key.program = program;
                if !self.pipeline_cache.borrow().contains_key(&key) {
                    keys.push(key);
                }
            }
        }
        if std::env::var_os("XRACK_PAINT_PREWARM").is_none_or(|v| v != "0") {
            let existing = self.pipeline_cache.borrow();
            // Isolated layers are RGBA8 even with a BGRA drawable. The
            // auxiliary canvas also treats its own target as a screen,
            // which uses a different vertex entry point. Compile both
            // orientations against the real destination formats.
            let mut formats = vec![format];
            if format != wgpu::TextureFormat::Rgba8Unorm {
                formats.push(wgpu::TextureFormat::Rgba8Unorm);
            }
            for target in formats {
                for key in PipelineState::overlay_paint(target) {
                    for render_to_texture in [true, false] {
                        let mut candidate = key.clone();
                        candidate.render_to_texture = render_to_texture;
                        if !existing.contains_key(&candidate) {
                            keys.push(candidate);
                        }
                    }
                }
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.overlay_warmup = Some(OverlayWarmup {
            format,
            rx: Some(rx),
        });
        if keys.is_empty() {
            return None;
        }
        let device = self.device.clone();
        let shader = self.shader_module.as_ref().clone();
        let layout = self.draw_layouts[0].pipeline.clone();
        Some(Box::new(move || {
            let trace = std::env::var_os("XRACK_PIPELINE_TRACE").is_some();
            for key in keys {
                let start = trace.then(std::time::Instant::now);
                let pipeline = key.materialize(&device, &layout, &shader);
                if let Some(start) = start {
                    eprintln!(
                        "painter prewarm format={:?} program={:?} offscreen={} us={}",
                        key.color_target_state.format,
                        key.program,
                        key.render_to_texture,
                        start.elapsed().as_micros()
                    );
                }
                if tx.send((key, pipeline)).is_err() {
                    break;
                }
            }
        }))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn publish_overlay_pipelines(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(warmup) = &mut self.overlay_warmup else {
            return;
        };
        let Some(rx) = &warmup.rx else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok((key, pipeline)) => {
                    // First use can race the worker. Keep the in-use object.
                    self.pipeline_cache
                        .borrow_mut()
                        .entry(key)
                        .or_insert(CachedPipeline {
                            pipeline,
                            last_used: self.flush_count,
                        });
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    warmup.rx = None;
                    break;
                }
            }
        }
    }

    /// Creates a new renderer for the device.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let module = wgpu::ShaderModuleDescriptor {
            label: Some("XRack painter"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shader.wgsl"),
                    "\n",
                    include_str!("filters.wgsl")
                )
                .into(),
            ),
        };
        let shader_module = device.cached_shader_module(module);

        let texture_descriptor = wgpu::TextureDescriptor {
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            label: None,
            view_formats: &[],
        };
        // A dynamic offset must be a multiple of this, usually 256.
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(1);
        let uniform_stride = UNIFORM_BYTES.div_ceil(alignment) * alignment;

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(UNIFORM_BUFFER_LABEL),
            size: MIN_UNIFORM_SLOTS * uniform_stride,
            usage: UNIFORM_BUFFER_USAGE,
            mapped_at_creation: false,
        });
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(VERTEX_BUFFER_LABEL),
            size: MIN_VERTEX_BYTES,
            usage: VERTEX_BUFFER_USAGE,
            mapped_at_creation: false,
        });

        let empty_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("empty"),
            view_formats: &[],
            ..texture_descriptor
        });

        queue.write_texture(
            empty_texture.as_image_copy(),
            &[255, 0, 0, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            wgpu::Extent3d::default(),
        );

        let viewport_bind_group_layout =
            device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Bind Group Layout for Viewport uniform"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let draw_layouts =
            [false, true].map(|mask| DrawLayout::new(&device, &viewport_bind_group_layout, mask));

        let fan_index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(FAN_INDEX_LABEL),
            size: MIN_VERTEX_BYTES,
            usage: FAN_INDEX_USAGE,
            mapped_at_creation: false,
        });

        Self::from_resources(
            device,
            queue,
            CanvasResources {
                shader: shader_module,
                empty: empty_texture.create_view(&Default::default()),
                uniform_buffer,
                uniform_stride,
                vertex_buffer,
                fan_index_buffer,
                viewport_layout: viewport_bind_group_layout,
                draw_layouts,
            },
        )
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn resources(&self) -> CanvasResources {
        CanvasResources {
            shader: self.shader_module.as_ref().clone(),
            empty: self.empty_texture_view.clone(),
            uniform_buffer: self.uniform_buffer.clone(),
            uniform_stride: self.uniform_stride,
            vertex_buffer: self.vertex_buffer.clone(),
            fan_index_buffer: self.fan_index_buffer.clone(),
            viewport_layout: self.viewport_bind_groups.layout.clone(),
            draw_layouts: self.draw_layouts.clone(),
        }
    }

    pub(super) fn from_resources(
        device: wgpu::Device,
        queue: wgpu::Queue,
        resources: CanvasResources,
    ) -> Self {
        let CanvasResources {
            shader,
            empty,
            uniform_buffer,
            uniform_stride,
            vertex_buffer,
            fan_index_buffer,
            viewport_layout,
            draw_layouts,
        } = resources;
        // On unified memory a mapped belt allocation can be the final
        // vertex/index/uniform buffer. Each chunk is returned to the pool
        // only when the submission that last used it has completed.
        let backend = device.adapter_info().backend;
        let direct_streams = device
            .features()
            .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
            && backend == wgpu::Backend::Metal
            && std::env::var_os("XRACK_DIRECT_STREAMS").is_none_or(|s| s != "0");
        // The strip shader only needs an ordinary instance vertex buffer.
        // Discrete GPUs keep the staging copy and transfer two corners per
        // sprite. Glyph pages still require the direct stream path.
        let color_instances =
            direct_streams || matches!(backend, wgpu::Backend::Vulkan | wgpu::Backend::Dx12);
        let mut belt_usage = wgpu::BufferUsages::COPY_SRC;
        if direct_streams {
            belt_usage |= wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::INDEX
                | wgpu::BufferUsages::UNIFORM;
        }
        Self {
            #[cfg(not(target_family = "wasm"))]
            worker: None,
            #[cfg(not(target_family = "wasm"))]
            window_flush: false,
            #[cfg(not(target_family = "wasm"))]
            window_packet: None,
            #[cfg(not(target_family = "wasm"))]
            expired: Vec::new(),
            retained_vertices: Default::default(),
            subtrees: Default::default(),
            staging_belt: wgpu::util::StagingBelt::new_with_buffer_usages(
                device.clone(),
                STAGING_CHUNK_BYTES,
                belt_usage,
            ),
            direct_streams,
            color_instances,
            retained_paint: None,
            uploads: StreamUploads::default(),
            pending_copies: Vec::new(),
            device,
            queue,

            shader_module: Rc::new(shader),
            screen_view: [0.0, 0.0],
            empty_texture_view: empty,
            sampler_cache: Rc::new(RefCell::new(HashMap::new())),
            uniform_buffer,
            uniform_stride,
            vertex_buffer,
            fan_indices: FanIndices::default(),
            fan_index_buffer,
            screen_stencil: TargetStencil::default(),
            stencil_buffer_for_textures: HashMap::new(),
            viewport_bind_groups: ViewportBindGroups::new(viewport_layout),
            draw_bindings: Default::default(),
            draw_layouts,
            pipeline_cache: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            overlay_warmup: None,
            slicing: None,
            last_frame_slices: Vec::new(),
            mipmaps: None,
            flush_count: 0,
            render_target_reader: RenderTargetReader::default(),
        }
    }
}
