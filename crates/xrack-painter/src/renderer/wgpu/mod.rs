mod bindings;
mod encode;
mod filters;
mod images;
mod instances;
mod paths;
mod pipelines;
mod render_pass;
mod resources;
mod textures;

use filters::{gaussian_blur_filter, morphology_filter, single_pass_filter, start_blur};
#[cfg(test)]
use paths::clear_stencil;
use paths::{
    clear_rect, clip_fill, clip_reset, concave_cover, concave_fill, concave_fringe,
    concave_winding, convex_fill, covers_target, single_paint, stencil_stroke, stroke, triangles,
};
use pipelines::{atlas_topology, blend_state, fast_display_image};
use resources::evict_least_recently_used;
use textures::{base_level, mip_level_count};

use crate::renderer::programs::DevicePrograms as _;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use fnv::FnvHashMap;
use rgb::bytemuck;
use wgpu::util::DeviceExt;

use crate::BlendFactor;
use crate::FillRule;
use crate::ImageId;
use crate::ImageInfo;
use crate::RenderTarget;
use crate::Scissor;
use crate::Transform2D;
use crate::image::ImageStore;
use crate::paint::GlyphTexture;
use crate::renderer::ShaderType;

use super::Renderer;

pub use wgpu;
mod indexed;
pub use indexed::{IndexedMesh, IndexedShader};
mod layers;
mod subtree;
mod vertices;
pub use subtree::{FillMarker, FrozenMesh, FrozenQuads, SubtreeStats};
#[cfg(not(target_family = "wasm"))]
mod worker;
#[cfg(not(target_family = "wasm"))]
pub use worker::{CanvasAttachments, CanvasPacket, CanvasWork, RenderBackend};

/// Describes the render surface for the WGPU renderer.
///
/// Bundles a [`wgpu::TextureView`] with the metadata needed for rendering.
/// Using a view instead of a texture allows rendering into specific mip levels
/// or array layers, and reinterpreting the texture format (e.g. linear vs sRGB).
#[derive(Clone)]
pub struct WGPURenderOutput {
    /// The texture view to render into.
    pub view: wgpu::TextureView,
    /// Width of the render target in pixels.
    pub width: u32,
    /// Height of the render target in pixels.
    pub height: u32,
    /// Texture format of the render target.
    pub format: wgpu::TextureFormat,
}

impl From<&wgpu::Texture> for WGPURenderOutput {
    fn from(texture: &wgpu::Texture) -> Self {
        let size = texture.size();
        Self {
            view: texture.create_view(&base_level()),
            width: size.width,
            height: size.height,
            format: texture.format(),
        }
    }
}

impl std::fmt::Debug for WGPURenderOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WGPURenderOutput")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

use super::FanIndices;
use super::Params;
use super::Vertex;
use crate::clip::{ClipCoverage, MaskCoverage};

const UNIFORMARRAY_SIZE: usize = 16;
const UNIFORM_BYTES: u64 = (UNIFORMARRAY_SIZE * 4 * 4) as u64;
// A concave fill and a stencil stroke record two sets of params, every other command one.
const UNIFORM_SLOTS_PER_COMMAND: u64 = 2;

/// Submits each frame in slices of render passes instead of one command
/// buffer holding every pass; see [`WGPURenderer::set_submission_slicing`].
///
/// wgpu opens a Metal command buffer for every render pass of a
/// `CommandEncoder` and commits them together at submit (gfx-rs/wgpu#5738),
/// and the driver keeps about 2.3 MiB for each, whatever the target size,
/// until it completes. One command buffer per frame therefore holds that
/// much for every pass of the frame at once: a portrait of 200 filtered
/// layers is 969 passes and 2.2 GiB of driver memory on an M4 Max, 1,600
/// opacity layers failed buffer creation, and a 176-layer portrait at
/// 460x260 was jetsammed on an iPhone 12 at the 2.2 GiB per-process limit.
///
/// A slice is submitted before the render pass that would exceed `passes`
/// begins, wherever that pass comes from - a layer, a filter chain, a
/// clear - so each submission holds at most that many, and the driver
/// recycles the memory of the slices that complete while the rest of the
/// frame is still being encoded. Nothing waits for them: the renderer never
/// polls the device, so slicing lowers the peak without bounding it. Over
/// 27 portraits of 87 to 991 passes the sliced frames held between a
/// quarter and all of the unsliced driver memory on the M4 Max, 60 % at the
/// median, and the 969-pass frame held 0.6 GiB; a frame of fewer passes
/// than a slice is submitted as without slicing, in the command buffer the
/// flush returns.
///
/// The slices before the command buffer
/// [`Canvas::flush_to_output`](crate::Canvas::flush_to_output) returns are
/// submitted on the renderer's queue during the flush. Work the caller needs
/// ordered before the frame - a clear, a copy, an upload - must be submitted
/// before the flush is called, since a command buffer submitted together
/// with the returned one runs after the slices and a clear there erases
/// them. Each of those submits, like the caller's own, fires the map and
/// work-done callbacks of work that has already completed.
///
/// So the returned command buffer has to be submitted before the next
/// flush, which would otherwise run its slices first. With slicing on, a
/// frame's vertices, uniforms and image uploads therefore go through the
/// queue, ahead of its first slice, rather than in the frame's command
/// buffers as without slicing. Changing the slicing between a flush and the
/// submit of the command buffer it returned is not supported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubmissionSlicing {
    /// Render passes per submitted command buffer; at least one.
    pub passes: u32,
}

impl Default for SubmissionSlicing {
    /// 64 passes per slice.
    fn default() -> Self {
        Self { passes: 64 }
    }
}

const MIN_UNIFORM_SLOTS: u64 = 64;
const MIN_VERTEX_BYTES: u64 = 4096;
// What a frame uploads goes through staging chunks of this size, or larger for a larger upload.
const STAGING_CHUNK_BYTES: u64 = 1 << 20;

/// An image upload staged for the next frame's command buffer: where it is
/// copied from and where it goes.
#[derive(Debug)]
struct PendingCopy {
    source: CopySource,
    texture: wgpu::Texture,
    origin: [u32; 2],
    size: [u32; 2],
}

/// Where a staged upload is copied from.
#[derive(Debug)]
enum CopySource {
    #[cfg(not(target_family = "wasm"))]
    Pixels {
        bytes: Box<[u8]>,
        row: u32,
        padded: u32,
    },
    /// Bytes in the staging belt, or in a buffer of the upload's own.
    Buffer {
        buffer: wgpu::Buffer,
        offset: u64,
        bytes_per_row: u32,
    },
    /// A browser image source, which the queue copied into a texture of its
    /// own when it was uploaded.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    Texture(wgpu::Texture),
}

/// Cumulative vertex traffic on one canvas. Dynamic streams and compact
/// scroll page creation are counted separately. Other retained blocks and
/// textures are excluded. Byte counts describe payload, not capacity.
#[derive(Debug, Default, Clone, Copy)]
pub struct StreamUploads {
    /// Vertices read directly from shared memory.
    pub mapped_vertex_bytes: u64,
    /// Vertices transferred to the conventional device buffer.
    pub copied_vertex_bytes: u64,
    /// Glyphs encoded with two corners rather than six vertices.
    pub compact_glyphs: u64,
    /// Nearest-sampled color images encoded as two-corner instances.
    pub compact_color_quads: u64,
    /// Bytes used to initialize immutable scrolling glyph pages.
    pub scroll_page_bytes: u64,
    /// Instances drawn from an existing viewport page, excluding creation.
    pub scroll_glyphs: u64,
}

const UNIFORM_BUFFER_LABEL: &str = "Fragment Uniform Buffer";
const UNIFORM_BUFFER_USAGE: wgpu::BufferUsages =
    wgpu::BufferUsages::UNIFORM.union(wgpu::BufferUsages::COPY_DST);
const VERTEX_BUFFER_LABEL: &str = "Main Vertex Buffer";
const VERTEX_BUFFER_USAGE: wgpu::BufferUsages =
    wgpu::BufferUsages::VERTEX.union(wgpu::BufferUsages::COPY_DST);
const FAN_INDEX_LABEL: &str = "XRack painter fan indices";
const FAN_INDEX_USAGE: wgpu::BufferUsages =
    wgpu::BufferUsages::INDEX.union(wgpu::BufferUsages::COPY_DST);

/// Replaces `buffer` with a larger one when `needed` bytes no longer fit.
fn grow_buffer(
    device: &wgpu::Device,
    buffer: &mut wgpu::Buffer,
    needed: u64,
    label: &str,
    usage: wgpu::BufferUsages,
) {
    if buffer.size() >= needed {
        return;
    }

    *buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: needed.next_power_of_two(),
        usage,
        mapped_at_creation: false,
    });
}

#[derive(Clone, Debug, PartialEq)]
pub struct UniformArray([f32; UNIFORMARRAY_SIZE * 4]);

impl Default for UniformArray {
    fn default() -> Self {
        Self([0.0; UNIFORMARRAY_SIZE * 4])
    }
}

impl UniformArray {
    pub fn as_slice(&self) -> &[f32] {
        &self.0
    }

    pub fn set_scissor_mat(&mut self, mat: [f32; 12]) {
        self.0[0..12].copy_from_slice(&mat);
    }

    pub fn set_paint_mat(&mut self, mat: [f32; 12]) {
        self.0[12..24].copy_from_slice(&mat);
    }

    pub fn set_inner_col(&mut self, col: [f32; 4]) {
        self.0[24..28].copy_from_slice(&col);
    }

    pub fn set_outer_col(&mut self, col: [f32; 4]) {
        self.0[28..32].copy_from_slice(&col);
    }

    pub fn set_scissor_ext(&mut self, ext: [f32; 2]) {
        self.0[32..34].copy_from_slice(&ext);
    }

    pub fn set_scissor_scale(&mut self, scale: [f32; 2]) {
        self.0[34..36].copy_from_slice(&scale);
    }

    pub fn set_scissor_radius(&mut self, radius: f32) {
        self.0[51] = radius;
    }

    pub fn set_extent(&mut self, ext: [f32; 2]) {
        self.0[36..38].copy_from_slice(&ext);
    }

    pub fn set_radius(&mut self, radius: f32) {
        self.0[38] = radius;
    }

    pub fn set_feather(&mut self, feather: f32) {
        self.0[39] = feather;
    }

    pub fn set_stroke_mult(&mut self, stroke_mult: f32) {
        self.0[40] = stroke_mult;
    }

    pub fn set_stroke_thr(&mut self, stroke_thr: f32) {
        self.0[41] = stroke_thr;
    }

    pub fn set_tex_type(&mut self, tex_type: f32) {
        self.0[42] = tex_type;
    }

    pub fn set_shader_type(&mut self, shader_type: f32) {
        self.0[43] = shader_type;
    }

    pub fn set_glyph_texture_type(&mut self, glyph_texture_type: f32) {
        self.0[44] = glyph_texture_type;
    }

    pub fn set_image_blur_filter_direction(&mut self, direction: [f32; 2]) {
        self.0[46..48].copy_from_slice(&direction);
    }

    pub fn set_image_blur_filter_sigma(&mut self, sigma: f32) {
        self.0[45] = sigma;
    }

    pub fn set_image_blur_filter_coeff(&mut self, coeff: [f32; 3]) {
        self.0[48..51].copy_from_slice(&coeff);
    }

    pub fn set_conic_start_angle(&mut self, angle: f32) {
        // Byte offset 208 (`conic_start_angle` in the WGSL Params struct);
        // float 51 (byte offset 204) holds the scissor radius.
        self.0[52] = angle;
    }

    /// The clip shape, read by the shader variant of a draw under one: the
    /// rest of the row the conic angle starts, and the two rows after it.
    pub fn set_clip(&mut self, clip: Option<&ClipCoverage>) {
        if let Some(clip) = clip {
            self.0[54..64].copy_from_slice(&clip.uniform_rows());
        }
    }

    /// The coverage mask, read by the shader variant of a draw under one:
    /// where its corner lies, the pixels it spans and what one of them is
    /// of its image, in the halves of the scissor matrix's columns that no
    /// shader reads, and beside the conic angle whether it takes a pixel
    /// whole or not at all.
    pub fn set_clip_mask(&mut self, mask: Option<&MaskCoverage>) {
        if let Some(mask) = mask {
            self.0[2..4].copy_from_slice(&mask.origin);
            self.0[6..8].copy_from_slice(&mask.size);
            self.0[10..12].copy_from_slice(&mask.texel);
            self.0[53] = if mask.normalize {
                2.0
            } else {
                f32::from(u8::from(mask.hard))
            };
        }
    }

    /// An image paint's transfer, in the paint matrix's first column's w
    /// (`paint_mat[0].w`), which no image paint reads. Written only for a
    /// paint that has one: a filter pass keeps its own values in that column.
    pub fn set_image_transfer(&mut self, transfer: Option<crate::paint::Transfer>) {
        if let Some(transfer) = transfer {
            self.0[15] = transfer.uniform();
        }
    }

    /// Preserve the gradient's dither flag when marking premultiplied colors.
    pub fn set_gradient_premultiplied(&mut self, premultiplied: bool) {
        if premultiplied {
            let flags = &mut self.0[12 + crate::renderer::params::GRADIENT_FLAGS_INDEX];
            *flags = (*flags as u32 | 1) as f32;
        }
    }
}

impl From<&Params> for UniformArray {
    fn from(params: &Params) -> Self {
        let mut arr = Self::default();

        arr.set_scissor_mat(params.scissor_mat);
        arr.set_paint_mat(params.paint_mat);
        arr.set_inner_col(params.inner_col);
        arr.set_outer_col(params.outer_col);
        arr.set_scissor_ext(params.scissor_ext);
        arr.set_scissor_scale(params.scissor_scale);
        arr.set_scissor_radius(params.scissor_radius);
        arr.set_extent(params.extent);
        arr.set_radius(params.radius);
        arr.set_feather(params.feather);
        arr.set_stroke_mult(params.stroke_mult);
        arr.set_stroke_thr(params.stroke_thr);
        arr.set_shader_type(params.shader_type.to_f32());
        arr.set_tex_type(params.tex_type);
        arr.set_glyph_texture_type(params.glyph_texture_type as f32);
        arr.set_image_blur_filter_direction(params.image_blur_filter_direction);
        arr.set_image_blur_filter_sigma(params.image_blur_filter_sigma);
        arr.set_image_blur_filter_coeff(params.image_blur_filter_coeff);
        arr.set_conic_start_angle(params.conic_start_angle);
        arr.set_clip(params.clip.as_ref());
        arr.set_clip_mask(params.clip_mask.as_ref());
        arr.set_image_transfer(params.image_transfer);
        arr.set_gradient_premultiplied(params.gradient_premultiplied);

        arr
    }
}

enum OwnedBindingResource {
    TextureView(wgpu::TextureView),
    ExternalTexture(wgpu::ExternalTexture),
}

impl OwnedBindingResource {
    fn is_external(&self) -> bool {
        matches!(self, Self::ExternalTexture(_))
    }
}

impl<'a> From<&'a OwnedBindingResource> for wgpu::BindingResource<'a> {
    fn from(owned: &'a OwnedBindingResource) -> Self {
        match owned {
            OwnedBindingResource::TextureView(texture_view) => Self::TextureView(texture_view),
            OwnedBindingResource::ExternalTexture(texture_view) => {
                Self::ExternalTexture(texture_view)
            }
        }
    }
}

#[derive(Clone, Debug)]
enum Texture {
    Internal(wgpu::Texture),
    External(wgpu::ExternalTexture),
}

#[derive(Clone, Debug)]
pub struct Image {
    texture: Texture,
    info: ImageInfo,
    /// The renderer made the texture. Only its uploads wait for the next
    /// frame's command buffer: a caller's texture takes them at once, as it
    /// takes the caller's own writes, and may be destroyed by the caller.
    owned: bool,
    /// `WGPURenderer::flush_count` when the image was made: an image made
    /// since the last flush is drawn by no frame yet.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    flushes_at_alloc: u64,
}

// Only these flags change a sampler descriptor; the rest would split the cache for nothing.
const SAMPLER_FLAGS: crate::ImageFlags = crate::ImageFlags::REPEAT_X
    .union(crate::ImageFlags::REPEAT_Y)
    .union(crate::ImageFlags::NEAREST)
    .union(crate::ImageFlags::GENERATE_MIPMAPS);

type SamplerCache = Rc<RefCell<HashMap<crate::ImageFlags, wgpu::Sampler>>>;

/// Pipelines kept between flushes. Above this, a flush evicts the least recently used. Large enough to keep the
/// pipelines of views that are not being drawn.
const PIPELINE_CACHE_CAPACITY: usize = 512;

/// Flushes a pipeline stays protected after its last use, even above `PIPELINE_CACHE_CAPACITY`. A frame is several
/// flushes when the app draws layers, so this keeps a whole frame's pipelines, and views that alternate within a
/// few frames.
const PIPELINE_RECENT_FLUSHES: u64 = 64;

#[derive(Debug)]
struct CachedPipeline {
    pipeline: wgpu::RenderPipeline,
    last_used: u64,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct OverlayWarmup {
    format: wgpu::TextureFormat,
    rx: Option<std::sync::mpsc::Receiver<(PipelineState, wgpu::RenderPipeline)>>,
}

/// Device handles allocated once for a canvas. The UI switches the exclusive
/// encoder owner between frames. Commands carry their own ordered uploads,
/// and only the active owner may grow buffers or mutate draw caches.
struct CanvasResources {
    shader: wgpu::ShaderModule,
    empty: wgpu::TextureView,
    uniform_buffer: wgpu::Buffer,
    uniform_stride: u64,
    vertex_buffer: wgpu::Buffer,
    fan_index_buffer: wgpu::Buffer,
    viewport_layout: wgpu::BindGroupLayout,
    draw_layouts: [DrawLayout; 2],
}

/// WGPU renderer.
#[derive(Debug)]
pub struct WGPURenderer {
    #[cfg(not(target_family = "wasm"))]
    worker: Option<worker::Worker>,
    #[cfg(not(target_family = "wasm"))]
    window_flush: bool,
    #[cfg(not(target_family = "wasm"))]
    window_packet: Option<CanvasPacket>,
    #[cfg(not(target_family = "wasm"))]
    expired: Vec<(ImageId, Image)>,
    retained_vertices: vertices::Cache,
    subtrees: subtree::Cache,
    device: wgpu::Device,
    queue: wgpu::Queue,

    shader_module: Rc<wgpu::ShaderModule>,

    screen_view: [f32; 2],

    empty_texture_view: wgpu::TextureView,
    sampler_cache: SamplerCache,
    uniform_buffer: wgpu::Buffer,
    uniform_stride: u64,
    vertex_buffer: wgpu::Buffer,
    fan_indices: FanIndices,
    fan_index_buffer: wgpu::Buffer,
    // Staging for a frame's vertices, fan indices, uniforms and image uploads, copied by the frame's own command
    // buffers.
    staging_belt: wgpu::util::StagingBelt,
    direct_streams: bool,
    color_instances: bool,
    uploads: StreamUploads,
    retained_paint: Option<(UniformArray, Option<wgpu::Buffer>)>,
    // Image uploads staged for the next frame's command buffer, copied at its start.
    pending_copies: Vec<PendingCopy>,
    screen_stencil: TargetStencil,
    stencil_buffer_for_textures: HashMap<wgpu::Texture, TargetStencil>,
    viewport_bind_groups: ViewportBindGroups,
    draw_bindings: BindingCache,
    /// Without and with a coverage mask.
    draw_layouts: [DrawLayout; 2],
    pipeline_cache: Rc<RefCell<HashMap<PipelineState, CachedPipeline>>>,
    #[cfg(not(target_arch = "wasm32"))]
    overlay_warmup: Option<OverlayWarmup>,
    slicing: Option<SubmissionSlicing>,
    last_frame_slices: Vec<u32>,
    /// Built on the first upload of an image with `GENERATE_MIPMAPS`.
    mipmaps: Option<MipmapGenerator>,
    flush_count: u64,
    render_target_reader: RenderTargetReader,
}

/// Rasterizes an image element into an offscreen canvas at the given size.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn rasterize_to_canvas(
    element: &web_sys::HtmlImageElement,
    size: crate::image::Size,
) -> Result<web_sys::HtmlCanvasElement, crate::ErrorKind> {
    use wasm_bindgen::JsCast;

    let canvas = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.create_element("canvas").ok())
        .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        .ok_or(crate::ErrorKind::UnsupportedOperation)?;
    canvas.set_width(size.width as u32);
    canvas.set_height(size.height as u32);

    let context = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|context| context.dyn_into::<web_sys::CanvasRenderingContext2d>().ok())
        .ok_or(crate::ErrorKind::UnsupportedOperation)?;
    context
        .draw_image_with_html_image_element_and_dw_and_dh(
            element,
            0.,
            0.,
            size.width as f64,
            size.height as f64,
        )
        .map_err(|_| crate::ErrorKind::UnsupportedOperation)?;

    Ok(canvas)
}

/// Fills an image's mip levels: each is the level above sampled bilinearly
/// at its own texel centres, the 2x2 box average `glGenerateMipmap`
/// produces, so both backends minify alike. One render pass per level on
/// a pipeline per texture format, built on first use.
#[derive(Debug)]
struct MipmapGenerator {
    module: wgpu::ShaderModule,
    bind_group_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

impl WGPURenderer {
    /// Submits each frame in slices of render passes; see
    /// [`SubmissionSlicing`]. `None`, the default, encodes the frame into the
    /// one command buffer that the flush returns.
    pub fn set_submission_slicing(&mut self, slicing: Option<SubmissionSlicing>) {
        // Sliced frames upload through the queue (see `SubmissionSlicing`), so
        // uploads staged before, waiting for the next frame's command buffer,
        // go now: a short sliced frame's one command buffer may be held while
        // the queue takes a later upload to the same image.
        if slicing.is_some() && self.slicing.is_none() && !self.pending_copies.is_empty() {
            self.submit_pending_copies();
        }
        self.slicing = slicing;
    }

    /// The slicing in effect; see [`Self::set_submission_slicing`].
    pub fn submission_slicing(&self) -> Option<SubmissionSlicing> {
        self.slicing
    }

    /// Render passes in each command buffer of the last frame, in submission
    /// order: every entry but the last was submitted during the flush, the
    /// last is the command buffer the flush returned. Empty until a frame
    /// has been flushed.
    pub fn last_frame_slices(&self) -> &[u32] {
        &self.last_frame_slices
    }
}

/// What a blur's first draw reads the render target through, and
/// whether a blur was skipped yet.
#[derive(Debug, Default)]
struct RenderTargetReader {
    /// The screen's pixels a blur reads, at their place on the screen:
    /// a surface texture can be copied, not sampled. Kept at the output's
    /// size, as the stencil buffer is, since a blur drawn every frame copies
    /// every frame.
    screen_copy: Option<wgpu::Texture>,
    // Blurs run every frame, so a skipped one logs once, not per frame.
    warned: bool,
}

impl WGPURenderer {
    /// Use a dedicated native thread for pass encoding. Switch between frames.
    #[cfg(not(target_family = "wasm"))]
    pub fn set_render_thread(&mut self, enabled: bool) -> std::io::Result<()> {
        if !enabled {
            if !self.pending_copies.is_empty() {
                self.submit_pending_copies();
            }
            self.expired.clear();
            self.worker = None;
        } else if self.worker.is_none() {
            if !self.pending_copies.is_empty() {
                self.submit_pending_copies();
            }
            self.worker = Some(worker::Worker::new(
                self.device.clone(),
                self.queue.clone(),
                self.resources(),
            )?);
        }
        Ok(())
    }

    /// Share the scheduling queue, keeping the two canvases' device caches independent.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn share_render_thread(&mut self, parent: &Self) {
        match (&self.worker, &parent.worker) {
            (None, None) => return,
            (Some(a), Some(b)) if a.shares_queue(b) => return,
            _ => {}
        }
        if !self.pending_copies.is_empty() {
            self.submit_pending_copies();
        }
        self.expired.clear();
        self.worker = parent
            .worker
            .as_ref()
            .map(|worker| worker.fork(self.resources()));
    }

    /// Transfer the next unsliced flush into the enclosing frame submission.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn arm_window_flush(&mut self) {
        self.window_flush = self.worker.is_some() && self.slicing.is_none();
    }

    /// Return owned painter commands without waiting for a pipeline or pass.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn take_window_packet(&mut self) -> Option<CanvasPacket> {
        self.window_packet.take()
    }

    /// Run a complete dependency-ordered submission on this canvas's worker.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    pub fn enqueue_window(&self, job: impl FnOnce(&mut RenderBackend) + Send + 'static) {
        if let Some(worker) = &self.worker {
            worker.enqueue(job)
        } else {
            job(&mut RenderBackend::new(
                self.device.clone(),
                self.queue.clone(),
            ))
        }
    }

    /// True if a dedicated encoder is available.
    #[cfg(not(target_family = "wasm"))]
    pub fn has_render_thread(&self) -> bool {
        self.worker.is_some()
    }

    /// Number of passes dispatched to the active render thread.
    #[cfg(not(target_family = "wasm"))]
    pub fn threaded_passes(&self) -> u64 {
        self.worker.as_ref().map_or(0, worker::Worker::passes)
    }

    /// Count of atlas quads expanded on the worker.
    #[cfg(not(target_family = "wasm"))]
    pub fn threaded_quads(&self) -> u64 {
        self.worker.as_ref().map_or(0, worker::Worker::quads)
    }

    /// Release immutable text buffers when the window trims its render caches.
    pub fn trim_text_vertices(&mut self) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(worker) = &self.worker {
            worker.trim();
        }
        self.draw_bindings = Default::default();
        self.retained_paint = None;
        self.retained_vertices = Default::default();
        self.subtrees = Default::default();
    }

    /// Geometry reuse on the active encoder, including worker flushes.
    pub fn subtree_geometry_stats(&self) -> SubtreeStats {
        #[cfg(not(target_family = "wasm"))]
        if let Some(worker) = &self.worker {
            return worker.subtrees();
        }
        self.subtrees.stats
    }

    /// Stream traffic since initialization of the active encoder.
    pub fn stream_uploads(&self) -> StreamUploads {
        #[cfg(not(target_family = "wasm"))]
        if let Some(worker) = &self.worker {
            return worker.uploads();
        }
        self.uploads
    }

    /// Immutable glyph vertex buffer hits and bytes spared on upload.
    pub fn retained_text_vertices(&self) -> (u64, u64) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(worker) = &self.worker {
            return worker.stats();
        }
        self.retained_vertices.stats()
    }
}

/// The render-loop state an image-filter pass draws through: the images,
/// the target it must restore when done, the open pass builder and the
/// pipeline mapper.
/// The frame's command encoding: the encoder, the uniform slots staged for
/// it, and, with slicing on, the command buffers submitted so far.
struct FrameEncoder<'a> {
    device: wgpu::Device,
    queue: wgpu::Queue,
    encoder: wgpu::CommandEncoder,
    /// The belt the frame's uploads are staged in, finished before each of
    /// the frame's command buffers is: their copies read staging it maps.
    staging_belt: &'a mut wgpu::util::StagingBelt,
    uniform_base: u32,
    uniform_buffer: wgpu::Buffer,
    uniform_stride: u64,
    uniforms: FrameUniforms,
    slicing: Option<SubmissionSlicing>,
    /// Render passes in each command buffer submitted so far.
    slices: Vec<u32>,
    /// Render passes begun on the current encoder.
    passes: u32,
}

/// Where a frame stages its uniform slots.
enum FrameUniforms {
    /// One verified, immutable paint shared by all draws in this pass.
    Resident,
    /// Unsliced: in the belt, whose copy into the uniform buffer the frame's
    /// one command buffer records first; the bytes of it used so far.
    Mapped {
        slots: wgpu::BufferViewMut,
        bytes: usize,
    },
    /// Sliced: in memory, each slice's uploaded ahead of its submit, and how
    /// many bytes have been.
    Staged { staging: Vec<u8>, written: usize },
}

struct FilterPass<'a, 'b> {
    images: &'a ImageStore<Image>,
    current_render_target: &'a mut RenderTarget,
    render_pass_builder: &'a mut RenderPassBuilder<'b>,
    pipeline_and_bindgroup_mapper: &'a mut CommandToPipelineAndBindGroupMapper,
}

// Vulkan needs a dynamic reference even when the first stencil draw
// unconditionally updates the winding count. Equal with a zero read mask
// always passes and tells wgpu that the pipeline needs the reference.

// Only initial full clears disappear into the load op. Reject any command
// that might emit a second paint slot, including a partial or stencil clear.

#[derive(Clone, PartialEq, Debug)]
enum StencilTest {
    Disabled,
    Enabled {
        stencil_state: wgpu::StencilState,
        stencil_reference: u32,
    },
}

#[test]
fn first_stencil_draw_sets_a_reference_and_preserves_clip_bits() {
    for clip in [false, true] {
        for (test, clear) in [(concave_winding(clip), false), (clear_stencil(clip), true)] {
            let StencilTest::Enabled {
                stencil_state: state,
                stencil_reference: reference,
            } = test
            else {
                panic!("winding and clearing require a stencil attachment");
            };
            assert!(state.is_enabled() && state.needs_ref_value());
            assert_eq!(state.write_mask & 0xff, if clip { 0x7f } else { 0xff });
            for face in [state.front, state.back] {
                assert_eq!(face.compare, wgpu::CompareFunction::Equal);
                if clear {
                    assert_eq!(face.pass_op, wgpu::StencilOperation::Zero);
                }
            }
            for value in 0..=0xff {
                let passes = (value & state.read_mask) == (reference & state.read_mask);
                assert_eq!(passes, clear || !clip || value & 0x80 != 0);
            }
        }
    }
}

// Only what materialize() reads belongs in the key; anything else would split the cache for nothing.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct PipelineState {
    subtree: bool,
    position_stream: bool,
    program: DrawProgram,
    render_to_texture: bool,
    color_target_state: wgpu::ColorTargetState,
    primitive_topology: wgpu::PrimitiveTopology,
    cull_mode: Option<wgpu::Face>,
    stencil_state: Option<wgpu::StencilState>,
    /// The draw is under a clip shape, which only its fragment entry point evaluates.
    clip_shape: bool,
    /// The draw is under a coverage mask, which only its fragment entry point reads.
    clip_mask: bool,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum DrawProgram {
    IndexedMesh,
    IndexedShader(u64),
    FrozenFills,
    Paint,
    AtlasInstances,
    SolidInstances,
    GlyphInstances,
    ColorInstances,
    ColorQuads,
    MaskLayer,
    CanvasResolve,
    DisplayImage,
}

/// The layout of the draws' second bind group - their uniforms, image and glyph texture, and under a coverage mask
/// the mask - and the pipeline layout over it and the viewport's. A draw under no mask binds no mask texture: the
/// group is bound again for every draw's uniforms, and a binding more costs each of those binds.
#[derive(Clone, Debug)]
struct DrawLayout {
    bind_group: wgpu::BindGroupLayout,
    pipeline: wgpu::PipelineLayout,
}

/// The texture a draw samples as its image: one of the canvas's, or a view
/// the renderer holds itself.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum MainTexture {
    Image(Option<ImageId>),
    View(wgpu::TextureView),
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct BindGroupState {
    image: MainTexture,
    glyph_texture: GlyphTexture,
    clip_mask: Option<ImageId>,
}

// The mapped belt alternates buffers while earlier frames are in flight.
// Keep one hot set per backing buffer. An individual binding still has to
// match the live texture handles and sampling flags at its first use.
type DrawBindings = FnvHashMap<BindGroupState, DrawBinding>;

#[derive(Debug)]
struct BufferBindings {
    buffer: wgpu::Buffer,
    groups: DrawBindings,
    frame: u64,
}

#[derive(Debug, Default)]
struct BindingCache {
    slots: Vec<BufferBindings>,
}

// IDs are scoped to an ImageStore. Validate the actual texture handles
// and sampler flags before the first use in a different flush.
#[derive(Debug)]
struct DrawBinding {
    group: wgpu::BindGroup,
    last: u64,
    resources: Option<[Option<(wgpu::Texture, crate::ImageFlags)>; 3]>,
}

/// Viewport bind groups kept between flushes beyond those the last one bound. One costs about 5 KB to keep and
/// 10 microseconds to make again.
const VIEWPORT_BIND_GROUP_CAPACITY: usize = 128;

/// The viewport uniform of each render target size, bound as group 0 by every
/// pass on a target of that size. A frame's targets repeat their sizes, within
/// the frame and from one frame or flush to the next, so the uniform and bind
/// group made for a size are kept: up to `VIEWPORT_BIND_GROUP_CAPACITY` sizes
/// beyond those the last flush bound, the least recently bound dropped first.
#[derive(Debug)]
struct ViewportBindGroups {
    layout: wgpu::BindGroupLayout,
    /// The bind group of each size and the last flush that bound it.
    groups: HashMap<[u32; 2], (wgpu::BindGroup, u64)>,
}

/// A render target's stencil: the texture its passes attach, made by the first
/// pass that needs one, and whether a clip plane armed in it outlives the pass
/// that wrote it. A fill zeroes the winding it counted before the next command
/// draws, so the plane is the only stencil content one pass hands another.
#[derive(Debug, Default)]
struct TargetStencil {
    texture: Option<wgpu::Texture>,
    clip_armed: bool,
}

/// Whose stencil the current target's passes attach.
enum StencilTarget {
    Screen,
    Image(wgpu::Texture),
    /// A filter's target: its passes draw no fills and take no clip.
    None,
}

/// What a command does with its target's stencil.
#[derive(Clone, Copy, Debug, PartialEq)]
enum StencilUse {
    /// Ends the pass: a change of target, or a filter or a blur's first
    /// draw, which draw into targets of their own.
    PassEnd,
    /// Draws without it.
    Unused,
    /// Counts winding in it, or tests the clip plane.
    Used,
    /// Arms the clip plane: `ClipReset { visible: true }`.
    Arms,
    /// Disarms the clip plane: `ClipReset { visible: false }`.
    Disarms,
}

struct RenderPassBuilder<'a> {
    device: wgpu::Device,
    frame: FrameEncoder<'a>,
    surface_view: wgpu::TextureView,
    surface_format: wgpu::TextureFormat,
    texture_view: wgpu::TextureView,
    /// The stencil the open pass attaches, if any.
    stencil_buffer: Option<wgpu::Texture>,
    /// Whose stencil the current target's next pass attaches if it needs one.
    stencil_target: StencilTarget,
    viewport: [f32; 2],
    vertex_buffer: wgpu::Buffer,
    vertex_base: u64,
    index_base: u64,
    fan_indices: wgpu::Buffer,
    rendering_to_texture: bool,
    viewport_bind_groups: &'a mut ViewportBindGroups,
    flush_count: u64,
    rpass: Option<wgpu::RenderPass<'a>>,
    /// The load op the current target's pass begins with, while no draw has
    /// begun it: a clear of the whole target before any draw is one, see
    /// `clear_on_load`. A pass that loads and stores its target without drawing
    /// changes nothing and is not free - on Metal it is a command buffer of
    /// its own, see `SubmissionSlicing` - so a target that is left again
    /// before anything is drawn into it gets no pass.
    pending_load: Option<wgpu::LoadOp<wgpu::Color>>,
    screen_stencil: &'a mut TargetStencil,
    screen_view: [f32; 2],
    screen_surface_format: wgpu::TextureFormat,
    stencil_buffer_for_textures: &'a mut HashMap<wgpu::Texture, TargetStencil>,
    /// Each command's use of the stencil, and the one being drawn: a pass
    /// that begins looks ahead to its end.
    stencil_uses: Vec<StencilUse>,
    command_index: usize,
    subtree: Option<subtree::Binding>,
    scroll: Option<vertices::ScrollDraws>,
    viewport_bind_group: wgpu::BindGroup,
    current_pipeline_state: Option<PipelineState>,
    current_stencil_reference: Option<u32>,
    current_bound_offset: Option<u32>,
    // The scissor rect set on the open pass; none is the whole target.
    current_clip_bounds: Option<[u32; 4]>,
    /// What the draws that follow are scissored to: what the current
    /// command's clip leaves of the target.
    clip_bounds: Option<[u32; 4]>,
}

struct CommandToPipelineAndBindGroupMapper {
    device: wgpu::Device,
    empty_texture_view: wgpu::TextureView,
    sampler_cache: SamplerCache,
    uniform_buffer: wgpu::Buffer,
    current_uniforms: Option<UniformArray>,
    shader_module: Rc<wgpu::ShaderModule>,

    current_bind_group_state: Option<BindGroupState>,
    current_bind_group: Option<wgpu::BindGroup>,
    /// Validate at most once per state and flush. The uniform buffer,
    /// texture identities and sampler state stay fixed within a flush.
    bind_groups: DrawBindings,
    reused: u64,
    created: u64,
    /// Without and with a coverage mask.
    draw_layouts: [DrawLayout; 2],
    pipeline_cache: Rc<RefCell<HashMap<PipelineState, CachedPipeline>>>,
    flush_count: u64,
}
