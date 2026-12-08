use super::{Colorize, Key, RasterKey};
use crate::Renderer;
use xrack_layout::{ImageAtlas, LayoutNode, Rect};
use xrack_painter::Quad;
use xrack_runtime::{ImagePixels, Node, TileGrid, tile_map_cell_size};

// Bound temporary quad and vertex buffers even when the viewport displays a large map.
const MAX_BATCH_TILES: usize = 4096;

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
        let mut texture = None;
        let mut batch = Vec::new();
        let mut swapped = Vec::new();
        for row in rows {
            for column in columns.clone() {
                let Some(region) = grid.tile([column, row]).and_then(|tile| atlas.frame(tile))
                else {
                    continue;
                };
                let cell = Rect::new(
                    (left + column as f64 * w) as f32,
                    (top + row as f64 * h) as f32,
                    w as f32,
                    h as f32,
                );
                let visible = cell.intersect(clip);
                if visible.width <= 0.0 || visible.height <= 0.0 {
                    continue;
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
                batch.push(Quad {
                    x0: visible.x,
                    y0: visible.y,
                    x1: right,
                    y1: bottom,
                    s0,
                    t0,
                    s1,
                    t1,
                });
                if transforms.is_some() {
                    swapped.push(transpose);
                }
                if texture.is_none() {
                    texture = Some(self.images.texture(
                        &mut self.canvas,
                        key,
                        bytes,
                        &mut None,
                        size,
                        Colorize::Original,
                    )?);
                }
                if batch.len() == MAX_BATCH_TILES
                    && let Some(texture) = texture
                {
                    self.draw_image_batch_with_uv_axes(texture, &batch, &swapped);
                    batch.clear();
                    swapped.clear();
                }
            }
        }
        if !batch.is_empty()
            && let Some(texture) = texture
        {
            self.draw_image_batch_with_uv_axes(texture, &batch, &swapped);
        }
        Ok(())
    }
}
