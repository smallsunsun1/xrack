//! Create renderer devices, request graph features, and initialize caches.

use super::*;

pub(super) fn canvas_renderer(
    instance: &wgpu::Instance,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    backend: wgpu::Backend,
) -> WGPURenderer {
    let _ = backend;
    {
        let _ = instance;
        WGPURenderer::new(device.clone(), queue.clone())
    }
}

impl RenderDevice {
    pub fn gpu_capabilities(&self) -> GpuCapabilities {
        GpuCapabilities::read(&self.adapter, Some(&self.device))
    }
    /// The adapter selected for this device.
    pub fn adapter_info(&self) -> wgpu::AdapterInfo {
        self.adapter.get_info()
    }

    pub async fn request(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, String> {
        Self::request_with_selection(instance, surface, GpuSelection::from_env()?).await
    }
    /// An explicit policy takes precedence over XRACK_GPU_* selection variables.
    pub async fn request_with_selection(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        selection: GpuSelection,
    ) -> Result<Self, String> {
        let compute =
            rdg::adaptive() && std::env::var_os("XRACK_RDG_ASYNC").is_none_or(|v| v != "0");
        Self::request_graph_device(instance, surface, selection, compute).await
    }

    /// The negotiated compute lane shares all requested graphics features.
    /// Unsupported devices run managed kernels on the graphics queue.
    pub fn compute_lane(&self) -> &rdg::ComputeLane {
        &self.compute
    }

    /// Explicitly request compute even when automatic scheduling is disabled.
    pub async fn request_with_compute(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<(Self, rdg::ComputeLane), String> {
        let gpu =
            Self::request_graph_device(instance, surface, GpuSelection::from_env()?, true).await?;
        let lane = gpu.compute.clone();
        Ok((gpu, lane))
    }
    async fn request_graph_device(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        selection: GpuSelection,
        allow: bool,
    ) -> Result<Self, String> {
        let adapter = selection.select(&instance, surface).await?;
        let supported_limits = adapter.limits();
        let browser_gl = cfg!(all(target_arch = "wasm32", target_os = "unknown"))
            && adapter.get_info().backend == wgpu::Backend::Gl;
        let mut required_limits = if browser_gl {
            wgpu::Limits::downlevel_webgl2_defaults()
        } else {
            wgpu::Limits::default()
        }
        .using_resolution(supported_limits.clone());
        // Only the optional long XRS reductions require more than the
        // portable shared-memory budget. This limit reserves no allocation.
        #[cfg(xrg_live)]
        if crate::optimization::setting("XRACK_XRG_BLOOM").as_deref() == Ok("tune") {
            required_limits.max_compute_workgroup_storage_size = supported_limits
                .max_compute_workgroup_storage_size
                .min(48 * 1024);
        }
        // Programmable materials use samplerless loads and share the device's
        // sampled-texture budget with the built-in material and lighting maps.
        required_limits.max_sampled_textures_per_shader_stage = required_limits
            .max_sampled_textures_per_shader_stage
            .max(scene3d::material_texture_limit(
                supported_limits.max_sampled_textures_per_shader_stage,
            ));
        let features = adapter.features();
        let texture_table_features = wgpu::Features::TEXTURE_BINDING_ARRAY
            | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
        let texture_tables = !browser_gl
            && features.contains(texture_table_features)
            && scene3d::texture_slots(&supported_limits) >= 8;
        if texture_tables {
            let slots = scene3d::texture_slots(&supported_limits);
            required_limits.max_binding_array_elements_per_shader_stage = 2 * slots;
            required_limits.max_binding_array_sampler_elements_per_shader_stage = slots;
        }
        let scroll_immediates = features.contains(wgpu::Features::IMMEDIATES)
            && supported_limits.max_immediate_size >= layer_compositor::IMAGE_MOTION_BYTES;
        let required_limits = wgpu::Limits {
            max_immediate_size: if scroll_immediates {
                layer_compositor::IMAGE_MOTION_BYTES
            } else {
                0
            },
            ..required_limits
        };
        // The iOS Simulator advertises one fewer varyings slot than the WebGPU default.
        #[cfg(target_os = "ios")]
        let required_limits = wgpu::Limits {
            max_inter_stage_shader_variables: required_limits
                .max_inter_stage_shader_variables
                .min(supported_limits.max_inter_stage_shader_variables),
            ..required_limits
        };
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let trace = wgpu::Trace::Off;
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        let trace = match std::env::var_os("XRACK_GPU_TRACE_DIR") {
            Some(root) => {
                use std::sync::atomic::{AtomicU64, Ordering};
                static NEXT_CAPTURE: AtomicU64 = AtomicU64::new(0);
                let index = NEXT_CAPTURE.fetch_add(1, Ordering::Relaxed);
                let folder = std::path::PathBuf::from(root)
                    .join(format!("xrack-{}-{index}", std::process::id()));
                std::fs::create_dir_all(&folder).map_err(|error| {
                    format!(
                        "cannot create GPU trace directory {}: {error}",
                        folder.display()
                    )
                })?;
                wgpu::Trace::Directory(folder)
            }
            None => wgpu::Trace::Off,
        };
        let info = adapter.get_info();
        let mut required_features = if info.backend == wgpu::Backend::Metal
            && info.device_type == wgpu::DeviceType::IntegratedGpu
        {
            features & wgpu::Features::MAPPABLE_PRIMARY_BUFFERS
        } else {
            wgpu::Features::empty()
        };
        required_features |=
            features & (wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE);
        if std::env::var_os("XRACK_DISABLE_DUAL_SOURCE_BLENDING").is_none() {
            required_features |= features & wgpu::Features::DUAL_SOURCE_BLENDING;
        }
        required_features |= features
            & (wgpu::Features::TEXTURE_COMPRESSION_BC
                | wgpu::Features::TEXTURE_COMPRESSION_ETC2
                | wgpu::Features::TEXTURE_COMPRESSION_ASTC);
        // Query scopes are only opened for diagnostics or explicit calibration.
        required_features |= features & wgpu::Features::TIMESTAMP_QUERY;
        if features.contains(wgpu::Features::TIMESTAMP_QUERY) {
            required_features |= features & wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        }
        required_features |= features & wgpu::Features::INDIRECT_FIRST_INSTANCE;
        if texture_tables {
            required_features |= texture_table_features;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if info.backend == wgpu::Backend::Vulkan {
            required_features |= features & wgpu::Features::PIPELINE_CACHE;
            required_features |= rdg::ComputeModule::features(&adapter);
        }
        required_features |= features
            & (wgpu::Features::BGRA8UNORM_STORAGE
                | wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER
                | wgpu::Features::ADDRESS_MODE_CLAMP_TO_ZERO);
        let normalized_targets = wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
            | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        if features.contains(normalized_targets) {
            required_features |= normalized_targets;
        }
        if scroll_immediates {
            required_features |= wgpu::Features::IMMEDIATES;
        }
        if std::env::var_os("XRACK_FORCE_SHADER_WIREFRAME").is_none_or(|value| value != "1") {
            required_features |= features & wgpu::Features::POLYGON_MODE_LINE;
        }
        let standard = wgpu::DeviceDescriptor {
            memory_hints: selection.memory_hint.backend(),
            trace,
            label: Some("XRack"),
            required_features,
            required_limits,
            ..Default::default()
        };
        let (device, queue, compute) = scene3d::ray::device(&adapter, standard, allow).await?;
        selection.validate_device(&device, &queue)?;
        if std::env::var_os("XRACK_GPU_CAPABILITIES").is_some_and(|value| value == "1") {
            eprintln!(
                "XRack GPU {} {:?} {:?}",
                info.name,
                info.backend,
                SceneCapabilities::read(&device)
            );
        }
        #[cfg(target_os = "macos")]
        if info.backend == wgpu::Backend::Metal {
            // Queue initialization is pending. Start it while the first frame is recorded.
            queue.submit([]);
        }
        Ok(Self {
            instance,
            adapter,
            #[cfg(not(target_arch = "wasm32"))]
            programs: compilation::cache(&device),
            device,
            queue,
            compute,
            system_fonts: Arc::new(OnceLock::new()),
        })
    }

    pub fn supports_surface(&self, surface: &wgpu::Surface<'_>) -> bool {
        self.adapter.is_surface_supported(surface)
    }
}

impl HeadlessRendererStartup {
    pub(super) fn instance() -> wgpu::Instance {
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
    }

    pub fn start() -> Self {
        Self::start_with_font_policy(false)
    }

    /// Begin preparing a renderer that uses the scene's embedded fonts.
    pub fn start_bundled_only() -> Self {
        Self::start_with_font_policy(true)
    }

    fn start_with_font_policy(bundled_only: bool) -> Self {
        Self {
            bundled_only,
            #[cfg(target_os = "macos")]
            device: std::thread::Builder::new()
                .name("xrack-headless-device".into())
                .spawn(|| pollster::block_on(RenderDevice::request(Self::instance(), None)))
                .ok(),
            #[cfg(target_os = "macos")]
            fonts: (!bundled_only).then(|| text::PreparedSystemFonts::spawn(false)),
        }
    }

    pub fn finish(self, initial_scene: &Node) -> Result<(Renderer, RenderDevice), String> {
        #[cfg(target_os = "macos")]
        {
            let indices_prepared = scene3d::prepare_initial_scene_indices(initial_scene);
            let prepared = self.fonts.and_then(|fonts| fonts.recv().ok());
            let _ = initial_scene;
            let gpu = match self.device.and_then(|worker| worker.join().ok()) {
                Some(result) => result?,
                None => pollster::block_on(RenderDevice::request(Self::instance(), None))?,
            };
            let mut renderer = match prepared {
                Some(fonts) => {
                    Renderer::with_device_and_text(gpu.clone(), fonts.register(&gpu.system_fonts)?)?
                }
                None if self.bundled_only => {
                    Renderer::with_device_and_text(gpu.clone(), TextSystem::bundled_only())?
                }
                None => Renderer::with_device(gpu.clone())?,
            };
            renderer.scene3d.initial_indices_prepared = indices_prepared;
            Ok((renderer, gpu))
        }
        #[cfg(not(target_os = "macos"))]
        {
            if self.bundled_only {
                let gpu = pollster::block_on(RenderDevice::request(Self::instance(), None))?;
                let renderer =
                    Renderer::with_device_and_text(gpu.clone(), TextSystem::bundled_only())?;
                Ok((renderer, gpu))
            } else {
                pollster::block_on(Renderer::new_with_render_device(
                    Self::instance(),
                    None,
                    Some(initial_scene),
                    GpuSelection::from_env()?,
                ))
            }
        }
    }
}

impl Renderer {
    pub async fn new(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        {
            Self::new_with_render_device(instance, surface, None, GpuSelection::from_env()?)
                .await
                .map(|(renderer, _)| renderer)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let gpu = RenderDevice::request(instance, surface).await?;
            Self::with_device(gpu)
        }
    }

    /// Per-device shader, layout and pipeline object statistics.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn program_cache_stats(&self) -> xrack_painter::renderer::programs::CacheStats {
        self.programs.stats()
    }

    /// Creates the first renderer and returns the device for later windows.
    #[doc(hidden)]
    pub async fn new_with_render_device(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        initial_scene: Option<&Node>,
        selection: GpuSelection,
    ) -> Result<(Self, RenderDevice), String> {
        let _ = initial_scene;
        #[cfg(target_os = "macos")]
        let prepare_emoji = false;
        #[cfg(target_os = "macos")]
        let fonts = text::PreparedSystemFonts::spawn(prepare_emoji);
        #[cfg(target_os = "macos")]
        let indices_prepared = initial_scene.is_some_and(scene3d::prepare_initial_scene_indices);
        let gpu = RenderDevice::request_with_selection(instance, surface, selection).await?;
        #[cfg(target_os = "macos")]
        {
            let mut renderer = match fonts.recv() {
                Ok(fonts) => {
                    Self::with_device_and_text(gpu.clone(), fonts.register(&gpu.system_fonts)?)?
                }
                Err(_) => Self::with_device(gpu.clone())?,
            };
            renderer.scene3d.initial_indices_prepared = indices_prepared;
            Ok((renderer, gpu))
        }
        #[cfg(not(target_os = "macos"))]
        // Keep only one renderer result live while constructing the device
        // pair. Extra temporaries exhaust the Windows debug main stack.
        Self::with_device(gpu.clone()).map(|renderer| (renderer, gpu))
    }

    pub async fn with_text(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        text: TextSystem,
    ) -> Result<Self, String> {
        Self::with_device_and_text(RenderDevice::request(instance, surface).await?, text)
    }

    /// Creates a renderer using the system font snapshot of this device.
    pub fn with_device(gpu: RenderDevice) -> Result<Self, String> {
        let fonts = gpu.system_fonts.get_or_init(text::SystemFonts::discover);
        let text = TextSystem::from_system_fonts(fonts)?;
        Self::with_device_and_text(gpu, text)
    }

    pub(super) fn with_device_and_text(
        gpu: RenderDevice,
        text: TextSystem,
    ) -> Result<Self, String> {
        let RenderDevice {
            instance,
            adapter,
            device,
            queue,
            compute,
            system_fonts,
            #[cfg(not(target_arch = "wasm32"))]
            programs,
        } = gpu;
        let mut scene3d = scene3d::SceneRenderer::new(&adapter, device.features());
        let specializations = specialization::Service::default();
        scene3d.connect_specializations(&device, &specializations);
        #[cfg(xrg_live)]
        {
            scene3d.frame_controller = scene3d::xrg_frame::Controller::new(&device);
        }
        scene3d.world_textures = gpu_world::budget::Pool::for_device(&device);
        let info = adapter.get_info();
        scene3d.transient_textures.configure(info.device_type);
        let backend = info.backend;
        let overlap_viewports = backend == wgpu::Backend::Metal;
        #[cfg(target_os = "windows")]
        if programs.active()
            && std::env::var_os("XRACK_ASYNC_PROGRAMS").is_none_or(|v| v != "0")
            && match (backend, info.device_type) {
                (wgpu::Backend::Vulkan, wgpu::DeviceType::DiscreteGpu) => {
                    std::env::var_os("XRACK_VULKAN_PREWARM").is_none_or(|v| v != "0")
                }
                (
                    wgpu::Backend::Dx12,
                    wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu,
                ) => std::env::var_os("XRACK_DX12_PREWARM").is_some_and(|v| v == "1"),
                _ => false,
            }
        {
            scene3d.first_draw = Some(Default::default());
        }
        #[cfg(not(target_arch = "wasm32"))]
        let compilation = compilation::Scheduler::for_device(&device, programs.active());
        let painter = canvas_renderer(&instance, &device, &queue, backend);
        #[cfg(not(target_family = "wasm"))]
        let painter = {
            let mut painter = painter;
            if std::env::var_os("XRACK_RENDER_THREAD").is_some_and(|s| s == "1") {
                painter
                    .set_render_thread(true)
                    .map_err(|e| format!("render thread: {e}"))?;
            }
            painter
        };
        let canvas = Canvas::new_with_text_context(painter, text.context().clone())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            compute,
            backend,
            #[cfg(not(target_family = "wasm"))]
            scene_queue: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            compilation,
            #[cfg(not(target_arch = "wasm32"))]
            programs,
            canvas,
            canvas_font_context: text.context_key().clone(),
            glyph_masks: Default::default(),
            label_batch_scratch: Default::default(),
            images: image::Images::default(),
            scroll_images: Default::default(),
            retained_layers: Default::default(),
            canvas_tiles: Default::default(),
            canvas_texture_scene: None,
            canvas_availability_scene: None,
            #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
            canvas_pixel_renderer: Default::default(),
            canvas_viewports: Default::default(),
            canvas_frame_scale: 1.0,
            canvas_text_origin: [0.0; 2],
            canvas_shadow: None,
            canvas_layer_capture: false,
            canvas_surface_viewport: None,
            canvas_composite_target: None,
            canvas_images: Default::default(),
            canvas_readbacks: Default::default(),
            hidden_canvas_paints: Default::default(),
            system_fonts,
            layer_compositor: None,
            cached_layer_compositing: true,
            rectangle_batches: Default::default(),
            surface_paths: Default::default(),
            paint_node_stats: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            window_handoff: false,
            #[cfg(not(target_family = "wasm"))]
            window_commands: None,
            window_passes: Vec::new(),
            #[cfg(not(target_family = "wasm"))]
            window_transfer: None,
            builtin_nodes: Default::default(),
            subtree_geometry: !cfg!(target_family = "wasm"),
            flat_batches: Default::default(),
            render_graph: Default::default(),
            paint_trees: Default::default(),
            cache_opaque_layers: false,
            scene3d,
            specializations,
            scene_extensions: scene3d::extensions::RegistrySnapshot::current(),
            native_texture_revision: scene3d::item_textures::native_texture_revision(),
            viewport_gpu_timing: viewport_gpu_timing::ViewportGpuTimer::default(),
            #[cfg(not(target_arch = "wasm32"))]
            frame_cache_budget: None,
            #[cfg(not(target_arch = "wasm32"))]
            residency: Default::default(),
            viewport_textures: Default::default(),
            scene_texture_sizes: Default::default(),
            scene_item_textures: scene3d::item_textures::ItemTextures::for_device(info.device_type),
            spatial_snapshots: Default::default(),
            render_scene: Default::default(),
            scene_generation: 0,
            inspect_scene: false,
            scene_changes: Default::default(),
            scene_delta: Default::default(),
            inline_target: None,
            window_damage: Default::default(),
            viewport_blit: Default::default(),
            allow_offscreen_alias: false,
            offscreen_alias: None,
            queue_underlay: None,
            submissions: Default::default(),
            offscreen_submission: None,
            geometry_row: None,
            effect_mount: None,
            display_batching: true,
            display_batch_stats: DisplayBatchStats::default(),
            row_paint: Default::default(),
            fill_commands: Default::default(),
            mixed_trees: Default::default(),
            sprites: Default::default(),
            custom_encoder: Default::default(),
            shader_effects: Default::default(),
            overlap_viewports,
            viewport_submitted_early: false,
            vector_paths: Default::default(),
            row_layouts: Default::default(),
            clock: Instant::now(),
            needs_redraw: false,
            painted_combo_completion: None,
            inspection_outline: None,
            text,
            theme: Theme::default(),
            system_color_scheme: ColorScheme::System,
            system_increased_contrast: false,
            system_switch_labels: false,
            system_button_shapes: false,
            system_differentiate_without_color: false,
        })
    }
}
