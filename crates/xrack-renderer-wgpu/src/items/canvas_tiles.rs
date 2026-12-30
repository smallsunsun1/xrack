use super::canvas::CanvasViewportClip;
use crate::{Canvas, PaintFrame, Renderer, WGPURenderer, retained_layers, theme::Palette};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    rc::Rc,
};
use xrack_layout::{LayoutNode, Rect};
use xrack_painter::{ImageFlags, ImageId, Paint, Path};
use xrack_runtime::{CanvasRenderStrategy, ItemKind, LayoutDirection, Node, SharedNodeIdentity};
#[cfg(not(target_arch = "wasm32"))]
use {
    super::canvas_worker::{PaintNode, Work, Worker},
    crate::RenderDevice,
    std::sync::mpsc,
    xrack_painter::{ImageInfo, PixelFormat},
};

const LIMIT: usize = 64;
const BYTE_LIMIT: u64 = 16 * 1024 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const BACKGROUND_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CanvasTileStats {
    pub rasterized: u64,
    pub reused: u64,
    pub background: u64,
}

#[derive(Clone)]
struct TileKey {
    region: [u64; 4],
    viewport: Option<CanvasViewportClip>,
    scale: u32,
    nodes: Vec<SharedNodeIdentity>,
    theme: Palette,
    direction: Option<LayoutDirection>,
    typography: Rc<()>,
    surface: bool,
    owner: Option<i64>,
    strategy: CanvasRenderStrategy,
    textures: Vec<(String, Option<(u64, u64)>)>,
}

impl PartialEq for TileKey {
    fn eq(&self, other: &Self) -> bool {
        self.same_destination(other)
            && self.nodes == other.nodes
            && self.textures == other.textures
            && self.theme == other.theme
            && self.direction == other.direction
            && Rc::ptr_eq(&self.typography, &other.typography)
    }
}

impl TileKey {
    fn same_destination(&self, other: &Self) -> bool {
        self.region == other.region
            && self.viewport == other.viewport
            && self.scale == other.scale
            && self.surface == other.surface
            && self.owner == other.owner
            && self.strategy == other.strategy
    }
}

struct CachedTile {
    key: TileKey,
    image: ImageId,
    bytes: u64,
    shown: bool,
    strategy: CanvasRenderStrategy,
}

#[derive(Default)]
pub(crate) struct CanvasTiles {
    cache: VecDeque<CachedTile>,
    bytes: u64,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Vec<(u64, TileKey, u64)>,
    #[cfg(not(target_arch = "wasm32"))]
    failed: VecDeque<TileKey>,
    waiting: Vec<SharedNodeIdentity>,
    strategies: HashMap<i64, (SharedNodeIdentity, CanvasRenderStrategy)>,
    pub(crate) synchronous: bool,
    #[cfg(not(target_arch = "wasm32"))]
    next_id: u64,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<Worker>,
    stats: CanvasTileStats,
}

impl CanvasTiles {
    #[cfg(not(target_arch = "wasm32"))]
    fn fail(&mut self, key: TileKey) {
        self.failed.truncate(LIMIT - 1);
        self.failed.push_front(key);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn disconnect(&mut self) {
        self.worker = None;
        for (_, key, _) in std::mem::take(&mut self.pending) {
            self.fail(key);
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        if !self.synchronous {
            self.waiting.clear();
            self.strategies.clear();
        }
    }

    pub(crate) fn take_strategy(&mut self, canvas: &Node) -> Option<CanvasRenderStrategy> {
        if self.strategies.is_empty() {
            return None;
        }
        let drawing = canvas
            .children
            .iter()
            .find(|node| node.boolean("__canvas-content", false))?;
        let (observed, strategy) = self.strategies.remove(&drawing.int("__canvas-owner")?)?;
        observed.matches(drawing).then_some(strategy)
    }

    pub(crate) fn clear_strategies(&mut self) {
        self.strategies.clear();
    }

    pub(crate) fn take_waiting(&mut self) -> Vec<SharedNodeIdentity> {
        std::mem::take(&mut self.waiting)
    }

    pub(crate) fn waiting_for_viewports(&self) -> &[SharedNodeIdentity] {
        &self.waiting
    }

    pub(crate) fn restore_waiting(&mut self, waiting: Vec<SharedNodeIdentity>) {
        self.waiting = waiting;
    }

    pub(crate) fn trim(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        for tile in self.cache.drain(..) {
            canvas.delete_image(tile.image);
        }
        self.bytes = 0;
    }

    pub(crate) fn reset_canvas(&mut self) {
        self.cache.clear();
        self.bytes = 0;
    }
}

impl Renderer {
    pub fn canvas_tile_stats(&self) -> CanvasTileStats {
        self.canvas_tiles.stats
    }

    pub(crate) fn record_canvas_strategy(&mut self, node: &Node, strategy: CanvasRenderStrategy) {
        if !self.canvas_tiles.synchronous
            && let Some(owner) = node.int("__canvas-owner")
        {
            self.canvas_tiles
                .strategies
                .insert(owner, (node.snapshot_identity(), strategy));
        }
    }

    fn retain_canvas_tile(
        &mut self,
        key: TileKey,
        image: ImageId,
        bytes: u64,
        strategy: CanvasRenderStrategy,
    ) {
        while self.canvas_tiles.cache.len() >= LIMIT || self.canvas_tiles.bytes + bytes > BYTE_LIMIT
        {
            let Some(old) = self.canvas_tiles.cache.pop_front() else {
                break;
            };
            self.canvas.delete_image(old.image);
            self.canvas_tiles.bytes -= old.bytes;
        }
        self.canvas_tiles.bytes += bytes;
        self.canvas_tiles.cache.push_back(CachedTile {
            key,
            image,
            bytes,
            shown: false,
            strategy,
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn collect_canvas_tiles(&mut self) {
        while let Some(worker) = self.canvas_tiles.worker.as_ref() {
            let done = match worker.finished.try_recv() {
                Ok(done) => done,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.canvas_tiles.disconnect();
                    break;
                }
            };
            let Some(index) = self
                .canvas_tiles
                .pending
                .iter()
                .position(|(id, _, _)| *id == done.id)
            else {
                continue;
            };
            let (_, key, bytes) = self.canvas_tiles.pending.swap_remove(index);
            let image = done.texture.and_then(|texture| {
                let info = ImageInfo::new(
                    ImageFlags::PREMULTIPLIED | ImageFlags::NEAREST,
                    texture.width() as usize,
                    texture.height() as usize,
                    PixelFormat::Rgba8,
                );
                self.canvas
                    .create_image_from_native_texture(texture, info)
                    .map_err(|error| error.to_string())
            });
            match image {
                Ok(image) => {
                    self.canvas_tiles.stats.background += 1;
                    self.retain_canvas_tile(key, image, bytes, CanvasRenderStrategy::Threaded);
                }
                Err(error) => {
                    tracing::debug!(%error, "Canvas worker could not draw a region");
                    self.canvas_tiles.fail(key);
                }
            }
        }
    }

    fn canvas_tile_key(
        &self,
        node: &Node,
        layout: &LayoutNode,
        area: Rect,
        frame: PaintFrame<'_>,
        nodes: Vec<SharedNodeIdentity>,
    ) -> TileKey {
        let [origin_x, origin_y] = ["__canvas-origin-x", "__canvas-origin-y"]
            .map(|key| xrack_runtime::canvas_logical_length(node, key).unwrap_or_default());
        TileKey {
            region: [
                origin_x + (f64::from(area.x) - f64::from(layout.bounds.x)),
                origin_y + (f64::from(area.y) - f64::from(layout.bounds.y)),
                f64::from(area.width),
                f64::from(area.height),
            ]
            .map(f64::to_bits),
            viewport: None,
            scale: frame.scale.to_bits(),
            nodes,
            theme: frame.theme,
            direction: layout.layout_direction_override(),
            typography: self.text.canvas_typography(),
            surface: false,
            owner: node.int("__canvas-owner"),
            strategy: requested_strategy(node),
            textures: Vec::new(),
        }
    }

    fn cached_canvas_tile(&mut self, key: &TileKey) -> Option<(ImageId, CanvasRenderStrategy)> {
        let index = self
            .canvas_tiles
            .cache
            .iter()
            .position(|tile| tile.key == *key)?;
        let tile = self.canvas_tiles.cache.remove(index)?;
        let image = (tile.image, tile.strategy);
        self.canvas_tiles.stats.reused += 1;
        self.canvas_tiles.cache.push_back(tile);
        Some(image)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn wait_for_canvas(&mut self, node: &Node) {
        self.needs_redraw = true;
        self.canvas_tiles.waiting.push(node.snapshot_identity());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn previous_canvas_tile(&self, key: &TileKey) -> Option<ImageId> {
        key.owner?;
        self.canvas_tiles
            .cache
            .iter()
            .rev()
            .find(|tile| tile.shown && tile.key.same_destination(key))
            .map(|tile| tile.image)
    }

    pub(crate) fn paint_canvas_surface(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<bool, String> {
        let [a, b, c, d, x, y] = self.canvas.transform().0;
        // A whole-pixel translation preserves the worker's sampling grid.
        if self.using_capture_canvas()
            || self.canvas_tiles.synchronous
            || frame.damage.is_some()
            || [a, b, c, d] != [frame.scale, 0.0, 0.0, frame.scale]
            || x.fract() != 0.0
            || y.fract() != 0.0
            || node.contains_scene_feature(xrack_runtime::SceneFeature::SceneImageTexture)
        {
            return Ok(false);
        }
        let clip = layout.bounds.intersect(layout.clip);
        if clip.width <= 0.0 || clip.height <= 0.0 {
            return Ok(true);
        }
        if node.children.is_empty() {
            return Ok(true);
        }
        let physical = retained_layers::device_bounds(clip, frame.scale);
        if physical.width * physical.height * 8.0 > BYTE_LIMIT as f32 {
            return Ok(false);
        }
        let device_clip = clip.scaled(frame.scale);
        let clip_with_mask = self
            .canvas_viewport_clip()
            .filter(|clip| clip.uses_mask())
            .map(|clip| clip.translated([-x, -y]));
        let viewport = if clip_with_mask.is_some() || !crate::pixel_aligned(clip, frame.scale) {
            let mut viewport =
                clip_with_mask.unwrap_or_else(|| CanvasViewportClip::rect(device_clip));
            viewport.scissor = viewport.scissor.intersect(device_clip);
            Some(viewport.translated([-physical.x, -physical.y]))
        } else {
            None
        };
        let area = retained_layers::logical_bounds(physical, frame.scale);
        let mut key = self.canvas_tile_key(
            node,
            layout,
            area,
            frame,
            node.children.iter().map(Node::snapshot_identity).collect(),
        );
        key.surface = true;
        key.viewport = viewport.clone();
        #[cfg(not(target_arch = "wasm32"))]
        self.collect_canvas_tiles();
        if let Some((image, strategy)) = self.cached_canvas_tile(&key) {
            self.paint_group(clip, 1.0, |renderer| {
                renderer.compose_canvas_tile(area, image);
                Ok(())
            })?;
            self.record_canvas_strategy(node, strategy);
            return Ok(true);
        }
        if node.boolean("__canvas-cooperative", false) {
            let Some(raster) = self.capture_layer(
                area,
                frame.scale,
                wgpu::TextureFormat::Rgba16Float,
                ImageFlags::NEAREST,
                |renderer| {
                    if let Some(viewport) = viewport {
                        renderer.paint_canvas_surface_viewport(
                            node, layout, path, frame, in_layout, viewport,
                        )
                    } else {
                        renderer.paint_canvas_effects(node, layout, path, frame, in_layout)
                    }
                },
            )?
            else {
                return Ok(false);
            };
            self.canvas_tiles.stats.rasterized += 1;
            self.retain_canvas_tile(
                key,
                raster.image,
                raster.bytes,
                CanvasRenderStrategy::Cooperative,
            );
            self.paint_group(clip, 1.0, |renderer| {
                renderer.compose_canvas_tile(area, raster.image);
                Ok(())
            })?;
            self.record_canvas_strategy(node, CanvasRenderStrategy::Cooperative);
            return Ok(true);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.queue_canvas_tile(key.clone(), area, layout, frame, || {
            PaintNode::subtree(node)
        }) {
            if let Some(image) = self.previous_canvas_tile(&key) {
                self.paint_group(clip, 1.0, |renderer| {
                    renderer.compose_canvas_tile(area, image);
                    Ok(())
                })?;
            }
            self.wait_for_canvas(node);
            self.record_canvas_strategy(node, CanvasRenderStrategy::Threaded);
            return Ok(true);
        }
        Ok(false)
    }

    fn compose_canvas_tile(&mut self, bounds: Rect, image: ImageId) {
        self.compose_canvas_crop(bounds, bounds, image);
    }

    fn compose_canvas_crop(&mut self, bounds: Rect, area: Rect, image: ImageId) {
        if let Some(tile) = self
            .canvas_tiles
            .cache
            .iter_mut()
            .find(|tile| tile.image == image)
        {
            tile.shown = true;
        }
        let mut path = Path::new();
        path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        let mut paint = Paint::image(image, area.x, area.y, area.width, area.height, 0.0, 1.0);
        paint.set_anti_alias(
            self.canvas.has_device_clip_paths()
                || self.canvas.device_clip_boxes().iter().any(Option::is_some),
        );
        self.canvas.fill_path(&path, &paint);
    }

    pub(crate) fn paint_canvas_tiles(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        tile_size: [f32; 2],
    ) -> Result<bool, String> {
        if self.using_capture_canvas()
            || !layout.world_transform().is_identity()
            || frame.damage.is_some()
            || !crate::pixel_aligned(layout.bounds, frame.scale)
            || !tile_size.iter().all(|&edge| {
                let physical = edge * frame.scale;
                physical.is_finite() && physical >= 1.0 && physical.fract() == 0.0
            })
        {
            return Ok(false);
        }
        let clip = layout.bounds.intersect(layout.clip);
        if clip.width <= 0.0 || clip.height <= 0.0 {
            return Ok(true);
        }
        if !crate::pixel_aligned(clip, frame.scale)
            || clip.width * clip.height * frame.scale * frame.scale * 8.0 > BYTE_LIMIT as f32
        {
            return Ok(false);
        }
        let [tile_width, tile_height] = tile_size;
        let [origin_x, origin_y] = [f64::from(layout.bounds.x), f64::from(layout.bounds.y)];
        let [clip_x, clip_y] = [f64::from(clip.x), f64::from(clip.y)];
        let first_x = ((clip_x - origin_x) / f64::from(tile_width)).floor() as i64;
        let first_y = ((clip_y - origin_y) / f64::from(tile_height)).floor() as i64;
        let last_x =
            ((clip_x + f64::from(clip.width) - origin_x) / f64::from(tile_width)).ceil() as i64;
        let last_y =
            ((clip_y + f64::from(clip.height) - origin_y) / f64::from(tile_height)).ceil() as i64;
        let columns = last_x.saturating_sub(first_x);
        let rows = last_y.saturating_sub(first_y);
        let tiles = columns.saturating_mul(rows);
        if !(1..=LIMIT as i64).contains(&tiles) {
            return Ok(false);
        }
        let mut painters = Vec::new();
        let viewport = self.canvas_viewport_clip().filter(|clip| clip.uses_mask());
        let mut composite = node.boolean("__canvas-layer", false) || viewport.is_some();
        for (index, child, item) in layout.children_in_paint_order(node) {
            if !item.visible {
                continue;
            }
            composite |= !child.children.is_empty()
                || super::canvas::has_effects(child)
                || !matches!(
                    child.kind,
                    ItemKind::Rectangle | ItemKind::Path | ItemKind::Image
                )
                || !item.local_transform().is_identity();
            let ink = canvas_tile_ink(child, item).unwrap_or_default();
            painters.push((index, child, item, ink.inset(-2.0 / frame.scale)));
        }
        // Blur can read beyond the output tile. Capture extra pixels and
        // composite just the tile's exact crop, including at the viewport edge.
        let scale = frame.scale;
        let padding = if composite {
            (canvas_shadow_reach(node, scale) * scale + 2.0).ceil()
        } else {
            0.0
        };
        let device_clip = canvas_pixel_bounds(clip, scale);
        let padded_width = (tile_width * scale + 2.0 * padding).min(device_clip.width);
        let padded_height = (tile_height * scale + 2.0 * padding).min(device_clip.height);
        if tiles as f32 * padded_width * padded_height * 8.0 > BYTE_LIMIT as f32 {
            return Ok(false);
        }
        let strategy = requested_strategy(node);
        #[cfg(not(target_arch = "wasm32"))]
        let threaded = strategy == CanvasRenderStrategy::Threaded && !self.canvas_tiles.synchronous;
        let mut effective = strategy;
        #[cfg(not(target_arch = "wasm32"))]
        self.collect_canvas_tiles();
        let mut draws = Vec::new();
        #[cfg(not(target_arch = "wasm32"))]
        let mut waiting = false;
        for y in first_y..last_y {
            for x in first_x..last_x {
                let bounds = Rect::new(
                    (origin_x + x as f64 * f64::from(tile_width)) as f32,
                    (origin_y + y as f64 * f64::from(tile_height)) as f32,
                    tile_width,
                    tile_height,
                )
                .intersect(clip);
                // Padding and cropping are measured in whole device pixels.
                // At fractional scales, rounding a padded logical rect again
                // can add a texel and squeeze the captured image at playback.
                let device_area = canvas_pixel_bounds(bounds, scale)
                    .inset(-padding)
                    .intersect(device_clip);
                let area = retained_layers::logical_bounds(device_area, scale);
                let selected: Vec<_> = painters
                    .iter()
                    .filter(|(_, _, _, ink)| {
                        let overlap = area.intersect(*ink);
                        overlap.width > 0.0 && overlap.height > 0.0
                    })
                    .collect();
                if selected.is_empty() {
                    continue;
                }
                let Some(nodes) = selected
                    .iter()
                    .map(|&&(_, child, _, _)| child.shared_identity())
                    .collect::<Option<Vec<_>>>()
                else {
                    return Ok(false);
                };
                let mut key = self.canvas_tile_key(node, layout, area, frame, nodes);
                key.surface = composite;
                let tile_viewport = viewport
                    .clone()
                    .map(|clip| clip.translated([-device_area.x, -device_area.y]));
                key.viewport = tile_viewport.clone();
                let mut producers = BTreeSet::new();
                for &&(_, child, _, _) in &selected {
                    canvas_texture_names(child, &mut producers);
                }
                key.textures = producers
                    .into_iter()
                    .map(|name| (name.to_owned(), self.scene3d.item_color_stamp(name)))
                    .collect();
                if let Some((image, cached_strategy)) = self.cached_canvas_tile(&key) {
                    if cached_strategy != strategy {
                        effective = CanvasRenderStrategy::Immediate;
                    }
                    draws.push((bounds, area, image));
                    continue;
                }
                #[cfg(not(target_arch = "wasm32"))]
                if threaded
                    && key.textures.is_empty()
                    && self.queue_canvas_tile(key.clone(), area, layout, frame, || {
                        let children = selected
                            .iter()
                            .map(|&&(_, child, _, _)| PaintNode::subtree(child))
                            .collect::<Option<Vec<_>>>()?;
                        PaintNode::freeze(node, children)
                    })
                {
                    if let Some(previous) = self.previous_canvas_tile(&key) {
                        draws.push((bounds, area, previous));
                    }
                    waiting = true;
                    continue;
                }
                let capture = self.capture_layer_pixels(
                    device_area,
                    scale,
                    wgpu::TextureFormat::Rgba16Float,
                    ImageFlags::NEAREST,
                    |renderer| {
                        if let Some(viewport) = tile_viewport {
                            return renderer.paint_canvas_surface_viewport(
                                node, layout, path, frame, false, viewport,
                            );
                        }
                        if composite {
                            return renderer.paint_canvas_effects(node, layout, path, frame, false);
                        }
                        for &&(index, child, item, _) in &selected {
                            path.push(index);
                            let result = renderer.paint(child, item, path, frame, false);
                            path.pop();
                            result?;
                        }
                        Ok(())
                    },
                )?;
                let Some(raster) = capture else {
                    return Ok(false);
                };
                let captured = if strategy == CanvasRenderStrategy::Cooperative {
                    strategy
                } else {
                    effective = CanvasRenderStrategy::Immediate;
                    CanvasRenderStrategy::Immediate
                };
                self.canvas_tiles.stats.rasterized += 1;
                draws.push((bounds, area, raster.image));
                self.retain_canvas_tile(key, raster.image, raster.bytes, captured);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if waiting {
            self.wait_for_canvas(node);
        }
        // Cache insertion can evict tiles selected earlier in this frame. In
        // that case the caller draws the uncached scene for this frame.
        if draws.iter().any(|(_, _, image)| {
            !self
                .canvas_tiles
                .cache
                .iter()
                .any(|tile| tile.image == *image)
        }) {
            return Ok(false);
        }
        for (bounds, area, image) in draws {
            self.compose_canvas_crop(bounds, area, image);
        }
        self.record_canvas_strategy(node, effective);
        Ok(true)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn queue_canvas_tile(
        &mut self,
        key: TileKey,
        area: Rect,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        freeze: impl FnOnce() -> Option<PaintNode>,
    ) -> bool {
        if self.canvas_tiles.failed.contains(&key) {
            return false;
        }
        if self
            .canvas_tiles
            .pending
            .iter()
            .any(|(_, pending, _)| *pending == key)
        {
            return true;
        }
        let bytes = (area.width * frame.scale).round() as u64
            * (area.height * frame.scale).round() as u64
            * 8;
        let limit = self.device.limits().max_texture_dimension_2d as f32;
        if bytes == 0
            || bytes > BYTE_LIMIT
            || area.width * frame.scale > limit
            || area.height * frame.scale > limit
        {
            return false;
        }
        if self.canvas_tiles.pending.len() >= BACKGROUND_DEPTH
            || self
                .canvas_tiles
                .pending
                .iter()
                .map(|(_, _, bytes)| *bytes)
                .sum::<u64>()
                + bytes
                > BYTE_LIMIT
        {
            return true;
        }
        let Some(content) = freeze() else {
            return false;
        };
        if self.canvas_tiles.worker.is_none() {
            self.canvas_tiles.worker = Worker::start(
                RenderDevice {
                    instance: self.instance.clone(),
                    adapter: self.adapter.clone(),
                    device: self.device.clone(),
                    queue: self.queue.clone(),
                    compute: self.compute.clone(),
                    #[cfg(not(target_arch = "wasm32"))]
                    programs: self.programs.clone(),
                    system_fonts: self.system_fonts.clone(),
                },
                BACKGROUND_DEPTH,
            );
        }
        let Some(worker) = &self.canvas_tiles.worker else {
            return false;
        };
        self.canvas_tiles.next_id = self.canvas_tiles.next_id.wrapping_add(1);
        let id = self.canvas_tiles.next_id;
        let work = Work {
            id,
            content,
            area,
            viewport: key.viewport.clone(),
            origin: [layout.bounds.x, layout.bounds.y],
            scale: frame.scale,
            direction: layout.layout_direction_override(),
            theme: frame.theme,
            fonts: self.text.canvas_fonts(),
        };
        match worker.submit.try_send(work) {
            Ok(()) => {
                self.canvas_tiles.pending.push((id, key, bytes));
                true
            }
            Err(mpsc::TrySendError::Full(_)) => true,
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.canvas_tiles.disconnect();
                self.canvas_tiles.fail(key);
                false
            }
        }
    }
}

fn canvas_pixel_bounds(bounds: Rect, scale: f32) -> Rect {
    let pixel = bounds.scaled(scale);
    Rect::new(
        pixel.x.round(),
        pixel.y.round(),
        pixel.width.round(),
        pixel.height.round(),
    )
}

fn requested_strategy(node: &Node) -> CanvasRenderStrategy {
    if node.boolean("__canvas-threaded", false) {
        CanvasRenderStrategy::Threaded
    } else if node.boolean("__canvas-cooperative", false) {
        CanvasRenderStrategy::Cooperative
    } else {
        CanvasRenderStrategy::Immediate
    }
}

fn canvas_tile_ink(node: &Node, layout: &LayoutNode) -> Option<Rect> {
    if !layout.visible || node.opacity() == 0.0 {
        return None;
    }
    if node.boolean("__canvas-text", false) {
        return Some(layout.window_bounds(layout.clip));
    }
    if node.int("__canvas-blend").is_some() || node.color("__canvas-shadow-color").is_some() {
        // Porter-Duff operators can change destination pixels under a
        // transparent part of their source. Include their full layer.
        return Some(layout.window_bounds(layout.bounds));
    }
    if !node.children.is_empty() {
        return layout
            .children_in_paint_order(node)
            .filter_map(|(_, child, item)| canvas_tile_ink(child, item))
            .reduce(super::shadow::union);
    }
    let own = super::vector::canvas_path_extent(node, layout.bounds)
        .or_else(|| super::canvas::canvas_image_bounds(node, layout.bounds))
        .unwrap_or(layout.bounds);
    Some(layout.window_bounds(own))
}

pub(super) fn canvas_texture_names<'a>(node: &'a Node, output: &mut BTreeSet<&'a str>) {
    if !node.contains_scene_feature(xrack_runtime::SceneFeature::SceneImageTexture) {
        return;
    }
    output.extend(node.sampled_texture_inputs());
    for child in &node.children {
        canvas_texture_names(child, output);
    }
}

fn canvas_shadow_reach(node: &Node, scale: f32) -> f32 {
    let child = node
        .children
        .iter()
        .map(|child| canvas_shadow_reach(child, scale))
        .fold(0.0, f32::max);
    if node.color("__canvas-shadow-color").is_none() {
        return child;
    }
    let x = node.length("__canvas-shadow-x").unwrap_or_default().abs();
    let y = node.length("__canvas-shadow-y").unwrap_or_default().abs();
    let blur = node
        .length("__canvas-shadow-padding")
        .unwrap_or_default()
        .max(0.0);
    child + (x.max(y) + 3.0 * blur) / scale.min(1.0)
}
