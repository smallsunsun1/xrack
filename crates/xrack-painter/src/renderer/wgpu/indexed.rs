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

#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct IndexedMesh {
    geometry: FrozenMesh,
    bounds: Bounds,
}

impl IndexedMesh {
    pub fn new(
        vertices: impl ExactSizeIterator<Item = ([f32; 2], [f32; 2], Color)>,
        indices: &[u32],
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
        Some(Self { geometry, bounds })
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
        mut start: Color,
        mut end: Color,
        image: Option<ImageId>,
    ) {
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
            params.outer_col = end.premultiplied().to_array();
        }
        command.batch = Some(Arc::new(BatchRoot {
            key: mesh.geometry.indexed_key(),
            transform,
            frozen: Some(mesh.geometry.clone()),
        }));
        self.append_cmd(command);
    }
}
