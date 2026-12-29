use super::{Colorize, Key, RasterKey};
use crate::Renderer;
use xrack_layout::{ImageAtlas, LayoutNode, Rect};
use xrack_painter::Quad;
use xrack_runtime::{ImagePixels, Node, TileEdits, TileGrid, Value, tile_map_cell_size};

// Bound temporary quad and vertex buffers even when the viewport displays a large map.
const MAX_BATCH_TILES: usize = 4096;

// Retain a bounded working set across independent tile layers. Each page
// follows the original paint order and owns at most one GPU draw batch.
const MAX_CACHED_CELLS: usize = 65536;
const MAX_LAYERS: usize = 16;
const STREAMS: [&str; 2] = ["tiles", "tile-transforms"];

#[derive(Default)]
pub(super) struct Cache {
    layers: std::collections::VecDeque<Batch>,
    cells: usize,
}

impl Cache {
    pub(super) fn begin_frame(&mut self, frame: u64) {
        self.layers.retain(|b| b.frame == frame);
        self.cells = self.layers.iter().map(|b| b.input.cells).sum();
    }
    fn get(&mut self, input: &Input) -> Option<Batch> {
        let i = self.layers.iter().position(|b| b.input == *input)?;
        let layer = self.layers.remove(i)?;
        self.cells -= layer.input.cells;
        Some(layer)
    }
    fn put(&mut self, batch: Batch) {
        while self.layers.len() >= MAX_LAYERS || self.cells + batch.input.cells > MAX_CACHED_CELLS {
            let Some(old) = self.layers.pop_front() else {
                return;
            };
            self.cells -= old.input.cells;
        }
        self.cells += batch.input.cells;
        self.layers.push_back(batch);
    }
}

struct Batch {
    frame: u64,
    input: Input,
    observers: [Option<TileEdits>; 2],
    pages: Vec<Page>,
}

#[derive(PartialEq)]
struct Input {
    node: xrack_runtime::SharedNodeIdentity,
    key: Key,
    bounds: Rect,
    clip: Rect,
    cells: usize,
}

impl Batch {
    fn new(node: &Node, input: Input, frame: u64) -> Self {
        let observers = STREAMS.map(|name| match node.properties.get(name) {
            Some(Value::IntModel(model)) => Some(TileEdits::watch(model)),
            _ => None,
        });
        Self {
            frame,
            input,
            observers,
            pages: Vec::new(),
        }
    }
    fn changes(&mut self, node: &Node) -> Option<Vec<usize>> {
        let mut edits = Vec::new();
        for (name, observer) in STREAMS.into_iter().zip(&mut self.observers) {
            match (node.properties.get(name), observer) {
                (Some(Value::IntModel(model)), Some(observer)) => {
                    if !observer.drain(model, &mut edits) {
                        return None;
                    }
                }
                (Some(Value::IntModel(_)), _) | (_, Some(_)) => return None,
                _ => {}
            }
        }
        edits.sort_unstable();
        edits.dedup();
        Some(edits)
    }
}

#[derive(Default)]
struct Page {
    // Holes cost no vertices. A removal or insertion touches at most this
    // page and cannot relocate an unrelated layer or a later page.
    indices: Vec<u16>,
    quads: Vec<Quad>,
    swapped: Vec<bool>,
}
impl Page {
    fn patch(&mut self, slot: u16, replacement: Option<(Quad, bool)>, transforms: bool) {
        match (self.indices.binary_search(&slot), replacement) {
            (Ok(i), Some((quad, swap))) => {
                self.quads[i] = quad;
                if transforms {
                    self.swapped[i] = swap;
                }
            }
            (Err(i), Some((quad, swap))) => {
                self.indices.insert(i, slot);
                self.quads.insert(i, quad);
                if transforms {
                    self.swapped.insert(i, swap);
                }
            }
            (Ok(i), None) => {
                self.indices.remove(i);
                self.quads.remove(i);
                if transforms {
                    self.swapped.remove(i);
                }
            }
            (Err(_), None) => {}
        }
    }
}

impl Renderer {
    pub(crate) fn paint_tile_map(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
    ) -> Result<(), String> {
        let (Some(grid), Some([w, h]), Some(image)) = (
            TileGrid::for_node(node),
            tile_map_cell_size(node),
            node.image_asset("source"),
        ) else {
            return Ok(());
        };
        let image = image.frame(0);
        let Some(ImagePixels {
            identity,
            format,
            bytes,
            size,
            ..
        }) = image.pixels()
        else {
            return Ok(());
        };
        if size
            .iter()
            .any(|&side| side == 0 || side > xrack_assets::MAX_IMAGE_DIMENSION)
        {
            return Ok(());
        }
        let Some(atlas) = ImageAtlas::for_node(node, size) else {
            return Ok(());
        };
        let transforms = TileGrid::for_node_property(node, "tile-transforms");
        let bounds = layout.bounds;
        let clip = bounds.intersect(layout.clip);
        let [left, top] = [f64::from(bounds.x), f64::from(bounds.y)];
        let columns = grid.span(
            0,
            f64::from(clip.x) - left,
            f64::from(clip.x) + f64::from(clip.width) - left,
            w,
        );
        let rows = grid.span(
            1,
            f64::from(clip.y) - top,
            f64::from(clip.y) + f64::from(clip.height) - top,
            h,
        );
        let key = Key {
            raster: RasterKey {
                identity,
                len: bytes.len(),
                format,
                size,
                svg_region: None,
            },
            region: None,
            repeat: [false; 2],
            nearest: true,
            premultiply_alpha: false,
            alpha_mask: false,
            keep_recent: image.keeps_recent_texture(),
        };
        let cells = rows.len().saturating_mul(columns.len());
        if cells == 0 {
            return Ok(());
        }
        let quad_at = |row: usize, column: usize| -> Option<(Quad, bool)> {
            let region = grid
                .tile([column, row])
                .and_then(|tile| atlas.frame(tile))?;
            let cell = Rect::new(
                (left + column as f64 * w) as f32,
                (top + row as f64 * h) as f32,
                w as f32,
                h as f32,
            );
            let visible = cell.intersect(clip);
            if visible.width <= 0.0 || visible.height <= 0.0 {
                return None;
            }
            let right = visible.x + visible.width;
            let bottom = visible.y + visible.height;
            let transform = transforms
                .as_ref()
                .and_then(|grid| grid.tile([column, row]))
                .filter(|value| *value <= 7)
                .unwrap_or(0);
            let transpose = transform & 4 != 0;
            let x = [visible.x, right].map(|x| (x - cell.x) / cell.width);
            let y = [visible.y, bottom].map(|y| (y - cell.y) / cell.height);
            // Normalize against the entire cell so clipping never stretches a tile.
            let [u, v] = if transpose { [y, x] } else { [x, y] };
            let atlas_axis = |range: [f32; 2], flip, origin, length, total| {
                range.map(|t| {
                    let sample = if flip { 1.0 - t } else { t };
                    (origin as f32 + length as f32 * sample) / total as f32
                })
            };
            let [s0, s1] = atlas_axis(u, transform & 1 != 0, region.x, region.width, size[0]);
            let [t0, t1] = atlas_axis(v, transform & 2 != 0, region.y, region.height, size[1]);
            Some((
                Quad {
                    x0: visible.x,
                    y0: visible.y,
                    x1: right,
                    y1: bottom,
                    s0,
                    t0,
                    s1,
                    t1,
                },
                transpose,
            ))
        };
        let mut texture = None;
        let mut draw = |renderer: &mut Renderer, page: &Page| -> Result<(), String> {
            if page.quads.is_empty() {
                return Ok(());
            }
            let id = if let Some(id) = texture {
                id
            } else {
                let id = renderer.images.texture(
                    &mut renderer.canvas,
                    key,
                    bytes,
                    &mut None,
                    size,
                    Colorize::Original,
                )?;
                texture = Some(id);
                id
            };
            renderer.draw_image_batch_with_uv_axes(id, &page.quads, &page.swapped);
            Ok(())
        };
        let mut fresh = None;
        if (64..=MAX_CACHED_CELLS).contains(&cells) {
            let input = Input {
                node: node.snapshot_identity(),
                key,
                bounds,
                clip,
                cells,
            };
            if let Some(mut batch) = self.images.tiles.get(&input)
                && let Some(changes) = batch.changes(node)
            {
                let stride = grid.size()[0];
                let mut updated = 0u64;
                for index in changes {
                    let (row, column) = (index / stride, index % stride);
                    if rows.contains(&row) && columns.contains(&column) {
                        let local = (row - rows.start) * columns.len() + column - columns.start;
                        let page = &mut batch.pages[local / MAX_BATCH_TILES];
                        let replacement = quad_at(row, column);
                        updated += u64::from(replacement.is_some());
                        page.patch(
                            (local % MAX_BATCH_TILES) as u16,
                            replacement,
                            transforms.is_some(),
                        );
                        self.display_batch_stats.patched_tile_cells += 1;
                    }
                }
                let mut total = 0;
                for page in &batch.pages {
                    draw(self, page)?;
                    total += page.quads.len() as u64;
                }
                self.display_batch_stats.reused_tile_quads += total.saturating_sub(updated);
                batch.frame = self.images.image_frame;
                self.images.tiles.put(batch);
                return Ok(());
            }
            fresh = Some(Batch::new(node, input, self.images.image_frame));
        }
        let mut page = Page::default();
        for (slot, (row, column)) in rows
            .flat_map(|row| columns.clone().map(move |column| (row, column)))
            .enumerate()
        {
            let local = slot % MAX_BATCH_TILES;
            if let Some((quad, swap)) = quad_at(row, column) {
                page.quads.push(quad);
                if fresh.is_some() {
                    page.indices.push(local as u16);
                }
                if transforms.is_some() {
                    page.swapped.push(swap);
                }
            }
            if local + 1 == MAX_BATCH_TILES || slot + 1 == cells {
                draw(self, &page)?;
                if let Some(batch) = &mut fresh {
                    batch.pages.push(std::mem::take(&mut page));
                } else {
                    page.quads.clear();
                    page.swapped.clear();
                }
            }
        }
        if let Some(batch) = fresh {
            self.images.tiles.put(batch);
        }
        Ok(())
    }
}
