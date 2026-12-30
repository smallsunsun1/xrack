use super::{
    CanvasShadowReach, canvas_coverage, canvas_shadow_length, canvas_solid_alpha, composite,
};
use crate::{PaintFrame, Renderer, canvas_transform, retained_layers::device_bounds};
use xrack_layout::{LayoutNode, Rect};
use xrack_painter::{
    Canvas, Color, CompositeOperation, DeviceClipBox, DeviceClipPath, ImageFilter, ImageFlags,
    ImageId, LayerEffects, Paint, Path, PixelFormat, Transform2D,
    renderer::{RenderTarget, WGPURenderer},
};
use xrack_runtime::{ItemKind, Node};

type Surface = Canvas<WGPURenderer>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CanvasViewportClip {
    pub(crate) scissor: Rect,
    boxes: [Option<DeviceClipBox>; 3],
    paths: Vec<DeviceClipPath>,
}

impl CanvasViewportClip {
    pub(crate) fn rect(scissor: Rect) -> Self {
        Self {
            scissor,
            boxes: [None; 3],
            paths: Vec::new(),
        }
    }

    pub(crate) fn uses_mask(&self) -> bool {
        self.boxes.iter().any(Option::is_some) || !self.paths.is_empty()
    }

    pub(crate) fn translated(self, offset: [f32; 2]) -> Self {
        Self {
            scissor: translate(self.scissor, offset),
            boxes: self
                .boxes
                .map(|shape| shape.map(|shape| shape.translated(offset))),
            paths: self
                .paths
                .into_iter()
                .map(|path| path.translated(offset))
                .collect(),
        }
    }

    fn bounds(&self) -> Rect {
        self.boxes
            .into_iter()
            .flatten()
            .map(DeviceClipBox::bounds)
            .chain(self.paths.iter().map(DeviceClipPath::bounds))
            .fold(self.scissor, |bounds, [x, y, width, height]| {
                bounds.intersect(Rect::new(x, y, width, height))
            })
    }

    fn apply(&self, canvas: &mut Surface) -> Result<(), String> {
        let rect = self.scissor;
        canvas.scissor(rect.x, rect.y, rect.width, rect.height);
        for shape in self.boxes.into_iter().flatten() {
            canvas.clip_device_box(shape);
        }
        for path in &self.paths {
            if !canvas.clip_device_path(path) {
                return Err("cannot replay Canvas viewport path coverage".into());
            }
        }
        Ok(())
    }
}

struct Scratch {
    size: [u32; 2],
    images: [ImageId; 3],
}

pub(crate) struct CanvasCompositeTarget {
    image: ImageId,
    scratch: Option<Scratch>,
    viewport: Option<CanvasViewportClip>,
    viewport_mask: Option<ImageId>,
}

pub(super) fn blend_cuts_destination(blend: i64) -> bool {
    matches!(blend, 2 | 3 | 6 | 8 | 10 | 23)
}

pub(super) fn needs_target(node: &Node) -> bool {
    let blend = node.int("__canvas-blend").unwrap_or_default();
    if !matches!(blend, 2 | 3 | 6 | 8 | 10) {
        return false;
    }
    let shadow = node.color("__canvas-shadow-color").is_some();
    let alpha = canvas_solid_alpha(node);
    match blend {
        10 => {
            shadow && (alpha.is_none() || canvas_shadow_length(node, "__canvas-shadow-blur") > 0.0)
        }
        6 => shadow || alpha.is_none(),
        _ => {
            let opacity = node.float("__canvas-paint-alpha").unwrap_or(1.0);
            shadow || !alpha.is_some_and(|alpha| alpha * opacity == 1.0)
        }
    }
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
        let reach = CanvasShadowReach::for_node(node, transform)?;
        Some(Self {
            ink,
            offset: reach.offset,
            sigma: reach.blur * 0.5,
        })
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
    pub(crate) fn canvas_viewport_clip(&self) -> Option<CanvasViewportClip> {
        let [x, y, width, height] = self.canvas.device_scissor_bounds().unwrap_or([
            0.0,
            0.0,
            self.canvas.width() as f32,
            self.canvas.height() as f32,
        ]);
        let edges = [x, y, x + width, y + height];
        let boxes = self.canvas.device_clip_boxes();
        let paths = self.canvas.device_clip_paths();
        (edges.into_iter().all(f32::is_finite)
            && width > 0.0
            && height > 0.0
            && (boxes.iter().any(Option::is_some)
                || !paths.is_empty()
                || edges.into_iter().any(|edge| edge.fract() != 0.0)))
        .then(|| CanvasViewportClip {
            scissor: Rect::new(x, y, width, height),
            boxes,
            paths,
        })
    }

    pub(crate) fn paint_canvas_composite_group(
        &mut self,
        paint: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        self.paint_canvas_composite_group_with_viewport(self.canvas_viewport_clip(), paint)
    }

    pub(crate) fn paint_canvas_composite_group_with_viewport(
        &mut self,
        viewport: Option<CanvasViewportClip>,
        paint: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        // Inherit the painter's device-space layer bounds and let it restore the
        // parent target and clip. The drawing target itself must be a public
        // image so local blend commands can sample its unchanged backdrop.
        self.canvas
            .global_composite_operation(CompositeOperation::SourceOver);
        let outside = self.canvas.transform().0;
        let limit = viewport
            .as_ref()
            .filter(|viewport| viewport.uses_mask())
            .map(|viewport| {
                viewport.bounds().intersect(rect(
                    [0.0, 0.0],
                    [self.canvas.width(), self.canvas.height()],
                ))
            });
        if let Some(bounds) = limit {
            if bounds.width <= 0.0 || bounds.height <= 0.0 {
                return Ok(());
            }
            let bounds = device_bounds(bounds, 1.0);
            self.canvas.save();
            self.canvas.reset_transform();
            self.canvas
                .scissor(bounds.x, bounds.y, bounds.width, bounds.height);
            self.canvas.set_transform(&Transform2D(outside));
        }
        // The public image replaces the layer's empty backing store.
        let captured = self.with_paint_layer(
            &LayerEffects::new().with_opacity(0.0),
            |renderer, captured| {
                if !captured {
                    return Err("Canvas composition exceeds the offscreen layer budget".into());
                }
                let inside = renderer.canvas.transform().0;
                let size = [renderer.canvas.width(), renderer.canvas.height()];
                let image = render_image(&mut renderer.canvas, size)?;
                let viewport = viewport.clone().map(|viewport| {
                    viewport.translated([inside[4] - outside[4], inside[5] - outside[5]])
                });
                let viewport_mask = viewport
                    .as_ref()
                    .filter(|viewport| viewport.uses_mask())
                    .map(|viewport| render_viewport_mask(&mut renderer.canvas, size, viewport))
                    .transpose()
                    .inspect_err(|_| renderer.canvas.delete_image(image))?;
                renderer
                    .canvas
                    .set_render_target(RenderTarget::Image(image));
                clear(&mut renderer.canvas, size);
                let prior = renderer
                    .canvas_composite_target
                    .replace(CanvasCompositeTarget {
                        image,
                        scratch: None,
                        viewport,
                        viewport_mask,
                    });
                let result = renderer.with_canvas_layer_capture(paint);
                let target = std::mem::replace(&mut renderer.canvas_composite_target, prior);
                if let Some(target) = target {
                    target.release_images(&mut renderer.canvas);
                }
                if result.is_err() {
                    renderer.canvas.delete_image(image);
                }
                result.map(|()| (image, inside, size))
            },
        );
        if limit.is_some() {
            self.canvas.restore();
        }
        let (image, inside, size) = captured?;
        let bounds = rect([outside[4] - inside[4], outside[5] - inside[5]], size);
        let coverage = self.canvas.set_device_pixel_coverage(true);
        blit_layer(&mut self.canvas, image, bounds, bounds, viewport.as_ref());
        self.canvas.set_device_pixel_coverage(coverage);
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
        let pixels = super::canvas_pixel_source(node);
        let mut paint = |renderer: &mut Renderer, coverage, shadow| {
            if let Some((pixels, source)) = &pixels {
                if coverage {
                    let bounds = layout.bounds;
                    let mut path = Path::new();
                    path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
                    renderer
                        .canvas
                        .fill_path(&path, &Paint::color(Color::white()));
                    return Ok(());
                }
                let visible = renderer.canvas_target_bounds();
                return renderer.replace_canvas_pixels(
                    pixels.clone(),
                    *source,
                    layout.bounds,
                    visible,
                    true,
                );
            }
            let source = if coverage { &geometry } else { node };
            if shadow {
                renderer.paint_canvas_shadow_caster(source, layout, path, frame, in_layout)
            } else if let Some(result) = renderer.paint_canvas_primitive(
                source,
                layout,
                frame,
                in_layout,
                renderer.canvas_target_bounds(),
            ) {
                result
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
        let visible = extent.intersect(
            self.canvas_composite_target
                .as_ref()
                .and_then(|target| target.viewport.as_ref())
                .map_or(parent, |viewport| {
                    device_bounds(viewport.bounds(), 1.0).intersect(parent)
                }),
        );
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
        let viewport = target.viewport.as_ref().filter(|_| !blurred);
        let local_offset = [-area.x, -area.y];
        let local_viewport = viewport.cloned().map(|clip| clip.translated(local_offset));
        let viewport_mask = viewport.and(target.viewport_mask);
        let unmasked_pixel_source = clip.node.properties.contains_key("__canvas-pixels");

        let mut rasterize = |image, opacity, coverage: bool| {
            self.canvas.save();
            self.canvas.set_render_target(RenderTarget::Image(image));
            clear(&mut self.canvas, size);
            self.canvas.reset_scissor();
            self.canvas.reset_transform();
            let unmasked_source = unmasked_pixel_source && !coverage;
            let viewport_clip = local_viewport
                .as_ref()
                .filter(|_| !unmasked_source)
                .map_or(Ok(()), |viewport| viewport.apply(&mut self.canvas));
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
            let result = viewport_clip.and_then(|()| {
                self.with_canvas_pixel_offset([area.x, area.y], |renderer| {
                    if blurred || unmasked_source {
                        draw(renderer)
                    } else {
                        clip.paint(renderer, draw)
                    }
                })
            });
            self.canvas.restore();
            self.canvas.set_render_target(parent_target);
            result
        };
        if blend != 23 || shadow.is_some() {
            rasterize(source, opacity, false)?;
        }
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
        } else if blend_cuts_destination(blend) {
            rasterize(mask, 1.0, true)?;
            if unmasked_pixel_source {
                self.canvas.save();
                self.canvas.reset_scissor();
                self.canvas.set_global_alpha(1.0);
                self.canvas
                    .with_render_target(RenderTarget::Image(source), |canvas| {
                        canvas.global_composite_operation(CompositeOperation::DestinationIn);
                        blit(canvas, mask, local, local);
                    });
                self.canvas.restore();
            }
            (source, mask, spare)
        } else {
            (source, mask, spare)
        };

        let cuts_destination = blend_cuts_destination(blend);
        if cuts_destination && !matches!(blend, 10 | 23) {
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
                    blit_viewport_coverage(
                        canvas,
                        source,
                        local,
                        local,
                        local_viewport.as_ref(),
                        viewport_mask.map(|mask| (mask, local_offset)),
                    );
                });
            self.canvas.restore();
            source = contribution;
        }

        let draw = |renderer: &mut Renderer| {
            renderer.canvas.set_global_alpha(1.0);
            if !cuts_destination {
                renderer.canvas.global_composite_operation(composite(blend));
                blit_viewport_coverage(
                    &mut renderer.canvas,
                    source,
                    tile,
                    area,
                    viewport,
                    viewport_mask.map(|mask| (mask, [0.0; 2])),
                );
                return Ok(());
            }
            renderer
                .canvas
                .global_composite_operation(CompositeOperation::DestinationOut);
            blit_viewport_coverage(
                &mut renderer.canvas,
                coverage,
                tile,
                area,
                viewport,
                viewport_mask.map(|mask| (mask, [0.0; 2])),
            );
            if blend != 23 {
                renderer
                    .canvas
                    .global_composite_operation(CompositeOperation::Lighter);
                if blend == 10 {
                    blit_viewport_coverage(
                        &mut renderer.canvas,
                        source,
                        tile,
                        area,
                        viewport,
                        viewport_mask.map(|mask| (mask, [0.0; 2])),
                    );
                } else {
                    blit(&mut renderer.canvas, source, tile, area);
                }
            }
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
    fn release_images(self, canvas: &mut Surface) {
        for image in self
            .viewport_mask
            .into_iter()
            .chain(self.scratch.into_iter().flat_map(|scratch| scratch.images))
        {
            canvas.delete_image(image);
        }
    }

    pub(crate) fn has_fractional_viewport(&self) -> bool {
        self.viewport.is_some()
    }

    pub(super) fn crosses_fractional_edge(&self, bounds: Option<Rect>) -> bool {
        self.viewport.as_ref().is_some_and(|viewport| {
            bounds.is_none_or(|bounds| {
                // Include the parts of the edge pixels outside the viewport,
                // where a draw could otherwise leak into its visible part.
                if viewport.uses_mask() {
                    return true;
                }
                let viewport = viewport.scissor;
                let inside = bounds.intersect(device_bounds(viewport, 1.0));
                inside.width > 0.0
                    && inside.height > 0.0
                    && (inside.x < viewport.x.ceil()
                        || inside.y < viewport.y.ceil()
                        || inside.x + inside.width > (viewport.x + viewport.width).floor()
                        || inside.y + inside.height > (viewport.y + viewport.height).floor())
            })
        })
    }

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

fn render_viewport_mask(
    canvas: &mut Surface,
    size: [u32; 2],
    viewport: &CanvasViewportClip,
) -> Result<ImageId, String> {
    let mask = render_image(canvas, size)?;
    let device_coverage = canvas.set_device_pixel_coverage(true);
    canvas.save();
    let result = canvas.with_render_target(RenderTarget::Image(mask), |canvas| {
        clear(canvas, size);
        canvas.reset_scissor();
        canvas.reset_transform();
        canvas.global_composite_operation(CompositeOperation::SourceOver);
        canvas.set_global_alpha(1.0);
        viewport.apply(canvas)?;
        let mut path = Path::new();
        path.rect(0.0, 0.0, size[0] as f32, size[1] as f32);
        canvas.fill_path(&path, &Paint::color(Color::white()));
        Ok(())
    });
    canvas.restore();
    canvas.set_device_pixel_coverage(device_coverage);
    result
        .map(|()| mask)
        .inspect_err(|_| canvas.delete_image(mask))
}

fn clear(canvas: &mut Surface, [width, height]: [u32; 2]) {
    canvas.clear_rect(0, 0, width, height, Color::rgba(0, 0, 0, 0));
}

fn rect([x, y]: [f32; 2], [width, height]: [u32; 2]) -> Rect {
    Rect::new(x, y, width as f32, height as f32)
}

fn translate(rect: Rect, [x, y]: [f32; 2]) -> Rect {
    Rect::new(rect.x + x, rect.y + y, rect.width, rect.height)
}

/// Disjoint runs of whole pixels and the viewport's coverage in each run.
fn viewport_spans(low: f32, high: f32) -> [(f32, f32, f32); 3] {
    let first = low.ceil();
    let last = high.floor();
    if first > last {
        return [
            (low.floor(), high.ceil(), high - low),
            (0.0, 0.0, 0.0),
            (0.0, 0.0, 0.0),
        ];
    }
    [
        (low.floor(), first, first - low),
        (first, last, 1.0),
        (last, high.ceil(), high - last),
    ]
}

fn blit_viewport_coverage(
    canvas: &mut Surface,
    image: ImageId,
    bounds: Rect,
    placement: Rect,
    viewport: Option<&CanvasViewportClip>,
    mask: Option<(ImageId, [f32; 2])>,
) {
    if let Some((mask, origin)) = mask {
        canvas.draw_coverage_normalized_image(
            image,
            [bounds.x, bounds.y, bounds.width, bounds.height],
            [placement.x, placement.y, placement.width, placement.height],
            mask,
            origin,
        );
        return;
    }
    let Some(viewport) = viewport else {
        blit(canvas, image, bounds, placement);
        return;
    };
    let viewport = viewport.scissor;
    // Scratch rasterization measured the intersection with the viewport.
    // Convert to coverage of the visible part of each pixel so clipping the
    // completed layer restores the intersection's original coverage.
    canvas.save();
    for (y0, y1, height) in viewport_spans(viewport.y, viewport.y + viewport.height) {
        for (x0, x1, width) in viewport_spans(viewport.x, viewport.x + viewport.width) {
            let tile = bounds.intersect(Rect::new(x0, y0, x1 - x0, y1 - y0));
            if tile.width > 0.0 && tile.height > 0.0 {
                canvas.set_global_alpha((width * height).recip());
                blit(canvas, image, tile, placement);
            }
        }
    }
    canvas.restore();
}

fn blit(canvas: &mut Surface, image: ImageId, bounds: Rect, placement: Rect) {
    blit_layer(canvas, image, bounds, placement, None);
}

fn blit_layer(
    canvas: &mut Surface,
    image: ImageId,
    bounds: Rect,
    placement: Rect,
    viewport: Option<&CanvasViewportClip>,
) {
    canvas.save();
    canvas.reset_transform();
    let mut path = Path::new();
    path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
    let masked = viewport.is_some_and(CanvasViewportClip::uses_mask);
    let paint = Paint::image(
        image,
        placement.x,
        placement.y,
        placement.width,
        placement.height,
        0.0,
        1.0,
    )
    .with_anti_alias(masked);
    if viewport.is_some() && !masked {
        canvas.fill_fractional_canvas_layer(&path, &paint);
    } else {
        canvas.fill_path(&path, &paint);
    }
    canvas.restore();
}
