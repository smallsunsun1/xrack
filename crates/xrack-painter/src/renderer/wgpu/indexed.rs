//! User-authored, indexed triangle lists. Geometry owns no image handle or
//! device state. Each draw supplies its current material, transform and clip.
use super::{FrozenMesh, WGPURenderer};
use crate::{
    Canvas, Color, ImageId, PaintFlavor, Transform2D,
    geometry::{Bounds, Position},
    paint::GlyphTexture,
    renderer::{BatchRoot, CommandType},
};
use std::sync::Arc;

/// A validated WGSL module. Only immutable source and identity cross threads.
#[derive(Clone, Debug)]
pub struct IndexedShader {
    pub(super) id: u64,
    pub(super) source: Arc<str>,
}
impl IndexedShader {
    /// Assemble the indexed color stages and validate them before recording.
    pub fn new(
        source: &str,
        validate: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<Self, String> {
        const MODULE: &str = concat!(
            include_str!("shader.wgsl"),
            "\n",
            include_str!("filters.wgsl")
        );
        let (pre, body) = MODULE
            .split_once("// XR_MESH_HOOKS_BEGIN")
            .ok_or("missing mesh hook start")?;
        let (_, post) = body
            .split_once("// XR_MESH_HOOKS_END")
            .ok_or("missing mesh hook end")?;
        let wgsl = format!("{pre}\n{source}\n{post}");
        validate(&wgsl)?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Ok(Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            source: wgsl.into(),
        })
    }
}

#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct IndexedMesh {
    family: Option<u64>,
    geometry: FrozenMesh,
    bounds: Bounds,
}

impl IndexedMesh {
    pub fn with_family(mut self, id: u64) -> Self {
        self.family = Some(id);
        self
    }

    pub fn new(
        vertices: impl ExactSizeIterator<Item = ([f32; 2], [f32; 2], Color)>,
        indices: std::sync::Arc<Vec<u32>>,
    ) -> Option<Self> {
        let mut bounds = Bounds::from_points([]);
        let geometry = FrozenMesh::indexed(
            vertices.inspect(|&([x, y], _, _)| {
                bounds.minx = bounds.minx.min(x);
                bounds.miny = bounds.miny.min(y);
                bounds.maxx = bounds.maxx.max(x);
                bounds.maxy = bounds.maxy.max(y);
            }),
            indices,
        )?;
        Some(Self {
            geometry,
            bounds,
            family: None,
        })
    }

    /// Reuse validated, packed values outside the caller's changed ranges.
    /// The frame encoder independently verifies the resident predecessor.
    #[doc(hidden)]
    pub fn patched(
        &self,
        vertex_count: usize,
        vertex_edits: &[std::ops::Range<usize>],
        indices: std::sync::Arc<Vec<u32>>,
        index_edits: &[std::ops::Range<usize>],
        vertex: impl FnMut(usize) -> ([f32; 2], [f32; 2], Color),
    ) -> Option<Self> {
        let (geometry, bounds) = self.geometry.patch_indexed(
            self.bounds,
            vertex_count,
            vertex_edits,
            indices,
            index_edits,
            vertex,
        )?;
        Some(Self {
            geometry,
            bounds,
            family: self.family,
        })
    }

    fn reach(&self, transform: Transform2D) -> Bounds {
        let Bounds {
            minx,
            miny,
            maxx,
            maxy,
        } = self.bounds;
        Bounds::from_points(
            [(minx, miny), (minx, maxy), (maxx, miny), (maxx, maxy)]
                .into_iter()
                .map(|(x, y)| transform.transform_point(x, y)),
        )
    }
}

impl Canvas<WGPURenderer> {
    /// Without a texture, interpolate the endpoints along U. Equal endpoints
    /// give a uniform tint. Textured draws multiply the texel by the first tint.
    #[doc(hidden)]
    pub fn draw_indexed_mesh(
        &mut self,
        mesh: &IndexedMesh,
        index_count: usize,
        shader: Option<(IndexedShader, [f32; 4])>,
        mut start: Color,
        mut end: Color,
        image: Option<ImageId>,
    ) {
        if index_count == 0
            || !index_count.is_multiple_of(3)
            || index_count > mesh.geometry.index_count()
        {
            return;
        }
        if self.commands_suppressed() {
            return;
        }
        let transform = self.transform();
        let [a, b, c, d, _, _] = transform.0;
        if !transform.0.into_iter().all(f32::is_finite) || a * d == b * c {
            return;
        }
        self.reconcile_current_clip_plane();
        let clip = self.draw_clip(|| mesh.reach(transform), None);
        let alpha = self.state().alpha;
        start.a *= alpha;
        end.a *= alpha;
        let flavor = if let Some(id) = image {
            if self.images.info(id).is_none() {
                return;
            }
            PaintFlavor::Image {
                id,
                center: Position { x: 0., y: 0. },
                width: 1.,
                height: 1.,
                angle: 0.,
                tint: start,
                transfer: None,
            }
        } else {
            PaintFlavor::Color(start)
        };
        let mut command =
            self.triangle_command(&Transform2D::identity(), &flavor, GlyphTexture::None, &clip);
        if let CommandType::Triangles { params } = &mut command.cmd_type {
            params.indexed_mesh = true;
            if let Some((_, data)) = &shader {
                params.paint_mat[..4].copy_from_slice(data);
            }
            params.outer_col = end.premultiplied().to_array();
        }
        command.triangles_verts = Some((0, index_count));
        command.batch = Some(Arc::new(BatchRoot {
            key: mesh
                .family
                .map_or_else(|| mesh.geometry.indexed_key(), |id| (id << 1) | 1),
            transform,
            frozen: Some(mesh.geometry.with_shader(shader.map(|pair| pair.0))),
        }));
        self.append_cmd(command);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patched_bounds_match_full_repacking_after_expansion_and_contraction() {
        let mut points = [[4., 3.], [6., 4.], [5., 8.], [8., 7.]];
        let indices = std::sync::Arc::new(vec![0, 1, 2, 2, 1, 3]);
        let vertex = |pos| (pos, [0.; 2], Color::rgba(1, 2, 3, 255));
        let mut mesh = IndexedMesh::new(points.into_iter().map(vertex), indices.clone()).unwrap();
        for (index, next) in [
            (0, [0., 0.]),
            (2, [9., 12.]),
            (2, [4., 5.]),
            (3, [7., 1.]),
            (1, [6., 6.]),
            (0, [3., 5.]),
        ] {
            points[index] = next;
            mesh = mesh
                .patched(
                    points.len(),
                    std::slice::from_ref(&(index..index + 1)),
                    indices.clone(),
                    &[],
                    |i| vertex(points[i]),
                )
                .unwrap();
            let fresh = IndexedMesh::new(points.into_iter().map(vertex), indices.clone()).unwrap();
            assert_eq!(mesh.bounds, fresh.bounds);
        }
    }
}
