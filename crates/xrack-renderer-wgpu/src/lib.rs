//! wgpu renderer. Desktop Bazel builds link MLIR. Portable hosts consume generated plans.

mod background;
mod children;
mod device;
mod painting;
mod record;
mod settings;
mod snapshots;
mod submission;

use background::{
    brush_paint, brush_paint_with, color, covers_frame, first_clear_colored_panel, gradient_stops,
    paint_brush, paint_brush_with, pixel_aligned, pixel_phase, tint, view_frame_background,
    window_clear_background,
};
use device::canvas_renderer;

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
pub use items::custom_item::{
    LocalPaintBarriers, MeshMaterialRegistration, PaintNodeStats, register_mesh_material,
};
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
    StandardButtonKind, button_text, group_index, is_window_overlay, spin_editable, spin_text,
    text_input_value,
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

// A full opaque Window fill can be the render pass clear.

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
    scene_delta: xrack_runtime::SceneDelta,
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

struct PixelReadback {
    fence: Option<wgpu::SubmissionIndex>,
    width: u32,
    height: u32,
    stride: u32,
    buffer: wgpu::Buffer,
    ready: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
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
