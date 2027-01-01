//! A layer owns a window of 16-by-16 chunks in map coordinates. A camera
//! move changes placement and clipping, never the cell's atlas identity.
//! Emit across chunk boundaries in the original row-major paint order.
use super::{Colorize, Key, RasterKey};
use crate::Renderer;
use std::collections::{HashMap, VecDeque};
use xrack_layout::{ImageAtlas, ImageRegion, LayoutNode, Rect};
use xrack_painter::Quad;
use xrack_runtime::{ImagePixels, Node, TileEdits, TileGrid, tile_map_cell_size};

const SIDE: usize = 16;
const MAX_CHUNKS: usize = 65536 / (SIDE * SIDE);
const MAX_BATCH_TILES: usize = 4096;
const MAX_LAYERS: usize = 16;
const STREAMS: [&str; 2] = ["tiles", "tile-transforms"];

#[derive(Default)]
pub(super) struct Cache {
    layers: VecDeque<Layer>,
    chunks: usize,
}
impl Cache {
    pub(super) fn begin_frame(&mut self, frame: u64) {
        self.layers.retain(|layer| layer.frame == frame);
        self.chunks = self.layers.iter().map(|layer| layer.chunks.len()).sum();
    }
    fn get(&mut self, input: &Input) -> Option<Layer> {
        let index = self.layers.iter().position(|layer| layer.input == *input)?;
        let layer = self.layers.remove(index)?;
        self.chunks -= layer.chunks.len();
        Some(layer)
    }
    fn put(&mut self, layer: Layer) {
        while self.layers.len() >= MAX_LAYERS || self.chunks + layer.chunks.len() > MAX_CHUNKS {
            let Some(old) = self.layers.pop_front() else {
                return;
            };
            self.chunks -= old.chunks.len();
        }
        self.chunks += layer.chunks.len();
        self.layers.push_back(layer);
    }
}
#[derive(PartialEq)]
enum Source {
    Model(u64),
    Literal(xrack_runtime::SharedNodeIdentity),
    Absent,
}
impl Source {
    fn for_node(node: &Node, name: &str) -> Self {
        match node.properties.get(name) {
            Some(xrack_runtime::PropertyRef::IntModel(m)) => Self::Model(m.edit_stamp().0),
            Some(xrack_runtime::PropertyRef::IntList(_)) => Self::Literal(node.snapshot_identity()),
            _ => Self::Absent,
        }
    }
}

#[derive(PartialEq)]
struct Input {
    streams: [Source; 2],
    key: Key,
    atlas: ImageAtlas,
    cell: [f64; 2],
    grid: [usize; 2],
}
struct Layer {
    frame: u64,
    input: Input,
    observers: [Option<TileEdits>; 2],
    chunks: HashMap<[usize; 2], Box<[Cell; SIDE * SIDE]>>,
}

fn address(x: usize, y: usize) -> ([usize; 2], usize) {
    ([x / SIDE, y / SIDE], y % SIDE * SIDE + x % SIDE)
}
impl Layer {
    fn new(node: &Node, input: Input, frame: u64) -> Self {
        Self {
            frame,
            input,
            observers: STREAMS.map(|name| match node.properties.get(name) {
                Some(xrack_runtime::PropertyRef::IntModel(m)) => Some(TileEdits::watch(m)),
                _ => None,
            }),
            chunks: HashMap::new(),
        }
    }
    fn refresh(
        &mut self,
        node: &Node,
        columns: &std::ops::Range<usize>,
        rows: &std::ops::Range<usize>,
    ) -> Option<u64> {
        let mut changes = Vec::new();
        for (name, observer) in STREAMS.into_iter().zip(&mut self.observers) {
            match (node.properties.get(name), observer) {
                (Some(xrack_runtime::PropertyRef::IntModel(m)), Some(watch)) => {
                    if !watch.drain(m, &mut changes) {
                        return None;
                    }
                }
                (Some(xrack_runtime::PropertyRef::IntModel(_)), _) | (_, Some(_)) => return None,
                _ => {}
            }
        }
        changes.sort_unstable();
        changes.dedup();
        let mut patched = 0;
        for i in changes {
            let (x, y) = (i % self.input.grid[0], i / self.input.grid[0]);
            let (id, slot) = address(x, y);
            if let Some(chunk) = self.chunks.get_mut(&id) {
                chunk[slot] = Cell::Unknown;
            }
            patched += u64::from(columns.contains(&x) && rows.contains(&y));
        }
        // Stop retaining distant chunks. Keep partially covered edge chunks,
        // including edits to cells just outside the current clip.
        self.chunks.retain(|&[cx, cy], _| {
            (columns.start / SIDE..columns.end.div_ceil(SIDE)).contains(&cx)
                && (rows.start / SIDE..rows.end.div_ceil(SIDE)).contains(&cy)
        });
        Some(patched)
    }
    fn cell(&mut self, column: usize, row: usize) -> Option<&mut Cell> {
        let (id, i) = address(column, row);
        let full = self.chunks.len() >= MAX_CHUNKS;
        let chunk = match self.chunks.entry(id) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(_) if full => return None,
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(Box::new([Cell::Unknown; SIDE * SIDE]))
            }
        };
        Some(&mut chunk[i])
    }
}

#[derive(Clone, Copy, Default)]
enum Cell {
    #[default]
    Unknown,
    Hole,
    Tile {
        region: ImageRegion,
        transform: i64,
        placed: Option<([f32; 2], Quad)>,
    },
}

impl Cell {
    fn decode(
        grid: &TileGrid<'_>,
        transforms: Option<&TileGrid<'_>>,
        atlas: &ImageAtlas,
        at: [usize; 2],
    ) -> Self {
        let Some(region) = grid.tile(at).and_then(|tile| atlas.frame(tile)) else {
            return Self::Hole;
        };
        let transform = transforms
            .and_then(|g| g.tile(at))
            .filter(|v| *v <= 7)
            .unwrap_or(0);
        Self::Tile {
            region,
            transform,
            placed: None,
        }
    }
    fn project(&mut self, cell: Rect, clip: Rect, size: [u32; 2]) -> Option<(Quad, bool, bool)> {
        let Self::Tile {
            region,
            transform,
            placed,
        } = self
        else {
            return None;
        };
        let transform = *transform;
        let visible = cell.intersect(clip);
        if visible.width <= 0. || visible.height <= 0. {
            return None;
        }
        if let Some((origin, q)) = placed
            && *origin == [cell.x, cell.y]
            && q.x0 == visible.x
            && q.y0 == visible.y
            && q.x1 == visible.x + visible.width
            && q.y1 == visible.y + visible.height
        {
            return Some((*q, transform & 4 != 0, true));
        }
        let right = visible.x + visible.width;
        let bottom = visible.y + visible.height;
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
        let quad = Quad {
            x0: visible.x,
            y0: visible.y,
            x1: right,
            y1: bottom,
            s0,
            t0,
            s1,
            t1,
        };
        *placed = Some(([cell.x, cell.y], quad));
        Some((quad, transpose, false))
    }
}
#[derive(Default)]
struct Page {
    quads: Vec<Quad>,
    swapped: Vec<bool>,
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

        let mut layer = if cells >= 64 {
            let input = Input {
                streams: STREAMS.map(|name| Source::for_node(node, name)),
                key,
                atlas,
                cell: [w, h],
                grid: grid.size(),
            };
            let frame = self.images.image_frame;
            let cached = self.images.tiles.get(&input).and_then(|mut layer| {
                let edits = layer.refresh(node, &columns, &rows)?;
                self.display_batch_stats.patched_tile_cells += edits;
                layer.frame = frame;
                Some(layer)
            });
            Some(cached.unwrap_or_else(|| Layer::new(node, input, frame)))
        } else {
            None
        };
        let mut page = Page::default();
        for row in rows {
            for column in columns.clone() {
                let mut uncached = Cell::Unknown;
                let entry = layer
                    .as_mut()
                    .and_then(|l| l.cell(column, row))
                    .unwrap_or(&mut uncached);
                if matches!(entry, Cell::Unknown) {
                    *entry = Cell::decode(&grid, transforms.as_ref(), &atlas, [column, row]);
                } else {
                    self.display_batch_stats.reused_tile_sources += 1;
                }
                let cell = Rect::new(
                    (left + column as f64 * w) as f32,
                    (top + row as f64 * h) as f32,
                    w as f32,
                    h as f32,
                );
                if let Some((quad, transpose, reused)) = entry.project(cell, clip, size) {
                    self.display_batch_stats.reused_tile_quads += u64::from(reused);
                    page.quads.push(quad);
                    if transforms.is_some() {
                        page.swapped.push(transpose);
                    }
                    if page.quads.len() == MAX_BATCH_TILES {
                        draw(self, &page)?;
                        page.quads.clear();
                        page.swapped.clear();
                    }
                }
            }
        }
        draw(self, &page)?;
        if let Some(layer) = layer {
            self.images.tiles.put(layer);
        }
        Ok(())
    }
}
