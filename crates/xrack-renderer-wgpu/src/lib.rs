//! wgpu renderer. Desktop Bazel builds link MLIR. Portable hosts consume generated plans.
#[cfg(not(target_arch = "wasm32"))]
pub mod compilation;
mod frame;
mod gpu;
pub use gpu::{GpuCapabilities, GpuMemoryHint, GpuRequirement, GpuSelection};
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod frame_threads;
mod quality;
use frame::encoding;
#[doc(hidden)]
pub use frame::encoding::cpu_time as thread_cpu_time_ns;
#[doc(hidden)]
pub use frame::encoding::{EncodingSample, measure_encoding};
pub use frame::viewport_gpu_timing::GpuPassCapture;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
#[doc(hidden)]
pub use frame_threads::window_scope;
pub use quality::RenderQuality;
#[cfg(not(target_arch = "wasm32"))]
mod game_budget;
#[cfg(not(target_arch = "wasm32"))]
pub use game_budget::{FrameCacheUsage, GameGpuBudget, GameGpuUsage, ManagedGpuUsage};
pub use scene3d::capabilities::{SceneCapabilities, SceneRequirements};
#[cfg(not(target_family = "wasm"))]
pub use xrack_painter::renderer::CanvasWork;
pub use xrack_painter::renderer::programs::PipelineActivity;
mod image;
mod items;
mod text;
use frame::{
    display_list, layer_compositor, retained_layers, transform, transient_textures,
    viewport_gpu_timing, window_damage,
};
use image::{image_colorize, image_coverage, scroll_images};
use items::{
    controls, entry, primitive, range, rectangle, shader_effect, shadow, vector, vector_masks,
};
#[cfg(target_os = "android")]
use text::android_emoji;
#[cfg(any(target_os = "android", target_os = "ios"))]
use text::color_glyphs;
#[cfg(target_os = "ios")]
use text::ios_font;
use text::{cell_glyphs, glyph_masks, label_glyphs, retained_text, styled_ink, styled_text};
use xrack_runtime::PropertyId as Prop;
mod embedded;
mod embedded_profile;
pub use embedded_profile::measure_embedded_frame;
pub mod preview;
pub use embedded::{
    EmbeddedAccessAction, EmbeddedAppearance, EmbeddedEditor, EmbeddedEditorAction,
    EmbeddedKeyboard, EmbeddedKeyboardRequest, EmbeddedPointer, EmbeddedPresent,
    EmbeddedTextCommand, EmbeddedTextEdit, EmbeddedTextMenu, EmbeddedTouchPhase, EmbeddedView,
    measure_embedded_component,
};
mod feature_graph;
mod feature_profile;
mod render_feature;
pub use feature_graph::{
    FeatureResources, RenderFeatureGraph, RenderFeaturePlugin, register_render_plugin,
};
pub use feature_profile::{FeatureReport, FeatureSample, measure_render_features};
mod optimization;
pub mod rdg;
pub use optimization::RenderOptimizer;
mod scene3d;
#[cfg(not(target_family = "wasm"))]
pub use frame::offscreen::{OffscreenPacer, OffscreenQueue, SnapshotQueue};
pub use frame::transient_textures::TransientUsage;
pub use render_feature::{RenderFeature, RenderFeaturePass};
pub use scene3d::extensions::{
    SceneExtensionAttachment, SceneExtensionCapture, SceneExtensionCaptureInput,
    SceneExtensionDepth, SceneExtensionFrame, SceneExtensionMaterial, SceneExtensionPreColor,
    SceneExtensionPrepare, SceneExtensionRegistration, SceneExtensionRender, SceneExtensionStage,
    SceneRenderExtension, register_render_feature, register_scene_extension,
};
pub use scene3d::item_textures::{
    SceneTextureContext, SceneTextureDescriptor, SceneTextureFormat, SceneTextureProvider,
    SceneTextureRegistration, register_scene_texture,
};
pub use scene3d::ray::configure_ray_tracing;
pub use scene3d::specialization;
pub use scene3d::world as gpu_world;
pub use scene3d::{InstancePick, SceneDrawStats};
use xrack_runtime::scene3d::ENABLED as SCENE_3D_ENABLED;
mod theme;
#[cfg(target_os = "android")]
#[doc(hidden)]
pub use color_glyphs::GlyphBitmap as AndroidGlyphBitmap;
pub use display_list::DisplayBatchStats;
use display_list::DisplayList;
#[doc(hidden)]
pub use entry::{PointerCaret, TouchSelectionDrag, TouchSelectionHandle};
pub use frame::render_graph::RenderGraphStats;
/// The wgpu version used by Renderer and EmbeddedView texture handles.
pub use wgpu;
/// Low-level drawing and text types used by the renderer.
pub use xrack_painter as painter;
pub use xrack_painter::renderer::graph as render_graph;

pub use items::canvas::CanvasCallbackScope;
pub use items::canvas_images::{
    CanvasImageRegistration, CanvasImageRequest, register_canvas_image_provider,
};
pub use items::canvas_tiles::CanvasTileStats;
pub use items::custom_item::{MeshMaterialRegistration, PaintNodeStats, register_mesh_material};
use primitive::Primitive;
pub use primitive::{
    Geometry, GpuPaintContext, GpuPassContext, PaintContext, PaintRegistration, register_geometry,
    register_gpu, register_gpu_pass, register_gpu_with_queue,
};
#[doc(hidden)]
pub use retained_layers::{LayerStats, OpacityAtlasStats};
pub use shader_effect::register_shader_effect;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path as FilePath,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::Duration,
};
pub use text::{EditorInkStats, TextSystem};
pub use theme::Theme;
use theme::{Palette, PaletteRole as Role};
use transform::{CanvasTransform, canvas_transform, has_device_scale, has_pixel_aligned_scale};
use web_time::Instant;
pub use window_damage::{DamageRect, DamageRegions, WindowDamage};
use xrack_layout::item::{
    ButtonStyle, ContainerPaint, ItemPaint, ItemRef, PartPaint, ToggleStyle, paint as item_paint,
};
use xrack_layout::{
    ButtonContent, ComboCompletion, ImagePresentation, Interaction, LayoutNode, Point, Rect, Size,
    SpinGeometry, StackTransitions, TextMeasurer, TreeRowGeometry, corner_radii,
};
use xrack_painter::{
    Canvas, Color, FillRule, LayerEffects, Paint, Path, Solidity, renderer::WGPURenderer,
};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    Brush, Color as UiColor, ColorScheme, Component, GradientStop, Node, Orientation,
    StandardButtonKind, Value, button_text, group_index, is_window_overlay, spin_editable,
    spin_text, text_input_value,
};

#[derive(Clone, Copy)]
struct PaintFrame<'a> {
    input: &'a Interaction,
    scale: f32,
    transitions: Option<&'a StackTransitions>,
    indicator_phase: Option<f32>,
    theme: Palette,
    cleared_background: Option<&'a ClearBackground<'a>>,
    /// Complete paint groups to replay, bounded in physical pixels.
    damage: Option<PaintDamage<'a>>,
    prepared_layout: Option<&'a Rc<LayoutNode>>,
}

#[derive(Clone, Copy)]
struct PaintDamage<'a> {
    regions: &'a DamageRegions,
    replay: Option<&'a window_damage::PaintReplay<'a>>,
    solid_fills: &'a [rectangle::Solid],
}

#[derive(Clone, Copy)]
struct PaintChild {
    path: xrack_layout::PaintPath,
    flush_before: bool,
}

#[derive(Clone, Copy)]
struct ClearBackground<'a> {
    color: UiColor,
    root: &'a Node,
    surface: Option<&'a Node>,
}

impl ClearBackground<'_> {
    fn covers(&self, node: &Node) -> bool {
        std::ptr::eq(self.root, node)
            || self
                .surface
                .is_some_and(|surface| std::ptr::eq(surface, node))
    }
}

fn color(color: UiColor) -> Color {
    Color::rgba(
        (color.0 >> 24) as u8,
        (color.0 >> 16) as u8,
        (color.0 >> 8) as u8,
        color.0 as u8,
    )
}

fn pixel_aligned(bounds: Rect, scale: f32) -> bool {
    [bounds.x, bounds.y, bounds.width, bounds.height]
        .into_iter()
        .all(|value| {
            let pixels = value * scale;
            pixels.is_finite() && pixels == pixels.round()
        })
}

/// The fractional sampling position in a device pixel. Integer translations
/// share it, and the quantization error is less than 1/256 of a pixel.
fn pixel_phase(value: f32) -> u8 {
    ((value - value.floor()) * 256.0).round() as u8
}

fn tint(value: UiColor, factor: f32) -> UiColor {
    let channel = |shift: u32| {
        let c = ((value.0 >> shift) & 255_u32) as f32;
        (if factor >= 0.0 {
            c + (255.0 - c) * factor
        } else {
            c * (1.0 + factor)
        }) as u32
    };
    UiColor(channel(24) << 24 | channel(16) << 16 | channel(8) << 8 | (value.0 & 255))
}

fn brush_paint(node: &Node, name: &str, bounds: Rect, shade: f32) -> Option<Paint> {
    brush_paint_with(node, name, bounds, |value| color(tint(value, shade)))
}

fn brush_paint_with(
    node: &Node,
    name: &str,
    bounds: Rect,
    map: impl Fn(UiColor) -> Color,
) -> Option<Paint> {
    match node.properties.get(name)? {
        Value::Color(value) => Some(Paint::color(map(*value))),
        Value::Brush(brush) => Some(paint_brush_with(brush, bounds, map)),
        _ => None,
    }
}

fn paint_brush(brush: &Brush, bounds: Rect, shade: f32) -> Paint {
    paint_brush_with(brush, bounds, |value| color(tint(value, shade)))
}

fn gradient_stops(stops: &[GradientStop]) -> &[GradientStop] {
    const DEFAULT: [GradientStop; 2] = [
        GradientStop {
            offset: 0.0,
            color: UiColor(0x000000ff),
        },
        GradientStop {
            offset: 1.0,
            color: UiColor(0xffffffff),
        },
    ];
    if stops.is_empty() { &DEFAULT } else { stops }
}

fn paint_brush_with(brush: &Brush, bounds: Rect, tinted: impl Fn(UiColor) -> Color) -> Paint {
    let stop = |stop: &GradientStop| (stop.offset as f32, tinted(stop.color));
    let cx = bounds.x + bounds.width * 0.5;
    let cy = bounds.y + bounds.height * 0.5;
    match brush {
        Brush::Solid(value) => Paint::color(tinted(*value)),
        Brush::Linear {
            angle_degrees,
            stops: colors,
        } => {
            let degrees = if angle_degrees.is_finite() {
                angle_degrees.rem_euclid(360.0)
            } else {
                0.0
            };
            let (dx, up) = (degrees as f32).to_radians().sin_cos();
            let dy = -up;
            // Project the corners onto the gradient line so the stops span the whole box.
            let half_span = (dx.abs() * bounds.width + dy.abs() * bounds.height) * 0.5;
            Paint::linear_gradient_stops(
                cx - dx * half_span,
                cy - dy * half_span,
                cx + dx * half_span,
                cy + dy * half_span,
                gradient_stops(colors).iter().map(stop),
            )
        }
        Brush::Radial { stops: colors } => {
            let radius = bounds.width.hypot(bounds.height) * 0.5;
            Paint::radial_gradient_stops(
                cx,
                cy,
                0.0,
                radius,
                gradient_stops(colors).iter().map(stop),
            )
        }
    }
}

// A full opaque Window fill can be the render pass clear.
fn window_clear_background(
    scene: &Node,
    layout: &LayoutNode,
    viewport: Rect,
    scale: f32,
) -> Option<UiColor> {
    scene.color(Prop::BACKGROUND).filter(|background| {
        background.0 & 0xff == 0xff
            && matches!(item_paint(scene), ItemPaint::Window)
            && covers_frame(scene, layout, viewport, scale)
    })
}

fn covers_frame(node: &Node, layout: &LayoutNode, viewport: Rect, scale: f32) -> bool {
    node.opacity() == 1.0
        && layout.visible
        && layout.bounds == viewport
        && layout.clip.intersect(layout.bounds) == viewport
        && pixel_aligned(viewport, scale)
        && layout.local_transform().is_identity()
        && layout.table_pane_clip().is_none()
        && corner_radii(node, layout.bounds) == [0.0; 4]
}

fn first_clear_colored_panel<'a>(
    scene: &'a Node,
    layout: &'a LayoutNode,
    background: UiColor,
    opaque_interior: Option<Rect>,
) -> Option<&'a Node> {
    if scene.application_window
        || scene.is_item_delegate()
        || layout.table.is_some()
        || layout.allows_overflow()
        || !DisplayList::plain_window(scene)
    {
        return None;
    }
    let (_, panel, item) = layout
        .paint_entries(scene)
        .find(|(_, node, item)| item.visible && node.opacity() != 0.0)?;
    // Only the first panel can rely on the window background underneath
    // it. A clipped window has a smaller fully covered region than a clear.
    // The child clip remains active when we omit the redundant fill.
    (opaque_interior.is_none_or(|area| area.intersect(item.bounds) == item.bounds)
        && panel.opacity() == 1.0
        && !panel.children.is_empty()
        && panel.color(Prop::BACKGROUND) == Some(background)
        && item.child_clip_shape().is_some()
        && item.local_transform().is_identity()
        && item.table_pane_clip().is_none()
        && rectangle::plain_surface(panel, item))
    .then_some(panel)
}

fn view_frame_background<'a>(
    scene: &'a Node,
    layout: &'a LayoutNode,
    viewport: Rect,
    frame: PaintFrame<'_>,
) -> Option<ClearBackground<'a>> {
    if frame.input.has_system_back_offset()
        || frame.transitions.is_some_and(StackTransitions::is_active)
    {
        return None;
    }
    // A plain Window contributes only its own background before its first
    // visible child. A full opaque row view can supply both background fills.
    let (view, item) = if matches!(item_paint(scene), ItemPaint::Window) {
        let (_, child, item) = layout
            .paint_entries(scene)
            .find(|(_, _, item)| item.visible)?;
        if !matches!(item_paint(child), ItemPaint::TableView | ItemPaint::Rows)
            || scene.application_window
            || scene.is_item_delegate()
            || layout.table.is_some()
            || !DisplayList::plain_window(scene)
            || !covers_frame(scene, layout, viewport, frame.scale)
            || layout.has_ancestor_clip_chain()
        {
            return None;
        }
        (child, item)
    } else {
        (scene, layout)
    };
    if !matches!(item_paint(view), ItemPaint::TableView | ItemPaint::Rows)
        || view.is_item_delegate()
        || view
            .control_part_entry(ItemKind::ControlBackground)
            .is_some()
        || view.scene_texture_only()
        || item.has_ancestor_clip_chain()
        || !covers_frame(view, item, viewport, frame.scale)
        || shadow::OuterShadow::for_node(
            view,
            item.bounds,
            frame.scale,
            frame.theme.role(Role::Border),
        )
        .is_some()
    {
        return None;
    }
    let background = match view.properties.get(Prop::BACKGROUND) {
        Some(Value::Color(value) | Value::Brush(Brush::Solid(value))) => *value,
        None => frame.theme.role(Role::Surface),
        Some(_) => return None,
    };
    (background.0 & 0xff == 0xff).then_some(ClearBackground {
        color: background,
        root: scene,
        surface: (!std::ptr::eq(view, scene)).then_some(view),
    })
}

fn indicator_phase(elapsed: Duration) -> f32 {
    const PERIOD_NS: u128 = 1_400_000_000;
    (elapsed.as_nanos() % PERIOD_NS) as f32 / PERIOD_NS as f32
}

/// Offscreen output and the lease that keeps an aliased viewport readable.
pub struct OffscreenFrame {
    texture: wgpu::Texture,
    _reader: Option<Arc<()>>,
}

impl OffscreenFrame {
    /// The rendered image. Hold this frame while using the texture.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }
}

// A snapshot must copy the final output, which may be an aliased viewport
// selected during painting. Delay choosing the source until all producers are known.
enum FrameOutput<'a> {
    Transfer(wgpu::CommandBuffer),
    Snapshot(&'a mut Option<PixelReadback>, Option<wgpu::Buffer>),
}

pub struct Renderer {
    #[cfg(not(target_arch = "wasm32"))]
    programs: xrack_painter::renderer::programs::ProgramCache,
    #[cfg(not(target_arch = "wasm32"))]
    compilation: compilation::Scheduler,
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    compute: rdg::ComputeLane,
    #[cfg(not(target_family = "wasm"))]
    scene_queue: rdg::scene_queue::Runtime,
    backend: wgpu::Backend,
    canvas: Canvas<WGPURenderer>,
    canvas_font_context: Rc<()>,
    images: image::Images,
    scroll_images: scroll_images::ScrollImages,
    retained_layers: retained_layers::RetainedLayers,
    canvas_tiles: items::canvas_tiles::CanvasTiles,
    canvas_texture_scene: Option<(xrack_runtime::SharedNodeIdentity, f32)>,
    canvas_availability_scene: Option<xrack_runtime::SharedNodeIdentity>,
    canvas_frame_scale: f32,
    // Device origin of the current target on the uncropped Canvas pixel grid.
    canvas_text_origin: [f32; 2],
    canvas_shadow: Option<items::canvas::CanvasShadowReach>,
    canvas_layer_capture: bool,
    canvas_surface_viewport: Option<items::canvas::CanvasViewportClip>,
    canvas_composite_target: Option<items::canvas::CanvasCompositeTarget>,
    canvas_images: items::canvas_images::CanvasImageLoader,
    #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
    canvas_pixel_renderer: items::canvas::CanvasPixelRenderer,
    canvas_viewports: items::canvas::CanvasViewportHistory,
    canvas_readbacks:
        std::collections::HashMap<xrack_runtime::MountedItemId, items::canvas::CanvasReadback>,
    hidden_canvas_paints:
        std::collections::HashMap<xrack_runtime::MountedItemId, items::canvas::HiddenCanvasPaint>,
    system_fonts: Arc<OnceLock<text::SystemFonts>>,
    layer_compositor: Option<layer_compositor::LayerCompositor>,
    cached_layer_compositing: bool,
    rectangle_batches: rectangle::RectangleBatches,
    surface_paths: rectangle::SurfacePaths,
    cache_opaque_layers: bool,
    subtree_geometry: bool,
    flat_batches: frame::retained_geometry::FlatBatches,
    render_graph: frame::render_graph::RenderGraph,
    paint_trees: frame::retained_geometry::PaintTrees,
    paint_node_stats: PaintNodeStats,
    #[cfg(not(target_family = "wasm"))]
    window_handoff: bool,
    #[cfg(not(target_family = "wasm"))]
    window_commands: Option<Box<frame::window_job::WindowJob>>,
    window_passes: Vec<frame::composition::Pass>,
    #[cfg(not(target_family = "wasm"))]
    window_transfer: Option<window_damage::WindowTransfer>,
    builtin_nodes: xrack_layout::item::ItemPaintCache,
    glyph_masks: glyph_masks::GlyphMasks,
    label_batch_scratch: label_glyphs::BatchScratch,
    render_scene: xrack_runtime::SceneIndex,
    scene_generation: u64,
    inspect_scene: bool,
    scene_changes: xrack_runtime::SceneChanges,
    scene3d: Box<scene3d::SceneRenderer>,
    specializations: specialization::Service,
    scene_extensions: scene3d::extensions::RegistrySnapshot,
    native_texture_revision: u64,
    viewport_gpu_timing: viewport_gpu_timing::ViewportGpuTimer,
    #[cfg(not(target_arch = "wasm32"))]
    frame_cache_budget: Option<u64>,
    #[cfg(not(target_arch = "wasm32"))]
    residency: game_budget::Residency,
    viewport_textures: scene3d::retained_view::ViewportTextures,
    scene_texture_sizes: scene3d::retained_view::TextureSizeObservations,
    scene_item_textures: scene3d::item_textures::ItemTextures,
    spatial_snapshots: scene3d::spatial_capture::SpatialSnapshots,
    inline_target: Option<wgpu::Texture>,
    window_damage: window_damage::WindowDamageState,
    viewport_blit: window_damage::ViewportBlit,
    allow_offscreen_alias: bool,
    offscreen_alias: Option<OffscreenFrame>,
    queue_underlay: Option<wgpu::Texture>,
    submissions: rdg::Submissions,
    offscreen_submission: Option<wgpu::SubmissionIndex>,
    geometry_row: Option<xrack_runtime::RowKey>,
    effect_mount: Option<xrack_runtime::RowKey>,
    display_batching: bool,
    display_batch_stats: DisplayBatchStats,
    row_paint: display_list::RowPaintCache,
    fill_commands: frame::fill_commands::Cache,
    mixed_trees: frame::mixed_tree::Cache,
    sprites: frame::sprites::Cache,
    custom_encoder: frame::composition::SceneEncoder,
    shader_effects: shader_effect::ShaderEffects,
    overlap_viewports: bool,
    viewport_submitted_early: bool,
    vector_paths: vector::Paths,
    row_layouts: xrack_layout::RowLayoutCache,
    clock: Instant,
    needs_redraw: bool,
    painted_combo_completion: Option<ComboCompletion>,
    inspection_outline: Option<Rect>,
    pub text: TextSystem,
    pub theme: Theme,
    system_color_scheme: ColorScheme,
    system_increased_contrast: bool,
    system_switch_labels: bool,
    system_button_shapes: bool,
    system_differentiate_without_color: bool,
}

fn canvas_renderer(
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

impl Renderer {
    pub fn gpu_capabilities(&self) -> GpuCapabilities {
        GpuCapabilities::read(&self.adapter, Some(&self.device))
    }
    #[cfg(not(target_family = "wasm"))]
    pub fn verify_ray_query(&self) -> Result<(), String> {
        scene3d::ray::native::verify(&self.device, &self.queue).map_err(|e| e.to_string())
    }
}

/// GPU resources that can back more than one independent renderer.
#[derive(Clone)]
pub struct RenderDevice {
    #[cfg(not(target_arch = "wasm32"))]
    programs: compilation::ProgramCache,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    compute: rdg::ComputeLane,
    system_fonts: Arc<OnceLock<text::SystemFonts>>,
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

/// Begin preparing an offscreen renderer while the host loads its first scene.
/// The renderer and its mutable font context are built on the calling thread.
#[doc(hidden)]
pub struct HeadlessRendererStartup {
    bundled_only: bool,
    #[cfg(target_os = "macos")]
    device: Option<std::thread::JoinHandle<Result<RenderDevice, String>>>,
    #[cfg(target_os = "macos")]
    fonts: Option<std::sync::mpsc::Receiver<text::PreparedSystemFonts>>,
}

impl HeadlessRendererStartup {
    fn instance() -> wgpu::Instance {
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

    fn with_device_and_text(gpu: RenderDevice, text: TextSystem) -> Result<Self, String> {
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

    /// Apply the platform's preferred text scale to measurement and drawing.
    /// Returns whether cached layouts need to be prepared again.
    pub fn set_text_scale(&mut self, scale: f32) -> bool {
        xrack_layout::FontScale::linear(scale).is_some_and(|scale| self.set_font_scale(scale))
    }

    /// Apply platform font scaling to measurement and drawing, including sampled curves.
    pub fn set_font_scale(&mut self, scale: xrack_layout::FontScale) -> bool {
        if !self.text.set_font_scale(scale) {
            return false;
        }
        self.invalidate_text_layout();
        true
    }

    /// Select heavier faces for the platform's Bold Text setting.
    /// Returns whether cached layouts need to be prepared again.
    pub fn set_system_bold_text(&mut self, enabled: bool) -> bool {
        if !self.text.set_system_bold_text(enabled) {
            return false;
        }
        self.invalidate_text_layout();
        true
    }

    /// Release images held by the current UI thread after their views are gone.
    ///
    /// This also works when a mobile host has already destroyed its surface.
    #[doc(hidden)]
    pub fn trim_shared_image_cache() {
        items::canvas_images::trim_retained_images();
    }

    /// Start a new presentation timeline between frames, for example after
    /// restoring a simulation checkpoint. Discard adaptive opacity decisions
    /// and previously composited pixels, including per-view ray history.
    /// Keep meshes, acceleration structures, images and fonts warm.
    pub fn reset_frame_history(&mut self) {
        self.submit_opacity_atlas();
        self.retained_layers.clear_images(&mut self.canvas);
        self.scene3d.reset_ray_history();
        self.window_damage.trim();
    }

    /// Release render resources that can be regenerated on the next draw.
    /// Call between frames, on the thread that owns this renderer. In-flight
    /// submissions keep GPU resources alive until the device completes them.
    pub fn trim_render_caches(&mut self) {
        #[cfg(not(target_family = "wasm"))]
        self.scene_queue.trim();
        self.submit_opacity_atlas();
        self.retained_layers.trim(&mut self.canvas);
        self.images.trim(&mut self.canvas);
        self.sprites = Default::default();
        self.scroll_images = Default::default();
        self.canvas_tiles.trim(&mut self.canvas);
        Self::trim_shared_image_cache();
        self.glyph_masks.discard_texture(&mut self.canvas);
        self.canvas.renderer_mut().trim_text_vertices();
        self.flat_batches = Default::default();
        self.render_graph = Default::default();
        self.paint_trees = Default::default();
        self.mixed_trees = Default::default();
        self.fill_commands = Default::default();
        self.builtin_nodes = Default::default();
        self.row_layouts = Default::default();
        self.row_paint = Default::default();
        self.trim_scene_instances();
        self.scene3d.trim_ray_views();
        self.scene3d.transient_textures = Default::default();
        self.window_damage.trim();
        self.offscreen_alias = None;
        // WGPU releases completed work without waiting on submissions.
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    fn invalidate_text_layout(&mut self) {
        self.submit_opacity_atlas();
        self.row_layouts = Default::default();
        self.retained_layers.clear_images(&mut self.canvas);
    }

    pub fn layout(&mut self, scene: &Node, viewport: Size) -> LayoutNode {
        xrack_layout::layout(scene, viewport, &mut self.text)
    }

    pub fn layout_with_input(
        &mut self,
        scene: &Node,
        viewport: Size,
        input: &Interaction,
    ) -> LayoutNode {
        if self.paint_trees.has_geometry() {
            return xrack_layout::layout_with_input_cached(
                scene,
                viewport,
                &mut self.text,
                input,
                &mut self.row_layouts,
            );
        }
        xrack_layout::layout_with_input(scene, viewport, &mut self.text, input)
    }

    pub fn prepare_scene(
        &mut self,
        component: &impl Component,
        scene: Rc<Node>,
        viewport: Size,
        input: &Interaction,
    ) -> (Rc<Node>, LayoutNode) {
        xrack_layout::prepare_scene_with_row_cache(
            component,
            scene,
            viewport,
            &mut self.text,
            input,
            &mut self.row_layouts,
        )
    }

    #[doc(hidden)]
    pub fn prepare_window_text_pipelines(&self, scene: &Node, format: wgpu::TextureFormat) {
        let _ = (scene, format);
    }

    #[doc(hidden)]
    pub fn prepare_scene_recycling(
        &mut self,
        component: &impl Component,
        scene: Rc<Node>,
        viewport: Size,
        input: &Interaction,
        previous: Option<LayoutNode>,
    ) -> (Rc<Node>, LayoutNode) {
        self.row_layouts.use_recycled_layout(previous);
        self.row_layouts.set_defer_clipped_text(true);
        let output = self.prepare_scene(component, scene, viewport, input);
        self.row_layouts.set_defer_clipped_text(false);
        self.row_layouts.use_recycled_layout(None);
        output
    }

    /// An animated element was visible in the last frame.
    pub fn needs_redraw(&self) -> bool {
        self.needs_redraw
            || self
                .viewport_redraw_deadline()
                .is_some_and(|due| Instant::now() >= due)
    }

    /// Earliest deferred viewport motion. No timer is needed for idle views.
    pub fn viewport_redraw_deadline(&self) -> Option<Instant> {
        self.viewport_textures.deadline
    }

    /// Select the direct vector path for benchmarks and pixel comparisons.
    #[doc(hidden)]
    pub fn set_vector_path_cache_enabled(&mut self, enabled: bool) {
        self.vector_paths.set_enabled(enabled);
    }

    /// Select full rich-text painting for pixel comparisons and benchmarks.
    #[doc(hidden)]
    pub fn set_styled_text_culling_enabled(&mut self, enabled: bool) {
        self.text.styled_ink.get_mut().set_enabled(enabled);
    }

    #[doc(hidden)]
    pub fn styled_text_culled_fragments(&self) -> u64 {
        self.text.styled_ink.borrow().culled
    }

    /// Select a fresh rich-text layout for each revision in tests and benchmarks.
    #[doc(hidden)]
    pub fn set_styled_text_incremental_enabled(&mut self, enabled: bool) {
        self.text.set_styled_text_incremental_enabled(enabled);
    }

    /// Enable experimental paragraph shaping for desktop system-font rich text.
    pub fn set_retained_styled_text_enabled(&mut self, enabled: bool) -> bool {
        if !self.text.set_retained_styled_text_enabled(enabled) {
            return false;
        }
        self.invalidate_text_layout();
        true
    }

    #[doc(hidden)]
    pub fn styled_text_reused_fragments(&self) -> u64 {
        self.text.styled_text_reused_fragments()
    }

    /// Native pass encoding runs on a bounded worker. The caller retains
    /// ownership of scene state, queue submission and surface presentation.
    #[cfg(not(target_family = "wasm"))]
    pub fn set_render_thread(&mut self, enabled: bool) -> std::io::Result<()> {
        self.canvas.renderer_mut().set_render_thread(enabled)?;
        self.sync_capture_worker();
        self.rectangle_batches.sync_worker(self.canvas.renderer());
        Ok(())
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn threaded_passes(&self) -> u64 {
        self.canvas.renderer().threaded_passes()
    }

    /// Number of glyph, mask and image quads expanded on the render thread.
    #[cfg(not(target_family = "wasm"))]
    pub fn threaded_quads(&self) -> u64 {
        self.canvas.renderer().threaded_quads()
    }

    /// Geometry uploaded by the main canvas, including compact glyph runs.
    pub fn stream_uploads(&self) -> xrack_painter::renderer::StreamUploads {
        self.canvas.renderer().stream_uploads()
    }

    /// Immutable GPU vertex buffer hits and bytes of uploads avoided.
    pub fn retained_text_vertices(&self) -> (u64, u64) {
        self.canvas.renderer().retained_text_vertices()
    }

    /// Desktop window hosts hold the drawable until the queued presentation
    /// finishes. A snapshot or a renderer used directly keeps synchronous submit.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn supports_window_handoff(&self) -> bool {
        #[cfg(xrg_live)]
        if self
            .scene3d
            .frame_controller
            .as_ref()
            .is_some_and(|c| c.exclusive() || c.budget.is_some())
        {
            return false;
        }
        self.canvas.renderer().has_render_thread()
            && self.canvas.renderer().submission_slicing().is_none()
    }

    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn arm_window_handoff(&mut self) {
        self.window_handoff = self.supports_window_handoff();
    }

    /// The UI thread must fence this submission before acquiring the next
    /// drawable or modifying device resources. Queue writes from this frame
    /// precede the single ordered batch, including transfers and readbacks.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn dispatch_window(
        &mut self,
        present: impl FnOnce(std::time::Instant, std::time::Instant) + Send + 'static,
    ) {
        self.dispatch_profiled_window(move |start, end, _, _| present(start, end));
    }

    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn dispatch_profiled_window(
        &mut self,
        present: impl FnOnce(std::time::Instant, std::time::Instant, CanvasWork, PipelineActivity)
        + Send
        + 'static,
    ) {
        self.dispatch_window_with_tail(
            || ([None, None], ()),
            move |start, end, work, activity, ()| present(start, end, work, activity),
        );
    }

    /// Build the final native commands on the render thread. The token
    /// can own thread-local resources until submission has returned.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn dispatch_window_with_tail<T: 'static>(
        &mut self,
        tail: impl FnOnce() -> ([Option<wgpu::CommandBuffer>; 2], T) + Send + 'static,
        complete: impl FnOnce(std::time::Instant, std::time::Instant, CanvasWork, PipelineActivity, T)
        + Send
        + 'static,
    ) {
        self.window_handoff = false;
        let commands = self.window_commands.take();
        let builds = self
            .scene3d
            .bundle_builds
            .take()
            .map(|jobs| jobs.into_inner())
            .unwrap_or_default();
        let transfer = self.window_transfer.take();
        let queue = self.queue.clone();
        let device = self.device.clone();
        self.canvas.renderer().enqueue_window(move |backend| {
            #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
            frame_threads::on_render_worker();
            let started = std::time::Instant::now();
            let before = PipelineActivity::current();
            let submit = |batch: render_graph::Submission, prepared: rdg::PreparedSubmission| {
                let (ending, token) = tail();
                if batch.mask() != 0 || ending.iter().any(Option::is_some) {
                    prepared.submit(batch, &queue, ending);
                }
                token
            };
            let token = if let Some(job) = commands {
                job.submit(backend, &device, &queue, transfer, submit)
            } else {
                let buffer = transfer.map(|t| t.encode(&device, &queue));
                submit(
                    render_graph::Submission::default().set(render_graph::Stage::Transfer, buffer),
                    rdg::PreparedSubmission::default(),
                )
            };
            complete(
                started,
                std::time::Instant::now(),
                backend.take_work(),
                PipelineActivity::current().since(before),
                token,
            );
            // The displayed frame already contains direct draws. Prepare
            // command replay for future frames after scheduling presentation.
            for build in builds {
                build.run(&device);
            }
        });
    }

    fn detach_composition(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.window_handoff && !self.allow_offscreen_alias && !self.using_capture_canvas()
        }
        #[cfg(target_family = "wasm")]
        {
            false
        }
    }

    /// Use retained vertex and index buffers for independently transformed groups.
    /// Switching this off provides a fresh geometry reference for comparisons.
    pub fn set_subtree_geometry_enabled(&mut self, enabled: bool) {
        if !enabled {
            self.render_graph = Default::default();
            self.paint_trees = Default::default();
            self.mixed_trees = Default::default();
            self.fill_commands = Default::default();
            self.flat_batches = Default::default();
        }
        self.subtree_geometry = enabled;
    }

    /// Changes to scene inputs in the last recorded frame. Slot zero is
    /// the mounted root, independent of the module's declaration offset.
    pub fn render_dirty_ranges(&self) -> &[std::ops::Range<usize>] {
        self.render_graph.dirty()
    }

    /// Conservative declaration ranges signalled by the previous snapshot's
    /// live inputs. Offsets are relative to the root, just like render_dirty_ranges.
    pub fn pending_render_ranges(&self) -> Vec<std::ops::Range<usize>> {
        self.render_graph.pending_ranges()
    }

    pub fn render_graph_stats(&self) -> RenderGraphStats {
        self.render_graph.stats()
    }

    /// Cumulative geometry traffic for subtrees of the main canvas.
    pub fn subtree_geometry_stats(&self) -> xrack_painter::renderer::SubtreeStats {
        self.canvas.renderer().subtree_geometry_stats()
    }

    /// Allow eligible opaque groups to cache their composited pixels, with
    /// the same scene identity tracking used for opacity layers.
    pub fn set_opaque_layer_caching_enabled(&mut self, enabled: bool) {
        self.cache_opaque_layers = enabled;
    }

    #[doc(hidden)]
    pub fn transient_target_reuses(&self) -> u64 {
        self.scene3d.transient_textures.reuses
    }

    /// Limit reuse to the remaining GPU budget and the device-class ceiling.
    /// In-flight attachments retire only after their queue fence completes.
    pub fn set_transient_cache_limit(&mut self, bytes: u64) {
        self.scene3d.transient_textures.set_limit(bytes);
    }
    pub fn transient_usage(&self) -> TransientUsage {
        self.scene3d.transient_textures.usage()
    }

    /// Cumulative GPU uploads of resolved joint palettes.
    pub fn scene_skin_uploads(&self) -> u64 {
        self.scene3d.skin_uploads()
    }

    /// Number of distinct morph weight sets uploaded by the 3D renderer.
    pub fn scene_morph_uploads(&self) -> u64 {
        self.scene3d.morph_uploads()
    }

    /// Cumulative uploads of imported 3D mesh vertex buffers.
    pub fn scene_mesh_uploads(&self) -> u64 {
        self.scene3d.mesh_uploads()
    }

    /// Cumulative uploads of transformed mesh instances for SceneView3D.
    pub fn scene_instance_uploads(&self) -> u64 {
        self.scene3d.instance_uploads()
    }

    /// Enable collection of viewport work for subsequent frames.
    pub fn set_viewport_statistics_enabled(&mut self, enabled: bool) {
        self.scene3d.viewport_collector.enable(
            enabled,
            self.device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY),
        );
    }

    pub fn viewport_statistics(&self) -> Option<&xrack_runtime::ViewportStatistics> {
        self.scene3d.viewport_collector.statistics()
    }

    #[doc(hidden)]
    pub fn presentation_cadence_feedback(&mut self) -> xrack_runtime::PresentationCadenceFeedback {
        self.scene3d
            .viewport_collector
            .presentation_cadence_feedback()
    }

    /// Consume the latest completed query readback without waiting for GPU work.
    pub fn poll_viewport_gpu_timing(&mut self) -> bool {
        let (frame, sampled) = self.viewport_gpu_timing.poll(&self.device, &self.queue);
        self.needs_redraw |= sampled;
        let reported = frame.is_some_and(|frame| self.scene3d.viewport_collector.report_gpu(frame));
        sampled || reported
    }

    pub fn viewport_gpu_timing_pending(&self) -> bool {
        self.viewport_gpu_timing.pending()
            && (self.viewport_statistics().is_some() || self.render_stats_pending())
    }

    #[doc(hidden)]
    pub fn render_stats_pending(&self) -> bool {
        self.viewport_gpu_timing.sample_pending()
    }

    /// Limit the physical page caches across GPU worlds on this thread and device.
    pub fn set_world_texture_limits(
        &mut self,
        limits: gpu_world::TextureLimits,
    ) -> Result<(), String> {
        self.scene3d.world_textures.configure(limits)
    }

    /// Select the opaque resident mesh policy before drawing the scene.
    /// Unsupported materials and device configurations retain native draws.
    pub fn set_triangle_path(&mut self, path: gpu_world::TrianglePath) {
        if path != gpu_world::TrianglePath::Auto {
            self.scene3d.triangle_calibration = None;
        }
        self.scene3d.triangle_path = path;
    }

    /// Calibrate the automatic resident geometry path with GPU timestamps.
    /// The shared GPU selector rotates geometry and graph experiments.
    pub fn set_triangle_calibration(&mut self, enabled: bool) -> bool {
        let supported = self
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY);
        #[cfg(xrg_live)]
        let supported = supported
            && !self
                .scene3d
                .frame_controller
                .as_ref()
                .is_some_and(|c| c.exclusive());
        let enabled =
            enabled && supported && self.scene3d.triangle_path == gpu_world::TrianglePath::Auto;
        if enabled != self.scene3d.triangle_calibration.is_some() {
            self.scene3d.triangle_calibration = enabled.then(Default::default);
        }
        enabled
    }

    /// Shared by all GPU worlds using this render device on the owner thread.
    pub fn set_world_memory_limit(&mut self, bytes: u64) -> Result<(), String> {
        self.scene3d.world_textures.set_memory_limit(bytes)
    }
    /// Limit persistent GPU world lighting independently of the total
    /// device budget. Existing worlds are never evicted by this call.
    pub fn set_world_lighting_limit(&mut self, bytes: u64) -> Result<(), String> {
        self.scene3d.world_textures.set_lighting_limit(bytes)
    }
    pub fn world_memory_usage(&self) -> gpu_world::DeviceUsage {
        self.scene3d.world_textures.memory()
    }
    pub fn world_texture_usage(&self) -> gpu_world::TextureUsage {
        self.scene3d.world_textures.usage()
    }

    /// Color submissions and camera-frustum rejections since renderer creation.
    pub fn scene_draw_stats(&self) -> SceneDrawStats {
        self.scene3d.stats
    }

    /// Cumulative cubemap uploads for SceneView3D environment probes.
    pub fn scene_environment_uploads(&self) -> u64 {
        self.scene3d.environment_uploads()
    }

    /// Cumulative depth passes used to update SceneView3D shadow maps.
    pub fn scene_shadow_passes(&self) -> u64 {
        self.scene3d.shadow_passes()
    }

    #[doc(hidden)]
    pub fn set_scene_observation(&mut self, generation: u64, enabled: bool) {
        if self.scene_generation != generation {
            self.render_graph = Default::default();
            self.paint_trees = Default::default();
            self.mixed_trees = Default::default();
            self.fill_commands = Default::default();
            self.viewport_gpu_timing.invalidate();
            self.scene3d.viewport_collector.set_gpu(None);
            self.scene3d.viewport_collector.reset_frame_timing();
        }
        self.scene_generation = generation;
        self.inspect_scene = enabled;
    }

    #[doc(hidden)]
    pub fn scene_changes(&self) -> xrack_runtime::SceneChanges {
        self.scene_changes
    }

    /// Enable or disable merging compatible display list entries.
    pub fn set_display_batching_enabled(&mut self, enabled: bool) {
        self.display_batching = enabled;
    }

    #[doc(hidden)]
    pub fn set_cached_layer_compositing_enabled(&mut self, enabled: bool) {
        self.cached_layer_compositing = enabled;
    }

    pub fn display_batch_stats(&self) -> DisplayBatchStats {
        self.display_batch_stats
    }

    /// Compare rectangle fills and batches with the general painter in tests.
    #[doc(hidden)]
    pub fn set_rectangle_optimization_enabled(&mut self, enabled: bool) {
        self.rectangle_batches.disabled = !enabled;
    }

    /// Compare atlas submission strategies in GPU tests.
    #[doc(hidden)]
    pub fn set_atlas_batching_enabled(&mut self, enabled: bool) {
        self.rectangle_batches.eager_atlas_submission = !enabled;
    }

    #[doc(hidden)]
    pub fn set_fractional_rounded_tile_retention_enabled(&mut self, enabled: bool) {
        self.rectangle_batches.reset_fractional_tiles_each_frame = !enabled;
    }

    /// Compare demand-only and batched capsule atlas updates in benchmarks.
    #[doc(hidden)]
    pub fn set_capsule_warmup_enabled(&mut self, enabled: bool) {
        self.rectangle_batches.capsule_warmup_disabled = !enabled;
    }

    #[doc(hidden)]
    pub fn rounded_tile_rasterizations(&self) -> usize {
        self.rectangle_batches.rounded_tile_rasterizations()
    }

    #[doc(hidden)]
    pub fn gpu_marker_instances(&self) -> u64 {
        self.rectangle_batches.gpu_markers
    }

    #[doc(hidden)]
    pub fn rectangle_batch_draws(&self) -> u64 {
        self.rectangle_batches.draws
    }

    #[doc(hidden)]
    pub fn rectangle_palette_uploads(&self) -> u64 {
        self.rectangle_batches.palette_uploads
    }

    #[doc(hidden)]
    pub fn rounded_rectangle_batch_draws(&self) -> u64 {
        self.rectangle_batches.rounded_draws
    }

    pub fn take_painted_combo_completion(&mut self) -> Option<ComboCompletion> {
        self.painted_combo_completion.take()
    }

    /// Set the host color scheme used by windows that request `system`.
    pub fn set_system_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        std::mem::replace(&mut self.system_color_scheme, scheme) != scheme
    }

    /// Increase contrast in the default palette according to the host accessibility setting.
    pub fn set_system_increased_contrast(&mut self, increased: bool) -> bool {
        std::mem::replace(&mut self.system_increased_contrast, increased) != increased
    }

    /// Show on/off symbols in the built-in switch track according to the host preference.
    pub fn set_system_switch_labels(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.system_switch_labels, enabled) != enabled
    }

    /// Outline buttons when the host requests visible button shapes.
    pub fn set_system_button_shapes(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.system_button_shapes, enabled) != enabled
    }

    /// Mark selected tabs and choices with shapes when requested by the host.
    pub fn set_system_differentiate_without_color(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.system_differentiate_without_color, enabled) != enabled
    }

    fn palette(&self, scene: &Node) -> Palette {
        Palette::resolve(
            self.theme,
            scene,
            self.system_color_scheme,
            self.system_increased_contrast,
            self.system_switch_labels,
            self.system_button_shapes,
            self.system_differentiate_without_color,
        )
    }

    /// Draw into a caller-owned render attachment, in logical pixels at the given scale.
    pub fn draw(
        &mut self,
        scene: &Node,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
    ) -> Result<LayoutNode, String> {
        let (layout, frame) = self.prepare_draw(scene, target, scale, input)?;
        self.paint_frame(scene, &layout, target, frame)?;
        Ok(layout)
    }

    /// Render a complete offscreen frame. The returned texture can be the
    /// retained viewport when it covers the frame, or the supplied attachment.
    ///
    /// Keep the result alive through GPU access to the texture. If the
    /// fallback is used, the caller is responsible for reusing it safely.
    pub fn draw_offscreen(
        &mut self,
        scene: &Node,
        fallback: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
    ) -> Result<(LayoutNode, OffscreenFrame), String> {
        let (layout, frame) = self.prepare_draw(scene, fallback, scale, input)?;
        let output = self.paint_offscreen_frame(scene, &layout, fallback, frame)?;
        Ok((layout, output))
    }

    fn prepare_draw<'a>(
        &mut self,
        scene: &Node,
        target: &wgpu::Texture,
        scale: f32,
        input: &'a Interaction,
    ) -> Result<(LayoutNode, PaintFrame<'a>), String> {
        let size = target.size();
        validate_extent(
            size.width,
            size.height,
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        let layout = xrack_layout::layout_with_input_cached(
            scene,
            Size::new(size.width as f32 / scale, size.height as f32 / scale),
            &mut self.text,
            input,
            &mut self.row_layouts,
        );
        let frame = PaintFrame {
            input,
            scale,
            theme: self.palette(scene),
            transitions: None,
            indicator_phase: Some(indicator_phase(self.clock.elapsed())),
            cleared_background: None,
            damage: None,
            prepared_layout: None,
        };
        Ok((layout, frame))
    }

    fn paint_offscreen_frame(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        fallback: &wgpu::Texture,
        frame: PaintFrame<'_>,
    ) -> Result<OffscreenFrame, String> {
        self.paint_offscreen_output(scene, layout, fallback, frame, None)
    }

    fn paint_offscreen_output(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        fallback: &wgpu::Texture,
        frame: PaintFrame<'_>,
        output: Option<FrameOutput<'_>>,
    ) -> Result<OffscreenFrame, String> {
        self.offscreen_submission = None;
        self.allow_offscreen_alias = true;
        let result = self.paint_frame_with_transfer(scene, layout, fallback, frame, output, None);
        self.allow_offscreen_alias = false;
        let alias = self.offscreen_alias.take();
        result?;
        Ok(alias.unwrap_or_else(|| OffscreenFrame {
            texture: fallback.clone(),
            _reader: None,
        }))
    }

    /// Draw a scene with the viewport layout used for input and virtual rows.
    pub fn draw_with_layout(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
    ) -> Result<(), String> {
        self.draw_with_transitions(
            scene,
            layout,
            target,
            scale,
            input,
            &StackTransitions::default(),
        )
    }

    /// Render into a caller-owned texture and return the fence for this output.
    /// Polling this index need not wait for unrelated later queue submissions.
    /// An elided frame has no new fence. Use a queue-wide wait if its previous
    /// producer is unknown. This is for synchronous recording, not a window job.
    #[cfg(not(target_family = "wasm"))]
    pub fn submit_with_layout(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
    ) -> Result<Option<wgpu::SubmissionIndex>, String> {
        if self.window_handoff {
            return Err("cannot request an offscreen fence during a window handoff".into());
        }
        self.offscreen_submission = None;
        self.draw_with_layout(scene, layout, target, scale, input)?;
        Ok(self.offscreen_submission.take())
    }

    pub fn draw_with_transitions(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<(), String> {
        let size = target.size();
        validate_extent(
            size.width,
            size.height,
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        self.paint_frame(
            scene,
            layout,
            target,
            PaintFrame {
                input,
                scale,
                theme: self.palette(scene),
                transitions: Some(transitions),
                indicator_phase: Some(indicator_phase(self.clock.elapsed())),
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            },
        )
    }

    /// Draw a window frame, reusing the previous image for bounded repaint work.
    /// The supplied texture may be a different swapchain image on every call.
    pub fn draw_window(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<WindowDamage, String> {
        self.draw_window_with_layout(scene, (layout, None), target, scale, input, transitions)
    }

    /// Reuse the geometry of a prepared layout while the window keeps it alive.
    pub fn draw_window_prepared(
        &mut self,
        scene: &Node,
        layout: &Rc<LayoutNode>,
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<WindowDamage, String> {
        let result = self.draw_window_with_layout(
            scene,
            (layout, Some(layout)),
            target,
            scale,
            input,
            transitions,
        );
        self.queue_underlay = None;
        result
    }

    /// Host certification for this drawable only. Its surface must have
    /// declared the matching sRGB view format at configuration.
    #[doc(hidden)]
    pub fn arm_window_underlay(&mut self, target: &wgpu::Texture) {
        self.queue_underlay =
            (target.format() == wgpu::TextureFormat::Rgba8Unorm).then(|| target.clone());
    }

    fn draw_window_with_layout(
        &mut self,
        scene: &Node,
        (layout, prepared_layout): (&LayoutNode, Option<&Rc<LayoutNode>>),
        target: &wgpu::Texture,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<WindowDamage, String> {
        validate_extent(
            target.width(),
            target.height(),
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        self.sync_scene_producers(scene);
        rdg::requested(scene, || {
            self.paint_window(
                scene,
                layout,
                target,
                PaintFrame {
                    input,
                    scale,
                    theme: self.palette(scene),
                    transitions: Some(transitions),
                    indicator_phase: Some(indicator_phase(self.clock.elapsed())),
                    cleared_background: None,
                    damage: None,
                    prepared_layout,
                },
            )
        })
    }

    /// Set the development overlay for the next frame in window coordinates.
    #[doc(hidden)]
    pub fn set_inspection_outline(&mut self, bounds: Option<Rect>) {
        self.inspection_outline = bounds;
    }

    fn paint_frame(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        self.paint_frame_with_transfer(scene, layout, target, frame, None, None)
    }

    fn paint_frame_with_transfer(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
        transfer: Option<FrameOutput<'_>>,
        capture_damage: Option<&mut window_damage::WindowCaptureDamage<'_>>,
    ) -> Result<(), String> {
        if !self.canvas_tiles.synchronous {
            self.canvas_frame_scale = frame.scale;
        }
        #[cfg(xrg_live)]
        let mut trace_stages = scene3d::xrg_frame::Stages::start();
        #[cfg(xrg_live)]
        if let Some(controller) = self.scene3d.frame_controller.as_mut() {
            controller.begin(target, frame.scale);
        }
        self.sync_scene_producers(scene);
        if self.scene3d.animated_effects() {
            self.retained_layers
                .invalidate_layers_where(&mut self.canvas, scene3d::contains_animated_effects);
        }
        let extension_redraws = &self.scene3d.extension_redraws;
        if extension_redraws.active() {
            self.retained_layers
                .invalidate_layers_where(&mut self.canvas, |node| {
                    extension_redraws.affects_layer(node)
                });
        }
        self.text.begin_label_frame();
        self.inline_target = (frame.damage.is_none()
            && capture_damage.is_none()
            && !frame.input.has_system_back_offset()
            && matches!(item_paint(scene), ItemPaint::Window)
            && scene.opacity() == 1.0
            && !layout.has_ancestor_clip_chain()
            && layout.child_clip_shape().is_none()
            && !frame.transitions.is_some_and(StackTransitions::is_active))
        .then(|| target.clone());
        self.scene3d.bundle_builds = self.detach_composition().then(Default::default);
        let result = self.record_frame(scene, layout, target, frame, transfer, capture_damage);
        #[cfg(xrg_live)]
        trace_stages.mark("whole-record");
        if result.is_ok()
            && !self.canvas_tiles.synchronous
            && let Err(error) = self.record_canvas_viewports(scene, layout, frame)
        {
            tracing::debug!(%error, "Canvas viewport history capture failed");
        }
        let submitted_at = (result.is_ok()
            && (self.scene3d.viewport_collector.tracks_frame_timing()
                || scene.contains_scene_feature(xrack_runtime::SceneFeature::SceneViewport)))
        .then(Instant::now);
        self.viewport_textures.finish_frame(result.is_ok());
        self.viewport_textures.finish_canvas_frame(&mut self.canvas);
        self.scene3d.finish_frame(result.is_ok());
        self.needs_redraw |= result.is_ok()
            && (self.scene3d.animated_effects() || self.scene3d.extension_redraws.active());
        let resources = result
            .as_ref()
            .ok()
            .and_then(|()| self.scene3d.viewport_collector.resource_sample_due())
            .map(|time| {
                let backend = self.adapter.get_info().backend.to_str();
                (
                    time,
                    self.scene3d
                        .resource_snapshot(backend, &self.device, &self.viewport_textures),
                )
            });
        self.needs_redraw |=
            self.scene3d
                .viewport_collector
                .finish_samples(result.is_ok(), submitted_at, resources);
        self.needs_redraw |= self.scene_texture_sizes.finish_frame(result.is_ok());
        self.inline_target = None;
        if result.is_err() {
            self.window_passes.clear();
            #[cfg(not(target_family = "wasm"))]
            {
                self.window_handoff = false;
                self.window_transfer = None;
                self.window_commands = None;
            }
            self.viewport_gpu_timing.start_frame(None);
            self.custom_encoder = Default::default();
            self.scene3d.discard_recorded_passes();
            if let Some(compositor) = &mut self.layer_compositor {
                compositor.discard_pending_instances();
            }
            self.retained_layers.reset_canvas();
            if !self.canvas_tiles.synchronous {
                self.canvas_tiles.clear_strategies();
            }
            self.canvas_font_context = Rc::new(());
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(job) = self.window_commands.as_mut() {
            job.retire = self.scene3d.transient_textures.take_retirement();
        } else {
            self.scene3d.transient_textures.finish_frame(&self.queue);
        }
        #[cfg(target_family = "wasm")]
        self.scene3d.transient_textures.finish_frame(&self.queue);
        if let Some(t) = &mut self.scene3d.triangle_calibration {
            t.end(result.is_ok());
        }
        #[cfg(xrg_live)]
        if let Some(controller) = self.scene3d.frame_controller.as_mut() {
            controller.end(result.is_ok());
            if result.is_ok() {
                self.xrg_trim_frame();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if result.is_ok() {
            self.maintain_residency();
        }
        result
    }

    fn sync_scene_producers(&mut self, scene: &Node) {
        self.sync_scene_render_extensions(scene);
        let native = scene3d::item_textures::native_texture_revision();
        if self.native_texture_revision != native {
            self.native_texture_revision = native;
            self.window_damage = Default::default();
            self.retained_layers.invalidate_feature_layers(
                &mut self.canvas,
                xrack_runtime::SceneFeature::SceneViewport,
            );
        }
    }

    /// Synchronize native render extensions and report whether this scene needs painting.
    #[doc(hidden)]
    pub fn sync_scene_render_extensions(&mut self, scene: &Node) -> bool {
        if self.scene_extensions.is_current() {
            return false;
        }
        let current = scene3d::extensions::RegistrySnapshot::current();
        let changed = self.scene_extensions.changed_names(&current);
        let affected = |node: &Node| scene3d::extensions::uses_changed_extension(node, &changed);
        let redraw = affected(scene);
        self.retained_layers
            .invalidate_layers_where(&mut self.canvas, affected);
        if redraw {
            self.window_damage.invalidate_scene_sources();
        }
        self.scene_extensions = current;
        redraw
    }

    fn record_frame(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
        transfer: Option<FrameOutput<'_>>,
        mut capture_damage: Option<&mut window_damage::WindowCaptureDamage<'_>>,
    ) -> Result<(), String> {
        let warmup_start = self
            .glyph_masks
            .atlas_pipeline_warmup_pending()
            .then(Instant::now);
        self.submit_opacity_atlas();
        let inspection_outline = self.inspection_outline.take();
        let PaintFrame {
            input,
            scale,
            theme,
            ..
        } = frame;
        self.text.set_window(scene);
        self.canvas_tiles.begin_frame();
        let canvas_changed = !Rc::ptr_eq(&self.canvas_font_context, self.text.context_key());
        if canvas_changed {
            self.canvas = self
                .create_auxiliary_canvas()
                .map_err(|error| error.to_string())?;
            self.canvas_font_context = self.text.context_key().clone();
            self.text.label_glyphs.get_mut().reset_canvas();
            self.glyph_masks = Default::default();
            self.images = image::Images::default();
            self.scroll_images = Default::default();
            self.retained_layers.reset_canvas();
            self.canvas_tiles.reset_canvas();
            self.viewport_textures.reset_canvas();
            self.scene_item_textures.clear();
        }
        self.spatial_snapshots.begin_frame(canvas_changed);
        self.builtin_nodes.begin_frame();
        self.glyph_masks.begin_frame();
        self.vector_paths.begin_frame();
        self.rectangle_batches.begin_frame(canvas_changed);
        self.flat_batches.begin_frame();
        self.paint_trees.begin_frame(frame.scale);
        if self.subtree_geometry {
            self.render_graph.synchronize(scene);
        }
        self.mixed_trees.begin_frame(canvas_changed);
        self.fill_commands.begin_frame();
        self.sprites.begin_frame(canvas_changed);
        self.row_paint.begin_frame();
        if self.cache_opaque_layers || self.inspect_scene {
            self.scene_changes = self.render_scene.synchronize(scene, self.scene_generation);
        }
        self.scene3d.transient_textures.begin_frame();
        self.viewport_textures.begin_frame();
        let gpu_supported = self
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY);
        self.scene3d
            .begin_frame(scene, gpu_supported, self.clock.elapsed());
        self.needs_redraw = false;
        {
            let _poll = encoding::span(encoding::Phase::Poll);
            self.poll_viewport_gpu_timing();
        }
        self.viewport_gpu_timing
            .start_render(self.scene3d.viewport_collector.gpu_frame());
        if let Some(t) = &mut self.scene3d.triangle_calibration
            && let Some(tx) = t.begin(&mut self.scene3d.stats)
        {
            self.viewport_gpu_timing.measure_geometry(tx);
        }
        #[cfg(xrg_live)]
        let reserved = self
            .scene3d
            .frame_controller
            .as_ref()
            .is_some_and(|c| c.exclusive());
        #[cfg(not(xrg_live))]
        let reserved = false;
        let _specializations = self.begin_specializations(reserved);
        #[cfg(xrg_live)]
        let frame_trial = self.scene3d.begin_forward_measurement(&self.device);
        #[cfg(xrg_live)]
        if let Some(tx) = frame_trial {
            self.viewport_gpu_timing.measure(tx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.compilation
                .begin_frame(&self.device, &mut self.viewport_gpu_timing);
            if let Some(divisor) = self.compilation.upload_divisor() {
                self.scene3d.world_textures.limit_frame_uploads(divisor);
            }
        }
        self.scene3d.reconstruction.begin(
            &self.device,
            &mut self.viewport_gpu_timing,
            &self.scene3d.viewport_collector,
            &mut self.scene3d.stats,
        );
        let _ui_timing = self.viewport_gpu_timing.ui_scope(&self.device);
        self.custom_encoder = Default::default();
        self.viewport_submitted_early = false;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.text.begin_color_glyph_frame(canvas_changed);
        self.retained_layers.begin_frame(&mut self.canvas);
        self.retained_layers
            .sync_font_defaults(&mut self.canvas, self.text.default_style());
        self.painted_combo_completion = None;
        let size = target.size();
        let scrim_bounds = Rect::new(
            0.0,
            0.0,
            size.width as f32 / scale,
            size.height as f32 / scale,
        );
        let window_background = window_clear_background(scene, layout, scrim_bounds, scale);
        self.images.begin_frame();
        self.scroll_images.begin_frame();
        let other_textures_changed = self.prepare_scene_item_textures(scene, layout, frame)?;
        if !self.canvas_tiles.synchronous
            && let Err(error) = self.prepare_canvas_viewport_scaling(scene, layout, frame)
        {
            tracing::debug!(%error, "Canvas viewport history could not be scaled");
        }
        let changed_captures = self.scene_item_textures.capture_changes();
        let textures_changed = other_textures_changed || !changed_captures.is_empty();
        if textures_changed {
            self.retained_layers
                .invalidate_layers_where(&mut self.canvas, |node| {
                    self.scene_item_textures.affects_images(node)
                });
        }
        let regions = capture_damage
            .as_mut()
            .and_then(|plan| plan.resolve(other_textures_changed, changed_captures));
        let replay = capture_damage
            .as_ref()
            .zip(regions.as_ref())
            .and_then(|(plan, regions)| plan.replay(regions));
        let frame = PaintFrame {
            damage: if capture_damage.is_some() {
                regions.as_ref().map(|regions| PaintDamage {
                    regions,
                    replay: replay.as_ref(),
                    solid_fills: &[],
                })
            } else if textures_changed {
                None
            } else {
                frame.damage
            },
            ..frame
        };
        let _ui = encoding::span(encoding::Phase::Ui);
        let mut live_paints = Vec::new();
        let fullscreen_viewport = SCENE_3D_ENABLED
            && self.cached_layer_compositing
            && self.display_batching
            && self.inline_target.is_some()
            && frame.damage.is_none()
            && self.compose_fullscreen_viewport(scene, layout, target, frame, scrim_bounds)?;
        if !fullscreen_viewport {
            self.viewport_blit.release_source();
        }
        let composed = if fullscreen_viewport {
            true
        } else if self.cached_layer_compositing
            && self.display_batching
            && self.inline_target.is_some()
            && layer_compositor::supports_target(target)
            && let Some(background) = window_background
        {
            if let Some(composition) =
                DisplayList::cached_layers(self, scene, layout, frame, background)
            {
                self.retain_composited_layers(&composition.layers);
                let encoded = self.encode_cached_layers(
                    target,
                    background,
                    scale,
                    composition.layers,
                    composition.scrolls,
                )?;
                self.needs_redraw |= encoded && composition.animating;
                if encoded {
                    live_paints = composition.live_paints;
                }
                encoded
            } else if !self.rectangle_batches.disabled
                && let Some(layers) = DisplayList::window_opaque_rectangles(
                    scene,
                    layout,
                    scale,
                    layer_compositor::rectangle_instance_limit(&self.device),
                )
            {
                self.encode_cached_layers(target, background, scale, layers, Vec::new())?
            } else if let Some(images) =
                DisplayList::window_image_quads(self, scene, layout, scale)?
            {
                self.encode_window_image_quads(target, background, &images)?
            } else {
                false
            }
        } else {
            false
        };
        let mut canvas_started = false;
        if !composed
            && !frame
                .damage
                .is_some_and(|damage| damage.regions.rectangles().is_empty())
        {
            let cleared_background = self
                .display_batching
                .then(|| view_frame_background(scene, layout, scrim_bounds, frame))
                .flatten()
                .or_else(|| {
                    window_background.map(|color| ClearBackground {
                        color,
                        root: scene,
                        surface: frame
                            .damage
                            .is_none()
                            .then(|| first_clear_colored_panel(scene, layout, color, None))
                            .flatten(),
                    })
                });
            self.start_frame_canvas(target, scale, &mut canvas_started);
            let clear = color(
                cleared_background
                    .as_ref()
                    .map_or(theme.window, |background| background.color),
            );
            if let Some(damage) = frame.damage {
                for &DamageRect {
                    x,
                    y,
                    width,
                    height,
                } in damage.regions.rectangles()
                {
                    self.canvas.clear_rect(x, y, width, height, clear);
                }
            } else {
                self.canvas.clear_rect(0, 0, size.width, size.height, clear);
            }
            if !is_window_overlay(scene.kind) {
                let root_frame = PaintFrame {
                    cleared_background: cleared_background.as_ref(),
                    ..frame
                };
                if !self.draw_window_opacity_groups(scene, layout, root_frame)? {
                    self.paint(scene, layout, &mut Vec::new(), root_frame, false)?;
                }
            }
        }
        for paint in live_paints {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            paint.paint(self, frame)?;
        }
        for path in input.overlay_layers(layout) {
            let (Some(node), Some(item)) = (scene.at_path(path), layout.at_path(path)) else {
                continue;
            };
            if !node.is_modal() && !input.allows_popup(layout, path) {
                continue;
            }
            self.start_frame_canvas(target, scale, &mut canvas_started);
            if node.boolean("dim", node.is_modal()) {
                let reveal = input.closing_drawer_scrim(scene, layout, path);
                self.paint_overlay_scrim(scrim_bounds, theme, reveal);
            }
            self.paint(node, item, &mut path.to_vec(), frame, false)?;
        }
        if let Some((node, viewport, reveal)) = input.opening_drawer_preview(scene, layout) {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            if node.boolean("dim", node.is_modal()) {
                self.paint_overlay_scrim(scrim_bounds, theme, reveal);
            }
            let (shell, item, displacement) =
                xrack_layout::layout_drawer_opening(node, viewport, reveal, &mut self.text);
            self.canvas.save();
            self.canvas
                .intersect_scissor(viewport.x, viewport.y, viewport.width, viewport.height);
            self.canvas.translate(displacement.x, displacement.y);
            let result = self.paint(
                &shell,
                &item,
                &mut Vec::new(),
                PaintFrame {
                    input: &Interaction::default(),
                    transitions: None,
                    ..frame
                },
                false,
            );
            self.canvas.restore();
            result?;
        }
        if let Some(menu) = input.choice_menu(scene, layout) {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            self.paint_choice_menu(&menu, frame)?;
        }
        for panel in input.menu_panels(scene, layout) {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            controls::menu_panel(
                &mut self.canvas,
                &self.text,
                theme,
                panel,
                &mut self.images,
                scale,
            )?;
        }
        if input.touch_selection_target().is_some() {
            let handles = self.text.touch_selection_handles(scene, layout, input);
            if !handles.is_empty() {
                self.start_frame_canvas(target, scale, &mut canvas_started);
                for handle in &handles {
                    handle.paint(&mut self.canvas, color(theme.focus));
                }
                self.paint_editor_lens(scene, layout, &handles, scrim_bounds, frame)?;
            }
        }
        if let Some(popup) = input
            .table_validation_popup(scene, layout)
            .or_else(|| input.tooltip_popup(scene, layout))
        {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            let viewport = Rect::new(
                0.0,
                0.0,
                size.width as f32 / scale,
                size.height as f32 / scale,
            );
            let (surface, overlay) = xrack_layout::layout_tooltip(popup, viewport, &mut self.text);
            self.paint(
                &surface,
                &overlay,
                &mut Vec::new(),
                PaintFrame {
                    input: &Interaction::default(),
                    scale,
                    theme,
                    transitions: None,
                    indicator_phase: frame.indicator_phase,
                    cleared_background: None,
                    damage: None,
                    prepared_layout: None,
                },
                false,
            )?;
        }
        if let Some(bounds) =
            inspection_outline.filter(|rect| rect.width >= 3.0 && rect.height >= 3.0)
        {
            self.start_frame_canvas(target, scale, &mut canvas_started);
            let rect = bounds.inset(1.5);
            let mut outline = Path::new();
            outline.rect(rect.x, rect.y, rect.width, rect.height);
            self.canvas.fill_path(
                &outline,
                &Paint::color(xrack_painter::Color::rgba(55, 186, 255, 32)),
            );
            let mut stroke = Paint::color(xrack_painter::Color::rgb(83, 205, 255));
            stroke.set_line_width(3.0);
            self.canvas.stroke_path(&outline, &stroke);
        }
        if SCENE_3D_ENABLED {
            self.needs_redraw |=
                self.scene3d
                    .preload_resources(scene, layout, &self.device, &self.queue);
        }
        if let Some(damage) = frame.damage
            && !damage.solid_fills.is_empty()
        {
            // These disjoint opaque writes replace the raw GPU fills that
            // would follow the replay. Keep them in the same canvas pass.
            self.canvas.reset();
            self.canvas.scale(scale, scale);
            self.rectangle_batches.draw_squares(
                &mut self.canvas,
                scale,
                scrim_bounds,
                damage.solid_fills,
            );
        }
        self.rectangle_batches.warm_capsules();
        self.rectangle_batches.upload(&mut self.canvas)?;
        if !canvas_changed
            && warmup_start
                .is_some_and(|started| started.elapsed() <= std::time::Duration::from_millis(1))
        {
            // Spend the one-time setup cost in a later short frame, with no
            // extra submission or change to the presented image.
            self.glyph_masks.warm_atlas_pipelines(&mut self.canvas);
        }
        self.viewport_gpu_timing
            .finish_scene(&self.device, &mut self.custom_encoder);
        self.scene3d.stats.viewport_frame_aliases += u64::from(self.offscreen_alias.is_some());
        let (transfer, readback) = match transfer {
            Some(FrameOutput::Transfer(buffer)) => (Some(buffer), None),
            Some(FrameOutput::Snapshot(slot, buffer)) => {
                let source = self
                    .offscreen_alias
                    .as_ref()
                    .map_or(target, OffscreenFrame::texture);
                let mut encoder = self.device.create_command_encoder(&Default::default());
                *slot = Some(PixelReadback::encode(
                    &self.device,
                    &mut encoder,
                    source,
                    buffer,
                ));
                (None, Some(encoder))
            }
            None => (None, None),
        };
        #[cfg(not(target_family = "wasm"))]
        if std::mem::take(&mut self.window_handoff)
            && !self.allow_offscreen_alias
            && !self.using_capture_canvas()
        {
            self.capture_window_job(target, transfer);
        } else {
            self.submit_canvas_with_transfer(target, transfer, readback);
        }
        #[cfg(target_family = "wasm")]
        self.submit_canvas_with_transfer(target, transfer, readback);
        #[cfg(not(target_arch = "wasm32"))]
        if self.viewport_submitted_early {
            static PREPARE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *PREPARE
                .get_or_init(|| std::env::var_os("XRACK_OVERLAY_PREWARM").is_none_or(|v| v != "0"))
            {
                xrack_assets::prepare_svg_draws(|| {
                    self.canvas
                        .renderer_mut()
                        .prepare_overlay_pipelines(target.format())
                });
            }
        }
        self.viewport_gpu_timing.submitted_canvas(
            self.viewport_submitted_early,
            self.opacity_atlas_stats().groups,
        );
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.text.end_color_glyph_frame(&mut self.canvas);
        self.images.end_frame(&mut self.canvas);
        self.retained_layers
            .finish_frame(&mut self.canvas, &self.render_scene);
        Ok(())
    }

    fn create_auxiliary_canvas(&self) -> Result<Canvas<WGPURenderer>, xrack_painter::ErrorKind> {
        let renderer = canvas_renderer(&self.instance, &self.device, &self.queue, self.backend);
        #[cfg(not(target_family = "wasm"))]
        let renderer = {
            let mut aux = renderer;
            aux.share_render_thread(self.canvas.renderer());
            aux
        };
        Canvas::new_with_text_context(renderer, self.text.context().clone())
    }

    fn start_frame_canvas(&mut self, target: &wgpu::Texture, scale: f32, started: &mut bool) {
        if !*started {
            if let Some(source) = self.offscreen_alias.take() {
                self.blit_fullscreen_viewport(source.texture, target);
            }
            let size = target.size();
            self.canvas.set_size(size.width, size.height, scale);
            self.canvas.reset();
            self.canvas.scale(scale, scale);
            // Populate the atlas before the first live paint. A frame drawn
            // entirely by the compositor can leave the work queued.
            if self.display_batching && self.glyph_masks.has_pending() {
                self.glyph_masks.prepare(&mut self.canvas);
            }
            *started = true;
        }
    }

    fn submit_canvas(&mut self, target: &wgpu::Texture) {
        self.submit_canvas_with_transfer(target, None, None);
    }

    fn finish_scene_encoder(
        &mut self,
        _plan: &mut rdg::PreparedSubmission,
    ) -> Option<(wgpu::CommandBuffer, Vec<wgpu::CommandBuffer>)> {
        let (packets, encoder) = self.custom_encoder.take()?;
        self.scene3d.finish_uploads(&encoder);
        if packets.is_empty() {
            return Some((encoder.finish(), Vec::new()));
        }
        #[cfg(not(target_family = "wasm"))]
        let mut commands = _plan
            .record_scene(packets)
            .into_iter()
            .chain(std::iter::once_with(|| encoder.finish()));
        #[cfg(target_family = "wasm")]
        let mut commands = packets
            .into_iter()
            .map(|p| p.finish())
            .chain(std::iter::once_with(|| encoder.finish()));
        Some((commands.next()?, commands.collect()))
    }

    fn submit_scene_prefix(&mut self, stage: render_graph::Stage) -> bool {
        let mut plan = rdg::PreparedSubmission::default();
        let Some((first, rest)) = self.finish_scene_encoder(&mut plan) else {
            return false;
        };
        let prefix = self.scene3d.reconstruction.take_prefix();
        #[cfg(not(target_family = "wasm"))]
        plan.scene_position(stage, prefix.is_some());
        let batch = render_graph::Submission::default()
            .set(stage, Some(first))
            .with_prefix(stage, prefix)
            .append(stage, rest);
        #[cfg(not(target_family = "wasm"))]
        plan.submit(batch, &self.queue, [None, None]);
        #[cfg(target_family = "wasm")]
        batch.submit(&self.queue);
        true
    }

    fn submit_canvas_with_transfer(
        &mut self,
        target: impl Into<xrack_painter::renderer::WGPURenderOutput>,
        transfer: Option<wgpu::CommandBuffer>,
        mut readback: Option<wgpu::CommandEncoder>,
    ) {
        let _timing = encoding::span(encoding::Phase::Encode);
        let encoding = embedded_profile::span(embedded_profile::Phase::Encode);
        if self.rectangle_batches.eager_atlas_submission {
            self.submit_opacity_atlas();
        }
        xrack_runtime::update_profile::submit_gpu();
        let rounded = self.rectangle_batches.take_rounded_commands();
        let opacity = self.take_opacity_atlas_commands();
        #[cfg(not(target_family = "wasm"))]
        let recorded = self.custom_encoder.drain_recorded();
        let coverage = self.images.prepare_coverage();
        let target = target.into();
        // Immediate submissions share the packet's identity map. Only
        // apply a full-view declaration to a complete 2D output.
        #[cfg(not(target_family = "wasm"))]
        let shape = {
            let output = target.view.texture();
            if output.mip_level_count() == 1
                && output.depth_or_array_layers() == 1
                && output.width() == target.width
                && output.height() == target.height
                && output.format() == target.format
                && (!recorded.is_empty() || rdg::capturing())
            {
                let pixels = readback.as_ref().map(|_| {
                    self.offscreen_alias
                        .as_ref()
                        .map_or(output, OffscreenFrame::texture)
                });
                rdg::WindowShape::describe(
                    output,
                    None,
                    &recorded,
                    &[],
                    [None, None, Some(self.canvas.pending_attachments(output))],
                    [None, coverage.as_ref().map(|d| d.target())],
                    pixels,
                )
                .map(|shape| shape.with_packets(self.custom_encoder.packet_count()))
            } else {
                None
            }
        };
        #[cfg(target_family = "wasm")]
        let shape = None;
        let mut prepared = self.submissions.prepare(
            &[
                (Stage::Rounded, rounded.is_some()),
                (Stage::OpacitySource, opacity[0].is_some()),
                (Stage::Opacity, opacity[1].is_some()),
                (Stage::Scene, !self.custom_encoder.is_none()),
                (Stage::Coverage, coverage.is_some()),
                (Stage::Canvas, true),
                (Stage::Transfer, transfer.is_some()),
                (Stage::Readback, readback.is_some()),
            ],
            rdg::Attachments {
                canvas: Some(rdg::Kind::Attachment {
                    size: [target.width, target.height],
                    format: target.format,
                    samples: target.view.texture().sample_count(),
                }),
                coverage: coverage.as_ref().map(|p| p.atlas()),
                ..Default::default()
            },
            false,
            shape,
        );
        #[cfg(not(target_family = "wasm"))]
        let recording =
            coverage.map(|p| rdg::start_coverage(p, &self.device, &self.queue, true, &prepared));
        let native_prefix = self.scene3d.reconstruction.take_prefix();
        #[cfg(not(target_family = "wasm"))]
        prepared.scene_position(Stage::Scene, native_prefix.is_some());
        #[cfg(not(target_family = "wasm"))]
        if native_prefix.is_none() {
            prepared.enable_queue(&self.compute, &self.scene_queue);
        }
        let (commands, chunks) = self
            .finish_scene_encoder(&mut prepared)
            .map_or((None, Vec::new()), |(first, rest)| (Some(first), rest));
        #[cfg(target_family = "wasm")]
        let image_coverage = coverage.map(|p| p.encode(&self.device, &self.queue));
        // Rounded tiles feed the opacity atlas, and both feed the canvas.
        // The window can read the backing image only after the canvas writes it.
        if transfer.is_some() {
            xrack_runtime::update_profile::transfer_window_image();
        }
        let before = self.subtree_geometry_stats();
        let canvas = self.canvas.flush_to_output(target);
        #[cfg(not(target_family = "wasm"))]
        let image_coverage = recording.map(|p| p.finish());
        let after = self.subtree_geometry_stats();
        let bytes = after.geometry_bytes.saturating_sub(before.geometry_bytes)
            + after
                .glyph_patch_bytes
                .saturating_sub(before.glyph_patch_bytes);
        if bytes > 0 {
            xrack_runtime::update_profile::geometry_upload(bytes as usize);
        }
        if after.reused_draws > before.reused_draws {
            xrack_runtime::update_profile::reused_geometry();
        }
        if let Some(queries) = self.viewport_gpu_timing.take_ui_resolve() {
            queries.encode(&self.device, &mut readback);
        }
        let timings = readback.map(wgpu::CommandEncoder::finish);
        drop(encoding);
        drop(_timing);
        let _queue = encoding::span(encoding::Phase::Submit);
        let _submit = embedded_profile::span(embedded_profile::Phase::Submit);
        use render_graph::{Stage, Submission};
        let [source, mask] = opacity;
        let batch = Submission::default()
            .set(Stage::Rounded, rounded)
            .set(Stage::OpacitySource, source)
            .set(Stage::Opacity, mask)
            .set(Stage::Scene, commands)
            .with_prefix(Stage::Scene, native_prefix)
            .append(Stage::Scene, chunks)
            .set(Stage::Coverage, image_coverage)
            .set(Stage::Canvas, canvas)
            .set(Stage::Transfer, transfer)
            .set(Stage::Readback, timings);
        #[cfg(xrg_live)]
        if let Some(controller) = self.scene3d.frame_controller.as_mut() {
            controller.submission(batch.mask(), false);
        }
        #[cfg(not(target_family = "wasm"))]
        let index = prepared.submit(batch, &self.queue, [None, None]);
        #[cfg(target_family = "wasm")]
        let index = {
            let order = prepared.order(batch.mask());
            batch.submit_planned(&self.queue, order)
        };
        self.offscreen_submission = Some(index);
    }

    fn paint(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        if node.scene_texture_only() {
            return Ok(());
        }
        self.paint_subtree(node, layout, path, frame, in_layout)
    }

    fn paint_subtree(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        // The damage plan expands to a viewport's complete paint extent.
        // Replay that viewport with its usual clips and batch boundaries.
        let frame = if frame.damage.is_some()
            && (window_damage::is_paint_viewport(item_paint(node))
                || window_damage::is_fractional_canvas_viewport(node, layout, frame.scale))
        {
            PaintFrame {
                damage: None,
                ..frame
            }
        } else {
            frame
        };
        self.with_paint_context(node, |renderer| {
            let mut paint = |renderer: &mut Self| {
                renderer.paint_with_transform(node, layout, path, frame, in_layout)
            };
            if let Some(key) = node.text("__canvas-history-replay") {
                renderer.with_canvas_viewport_replay(key, paint)
            } else {
                paint(renderer)
            }
        })
    }

    fn with_paint_context<T>(&mut self, node: &Node, paint: impl FnOnce(&mut Self) -> T) -> T {
        let previous_row = self.geometry_row;
        let previous_mount = self.effect_mount;
        self.geometry_row = node.routing_row_key().or(previous_row);
        self.effect_mount = node.dynamic_mount_key().or(previous_mount);
        let coverage = node
            .boolean("__canvas-device-coverage", false)
            .then(|| self.canvas.set_device_pixel_coverage(true));
        let result = paint(self);
        if let Some(previous) = coverage {
            self.canvas.set_device_pixel_coverage(previous);
        }
        self.geometry_row = previous_row;
        self.effect_mount = previous_mount;
        result
    }

    fn paint_with_transform(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let local = layout.local_transform();
        let pane = layout.table_pane_clip();
        let candidate = self.subtree_geometry
            && !node.children.is_empty()
            && !path.is_empty()
            && (node.properties.has_transform()
                || self.render_graph.boundary(node)
                || node.animations.contains_key("x")
                || node.animations.contains_key("y")
                || (node.children.len() >= 4
                    && !self.canvas.has_batch_root()
                    && (node.properties.contains_key(Prop::X)
                        || node.properties.contains_key(Prop::Y))))
            && layout.visible
            && pane.is_none()
            && frame.damage.is_none()
            && !self.using_capture_canvas()
            && !node.boolean("cache-rendering-hint", false);
        if local.is_identity() && pane.is_none() && !candidate {
            return self.paint_in_space(node, layout, path, frame, in_layout);
        }
        self.canvas.save();
        if let Some((bounds, transform)) = pane {
            let corners = transform.map_corners(bounds);
            let mut mask = Path::new();
            mask.move_to(corners[0].x, corners[0].y);
            for point in &corners[1..] {
                mask.line_to(point.x, point.y);
            }
            mask.close();
            self.canvas.clip_path(&mask, FillRule::NonZero);
        }
        if !local.is_identity() {
            let transform = local.then(canvas_transform(&self.canvas));
            transform::set_canvas_transform(&mut self.canvas, transform);
        }
        let result = if candidate {
            use frame::retained_geometry::Visit;
            let root = Arc::new(self.geometry_root(layout, path));
            let previous = self.canvas.replace_batch_root(Some(root.clone()));
            let painted = match self.visit_tree(&root, node, layout) {
                Visit::Replay => Ok(()),
                visit => {
                    let result = self.paint_in_space(node, layout, path, frame, in_layout);
                    if result.is_ok()
                        && let Visit::Record(scale, marker) = visit
                    {
                        self.record_tree(root.key, scale, marker, node, layout);
                    }
                    result
                }
            };
            self.canvas.replace_batch_root(previous);
            painted
        } else {
            self.paint_in_space(node, layout, path, frame, in_layout)
        };
        self.canvas.restore();
        result
    }

    fn paint_in_space(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let opacity = node.opacity();
        if !layout.visible || opacity == 0.0 {
            return Ok(());
        }
        if let Some(result) =
            self.paint_previous_canvas_viewport(node, layout, path, frame, in_layout)
        {
            return result;
        }
        if items::canvas::has_effects(node) {
            return self.paint_canvas_effects(node, layout, path, frame, in_layout);
        }
        if node.boolean("__canvas-device-coverage", false)
            && self.canvas_source_touches_fractional_edge(node, layout)
        {
            return self.paint_canvas_effects(node, layout, path, frame, in_layout);
        }
        if self.canvas_layer_capture && node.boolean("__canvas-content", false) {
            // The outer Canvas viewport applies at composition. Any clip
            // owned by this content still applies when painting its children.
            return self.paint_element(node, layout, path, frame, in_layout);
        }
        if node.boolean("__canvas-path", false) {
            // Path items have a layout frame for their coordinate mapping, but
            // the enclosing Canvas establishes their actual clip.
            return self.paint_element(node, layout, path, frame, in_layout);
        }
        if items::canvas::uses_ancestor_clip(node) {
            // A Canvas command can carry geometry outside the transformed
            // layout frame, for example after rebasing an existing path.
            let clip = if self.canvas_layer_capture {
                self.canvas_target_bounds()
            } else {
                layout.clip
            };
            return self.paint_group(clip, opacity, |renderer| {
                renderer.paint_element(node, layout, path, frame, in_layout)
            });
        }
        if node.kind == ItemKind::Rectangle
            && (1..=3).contains(&node.children.len())
            && node.routing_row_key().is_some()
            && frame.damage.is_none()
            && frame.cleared_background.is_none_or(|bg| !bg.covers(node))
            && self.display_batching
            && self.subtree_geometry
            && !self.using_capture_canvas()
            && !self.retained_layers.vectors.opacity_passthrough
            && let Some(result) = self.paint_fill_stack(node, layout)
        {
            return result;
        }
        if !self.rectangle_batches.disabled
            && matches!(item_paint(node), ItemPaint::Rectangle)
            && has_device_scale(canvas_transform(&self.canvas), frame.scale)
            && let Some(rectangle) = rectangle::Solid::from_node(node, layout, frame.scale)
            && !rectangle.uses_mask()
        {
            if rectangle.visible() {
                self.draw_primitive(Primitive::Rectangle(rectangle))?;
            }
            return Ok(());
        }
        let content = layout.clip.intersect(layout.bounds);
        let overflow = layout.allows_overflow();
        if (content.width <= 0.0 || content.height <= 0.0)
            && !overflow
            && node.can_skip_clipped_layout_group()
        {
            return Ok(());
        }
        let shadow = shadow::OuterShadow::clipped_for_node(
            node,
            layout,
            frame.scale,
            frame.theme.role(Role::Border),
        );
        // A single tinted mask needs no separate transparent render target.
        // Other paints, descendants, tiled images and shadows still isolate.
        if opacity < 1.0
            && shadow.is_none()
            && !overflow
            && !self.using_capture_canvas()
            && !self.canvas.device_pixel_coverage()
            && canvas_transform(&self.canvas)
                .axis_scales()
                .is_some_and(|[sx, sy]| sx >= 1.0 && sy >= 1.0)
            && let Some((image, tint)) = image::faded_mask(node, layout)
        {
            let presentation = ImagePresentation::for_node(node, image.size(), in_layout);
            return self.paint_group(content, 1.0, |renderer| {
                renderer.images.draw(
                    &mut renderer.canvas,
                    &image,
                    layout.bounds,
                    frame.scale * layout.world_transform().max_scale(),
                    presentation,
                    image::Colorize::MaskLayer(tint, opacity),
                )
            });
        }
        let retain_opaque_group = self.cache_opaque_layers
            && !(frame.damage.is_some() && window_damage::can_clip_surface(node, layout, frame))
            && matches!(item_paint(node), ItemPaint::Rectangle)
            && node
                .color(Prop::BACKGROUND)
                .is_some_and(|color| color.0 & 0xff == 0xff)
            && !node.children.is_empty()
            && corner_radii(node, layout.bounds) == [0.0; 4]
            && content == layout.bounds;
        if !overflow
            && opacity.is_finite()
            && (opacity < 1.0
                || retain_opaque_group
                || node.boolean("cache-rendering-hint", false)
                || shadow
                    .as_ref()
                    .is_some_and(|(shadow, _)| shadow.is_filtered()))
            && self.paint_retained_opacity(node, layout, path, frame, in_layout, shadow.as_ref())?
        {
            return Ok(());
        }
        if !overflow
            && opacity < 1.0
            && self.paint_transient_opacity(
                node,
                layout,
                path,
                frame,
                in_layout,
                retained_layers::OpacitySource::Transient(shadow.as_ref()),
            )?
        {
            return Ok(());
        }
        let mask = self.prepare_shadow_mask(shadow.as_ref(), layout, frame.scale, false)?;
        let shadow = shadow.as_ref().map(|(source, clip)| shadow::ShadowPaint {
            source,
            clip: *clip,
            mask,
        });
        if overflow {
            // The group must cover descendants outside the box, including their
            // paint-only effects. The enclosing viewport is its hard bound.
            return self.paint_group(layout.clip, opacity, |renderer| {
                if let Some(shadow) = shadow {
                    shadow.draw(&mut renderer.canvas);
                }
                renderer.paint_element(node, layout, path, frame, in_layout)
            });
        }
        if shadow.is_none()
            && node.kind == ItemKind::Image
            && node.children.is_empty()
            && node
                .properties
                .get(Prop::SOURCE)
                .is_some_and(image::has_sampling_window)
        {
            // The hard sampling-window geometry owns the tile edges. A second,
            // soft item scissor would fade them on fractional pixel boundaries.
            return self.paint_group(layout.clip, opacity, |renderer| {
                renderer.paint_element(node, layout, path, frame, in_layout)
            });
        }
        let clip = shadow
            .as_ref()
            .map_or(content, |shadow| shadow::union(content, shadow.clip));
        self.paint_group(clip, opacity, |renderer| {
            renderer.paint_element_with_shadow(node, layout, path, frame, in_layout, shadow)
        })
    }

    fn paint_element_with_shadow(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        shadow: Option<shadow::ShadowPaint<'_>>,
    ) -> Result<(), String> {
        if let Some(shadow) = shadow {
            shadow.draw(&mut self.canvas);
            self.paint_group(layout.clip.intersect(layout.bounds), 1.0, |renderer| {
                renderer.paint_element(node, layout, path, frame, in_layout)
            })
        } else {
            self.paint_element(node, layout, path, frame, in_layout)
        }
    }

    fn paint_overlay_scrim(&mut self, bounds: Rect, theme: Palette, reveal: f32) {
        let mut backdrop = Path::new();
        backdrop.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        let mut tint = color(theme.role(Role::Scrim));
        tint.a *= reveal;
        self.canvas.fill_path(&backdrop, &Paint::color(tint));
    }

    fn with_canvas_pixel_offset<T>(
        &mut self,
        offset: [f32; 2],
        draw: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let previous = self.canvas_text_origin;
        self.canvas_text_origin = [previous[0] + offset[0], previous[1] + offset[1]];
        let gradient_origin = self.canvas.gradient_dither_origin();
        if let Some([x, y]) = gradient_origin {
            self.canvas.set_gradient_dither_origin(Some([
                x + f64::from(offset[0]),
                y + f64::from(offset[1]),
            ]));
        }
        let result = draw(self);
        self.canvas.set_gradient_dither_origin(gradient_origin);
        self.canvas_text_origin = previous;
        result
    }

    fn with_paint_layer<T>(
        &mut self,
        effects: &LayerEffects,
        draw: impl FnOnce(&mut Self, bool) -> T,
    ) -> T {
        let [_, _, _, _, x, y] = self.canvas.transform().0;
        let captured = self.canvas.begin_layer(effects);
        let [_, _, _, _, left, top] = self.canvas.transform().0;
        // the painter shifts the transform by the allocated layer's device origin.
        let offset = [(x - left).round(), (y - top).round()];
        let result = self.with_canvas_pixel_offset(offset, |renderer| draw(renderer, captured));
        self.canvas.end_layer();
        result
    }

    fn paint_group(
        &mut self,
        clip: Rect,
        opacity: f32,
        draw: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if opacity == 0.0 || clip.width <= 0.0 || clip.height <= 0.0 {
            return Ok(());
        }
        self.canvas.save();
        let transform = canvas_transform(&self.canvas);
        if transform.axis_scales().is_some() {
            // Intersect in device coordinates. The scissor helper would
            // otherwise invert the active transform with a cutoff that
            // drops valid, strongly minified Canvas paths.
            let clip = transform.map_rect(clip);
            self.canvas.reset_transform();
            self.canvas
                .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
            self.canvas.set_transform(&transform::to_painter(transform));
        } else {
            if opacity < 1.0 {
                // Bound the offscreen allocation in device space while keeping
                // the exact rotated clip for the final composite.
                let capture = transform.map_rect(clip).inset(-1.0);
                self.canvas.reset_transform();
                self.canvas
                    .intersect_scissor(capture.x, capture.y, capture.width, capture.height);
                self.canvas.set_transform(&transform::to_painter(transform));
            }
            let mut mask = Path::new();
            mask.rect(clip.x, clip.y, clip.width, clip.height);
            self.canvas.clip_path(&mask, FillRule::NonZero);
        }
        let layer = opacity < 1.0;
        let inline_target = layer.then(|| self.inline_target.take());
        let previous_mask_deferral = self.glyph_masks.defer_preparation;
        // An isolated layer may suppress its draws. Pending masks should
        // only become ready after their coverage has actually been recorded.
        self.glyph_masks.defer_preparation |= layer;
        let previous_passthrough = self.retained_layers.vectors.opacity_passthrough;
        let result = if layer {
            self.with_paint_layer(
                &LayerEffects::new().with_opacity(opacity),
                |renderer, captured| {
                    if !captured {
                        // In a pass-through layer the painter multiplies alpha into each draw.
                        // A retained mask blends the coverage of several strokes at once.
                        renderer.retained_layers.vectors.opacity_passthrough = true;
                    }
                    draw(renderer)
                },
            )
        } else {
            draw(self)
        };
        self.glyph_masks.defer_preparation = previous_mask_deferral;
        self.retained_layers.vectors.opacity_passthrough = previous_passthrough;
        if let Some(target) = inline_target {
            self.inline_target = target;
        }
        self.canvas.restore();
        result
    }

    fn paint_choice_menu(
        &mut self,
        menu: &xrack_layout::ChoiceMenu<'_>,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let panel = controls::choice_surface(&mut self.canvas, menu, frame.theme);
        let input = Interaction::default();
        let option_frame = PaintFrame {
            input: &input,
            transitions: None,
            ..frame
        };
        let mut artwork = menu.control.combo_option_renderer().map(|template| {
            template
                .render_visible((0..menu.rows.len()).filter_map(|offset| menu.option_input(offset)))
                .into_iter()
        });
        self.paint_group(menu.bounds, 1.0, |renderer| {
            if menu.popup_style().is_some() {
                renderer.canvas.clip_path(&panel, FillRule::NonZero);
            }
            for offset in 0..menu.rows.len() {
                let bounds = controls::choice_content_bounds(menu, frame.theme, offset);
                if let Some(node) = artwork.as_mut().and_then(Iterator::next).flatten() {
                    let layout = xrack_layout::layout_choice_option(
                        &node,
                        bounds,
                        menu.layout_direction,
                        menu.row_enabled(offset),
                        &mut renderer.text,
                    );
                    renderer.paint_group(bounds, 1.0, |renderer| {
                        renderer.paint(&node, &layout, &mut Vec::new(), option_frame, false)
                    })?;
                } else {
                    controls::choice_row(
                        &mut renderer.canvas,
                        &renderer.text,
                        frame.theme,
                        menu,
                        offset,
                        bounds,
                    )?;
                }
                if frame.theme.differentiate_without_color {
                    controls::choice_selection_marks(
                        &mut renderer.canvas,
                        frame.theme,
                        menu,
                        offset,
                        bounds,
                    );
                }
            }
            if let Some(indicator) = menu.scroll_indicator() {
                controls::choice_indicator(&mut renderer.canvas, indicator, frame.theme);
            }
            Ok(())
        })?;
        controls::choice_border(&mut self.canvas, menu, frame.theme);
        Ok(())
    }

    fn paint_element(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        self.paint_element_prefix(node, layout, path, frame, in_layout, usize::MAX)
    }

    fn range_thumb_activity(path: &mut Vec<usize>, input: &Interaction) -> [bool; 2] {
        [0, 1].map(|index| {
            path.push(index);
            let active = input.is_focused(path) || input.is_pressed(path);
            path.pop();
            active
        })
    }

    fn paint_custom_range_thumbs(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let active = Self::range_thumb_activity(path, frame.input);
        let order = if active[0] { [1, 0] } else { [0, 1] };
        for index in order {
            let kind = Node::RANGE_HANDLE_PARTS[index];
            if let Some((slot, part, item)) = layout
                .children_in_paint_order(node)
                .find(|(_, child, _)| child.kind == kind)
            {
                path.push(slot);
                let result = self.paint(part, item, path, frame, false);
                path.pop();
                result?;
            } else if let Some(thumb) = layout.child_at(index) {
                let bounds = thumb.bounds;
                range::knob(
                    &mut self.canvas,
                    frame.theme,
                    Point {
                        x: bounds.x + bounds.width * 0.5,
                        y: bounds.y + bounds.height * 0.5,
                    },
                    bounds.width.min(bounds.height) * 0.5,
                    layout.enabled,
                    active[index],
                );
            }
        }
        Ok(())
    }

    fn with_child_clip(
        &mut self,
        clip: xrack_layout::RoundedClip,
        paint: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if clip.radii == [0.0; 4] {
            self.paint_group(clip.bounds, 1.0, paint)
        } else {
            self.with_rounded_clip(clip, paint)
        }
    }

    fn with_rounded_clip(
        &mut self,
        clip: xrack_layout::RoundedClip,
        paint: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let path_clip = self.surface_paths.get(clip.bounds, clip.radii, 0.0);
        self.canvas.save();
        self.canvas.clip_path(path_clip, FillRule::NonZero);
        let result = paint(self);
        self.canvas.restore();
        result
    }

    fn paint_children(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        child_range: std::ops::Range<usize>,
    ) -> Result<(), String> {
        if frame.damage.is_none()
            && let Some(drawing) =
                self.fractional_canvas_drawing_range(node, layout, child_range.clone())
        {
            self.paint_children(node, layout, path, frame, child_range.start..drawing.start)?;
            let end = drawing.end;
            self.paint_canvas_composite_group(|renderer| {
                renderer.paint_children(node, layout, path, frame, drawing)
            })?;
            return self.paint_children(node, layout, path, frame, end..child_range.end);
        }
        let paint = item_paint(node);
        if matches!(paint, ItemPaint::RangeSlider)
            && Node::RANGE_HANDLE_PARTS
                .into_iter()
                .any(|kind| node.control_part(kind).is_some())
        {
            return self.paint_custom_range_thumbs(node, layout, path, frame);
        }
        if node.has_progress_parts() {
            self.paint_progress_parts(node, layout, path, frame)?;
        }
        let PaintFrame {
            transitions,
            scale,
            theme,
            ..
        } = frame;
        let bounds = layout.bounds;
        let is_layout = xrack_layout::is_layout(node.kind);
        let slide = transitions.and_then(|transitions| transitions.at(path));
        let slide_viewport = bounds.intersect(layout.clip);
        if let Some(slide) = slide {
            let frozen_input = Interaction::default();
            let frozen = PaintFrame {
                input: &frozen_input,
                scale,
                theme,
                transitions: None,
                indicator_phase: None,
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            };
            for (page, offset, visible, cacheable) in slide.outgoing_layers() {
                let clip = slide.slice(bounds, visible).intersect(slide_viewport);
                if clip.width <= 0.0 || clip.height <= 0.0 {
                    continue;
                }
                self.canvas.save();
                self.canvas
                    .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
                let result = self.paint_stack_layer(
                    page,
                    bounds,
                    slide.displacement(bounds, offset),
                    frozen,
                    cacheable,
                );
                self.canvas.restore();
                result?;
            }
        }
        let preview = node
            .swipe_preview
            .as_ref()
            .and_then(|preview| preview.page.as_ref());
        let motion = if node.kind == ItemKind::StackView && bounds.width > 0.0 {
            frame
                .input
                .system_back_offset(path)
                .zip(preview)
                .map(|(x, (slot, _))| {
                    (
                        *slot,
                        (-x / bounds.width).clamp(-1.0, 1.0),
                        xrack_runtime::Orientation::Horizontal,
                    )
                })
        } else {
            frame.input.swipe_page_motion(path)
        };
        let swipe_offset = motion
            .zip(preview)
            .zip(layout.swipe_preview.as_deref())
            .filter(|(((slot, _, _), (preview_slot, _)), item)| {
                slot == preview_slot && item.visible
            });
        let swipe_offset = if let Some((((_, fraction, orientation), (_, page)), item)) =
            swipe_offset
            && slide.is_none()
        {
            let (x, y) = match orientation {
                xrack_runtime::Orientation::Horizontal => (bounds.width, 0.0),
                xrack_runtime::Orientation::Vertical => (0.0, bounds.height),
            };
            let preview_input = Interaction::default();
            let frozen = PaintFrame {
                input: &preview_input,
                transitions: None,
                indicator_phase: None,
                ..frame
            };
            let fraction_to_page = fraction.signum() - fraction;
            self.canvas.save();
            self.canvas.intersect_scissor(
                slide_viewport.x,
                slide_viewport.y,
                slide_viewport.width,
                slide_viewport.height,
            );
            self.canvas
                .translate(x * fraction_to_page, y * fraction_to_page);
            let result = self.paint(page, item, &mut Vec::new(), frozen, is_layout);
            self.canvas.restore();
            result?;
            Some(Point {
                x: -x * fraction,
                y: -y * fraction,
            })
        } else {
            None
        };
        let thumb = if matches!(paint, ItemPaint::Toggle(ToggleStyle::Switch)) {
            layout.children_in_paint_order(node).find(|(_, child, _)| {
                matches!(item_paint(child), ItemPaint::Part(PartPaint::SwitchThumb))
            })
        } else {
            None
        };
        let thumb_index = thumb.map(|(index, _, _)| index);
        let offset = slide
            .map(|slide| slide.displacement(bounds, slide.incoming_offset()))
            .or(swipe_offset);
        let cull_clipped_children = matches!(
            paint,
            ItemPaint::Container(ContainerPaint::Vertical)
                | ItemPaint::ScrollView
                | ItemPaint::Flickable
        ) && layout.paint_entry_count() >= 32
            && offset.is_none();
        let clipped = |child: &Node, item: &LayoutNode| {
            !item.allows_overflow()
                && is_clipped_out(item.bounds, item.clip)
                && (child.can_skip_clipped_layout_group()
                    // Styled text has no outer shadow. Keep retained layers
                    // on the ordinary painter so they remain tracked.
                    || matches!(item_paint(child), ItemPaint::StyledText)
                        && child.opacity() == 1.0
                        && !child.boolean("cache-rendering-hint", false))
        };
        let selected = frame
            .damage
            .and_then(|damage| damage.replay)
            .filter(|_| !self.using_capture_canvas())
            .map(|replay| {
                replay
                    .get(path.as_slice())
                    .map(Vec::as_slice)
                    .unwrap_or_default()
            });
        let children =
            layout
                .paint_entries_trimming_edges(node, cull_clipped_children, |child, item| {
                    !item.visible || clipped(child, item)
                })
                .filter(|(path, _, _)| thumb_index.is_none() || path.direct_index() != thumb_index)
                .chain(thumb.map(|(index, child, item)| {
                    (xrack_layout::PaintPath::Child([index]), child, item)
                }))
                .take(if selected.is_some() {
                    0
                } else {
                    child_range.end
                })
                .skip(child_range.start)
                .map(|(path, child, item)| (path, child, item, path.in_layout(node), false))
                .chain(selected.into_iter().flatten().filter_map(|child| {
                    let path = child.path;
                    Some((
                        path,
                        node.at_path(path.as_slice())?,
                        layout.at_path(path.as_slice())?,
                        path.in_layout(node),
                        child.flush_before,
                    ))
                }))
                .filter(|(_, child, _, _, _)| child.kind != ItemKind::ControlBackground);
        // The color-atlas shader does not inherit the canvas's global alpha.
        let transform = canvas_transform(&self.canvas);
        let fractional_canvas_capture = self
            .canvas_composite_target
            .as_ref()
            .is_some_and(|target| target.has_fractional_viewport());
        let axis_aligned = !fractional_canvas_capture
            && offset.is_none()
            && (self.can_cache_on_main_canvas() || self.using_capture_canvas())
            && !self.retained_layers.vectors.opacity_passthrough
            && has_pixel_aligned_scale(transform, scale);
        let plain_canvas =
            axis_aligned && transform.translation() == [0.0, 0.0] && !self.using_capture_canvas();
        let rounded_batch = axis_aligned && !self.rectangle_batches.disabled;
        let square_batch = plain_canvas && rounded_batch;
        let mut prepare_opacity_for = plain_canvas.then_some((node, layout));
        let batch_images = !fractional_canvas_capture
            && self.display_batching
            && offset.is_none()
            && self.can_cache_on_main_canvas()
            && !self.retained_layers.vectors.opacity_passthrough
            && image::supports_quad_transform(transform);
        let batch_groups = batch_images && !transitions.is_some_and(StackTransitions::is_active);
        let plain_table_row = self.display_batching
            && plain_canvas
            && matches!(paint, ItemPaint::TableRow)
            && self.text.text_scale() <= 1.0;
        let batch_list_rows = batch_groups
            && square_batch
            && node.kind == ItemKind::ListView
            && frame.damage.is_none()
            && layout.child_clip_shape().is_none()
            && !layout.has_ancestor_clip_chain()
            && self.text.text_scale() <= 1.;
        let batch_table_rows = batch_groups
            && plain_canvas
            && !cfg!(any(target_os = "android", target_os = "ios"))
            && matches!(paint, ItemPaint::TableView)
            && layout.table.is_some()
            && layout.child_clip_shape().is_none()
            && self.text.text_scale() <= 1.0
            && frame.damage.is_none();
        let resizing_row = batch_table_rows
            .then(|| frame.input.table_resize_row(path))
            .flatten();
        let row_enabled = layout.enabled;
        let cell_paint = std::cell::OnceCell::new();
        let batch_clip = if layout.allows_overflow() {
            layout.clip
        } else {
            layout.clip.intersect(bounds)
        };
        // Keep offscreen cache captures complete during a window repaint.
        let damage = frame.damage.filter(|_| !self.using_capture_canvas());
        if batch_images
            && damage.is_none()
            && !self.using_capture_canvas()
            && matches!(
                node.kind,
                ItemKind::Window | ItemKind::Rectangle | ItemKind::Camera2D
            )
            && child_range.start == 0
            && child_range.end >= layout.paint_entry_count()
            && self.paint_sprite_group(node, layout, batch_clip, transform, scale)?
        {
            return Ok(());
        }
        let mut display = DisplayList::new(self, batch_clip, scale);
        if batch_list_rows
            && let Some(first) = node.children.first().and_then(|row| row.children.first())
        {
            // Reserve for the materialized viewport only. Background plus
            // caption is common and avoids reallocating a large Primitive array.
            let per_row = if first.children.is_empty() { 1 } else { 2 };
            display.reserve(node.children.len().min(256) * per_row);
        } else if square_batch
            && damage.is_none()
            && node.children.len() >= 16
            && node
                .children
                .first()
                .is_some_and(|child| child.kind == ItemKind::CustomItem)
        {
            display.reserve(node.children.len().min(512));
        }
        // Once the list itself has consumed the clear, none of its row
        // descendants can be the surface skipped by replay_background.
        display.collect_surfaces = damage.is_none()
            && frame.cleared_background.is_none_or(|clear| {
                clear.surface.is_none() || clear.covers(node) && batch_list_rows
            });
        let row_address = if batch_list_rows && display.collect_surfaces {
            self.row_paint.begin_list(node)
        } else {
            None
        };
        // Cropped glyph quads can replace a band scissor when its only
        // enclosing scissor is the full device-pixel viewport.
        display.viewport_label_masks = batch_images
            && ((path.is_empty()
                && matches!(paint, ItemPaint::Window)
                && DisplayList::plain_window(node))
                || (batch_list_rows && plain_canvas))
            && damage.is_none()
            && layout.child_clip_shape().is_none()
            && batch_clip.scaled(scale)
                == Rect::new(
                    0.0,
                    0.0,
                    self.canvas.width() as f32,
                    self.canvas.height() as f32,
                );
        let batch_opacity_groups = batch_groups
            && plain_canvas
            && frame.damage.is_none()
            && !self.rectangle_batches.disabled
            && self.can_capture_transient_rectangles(scale)
            && !layout.has_ancestor_clip_chain()
            && layout.child_clip_shape().is_none()
            && !layout.allows_overflow();
        let depth = path.len();
        let mut children = children.peekable();
        let mut opacity_run = Vec::new();
        while let Some((i, node, layout, in_layout, flush_before)) = children.next() {
            if flush_before {
                display.submit(self)?;
            }
            // Hidden branches emit no commands and cannot break a batch.
            if !layout.visible
                || node.scene_texture_only()
                || is_window_overlay(node.kind)
                || matches!(
                    item_paint(node),
                    ItemPaint::Part(
                        PartPaint::ProgressTrack
                            | PartPaint::ProgressFill
                            | PartPaint::ScrollTrack
                            | PartPaint::ScrollThumb
                    )
                )
            {
                continue;
            }
            // An offscreen container between retained items can also be
            // skipped when it cannot change an existing batch boundary.
            if cull_clipped_children && display.is_empty() && clipped(node, layout) {
                continue;
            }
            if damage.is_some_and(|rect| {
                node.opacity() != 0.0
                    && !window_damage::intersects_damage(node, layout, frame, rect)
            }) {
                // Keep disjoint runs separate when the skipped node was a
                // paint barrier in the full frame.
                display.submit(self)?;
                continue;
            }
            // MLIR has certified a passive rectangle repeat. Keep the
            // prepared sibling order and reject live unsupported brushes
            // or clips before joining the existing GPU instance stream.
            if square_batch
                && damage.is_none()
                && node.is_instance_fill()
                && let Some(mut rect) = rectangle::Solid::from_node(node, layout, scale)
                && rect.collect_square(batch_clip, scale)
            {
                if rect.visible() {
                    rect.planned = true;
                    display.push(Primitive::Rectangle(rect));
                    self.display_batch_stats.planned_fill_instances += 1;
                }
                continue;
            }
            if batch_opacity_groups && Self::is_batchable_opacity_group(node, layout, scale) {
                display.submit(self)?;
                opacity_run.push((i, node, layout, in_layout));
                while opacity_run.len() < retained_layers::MAX_OPACITY_GROUP_BATCH {
                    let Some((index, child, item, in_layout, _)) =
                        children.next_if(|(_, child, item, _, flush)| {
                            !*flush && Self::is_batchable_opacity_group(child, item, scale)
                        })
                    else {
                        break;
                    };
                    opacity_run.push((index, child, item, in_layout));
                }
                if self.draw_opacity_group_batch(&opacity_run, prepare_opacity_for, path, frame)? {
                    opacity_run.clear();
                } else {
                    if let Some((parent, parent_layout)) = prepare_opacity_for.take() {
                        self.prepare_opacity_atlas_for_children(parent, parent_layout, frame)?;
                    }
                    for (index, child, item, in_layout) in opacity_run.drain(..) {
                        path.extend_from_slice(index.as_slice());
                        let result = self.paint(child, item, path, frame, in_layout);
                        path.truncate(depth);
                        result?;
                    }
                }
                continue;
            }
            if batch_list_rows && layout.enabled == row_enabled {
                path.extend_from_slice(i.as_slice());
                let collected = !frame.input.is_hovered(path)
                    && display.try_append(|display| {
                        self.collect_list_row(
                            node,
                            layout,
                            display,
                            theme,
                            row_address,
                            i.direct_index(),
                        )
                    });
                path.truncate(depth);
                if collected {
                    self.display_batch_stats.list_rows += 1;
                    continue;
                }
            }
            if batch_table_rows
                && layout.enabled == row_enabled
                && (resizing_row.is_none() || resizing_row != node.row_key)
            {
                path.extend_from_slice(i.as_slice());
                let collected = display.try_append(|display| {
                    self.collect_passive_table_row(node, layout, path, frame, &cell_paint, display)
                });
                path.truncate(depth);
                if collected {
                    continue;
                }
            }
            if square_batch
                && damage.is_none()
                && matches!(node.kind, ItemKind::CustomItem | ItemKind::Rectangle)
                && let Some((leaf, placed)) = Self::clipped_native_leaf(node, layout, scale)
                && self.collect_native_leaf(leaf, placed, scale, &mut display)?
            {
                continue;
            }
            if rounded_batch
                && let Some(rectangle) =
                    rectangle::Solid::from_node_with_capture_clip(node, layout, scale, false)
                && (rectangle.rounded()
                    || square_batch && rectangle.collect_square(batch_clip, scale))
            {
                if rectangle.visible() {
                    display.push(Primitive::Rectangle(rectangle));
                }
                continue;
            }
            if batch_images
                && let Some(image) =
                    self.display_image(node, layout, in_layout, scale, transform, false)
            {
                display.push(image);
                continue;
            }
            if batch_images && let Some(label) = self.display_label(node, layout, theme, scale) {
                display.push(label);
                continue;
            }
            // A flat sprite layer is eligible before the generic collector
            // flattens the whole group into independent image primitives.
            if batch_groups
                && damage.is_none()
                && node.kind == ItemKind::Rectangle
                && crate::frame::sprites::Cache::candidate(node, layout)
                && !self.using_capture_canvas()
                && !layout.has_ancestor_clip_chain()
                && layout.child_clip_shape().is_none()
                && !layout.allows_overflow()
                && Self::is_unpainted_group(node, layout)
                && !self.render_graph.requires_scope(node)
            {
                display.submit(self)?;
                if self.paint_sprite_group(node, layout, batch_clip, transform, scale)? {
                    continue;
                }
            }
            if square_batch
                && batch_groups
                && self.subtree_geometry
                && damage.is_none()
                && node.kind == ItemKind::Rectangle
                && node.children.len() >= 4
                && display.collect_surfaces
                && !self.canvas.has_batch_root()
                && !layout.has_ancestor_clip_chain()
                && !layout.allows_overflow()
            {
                path.extend_from_slice(i.as_slice());
                let result = self.paint_mixed_tree(node, layout, path, frame, &mut display);
                path.truncate(depth);
                if result? {
                    continue;
                }
            }
            if batch_groups
                && !self.render_graph.requires_scope(node)
                && display.try_append(|display| {
                    // Bound the repeated work when a deep group eventually
                    // contains an element that needs the general painter.
                    self.collect_group_primitives(node, layout, display, square_batch, theme, 6)
                })
            {
                continue;
            }
            if plain_table_row && layout.enabled == row_enabled {
                path.extend_from_slice(i.as_slice());
                let collected =
                    self.append_table_cell(node, layout, path, frame, &cell_paint, &mut display);
                path.truncate(depth);
                if collected {
                    continue;
                }
            }
            if let Some((parent, parent_layout)) = prepare_opacity_for {
                let opacity = node.opacity();
                if 0.0 < opacity && opacity < 1.0 {
                    self.prepare_opacity_atlas_for_children(parent, parent_layout, frame)?;
                    prepare_opacity_for = None;
                }
            }
            display.submit(self)?;
            path.extend_from_slice(i.as_slice());
            let result = if let Some(offset) = offset {
                self.canvas.save();
                self.canvas.intersect_scissor(
                    slide_viewport.x,
                    slide_viewport.y,
                    slide_viewport.width,
                    slide_viewport.height,
                );
                self.canvas.translate(offset.x, offset.y);
                let result = self.paint(node, layout, path, frame, in_layout);
                self.canvas.restore();
                result
            } else {
                self.paint(node, layout, path, frame, in_layout)
            };
            path.truncate(depth);
            result?;
        }
        display.submit(self)
    }

    fn collect_passive_table_row<'a>(
        &self,
        item: &'a Node,
        layout: &'a LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        cell_paint: &'a std::cell::OnceCell<text::CellPaint>,
        display: &mut DisplayList<'a>,
    ) -> bool {
        // Leave row chrome and custom delegates on the ordinary painter.
        let [row] = item.children.as_slice() else {
            return false;
        };
        let [row_layout] = layout.children.as_slice() else {
            return false;
        };
        if !matches!(item_paint(item), ItemPaint::ListRow)
            || !matches!(item_paint(row), ItemPaint::TableRow)
            || item.boolean("selected", false)
            || item.boolean("current", false)
            || frame.input.is_hovered(path)
            || !item
                .properties
                .keys()
                .all(|key| matches!(*key, "selected" | "current" | "row-header-text"))
            || !row.properties.keys().all(|key| *key == "row-header-text")
            || !row_layout.visible
            || row_layout.enabled != layout.enabled
            || !layout.local_transform().is_identity()
            || !row_layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || row_layout.table_pane_clip().is_some()
            || layout.has_ancestor_clip_chain()
            || row_layout.has_ancestor_clip_chain()
        {
            return false;
        }
        path.push(0);
        let collected = row_layout
            .children_in_paint_order(row)
            .all(|(index, cell, item)| {
                if !item.visible || item.clip.width <= 0.0 || item.clip.height <= 0.0 {
                    return true;
                }
                if item.enabled != layout.enabled {
                    return false;
                }
                path.push(index);
                let collected =
                    self.append_table_cell(cell, item, path, frame, cell_paint, display);
                path.pop();
                collected
            });
        path.pop();
        collected
    }

    fn append_table_cell<'a>(
        &self,
        node: &'a Node,
        layout: &LayoutNode,
        path: &[usize],
        frame: PaintFrame<'_>,
        row_paint: &'a std::cell::OnceCell<text::CellPaint>,
        display: &mut DisplayList<'a>,
    ) -> bool {
        if !matches!(item_paint(node), ItemPaint::Cell { tree: false })
            || !node.children.is_empty()
            || !layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || layout.has_ancestor_clip_chain()
            || layout.allows_overflow()
            || !node.properties.keys().all(|name| {
                matches!(
                    *name,
                    "text" | "horizontal-alignment" | "enabled" | "editable"
                )
            })
            || frame.input.is_focused(path)
            || frame.input.editor_active(path)
            || frame.input.table_cell_editing(path)
        {
            return false;
        }
        let Some(text) = node.text(Prop::TEXT).filter(|text| !text.is_empty()) else {
            return false;
        };
        let area = xrack_layout::text_editor_viewport(node, layout.bounds);
        let clip = area.intersect(layout.clip);
        if clip.width <= 0.0 || clip.height <= 0.0 {
            // A viewport can expose cell padding without exposing any text.
            // An empty pixel-aligned scissor emits nothing and leaves the
            // neighboring rows in the same glyph batch.
            return pixel_aligned(area, frame.scale) && pixel_aligned(layout.clip, frame.scale);
        }
        // The desktop text batch checks fractional scissor coverage and
        // retains per-run clipping for glyphs near the edges.
        if cfg!(any(target_os = "android", target_os = "ios"))
            && !(pixel_aligned(area, frame.scale) && pixel_aligned(clip, frame.scale))
        {
            return false;
        }
        let text::CellPaint { paint, fonts } = row_paint.get_or_init(|| {
            let size = self.text.entry_font_size(node, layout.bounds);
            let tint = color(frame.theme.editor_foreground(node, false, layout.enabled));
            self.text.cell_paint(node, size, tint)
        });
        let measurement_scale = || {
            // Power-of-two scaling preserves the advances and their sum.
            // Match the glyph batch's size so measurement and drawing can
            // share the shaped run in either the painter build.
            if !cfg!(any(target_os = "android", target_os = "ios"))
                && text.len() <= 128
                && matches!(frame.scale, 2.0 | 4.0)
                && (1.0..=90.0).contains(&(paint.font_size() * frame.scale))
                && paint.letter_spacing() == 0.0
                && crate::has_device_scale(canvas_transform(&self.canvas), frame.scale)
            {
                cell_glyphs::measurement_scale(frame.scale)
            } else {
                1.0
            }
        };
        display.push(Primitive::Text {
            origin: entry::passive_origin(
                &self.text,
                node,
                area,
                text,
                paint,
                layout.layout_direction_override(),
                measurement_scale,
            ),
            text,
            paint,
            cell_clip: Some(clip),
            cell_fonts: Some(fonts),
        });
        true
    }

    fn display_image<'a>(
        &self,
        node: &'a Node,
        layout: &LayoutNode,
        in_layout: bool,
        scale: f32,
        transform: CanvasTransform,
        allow_opacity: bool,
    ) -> Option<Primitive<'a>> {
        let opacity = node.opacity();
        let faded = !allow_opacity && (0.0..1.0).contains(&opacity) && opacity > 0.0;
        if faded
            && (scale < 1.0
                || layout.has_ancestor_clip_chain()
                || !image::supports_quad_transform(transform))
        {
            return None;
        }
        let image = image::PlainImage::from_node(node, layout, allow_opacity || faded)?;
        let bounds = layout.bounds;
        let visible = bounds.intersect(layout.clip);
        if visible.width <= 0.0 || visible.height <= 0.0 {
            return None;
        }
        let asset = image.asset()?;
        let aligned = image::quad_edges_are_pixel_aligned(bounds, transform);
        let presentation = image.presentation(asset.size(), in_layout);
        let clip = (!aligned || visible != bounds).then_some(visible);
        let quad = if faded {
            Some(image::QuadBounds::Antialiased {
                clip: visible,
                dpi: scale,
                opacity,
            })
        } else if aligned
            && (visible == bounds || image::quad_edges_are_pixel_aligned(visible, transform))
        {
            Some(image::QuadBounds::Aligned(clip))
        } else {
            let visible = presentation.placement(bounds).visible.intersect(visible);
            image::quad_pixel_coverage(visible, transform, scale).map(image::QuadBounds::Snapped)
        };
        let quad = quad.or_else(|| {
            (scale >= 1.0 && !layout.has_ancestor_clip_chain()).then_some(
                image::QuadBounds::Antialiased {
                    clip: visible,
                    dpi: scale,
                    opacity: 1.0,
                },
            )
        });
        if quad.is_none() && scale < 1.0 {
            return None;
        }
        Some(Primitive::Image {
            presentation,
            bounds,
            // An unaligned image stays on the original path painter with
            // its element scissor, even when collected alongside other draws.
            clip,
            quad,
            asset,
            colorize: image::Colorize::Original,
            scale: scale * layout.world_transform().max_scale(),
        })
    }

    fn is_plain_image(node: &Node, layout: &LayoutNode) -> bool {
        image::PlainImage::from_node(node, layout, false).is_some()
    }

    fn draw_rectangle_batch(
        &mut self,
        rectangles: &mut Vec<rectangle::Solid>,
        scale: f32,
        clip: Rect,
    ) -> Result<(), String> {
        if rectangles.first().is_some_and(rectangle::Solid::rounded) {
            self.draw_rounded_batch(rectangles, scale)?;
        } else {
            let root = self.rectangle_root(rectangles, scale);
            let previous = root.map(|r| self.canvas.replace_batch_root(Some(Arc::new(r))));
            self.rectangle_batches
                .draw_squares(&mut self.canvas, scale, clip, rectangles);
            if let Some(previous) = previous {
                self.canvas.replace_batch_root(previous);
            }
            rectangles.clear();
        }
        Ok(())
    }

    fn paint_progress_parts(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let state =
            xrack_runtime::indicator_state(node).unwrap_or(xrack_runtime::IndicatorState::Hidden);
        let phase = frame
            .indicator_phase
            .filter(|_| layout.enabled && node.boolean("animated", true));
        let fill = xrack_layout::progress_fill_bounds(
            layout.bounds,
            layout.layout_direction,
            state,
            phase,
        );
        for kind in Node::PROGRESS_PARTS {
            let moving = kind == ItemKind::ProgressFill;
            let bounds = if moving { fill } else { layout.bounds };
            let drawn = if let Some((slot, part, item)) = layout
                .children_in_paint_order(node)
                .find(|(_, part, _)| part.kind == kind)
            {
                let clip = bounds.intersect(layout.clip);
                path.push(slot);
                let result = self.paint_group(clip, 1.0, |renderer| {
                    renderer
                        .canvas
                        .translate(bounds.x - item.bounds.x, bounds.y - item.bounds.y);
                    renderer.paint(part, item, path, frame, false)
                });
                path.pop();
                result?;
                part.is_visible()
                    && part.opacity() > 0.0
                    && bounds.width > 0.0
                    && bounds.height > 0.0
            } else if moving {
                range::progress_fill(&mut self.canvas, frame.theme, node, bounds, layout.enabled)
            } else {
                range::progress_track(&mut self.canvas, frame.theme, node, bounds);
                false
            };
            self.needs_redraw |= moving
                && drawn
                && phase.is_some()
                && state == xrack_runtime::IndicatorState::Indeterminate;
        }
        Ok(())
    }

    /// Actual GPU rendering followed by bounded GPU→CPU readback for PNGs/tests.
    pub fn snapshot(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
    ) -> Result<Snapshot, String> {
        self.snapshot_with_transitions(
            scene,
            width,
            height,
            scale,
            input,
            &StackTransitions::default(),
        )
    }

    /// Capture a sampled frame, including frozen pages currently sliding out.
    pub fn snapshot_with_transitions(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<Snapshot, String> {
        self.snapshot_frame(
            scene,
            width,
            height,
            None,
            PaintFrame {
                input,
                scale,
                theme: self.palette(scene),
                transitions: Some(transitions),
                indicator_phase: Some(indicator_phase(self.clock.elapsed())),
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            },
        )
    }

    /// Sample the indicator animation at a specified elapsed time.
    pub fn snapshot_at(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
        elapsed: Duration,
    ) -> Result<Snapshot, String> {
        self.snapshot_frame(
            scene,
            width,
            height,
            None,
            PaintFrame {
                input,
                scale,
                theme: self.palette(scene),
                transitions: None,
                indicator_phase: Some(indicator_phase(elapsed)),
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            },
        )
    }

    /// Capture the same prepared scene and layout used for input hit testing.
    pub fn snapshot_prepared(
        &mut self,
        scene: &Node,
        layout: LayoutNode,
        width: u32,
        height: u32,
        scale: f32,
        input: &Interaction,
    ) -> Result<Snapshot, String> {
        self.snapshot_prepared_frame(scene, layout, [width, height], scale, input, None)
    }

    /// Capture a prepared preview frame with its current stack slides.
    pub fn snapshot_prepared_with_transitions(
        &mut self,
        scene: &Node,
        layout: LayoutNode,
        size: [u32; 2],
        scale: f32,
        input: &Interaction,
        transitions: &StackTransitions,
    ) -> Result<Snapshot, String> {
        self.snapshot_prepared_frame(scene, layout, size, scale, input, Some(transitions))
    }

    fn snapshot_prepared_frame(
        &mut self,
        scene: &Node,
        layout: LayoutNode,
        [width, height]: [u32; 2],
        scale: f32,
        input: &Interaction,
        transitions: Option<&StackTransitions>,
    ) -> Result<Snapshot, String> {
        self.snapshot_frame(
            scene,
            width,
            height,
            Some(layout),
            PaintFrame {
                input,
                scale,
                theme: self.palette(scene),
                transitions,
                indicator_phase: Some(indicator_phase(self.clock.elapsed())),
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            },
        )
    }

    fn snapshot_frame(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        layout: Option<LayoutNode>,
        frame: PaintFrame<'_>,
    ) -> Result<Snapshot, String> {
        let (readback, layout) = rdg::requested(scene, || {
            self.begin_snapshot_frame(scene, width, height, layout, frame)
        })?;
        let rgba = readback.wait(&self.device)?;
        self.poll_viewport_gpu_timing();
        Ok(Snapshot {
            width,
            height,
            rgba,
            layout,
        })
    }

    fn begin_snapshot_frame(
        &mut self,
        scene: &Node,
        width: u32,
        height: u32,
        layout: Option<LayoutNode>,
        frame: PaintFrame<'_>,
    ) -> Result<(PixelReadback, LayoutNode), String> {
        let scale = frame.scale;
        validate_extent(
            width,
            height,
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack snapshot"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let layout = layout.unwrap_or_else(|| {
            self.layout_with_input(
                scene,
                Size::new(width as f32 / scale, height as f32 / scale),
                frame.input,
            )
        });
        let readback = self.snapshot_into(scene, &layout, &texture, frame, None)?;
        Ok((readback, layout))
    }

    fn snapshot_into(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        texture: &wgpu::Texture,
        frame: PaintFrame<'_>,
        buffer: Option<wgpu::Buffer>,
    ) -> Result<PixelReadback, String> {
        let mut captured = None;
        let output = self.paint_offscreen_output(
            scene,
            layout,
            texture,
            frame,
            Some(FrameOutput::Snapshot(&mut captured, buffer)),
        )?;
        let readback = match captured {
            Some(mut readback) => {
                readback.fence = self.offscreen_submission.take();
                readback
            }
            // A producer may elide the final canvas entirely.
            None => PixelReadback::begin(&self.device, &self.queue, output.texture()),
        };
        Ok(readback)
    }
}

struct PixelReadback {
    fence: Option<wgpu::SubmissionIndex>,
    width: u32,
    height: u32,
    stride: u32,
    buffer: wgpu::Buffer,
    ready: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

impl PixelReadback {
    fn layout(texture: &wgpu::Texture) -> (u32, u64) {
        let stride = (texture.width() * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        (stride, u64::from(stride) * u64::from(texture.height()))
    }
    fn begin(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Self {
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut copy = Self::encode(device, &mut encoder, texture, None);
        copy.fence = Some(
            render_graph::Submission::default()
                .set(render_graph::Stage::Readback, Some(encoder.finish()))
                .submit_indexed(queue),
        );
        copy
    }

    fn encode(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        reuse: Option<wgpu::Buffer>,
    ) -> Self {
        let width = texture.width();
        let height = texture.height();
        let (stride, size) = Self::layout(texture);
        let buffer = reuse.filter(|b| b.size() == size).unwrap_or_else(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRack readback"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |result| {
            let _ = tx.send(result);
        });
        Self {
            width,
            height,
            stride,
            buffer,
            ready: rx,
            fence: None,
        }
    }

    fn try_pixels(&self) -> Result<Option<Vec<u8>>, String> {
        match self.ready.try_recv() {
            Ok(Ok(())) => self.pixels().map(Some),
            Ok(Err(error)) => Err(error.to_string()),
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(None),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("GPU readback stopped".into()),
        }
    }

    fn wait_pixels(&self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        match self.ready.recv_timeout(timeout) {
            Ok(Ok(())) => self.pixels().map(Some),
            Ok(Err(error)) => Err(error.to_string()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("GPU readback stopped".into())
            }
        }
    }

    fn wait(&self, device: &wgpu::Device) -> Result<Vec<u8>, String> {
        // A queued screenshot can already be mapped by a later submit.
        if let Some(pixels) = self.try_pixels()? {
            return Ok(pixels);
        }
        let started = Instant::now();
        let mut budget = Duration::from_secs(15);
        let poll = |timeout| {
            device.poll(wgpu::PollType::Wait {
                submission_index: self.fence.clone(),
                timeout: Some(timeout),
            })
        };
        // Cold shader compilation on WARP or software Vulkan can outlast the
        // normal readback deadline. Keep the same submission and only query
        // adapter details on timeout. Explicit caller deadlines stay separate.
        if let Err(error) = poll(budget) {
            if !matches!(error, wgpu::PollError::Timeout) {
                return Err(error.to_string());
            }
            let info = device.adapter_info();
            if !gpu::extended_readback(info.backend, info.device_type) {
                return Err(error.to_string());
            }
            budget = Duration::from_secs(120);
            poll(budget.saturating_sub(started.elapsed())).map_err(|error| error.to_string())?;
        }
        self.wait_pixels(budget.saturating_sub(started.elapsed()))?
            .ok_or_else(|| "GPU readback timed out".to_owned())
    }

    fn pixels(&self) -> Result<Vec<u8>, String> {
        let view = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| error.to_string())?;
        let row_size = self.width as usize * 4;
        let rgba = if row_size == self.stride as usize {
            view.to_vec()
        } else {
            let mut rgba = Vec::with_capacity(row_size * self.height as usize);
            for row in view.chunks_exact(self.stride as usize) {
                rgba.extend_from_slice(&row[..row_size]);
            }
            rgba
        };
        drop(view);
        self.buffer.unmap();
        Ok(rgba)
    }
}

#[inline]
fn is_clipped_out(bounds: Rect, clip: Rect) -> bool {
    // Long viewports commonly contain a run wholly above or below the clip.
    // A separating finite edge gives a zero-height intersection.
    if clip.y.is_finite() && bounds.y + bounds.height <= clip.y
        || bounds.y.is_finite() && clip.y + clip.height <= bounds.y
    {
        return true;
    }
    let intersection = clip.intersect(bounds);
    intersection.width <= 0.0 || intersection.height <= 0.0
}

#[test]
fn clipped_out_matches_rectangular_intersection() {
    let values = [
        f32::NEG_INFINITY,
        -8.0,
        -0.0,
        0.0,
        8.0,
        f32::INFINITY,
        f32::NAN,
    ];
    let rects: Vec<_> = values
        .into_iter()
        .flat_map(|y| values.into_iter().map(move |h| Rect::new(0.0, y, 12.0, h)))
        .collect();
    for bounds in &rects {
        for clip in &rects {
            let intersection = clip.intersect(*bounds);
            assert_eq!(
                is_clipped_out(*bounds, *clip),
                intersection.width <= 0.0 || intersection.height <= 0.0
            );
        }
    }
}

fn border_path(bounds: Rect, radii: [f32; 4], border: f32) -> Path {
    let mut path = Path::new();
    append_rect(&mut path, bounds, radii);
    let inner = bounds.inset(border);
    if inner.width > 0.0 && inner.height > 0.0 {
        append_rect(
            &mut path,
            inner,
            radii.map(|radius| (radius - border).max(0.0)),
        );
        path.solidity(Solidity::Hole);
    }
    path
}

fn append_rect(path: &mut Path, bounds: Rect, [tl, tr, br, bl]: [f32; 4]) {
    path.rounded_rect_varying(
        bounds.x,
        bounds.y,
        bounds.width,
        bounds.height,
        tl,
        tr,
        br,
        bl,
    );
}

const MAX_RENDER_PIXELS: u64 = 64_000_000;

fn validate_extent(width: u32, height: u32, scale: f32, limit: u32) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > limit
        || height > limit
        || u64::from(width) * u64::from(height) > MAX_RENDER_PIXELS
        || !scale.is_finite()
        || scale <= 0.0
    {
        return Err("invalid render extent or scale factor".into());
    }
    Ok(())
}

pub struct Snapshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub layout: LayoutNode,
}
impl Snapshot {
    pub fn save_png(&self, path: impl AsRef<FilePath>) -> Result<(), String> {
        self.write_png(BufWriter::new(
            File::create(path).map_err(|e| e.to_string())?,
        ))
    }

    pub fn write_png(&self, writer: impl Write) -> Result<(), String> {
        xrack_assets::write_rgba_png(writer, [self.width, self.height], &self.rgba)
    }
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.rgba[((y * self.width + x) * 4) as usize..][..4]
            .try_into()
            .ok()
    }
}
