use crate::{
    CanvasTransform, Paint, PaintFrame, Palette, Point, Rect, Renderer, canvas_transform, color,
    image::{ImageQuad, QuadBounds},
    layer_compositor::{
        MAX_IMAGE_INSTANCES, MAX_INSTANCES, MIN_IMAGE_INSTANCES, MIN_INSTANCES, large_enough,
    },
    primitive::Primitive,
    rectangle::{RoundedPanel, Solid},
    retained_layers::{WindowLayer, WindowLayerSource, passive_content},
    scroll_images::{ImageCoverage, MAX_SCROLL_BATCHES, WindowImageBatch},
};
use std::{cell::OnceCell, rc::Rc};
use xrack_layout::item::{ContainerPaint, ItemPaint, PartPaint, paint as item_paint};
use xrack_layout::{LayoutNode, RoundedClip, Size, TextMeasurer};
use xrack_painter::{FontId, ImageId, PositionedGlyph, Quad};
use xrack_runtime::PropertyId as Prop;
use xrack_runtime::{Color as UiColor, LayoutDirection, Node, Orientation};

const MAX_OCCLUDERS: usize = 4;
const MIN_OCCLUDER_PIXELS: f32 = 32.0 * 32.0;
const DEFERRED_LABEL_PASSES: usize = 2;

// A stable row can move without revisiting its descendants. Keep local paint
// order, not a borrowed scene or a rendered texture. All glyphs still see the
// current atlas, and a changed row, clip, theme or scale takes the normal path.
#[derive(Default)]
pub(crate) struct RowPaintCache {
    views: Vec<PaintView>,
    slots: usize,
    frame: u64,
}

struct PaintView {
    scope: u64,
    frame: u64,
    rows: xrack_runtime::RowWindow<Box<RowPaint>>,
}

#[derive(Clone, Copy)]
pub(crate) struct RowAddress {
    view: usize,
    pinned: usize,
    first: usize,
}

struct RowPaint {
    key: xrack_runtime::RowKey,
    source: xrack_runtime::SharedNodeIdentity,
    layout: LayoutNode,
    theme: Palette,
    scale: f32,
    items: Vec<RowItem>,
}

enum RowItem {
    Fill(Rect, UiColor),
    Label {
        path: Vec<usize>,
        bounds: Rect,
        clip: Rect,
        direction: Option<LayoutDirection>,
        tint: UiColor,
    },
}

impl RowPaintCache {
    pub(crate) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.slots = 0;
        self.views.retain(|view| {
            if self.frame.wrapping_sub(view.frame) > 2 {
                return false;
            }
            self.slots += view.rows.range().len();
            true
        });
    }

    // Resolve the view once, then address retained rows by logical index,
    // independently of how the painter orders the visible children.
    pub(crate) fn begin_list(&mut self, node: &Node) -> Option<RowAddress> {
        // Retain the contiguous scrolling range in model coordinates. The
        // fixed prefix is independent of this moving cache window.
        let first = node.list_view().metrics?.first_row;
        let scope = node.list_row_renderer()?.scope();
        let pinned = node.list_view().frozen_row_count;
        let count = node.children.len().checked_sub(pinned)?;
        if count == 0 || count > 512 {
            return None;
        }
        let index = self.views.iter().position(|v| v.scope == scope);
        let old = index.map_or(0, |i| self.views[i].rows.range().len());
        let slots = self.slots - old + count;
        if slots > 512 {
            return None;
        }
        let end = first.checked_add(count)?;
        let view = index.unwrap_or_else(|| {
            self.views.push(PaintView {
                scope,
                frame: self.frame,
                rows: Default::default(),
            });
            self.views.len() - 1
        });
        self.slots = slots;
        self.views[view].frame = self.frame;
        self.views[view].rows.move_to(first..end);
        Some(RowAddress {
            view,
            first,
            pinned,
        })
    }
}

impl RowItem {
    fn capture(row: &Node, item: &Primitive<'_>) -> Option<Self> {
        fn locate(root: &Node, target: &Node, path: &mut Vec<usize>) -> bool {
            if std::ptr::eq(root, target) {
                return true;
            }
            for (i, child) in root.children.iter().enumerate() {
                path.push(i);
                if locate(child, target, path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        match item {
            Primitive::Rectangle(solid) => {
                let (bounds, rgba) = solid.opaque_rect()?;
                Some(Self::Fill(bounds, UiColor(rgba)))
            }
            Primitive::Label {
                node,
                bounds,
                direction,
                clip,
                tint,
                rounded_clip: None,
                capture_slot: None,
                ..
            } => {
                let mut path = Vec::new();
                locate(row, node, &mut path).then_some(Self::Label {
                    path,
                    bounds: *bounds,
                    direction: *direction,
                    clip: *clip,
                    tint: *tint,
                })
            }
            _ => None,
        }
    }
}

impl RowPaint {
    fn replay<'a>(
        &self,
        row: &'a Node,
        placed: &LayoutNode,
        theme: Palette,
        display: &mut DisplayList<'a>,
    ) -> bool {
        if self.theme != theme
            || self.scale != display.scale
            || !self.source.matches(row)
            || !self.layout.matches_local_translation(placed)
        {
            return false;
        }
        let dx = placed.bounds.x - self.layout.bounds.x;
        let dy = placed.bounds.y - self.layout.bounds.y;
        if (dx * self.scale).fract() != 0. || (dy * self.scale).fract() != 0. {
            return false;
        }
        let moved = |r: Rect| Rect::new(r.x + dx, r.y + dy, r.width, r.height);
        display.try_append(|display| {
            for item in &self.items {
                display.push(match item {
                    RowItem::Fill(rect, tint) => {
                        let bounds = moved(*rect);
                        let Some(solid) = Solid::from_rect(bounds, bounds, *tint, self.scale)
                        else {
                            return false;
                        };
                        Primitive::Rectangle(solid)
                    }
                    RowItem::Label {
                        path,
                        bounds,
                        clip,
                        direction,
                        tint,
                    } => {
                        let Some(node) = path.iter().try_fold(row, |n, &i| n.children.get(i))
                        else {
                            return false;
                        };
                        Primitive::Label {
                            node,
                            bounds: moved(*bounds),
                            clip: moved(*clip),
                            direction: *direction,
                            tint: *tint,
                            scale: self.scale,
                            rounded_clip: None,
                            capture_slot: None,
                        }
                    }
                });
            }
            true
        })
    }
}

/// The canvas state is stable while this list is collected and submitted. The
/// clip is the rectangular extent; any inherited path clip remains on the canvas.
pub(crate) struct DisplayList<'a> {
    transform: CanvasTransform,
    clip: Rect,
    scale: f32,
    pub(crate) viewport_label_masks: bool,
    pub(crate) collect_surfaces: bool,
    first: Option<Primitive<'a>>,
    rest: Vec<Primitive<'a>>,
}

#[derive(Clone, Copy)]
struct LabelBatchContext<'a> {
    label: &'a Rc<crate::text::PreparedLabel>,
    placement: crate::label_glyphs::Placement,
    retain_positions: bool,
    reuse_unicode: bool,
}

struct WindowQuads {
    atlas: Option<ImageId>,
    quads: Vec<Quad>,
    leading_solids: Vec<(Rect, UiColor)>,
    image_count: usize,
    opacities: Vec<f32>,
    fractional_edges: Vec<Option<ImageCoverage>>,
    transform: CanvasTransform,
    clip: Rect,
    scale: f32,
}

impl WindowQuads {
    fn collect(
        &mut self,
        renderer: &mut Renderer,
        node: &Node,
        layout: &LayoutNode,
        depth: usize,
    ) -> Result<bool, String> {
        for (path, child, layout) in layout.paint_entries(node) {
            let in_layout = path.in_layout(node);
            let node = child;
            let opacity = node.opacity();
            if !layout.visible || opacity == 0.0 || node.scene_texture_only() {
                continue;
            }
            if self.quads.len() + self.leading_solids.len() == MAX_IMAGE_INSTANCES {
                return Ok(false);
            }
            let visible = layout.bounds.intersect(layout.clip);
            let outside = visible.width <= 0.0 || visible.height <= 0.0;
            if !matches!(item_paint(node), ItemPaint::Image { animated: false }) {
                if let Some(solid) = Solid::from_node(node, layout, self.scale) {
                    if solid.visible() && !self.collect_solid(renderer, solid)? {
                        return Ok(false);
                    }
                    continue;
                }
                // Transparent containers contribute their clip to the prepared
                // child layouts. Walking them in paint order preserves overlap.
                if depth == 0
                    || layout.child_clip_shape().is_some()
                    || layout.allows_overflow()
                    || !Renderer::is_unpainted_group(node, layout)
                    || (!outside && !self.collect(renderer, node, layout, depth - 1)?)
                {
                    return Ok(false);
                }
                continue;
            }
            if outside && crate::image::PlainImage::from_node(node, layout, true).is_some() {
                continue;
            }
            if !opacity.is_finite() || opacity < 1.0 && layout.has_ancestor_clip_chain() {
                return Ok(false);
            }
            let Some(mut item @ Primitive::Image { quad: Some(_), .. }) =
                renderer.display_image(node, layout, in_layout, self.scale, self.transform, true)
            else {
                return Ok(false);
            };
            let mut fractional_edge = None;
            if let Primitive::Image {
                asset,
                bounds,
                presentation,
                quad: Some(coverage),
                ..
            } = &mut item
                && !matches!(coverage, QuadBounds::Aligned(_))
            {
                let placement = presentation.placement(*bounds);
                let source = asset.size();
                let clip = self.transform.map_rect(visible);
                let paint = self.transform.map_rect(placement.visible);
                let device = paint.intersect(clip);
                let pattern = self.transform.map_rect(placement.pattern);
                if layout.has_ancestor_clip_chain()
                    || device.width <= 1.0
                    || device.height <= 1.0
                    || pattern.width < source[0] as f32
                    || pattern.height < source[1] as f32
                {
                    return Ok(false);
                }
                let Some(inverse) = self.transform.inverse() else {
                    return Ok(false);
                };
                // Expand to whole device pixels, preserving the UV mapping
                // of the original unrounded image pattern.
                let raster = crate::retained_layers::device_bounds(device, 1.0);
                *coverage = QuadBounds::Snapped(inverse.map_rect(raster));
                fractional_edge = Some(ImageCoverage { paint, clip });
            }
            // Fractional image coverage stays on its existing image-only path.
            if fractional_edge.is_some()
                && self.quads.len() + self.leading_solids.len() > self.image_count
            {
                return Ok(false);
            }
            let Some((image, quad)) =
                renderer.prepare_image_quad(&item, self.clip, self.transform)?
            else {
                return Ok(false);
            };
            for (bounds, tint) in std::mem::take(&mut self.leading_solids) {
                if !self.push_solid(renderer, bounds, tint)? {
                    return Ok(false);
                }
            }
            if !self.push(renderer, image, quad, opacity, fractional_edge) {
                return Ok(false);
            }
            self.image_count += 1;
        }
        Ok(true)
    }

    fn collect_solid(&mut self, renderer: &mut Renderer, solid: Solid) -> Result<bool, String> {
        let Some((bounds, tint)) = solid.opaque_rect() else {
            return Ok(false);
        };
        if renderer.rectangle_batches.disabled
            || !self.fractional_edges.is_empty()
            || !contains_rect(self.clip, bounds)
            || !crate::image::quad_edges_are_pixel_aligned(bounds, self.transform)
        {
            return Ok(false);
        }
        let tint = UiColor(tint);
        if self.image_count == 0 {
            // Delay resource allocation until this is a mixed image batch.
            self.leading_solids.push((bounds, tint));
            return Ok(true);
        }
        self.push_solid(renderer, bounds, tint)
    }

    fn push_solid(
        &mut self,
        renderer: &mut Renderer,
        bounds: Rect,
        tint: UiColor,
    ) -> Result<bool, String> {
        let Some((atlas, quad)) = renderer.images.batch_solid_quad(
            &renderer.device,
            &mut renderer.canvas,
            bounds,
            tint,
        )?
        else {
            return Ok(false);
        };
        Ok(self.push(renderer, atlas, quad, 1.0, None))
    }

    fn push(
        &mut self,
        renderer: &Renderer,
        atlas: ImageId,
        quad: Quad,
        opacity: f32,
        edge: Option<ImageCoverage>,
    ) -> bool {
        if self.atlas.map_or_else(
            || renderer.images.source_atlas(atlas).is_none(),
            |current| current != atlas,
        ) {
            return false;
        }
        self.atlas = Some(atlas);
        if !self.opacities.is_empty() || opacity < 1.0 {
            self.opacities.resize(self.quads.len(), 1.0);
            self.opacities.push(opacity);
        }
        if !self.fractional_edges.is_empty() || edge.is_some() {
            self.fractional_edges.resize_with(self.quads.len(), || None);
            self.fractional_edges.push(edge);
        }
        self.quads.push(quad);
        true
    }
}

pub(crate) struct PendingSurface<'a> {
    node: &'a Node,
    layout: &'a LayoutNode,
    path: Vec<usize>,
    in_layout: bool,
    mask: Option<usize>,
    live: bool,
    viewport_clip: Option<Rect>,
}

impl PendingSurface<'_> {
    pub(crate) fn paint(
        mut self,
        renderer: &mut Renderer,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let mut paint = |renderer: &mut Renderer| {
            renderer.paint(
                self.node,
                self.layout,
                &mut self.path,
                frame,
                self.in_layout,
            )
        };
        if let Some(clip) = self.viewport_clip {
            renderer.paint_group(clip, 1.0, paint)
        } else {
            paint(renderer)
        }
    }
}

enum PendingLayer<'a> {
    Surface(PendingSurface<'a>),
    Opacity {
        node: &'a Node,
        layout: &'a LayoutNode,
        path: Vec<usize>,
        in_layout: bool,
        clip: Rect,
        mask: Option<usize>,
    },
    ScrollingImages {
        node: &'a Node,
        layout: &'a LayoutNode,
        path: Vec<usize>,
        in_layout: bool,
        clip: Rect,
    },
    Capsule {
        bounds: Rect,
        tint: xrack_painter::Color,
        clip: Rect,
        clip_y: [f32; 2],
        mask: Option<usize>,
    },
}

#[derive(Clone, Copy, Default)]
struct WindowClip {
    rect: Option<Rect>,
    mask: Option<usize>,
    fractional: bool,
}

#[derive(Default)]
struct WindowLayers<'a> {
    background: UiColor,
    layers: Vec<(WindowLayer, Option<usize>)>,
    pending: Vec<(usize, PendingLayer<'a>)>,
    capsule_layers: usize,
    animating: bool,
    path: Vec<usize>,
    scopes: Vec<Rc<[RoundedClip]>>,
    allow_scroll_batch: bool,
    scroll_batch_count: usize,
}

pub(crate) struct WindowComposition<'a> {
    pub(crate) layers: Vec<WindowLayer>,
    pub(crate) scrolls: Vec<(usize, WindowImageBatch)>,
    pub(crate) animating: bool,
    pub(crate) live_paints: Vec<PendingSurface<'a>>,
}

impl<'a> WindowLayers<'a> {
    fn collect_children(
        &mut self,
        renderer: &mut Renderer,
        node: &'a Node,
        layout: &'a LayoutNode,
        frame: PaintFrame<'_>,
        clip: WindowClip,
    ) -> Option<()> {
        for (index, child, item) in layout.paint_entries(node) {
            if !item.visible
                || child.opacity() == 0.0
                || crate::is_window_overlay(child.kind)
                || matches!(
                    item_paint(child),
                    ItemPaint::Part(
                        PartPaint::ProgressTrack
                            | PartPaint::ProgressFill
                            | PartPaint::ScrollTrack
                            | PartPaint::ScrollThumb
                    )
                )
            {
                continue;
            }
            let depth = self.path.len();
            self.path.extend_from_slice(index.as_slice());
            let collected = self.collect(renderer, child, item, frame, clip, index.in_layout(node));
            self.path.truncate(depth);
            collected?;
        }
        Some(())
    }

    fn collect(
        &mut self,
        renderer: &mut Renderer,
        node: &'a Node,
        layout: &'a LayoutNode,
        frame: PaintFrame<'_>,
        clip: WindowClip,
        in_layout: bool,
    ) -> Option<()> {
        if node.scene_texture_only() {
            return Some(());
        }
        let order = self.layers.len() + self.pending.len();
        if order + self.capsule_layers >= MAX_INSTANCES
            || layout.has_ancestor_clip_chain() != clip.mask.is_some()
            || clip.fractional && node.boolean("cache-rendering-hint", false)
        {
            return None;
        }
        if self.allow_scroll_batch
            && clip.mask.is_none()
            && !layout.allows_overflow()
            && layout.child_clip_shape().is_none()
            && (MIN_IMAGE_INSTANCES..=MAX_IMAGE_INSTANCES).contains(&node.children.len())
            && Self::is_unpainted_viewport(node, layout)
        {
            if self.scroll_batch_count == MAX_SCROLL_BATCHES {
                return None;
            }
            let viewport = layout.scroll_viewport(xrack_runtime::Orientation::Vertical);
            let bounds = viewport.intersect(layout.clip);
            let rect = clip.rect.map_or(bounds, |clip| bounds.intersect(clip));
            if !crate::pixel_aligned(rect, frame.scale) {
                return None;
            }
            self.pending.push((
                order,
                PendingLayer::ScrollingImages {
                    node,
                    layout,
                    path: self.path.clone(),
                    in_layout,
                    clip: rect,
                },
            ));
            self.scroll_batch_count += 1;
            return Some(());
        }
        if matches!(item_paint(node), ItemPaint::Progress(_)) {
            return self.collect_progress(node, layout, frame, clip);
        }
        if clip.mask.is_none()
            && let Some((bounds, color)) =
                crate::rectangle::Solid::from_node(node, layout, frame.scale)
                    .and_then(crate::rectangle::Solid::plain_layer)
        {
            let bounds = clip.rect.map_or(bounds, |clip| bounds.intersect(clip));
            self.layers.push((WindowLayer::solid(bounds, color), None));
            return Some(());
        }
        let visible = clip
            .rect
            .map_or(layout.clip, |clip| clip.intersect(layout.clip));
        // A pure background matching the clear color does not need an
        // atlas tile or a surface texture. Keep collecting its clipped children.
        let clear_panel = order == 0
            && !node.children.is_empty()
            && node.opacity() == 1.0
            && node.color(Prop::BACKGROUND) == Some(self.background)
            && layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
            && crate::rectangle::plain_surface(node, layout);
        if !clear_panel {
            if order + self.capsule_layers + 9 <= MAX_INSTANCES
                && let Some(panel) = RoundedPanel::from_node(node, layout, frame.scale)
                && crate::pixel_aligned(visible, frame.scale)
                && let Some(parts) = renderer.rectangle_batches.window_panel(
                    (
                        &renderer.instance,
                        &renderer.device,
                        &renderer.queue,
                        renderer.backend,
                    ),
                    panel,
                    frame.scale,
                )
            {
                self.layers.extend(parts.map(|mut layer| {
                    if !contains_rect(visible, layer.bounds) {
                        layer.crop(visible);
                    }
                    (layer, clip.mask)
                }));
            } else if let Some(mut layer) =
                renderer.cached_window_layer(node, layout, &self.path, in_layout, frame)
            {
                if !contains_rect(visible, layer.bounds) {
                    crop_cached_window_layer(
                        &mut layer,
                        visible,
                        frame.scale,
                        clip.mask.is_some(),
                    )?;
                }
                let complete = !layer.surface_only || node.children.is_empty();
                self.layers.push((layer, clip.mask));
                if complete {
                    return Some(());
                }
            } else if Renderer::exact_masked_group(node, layout, frame) && passive_content(node) {
                let content = layout.bounds.intersect(visible);
                if content.width > 0.0 && content.height > 0.0 {
                    self.pending.push((
                        order,
                        PendingLayer::Opacity {
                            node,
                            layout,
                            path: self.path.clone(),
                            in_layout,
                            clip: visible,
                            mask: clip.mask,
                        },
                    ));
                }
                return Some(());
            } else if Renderer::can_cache_window_surface(node, layout, frame.scale) {
                if clip
                    .rect
                    .is_some_and(|clip| !contains_rect(clip, layout.bounds))
                {
                    return None;
                }
                self.pending.push((
                    order,
                    PendingLayer::Surface(PendingSurface {
                        node,
                        layout,
                        path: self.path.clone(),
                        in_layout,
                        mask: clip.mask,
                        live: false,
                        viewport_clip: None,
                    }),
                ));
                if node.children.is_empty() {
                    return Some(());
                }
            } else if !Renderer::is_unpainted_group(node, layout)
                && !Self::is_unpainted_viewport(node, layout)
            {
                return None;
            }
        }

        if layout.allows_overflow() {
            return None;
        }
        // A pixel-aligned scissor can be applied by trimming the child quads.
        let viewport = if matches!(item_paint(node), ItemPaint::ScrollView) {
            layout.scroll_viewport(xrack_runtime::Orientation::Vertical)
        } else {
            layout.bounds
        };
        let content = viewport.intersect(layout.clip);
        let rect = clip.rect.map_or(content, |clip| content.intersect(clip));
        let shape = layout.child_clip_shape();
        let rounded_scope = clip.mask.is_some() || shape.is_some();
        let pixel_aligned = crate::pixel_aligned(rect, frame.scale);
        if frame.scale < 1.0
            || !pixel_aligned && !(fractional_window_composition() && rounded_scope)
        {
            return None;
        }
        let mut fractional = clip.fractional || !pixel_aligned;
        let mask = if let Some(shape) = shape {
            let shape_aligned = crate::pixel_aligned(shape.bounds, frame.scale);
            if !fractional_window_composition() && !shape_aligned {
                return None;
            }
            fractional |= !shape_aligned;
            let mut shapes = clip
                .mask
                .map_or_else(Vec::new, |scope| self.scopes[scope].to_vec());
            shapes.push(shape);
            self.scopes.push(shapes.into());
            Some(self.scopes.len() - 1)
        } else {
            clip.mask
        };
        self.collect_children(
            renderer,
            node,
            layout,
            frame,
            WindowClip {
                rect: Some(rect),
                mask,
                fractional,
            },
        )
    }

    fn is_unpainted_viewport(node: &Node, layout: &LayoutNode) -> bool {
        matches!(
            item_paint(node),
            ItemPaint::Flickable | ItemPaint::ScrollView
        ) && node.opacity() == 1.0
            && layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
            && node.list_view().metrics.is_none()
            && layout.table.is_none()
            && node.scroll_target().is_none()
            && !node.has_scroll_parts()
            && layout.scroll_bars(node).next().is_none()
            && node.properties.keys().all(|name| {
                matches!(
                    *name,
                    "x" | "y"
                        | "width"
                        | "height"
                        | "z"
                        | "opacity"
                        | "visible"
                        | "enabled"
                        | "clip"
                        | "layout-direction"
                        | "content-width"
                        | "content-height"
                        | "interactive"
                        | "flick-direction"
                        | "mouse-drag-pan-enabled"
                        | "horizontal-scroll-bar-policy"
                        | "vertical-scroll-bar-policy"
                        | "reserve-scroll-bar-space"
                        | "transform-origin-x"
                        | "transform-origin-y"
                        | "transform-scale"
                        | "transform-scale-x"
                        | "transform-scale-y"
                        | "transform-rotation"
                )
            })
    }

    fn collect_progress(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        clip: WindowClip,
    ) -> Option<()> {
        let bounds = layout.bounds;
        let viewport = clip
            .rect
            .map_or(layout.clip, |clip| layout.clip.intersect(clip));
        let raster = crate::retained_layers::logical_bounds(
            crate::retained_layers::device_bounds(bounds, frame.scale),
            frame.scale,
        );
        let visible = viewport.intersect(raster);
        if node.opacity() != 1.0
            || !node.children.is_empty()
            || !layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || layout.allows_overflow()
            || frame.scale < 1.0
            || [bounds.x, bounds.x + bounds.width]
                .into_iter()
                .any(|x| (x * frame.scale).fract() != 0.0)
            || !crate::pixel_aligned(visible, frame.scale)
            || !node.properties.keys().all(|name| {
                matches!(
                    *name,
                    "x" | "y"
                        | "width"
                        | "height"
                        | "z"
                        | "opacity"
                        | "visible"
                        | "enabled"
                        | "layout-direction"
                        | "progress"
                        | "minimum"
                        | "maximum"
                        | "animated"
                        | "indeterminate"
                        | "track-color"
                        | "color"
                        | "min-width"
                        | "max-width"
                        | "min-height"
                        | "max-height"
                        | "preferred-width"
                        | "preferred-height"
                        | "horizontal-stretch"
                        | "vertical-stretch"
                )
            })
        {
            return None;
        }
        let content = viewport.intersect(bounds);
        if content.width <= 0.0 || content.height <= 0.0 {
            return Some(());
        }
        // A horizontal cut can affect how the path painter treats a soft
        // vertical scissor. Keep that combination on its general path.
        if content.width != bounds.width
            && [content.y, content.y + content.height]
                .into_iter()
                .any(|y| (y * frame.scale).fract() != 0.0)
        {
            return None;
        }
        let top = bounds.y * frame.scale;
        let bottom = (bounds.y + bounds.height) * frame.scale;
        let cut_top = content.y > bounds.y;
        let cut_bottom = content.y + content.height < bounds.y + bounds.height;
        // Integer cuts are applied to the composed quad. For a remaining
        // soft edge, retain one device pixel of scissor intrusion on the
        // opposite side to keep coverage active in the tile. Deeper cuts
        // share the same tile and only change the subsequent quad crop.
        let clip_y = if cut_top && !cut_bottom && bottom.fract() != 0.0 {
            let top = top.floor() + 1.0;
            [top / frame.scale, (bottom - top) / frame.scale]
        } else if cut_bottom && !cut_top && top.fract() != 0.0 {
            let bottom = bottom.ceil() - 1.0;
            [bounds.y, (bottom - top) / frame.scale]
        } else {
            [bounds.y, bounds.height]
        };
        let state = xrack_runtime::indicator_state(node)?;
        let phase = frame
            .indicator_phase
            .filter(|_| layout.enabled && node.boolean("animated", true));
        let fill =
            xrack_layout::progress_fill_bounds(bounds, layout.layout_direction, state, phase);
        let track_color = color(crate::range::progress_track_color(frame.theme, node));
        let fill_color = color(crate::range::indicator_foreground(
            frame.theme,
            node,
            layout.enabled,
        ));
        for (bounds, tint) in [(bounds, track_color), (fill, fill_color)] {
            if bounds.width <= 0.0 || tint.a == 0.0 {
                continue;
            }
            crate::rectangle::RectangleBatches::capsule_template_width(bounds, frame.scale)?;
            let order = self.layers.len() + self.pending.len();
            if order + self.capsule_layers + 3 > MAX_INSTANCES {
                return None;
            }
            self.pending.push((
                order,
                PendingLayer::Capsule {
                    bounds,
                    tint,
                    clip: visible,
                    clip_y,
                    mask: clip.mask,
                },
            ));
            self.capsule_layers += 2;
        }
        self.animating |= phase.is_some()
            && matches!(state, xrack_runtime::IndicatorState::Indeterminate)
            && fill.width > 0.0
            && fill.height > 0.0
            && fill_color.a > 0.0;
        Some(())
    }
}

pub(crate) fn fractional_window_composition() -> bool {
    false
}

fn crop_cached_window_layer(
    layer: &mut WindowLayer,
    clip: Rect,
    scale: f32,
    rounded_scope: bool,
) -> Option<()> {
    if scale >= 1.0 && crate::pixel_aligned(clip, scale) {
        layer.crop(clip);
        return Some(());
    }
    if !fractional_window_composition()
        || !rounded_scope
        || scale < 1.0
        || !matches!(&layer.source, WindowLayerSource::Texture(_))
    {
        return None;
    }
    // Preserve the boundary pixel for the compositor's coverage calculation.
    let device = crate::retained_layers::device_bounds(clip, scale);
    let raster = crate::retained_layers::logical_bounds(device, scale);
    layer.crop(raster);
    layer.edge_clip = Some(
        layer
            .edge_clip
            .map_or(clip, |current| current.intersect(clip)),
    );
    Some(())
}

pub(crate) fn contains_rect(clip: Rect, bounds: Rect) -> bool {
    bounds.x >= clip.x
        && bounds.y >= clip.y
        && bounds.x + bounds.width <= clip.x + clip.width
        && bounds.y + bounds.height <= clip.y + clip.height
}

fn mark_redundant_layers(
    layers: &mut [(WindowLayer, Option<usize>)],
    background: UiColor,
    scale: f32,
) {
    let mut clear_prefix = (background.0 & 255) == 255;
    let clear = color(background);
    for (layer, _) in layers.iter_mut() {
        if !(layer.bounds.width > 0.0 && layer.bounds.height > 0.0) {
            continue;
        }
        if clear_prefix
            && match &layer.source {
                WindowLayerSource::Solid(fill) => {
                    [fill.r, fill.g, fill.b] == [clear.r, clear.g, clear.b]
                }
                WindowLayerSource::TintedAlpha { tint, .. } => *tint == background.0 >> 8,
                WindowLayerSource::Texture(_) | WindowLayerSource::CoveredSolid { .. } => false,
            }
        {
            layer.bounds.width = 0.0;
        } else {
            clear_prefix = false;
        }
    }

    let mut occluders = [Rect::default(); MAX_OCCLUDERS];
    let mut count = 0;
    let area = |rect: Rect| rect.width * rect.height;
    let min_area = MIN_OCCLUDER_PIXELS / (scale * scale);
    // Keep the layer owners even when their draws are culled so their
    // textures remain ready when the covering rectangle moves away.
    for (layer, scope) in layers.iter_mut().rev() {
        if !(layer.bounds.width > 0.0 && layer.bounds.height > 0.0) {
            continue;
        }
        if occluders[..count]
            .iter()
            .any(|&cover| contains_rect(cover, layer.bounds))
        {
            layer.bounds.width = 0.0;
            continue;
        }
        if scope.is_some()
            || !matches!(&layer.source, WindowLayerSource::Solid(fill) if fill.a == 1.0)
            || area(layer.bounds) < min_area
        {
            continue;
        }
        if count < MAX_OCCLUDERS {
            occluders[count] = layer.bounds;
            count += 1;
        } else if let Some(smallest) = occluders
            .iter_mut()
            .min_by(|a, b| area(**a).total_cmp(&area(**b)))
            && area(layer.bounds) > area(*smallest)
        {
            *smallest = layer.bounds;
        }
    }
}

fn inside_clip_interiors(shapes: &[RoundedClip], bounds: Rect, scale: f32) -> bool {
    // Leave a device pixel around the draw for the clip's soft edge.
    // The two central strips of a rounded rectangle have full coverage.
    let inset = bounds.inset(-1.0 / scale);
    shapes.iter().all(|shape| {
        let [tl, tr, br, bl] = shape.radii;
        let top = tl.max(tr);
        let bottom = bl.max(br);
        let left = tl.max(bl);
        let right = tr.max(br);
        let bounds = shape.bounds;
        let horizontal = Rect::new(
            bounds.x,
            bounds.y + top,
            bounds.width,
            bounds.height - top - bottom,
        );
        let vertical = Rect::new(
            bounds.x + left,
            bounds.y,
            bounds.width - left - right,
            bounds.height,
        );
        contains_rect(horizontal, inset) || contains_rect(vertical, inset)
    })
}

impl<'a> DisplayList<'a> {
    pub(crate) fn cached_layers(
        renderer: &mut Renderer,
        root: &'a Node,
        layout: &'a LayoutNode,
        frame: PaintFrame<'_>,
        background: UiColor,
    ) -> Option<WindowComposition<'a>> {
        if layout.allows_overflow() || !Self::plain_window(root) {
            return None;
        }
        let allow_scroll_batch = frame.scale >= 1.0
            && renderer
                .device
                .features()
                .contains(wgpu::Features::IMMEDIATES)
            && renderer.scroll_images.has_layered_viewport(root);
        if !allow_scroll_batch && !large_enough(renderer.opacity_layer_count()) {
            return None;
        }
        renderer.grow_window_opacity_atlas();
        let mut collected = WindowLayers {
            background,
            allow_scroll_batch,
            ..WindowLayers::default()
        };
        collected
            .layers
            .reserve(root.children.len().min(MAX_INSTANCES));
        collected.collect_children(renderer, root, layout, frame, WindowClip::default())?;
        let WindowLayers {
            mut layers,
            mut pending,
            scopes,
            animating,
            scroll_batch_count,
            ..
        } = collected;
        if scroll_batch_count == 0 && !large_enough(layers.len()) {
            return None;
        }
        // Observe every candidate on this frame, including when only some
        // of the leaves are ready to capture.
        let stable = pending.iter_mut().fold(true, |stable, (_, layer)| {
            let PendingLayer::Surface(item) = layer else {
                return stable;
            };
            let admitted =
                renderer.admit_window_surface(item.node, item.layout, &item.path, frame.scale);
            item.live = !admitted
                && scroll_batch_count > 0
                && item.mask.is_none()
                && matches!(item_paint(item.node), ItemPaint::Label | ItemPaint::Text);
            (admitted || item.live) && stable
        });
        if !stable {
            return None;
        }
        // Admit all sibling viewports together so a newly opened pane does
        // not delay admission of the panes that follow it in paint order.
        let mut image_batches = Vec::with_capacity(scroll_batch_count);
        let mut ready_scrolls = 0;
        for (_, layer) in &pending {
            if let PendingLayer::ScrollingImages {
                node,
                layout,
                path,
                clip,
                ..
            } = layer
            {
                let scale = frame.scale;
                let transform =
                    CanvasTransform::from_coefficients(layout.world_transform().coefficients())
                        .then(xrack_layout::Transform2D::from_coefficients([
                            scale, 0.0, 0.0, scale, 0.0, 0.0,
                        ]));
                let batch = renderer
                    .retained_scroll_image_batch(node, layout, transform, *clip, scale, path)
                    .ok()?;
                ready_scrolls += usize::from(batch.is_some());
                image_batches.push(batch);
            }
        }
        if scroll_batch_count != 0 && ready_scrolls == 0 {
            return None;
        }
        let mut image_batches = image_batches.into_iter();
        let mut extra = 0;
        let mut skipped = 0;
        let mut scrolls = Vec::with_capacity(ready_scrolls);
        let mut scroll_clips = Vec::with_capacity(ready_scrolls);
        let mut changing_surfaces = Vec::new();
        for (order, layer) in pending {
            let index = order + extra - skipped;
            match layer {
                PendingLayer::Surface(item) if item.live => {
                    changing_surfaces.push((index, scrolls.len(), item));
                    skipped += 1;
                }
                PendingLayer::Opacity {
                    node,
                    layout,
                    mut path,
                    in_layout,
                    clip,
                    mask,
                } => {
                    let mut layer = renderer
                        .capture_composited_opacity(node, layout, &mut path, frame, in_layout)
                        .ok()??;
                    if !contains_rect(clip, layer.bounds) {
                        crop_cached_window_layer(&mut layer, clip, frame.scale, mask.is_some())?;
                    }
                    layers.insert(index, (layer, mask));
                }
                PendingLayer::Surface(item) => {
                    let layer = renderer.capture_window_surface(
                        item.node,
                        item.layout,
                        &item.path,
                        item.in_layout,
                        frame,
                    )?;
                    layers.insert(index, (layer, item.mask));
                }
                PendingLayer::ScrollingImages {
                    node,
                    layout,
                    path,
                    in_layout,
                    clip,
                } => {
                    if let Some(batch) = image_batches.next()? {
                        scrolls.push((index, batch));
                        scroll_clips.push(clip);
                    } else {
                        if !node.children.iter().all(passive_content) {
                            return None;
                        }
                        changing_surfaces.push((
                            index,
                            scrolls.len(),
                            PendingSurface {
                                node,
                                layout,
                                path,
                                in_layout,
                                mask: None,
                                live: true,
                                viewport_clip: Some(clip),
                            },
                        ));
                    }
                    skipped += 1;
                }
                PendingLayer::Capsule {
                    bounds,
                    tint,
                    clip,
                    clip_y,
                    mask,
                } => {
                    let parts = renderer.rectangle_batches.window_capsule(
                        (
                            &renderer.instance,
                            &renderer.device,
                            &renderer.queue,
                            renderer.backend,
                        ),
                        bounds,
                        tint,
                        frame.scale,
                        clip_y,
                    )?;
                    layers.splice(
                        index..index,
                        parts.map(|mut layer| {
                            if !contains_rect(clip, layer.bounds) {
                                layer.crop(clip);
                            }
                            (layer, mask)
                        }),
                    );
                    extra += 2;
                }
            }
        }
        let mut live_paints = Vec::new();
        let mut viewport_capture_bytes = 0;
        // Use the normal painter after composition if the surface is disjoint
        // from later native draws. Resolve later surfaces first so a raster
        // inserted here also blocks earlier overlapping surfaces.
        for (rank, (index, preceding_scrolls, item)) in
            changing_surfaces.into_iter().enumerate().rev()
        {
            let bounds = item
                .viewport_clip
                .unwrap_or_else(|| item.layout.bounds.inset(-edge_reach(frame.scale)));
            if scroll_clips[preceding_scrolls..]
                .iter()
                .any(|clip| overlaps(bounds, *clip))
                || layers[index..]
                    .iter()
                    .any(|(layer, _)| overlaps(bounds, layer.bounds))
            {
                let mask = item.mask;
                let layer = if let Some(clip) = item.viewport_clip {
                    let underlay =
                        (rank == 0 && index == 0 && preceding_scrolls == 0).then_some(background);
                    renderer.capture_window_viewport(
                        clip,
                        frame.scale,
                        underlay,
                        &mut viewport_capture_bytes,
                        |renderer| item.paint(renderer, frame),
                    )?
                } else {
                    renderer.capture_window_surface(
                        item.node,
                        item.layout,
                        &item.path,
                        item.in_layout,
                        frame,
                    )?
                };
                layers.insert(index, (layer, mask));
                for (boundary, _) in &mut scrolls[preceding_scrolls..] {
                    *boundary += 1;
                }
            } else {
                live_paints.push(item);
            }
        }
        live_paints.reverse();
        if scrolls.is_empty() {
            mark_redundant_layers(&mut layers, background, frame.scale);
        }
        let mut masks = vec![None; scopes.len()];
        for (layer, scope) in &mut layers {
            let Some(scope) = *scope else { continue };
            if layer.bounds.width <= 0.0 || layer.bounds.height <= 0.0 {
                continue;
            }
            let shapes = scopes[scope].as_ref();
            let needs_mask = |shapes| !inside_clip_interiors(shapes, layer.bounds, frame.scale);
            let samples = match shapes {
                [outer, inner] => [
                    needs_mask(std::slice::from_ref(outer)),
                    needs_mask(std::slice::from_ref(inner)),
                ],
                _ => [needs_mask(shapes), false],
            };
            if samples == [false, false] {
                continue;
            }
            if masks[scope].is_none() {
                masks[scope] = Some(renderer.window_clip_masks(shapes, frame.scale)?);
            }
            // A quad entirely inside one of the two clips only samples
            // the other mask. Quads still share the same material.
            layer.clip_samples = if masks[scope].as_ref()?.second.is_some() {
                samples
            } else {
                [true, false]
            };
        }
        let layers = layers
            .into_iter()
            .map(|(mut layer, scope)| {
                // Keep layers of a clipped scope in the same material. The
                // per-instance flag still skips sampling for interior quads.
                if layer.bounds.width > 0.0 && layer.bounds.height > 0.0 {
                    layer.mask = scope.and_then(|scope| masks[scope].clone());
                }
                layer
            })
            .collect();
        Some(WindowComposition {
            layers,
            scrolls,
            animating,
            live_paints,
        })
    }

    pub(crate) fn plain_window(root: &Node) -> bool {
        root.properties.keys().all(|&name| {
            matches!(
                name,
                "background"
                    | "width"
                    | "height"
                    | "x"
                    | "y"
                    | "opacity"
                    | "enabled"
                    | "visible"
                    | "title"
                    | "default-font"
                    | "default-font-family"
                    | "default-font-size"
                    | "default-font-weight"
                    | "default-font-italic"
                    | "color-scheme"
                    | "accent-color"
                    // Native insets affect the prepared child bounds only.
                    | "__safe-area-left"
                    | "__safe-area-top"
                    | "__safe-area-right"
                    | "__safe-area-bottom"
                    | "min-width"
                    | "min-height"
                    | "max-width"
                    | "max-height"
            )
        })
    }

    pub(crate) fn window_opaque_rectangles(
        root: &Node,
        layout: &LayoutNode,
        scale: f32,
        max_instances: usize,
    ) -> Option<Vec<WindowLayer>> {
        if layout.allows_overflow() || !Self::plain_window(root) {
            return None;
        }
        let mut layers = Vec::new();
        collect_window_rectangles(root, layout, layout.clip, scale, max_instances, &mut layers)?;
        if layers.len() < MIN_INSTANCES {
            return None;
        }
        if layers
            .iter()
            .any(|layer| matches!(layer.source, WindowLayerSource::CoveredSolid { .. }))
        {
            // A rectangle on an exact pixel boundary has full coverage.
            // Submit both kinds in one ordered draw when coverage is needed.
            for layer in &mut layers {
                if let WindowLayerSource::Solid(color) = &layer.source {
                    *layer = WindowLayer::covered_solid(layer.bounds, *color, scale);
                }
            }
        }
        Some(layers)
    }

    pub(crate) fn window_image_quads(
        renderer: &mut Renderer,
        root: &Node,
        layout: &LayoutNode,
        scale: f32,
    ) -> Result<Option<WindowImageBatch>, String> {
        let (group, layout, scrolling) =
            match (root.children.as_slice(), layout.children.as_slice()) {
                ([group], [item])
                    if item.visible && WindowLayers::is_unpainted_viewport(group, item) =>
                {
                    (group, item, true)
                }
                ([group], [item])
                    if item.visible && Renderer::is_unpainted_container(group, item) =>
                {
                    (group, item, false)
                }
                _ => (root, layout, false),
            };
        if !(MIN_IMAGE_INSTANCES..=MAX_IMAGE_INSTANCES).contains(&group.children.len())
            || scale < 1.0
            || !Self::plain_window(root)
            || layout.allows_overflow()
            || layout.child_clip_shape().is_some()
        {
            return Ok(None);
        }
        // A sole transformed child inherits the window's rectangular clip.
        // A positive axis transform preserves it as the local rectangular scissor.
        let transform = CanvasTransform::from_coefficients(layout.world_transform().coefficients())
            .then(xrack_layout::Transform2D::from_coefficients([
                scale, 0.0, 0.0, scale, 0.0, 0.0,
            ]));
        let viewport = if matches!(item_paint(group), ItemPaint::ScrollView) {
            layout.scroll_viewport(xrack_runtime::Orientation::Vertical)
        } else {
            layout.bounds
        };
        let clip = layout.clip.intersect(viewport);
        if !crate::image::supports_quad_transform(transform)
            || !crate::image::quad_edges_are_pixel_aligned(clip, transform)
        {
            return Ok(None);
        }
        if scrolling
            && let Some(batch) =
                renderer.retained_scroll_image_batch(group, layout, transform, clip, scale, &[0])?
        {
            return Ok(Some(batch));
        }
        let Some([sx, sy]) = transform.axis_scales() else {
            return Ok(None);
        };
        let [tx, ty] = transform.translation();
        let mut batch = WindowQuads {
            atlas: None,
            quads: Vec::with_capacity(group.children.len()),
            leading_solids: Vec::new(),
            image_count: 0,
            opacities: Vec::new(),
            fractional_edges: Vec::new(),
            transform,
            clip,
            scale,
        };
        let complete = batch.collect(renderer, group, layout, 8)?;
        renderer.images.flush_batch_uploads(&mut renderer.canvas)?;
        let Some(atlas) = batch.atlas.filter(|_| {
            complete && batch.image_count > 0 && batch.quads.len() >= MIN_IMAGE_INSTANCES
        }) else {
            return Ok(None);
        };
        for quad in &mut batch.quads {
            quad.x0 = quad.x0 * sx + tx;
            quad.x1 = quad.x1 * sx + tx;
            quad.y0 = quad.y0 * sy + ty;
            quad.y1 = quad.y1 * sy + ty;
        }
        Ok(Some(WindowImageBatch::Visible {
            atlas,
            quads: batch.quads,
            image_count: batch.image_count,
            opacities: batch.opacities,
            fractional_edges: batch.fractional_edges,
            scale,
            // the painter composites an isolated image through a hard scissor
            // when its scissor transform is translational.
            hard_clip: sx == 1.0 && sy == 1.0,
        }))
    }

    pub(crate) fn new(renderer: &Renderer, clip: Rect, scale: f32) -> Self {
        Self {
            transform: canvas_transform(&renderer.canvas),
            clip,
            scale,
            viewport_label_masks: false,
            collect_surfaces: false,
            first: None,
            rest: Vec::new(),
        }
    }

    pub(crate) fn reserve(&mut self, count: usize) {
        self.rest.reserve_exact(count.saturating_sub(1));
    }

    pub(crate) fn push(&mut self, item: Primitive<'a>) {
        if self.first.is_none() {
            self.first = Some(item);
        } else {
            self.rest.push(item);
        }
    }

    /// A group that needs its own painter leaves the pending draw order intact.
    pub(crate) fn try_append(&mut self, append: impl FnOnce(&mut Self) -> bool) -> bool {
        let had_first = self.first.is_some();
        let len = self.rest.len();
        if append(self) {
            return true;
        }
        self.rest.truncate(len);
        if !had_first {
            self.first = None;
        }
        false
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    pub(crate) fn submit(&mut self, renderer: &mut Renderer) -> Result<(), String> {
        let Some(first) = self.first.take() else {
            return Ok(());
        };
        debug_assert_eq!(self.transform, canvas_transform(&renderer.canvas));
        if self.rest.is_empty() {
            return renderer.draw_primitive(first);
        }
        let can_batch =
            renderer.display_batching && !renderer.retained_layers.vectors.opacity_passthrough;
        // A mask miss can split the run. Keep small lists on the regular
        // batch path, where splitting often costs an extra draw.
        const MIN_CROPPED_RUNS: usize = 16;
        let crop_glyphs = self.rest.len() + 1 >= MIN_CROPPED_RUNS;
        let image_quads = can_batch && crate::image::supports_quad_transform(self.transform);
        let mut previous = batch_order(&first);
        let mixed = image_quads
            && self.rest.len() >= 3
            && self.rest.iter().any(|item| {
                let order = batch_order(item);
                let interleaved = order < previous;
                previous = order;
                interleaved
            });
        let first = if mixed {
            self.rest.insert(0, first);
            reorder_disjoint(&mut self.rest, self.transform, self.scale);
            None
        } else {
            Some(first)
        };
        let mut items = first.into_iter().chain(self.rest.drain(..)).peekable();
        let mut rectangles = Vec::new();

        while let Some(item) = items.next() {
            match item {
                Primitive::OpacityBackground(background) if can_batch => {
                    rectangles.push(background);
                    while let Some(Primitive::OpacityBackground(next)) = items.peek() {
                        rectangles.push(*next);
                        items.next();
                    }
                    renderer.draw_opacity_backgrounds(&mut rectangles, self.scale);
                }
                Primitive::Rectangle(rectangle) if can_batch => {
                    let rounded = rectangle.rounded();
                    if rectangles.capacity() == 0
                        && matches!(items.peek(), Some(Primitive::Rectangle(_)))
                    {
                        rectangles.reserve_exact(items.size_hint().0.min(256) + 1);
                    }
                    rectangles.push(rectangle);
                    while let Some(Primitive::Rectangle(next)) = items.peek() {
                        if next.rounded() != rounded {
                            break;
                        }
                        rectangles.push(*next);
                        items.next();
                    }
                    renderer.draw_rectangle_batch(&mut rectangles, self.scale, self.clip)?;
                }
                item @ (Primitive::Image { quad: Some(_), .. } | Primitive::Icon { .. })
                    if image_quads =>
                {
                    let order = batch_order(&item);
                    if items.peek().is_none_or(|next| batch_order(next) != order) {
                        renderer.draw_primitive(item)?;
                        continue;
                    }
                    let Some(first) =
                        renderer.prepare_image_quad(&item, self.clip, self.transform)?
                    else {
                        renderer.draw_primitive(item)?;
                        continue;
                    };
                    let mut quads = Vec::new();
                    while let Some(next) = items.peek() {
                        if batch_order(next) != order {
                            break;
                        }
                        let Some(quad) =
                            renderer.prepare_image_quad(next, self.clip, self.transform)?
                        else {
                            break;
                        };
                        if first.0 != quad.0 {
                            break;
                        }
                        quads.push(quad.1);
                        items.next();
                    }
                    renderer.images.flush_batch_uploads(&mut renderer.canvas)?;
                    if quads.is_empty() {
                        renderer.draw_primitive(item)?;
                    } else {
                        quads.insert(0, first.1);
                        renderer.draw_image_batch(first.0, quads);
                    }
                }
                item @ Primitive::Label { .. }
                    if image_quads && matches!(items.peek(), Some(Primitive::Label { .. })) =>
                {
                    renderer.draw_label_batch(
                        item,
                        &mut items,
                        self.transform,
                        self.viewport_label_masks,
                        DEFERRED_LABEL_PASSES,
                    )?;
                }
                item @ Primitive::Text {
                    cell_clip: Some(_), ..
                } if can_batch => {
                    renderer.draw_clipped_text_batch(
                        item,
                        &mut items,
                        self.transform,
                        self.scale,
                        crop_glyphs,
                    )?;
                }
                Primitive::Text {
                    origin,
                    text,
                    paint,
                    cell_clip: None,
                    ..
                } if can_batch => {
                    if !matches!(items.peek(), Some(Primitive::Text { paint: next, cell_clip: None, .. }) if std::ptr::eq(paint, *next))
                    {
                        renderer.draw_primitive(Primitive::Text {
                            origin,
                            text,
                            paint,
                            cell_clip: None,
                            cell_fonts: None,
                        })?;
                        continue;
                    }
                    let mut lines = vec![(origin, text)];
                    while let Some(Primitive::Text {
                        origin,
                        text,
                        paint: next,
                        cell_clip: None,
                        ..
                    }) = items.peek()
                    {
                        if !std::ptr::eq(paint, *next) {
                            break;
                        }
                        lines.push((*origin, *text));
                        items.next();
                    }
                    if !renderer.draw_glyph_batch(&lines, paint, None)? {
                        renderer.draw_text_lines(lines, paint)?;
                    }
                }
                item => renderer.draw_primitive(item)?,
            }
        }
        Ok(())
    }
}

fn collect_window_rectangles(
    parent: &Node,
    layout: &LayoutNode,
    clip: Rect,
    scale: f32,
    max_instances: usize,
    layers: &mut Vec<WindowLayer>,
) -> Option<()> {
    for (_, node, item) in layout.paint_entries(parent) {
        if !item.visible || node.scene_texture_only() {
            continue;
        }
        if let Some(rectangle) = Solid::from_node(node, item, scale) {
            if rectangle.visible() {
                if layers.len() == max_instances
                    || !contains_rect(clip, item.clip.intersect(item.bounds))
                {
                    return None;
                }
                layers.push(rectangle.window_opaque_layer(clip, scale)?);
            }
        } else if Renderer::is_unpainted_group(node, item)
            && !item.allows_overflow()
            && item.child_clip_shape().is_none()
        {
            // Transparent groups add their rectangular clip to child layout.
            // The flattened draw inherits the same window scissor as its parent.
            collect_window_rectangles(node, item, clip, scale, max_instances, layers)?;
        } else {
            return None;
        }
    }
    Some(())
}

pub(crate) fn batch_order(item: &Primitive<'_>) -> usize {
    match item {
        Primitive::Rectangle(rect) => usize::from(rect.rounded()),
        Primitive::OpacityBackground(_) | Primitive::RoundedSurface { .. } => 1,
        Primitive::Image {
            quad: Some(QuadBounds::Antialiased { .. }),
            ..
        } => 3,
        Primitive::Image { quad: Some(_), .. } | Primitive::Icon { .. } => 2,
        Primitive::Image { .. } => 4,
        _ => 5,
    }
}

// An axis-aligned fill or scissor can reach half of the painter's 1/DPI
// antialiasing fringe outside its bounds. Leave room for mask phase rounding.
fn edge_reach(dpi: f32) -> f32 {
    0.5 / dpi + 1.0 / 64.0
}

fn reorder_bounds(item: &Primitive<'_>, transform: CanvasTransform, fringe: f32) -> Option<Rect> {
    let (bounds, antialiased) = match item {
        Primitive::Rectangle(rect) => (rect.square_bounds()?, rect.uses_mask()),
        // A surface clips its own raster, unlike a retained atlas tile. Use
        // the full shape (including the AA fringe) as a conservative barrier.
        Primitive::RoundedSurface { bounds, .. } => (*bounds, true),
        Primitive::Image {
            bounds,
            clip,
            colorize: crate::image_colorize::Colorize::Original,
            ..
        } => (clip.map_or(*bounds, |clip| bounds.intersect(clip)), true),
        Primitive::Icon {
            bounds,
            tint: None,
            enabled: true,
            ..
        } => (*bounds, true),
        Primitive::Label { clip, .. }
        | Primitive::Text {
            cell_clip: Some(clip),
            ..
        } => (*clip, true),
        _ => return None,
    };
    let bounds = transform.map_rect(bounds);
    (bounds.width > 0.0
        && bounds.height > 0.0
        && [bounds.x, bounds.y, bounds.width, bounds.height]
            .into_iter()
            .all(f32::is_finite))
    .then(|| {
        if antialiased {
            sampled_bounds(bounds, fringe)
        } else {
            bounds
        }
    })
}

fn sampled_bounds(bounds: Rect, fringe: f32) -> Rect {
    let bounds = bounds.inset(-fringe);
    // The render target has one sample at the center of each pixel.
    // Intersecting fringes only prevent reordering if they reach the same sample.
    let left = (bounds.x - 0.5).ceil();
    let top = (bounds.y - 0.5).ceil();
    let right = (bounds.x + bounds.width - 0.5).floor() + 1.0;
    let bottom = (bounds.y + bounds.height - 0.5).floor() + 1.0;
    Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
}

fn overlaps(first: Rect, second: Rect) -> bool {
    let overlap = first.intersect(second);
    overlap.width > 0.0 && overlap.height > 0.0
}

#[derive(Default)]
struct PaintRegions {
    bounds: Vec<Rect>,
    earlier_bottom: Option<f32>,
}

impl PaintRegions {
    fn add(&mut self, bounds: Rect) {
        const MAX_REGIONS: usize = 32;
        let at_limit = self.bounds.len() == MAX_REGIONS;
        if let Some(last) = self.bounds.last_mut() {
            let bottom = last.y + last.height;
            if at_limit || bounds.y < bottom && last.y < bounds.y + bounds.height {
                *last = crate::shadow::union(*last, bounds);
                return;
            }
            self.earlier_bottom = Some(self.earlier_bottom.map_or(bottom, |y| y.max(bottom)));
        }
        self.bounds.push(bounds);
    }

    fn overlaps(&self, bounds: Rect) -> bool {
        self.bounds.split_last().is_some_and(|(&latest, earlier)| {
            // In paint order a table usually advances one row at a time.
            // Skip older rows when all of them end above this draw.
            overlaps(latest, bounds)
                || (self.earlier_bottom.is_some_and(|y| y > bounds.y)
                    && earlier.iter().any(|&clip| overlaps(clip, bounds)))
        })
    }

    fn clear(&mut self) {
        self.bounds.clear();
        self.earlier_bottom = None;
    }
}

fn reorder_disjoint(items: &mut [Primitive<'_>], transform: CanvasTransform, dpi: f32) {
    let mut start = 0;
    let mut envelopes: [PaintRegions; 6] = Default::default();
    let mut highest_order = 0;
    let mut mixed = false;
    let fringe = edge_reach(dpi);
    for index in 0..items.len() {
        let order = batch_order(&items[index]);
        let bounds = reorder_bounds(&items[index], transform, fringe);
        // Moving a draw to an earlier batch must cross only disjoint draws.
        // Unknown paint extents and intersections end the sortable segment.
        if bounds.is_none_or(|bounds| {
            envelopes[order + 1..]
                .iter()
                .any(|later| later.overlaps(bounds))
        }) {
            if mixed {
                items[start..index].sort_by_key(batch_order);
            }
            start = index;
            envelopes.iter_mut().for_each(PaintRegions::clear);
            highest_order = 0;
            mixed = false;
        }
        if let Some(bounds) = bounds {
            mixed |= order < highest_order;
            highest_order = highest_order.max(order);
            // Keep disjoint rows separate so their combined bounding box does
            // not cover the empty space in the current row.
            envelopes[order].add(bounds);
        } else {
            start = index + 1;
        }
    }
    if mixed {
        items[start..].sort_by_key(batch_order);
    }
}

#[derive(Default)]
struct GlyphBatch {
    font: Option<FontId>,
    positions: Vec<PositionedGlyph>,
    clips: PaintRegions,
    scissors: Vec<ClippedGlyphBand>,
    // Font size and atlas scale are fixed while collecting one batch.
    glyph_extents: [Option<CachedGlyphExtents>; 32],
}

struct ClippedGlyphBand {
    axis: Orientation,
    clip: Rect,
    positions: Vec<PositionedGlyph>,
    runs: u64,
}

impl ClippedGlyphBand {
    fn mask_edges(&self, scale: f32) -> Option<[f32; 4]> {
        let clip = self.clip.scaled(scale);
        let mut edges = [
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::INFINITY,
        ];
        let axis = match self.axis {
            Orientation::Horizontal => {
                edges[0] = clip.x;
                edges[2] = (self.clip.x + self.clip.width) * scale;
                0
            }
            Orientation::Vertical => {
                edges[1] = clip.y;
                edges[3] = (self.clip.y + self.clip.height) * scale;
                1
            }
        };
        // The other axis already contains the glyph samples. On this
        // axis a scissor ramps over 1/scale device pixels. Rounding the
        // edge is exact when every pixel center is outside that ramp.
        let full_coverage = 0.5 - 0.5 / scale;
        for edge in [axis, axis + 2] {
            let pixel_edge = edges[edge].round();
            if !((edges[edge] - pixel_edge).abs() <= full_coverage) {
                return None;
            }
            edges[edge] = pixel_edge;
        }
        Some(edges)
    }
}

impl GlyphBatch {
    fn clip_band(&mut self, clip: Rect, axis: Orientation, start: usize) {
        let matching = self.scissors.iter().position(|band| {
            band.axis == axis
                && match axis {
                    Orientation::Horizontal => {
                        band.clip.x == clip.x && band.clip.width == clip.width
                    }
                    Orientation::Vertical => {
                        band.clip.y == clip.y && band.clip.height == clip.height
                    }
                }
        });
        let band = if let Some(index) = matching {
            let band = &mut self.scissors[index];
            let bounds = crate::shadow::union(band.clip, clip);
            match axis {
                Orientation::Horizontal => {
                    band.clip.y = bounds.y;
                    band.clip.height = bounds.height;
                }
                Orientation::Vertical => {
                    band.clip.x = bounds.x;
                    band.clip.width = bounds.width;
                }
            }
            band
        } else {
            let index = self.scissors.len();
            self.scissors.push(ClippedGlyphBand {
                axis,
                clip,
                positions: Vec::new(),
                runs: 0,
            });
            &mut self.scissors[index]
        };
        band.positions.extend(self.positions.drain(start..));
        band.runs += 1;
    }
}

#[derive(Clone, Copy)]
struct CachedGlyphExtents {
    font: FontId,
    glyph: u16,
    extents: Option<crate::text::GlyphExtents>,
}

struct LineGlyphBatch {
    font: Option<FontId>,
    positions: Vec<PositionedGlyph>,
    offscreen: Option<OffscreenGlyphs>,
    bottom: f32,
}

impl LineGlyphBatch {
    fn push(&mut self, text: &crate::TextSystem, font: FontId, glyph: PositionedGlyph) -> bool {
        if self.font.is_some_and(|previous| previous != font) {
            return false;
        }
        self.font = Some(font);
        if !self.offscreen.as_mut().is_some_and(|offscreen| {
            offscreen.classify(text, font, &glyph) == GlyphVisibility::RepeatedOffscreen
        }) {
            self.positions.push(glyph);
        }
        true
    }

    fn accept_line(&mut self, top: f32, height: f32, scale: f32) -> bool {
        // The atlas may submit color and alpha glyphs separately.
        if top < self.bottom {
            return false;
        }
        self.bottom = top + height + 1.0 / scale;
        true
    }
}

struct OffscreenGlyphs {
    scale: f32,
    translation_y: f32,
    height: f32,
    size_range: [f32; 2],
    entries: [Option<OffscreenGlyph>; 128],
}

#[derive(Clone, Copy)]
struct OffscreenGlyph {
    font: FontId,
    id: u16,
    vertical_edges: Option<[f32; 2]>,
    empty: bool,
    emitted_phases: u32,
}

#[derive(PartialEq, Eq)]
enum GlyphVisibility {
    PossiblyVisible,
    FirstOffscreen,
    RepeatedOffscreen,
}

impl OffscreenGlyphs {
    fn classify(
        &mut self,
        text: &crate::TextSystem,
        font: FontId,
        glyph: &PositionedGlyph,
    ) -> GlyphVisibility {
        // A quick rejection avoids looking up outlines for visible lines.
        // Actual culling always checks the padded atlas bounds.
        let y = (glyph.y * self.scale).round();
        let target_y = y + self.translation_y;
        // Leave very large coordinates to the atlas, where separate additions
        // can round by more than our one-pixel safety margin.
        if (0.0..=self.height).contains(&target_y)
            || !target_y.is_finite()
            || y.abs().max(self.translation_y.abs()) > 1_048_576.0
        {
            return GlyphVisibility::PossiblyVisible;
        }
        let slot = &mut self.entries[usize::from(glyph.glyph_id) % self.entries.len()];
        if slot.is_none_or(|entry| entry.font != font || entry.id != glyph.glyph_id) {
            let outline = text.outline_glyph(font, glyph.glyph_id);
            *slot = Some(OffscreenGlyph {
                font,
                id: glyph.glyph_id,
                vertical_edges: outline
                    .and_then(|outline| outline.atlas_extents(self.size_range))
                    .map(|extents| {
                        let [_, top, _, bottom] = extents.padded_edges();
                        [top, bottom]
                    }),
                empty: outline.is_some_and(|outline| outline.bounds.is_none()),
                emitted_phases: 0,
            });
        }
        let Some(entry) = slot.as_mut() else {
            return GlyphVisibility::PossiblyVisible;
        };
        if !entry.empty
            && !entry.vertical_edges.is_some_and(|[top, bottom]| {
                y + bottom + self.translation_y < -1.0
                    || y + top + self.translation_y > self.height + 1.0
            })
        {
            return GlyphVisibility::PossiblyVisible;
        }
        // Retain the first offscreen occurrence of an unseen atlas key. Its
        // tile allocation can affect the sampling of visible glyphs.
        let phase = crate::glyph_masks::subpixel_phase((glyph.x * self.scale).fract());
        let mask = 1 << (phase + 10);
        if entry.emitted_phases & mask != 0 {
            return GlyphVisibility::RepeatedOffscreen;
        }
        entry.emitted_phases |= mask;
        GlyphVisibility::FirstOffscreen
    }
}

struct ClippedGlyphLine<'a> {
    origin: Point,
    text: &'a str,
    clip: GlyphClip,
    cell: Option<CellGlyphContext<'a>>,
    label: Option<&'a crate::text::PreparedLabel>,
    shared_scissor: bool,
}

#[derive(Clone, Copy)]
struct GlyphClip {
    logical: Rect,
    pixels: Rect,
    aligned: bool,
}

impl GlyphClip {
    fn project(logical: Rect, transform: CanvasTransform) -> Option<Self> {
        if logical.width <= 0.0 || logical.height <= 0.0 {
            return None;
        }
        // Clipped text batching has already checked for a positive uniform scale.
        let start = transform.map_point(Point {
            x: logical.x,
            y: logical.y,
        });
        let end = transform.map_point(Point {
            x: logical.x + logical.width,
            y: logical.y + logical.height,
        });
        let edges = [start.x, start.y, end.x, end.y];
        if !edges.into_iter().all(f32::is_finite) {
            return None;
        }
        let pixels = if transform.is_identity() {
            logical
        } else {
            Rect::new(start.x, start.y, end.x - start.x, end.y - start.y)
        };
        (pixels.width.is_finite()
            && pixels.height.is_finite()
            && pixels.width > 0.0
            && pixels.height > 0.0)
            .then(|| Self {
                logical,
                pixels,
                aligned: edges.into_iter().all(|edge| edge.fract() == 0.0),
            })
    }
}

#[derive(Clone, Copy)]
struct CellGlyphContext<'a> {
    scale: f32,
    fonts: [usize; 2],
    cell_fonts: Option<&'a crate::text::CellFonts>,
    measurement_paint: &'a OnceCell<Paint>,
}

pub(crate) fn label_tint(node: &Node, layout: &LayoutNode, theme: Palette) -> UiColor {
    if layout.enabled {
        node.color(Prop::COLOR).unwrap_or(theme.text)
    } else {
        theme.disabled_text
    }
}

// Full recordings and one-label replacements must use identical shaping,
// device rounding, clipping and mask lookup.
fn append_label_mask(
    masks: &mut crate::glyph_masks::MaskBatch<'_>,
    text: &crate::TextSystem,
    run: &crate::text::PreparedLabel,
    bounds: Rect,
    r: Rect,
    dpi: f32,
) -> bool {
    let Some((origin, _)) = run.only_line() else {
        return false;
    };
    let origin = Point {
        x: bounds.x + origin.x,
        y: bounds.y + origin.y,
    };
    let edges = [r.x, r.y, r.x + r.width, r.y + r.height];
    let start = masks.quads.len();
    masks.clipped = false;
    if run.visit_glyphs(
        text.context(),
        origin,
        crate::cell_glyphs::measurement_scale(dpi),
        |font, id, x, y| masks.append(font, id, [x, y], edges, text),
    ) != Some(true)
    {
        masks.quads.truncate(start);
        return false;
    }
    true
}

impl Renderer {
    // Cold fallback fonts can split a logical line into several runs.
    // Prime the shared coverage texture without consuming any commands.
    // The normal painter remains available if a glyph cannot be cached.
    pub(super) fn prime_mixed_labels(&mut self, list: &DisplayList<'_>) {
        let mut items = list.first.iter().chain(&list.rest);
        if !items.clone().any(|item|matches!(item,Primitive::Label{node,..} if node.text(Prop::TEXT).is_some_and(|s|!s.is_ascii()))){return;}
        let dpi = list.scale;
        let mut count = 0;
        for item in &mut items {
            let Primitive::Label {
                node,
                bounds,
                direction,
                tint,
                clip,
                ..
            } = item
            else {
                continue;
            };
            let Some(clip) = GlyphClip::project(*clip, list.transform).filter(|c| c.aligned) else {
                continue;
            };
            let run =
                self.text
                    .prepared_label(node, Size::new(bounds.width, bounds.height), *direction);
            let paint = run.paint(color(*tint));
            if paint.font_size() * dpi > 90. || !paint.text_decoration().is_none() {
                continue;
            }
            if let Some(mut masks) = self.glyph_masks.mixed_batch(&mut self.canvas, &paint, dpi)
                && append_label_mask(&mut masks, &self.text, &run, *bounds, clip.pixels, dpi)
            {
                count += 1;
            }
        }
        if self.glyph_masks.has_pending() {
            if count >= 16 {
                self.glyph_masks.prime_shared_phases(&self.text);
            }
            self.glyph_masks.prepare(&mut self.canvas);
        }
    }

    pub(super) fn replacement_label(
        &mut self,
        node: &Node,
        placed: &LayoutNode,
        theme: Palette,
        dpi: f32,
    ) -> Option<(ImageId, Vec<Quad>)> {
        // Mixed-tree edits have already verified that only text changed:
        // style, coverage, direction, and placement still match the old run.
        let bounds = placed.bounds;
        if let Some((paint, run)) = self.text.edited_line(node, bounds.width, dpi) {
            let r = GlyphClip::project(bounds, canvas_transform(&self.canvas))?;
            if !r.aligned || paint.font_size() * dpi > 90. {
                return None;
            }
            let r = r.pixels;
            let edge = [r.x, r.y, r.x + r.width, r.y + r.height];
            let mut masks = self.glyph_masks.clipped_batch(&paint, dpi, true)?;
            let mut glyphs = crate::cell_glyphs::placed_glyphs(
                run.glyphs.into_iter(),
                run.baseline,
                [bounds.x, bounds.y],
                crate::cell_glyphs::measurement_scale(dpi),
            );
            if !glyphs.all(|(font, id, x, y)| masks.append(font, id, [x, y], edge, &self.text)) {
                return None;
            }
            return Some(masks.finish());
        }
        let Primitive::Label {
            bounds,
            direction,
            tint,
            clip,
            ..
        } = self.display_label(node, placed, theme, dpi)?
        else {
            return None;
        };
        let clip = GlyphClip::project(clip, canvas_transform(&self.canvas))?;
        if !clip.aligned {
            return None;
        }
        let run = self
            .text
            .prepared_label(node, Size::new(bounds.width, bounds.height), direction);
        let paint = run.paint(color(tint));
        if paint.font_size() * dpi > 90. || !paint.text_decoration().is_none() {
            return None;
        }
        // The changed label may use a new subpixel phase even when the
        // glyph itself is resident elsewhere. Prepare just those missing
        // tiles before sampling them in the retained run.
        let mut masks = self.glyph_masks.clipped_batch(&paint, dpi, true)?;
        if !append_label_mask(&mut masks, &self.text, &run, bounds, clip.pixels, dpi) {
            return None;
        }
        Some(masks.finish())
    }
}

impl Renderer {
    // On a device-pixel viewport a resident mask can be cropped while
    // projecting its glyph. Avoid the intermediate per-band position lists
    // and second atlas walk. Shared rows may schedule missing masks together.
    // Leave the first unsupported label for the general painter.
    fn draw_resident_labels<'a>(
        &mut self,
        first: &Primitive<'a>,
        rest: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
        transform: CanvasTransform,
    ) -> Result<bool, String> {
        let Primitive::Label {
            node,
            bounds,
            direction,
            scale,
            tint,
            capture_slot: None,
            rounded_clip: None,
            ..
        } = first
        else {
            return Ok(false);
        };
        let dpi = *scale;
        if !matches!(dpi, 1.0 | 2.0 | 4.0) || !crate::has_device_scale(transform, dpi) {
            return Ok(false);
        }
        let text = &self.text;
        let recording = self.mixed_trees.record_ends.is_some();
        let size = Size::new(bounds.width, bounds.height);
        let label = if recording {
            text.prepared_label(node, size, *direction)
        } else if let Some(label) = text.cached_prepared_label(node, size, *direction) {
            label
        } else {
            return Ok(false);
        };
        let paint = label.paint(color(*tint));
        if paint.font_size() * dpi > 90. || !paint.text_decoration().is_none() {
            return Ok(false);
        }
        let scroll = !recording
            && node.has_shared_storage()
            && self.glyph_masks.can_prepare_during_paint(true);
        let Some(mut masks) = self.glyph_masks.clipped_batch(&paint, dpi, scroll) else {
            return Ok(false);
        };
        let mut regions = PaintRegions::default();
        let mut cropped = 0;
        let mut append = |next: &Primitive<'a>| {
            let Primitive::Label {
                node,
                bounds,
                direction,
                scale,
                tint: ink,
                clip,
                capture_slot: None,
                rounded_clip: None,
                ..
            } = next
            else {
                return false;
            };
            if ink != tint || *scale != dpi {
                return false;
            }
            let Some(clip) = GlyphClip::project(*clip, transform) else {
                return false;
            };
            if !clip.aligned || regions.overlaps(clip.pixels) {
                return false;
            }
            // A newly visible row may not have a cached label yet, even
            // though all its glyphs are already resident.
            let run = text.prepared_label(node, Size::new(bounds.width, bounds.height), *direction);
            if run.font != label.font {
                return false;
            }
            let start = masks.quads.len();
            let r = clip.pixels;
            let prepare = |batch: &mut crate::glyph_masks::MaskBatch<'_>| {
                append_label_mask(batch, text, &run, *bounds, r, dpi)
            };
            let ready = if !recording && node.has_shared_storage() {
                masks.scroll_line(&run, *bounds, r, prepare)
            } else {
                prepare(&mut masks)
            };
            if !ready {
                return false;
            }
            if let Some(ends) = &mut self.mixed_trees.record_ends {
                ends.push(masks.quads.len());
            }
            if masks.quads.len() != start {
                regions.add(r);
            }
            cropped += u64::from(masks.clipped);
            true
        };
        if !append(first) || !rest.peek().is_some_and(&mut append) {
            return Ok(false);
        }
        rest.next();
        let mut runs = 2;
        while rest.peek().is_some_and(&mut append) {
            rest.next();
            runs += 1;
        }
        if scroll {
            masks.prime_columns(text);
        }
        self.display_batch_stats.reused_mask_lines += masks.translated;
        let (image, quads) = masks.finish();
        if !quads.is_empty() {
            // Resolve incoming glyphs in one atlas pass while all visible
            // rows can still share their original compact draw.
            if scroll && self.glyph_masks.has_pending() {
                self.glyph_masks.prime_shared_phases(&self.text);
                if !self.glyph_masks.prepare(&mut self.canvas) {
                    return Err("failed to prepare scrolling glyph masks".into());
                }
                self.display_batch_stats.scroll_mask_passes += 1;
            }
            crate::glyph_masks::draw_mask_quads(&mut self.canvas, image, quads, &paint);
            xrack_runtime::update_profile::glyph_batch();
            self.display_batch_stats.glyph_batches += 1;
            self.display_batch_stats.text_runs += runs;
            self.display_batch_stats.clipped_text_runs += cropped;
        }
        Ok(true)
    }

    fn draw_label_batch<'a>(
        &mut self,
        first: Primitive<'a>,
        rest: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
        transform: CanvasTransform,
        viewport_label_masks: bool,
        deferred_passes: usize,
    ) -> Result<(), String> {
        const MAX_DEFERRED_LABELS: usize = 256;
        if viewport_label_masks && self.draw_resident_labels(&first, rest, transform)? {
            return Ok(());
        }
        let Primitive::Label {
            node,
            bounds,
            direction,
            clip,
            rounded_clip: None,
            tint,
            scale: dpi,
            capture_slot,
        } = &first
        else {
            return self.draw_primitive(first);
        };
        let Some([scale, sy]) = transform.axis_scales() else {
            return self.draw_primitive(first);
        };
        // Match the painter's 1/16-step glyph atlas and account for the residual
        // transform when checking the resulting quads in device pixels.
        let atlas_scale = (scale * 16.0 + 0.5).trunc() / 16.0;
        let size = self.text.font_size(node);
        if scale != sy
            || scale < 1.0 / 16.0
            || *dpi < 1.0
            || size * atlas_scale > 90.0
            || !matches!(rest.peek(), Some(Primitive::Label { .. }))
        {
            return self.draw_primitive(first);
        }
        let Some(clip) = GlyphClip::project(*clip, transform) else {
            return self.draw_primitive(first);
        };
        let style = self.text.font_attributes(Some(node));
        let font = self.text.label_font(style, size);
        let cached = |node: &Node, bounds: Rect, direction| {
            self.text
                .cached_prepared_label(node, Size::new(bounds.width, bounds.height), direction)
        };
        let prepare = |node: &Node, bounds: Rect, direction| {
            self.text.prepared_label_with_font(
                node,
                Size::new(bounds.width, bounds.height),
                direction,
                font,
            )
        };
        let first_label = cached(node, *bounds, *direction)
            .filter(|label| label.font == font)
            .unwrap_or_else(|| prepare(node, *bounds, *direction));
        let paint = first_label.paint(color(*tint));
        let append = |label: &crate::text::PreparedLabel,
                      bounds: Rect,
                      clip: GlyphClip,
                      dpi: f32,
                      batch: &mut GlyphBatch| {
            // Glyphs from different lines can overlap, while an atlas batch
            // groups drawing by texture.
            let Some((origin, text)) = label.only_line() else {
                return false;
            };
            self.append_clipped_glyphs(
                ClippedGlyphLine {
                    origin: Point {
                        x: bounds.x + origin.x,
                        y: bounds.y + origin.y,
                    },
                    text,
                    clip,
                    cell: None,
                    label: Some(label),
                    shared_scissor: crate::has_device_scale(transform, dpi),
                },
                &paint,
                transform,
                atlas_scale,
                dpi,
                batch,
            )
        };
        let mut batch = GlyphBatch::default();
        if !append(&first_label, *bounds, clip, *dpi, &mut batch) {
            return self.draw_primitive(first);
        }
        // A cold mask can fall through the resident path after a partial
        // match. Only boundaries of the successful batch are meaningful.
        let mut recorded = self
            .mixed_trees
            .record_ends
            .as_ref()
            .map(|v| Vec::with_capacity(v.capacity()));
        if let Some(ends) = &mut recorded {
            ends.push(batch.positions.len());
        }
        let mut count = 1;
        let mut deferred = Vec::new();
        let mut mixed_styles = false;
        let mut deferred_clips = PaintRegions::default();
        let fringe = edge_reach(*dpi);
        let mut current_slot = *capture_slot;
        while let Some(Primitive::Label {
            node,
            bounds,
            direction,
            clip,
            rounded_clip: None,
            tint: next_tint,
            scale,
            capture_slot,
        }) = rest.peek()
        {
            if current_slot != *capture_slot {
                if current_slot.is_none() || capture_slot.is_none() {
                    break;
                }
                // Captures visit labels in slot order, including deferred
                // labels. Only labels within the current slot can overlap.
                batch.clips.clear();
                deferred_clips.clear();
                current_slot = *capture_slot;
            }
            let Some(clip) = GlyphClip::project(*clip, transform) else {
                break;
            };
            let overlap_bounds =
                (!deferred_clips.bounds.is_empty()).then(|| sampled_bounds(clip.pixels, fringe));
            let cached_label = if *next_tint == *tint {
                cached(node, *bounds, *direction)
            } else {
                None
            };
            let same_style = *next_tint == *tint
                && cached_label.as_ref().map_or_else(
                    || {
                        self.text.font_attributes(Some(node)) == style
                            && self.text.font_size(node) == size
                    },
                    |label| label.font == font,
                );
            if same_style
                && !overlap_bounds.is_some_and(|bounds| deferred_clips.overlaps(bounds))
                && append(
                    &cached_label.unwrap_or_else(|| prepare(node, *bounds, *direction)),
                    *bounds,
                    clip,
                    *scale,
                    &mut batch,
                )
            {
                if let Some(ends) = &mut recorded {
                    ends.push(batch.positions.len());
                }
                rest.next();
                count += 1;
            } else {
                // Keep a clipped label in paint order relative to every later
                // label it can overlap, even if disjoint glyphs can pass it.
                if deferred.len() == MAX_DEFERRED_LABELS {
                    break;
                }
                mixed_styles |= !same_style;
                deferred_clips
                    .add(overlap_bounds.unwrap_or_else(|| sampled_bounds(clip.pixels, fringe)));
                deferred.extend(rest.next());
            }
        }
        self.mixed_trees.record_ends =
            recorded.filter(|_| batch.scissors.is_empty() && deferred.is_empty());
        if count == 1 {
            self.draw_primitive(first)?;
        } else {
            self.draw_positioned_batch(batch, &paint, count, viewport_label_masks.then_some(*dpi))?;
        }
        // Deferred labels retain their order, so a second style can use the
        // same overlap checks. Bound the number of scans for many unique styles.
        if mixed_styles && deferred_passes > 0 && deferred.len() > 1 {
            let mut labels = deferred.into_iter().peekable();
            while let Some(label) = labels.next() {
                self.draw_label_batch(
                    label,
                    &mut labels,
                    transform,
                    viewport_label_masks,
                    deferred_passes - 1,
                )?;
            }
        } else {
            for label in deferred {
                self.draw_primitive(label)?;
            }
        }
        Ok(())
    }

    fn draw_clipped_text_batch<'a>(
        &mut self,
        first: Primitive<'a>,
        rest: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
        transform: CanvasTransform,
        dpi: f32,
        crop_glyphs: bool,
    ) -> Result<(), String> {
        let Primitive::Text {
            origin,
            text,
            paint,
            cell_clip: Some(clip),
            cell_fonts,
        } = first
        else {
            return self.draw_primitive(first);
        };
        let Some([scale, sy]) = transform.axis_scales() else {
            return self.draw_primitive(first);
        };
        let atlas_scale = (scale * 16.0 + 0.5).trunc() / 16.0;
        if cfg!(any(target_os = "android", target_os = "ios"))
            || scale != sy
            || scale < 1.0 / 16.0
            || dpi < 1.0
            || paint.font_size() * atlas_scale > 90.0
            || !paint.text_decoration().is_none()
            || !matches!(rest.peek(), Some(Primitive::Text { paint: next, cell_clip: Some(_), .. }) if std::ptr::eq(paint, *next))
        {
            return self.draw_primitive(first);
        }
        let Some(clip) = GlyphClip::project(clip, transform) else {
            return self.draw_primitive(first);
        };
        let measurement_paint = OnceCell::new();
        let cell = (crate::has_device_scale(transform, dpi)
            && paint.text_align() == xrack_painter::Align::Left
            && paint.text_baseline() == xrack_painter::Baseline::Top
            && paint.letter_spacing() == 0.0)
            .then(|| CellGlyphContext {
                scale: crate::cell_glyphs::measurement_scale(dpi),
                fonts: self.text.registered_font_counts(),
                cell_fonts: cell_fonts.filter(|_| self.cell_shaping_scale(transform).is_some()),
                measurement_paint: &measurement_paint,
            })
            .filter(|cell| cell.scale.is_finite() && cell.scale > 0.0);
        let shared_scissor = crate::has_device_scale(transform, dpi);
        let line = ClippedGlyphLine {
            origin,
            text,
            clip,
            cell,
            label: None,
            shared_scissor,
        };
        if crop_glyphs
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && self.can_cache_on_main_canvas()
            && self.draw_clipped_masks(&line, paint, transform, scale, rest)?
        {
            return Ok(());
        }
        let mut batch = GlyphBatch::default();
        if !self.append_clipped_glyphs(line, paint, transform, atlas_scale, dpi, &mut batch) {
            return self.draw_primitive(first);
        }
        let mut count = 1;
        let mut deferred = Vec::new();
        let mut deferred_clips = PaintRegions::default();
        let fringe = edge_reach(dpi);
        while let Some(Primitive::Text {
            origin,
            text,
            paint: next_paint,
            cell_clip: Some(clip),
            ..
        }) = rest.peek()
        {
            if !std::ptr::eq(paint, *next_paint) {
                break;
            }
            let Some(clip) = GlyphClip::project(*clip, transform) else {
                break;
            };
            let bounds = (!deferred.is_empty()).then(|| sampled_bounds(clip.pixels, fringe));
            if !bounds.is_some_and(|bounds| deferred_clips.overlaps(bounds))
                && self.append_clipped_glyphs(
                    ClippedGlyphLine {
                        origin: *origin,
                        text,
                        clip,
                        cell,
                        label: None,
                        shared_scissor,
                    },
                    paint,
                    transform,
                    atlas_scale,
                    dpi,
                    &mut batch,
                )
            {
                rest.next();
                count += 1;
            } else {
                // A clipped run can keep its own scissor without splitting
                // the batch of later glyphs that cannot overlap it.
                if deferred.len() == 256 {
                    break;
                }
                deferred_clips.add(bounds.unwrap_or_else(|| sampled_bounds(clip.pixels, fringe)));
                deferred.extend(rest.next());
            }
        }
        if count == 1 && (!batch.positions.is_empty() || !batch.scissors.is_empty()) {
            self.draw_primitive(first)?;
        } else if count > 1 {
            self.draw_positioned_batch(batch, paint, count, None)?;
        }
        for item in deferred {
            self.draw_primitive(item)?;
        }
        Ok(())
    }

    fn draw_clipped_masks<'a>(
        &mut self,
        first: &ClippedGlyphLine<'_>,
        paint: &Paint,
        transform: CanvasTransform,
        scale: f32,
        rest: &mut std::iter::Peekable<impl Iterator<Item = Primitive<'a>>>,
    ) -> Result<bool, String> {
        let Some(cell) = first.cell else {
            return Ok(false);
        };
        let portable_cell = cell.cell_fonts.is_some();
        let Some(mut masks) = self.glyph_masks.clipped_batch(paint, scale, portable_cell) else {
            return Ok(false);
        };
        let text_system = &self.text;
        let mut regions = PaintRegions::default();
        let mut cropped = 0;
        let mut append = |origin: Point, text: &str, clip: GlyphClip| {
            // A pixel-aligned clip can be applied to the quad without
            // changing the coverage of any sample the original scissor kept.
            if !clip.aligned || text.len() > 128 || regions.overlaps(clip.pixels) {
                return false;
            }
            let start = masks.quads.len();
            let bounds = clip.pixels;
            let edges = [
                bounds.x,
                bounds.y,
                bounds.x + bounds.width,
                bounds.y + bounds.height,
            ];
            masks.clipped = false;
            if !Self::visit_cell_glyphs(text_system, text, origin, paint, cell, |font, id, x, y| {
                masks.append(font, id, [x, y], edges, text_system)
            }) {
                masks.quads.truncate(start);
                return false;
            }
            cropped += u64::from(masks.clipped);
            if masks.quads.len() != start {
                regions.add(clip.pixels);
            }
            true
        };
        if !append(first.origin, first.text, first.clip) {
            return Ok(false);
        }
        let mut count = 1;
        while let Some(Primitive::Text {
            origin,
            text,
            paint: next_paint,
            cell_clip: Some(clip),
            ..
        }) = rest.peek()
        {
            if !std::ptr::eq(paint, *next_paint)
                || !GlyphClip::project(*clip, transform)
                    .is_some_and(|clip| append(*origin, text, clip))
            {
                break;
            }
            rest.next();
            count += 1;
        }
        let (image, quads) = masks.finish();
        if !quads.is_empty() {
            if self.glyph_masks.can_prepare_during_paint(portable_cell)
                && self.glyph_masks.has_pending()
                && !self.glyph_masks.prepare(&mut self.canvas)
            {
                return Err("failed to rasterize table glyph masks".into());
            }
            crate::glyph_masks::draw_mask_quads(&mut self.canvas, image, quads, paint);
            if count > 1 {
                xrack_runtime::update_profile::glyph_batch();
                self.display_batch_stats.glyph_batches += 1;
                self.display_batch_stats.text_runs += count;
                self.display_batch_stats.clipped_text_runs += cropped;
            }
        }
        Ok(true)
    }

    fn visit_cell_glyphs(
        text_system: &crate::TextSystem,
        text: &str,
        origin: Point,
        paint: &Paint,
        cell: CellGlyphContext<'_>,
        visit: impl FnMut(FontId, u16, f32, f32) -> bool,
    ) -> bool {
        let settings = crate::cell_glyphs::Settings {
            font_size: paint.font_size().to_bits(),
            measurement_scale: cell.scale.to_bits(),
            fonts: cell.fonts,
            cell_fonts: cell.cell_fonts.copied(),
        };
        text_system.cell_glyphs.borrow_mut().visit(
            text,
            settings,
            [origin.x, origin.y],
            || {
                // Measure at the origin in shaping units. Placement can
                // share this cache across both scroll axes.
                let paint = cell
                    .measurement_paint
                    .get_or_init(|| paint.clone().with_font_size(paint.font_size() * cell.scale));
                text_system.measure_cell(text, paint, cell.cell_fonts)
            },
            visit,
        )
    }

    fn draw_positioned_batch(
        &mut self,
        mut batch: GlyphBatch,
        paint: &Paint,
        runs: u64,
        viewport_scale: Option<f32>,
    ) -> Result<(), String> {
        let Some(font) = batch.font else {
            return Ok(());
        };
        let clipped_runs = batch.scissors.iter().map(|band| band.runs).sum::<u64>();
        self.draw_glyph_positions(font, batch.positions, paint, runs - clipped_runs, false)?;
        let mask_scale = viewport_scale.filter(|&scale| {
            matches!(scale, 1.0 | 2.0 | 4.0)
                && crate::has_device_scale(canvas_transform(&self.canvas), scale)
        });
        if let Some(scale) = mask_scale {
            self.draw_pixel_clipped_label_bands(font, &mut batch.scissors, paint, scale)?;
        }
        // Accepted cells occupy disjoint pixel regions. Only the axis on
        // which each run already fits can be widened to span other cells.
        for band in batch.scissors {
            let clip = band.clip;
            self.canvas.save();
            self.canvas
                .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
            // A fallback draw warms the stock atlas. The next frame can
            // batch its masks even when this band contains few glyphs.
            let cache_short_run = mask_scale.is_some_and(|scale| band.mask_edges(scale).is_some());
            let result =
                self.draw_glyph_positions(font, band.positions, paint, band.runs, cache_short_run);
            self.canvas.restore();
            result?;
            if band.runs > 1 {
                self.display_batch_stats.clipped_text_runs += band.runs;
            }
        }
        Ok(())
    }

    fn draw_pixel_clipped_label_bands(
        &mut self,
        font: FontId,
        bands: &mut Vec<ClippedGlyphBand>,
        paint: &Paint,
        scale: f32,
    ) -> Result<(), String> {
        if bands.len() < 2 {
            return Ok(());
        }
        let Some(mut masks) = self.glyph_masks.clipped_batch(paint, scale, false) else {
            return Ok(());
        };
        let mut runs = 0;
        bands.retain(|band| {
            let Some(edges) = band.mask_edges(scale) else {
                return true;
            };
            let start = masks.quads.len();
            if !band.positions.iter().all(|glyph| {
                masks.append(font, glyph.glyph_id, [glyph.x, glyph.y], edges, &self.text)
            }) {
                masks.quads.truncate(start);
                return true;
            }
            runs += band.runs;
            false
        });
        let (image, quads) = masks.finish();
        if quads.is_empty() {
            return Ok(());
        }
        if self.glyph_masks.can_prepare_during_paint(false)
            && self.glyph_masks.has_pending()
            && !self.glyph_masks.prepare(&mut self.canvas)
        {
            return Err("failed to rasterize label glyph masks".into());
        }
        crate::glyph_masks::draw_mask_quads(&mut self.canvas, image, quads, paint);
        if runs > 1 {
            xrack_runtime::update_profile::glyph_batch();
            self.display_batch_stats.glyph_batches += 1;
            self.display_batch_stats.text_runs += runs;
            self.display_batch_stats.clipped_text_runs += runs;
        }
        Ok(())
    }

    fn draw_glyph_positions(
        &mut self,
        font: FontId,
        positions: Vec<PositionedGlyph>,
        paint: &Paint,
        runs: u64,
        cache_short_run: bool,
    ) -> Result<(), String> {
        if positions.is_empty() {
            return Ok(());
        }
        let transform = canvas_transform(&self.canvas);
        let masks = if self.can_cache_on_main_canvas()
            && let Some([scale, sy]) = transform.axis_scales()
            && scale == sy
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && transform.translation() == [0.0, 0.0]
        {
            self.glyph_masks.draw(
                &mut self.canvas,
                &self.text,
                crate::glyph_masks::MaskRun {
                    font,
                    positions: &positions,
                    paint,
                    scale,
                    cache_short_run,
                },
            )
        } else {
            false
        };
        if !masks {
            self.canvas
                .fill_glyph_run(font, &[], positions, paint)
                .map_err(|error| format!("text drawing failed: {error}"))?;
        }
        if runs > 1 {
            xrack_runtime::update_profile::glyph_batch();
            self.display_batch_stats.glyph_batches += 1;
            self.display_batch_stats.text_runs += runs;
        }
        Ok(())
    }

    fn append_clipped_glyphs(
        &self,
        line: ClippedGlyphLine<'_>,
        paint: &Paint,
        transform: CanvasTransform,
        atlas_scale: f32,
        dpi: f32,
        batch: &mut GlyphBatch,
    ) -> bool {
        let GlyphClip {
            logical,
            pixels: clip,
            aligned,
        } = line.clip;
        // At fractional edges the scissor can attenuate samples. Require
        // every sample covered by the padded quads to lie in its interior.
        let interior = if aligned {
            clip
        } else {
            clip.inset(edge_reach(dpi))
        };
        let coverage = if line.shared_scissor && !aligned {
            sampled_bounds(clip, edge_reach(dpi))
        } else {
            clip
        };
        if batch.clips.overlaps(coverage) {
            return false;
        }
        let [tx, ty] = transform.translation();
        let residual = transform.coefficients()[0] / atlas_scale;
        let size_range = crate::text::atlas_size_range(paint.font_size(), atlas_scale);
        let sample_inset = if !aligned && residual == 1.0 && tx.fract() == 0.0 && ty.fract() == 0.0
        {
            // Integer atlas quads only cover pixel centers half a pixel in.
            0.5
        } else {
            0.0
        };
        let mut font = batch.font;
        let start = batch.positions.len();
        let mut scissor_axis = None;
        let fits = (|| {
            let mut add_glyph = |font_id, glyph_id, glyph_x: f32, glyph_y: f32| {
                if font.is_some_and(|id| id != font_id) {
                    return false;
                }
                // The batch contains just one resolved font. Native glyphs
                // need the extra drawing done by TextSystem::fill_text.
                #[cfg(any(target_os = "android", target_os = "ios"))]
                if font.is_none() && self.text.needs_native_glyph_paint(font_id) {
                    return false;
                }
                let index = usize::from(glyph_id) % batch.glyph_extents.len();
                let entry = &mut batch.glyph_extents[index];
                let extents = if let Some(cached) = *entry
                    && cached.font == font_id
                    && cached.glyph == glyph_id
                {
                    cached.extents
                } else {
                    let Some(outline) = self.text.outline_glyph(font_id, glyph_id) else {
                        return false;
                    };
                    let extents = outline.atlas_extents(size_range);
                    *entry = Some(CachedGlyphExtents {
                        font: font_id,
                        glyph: glyph_id,
                        extents,
                    });
                    extents
                };
                let Some(extents) = extents else {
                    return true;
                };
                // Match the atlas's rounded bearings, integer glyph origins,
                // upward-rounded extents and one texel of padding on each side.
                let ox = (glyph_x * atlas_scale).trunc();
                let oy = (glyph_y * atlas_scale).round();
                let x = (ox + extents.min_bearing[0] - 1.0) * residual + tx;
                let y = (oy + extents.min_bearing[1] - 1.0) * residual + ty;
                let right = (ox + extents.max_bearing[0] + extents.size[0] + 1.0) * residual + tx;
                let bottom = (oy + extents.max_bearing[1] + extents.size[1] + 1.0) * residual + ty;
                let fits_x = x + sample_inset >= interior.x
                    && right - sample_inset <= interior.x + interior.width;
                let fits_y = y + sample_inset >= interior.y
                    && bottom - sample_inset <= interior.y + interior.height;
                if !fits_x || !fits_y {
                    // A glyph outside an integer scissor contributes no samples.
                    // Keep a device pixel of clearance for the scissor's fringe.
                    if aligned
                        && (right <= clip.x - 1.0
                            || bottom <= clip.y - 1.0
                            || x >= clip.x + clip.width + 1.0
                            || y >= clip.y + clip.height + 1.0)
                    {
                        return true;
                    }
                    if !line.shared_scissor {
                        return false;
                    }
                    let axis = match (fits_x, fits_y) {
                        (false, true) => Orientation::Horizontal,
                        (true, false) => Orientation::Vertical,
                        _ => return false,
                    };
                    if scissor_axis.is_some_and(|previous| previous != axis) {
                        return false;
                    }
                    scissor_axis = Some(axis);
                }
                font = Some(font_id);
                batch.positions.push(PositionedGlyph {
                    x: glyph_x,
                    y: glyph_y,
                    glyph_id,
                });
                true
            };
            if let Some(mut cell) = line.cell.filter(|_| line.text.len() <= 128) {
                cell.cell_fonts = cell.cell_fonts.filter(|_| line.clip.aligned);
                return Self::visit_cell_glyphs(
                    &self.text,
                    line.text,
                    line.origin,
                    paint,
                    cell,
                    add_glyph,
                );
            }
            if let Some(label) = line.label
                && line.shared_scissor
                && let Some(accepted) = label.visit_glyphs(
                    self.text.context(),
                    line.origin,
                    crate::cell_glyphs::measurement_scale(dpi),
                    &mut add_glyph,
                )
            {
                return accepted;
            }
            self.canvas
                .measure_text(line.origin.x, line.origin.y, line.text, paint)
                .is_ok_and(|metrics| {
                    metrics
                        .glyphs
                        .into_iter()
                        .filter(|glyph| !glyph.c.is_control())
                        .all(|glyph| add_glyph(glyph.font_id, glyph.glyph_id, glyph.x, glyph.y))
                })
        })();
        if fits {
            batch.font = font;
            if batch.positions.len() != start {
                batch.clips.add(coverage);
                if let Some(axis) = scissor_axis {
                    batch.clip_band(logical, axis, start);
                }
            }
        } else {
            batch.positions.truncate(start);
        }
        fits
    }

    pub(crate) fn display_label<'a>(
        &self,
        node: &'a Node,
        layout: &LayoutNode,
        theme: Palette,
        scale: f32,
    ) -> Option<Primitive<'a>> {
        self.display_label_at(node, layout, layout.bounds, layout.clip, theme, scale)
    }

    pub(crate) fn display_label_at<'a>(
        &self,
        node: &'a Node,
        layout: &LayoutNode,
        bounds: Rect,
        clip: Rect,
        theme: Palette,
        scale: f32,
    ) -> Option<Primitive<'a>> {
        if !Self::plain_label_layout(layout) {
            return None;
        }
        let simple = !xrack_layout::uses_label_layout(node);
        if simple
            && (!matches!(item_paint(node), ItemPaint::Text)
                || node.text(Prop::TEXT).is_none_or(|text| {
                    text.is_empty() || text.len() > 128 || text.contains(['\r', '\n', '\t'])
                }))
        {
            return None;
        }
        let tint = self
            .text
            .plain_label_tint(node, || Self::plain_label_node(node))?;
        if simple {
            let label = self.text.prepared_label(
                node,
                Size::new(bounds.width, bounds.height),
                layout.layout_direction_override(),
            );
            if !label.matches_plain_line(&self.text, node.text(Prop::TEXT)?, bounds.width) {
                return None;
            }
        }
        let tint = if layout.enabled {
            tint.unwrap_or(theme.text)
        } else {
            theme.disabled_text
        };
        Some(Primitive::Label {
            node,
            bounds,
            direction: layout.layout_direction_override(),
            clip: clip.intersect(bounds),
            rounded_clip: None,
            tint,
            scale,
            capture_slot: None,
        })
    }

    pub(crate) fn is_plain_label(node: &Node, layout: &LayoutNode) -> bool {
        Self::plain_label_layout(layout) && Self::plain_label_node(node)
    }

    fn plain_label_layout(layout: &LayoutNode) -> bool {
        layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
            && !layout.allows_overflow()
    }

    fn plain_label_node(node: &Node) -> bool {
        node.opacity() == 1.0 && Self::plain_label_content(node)
    }

    pub(crate) fn plain_label_content(node: &Node) -> bool {
        matches!(item_paint(node), ItemPaint::Label | ItemPaint::Text)
            && node.children.is_empty()
            && node.list_view().metrics.is_none()
            && node.properties.keys().all(|name| {
                matches!(
                    *name,
                    "x" | "y"
                        | "width"
                        | "height"
                        | "z"
                        | "visible"
                        | "enabled"
                        | "opacity"
                        | "text"
                        | "color"
                        | "font-family"
                        | "font-size"
                        | "font-weight"
                        | "font-italic"
                        | "wrap"
                        | "overflow"
                        | "max-lines"
                        | "horizontal-alignment"
                        | "vertical-alignment"
                        | "layout-direction"
                        | "min-width"
                        | "min-height"
                        | "max-width"
                        | "max-height"
                        | "preferred-width"
                        | "preferred-height"
                        | "horizontal-stretch"
                        | "vertical-stretch"
                )
            })
    }

    pub(crate) fn paint_label(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        tint: UiColor,
        scale: f32,
    ) -> Result<(), String> {
        self.paint_label_at(
            node,
            layout.bounds,
            layout.layout_direction_override(),
            tint,
            scale,
        )
    }

    pub(crate) fn paint_label_at(
        &mut self,
        node: &Node,
        bounds: Rect,
        direction: Option<LayoutDirection>,
        tint: UiColor,
        scale: f32,
    ) -> Result<(), String> {
        let label =
            self.text
                .prepared_label(node, Size::new(bounds.width, bounds.height), direction);
        let paint = label.paint(color(tint));
        // A scrolling list can interleave backgrounds and short labels, so
        // adjacent labels cannot always be merged. Retain the label's shaped
        // run and place its glyphs at the new row origin on every replay.
        if !cfg!(any(target_os = "android", target_os = "ios"))
            && self.display_batching
            && !self.using_capture_canvas()
            && !self.retained_layers.vectors.opacity_passthrough
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && let Some((offset, line)) = label.only_line()
            && (4..=64).contains(&line.len())
            && line.bytes().all(|b| (b' '..=b'~').contains(&b))
            && paint.text_align() == xrack_painter::Align::Left
            && paint.text_baseline() == xrack_painter::Baseline::Top
            && paint.text_decoration().is_none()
            && paint.letter_spacing() == 0.
            && paint.font_size() * scale <= 90.
            && crate::has_device_scale(canvas_transform(&self.canvas), scale)
        {
            let origin = Point {
                x: bounds.x + offset.x,
                y: bounds.y + offset.y,
            };
            let mut font = None;
            let mut positions = Vec::with_capacity(line.len());
            let placed =
                label.visit_glyphs(self.text.context(), origin, scale, |f, glyph_id, x, y| {
                    if font.is_some_and(|prior| prior != f) {
                        return false;
                    }
                    font = Some(f);
                    positions.push(PositionedGlyph { x, y, glyph_id });
                    true
                });
            if placed == Some(true)
                && let Some(font) = font
            {
                self.canvas
                    .fill_glyph_run(font, &[], positions, &paint)
                    .map_err(|e| format!("text drawing failed: {e}"))?;
                self.display_batch_stats.placed_labels += 1;
                return Ok(());
            }
        }
        let position = (label.lines().len() >= 16
            && !cfg!(any(target_os = "android", target_os = "ios"))
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && self.display_batching
            && !self.using_capture_canvas()
            && !self.glyph_masks.defer_preparation
            && !self.retained_layers.vectors.opacity_passthrough
            && crate::has_device_scale(canvas_transform(&self.canvas), scale))
        .then(|| crate::label_glyphs::Placement {
            origin: [bounds.x.to_bits(), bounds.y.to_bits()],
            scale: scale.to_bits(),
            target_height: self.canvas.height(),
            registered_fonts: self.text.registered_font_counts(),
        });
        let label_batch = position.map(|placement| {
            let reuse = self
                .text
                .label_glyphs
                .borrow_mut()
                .observe_position(&label, placement);
            LabelBatchContext {
                label: &label,
                placement,
                retain_positions: reuse.positioned,
                reuse_unicode: reuse.unicode,
            }
        });
        if let Some(position) = position {
            let drawn = {
                let mut cache = self.text.label_glyphs.borrow_mut();
                if let Some(batch) = cache.positioned(&label, position) {
                    // Replay positioned labels through the same native atlas
                    // as a fresh draw. Baking coverage a second time can drop
                    // faint edges, especially with a translucent text color.
                    Self::submit_label_runs(&mut self.canvas, &batch.runs, &batch.glyphs, &paint)?;
                    Some(batch.lines)
                } else {
                    None
                }
            };
            if let Some(lines) = drawn {
                self.record_label_batch(lines);
                return Ok(());
            }
        }
        let mut lines = label
            .lines()
            .filter(|(_, text)| !text.is_empty())
            .map(|(origin, text)| {
                (
                    Point {
                        x: bounds.x + origin.x,
                        y: bounds.y + origin.y,
                    },
                    text,
                )
            })
            .peekable();
        let Some(first) = lines.next() else {
            return Ok(());
        };
        let batch = self.display_batching
            && !self.retained_layers.vectors.opacity_passthrough
            && lines.peek().is_some();
        let lines = std::iter::once(first).chain(lines);
        if batch {
            let lines: Vec<_> = lines.collect();
            if self.draw_glyph_batch(&lines, &paint, label_batch)? {
                return Ok(());
            }
            return self.draw_text_lines(lines, &paint);
        }
        self.draw_text_lines(lines, &paint)
    }

    fn draw_text_lines<'a>(
        &mut self,
        lines: impl IntoIterator<Item = (Point, &'a str)>,
        paint: &Paint,
    ) -> Result<(), String> {
        for (origin, text) in lines {
            self.draw_primitive(Primitive::Text {
                origin,
                text,
                paint,
                cell_clip: None,
                cell_fonts: None,
            })?;
        }
        Ok(())
    }

    /// Flatten only passive, fully visible list wrappers. A partial row needs
    /// the normal scoped clip and an active row needs its selection chrome.
    pub(crate) fn collect_list_row<'a>(
        &mut self,
        row: &'a Node,
        placed: &'a LayoutNode,
        display: &mut DisplayList<'a>,
        theme: Palette,
        address: Option<RowAddress>,
        index: Option<usize>,
    ) -> bool {
        let Some((address, index)) = address.zip(index) else {
            return self.flatten_list_row(row, placed, display, theme);
        };
        let Some(key) = row.routing_row_key() else {
            return self.flatten_list_row(row, placed, display, theme);
        };
        let Some(index) = index.checked_sub(address.pinned) else {
            return self.flatten_list_row(row, placed, display, theme);
        };
        let Some(position) = address.first.checked_add(index) else {
            return false;
        };
        let Some(view) = self.row_paint.views.get(address.view) else {
            return false;
        };
        if let Some(plan) = view.rows.get(position)
            && plan.key == key
            && plan.replay(row, placed, theme, display)
        {
            self.display_batch_stats.translated_rows += 1;
            return true;
        }
        let before = display.rest.len() + usize::from(display.first.is_some());
        if !self.flatten_list_row(row, placed, display, theme) {
            return false;
        }
        let added = display.rest.len() + usize::from(display.first.is_some()) - before;
        if (1..=32).contains(&added)
            && placed.matches_local_translation(placed)
            && let Some(slot) = self.row_paint.views[address.view].rows.slot_mut(position)
            && let Some(items) = display
                .first
                .iter()
                .chain(&display.rest)
                .skip(before)
                .map(|primitive| RowItem::capture(row, primitive))
                .collect::<Option<Vec<_>>>()
        {
            *slot = Some(Box::new(RowPaint {
                key,
                source: row.snapshot_identity(),
                layout: placed.clone(),
                theme,
                scale: display.scale,
                items,
            }));
        }
        true
    }

    fn flatten_list_row<'a>(
        &self,
        row: &'a Node,
        placed: &'a LayoutNode,
        display: &mut DisplayList<'a>,
        theme: Palette,
    ) -> bool {
        if !matches!(item_paint(row), ItemPaint::ListRow)
            || !row.properties.iter().all(|(&name, value)| {
                matches!(name, "selected" | "current")
                    && !matches!(value, xrack_runtime::Value::Bool(true))
            })
            || placed.bounds.intersect(placed.clip) != placed.bounds
            || !placed.local_transform().is_identity()
            || placed.child_clip_shape().is_some()
            || placed.table_pane_clip().is_some()
            || placed.has_ancestor_clip_chain()
        {
            return false;
        }
        let ([node], [layout]) = (row.children.as_slice(), placed.children.as_slice()) else {
            return false;
        };
        if !layout.visible
            || layout.enabled != placed.enabled
            || node.scene_texture_only()
            || node.is_item_delegate()
        {
            return false;
        }
        if let Some(rect) = crate::rectangle::Solid::from_node(node, layout, display.scale)
            && rect.collect_square(display.clip, display.scale)
        {
            if rect.visible() {
                display.push(Primitive::Rectangle(rect));
            }
            return true;
        }
        if let Some(label) = self.display_label(node, layout, theme, display.scale) {
            display.push(label);
            return true;
        }
        self.collect_group_primitives(node, layout, display, true, theme, 4)
    }

    pub(crate) fn collect_group_primitives<'a>(
        &self,
        node: &'a Node,
        layout: &'a LayoutNode,
        display: &mut DisplayList<'a>,
        square_batch: bool,
        theme: Palette,
        depth: usize,
    ) -> bool {
        if depth == 0 || layout.child_clip_shape().is_some() {
            return false;
        }
        if node.properties.contains_key(Prop::BACKGROUND) {
            // Ordinary cards do not need a separate canvas traversal for
            // each background and label. Preserve the original shape and
            // scissor, including partial rows. try_append rolls everything
            // back if a descendant needs effects or its own paint context.
            if !display.collect_surfaces
                || !square_batch
                || node.is_item_delegate()
                || node.boolean("__canvas-device-coverage", false)
                || layout.has_ancestor_clip_chain()
                || !layout.local_transform().is_identity()
                || layout.table_pane_clip().is_some()
                || layout.scroll.is_some()
                || node.opacity() != 1.0
                || !crate::rectangle::plain_surface(node, layout)
            {
                return false;
            }
            let Some(tint) = node.color(Prop::BACKGROUND) else {
                return false;
            };
            let bounds = layout.bounds;
            let clip = layout.clip.intersect(bounds);
            let radii = xrack_layout::corner_radii(node, bounds);
            if radii == [0.; 4]
                && tint.0 & 255 == 255
                && let Some(fill) = Solid::from_rect(bounds, clip, tint, display.scale)
            {
                display.push(Primitive::Rectangle(fill));
            } else {
                display.push(Primitive::RoundedSurface {
                    bounds,
                    clip,
                    radii,
                    tint: color(tint),
                });
            }
        } else if !Self::is_unpainted_group(node, layout) {
            return false;
        }

        // The child layout already includes this group's rectangular clip.
        // Preserve child paint order and emit nothing unless the group fits.
        layout.paint_entries(node).all(|(path, child, item)| {
            if !item.visible || child.scene_texture_only() {
                return true;
            }
            let primitive = match item_paint(child) {
                ItemPaint::Rectangle if square_batch => {
                    let rect = crate::rectangle::Solid::from_node(child, item, display.scale)
                        .filter(|rect| rect.collect_square(display.clip, display.scale));
                    if rect.is_some_and(|rect| !rect.visible()) {
                        return true;
                    }
                    rect.map(Primitive::Rectangle)
                }
                ItemPaint::Image { animated: false } => self.display_image(
                    child,
                    item,
                    path.in_layout(node),
                    display.scale,
                    display.transform,
                    false,
                ),
                ItemPaint::Text | ItemPaint::Label => {
                    self.display_label(child, item, theme, display.scale)
                }
                _ => None,
            };
            if let Some(primitive) = primitive {
                display.push(primitive);
                return true;
            }
            self.collect_group_primitives(child, item, display, square_batch, theme, depth - 1)
        })
    }

    pub(crate) fn is_unpainted_group(node: &Node, layout: &LayoutNode) -> bool {
        layout.local_transform().is_identity() && Self::is_unpainted_container(node, layout)
    }

    fn is_unpainted_container(node: &Node, layout: &LayoutNode) -> bool {
        node.opacity() == 1.0
            && !node.properties.contains_key(Prop::BACKGROUND)
            && Self::plain_paint_group(node, layout)
    }

    pub(crate) fn plain_paint_group(node: &Node, layout: &LayoutNode) -> bool {
        if !matches!(
            item_paint(node),
            ItemPaint::Rectangle
                | ItemPaint::Container(
                    ContainerPaint::Horizontal | ContainerPaint::Vertical | ContainerPaint::Grid
                )
        ) || layout.table_pane_clip().is_some()
            || layout.scroll.is_some()
            || layout.table.is_some()
            || node.list_view().metrics.is_some()
            || !node.properties.entries().all(|(key, _)| {
                matches!(
                    key.id(),
                    Some(
                        Prop::X
                            | Prop::Y
                            | Prop::WIDTH
                            | Prop::HEIGHT
                            | Prop::Z
                            | Prop::OPACITY
                            | Prop::BACKGROUND
                            | Prop::VISIBLE
                            | Prop::ENABLED
                            | Prop::CLIP
                            | Prop::SPACING
                            | Prop::BORDER_RADIUS
                            | Prop::BORDER_TOP_LEFT_RADIUS
                            | Prop::BORDER_TOP_RIGHT_RADIUS
                            | Prop::BORDER_BOTTOM_RIGHT_RADIUS
                            | Prop::BORDER_BOTTOM_LEFT_RADIUS
                            | Prop::PADDING
                            | Prop::PADDING_LEFT
                            | Prop::PADDING_TOP
                            | Prop::PADDING_RIGHT
                            | Prop::PADDING_BOTTOM
                            | Prop::MIN_WIDTH
                            | Prop::MIN_HEIGHT
                            | Prop::MAX_WIDTH
                            | Prop::MAX_HEIGHT
                            | Prop::HORIZONTAL_STRETCH
                            | Prop::VERTICAL_STRETCH
                            | Prop::HORIZONTAL_ALIGNMENT
                            | Prop::VERTICAL_ALIGNMENT
                            | Prop::LAYOUT_DIRECTION
                            | Prop::TRANSFORM_ORIGIN_X
                            | Prop::TRANSFORM_ORIGIN_Y
                            | Prop::TRANSFORM_SCALE
                            | Prop::TRANSFORM_SCALE_X
                            | Prop::TRANSFORM_SCALE_Y
                            | Prop::TRANSFORM_ROTATION
                    )
                ) || matches!(key.name(), "preferred-width" | "preferred-height")
            })
        {
            return false;
        }
        true
    }

    pub(crate) fn prepare_image_quad(
        &mut self,
        item: &Primitive<'_>,
        clip: Rect,
        transform: CanvasTransform,
    ) -> Result<Option<(ImageId, Quad)>, String> {
        use xrack_layout::ImagePresentation;
        use xrack_runtime::ImageFit;

        let (bounds, coverage, asset, presentation) = match item {
            Primitive::Image {
                bounds,
                asset,
                presentation,
                colorize: crate::image_colorize::Colorize::Original,
                quad: Some(rect),
                ..
            } => (*bounds, *rect, asset, *presentation),
            Primitive::Icon {
                bounds,
                asset,
                enabled: true,
                tint: None,
                ..
            } => (
                *bounds,
                QuadBounds::Aligned(None),
                *asset,
                ImagePresentation::whole(asset.size(), ImageFit::Contain),
            ),
            _ => return Ok(None),
        };
        self.images.batch_quad(
            &self.device,
            &mut self.canvas,
            ImageQuad {
                asset,
                bounds,
                clip,
                coverage,
                rounded_clip: None,
                presentation,
                transform,
            },
        )
    }

    pub(crate) fn draw_image_batch(&mut self, image_id: ImageId, quads: Vec<Quad>) {
        self.draw_image_batch_with_uv_axes(image_id, &quads, &[]);
    }

    pub(crate) fn draw_image_batch_with_uv_axes(
        &mut self,
        image_id: ImageId,
        quads: &[Quad],
        swapped: &[bool],
    ) {
        xrack_runtime::update_profile::quad_batch(quads.len());
        self.display_batch_stats.image_batches += 1;
        self.display_batch_stats.images += quads.len() as u64;
        self.canvas.draw_image_quads(image_id, quads, swapped);
    }

    fn draw_glyph_batch(
        &mut self,
        lines: &[(Point, &str)],
        paint: &Paint,
        label: Option<LabelBatchContext<'_>>,
    ) -> Result<bool, String> {
        // Native mobile font fallbacks and decorators are emitted by the full
        // text painter. Only combine lines whose glyphs can use the same font.
        let transform = canvas_transform(&self.canvas);
        let Some([scale, scale_y]) = transform.axis_scales() else {
            return Ok(false);
        };
        if lines.len() < 2
            || cfg!(any(target_os = "android", target_os = "ios"))
            || !paint.text_decoration().is_none()
            || !scale.is_finite()
            || scale <= 0.0
            || scale_y != scale
            || paint.font_size() * scale > 90.0
        {
            return Ok(false);
        }
        let clipped = lines.len() >= 16
            && matches!(scale, 1.0 | 2.0 | 4.0)
            && !self.using_capture_canvas()
            && !self.glyph_masks.defer_preparation;
        if lines.iter().any(|(_, text)| !text.is_ascii()) {
            if let Some(label) = label
                && clipped
                && paint.text_align() == xrack_painter::Align::Left
                && paint.letter_spacing() == 0.0
            {
                let visible_only = label.label.prefers_visible_glyphs();
                if label.reuse_unicode || visible_only {
                    return self.draw_unicode_label_batch(lines, paint, label, scale, visible_only);
                }
            }
            return Ok(false);
        }
        let new_batch = || LineGlyphBatch {
            font: None,
            positions: Vec::new(),
            bottom: f32::NEG_INFINITY,
            offscreen: clipped.then(|| OffscreenGlyphs {
                scale,
                translation_y: transform.translation()[1],
                height: self.canvas.height() as f32,
                size_range: crate::text::atlas_size_range(paint.font_size(), scale),
                entries: [None; 128],
            }),
        };
        let mut batch = new_batch();
        let mut reused = false;
        if let Some(label) = label
            && clipped
            && paint.text_align() == xrack_painter::Align::Left
            && paint.text_baseline() == xrack_painter::Baseline::Top
            && paint.letter_spacing() == 0.0
            && lines
                .iter()
                .all(|(_, text)| text.bytes().all(|byte| (b' '..=b'~').contains(&byte)))
        {
            let measurement_scale = crate::cell_glyphs::measurement_scale(scale);
            let mut cache = self.text.label_glyphs.borrow_mut();
            cache.select(
                label.label.font,
                measurement_scale,
                label.placement.registered_fonts,
            );
            let word_paint = paint
                .clone()
                .with_font_size(paint.font_size() * measurement_scale);
            reused = lines.iter().all(|(origin, text)| {
                cache
                    .place(
                        self.text.context(),
                        &word_paint,
                        text,
                        *origin,
                        measurement_scale,
                        |font, glyph| batch.push(&self.text, font, glyph),
                    )
                    .is_some_and(|[top, height]| batch.accept_line(top, height, scale))
            });
            if !reused {
                batch = new_batch();
            }
        }
        if !reused {
            for (origin, text) in lines {
                let metrics = self
                    .canvas
                    .measure_text(origin.x, origin.y, text, paint)
                    .map_err(|error| format!("text shaping failed: {error}"))?;
                if !batch.accept_line(metrics.y, metrics.height(), scale) {
                    return Ok(false);
                }
                for glyph in metrics
                    .glyphs
                    .into_iter()
                    .filter(|glyph| !glyph.c.is_control())
                {
                    if !batch.push(
                        &self.text,
                        glyph.font_id,
                        PositionedGlyph {
                            x: glyph.x,
                            y: glyph.y,
                            glyph_id: glyph.glyph_id,
                        },
                    ) {
                        return Ok(false);
                    }
                }
            }
        }
        let Some(font) = batch.font else {
            return Ok(false);
        };
        if self
            .canvas
            .font_variation_axes(font)
            .map_or(true, |axes| !axes.is_empty())
        {
            return Ok(false);
        }
        let line_count = lines.len() as u64;
        if let Some(label) = label
            && reused
            && label.retain_positions
            && batch.positions.capacity() <= crate::label_glyphs::Cache::MAX_POSITIONED_GLYPHS
        {
            self.canvas
                .fill_glyph_run(font, &[], batch.positions.iter().cloned(), paint)
                .map_err(|error| format!("text drawing failed: {error}"))?;
            self.text.label_glyphs.borrow_mut().remember_positioned(
                label.label,
                label.placement,
                vec![crate::label_glyphs::FontRun {
                    font,
                    glyphs: 0..batch.positions.len(),
                }],
                batch.positions,
                line_count,
            );
        } else {
            self.canvas
                .fill_glyph_run(font, &[], batch.positions, paint)
                .map_err(|error| format!("text drawing failed: {error}"))?;
        }
        self.record_label_batch(line_count);
        Ok(true)
    }

    fn draw_unicode_label_batch(
        &mut self,
        lines: &[(Point, &str)],
        paint: &Paint,
        label: LabelBatchContext<'_>,
        scale: f32,
        visible_only: bool,
    ) -> Result<bool, String> {
        use crate::glyph_masks::{OutlineBatch, OutlineRuns};
        use crate::label_glyphs::{BatchScratch, FontRun, UnicodeLabel, UnicodePaint};

        // A batch can seed glyphs for the whole document before retention
        // keeps only the visible runs. Bound this staging area independently
        // of the smaller cache for recurring placements.
        const MAX_BATCH_GLYPHS: usize = 64 * 1024;
        let mut offscreen = OffscreenGlyphs {
            scale,
            translation_y: 0.0,
            height: self.canvas.height() as f32,
            size_range: crate::text::atlas_size_range(paint.font_size(), scale),
            entries: [None; 128],
        };
        let mut atlas_phases = crate::label_glyphs::KnownAtlasPhases::<128>::default();
        let BatchScratch {
            mut runs,
            mut visible_runs,
            mut positions,
        } = std::mem::take(&mut self.label_batch_scratch);
        let (mut batch, priming) = {
            let mut cache = self.text.label_glyphs.borrow_mut();
            let mut shaping = UnicodePaint::new(
                &self.text,
                paint,
                scale,
                offscreen.height,
                label.label,
                !visible_only,
            );
            cache.select(
                label.label.font,
                shaping.measurement_scale,
                label.placement.registered_fonts,
            );
            let indexed_words = shaping.select_word_index(&mut cache, label.label);
            let retained = cache.take_unicode(label.label, label.placement, indexed_words);
            let merge_rows = retained.is_none();
            let mut batch = if let Some(batch) = retained {
                batch
            } else {
                let Some(batch) = UnicodeLabel::measure(
                    &mut cache,
                    label.label,
                    label.placement,
                    lines,
                    &shaping,
                )?
                else {
                    return Ok(false);
                };
                batch
            };
            let mut priming = false;
            let mut previous_rows: Option<[f32; 2]> = None;
            for (slot, (origin, value)) in batch.lines.iter_mut().zip(lines) {
                if shaping.seed_offscreen
                    && let Some(seeds) = slot.take_offscreen_seeds(&shaping, origin.y)
                {
                    // Submit missing atlas glyphs in source order. Their ink
                    // remains outside the target at this exact placement.
                    let mut font = None;
                    let mut start = positions.len();
                    for (next_font, glyph) in seeds.positions(origin.y, shaping.measurement_scale) {
                        if offscreen.classify(&self.text, next_font, &glyph)
                            == GlyphVisibility::RepeatedOffscreen
                        {
                            continue;
                        }
                        if font != Some(next_font) {
                            if let Some(font) = font {
                                runs.push(FontRun {
                                    font,
                                    glyphs: start..positions.len(),
                                });
                            }
                            font = Some(next_font);
                            start = positions.len();
                        }
                        positions.push(glyph);
                    }
                    if let Some(font) = font {
                        runs.push(FontRun {
                            font,
                            glyphs: start..positions.len(),
                        });
                        priming = true;
                        previous_rows = None;
                    }
                    if positions.capacity() > MAX_BATCH_GLYPHS
                        || runs.capacity() > crate::label_glyphs::Cache::MAX_POSITIONED_RUNS
                    {
                        return Ok(false);
                    }
                    continue;
                }
                if slot.still_offscreen(&shaping, origin.y) {
                    continue;
                }
                let Some(line) = slot.shape(&mut cache, &shaping, value)? else {
                    return Ok(false);
                };
                let prime_line = shaping.seed_offscreen && !line.atlas_ready_at(origin.x);
                priming |= prime_line;
                let outside = line.offscreen(origin.y, scale, offscreen.height);
                if !prime_line && outside {
                    continue;
                }
                let rows = if merge_rows {
                    line.ink_rows(origin.y, scale)
                } else {
                    None
                };
                let line_start = positions.len();
                let mut glyphs = line
                    .place(*origin, shaping.measurement_scale, |font, glyph, x| {
                        {
                            // Outside lines only need positions for phases that
                            // still have to seed the painter atlas.
                            !outside
                                || !atlas_phases.contains(font, glyph, x, scale, || {
                                    cache.known_atlas_phases(font, glyph)
                                })
                        }
                    })
                    .peekable();
                // Keep the painter's visual glyph order and per-line font boundaries.
                while let Some(first) = glyphs.next() {
                    let font = first.font;
                    let start = positions.len();
                    let mut visible = false;
                    let mut append = |position: PositionedGlyph| {
                        match offscreen.classify(&self.text, font, &position) {
                            GlyphVisibility::PossiblyVisible => visible = true,
                            GlyphVisibility::FirstOffscreen if prime_line => {}
                            _ => return,
                        }
                        positions.push(position);
                    };
                    append(first.position);
                    while let Some(next) = glyphs.next_if(|next| !next.starts_run) {
                        append(next.position);
                    }
                    if start < positions.len() {
                        let glyphs = start..positions.len();
                        if visible && label.retain_positions {
                            visible_runs.push(FontRun {
                                font,
                                glyphs: glyphs.clone(),
                            });
                        }
                        // The painter groups masks by atlas page within a run.
                        // Combining disjoint rows keeps their paint equivalent
                        // and leaves the glyphs in their original atlas order.
                        let merged = if start == line_start
                            && let Some(([top, bottom], [old_top, old_bottom])) =
                                rows.zip(previous_rows)
                            && (top >= old_bottom || old_top >= bottom)
                            && let Some(previous) = runs.last_mut()
                            && previous.font == font
                            && previous.glyphs.end == start
                        {
                            previous.glyphs.end = glyphs.end;
                            previous_rows = Some([top.min(old_top), bottom.max(old_bottom)]);
                            true
                        } else {
                            previous_rows = rows;
                            false
                        };
                        if !merged {
                            runs.push(FontRun { font, glyphs });
                        }
                    }
                    if positions.capacity() > MAX_BATCH_GLYPHS
                        || runs.capacity() > crate::label_glyphs::Cache::MAX_POSITIONED_RUNS
                    {
                        return Ok(false);
                    }
                }
            }
            (batch, priming)
        };
        // Large glyph repertoires populate the atlas as their glyphs become
        // visible. Other documents can seed unseen runs in the original order.
        let moved_vertically = batch.update_placement(label.placement);
        let masked = if !visible_only
            && moved_vertically
            && batch.allow_outline_masks
            && !priming
            && self.can_cache_on_main_canvas()
        {
            match self.glyph_masks.draw_outline_runs(
                &mut self.canvas,
                &self.text,
                OutlineBatch {
                    runs: &runs,
                    glyphs: &positions,
                    paint,
                    scale,
                    allow_partial: batch.drew_outline_masks,
                },
            )? {
                OutlineRuns::Drawn => {
                    batch.drew_outline_masks = true;
                    true
                }
                OutlineRuns::Fallback => false,
                OutlineRuns::Unsupported => {
                    batch.allow_outline_masks = false;
                    false
                }
            }
        } else {
            false
        };
        if !masked {
            Self::submit_label_runs(&mut self.canvas, &runs, &positions, paint)?;
        }
        let line_count = lines.len() as u64;
        let mut cache = self.text.label_glyphs.borrow_mut();
        if priming {
            cache.remember_atlas_glyphs(&runs, &positions, scale);
        }
        if priming {
            for (line, (origin, _)) in batch.lines.iter().zip(lines) {
                line.remember_atlas_origin(origin.x);
            }
        }
        cache.remember_unicode(batch);
        if label.retain_positions {
            cache.remember_positioned(
                label.label,
                label.placement,
                if priming {
                    std::mem::take(&mut visible_runs)
                } else {
                    std::mem::take(&mut runs)
                },
                std::mem::take(&mut positions),
                line_count,
            );
        }
        drop(cache);
        // Retained batches own the vectors they keep. Recycle the other
        // allocations after recording, including after a native atlas fallback.
        runs.clear();
        visible_runs.clear();
        positions.clear();
        self.label_batch_scratch = BatchScratch {
            runs,
            visible_runs,
            positions,
        };
        self.record_label_batch(line_count);
        Ok(true)
    }

    fn submit_label_runs(
        canvas: &mut crate::Canvas<crate::WGPURenderer>,
        runs: &[crate::label_glyphs::FontRun],
        glyphs: &[PositionedGlyph],
        paint: &Paint,
    ) -> Result<(), String> {
        for run in runs {
            canvas
                .fill_glyph_run(
                    run.font,
                    &[],
                    glyphs[run.glyphs.clone()].iter().cloned(),
                    paint,
                )
                .map_err(|error| format!("text drawing failed: {error}"))?;
        }
        Ok(())
    }

    fn record_label_batch(&mut self, lines: u64) {
        if lines >= 16 {
            self.glyph_masks.request_atlas_pipeline_warmup();
        }
        xrack_runtime::update_profile::glyph_batch();
        self.display_batch_stats.glyph_batches += 1;
        self.display_batch_stats.text_runs += lines;
    }
}

/// Batches emitted by the renderer's display lists, accumulated since creation.
#[derive(Clone, Copy, Debug, Default)]
pub struct DisplayBatchStats {
    pub planned_fill_instances: u64,
    /// Small repeated rectangles replayed with the current layout clips.
    pub replayed_fill_stacks: u64,
    /// New or changed sets of layered rectangle fills.
    pub recorded_fill_stacks: u64,
    /// Pixel-aligned sprite quads retained after validating the source lease.
    pub reused_sprite_quads: u64,
    /// Contiguous image runs emitted in original sprite paint order.
    pub sprite_texture_runs: u64,
    /// Visible tile quads replayed without regenerating geometry or UVs.
    pub reused_tile_quads: u64,
    /// Already decoded map cells, including empty cells reused across a pan.
    pub reused_tile_sources: u64,
    /// Distinct visible cell edits, including inserted and removed tiles.
    pub patched_tile_cells: u64,
    /// Sprite quads rebuilt when their item or geometry changed.
    pub prepared_sprite_quads: u64,
    /// Mixed scopes in which every material run was replayed.
    pub mixed_replays: u64,
    /// Retained source-image and glyph batches drawn independently.
    pub mixed_images: u64,
    pub mixed_labels: u64,
    /// Labels reshaped independently of their neighboring glyphs.
    pub mixed_label_edits: u64,
    /// Atlas passes requested by a text-only update.
    pub mixed_mask_passes: u64,
    /// Leaves whose own inputs changed since the preceding visit.
    pub mixed_dirty_items: u64,
    pub list_rows: u64,
    pub translated_rows: u64,
    /// Labels reusing clipped coverage after validating the atlas and placement.
    pub reused_mask_lines: u64,
    /// Atlas preparation passes for incoming scroll glyphs.
    pub scroll_mask_passes: u64,
    pub placed_labels: u64,
    pub image_batches: u64,
    pub images: u64,
    pub glyph_batches: u64,
    pub text_runs: u64,
    pub clipped_text_runs: u64,
}
