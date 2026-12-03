use super::{canvas_coverage, canvas_solid_alpha, composite};
use crate::{PaintFrame, Renderer, canvas_transform, retained_layers::device_bounds};
use xrack_layout::{LayoutNode, Rect};
use xrack_painter::{
    Canvas, Color, CompositeOperation, ImageFilter, ImageFlags, ImageId, LayerEffects, Paint, Path,
    PixelFormat, Transform2D,
    renderer::{RenderTarget, WGPURenderer},
};
use xrack_runtime::{ItemKind, Node};

type Surface = Canvas<WGPURenderer>;

struct Scratch {
    size: [u32; 2],
    images: [ImageId; 3],
}

pub(crate) struct CanvasCompositeTarget {
    image: ImageId,
    scratch: Option<Scratch>,
}

pub(super) fn needs_target(node: &Node) -> bool {
    let blend = node.int("__canvas-blend").unwrap_or_default();
    if !matches!(blend, 2 | 3 | 6 | 8 | 10) {
        return false;
    }
    let shadow = node.color("__canvas-shadow-color").is_some();
    let alpha = canvas_solid_alpha(node);
    match blend {
        10 => shadow && (alpha.is_none() || shadow_blur(node) > 0.0),
        6 => shadow || alpha.is_none(),
        _ => {
            let opacity = node.float("__canvas-paint-alpha").unwrap_or(1.0);
            shadow || !alpha.is_some_and(|alpha| alpha * opacity == 1.0)
        }
    }
}

fn shadow_blur(node: &Node) -> f32 {
    node.length("__canvas-shadow-blur")
        .unwrap_or_default()
        .max(0.0)
}

#[derive(Clone, Copy)]
struct Shadow {
    ink: Color,
    offset: [f32; 2],
    sigma: f32,
}

impl Shadow {
    fn for_node(node: &Node, transform: Transform2D) -> Option<Self> {
        let ink = crate::color(node.color("__canvas-shadow-color")?);
        let [x, y] = ["__canvas-shadow-x", "__canvas-shadow-y"]
            .map(|name| node.length(name).unwrap_or_default());
        let [a, b, c, d, _, _] = transform.0;
        let offset = [a * x + c * y, b * x + d * y];
        let sigma = (shadow_blur(node) * 0.5 * a.hypot(b).max(c.hypot(d))).min(512.0);
        (sigma > 0.0 || offset != [0.0, 0.0]).then_some(Self { ink, offset, sigma })
    }

    fn source_filter(self) -> ImageFilter {
        let Color { r, g, b, a } = self.ink;
        ImageFilter::ColorMatrix {
            matrix: [
                0.0, 0.0, 0.0, 0.0, r, 0.0, 0.0, 0.0, 0.0, g, 0.0, 0.0, 0.0, 0.0, b, 0.0, 0.0, 0.0,
                a, 0.0,
            ],
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CommandClip<'a> {
    pub(super) node: &'a Node,
    pub(super) bounds: Rect,
    pub(super) rectangle: Option<Rect>,
}

impl CommandClip<'_> {
    pub(super) fn paint(
        self,
        renderer: &mut Renderer,
        draw: impl FnOnce(&mut Renderer) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.rectangle.is_none() && self.node.strings("__canvas-clips").is_empty() {
            return draw(renderer);
        }
        let draw = |renderer: &mut Renderer| {
            if renderer.clip_canvas_paths(self.node, self.bounds)? {
                draw(renderer)?;
            }
            Ok(())
        };
        if let Some(rectangle) = self.rectangle {
            return renderer.paint_group(rectangle, 1.0, draw);
        }
        renderer.canvas.save();
        let result = draw(renderer);
        renderer.canvas.restore();
        result
    }
}

impl Renderer {
    pub(super) fn paint_canvas_composite_layer(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        // Inherit the painter's device-space layer bounds and let it restore the
        // parent target and clip. The drawing target itself must be a public
        // image so local blend commands can sample its unchanged backdrop.
        self.canvas
            .global_composite_operation(CompositeOperation::SourceOver);
        let outside = self.canvas.transform().0;
        // The public image replaces the layer's empty backing store.
        let (image, inside, size) = self.with_paint_layer(
            &LayerEffects::new().with_opacity(0.0),
            |renderer, captured| {
                if !captured {
                    return Err("Canvas composition exceeds the offscreen layer budget".into());
                }
                let inside = renderer.canvas.transform().0;
                let size = [renderer.canvas.width(), renderer.canvas.height()];
                let image = render_image(&mut renderer.canvas, size)?;
                renderer
                    .canvas
                    .set_render_target(RenderTarget::Image(image));
                clear(&mut renderer.canvas, size);
                let prior = renderer
                    .canvas_composite_target
                    .replace(CanvasCompositeTarget {
                        image,
                        scratch: None,
                    });
                let result = renderer.paint_canvas_element(node, layout, path, frame, in_layout);
                let target = std::mem::replace(&mut renderer.canvas_composite_target, prior);
                if let Some(scratch) = target.and_then(|target| target.scratch) {
                    for scratch in scratch.images {
                        renderer.canvas.delete_image(scratch);
                    }
                }
                if result.is_err() {
                    renderer.canvas.delete_image(image);
                }
                result.map(|()| (image, inside, size))
            },
        )?;
        let bounds = rect([outside[4] - inside[4], outside[5] - inside[5]], size);
        blit(&mut self.canvas, image, bounds, bounds);
        self.canvas.delete_image(image);
        Ok(())
    }

    pub(super) fn paint_canvas_local_composite(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        opacity: f32,
        blend: i64,
        clip_rectangle: Option<Rect>,
    ) -> Result<(), String> {
        let clip = CommandClip {
            node,
            bounds: layout.bounds,
            rectangle: clip_rectangle,
        };
        let geometry = canvas_coverage(node);
        let mut paint = |renderer: &mut Renderer, coverage, shadow| {
            let source = if coverage { &geometry } else { node };
            if shadow {
                renderer.paint_canvas_shadow_caster(source, layout, path, frame, in_layout)
            } else {
                renderer.paint_canvas_element(source, layout, path, frame, in_layout)
            }
        };
        let transform = canvas_transform(&self.canvas);
        let extent = ink_bounds(node, layout).map(|bounds| transform.map_rect(bounds));
        if let Some(shadow) = Shadow::for_node(node, self.canvas.transform())
            && opacity > 0.0
        {
            self.composite_canvas_ink(extent, opacity, blend, Some(shadow), clip, &mut paint)?;
        }
        self.composite_canvas_ink(extent, opacity, blend, None, clip, &mut paint)
    }

    fn composite_canvas_ink(
        &mut self,
        extent: Option<Rect>,
        opacity: f32,
        blend: i64,
        shadow: Option<Shadow>,
        clip: CommandClip<'_>,
        paint: &mut impl FnMut(&mut Renderer, bool, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        let parent = rect([0.0, 0.0], [self.canvas.width(), self.canvas.height()]);
        let offset = shadow.map_or([0.0, 0.0], |shadow| shadow.offset);
        let reach = shadow.map_or(0.0, |shadow| (shadow.sigma * 3.0).ceil());
        let extent = extent
            .map(|bounds| {
                Rect::new(
                    bounds.x + offset[0],
                    bounds.y + offset[1],
                    bounds.width,
                    bounds.height,
                )
            })
            .unwrap_or(parent)
            .inset(-(reach + 2.0));
        let visible = extent.intersect(parent);
        if visible.width <= 0.0 || visible.height <= 0.0 {
            return Ok(());
        }
        let visible = device_bounds(visible, 1.0);
        let limit = self.device.limits().max_texture_dimension_2d;
        // Leave room for tile pixels even when a very wide blur cannot
        // fit its full halo into the device's maximum texture size.
        let halo = (reach as u32).min(limit.saturating_sub(256) / 2);
        let tile_edge = limit - 2 * halo;
        let mut target = self
            .canvas_composite_target
            .take()
            .ok_or("Canvas blend is missing its drawing target")?;
        let result = (|| {
            for y in (0..visible.height as u32).step_by(tile_edge as usize) {
                for x in (0..visible.width as u32).step_by(tile_edge as usize) {
                    let tile = rect(
                        [visible.x + x as f32, visible.y + y as f32],
                        [
                            (visible.width as u32 - x).min(tile_edge),
                            (visible.height as u32 - y).min(tile_edge),
                        ],
                    );
                    // The halo includes alpha from adjacent tiles and from
                    // geometry just outside the viewport. Only write the
                    // non-overlapping tile to the destination.
                    let capture = device_bounds(tile.inset(-(halo as f32)).intersect(extent), 1.0);
                    let size = [capture.width as u32, capture.height as u32]
                        .map(|edge| edge.next_multiple_of(16).min(limit));
                    let area = rect([capture.x, capture.y], size);
                    self.composite_canvas_ink_on(
                        &mut target,
                        size,
                        parent,
                        tile,
                        area,
                        opacity,
                        blend,
                        shadow,
                        clip,
                        paint,
                    )?;
                }
            }
            Ok(())
        })();
        self.canvas_composite_target = Some(target);
        result
    }

    fn composite_canvas_ink_on(
        &mut self,
        target: &mut CanvasCompositeTarget,
        size: [u32; 2],
        parent: Rect,
        tile: Rect,
        area: Rect,
        opacity: f32,
        blend: i64,
        shadow: Option<Shadow>,
        clip: CommandClip<'_>,
        paint: &mut impl FnMut(&mut Renderer, bool, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        let [source, mask, spare] = target.scratch(&mut self.canvas, size)?;
        let local = rect([0.0, 0.0], size);
        let offset = shadow.map_or([0.0, 0.0], |shadow| shadow.offset);
        let mut clip_transform = self.canvas.transform();
        clip_transform.0[4] -= area.x;
        clip_transform.0[5] -= area.y;
        let parent_target = RenderTarget::Image(target.image);
        let blurred = shadow.is_some_and(|shadow| shadow.sigma > 0.0);

        let mut rasterize = |image, opacity, coverage| {
            self.canvas.save();
            self.canvas.set_render_target(RenderTarget::Image(image));
            clear(&mut self.canvas, size);
            self.canvas.reset_scissor();
            self.canvas.reset_transform();
            self.canvas.set_transform(&clip_transform);
            self.canvas.set_global_alpha(opacity);
            self.canvas
                .global_composite_operation(CompositeOperation::SourceOver);
            let mut draw = |renderer: &mut Renderer| {
                if offset != [0.0, 0.0] {
                    let mut ink_transform = clip_transform;
                    ink_transform.0[4] += offset[0];
                    ink_transform.0[5] += offset[1];
                    renderer.canvas.reset_transform();
                    renderer.canvas.set_transform(&ink_transform);
                }
                paint(renderer, coverage, shadow.is_some())
            };
            // Rasterize the primitive against its authored clip. Applying
            // that clip to the final image quad would lose shared-edge
            // coverage. A blurred shadow still needs its unclipped input.
            let result = self.with_canvas_text_offset([area.x, area.y], |renderer| {
                if blurred {
                    draw(renderer)
                } else {
                    clip.paint(renderer, draw)
                }
            });
            self.canvas.restore();
            self.canvas.set_render_target(parent_target);
            result
        };
        rasterize(source, opacity, false)?;
        let (mut source, coverage, contribution) = if let Some(shadow) = shadow {
            // The source alpha is the shadow's coverage. In particular,
            // transparent texels do not erase the backdrop as a shadow.
            let (coverage, contribution) = if shadow.sigma > 0.0 {
                self.canvas
                    .filter_image_chain(mask, &[ImageFilter::gaussian_blur(shadow.sigma)], source)
                    .map_err(|error| format!("cannot blur Canvas shadow: {error}"))?;
                (mask, source)
            } else {
                (source, mask)
            };
            self.canvas
                .filter_image_chain(spare, &[shadow.source_filter()], coverage)
                .map_err(|error| format!("cannot tint Canvas shadow: {error}"))?;
            (spare, coverage, contribution)
        } else {
            rasterize(mask, 1.0, true)?;
            (source, mask, spare)
        };

        if blend != 10 {
            // Evaluate the full Porter-Duff operation on a copy of the
            // original destination. The source's RGBA already includes C.
            // Adding this contribution to D * (1 - C) restores the uncovered
            // fraction. In particular neither source factor sees erased Ad.
            self.canvas.save();
            self.canvas.reset_scissor();
            self.canvas.set_global_alpha(1.0);
            self.canvas
                .with_render_target(RenderTarget::Image(contribution), |canvas| {
                    canvas.global_composite_operation(CompositeOperation::Copy);
                    blit(
                        canvas,
                        target.image,
                        local,
                        Rect::new(-area.x, -area.y, parent.width, parent.height),
                    );
                    canvas.global_composite_operation(composite(blend));
                    blit(canvas, source, local, local);
                });
            self.canvas.restore();
            source = contribution;
        }

        let draw = |renderer: &mut Renderer| {
            renderer.canvas.set_global_alpha(1.0);
            renderer
                .canvas
                .global_composite_operation(CompositeOperation::DestinationOut);
            blit(&mut renderer.canvas, coverage, tile, area);
            renderer
                .canvas
                .global_composite_operation(CompositeOperation::Lighter);
            blit(&mut renderer.canvas, source, tile, area);
            Ok(())
        };
        if blurred {
            clip.paint(self, draw)
        } else {
            draw(self)
        }
    }
}

impl CanvasCompositeTarget {
    fn scratch(&mut self, canvas: &mut Surface, size: [u32; 2]) -> Result<[ImageId; 3], String> {
        if let Some(scratch) = &self.scratch
            && scratch.size == size
        {
            return Ok(scratch.images);
        }
        let source = render_image(canvas, size)?;
        let coverage = render_image(canvas, size).inspect_err(|_| canvas.delete_image(source))?;
        let contribution = render_image(canvas, size).inspect_err(|_| {
            canvas.delete_image(source);
            canvas.delete_image(coverage);
        })?;
        let images = [source, coverage, contribution];
        if let Some(previous) = self.scratch.replace(Scratch { size, images }) {
            for image in previous.images {
                canvas.delete_image(image);
            }
        }
        Ok(images)
    }
}

pub(super) fn ink_bounds(node: &Node, layout: &LayoutNode) -> Option<Rect> {
    if let [child] = node.children.as_slice()
        && let Some(item) = layout.child_at(0)
    {
        return ink_bounds(child, item).map(|bounds| item.local_transform().map_rect(bounds));
    }
    // The layout supplies the Canvas coordinate system for text and paths.
    // The glyphs or path can be outside it, with a shadow still reaching it.
    if node.boolean("__canvas-text", false) || node.kind == ItemKind::Text {
        return None;
    }
    if node.boolean("__canvas-path", false) {
        return super::super::vector::canvas_path_extent(node, layout.bounds);
    }
    Some(super::canvas_image_bounds(node, layout.bounds).unwrap_or(layout.bounds))
}

fn render_image(canvas: &mut Surface, [width, height]: [u32; 2]) -> Result<ImageId, String> {
    canvas
        .create_image_empty(
            width as usize,
            height as usize,
            PixelFormat::Rgba8,
            ImageFlags::PREMULTIPLIED | ImageFlags::FLIP_Y | ImageFlags::NEAREST,
        )
        .map_err(|error| format!("cannot allocate Canvas blend image: {error}"))
}

fn clear(canvas: &mut Surface, [width, height]: [u32; 2]) {
    canvas.clear_rect(0, 0, width, height, Color::rgba(0, 0, 0, 0));
}

fn rect([x, y]: [f32; 2], [width, height]: [u32; 2]) -> Rect {
    Rect::new(x, y, width as f32, height as f32)
}

fn blit(canvas: &mut Surface, image: ImageId, bounds: Rect, placement: Rect) {
    canvas.save();
    canvas.reset_transform();
    let mut path = Path::new();
    path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
    canvas.fill_path(
        &path,
        &Paint::image(
            image,
            placement.x,
            placement.y,
            placement.width,
            placement.height,
            0.0,
            1.0,
        )
        .with_anti_alias(false),
    );
    canvas.restore();
}
