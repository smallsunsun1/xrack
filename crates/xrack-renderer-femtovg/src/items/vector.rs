use crate::brush_paint;
use femtovg::{Canvas, FillRule, LineCap, LineJoin, Paint, Path, renderer::WGPURenderer};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{HashMap, VecDeque, hash_map::RandomState},
    hash::BuildHasher,
};
use xrack_assets::{VectorPath, parse_path, vector_bounds, vector_segments};
use xrack_layout::{Rect, Size, fitted_rect};
use xrack_runtime::{ImageFit, Node, Value, VectorSegment};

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
    if !node.boolean("__canvas-path", false) {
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
    let miter = if coverage.joins && node.text("stroke-line-join").unwrap_or("miter") == "miter" {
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
    let expansion = geometry.stroke * 0.5 * miter.max(cap);
    let ink = coverage.bounds;
    Some(Rect::new(bounds.x + ink.x, bounds.y + ink.y, ink.width, ink.height).inset(-expansion))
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

impl<'a> Geometry<'a> {
    pub(crate) fn for_node(node: &'a Node) -> Option<Self> {
        let commands = node.text("commands")?;
        Some(Self {
            node,
            commands,
            source_geometry: node.vector_path_geometry(commands),
            stroke: node.length("stroke-width").unwrap_or(0.0).max(0.0),
            viewbox: Rect::new(
                node.float("viewbox-x").unwrap_or(0.0),
                node.float("viewbox-y").unwrap_or(0.0),
                node.float("viewbox-width").unwrap_or(0.0),
                node.float("viewbox-height").unwrap_or(0.0),
            ),
            fit: node.image_fit("fit").unwrap_or_default(),
        })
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
                        Some(Value::IntList(values)) => !values.is_empty(),
                        Some(Value::IntModel(values)) => !values.is_empty(),
                        Some(Value::CanvasDashPattern(values)) => !values.is_empty(),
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
        self.build_with(bounds, parse_path)
    }

    fn build_with(
        &self,
        bounds: Rect,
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

/// Keep FemtoVG's paths (and their flattened contours) across repaints.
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
    ) -> Result<(), String> {
        if self.disabled {
            if let Some(path) = geometry.build(bounds)? {
                paint_path(canvas, geometry.node, bounds, geometry.stroke, &path);
            }
            return Ok(());
        }
        let key = geometry.key(&self.hash, bounds);
        if let Some(retained) = self.entries.get(&key)
            && retained.source.matches(geometry)
        {
            paint_path(
                canvas,
                geometry.node,
                bounds,
                geometry.stroke,
                &retained.path,
            );
            return Ok(());
        }
        if let Some(path) = self.build(geometry, bounds)? {
            paint_path(canvas, geometry.node, bounds, geometry.stroke, &path);
            self.retain(key, geometry, path);
        }
        Ok(())
    }

    pub(crate) fn build(
        &mut self,
        geometry: &Geometry<'_>,
        bounds: Rect,
    ) -> Result<Option<Path>, String> {
        geometry.build_with(bounds, |commands| {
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

fn map_segments(
    bounds: Rect,
    fit: ImageFit,
    explicit_viewbox: Rect,
    stroke: f32,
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
        if x.abs() <= 16_000_000.0 && y.abs() <= 16_000_000.0 {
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

fn paint_path(
    canvas: &mut Canvas<WGPURenderer>,
    node: &Node,
    bounds: Rect,
    stroke: f32,
    path: &Path,
) {
    if let Some(mut fill) = brush_paint(node, "fill", bounds, 0.0) {
        if node.boolean("fill-even-odd", false) {
            fill.set_fill_rule(FillRule::EvenOdd);
        }
        fill.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
        canvas.fill_path(path, &fill);
    }
    paint_stroke(canvas, node, bounds, stroke, path);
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
        paint_stroke_with(canvas, node, stroke, path, paint);
    }
}

pub(super) fn paint_stroke_with(
    canvas: &mut Canvas<WGPURenderer>,
    node: &Node,
    stroke: f32,
    path: &Path,
    paint: Paint,
) {
    canvas.stroke_path(path, &stroke_paint(node, stroke, paint));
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
        Some(Value::CanvasDashPattern(values)) => Cow::Borrowed(values),
        Some(Value::IntList(values)) => {
            Cow::Owned(values.iter().map(|&value| value as f32).collect())
        }
        Some(Value::IntModel(model)) => Cow::Owned(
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
