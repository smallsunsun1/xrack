mod comparison;
mod geometry;
mod index;
mod painting;
mod parts;
mod regions;
mod transfer;

use geometry::can_replay_children;
pub(crate) use geometry::{is_fractional_canvas_viewport, is_paint_viewport};
pub(crate) use index::{can_clip_surface, intersects_damage};
use index::{
    device_extent, paint_extent, paint_weight, paintless_container, window_uses_only_clear,
};
use regions::{overlap, split_uncovered};

use crate::{LayoutNode, Node, PaintFrame, Palette, Rect, Renderer, Role, TextMeasurer, shadow};
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
    time::Duration,
};
use web_time::Instant;
use xrack_layout::PaintPath;
use xrack_layout::item::{ButtonStyle, ContainerPaint, ItemPaint, paint as item_paint};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::PropertyId as Prop;
use xrack_runtime::{CAPTURE_TEXTURE_PREFIX, ItemKind, PaintComparison, SceneFeature};

/// A nonempty rectangle in physical window pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DamageRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

const COMPACT_REGIONS: usize = 64;
const MAX_REGIONS: usize = 256;
const MAX_FILL_PIECES: usize = 16;

/// Disjoint rectangles whose contents can be redrawn in one paint traversal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageRegions {
    rects: [DamageRect; MAX_REGIONS],
    len: usize,
    max_height: u32,
    merged_to_fit: bool,
}

struct SolidUpdate {
    region: DamageRect,
    pixels: SolidPixels,
}

enum SolidPixels {
    Single([u8; 4]),
    Pieces(Vec<(DamageRect, [u8; 4])>),
}

/// Work performed to update the persistent window image, in physical pixels.
// Keep the bounded region list inline so repaint planning and reporting do not allocate.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowDamage {
    Full,
    Partial {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    PartialRegions(DamageRegions),
    Unchanged,
}

impl WindowDamage {
    fn regions(&self) -> Option<DamageRegions> {
        match self {
            Self::Partial {
                x,
                y,
                width,
                height,
            } => {
                let mut regions = DamageRegions::default();
                regions.insert_at(
                    0,
                    DamageRect {
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                    },
                );
                Some(regions)
            }
            Self::PartialRegions(regions) => Some(*regions),
            Self::Full | Self::Unchanged => None,
        }
    }

    fn between(before: &Scene, after: &Scene) -> Self {
        Self::between_clipped(before, after, &[])
    }

    fn between_clipped(before: &Scene, after: &Scene, clipped: &[usize]) -> Self {
        if before.style != after.style {
            return Self::Full;
        }
        let same_geometry = Rc::ptr_eq(&before.geometry, &after.geometry);
        let mut damage = after.paint_updates;
        if !before.viewport_damage(after, &mut damage) {
            return Self::Full;
        }
        if same_geometry {
            // Input-only changes can compare sparse state on retained bounds.
            // Editors and active drop outlines can repaint at an unchanged path.
            if !before.input.iter().chain(&after.input).all(|(&index, _)| {
                !before.input_changed(index, after, index)
                    || damage.insert(after.geometry.items[index].extent)
            }) {
                return Self::Full;
            }
        } else if !damage.extend(&before.paint_since_geometry)
            || !before.changed_geometry(after, &mut damage)
        {
            return Self::Full;
        }
        if same_geometry && !clipped.is_empty() {
            Self::expand_damage(damage, &after.geometry, &[], clipped)
        } else if same_geometry {
            after.geometry.resolve_stable_damage(damage)
        } else {
            Self::resolve_damage(damage, &after.geometry, &before.geometry.batches)
        }
    }

    fn resolve_damage(
        damage: DamageRegions,
        geometry: &Geometry,
        previous_batches: &[Rect],
    ) -> Self {
        Self::expand_damage(damage, geometry, previous_batches, &[])
    }

    fn expand_damage(
        mut damage: DamageRegions,
        geometry: &Geometry,
        previous_batches: &[Rect],
        clipped: &[usize],
    ) -> Self {
        if damage.len == 0 {
            return Self::Unchanged;
        }
        // Bound large texture replays independently of the CPU savings
        // estimate used to choose whether an eligible plan is profitable.
        let maximum_area = geometry.index.viewport.width * geometry.index.viewport.height * 0.7;
        // Preserve complete overlapping paint groups and batches, including
        // their original coverage math. A group crossing two regions merges them.
        for _ in 0..4 {
            let old = damage;
            for region in old.rectangles() {
                let query = region.as_rect();
                if !geometry.index.visit(query, |entry, extent, _| {
                    // The plan can only grow. A painter already inside this
                    // region needs no further merge or search of the list.
                    extent.intersect(query) == extent
                        || geometry.replay_index.as_ref().is_some_and(|replay| {
                            replay.children[entry].is_some_and(|child| {
                                child.clipped_surface || clipped.contains(&child.item)
                            })
                        })
                        || damage.insert(extent)
                }) {
                    return Self::Full;
                }
                if !previous_batches
                    .iter()
                    .filter(|&&extent| overlap(extent, query))
                    .all(|&extent| damage.insert(extent))
                {
                    return Self::Full;
                }
            }
            let area: f32 = damage
                .rectangles()
                .iter()
                .map(|r| r.width as f32 * r.height as f32)
                .sum();
            if area >= maximum_area {
                return Self::Full;
            }
            if damage == old {
                return if let [
                    DamageRect {
                        x,
                        y,
                        width,
                        height,
                    },
                ] = damage.rectangles()
                {
                    Self::Partial {
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                    }
                } else {
                    Self::PartialRegions(damage)
                };
            }
        }
        Self::Full
    }
}

struct Scene {
    root: Node,
    layout: Option<Rc<LayoutNode>>,
    geometry: Rc<Geometry>,
    input: BTreeMap<usize, PaintInput>,
    active_viewports: Vec<usize>,
    style: SceneStyle,
    paint_updates: DamageRegions,
    paint_since_geometry: DamageRegions,
}

struct SceneStyle {
    theme: Palette,
    font_context: Rc<()>,
    font_style: (u16, bool, Option<f32>),
    font_scale: xrack_layout::FontScale,
    generation: u64,
}

impl PartialEq for SceneStyle {
    fn eq(&self, other: &Self) -> bool {
        self.theme == other.theme
            && Rc::ptr_eq(&self.font_context, &other.font_context)
            && self.font_style == other.font_style
            && self.font_scale == other.font_scale
            && self.generation == other.generation
    }
}

// Canvas path nodes carry only their resolved drawing inputs. A brush change
// cannot alter their coverage footprint or participation in a primitive run.

struct CachedDamage {
    seed: Box<[DamageRect]>,
    merged_to_fit: bool,
    expanded: WindowDamage,
}

struct Geometry {
    // Native nodes draw within their own bounds. Their Rust registration and
    // mount can disappear even when the caller reuses an identical scene.
    custom_items: Vec<(usize, xrack_runtime::CustomPaintLifetime)>,
    part_owners: OnceCell<BTreeMap<usize, Option<usize>>>,
    items: Vec<Item>,
    batches: Vec<Rect>,
    paths: BTreeMap<Vec<usize>, usize>,
    // Text state and synthetic button presses can change without a pointer event.
    independent: Vec<usize>,
    islands: Vec<PaintViewport>,
    capture_images: BTreeMap<String, Vec<usize>>,
    index: PaintIndex,
    replay_index: Option<PaintReplayIndex>,
    damage_plans: RefCell<VecDeque<CachedDamage>>,
    scale: f32,
}

pub(crate) type PaintReplay<'a> = BTreeMap<&'a [usize], Vec<crate::PaintChild>>;

/// The layout's bounded consumers, used after offscreen producers report
/// which published attachments actually changed.
pub(crate) struct WindowCaptureDamage<'a> {
    geometry: &'a Geometry,
    work: WindowDamage,
}

struct PaintReplayIndex {
    // One entry per spatial index record. Batch bounds have no child.
    children: Vec<Option<IndexedChild>>,
    groups: Vec<ReplayGroup>,
}

struct ReplayGroup {
    path: Vec<usize>,
    opaque: bool,
    first_entry: usize,
}

#[derive(Clone, Copy)]
struct IndexedChild {
    group: usize,
    path: PaintPath,
    item: usize,
    // A panel is selected by its whole bounds, then paints only inside the damage.
    clipped_surface: bool,
}

struct PaintViewport {
    item: usize,
    // Sharing this handle across snapshots certifies that the viewport's
    // node and complete layout are unchanged.
    work: Rc<u32>,
}

enum Batchable {
    Barrier,
    Primitives(Option<Rect>),
}

struct Item {
    node: Node,
    path: Vec<usize>,
    depth: usize,
    bounds: Rect,
    extent: Rect,
    // Device-space coverage, independent of the current background color.
    opaque_bounds: Option<Rect>,
    clip: Rect,
    enabled: bool,
    direction: xrack_runtime::LayoutDirection,
    direction_override: Option<xrack_runtime::LayoutDirection>,
    transform: [f32; 6],
    overflow: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct PaintInput {
    hovered: bool,
    pressed: bool,
    focused: bool,
    editing: bool,
    focused_link: Option<usize>,
    drop_target: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PaintCells {
    first: [usize; 2],
    last: [usize; 2],
}

struct PaintGrid {
    bands: usize,
    scale: [f32; 2],
    buckets: Vec<Vec<usize>>,
    wide: Vec<usize>,
}

/// Physical bounds indexed by viewport cells once the geometry is reused.
struct PaintIndex {
    viewport: Rect,
    entries: Vec<(Rect, u32)>,
    grid: OnceCell<PaintGrid>,
    work: u64,
}

#[cfg(test)]
mod paint_index_tests;

#[derive(PartialEq, Eq)]
struct PatchKey {
    region: DamageRect,
    fills: Vec<(usize, u32)>,
}

struct PatchEntry {
    key: PatchKey,
    texture: Option<wgpu::Texture>,
}

struct PatchCopy {
    texture: wgpu::Texture,
    region: DamageRect,
    restore: bool,
}

struct WindowBacking {
    texture: wgpu::Texture,
    scale: f32,
    valid: bool,
    transfer: std::sync::Arc<std::sync::Mutex<TransferResources>>,
    patches: std::collections::VecDeque<PatchEntry>,
}

struct TransferResources {
    texture: wgpu::Texture,
    blitter: Option<WindowBlitter>,
    fill: Option<WindowSolidFill>,
    transfer_source: Option<wgpu::BindGroup>,
    upload: Vec<u8>,
    staging: Option<wgpu::util::StagingBelt>,
    solid_fill_target: Option<wgpu::BindGroup>,
}

#[cfg(not(target_family = "wasm"))]
pub(crate) struct WindowTransfer {
    resources: std::sync::Arc<std::sync::Mutex<TransferResources>>,
    target: wgpu::Texture,
    patches: Vec<PatchCopy>,
    updates: Vec<SolidUpdate>,
}

struct WindowSolidFill {
    format: wgpu::TextureFormat,
    pipeline: wgpu::ComputePipeline,
    updates: wgpu::Buffer,
}

/// Bind the retained viewport once while its physical texture is reused.
#[derive(Default)]
pub(crate) struct ViewportBlit {
    pipeline: Option<WindowBlitter>,
    input: Option<(wgpu::Texture, wgpu::BindGroup)>,
}

struct WindowBlitter {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl WindowBacking {
    fn new(renderer: &Renderer, target: &wgpu::Texture, scale: f32) -> Option<Self> {
        let format = target.format();
        let allowed = renderer
            .adapter
            .get_texture_format_features(format)
            .allowed_usages;
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        // Non-sRGB formats store the fill's original bytes without conversion.
        if matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
        ) && allowed.contains(wgpu::TextureUsages::COPY_DST)
        {
            usage |= wgpu::TextureUsages::COPY_DST;
        }
        if usage.contains(wgpu::TextureUsages::COPY_DST)
            && allowed.contains(wgpu::TextureUsages::STORAGE_BINDING)
            && (format == wgpu::TextureFormat::Rgba8Unorm
                || renderer
                    .device
                    .features()
                    .contains(wgpu::Features::BGRA8UNORM_STORAGE))
            && renderer
                .adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        {
            usage |= wgpu::TextureUsages::STORAGE_BINDING;
        }
        if !allowed.contains(usage)
            || !matches!(
                format.sample_type(None, Some(renderer.device.features())),
                Some(wgpu::TextureSampleType::Float { .. })
            )
        {
            return None;
        }
        let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack persistent window image"),
            size: target.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        Some(Self {
            transfer: std::sync::Arc::new(std::sync::Mutex::new(TransferResources {
                texture: texture.clone(),
                blitter: None,
                fill: None,
                transfer_source: None,
                upload: Vec::new(),
                staging: None,
                solid_fill_target: None,
            })),
            texture,
            scale,
            valid: false,
            patches: Default::default(),
        })
    }

    fn matches(&self, target: &wgpu::Texture, scale: f32) -> bool {
        self.texture.size() == target.size()
            && self.texture.format() == target.format()
            && self.scale == scale
    }

    fn prepare_patch(&mut self, device: &wgpu::Device, key: PatchKey) -> Option<PatchCopy> {
        const PATCH_COUNT: usize = 8;
        let Some(index) = self.patches.iter().position(|entry| entry.key == key) else {
            // Observe the state twice before reserving GPU memory.
            if self.patches.len() == PATCH_COUNT {
                self.patches.pop_front();
            }
            self.patches.push_back(PatchEntry { key, texture: None });
            return None;
        };
        let mut entry = self.patches.remove(index)?;
        let region = entry.key.region;
        let restore = entry.texture.is_some();
        let texture = entry
            .texture
            .get_or_insert_with(|| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("XRack repeat damage"),
                    size: wgpu::Extent3d {
                        width: region.width,
                        height: region.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.texture.format(),
                    usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            })
            .clone();
        self.patches.push_back(entry);
        Some(PatchCopy {
            texture,
            region,
            restore,
        })
    }
}

const SAMPLE_INTERVAL: u8 = 8;
const WARMUP_SAMPLE_INTERVAL: u8 = 4;
const RETRY_INTERVAL: u8 = 16;
const MAX_RETRY_INTERVAL: u8 = 128;
const PRIME_AFTER: u8 = 2;
const COST_MISSES_BEFORE_RETRY: u8 = 3;
const MIN_SKIPPED_WORK: u64 = 64;

#[derive(Default)]
pub(crate) struct WindowDamageState {
    forced: bool,
    backing: Option<WindowBacking>,
    solid_updates: Vec<SolidUpdate>,
    canvas_fills: Vec<crate::rectangle::Solid>,
    work_seen: Vec<u64>,
    previous: Option<Scene>,
    direct: DirectPaintCost,
    small_frames: u8,
    retry_in: u8,
    retry_interval: u8,
    analysis: AnalysisCost,
}

#[derive(Default)]
struct DirectPaintCost {
    many_opaque_leaves: bool,
    recent: [Option<Duration>; 2],
    typical: Duration,
    work: Option<u64>,
    sample_in: u8,
}

impl DirectPaintCost {
    fn start_sample(&mut self) -> Option<Instant> {
        if self.sample_in > 0 {
            self.sample_in -= 1;
            return None;
        }
        self.sample_in = if self.recent[0].is_none() {
            WARMUP_SAMPLE_INTERVAL - 1
        } else {
            SAMPLE_INTERVAL - 1
        };
        Some(Instant::now())
    }

    fn observe(&mut self, cost: Duration) {
        // Require repeated expensive direct frames. Startup and a preempted
        // frame must not make an otherwise cheap window allocate a backing.
        self.typical = match self.recent {
            [Some(oldest), Some(last)] => cost.min(oldest).min(last),
            _ => Duration::ZERO,
        };
        self.recent = [self.recent[1], Some(cost)];
        self.work = None;
    }
}

#[derive(Default)]
struct AnalysisCost {
    previous: Option<Duration>,
    misses: u8,
}

impl AnalysisCost {
    fn worthwhile(
        &mut self,
        saved: Duration,
        transfer: Duration,
        analysis: Duration,
        valid_backing: bool,
    ) -> bool {
        let typical = self
            .previous
            .replace(analysis)
            .map_or(analysis, |last| last.min(analysis));
        if saved >= transfer + typical {
            self.misses = 0;
            return true;
        }
        // Cost estimates can be inflated by preemption of the UI thread.
        // With a valid backing, require repeated evidence before discarding it.
        self.misses = self.misses.saturating_add(1);
        valid_backing && self.misses < COST_MISSES_BEFORE_RETRY
    }
}

#[cfg(test)]
mod damage_cost_tests;
