use crate::brush_paint;
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{HashMap, VecDeque, hash_map::RandomState},
    hash::BuildHasher,
};
use xrack_assets::{
    CanvasFillClip, VectorPath, clip_canvas_stroke, parse_canvas_path, parse_path, vector_bounds,
    vector_segments,
};
use xrack_layout::{Rect, Size, fitted_rect};
use xrack_painter::{
    Canvas, ClippedDashSegment, FillRule, LineCap, LineJoin, Paint, Path, Transform2D, Verb,
    renderer::WGPURenderer,
};
use xrack_runtime::{ImageFit, Node, VectorSegment};

pub(super) const DRAWABLE_COORDINATE_LIMIT: f32 = 16_000_000.0;
const CANVAS_CLIP_THRESHOLD: f64 = 1_000_000.0;

const MAX_RETAINED_PATHS: usize = 512;
const MAX_RETAINED_BYTES: usize = 4 * 1024 * 1024;
const MAX_FRAME_SOURCES: usize = 128;
const MAX_FRAME_SOURCE_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy)]
struct CanvasExtent {
    bounds: Rect,
    joins: bool,
}

thread_local! {
    static CANVAS_EXTENTS: RefCell<HashMap<Box<str>, Option<CanvasExtent>>> = RefCell::default();
}

/// Canvas paths use absolute coordinates in a unit-scale viewbox. Use their
/// conservative ink extent when choosing damage, even though the layout item
/// intentionally spans the entire canvas.
pub(crate) fn canvas_path_extent(node: &Node, bounds: Rect) -> Option<Rect> {
    if !node.boolean("__canvas-path", false)
        || node.properties.contains_key("__canvas-projected-stroke")
    {
        return None;
    }
    let geometry = Geometry::for_node(node)?;
    let viewbox = geometry.viewbox;
    if viewbox.x != 0.0
        || viewbox.y != 0.0
        || viewbox.width != bounds.width
        || viewbox.height != bounds.height
        || geometry.commands.len() > 4096
    {
        return None;
    }
    let coverage = CANVAS_EXTENTS.with_borrow_mut(|cache| {
        if let Some(cached) = cache.get(geometry.commands) {
            return *cached;
        }
        let coverage = parse_path(geometry.commands).ok().flatten().map(|path| {
            let [x, y, width, height] = vector_bounds(&path);
            let mut open_segment = false;
            let joins = vector_segments(&path).any(|segment| match segment {
                VectorSegment::MoveTo(_) => {
                    open_segment = false;
                    false
                }
                VectorSegment::Close => open_segment,
                _ => std::mem::replace(&mut open_segment, true),
            });
            CanvasExtent {
                bounds: Rect::new(x, y, width, height),
                joins,
            }
        });
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(geometry.commands.into(), coverage);
        coverage
    })?;
    let expansion = canvas_stroke_reach(node, geometry.stroke, coverage.joins);
    if !expansion.is_finite() {
        return None;
    }
    let ink = coverage.bounds;
    Some(Rect::new(bounds.x + ink.x, bounds.y + ink.y, ink.width, ink.height).inset(-expansion))
}

fn canvas_stroke_reach(node: &Node, stroke: f32, joins: bool) -> f32 {
    let miter = if joins && node.text("stroke-line-join").unwrap_or("miter") == "miter" {
        node.float("stroke-miter-limit")
            .filter(|limit| limit.is_finite() && *limit > 0.0)
            .unwrap_or(10.0)
    } else {
        1.0
    };
    let cap = if node.text("stroke-line-cap") == Some("square") {
        std::f32::consts::SQRT_2
    } else {
        1.0
    };
    stroke * 0.5 * miter.max(cap)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GeometryKey {
    commands: u64,
    dimensions: [u32; 9],
    fit: u8,
}

pub(crate) struct Source {
    commands: Box<str>,
    source_geometry: Option<([f32; 4], Box<[VectorSegment]>)>,
}

impl Source {
    pub(crate) fn matches(&self, path: &Geometry<'_>) -> bool {
        &*self.commands == path.commands
            && self
                .source_geometry
                .as_ref()
                .map(|(bounds, segments)| (*bounds, &**segments))
                == path.source_geometry
    }
}

pub(crate) struct Geometry<'a> {
    pub(crate) node: &'a Node,
    commands: &'a str,
    source_geometry: Option<([f32; 4], &'a [VectorSegment])>,
    viewbox: Rect,
    fit: ImageFit,
    pub(crate) stroke: f32,
}

pub(super) enum CanvasPathInk {
    Shared(Option<Path>),
    Clipped {
        fill: Option<Path>,
        stroke: Option<Path>,
    },
}

impl CanvasPathInk {
    pub(super) fn fill(&self) -> Option<&Path> {
        match self {
            Self::Shared(path) | Self::Clipped { fill: path, .. } => path.as_ref(),
        }
    }

    pub(super) fn stroke(&self) -> Option<&Path> {
        match self {
            Self::Shared(path) | Self::Clipped { stroke: path, .. } => path.as_ref(),
        }
    }

    pub(super) fn has_prepared_dashes(&self) -> bool {
        matches!(self, Self::Clipped { .. })
    }
}

impl<'a> Geometry<'a> {
    pub(crate) fn for_node(node: &'a Node) -> Option<Self> {
        let commands = node.text("commands")?;
        let stroke = if node.boolean("__canvas-path", false)
            && let Some(xrack_runtime::PropertyRef::Length(width)) =
                node.properties.get("stroke-width")
            && (width.0 as f32).is_finite()
        {
            (width.0 as f32).max(0.0)
        } else {
            node.length("stroke-width").unwrap_or(0.0).max(0.0)
        };
        let viewbox = |name| {
            if node.boolean("__canvas-path", false) {
                node.number(name)
                    .map(|value| value as f32)
                    .filter(|value| value.is_finite())
            } else {
                node.float(name)
            }
            .unwrap_or_default()
        };
        Some(Self {
            node,
            commands,
            source_geometry: node.vector_path_geometry(commands),
            stroke,
            viewbox: Rect::new(
                viewbox("viewbox-x"),
                viewbox("viewbox-y"),
                viewbox("viewbox-width"),
                viewbox("viewbox-height"),
            ),
            fit: node.image_fit("fit").unwrap_or_default(),
        })
    }

    pub(super) fn with_commands<'b>(&'b self, commands: &'b str) -> Geometry<'b> {
        Geometry {
            commands,
            source_geometry: None,
            ..*self
        }
    }

    pub(crate) fn key(&self, hash: &RandomState, bounds: Rect) -> GeometryKey {
        GeometryKey {
            commands: hash.hash_one(self.commands),
            dimensions: [
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                self.viewbox.x,
                self.viewbox.y,
                self.viewbox.width,
                self.viewbox.height,
                self.stroke,
            ]
            .map(f32::to_bits),
            fit: self.fit as u8,
        }
    }

    pub(crate) fn source(&self) -> Source {
        Source {
            commands: self.commands.into(),
            source_geometry: self
                .source_geometry
                .map(|(bounds, segments)| (bounds, segments.into())),
        }
    }

    pub(crate) fn source_size(&self) -> usize {
        self.commands.len().saturating_add(
            self.source_geometry
                .map_or(0, |(_, segments)| std::mem::size_of_val(segments)),
        )
    }

    pub(crate) fn has_custom_paint(&self) -> bool {
        self.node.boolean("fill-even-odd", false)
            || self.stroke > 0.0
                && (self
                    .node
                    .text("stroke-line-cap")
                    .is_some_and(|cap| cap != "butt")
                    || self
                        .node
                        .text("stroke-line-join")
                        .is_some_and(|join| join != "miter")
                    || self
                        .node
                        .number("stroke-miter-limit")
                        .is_some_and(|limit| limit != 10.0)
                    || match self.node.properties.get("stroke-dashes") {
                        Some(xrack_runtime::PropertyRef::IntList(values)) => !values.is_empty(),
                        Some(xrack_runtime::PropertyRef::IntModel(values)) => !values.is_empty(),
                        Some(xrack_runtime::PropertyRef::CanvasDashPattern(values)) => {
                            !values.is_empty()
                        }
                        _ => false,
                    })
    }

    pub(crate) fn warrants_mask(&self) -> bool {
        self.commands.len() >= 120
            && self.source_size() <= 32 * 1024
            && self
                .source_geometry
                .is_none_or(|(_, segments)| segments.len() >= 16)
    }

    pub(crate) fn build(&self, bounds: Rect) -> Result<Option<Path>, String> {
        self.build_with(bounds, None, parse_path)
    }

    pub(super) fn checked_canvas_path(
        &self,
        path: Option<Path>,
        transform: Transform2D,
    ) -> Result<Option<Path>, String> {
        if let Some(path) = &path {
            self.check_canvas_path(path, transform)?;
        }
        Ok(path)
    }

    fn check_canvas_path(&self, path: &Path, transform: Transform2D) -> Result<(), String> {
        if !self.node.boolean("__canvas-path", false) {
            return Ok(());
        }
        if path.verbs().any(|verb| match verb {
            Verb::MoveTo(x, y) | Verb::LineTo(x, y) => {
                projected_canvas_coordinate_is_wide(transform, x, y)
            }
            Verb::BezierTo(ax, ay, bx, by, x, y) => [[ax, ay], [bx, by], [x, y]]
                .into_iter()
                .any(|[x, y]| projected_canvas_coordinate_is_wide(transform, x, y)),
            Verb::Close | Verb::Solid | Verb::Hole => false,
        }) {
            return Err("Canvas path requires clipping in drawing space".to_owned());
        }
        if self.stroke > 0.0 && self.node.properties.contains_key("stroke-dashes") {
            let paint = stroke_paint(self.node, self.stroke, Paint::default());
            check_rebased_dash_length(path, paint.line_dash())?;
        }
        Ok(())
    }

    pub(super) fn rebased_canvas_path(
        &self,
        bounds: Rect,
        draw_transform: Transform2D,
        source_target: Rect,
        error: String,
    ) -> Result<CanvasPathInk, String> {
        if !self.node.boolean("__canvas-path", false) {
            return Err(error);
        }
        let viewbox = self.viewbox;
        let [a, b, c, d, _, _] = draw_transform.0;
        let margin = canvas_stroke_reach(self.node, self.stroke, true) * a.hypot(c).max(b.hypot(d));
        let target = source_target.inset(-margin);
        let destination = fitted_rect(
            bounds,
            Size::new(viewbox.width, viewbox.height),
            self.fit,
            [0.5; 2],
        );
        let sx = f64::from(destination.width / viewbox.width);
        let sy = f64::from(destination.height / viewbox.height);
        let placement = xrack_runtime::Transform2D::from_coefficients([
            sx,
            0.0,
            0.0,
            sy,
            f64::from(destination.x) - f64::from(viewbox.x) * sx,
            f64::from(destination.y) - f64::from(viewbox.y) * sy,
        ]);
        let clip = (viewbox.width > 0.0 && viewbox.height > 0.0 && margin.is_finite())
            .then(|| canvas_fill_clip(target, placement, draw_transform));
        let build = |fill_clip| {
            self.build_with(bounds, Some(draw_transform), |commands| {
                parse_canvas_path(
                    commands,
                    |contour| {
                        clip.is_none()
                            || canvas_contour_may_touch(contour, target, draw_transform, |x, y| {
                                [
                                    f64::from(destination.x) + (x - f64::from(viewbox.x)) * sx,
                                    f64::from(destination.y) + (y - f64::from(viewbox.y)) * sy,
                                ]
                            })
                    },
                    fill_clip,
                )
            })
        };
        if self.stroke <= 0.0 {
            return build(clip).map(CanvasPathInk::Shared);
        }

        let paint = stroke_paint(self.node, self.stroke, Paint::default());
        let ordinary = build(None).and_then(|path| self.checked_canvas_path(path, draw_transform));
        let error = match ordinary {
            Ok(path) => return Ok(CanvasPathInk::Shared(path)),
            Err(error) => error,
        };
        let Some(clip) = clip else { return Err(error) };
        let fill = if self.node.properties.contains_key("fill")
            || self.node.properties.contains_key("__canvas-fill-paint")
        {
            build(Some(clip))?
        } else {
            None
        };
        let period = paint
            .line_dash()
            .iter()
            .map(|&length| f64::from(length))
            .sum::<f64>();
        if !period.is_finite() {
            return Err("Canvas stroke dash period is outside the floating-point range".to_owned());
        }
        let contours = clip_canvas_stroke(
            self.commands,
            clip.local_to_device,
            clip.device_bounds,
            placement,
            period,
        )?;
        let mut clipped_dashes = Vec::new();
        let mut outline = Path::new();
        for contour in contours {
            let mut segments = Vec::new();
            let mut previous = false;
            let mut joins_seam = contour.joins_seam;
            for run in contour.runs {
                let Some(path) = map_segments(
                    bounds,
                    self.fit,
                    viewbox,
                    self.stroke,
                    Some(draw_transform),
                    vector_segments(&run.path),
                    || vector_bounds(&run.path),
                )?
                else {
                    previous = false;
                    joins_seam = false;
                    continue;
                };
                append_stroke_run(&mut outline, &path);
                if period > 0.0 {
                    let mut vertices = path.verbs();
                    if let (Some(Verb::MoveTo(x0, y0)), Some(Verb::LineTo(x1, y1))) =
                        (vertices.next(), vertices.next())
                    {
                        segments.push(ClippedDashSegment {
                            endpoints: [[x0, y0], [x1, y1]],
                            length: run.metric_length,
                            phase: run.phase,
                            joins_previous: previous && run.joins_previous,
                        });
                        previous = true;
                    } else {
                        previous = false;
                        joins_seam = false;
                    }
                }
            }
            if !segments.is_empty() {
                clipped_dashes.push((segments, joins_seam));
            }
        }
        if outline.is_empty() {
            return Ok(CanvasPathInk::Clipped { fill, stroke: None });
        }
        check_rebased_dash_length(&outline, paint.line_dash())?;
        let stroke = if period == 0.0 {
            outline
        } else {
            let mut dashed = Path::new();
            for (segments, joins_seam) in clipped_dashes {
                let contour = Path::dashed_clipped_segments(
                    segments,
                    paint.line_dash(),
                    paint.line_dash_offset(),
                    joins_seam,
                );
                append_stroke_run(&mut dashed, &contour);
            }
            dashed
        };
        Ok(CanvasPathInk::Clipped {
            fill,
            stroke: (!stroke.is_empty()).then_some(stroke),
        })
    }

    fn build_with(
        &self,
        bounds: Rect,
        draw_transform: Option<Transform2D>,
        read_source: impl FnOnce(&str) -> Result<Option<VectorPath>, String>,
    ) -> Result<Option<Path>, String> {
        if let Some((extents, segments)) = self.source_geometry {
            if segments.is_empty() {
                return Ok(None);
            }
            return map_segments(
                bounds,
                self.fit,
                self.viewbox,
                self.stroke,
                draw_transform,
                segments.iter().copied(),
                || extents,
            );
        }
        let Some(source) = read_source(self.commands).map_err(|error| {
            format!(
                "invalid Path commands on {}: {error}",
                self.node.element_id().unwrap_or("an anonymous element")
            )
        })?
        else {
            return Ok(None);
        };
        map_segments(
            bounds,
            self.fit,
            self.viewbox,
            self.stroke,
            draw_transform,
            vector_segments(&source),
            || vector_bounds(&source),
        )
    }
}

struct RetainedPath {
    source: Source,
    path: Path,
    bytes: usize,
}

/// Keep the painter's paths (and their flattened contours) across repaints.
#[derive(Default)]
pub(crate) struct Paths {
    hash: RandomState,
    entries: HashMap<GeometryKey, RetainedPath>,
    order: VecDeque<GeometryKey>,
    bytes: usize,
    frame_sources: HashMap<Box<str>, Option<VectorPath>>,
    frame_source_bytes: usize,
    pub(crate) disabled: bool,
}

impl Paths {
    pub(crate) fn begin_frame(&mut self) {
        self.frame_sources.clear();
        self.frame_source_bytes = 0;
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        if enabled == self.disabled {
            *self = Self {
                disabled: !enabled,
                ..Self::default()
            };
        }
    }

    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        geometry: &Geometry<'_>,
        bounds: Rect,
        source_target: Rect,
    ) -> Result<(), String> {
        if self.disabled {
            match geometry
                .build(bounds)
                .and_then(|path| geometry.checked_canvas_path(path, canvas.transform()))
            {
                Ok(Some(path)) => paint_path(canvas, geometry.node, bounds, geometry.stroke, &path),
                Ok(None) => {}
                Err(error) => {
                    let ink = geometry.rebased_canvas_path(
                        bounds,
                        canvas.transform(),
                        source_target,
                        error,
                    )?;
                    paint_rebased_path(canvas, geometry.node, bounds, geometry.stroke, &ink);
                }
            }
            return Ok(());
        }
        let key = geometry.key(&self.hash, bounds);
        if let Some(retained) = self.entries.get(&key)
            && retained.source.matches(geometry)
        {
            match geometry.check_canvas_path(&retained.path, canvas.transform()) {
                Ok(()) => paint_path(
                    canvas,
                    geometry.node,
                    bounds,
                    geometry.stroke,
                    &retained.path,
                ),
                Err(error) => {
                    let ink = geometry.rebased_canvas_path(
                        bounds,
                        canvas.transform(),
                        source_target,
                        error,
                    )?;
                    paint_rebased_path(canvas, geometry.node, bounds, geometry.stroke, &ink);
                }
            }
            return Ok(());
        }
        match self
            .build(geometry, bounds)
            .and_then(|path| geometry.checked_canvas_path(path, canvas.transform()))
        {
            Ok(Some(path)) => {
                paint_path(canvas, geometry.node, bounds, geometry.stroke, &path);
                self.retain(key, geometry, path);
            }
            Ok(None) => {}
            Err(error) => {
                let ink = geometry.rebased_canvas_path(
                    bounds,
                    canvas.transform(),
                    source_target,
                    error,
                )?;
                paint_rebased_path(canvas, geometry.node, bounds, geometry.stroke, &ink);
            }
        }
        Ok(())
    }

    pub(crate) fn build(
        &mut self,
        geometry: &Geometry<'_>,
        bounds: Rect,
    ) -> Result<Option<Path>, String> {
        geometry.build_with(bounds, None, |commands| {
            if let Some(source) = self.frame_sources.get(commands) {
                return Ok(source.clone());
            }
            let source = parse_path(commands)?;
            let bytes = commands.len()
                + source.as_ref().map_or(0, |path| {
                    std::mem::size_of_val(path.points()) + std::mem::size_of_val(path.verbs())
                });
            // Identical commands share coordinates before positions, viewport
            // fitting or stroke widths are applied for each instance.
            if self.frame_sources.len() < MAX_FRAME_SOURCES
                && bytes <= MAX_FRAME_SOURCE_BYTES - self.frame_source_bytes
            {
                self.frame_source_bytes += bytes;
                self.frame_sources.insert(commands.into(), source.clone());
            }
            Ok(source)
        })
    }

    fn retain(&mut self, key: GeometryKey, geometry: &Geometry<'_>, path: Path) {
        let bytes = path.size().saturating_add(geometry.source_size());
        if bytes > MAX_RETAINED_BYTES / 8 {
            return;
        }
        if let Some(replaced) = self.entries.remove(&key) {
            self.bytes -= replaced.bytes;
            self.order.retain(|entry| *entry != key);
        }
        while self.entries.len() >= MAX_RETAINED_PATHS || self.bytes + bytes > MAX_RETAINED_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.bytes -= entry.bytes;
            }
        }
        self.bytes += bytes;
        self.order.push_back(key);
        self.entries.insert(
            key,
            RetainedPath {
                source: geometry.source(),
                path,
                bytes,
            },
        );
    }
}

pub(super) fn projected_canvas_coordinate_is_wide(transform: Transform2D, x: f32, y: f32) -> bool {
    let (x, y) = transform.transform_point(x, y);
    !(f64::from(x.abs()) <= CANVAS_CLIP_THRESHOLD && f64::from(y.abs()) <= CANVAS_CLIP_THRESHOLD)
}

pub(super) fn canvas_fill_clip(
    target: Rect,
    placement: xrack_runtime::Transform2D,
    draw_transform: Transform2D,
) -> CanvasFillClip {
    let [left, top, width, height] =
        [target.x, target.y, target.width, target.height].map(f64::from);
    CanvasFillClip {
        local_to_device: placement.then(xrack_runtime::Transform2D::from_coefficients(
            draw_transform.0.map(f64::from),
        )),
        device_bounds: [left, top, left + width, top + height],
        // Keep large fill contours out of stencil and antialias arithmetic
        // even when their coordinates would still fit in the GPU vertex buffer.
        clip_threshold: CANVAS_CLIP_THRESHOLD,
    }
}

pub(super) fn canvas_contour_may_touch(
    [left, top, right, bottom]: [f64; 4],
    target: Rect,
    transform: Transform2D,
    local: impl Fn(f64, f64) -> [f64; 2],
) -> bool {
    let [a, b, c, d, tx, ty] = transform.0.map(f64::from);
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for x in [left, right] {
        for y in [top, bottom] {
            let [x, y] = local(x, y);
            let projected = [
                a.mul_add(x, c.mul_add(y, tx)),
                b.mul_add(x, d.mul_add(y, ty)),
            ];
            for (axis, value) in projected.into_iter().enumerate() {
                if !value.is_finite() {
                    return true;
                }
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
    }
    // A disjoint contour contributes zero winding everywhere on the target.
    !(max[0] < f64::from(target.x)
        || max[1] < f64::from(target.y)
        || min[0] > f64::from(target.x) + f64::from(target.width)
        || min[1] > f64::from(target.y) + f64::from(target.height))
}

fn map_segments(
    bounds: Rect,
    fit: ImageFit,
    explicit_viewbox: Rect,
    stroke: f32,
    draw_transform: Option<Transform2D>,
    segments: impl Iterator<Item = VectorSegment>,
    extents: impl FnOnce() -> [f32; 4],
) -> Result<Option<Path>, String> {
    let (viewbox, target) = if explicit_viewbox.width > 0.0 && explicit_viewbox.height > 0.0 {
        (explicit_viewbox, bounds)
    } else {
        let [x, y, source_width, source_height] = extents();
        let width = if source_width == 0.0 {
            1.0
        } else {
            source_width
        };
        let height = if source_height == 0.0 {
            1.0
        } else {
            source_height
        };
        (
            // A single horizontal or vertical line still has a useful stroked extent.
            Rect::new(
                x - (width - source_width) * 0.5,
                y - (height - source_height) * 0.5,
                width,
                height,
            ),
            bounds.inset(stroke * 0.5),
        )
    };
    if target.width <= 0.0 || target.height <= 0.0 {
        return Ok(None);
    }
    let destination = fitted_rect(
        target,
        Size::new(viewbox.width, viewbox.height),
        fit,
        [0.5; 2],
    );
    let sx = destination.width / viewbox.width;
    let sy = destination.height / viewbox.height;
    let map = |x: f32, y: f32| {
        let x = destination.x + (x - viewbox.x) * sx;
        let y = destination.y + (y - viewbox.y) * sy;
        let (device_x, device_y) =
            draw_transform.map_or((x, y), |transform| transform.transform_point(x, y));
        if device_x.abs() <= DRAWABLE_COORDINATE_LIMIT
            && device_y.abs() <= DRAWABLE_COORDINATE_LIMIT
        {
            Ok((x, y))
        } else {
            Err("Path coordinates exceed the drawable range after applying the viewbox")
        }
    };

    let mut path = Path::new();
    for segment in segments {
        match segment {
            VectorSegment::MoveTo([x, y]) => {
                let (x, y) = map(x, y)?;
                path.move_to(x, y);
            }
            VectorSegment::LineTo([x, y]) => {
                let (x, y) = map(x, y)?;
                path.line_to(x, y);
            }
            VectorSegment::QuadTo([cx, cy], [x, y]) => {
                let (cx, cy) = map(cx, cy)?;
                let (x, y) = map(x, y)?;
                path.quad_to(cx, cy, x, y);
            }
            VectorSegment::CubicTo([c1x, c1y], [c2x, c2y], [x, y]) => {
                let (c1x, c1y) = map(c1x, c1y)?;
                let (c2x, c2y) = map(c2x, c2y)?;
                let (x, y) = map(x, y)?;
                path.bezier_to(c1x, c1y, c2x, c2y, x, y);
            }
            VectorSegment::Close => path.close(),
        }
    }
    Ok(Some(path))
}

pub(super) fn check_rebased_dash_length(path: &Path, dashes: &[f32]) -> Result<(), String> {
    const TOO_DENSE: &str = "Canvas path dash pattern is too dense in the current transform";
    if dashes.is_empty() {
        return Ok(());
    }
    let shortest_dash = dashes
        .iter()
        .copied()
        .filter(|&dash| dash > f32::EPSILON)
        .reduce(f32::min)
        .ok_or(TOO_DENSE)?;
    // the painter expands dashes before applying the drawing transform. Bound
    // both the generated geometry and the relative error of its f32 cursor.
    // Curve length is at most the length of its control polygon.
    let mut remaining = f64::from(shortest_dash) * 262_144.0;
    let mut current = [0.0_f64; 2];
    let mut start = current;
    let distance = |a: [f64; 2], b: [f64; 2]| {
        let distance = (a[0] - b[0]).hypot(a[1] - b[1]);
        // The backend squares segment deltas in f32.
        if distance > f64::from(f32::MAX).sqrt() {
            f64::INFINITY
        } else {
            distance
        }
    };
    for verb in path.verbs() {
        match verb {
            Verb::MoveTo(x, y) => {
                current = [f64::from(x), f64::from(y)];
                start = current;
            }
            Verb::LineTo(x, y) => {
                let end = [f64::from(x), f64::from(y)];
                remaining -= distance(current, end);
                current = end;
            }
            Verb::BezierTo(x1, y1, x2, y2, x, y) => {
                let control1 = [f64::from(x1), f64::from(y1)];
                let control2 = [f64::from(x2), f64::from(y2)];
                let end = [f64::from(x), f64::from(y)];
                remaining -= distance(current, control1)
                    + distance(control1, control2)
                    + distance(control2, end);
                current = end;
            }
            Verb::Close => {
                remaining -= distance(current, start);
                current = start;
            }
            Verb::Solid | Verb::Hole => {}
        }
        if remaining < 0.0 {
            return Err(TOO_DENSE.into());
        }
    }
    Ok(())
}

fn append_stroke_run(output: &mut Path, path: &Path) {
    for verb in path.verbs() {
        match verb {
            Verb::MoveTo(x, y) => output.move_to(x, y),
            Verb::LineTo(x, y) => output.line_to(x, y),
            Verb::BezierTo(x1, y1, x2, y2, x, y) => output.bezier_to(x1, y1, x2, y2, x, y),
            Verb::Close => output.close(),
            Verb::Solid | Verb::Hole => {}
        }
    }
    for &dot in path.stroke_dots() {
        output.add_stroke_dot(dot);
    }
}

fn paint_rebased_path(
    canvas: &mut Canvas<WGPURenderer>,
    node: &Node,
    bounds: Rect,
    width: f32,
    ink: &CanvasPathInk,
) {
    if let Some(path) = ink.fill() {
        paint_fill(canvas, node, bounds, path);
    }
    if width > 0.0
        && let Some(path) = ink.stroke()
        && let Some(paint) = brush_paint(node, "stroke", bounds, 0.0)
    {
        paint_stroke_with(canvas, node, width, path, paint, ink.has_prepared_dashes());
    }
}

fn paint_path(
    canvas: &mut Canvas<WGPURenderer>,
    node: &Node,
    bounds: Rect,
    stroke: f32,
    path: &Path,
) {
    paint_fill(canvas, node, bounds, path);
    paint_stroke(canvas, node, bounds, stroke, path);
}

fn paint_fill(canvas: &mut Canvas<WGPURenderer>, node: &Node, bounds: Rect, path: &Path) {
    if let Some(mut fill) = brush_paint(node, "fill", bounds, 0.0) {
        if node.boolean("fill-even-odd", false) {
            fill.set_fill_rule(FillRule::EvenOdd);
        }
        fill.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
        canvas.fill_path(path, &fill);
    }
}

pub(super) fn paint_stroke(
    canvas: &mut Canvas<WGPURenderer>,
    node: &Node,
    bounds: Rect,
    stroke: f32,
    path: &Path,
) {
    if stroke > 0.0
        && let Some(paint) = brush_paint(node, "stroke", bounds, 0.0)
    {
        paint_stroke_with(canvas, node, stroke, path, paint, false);
    }
}

pub(super) fn paint_stroke_with(
    canvas: &mut Canvas<WGPURenderer>,
    node: &Node,
    stroke: f32,
    path: &Path,
    paint: Paint,
    prepared_dashes: bool,
) {
    // Large Canvas widths can become small onscreen. Apply the old
    // length limit after accounting for the backend's stroke scale.
    let stroke = if stroke > 1_000_000.0 {
        stroke.min(1_000_000.0 / canvas.transform().average_scale())
    } else {
        stroke
    };
    let mut paint = stroke_paint(node, stroke, paint);
    if prepared_dashes {
        paint.set_line_dash(&[]);
    }
    if node.boolean("__canvas-path", false) && canvas_needs_affine_stroke(canvas.transform()) {
        if let Some(outline) = canvas_stroke_outline(path, &paint, canvas.transform()) {
            paint.set_fill_rule(FillRule::NonZero);
            canvas.fill_path(&outline, &paint);
        }
    } else {
        canvas.stroke_path(path, &paint);
    }
}

pub(super) fn canvas_needs_affine_stroke(transform: Transform2D) -> bool {
    let [a, b, c, d, _, _] = transform.0.map(f64::from);
    let x_squared = a * a + b * b;
    let y_squared = c * c + d * d;
    let tolerance = x_squared.max(y_squared) * (8.0 * f64::from(f32::EPSILON));
    (x_squared - y_squared).abs() > tolerance || (a * c + b * d).abs() > tolerance
}

pub(super) fn canvas_stroke_outline(
    path: &Path,
    paint: &Paint,
    transform: Transform2D,
) -> Option<Path> {
    use resvg::tiny_skia as skia;

    // Expand the pen in authored coordinates. Transforming this outline
    // also transforms the caps and joins and keeps the dash metric local.
    let dashed = (!paint.line_dash().is_empty())
        .then(|| path.dashed(paint.line_dash(), paint.line_dash_offset()));
    let path = dashed.as_ref().unwrap_or(path);
    let mut source = skia::PathBuilder::new();
    for verb in path.verbs() {
        match verb {
            Verb::MoveTo(x, y) => source.move_to(x, y),
            Verb::LineTo(x, y) => source.line_to(x, y),
            Verb::BezierTo(x1, y1, x2, y2, x, y) => source.cubic_to(x1, y1, x2, y2, x, y),
            Verb::Close => source.close(),
            Verb::Solid | Verb::Hole => {}
        }
    }
    let style = skia::Stroke {
        width: paint.line_width(),
        miter_limit: paint.miter_limit(),
        line_cap: match paint.line_cap_start() {
            LineCap::Butt => skia::LineCap::Butt,
            LineCap::Round => skia::LineCap::Round,
            LineCap::Square => skia::LineCap::Square,
        },
        line_join: match paint.line_join() {
            LineJoin::Miter => skia::LineJoin::Miter,
            LineJoin::Round => skia::LineJoin::Round,
            LineJoin::Bevel => skia::LineJoin::Bevel,
        },
        dash: None,
    };
    let [a, b, c, d, _, _] = transform.0;
    let resolution = a.hypot(b).hypot(c.hypot(d)).max(1.0);
    let outline = source
        .finish()
        .and_then(|source| source.stroke(&style, resolution));
    let outline = if path.stroke_dots().is_empty() || style.line_cap == skia::LineCap::Butt {
        outline?
    } else {
        let mut with_dots = skia::PathBuilder::new();
        if let Some(outline) = outline {
            with_dots.push_path(&outline);
        }
        let radius = style.width * 0.5;
        for dot in path.stroke_dots() {
            let [x, y] = dot.position;
            if style.line_cap == skia::LineCap::Round {
                with_dots.push_circle(x, y, radius);
            } else {
                let [dx, dy] = dot.tangent.map(|component| component * radius);
                // Wind the square like the stroked outlines, so overlapping
                // dots and dashes add their coverage under the nonzero rule.
                with_dots.move_to(x - dx + dy, y - dy - dx);
                with_dots.line_to(x + dx + dy, y + dy - dx);
                with_dots.line_to(x + dx - dy, y + dy + dx);
                with_dots.line_to(x - dx - dy, y - dy + dx);
                with_dots.close();
            }
        }
        with_dots.finish()?
    };
    let mut path = Path::new();
    for segment in vector_segments(&outline) {
        match segment {
            VectorSegment::MoveTo([x, y]) => path.move_to(x, y),
            VectorSegment::LineTo([x, y]) => path.line_to(x, y),
            VectorSegment::QuadTo([cx, cy], [x, y]) => path.quad_to(cx, cy, x, y),
            VectorSegment::CubicTo([x1, y1], [x2, y2], [x, y]) => {
                path.bezier_to(x1, y1, x2, y2, x, y);
            }
            VectorSegment::Close => path.close(),
        }
    }
    Some(path)
}

pub(super) fn stroke_paint(node: &Node, stroke: f32, mut paint: Paint) -> Paint {
    paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
    paint.set_line_width(stroke);
    if let Some(cap) = node.text("stroke-line-cap") {
        paint.set_line_cap(match cap {
            "round" => LineCap::Round,
            "square" => LineCap::Square,
            _ => LineCap::Butt,
        });
    }
    if let Some(join) = node.text("stroke-line-join") {
        paint.set_line_join(match join {
            "round" => LineJoin::Round,
            "bevel" => LineJoin::Bevel,
            _ => LineJoin::Miter,
        });
    }
    if let Some(limit) = node
        .float("stroke-miter-limit")
        .filter(|limit| limit.is_finite() && *limit > 0.0)
    {
        paint.set_miter_limit(limit);
    }
    let dashes: Cow<'_, [f32]> = match node.properties.get("stroke-dashes") {
        Some(xrack_runtime::PropertyRef::CanvasDashPattern(values)) => Cow::Borrowed(values),
        Some(xrack_runtime::PropertyRef::IntList(values)) => {
            Cow::Owned(values.iter().map(|&value| value as f32).collect())
        }
        Some(xrack_runtime::PropertyRef::IntModel(model)) => Cow::Owned(
            model
                .snapshot()
                .into_iter()
                .map(|value| value as f32)
                .collect(),
        ),
        _ => Cow::Borrowed(&[]),
    };
    if dashes.iter().any(|&value| value > 0.0)
        && dashes
            .iter()
            .all(|&value| value.is_finite() && value >= 0.0)
    {
        paint.set_line_dash(&dashes);
        paint.set_line_dash_offset(
            node.length("stroke-dash-offset")
                .filter(|offset| offset.is_finite())
                .unwrap_or(0.0),
        );
    }
    paint
}
