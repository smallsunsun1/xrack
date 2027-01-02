//! Adapt retained CustomItem drawings and immediate CustomRender geometry to
//! the same display list. All coordinates are local until replay.
use super::primitive::{Geometry, Primitive, usable_rect};
use crate::{
    ImagePresentation, LayoutNode, Node, Path, Point, Rect, Renderer, canvas_transform, color,
    has_pixel_aligned_scale, image_colorize, rectangle,
};
use xrack_runtime::{Color, CustomItemDrawing, CustomItemRect, ImageAsset, ImageFit, PaintNode};

mod collection;

thread_local! {
    static MATERIALS:std::cell::RefCell<std::collections::BTreeMap<String,xrack_painter::renderer::IndexedShader>>=const{std::cell::RefCell::new(std::collections::BTreeMap::new())};
}

/// Keep this guard alive on the UI thread while using the material.
#[must_use]
pub struct MeshMaterialRegistration(String, std::marker::PhantomData<std::rc::Rc<()>>);
impl Drop for MeshMaterialRegistration {
    fn drop(&mut self) {
        let _ = MATERIALS.try_with(|m| m.borrow_mut().remove(&self.0));
    }
}

pub fn register_mesh_material(
    name: &str,
    source: &str,
) -> Result<MeshMaterialRegistration, String> {
    if name.trim().is_empty() {
        return Err("empty mesh material name".into());
    }
    let hooks = xrack_assets::shader2d::mesh_hooks(source)?;
    let shader = xrack_painter::renderer::IndexedShader::new(
        &hooks,
        xrack_assets::shader2d::validate_mesh_module,
    )?;
    MATERIALS.with(|m| {
        let mut m = m.borrow_mut();
        if m.contains_key(name) {
            return Err(format!("duplicate mesh material {name}"));
        }
        m.insert(name.into(), shader);
        Ok(MeshMaterialRegistration(
            name.into(),
            std::marker::PhantomData,
        ))
    })
}

/// The first operation in a run that could not join a parent rectangle batch.
/// Other operations in the same ordered run do not create extra barriers.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LocalPaintBarriers {
    pub coverage: u64,
    pub panel: u64,
    pub path: u64,
    pub image: u64,
    pub text: u64,
    pub mesh: u64,
    pub group: u64,
}

impl LocalPaintBarriers {
    fn record(&mut self, command: &CustomItemDrawing) {
        use CustomItemDrawing as D;
        let count = match command {
            D::Fill { .. } => &mut self.coverage,
            D::Rectangle(_) => &mut self.panel,
            D::Circles { .. } | D::Polyline { .. } | D::Polygon { .. } => &mut self.path,
            D::Image { .. } => &mut self.image,
            D::Text { .. } | D::MonospaceText { .. } => &mut self.text,
            D::Mesh { .. } => &mut self.mesh,
            D::Parts(_) => &mut self.group,
        };
        *count += 1;
    }
}

/// Cumulative CPU work on this renderer, independent of GPU submissions.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PaintNodeStats {
    pub updates: u64,
    pub reuses: u64,
    pub path_builds: u64,
    /// CPU packing of a new immutable PaintGeometry, independent of GPU eviction.
    pub mesh_builds: u64,
    /// CPU updates derived from a known, previously packed indexed mesh.
    pub mesh_patches: u64,
    /// Input vertices converted into the painter's local format.
    pub packed_vertices: u64,
    /// Mesh commands recorded, including draws sharing a packed geometry.
    pub mesh_draws: u64,
    pub collected_fills: u64,
    pub(crate) opaque_leaves: u64,
    pub solid_patches: u64,
    /// Runs actually recorded or carried forward on a partial item update.
    pub recorded_parts: u64,
    pub reused_parts: u64,
    pub removed_parts: u64,
    /// Full rectangle scans avoided by a cached, device-independent run.
    pub retained_fills: u64,
    pub packed_fills: u64,
    /// Commands that had to leave the parent list for local replay.
    pub local_barriers: u64,
    pub barrier_reasons: LocalPaintBarriers,
    /// Updates recorded before the window damage decision. A subsequent
    /// replay of those commands is a reuse, just like a second renderer.
    pub prepared_updates: u64,
}

impl PaintNodeStats {
    pub(crate) fn record_parts(&mut self, parts: &xrack_runtime::PaintPartList) {
        let stats = parts.stats();
        self.recorded_parts += stats.recorded as u64;
        self.reused_parts += stats.reused as u64;
        self.removed_parts += stats.removed as u64;
    }
}

#[derive(Clone, Copy)]
struct Placement {
    parent: xrack_painter::Transform2D,
    bounds: Rect,
}

pub(super) enum Drawing<'a> {
    Parts(&'a xrack_runtime::PaintPartList),
    Rect(&'a xrack_runtime::RectPaint),
    Mesh(
        &'a xrack_runtime::PaintGeometry,
        &'a xrack_runtime::PaintMaterial,
    ),
    Fill(Rect, Color),
    Circles(&'a PaintNode, usize, &'a [[f32; 3]], Color),
    Shape(&'a [Point], Option<f32>, Color),
    Path(&'a PaintNode, usize, &'a [[f32; 2]], Option<f32>, Color),
    Image(Rect, &'a ImageAsset),
    Text(Point, &'a str, f32, Color, bool),
}

impl<'a> From<&'a Geometry> for Drawing<'a> {
    fn from(geometry: &'a Geometry) -> Self {
        match geometry {
            Geometry::Surface(panel) => Self::Rect(panel),
            Geometry::Rectangle { bounds, color } => Self::Fill(*bounds, *color),
            Geometry::Polyline {
                points,
                width,
                color,
            } => Self::Shape(points, Some(*width), *color),
            Geometry::Polygon { points, color } => Self::Shape(points, None, *color),
            Geometry::Image { bounds, image } => Self::Image(*bounds, image),
            Geometry::Text {
                origin,
                text,
                size,
                color,
            } => Self::Text(*origin, text, *size, *color, false),
        }
    }
}
fn local(bounds: CustomItemRect) -> Rect {
    Rect::new(bounds.x, bounds.y, bounds.width, bounds.height)
}
fn retained(node: &PaintNode) -> impl Iterator<Item = Drawing<'_>> {
    segment(node, 0..node.len())
}

fn segment(node: &PaintNode, range: std::ops::Range<usize>) -> impl Iterator<Item = Drawing<'_>> {
    let start = range.start;
    node.drawings()[range]
        .iter()
        .enumerate()
        .map(move |(i, drawing)| (start + i, drawing))
        .map(move |(index, drawing)| match drawing {
            CustomItemDrawing::Parts(parts) => Drawing::Parts(parts),
            CustomItemDrawing::Rectangle(panel) => Drawing::Rect(panel),
            CustomItemDrawing::Mesh { geometry, material } => Drawing::Mesh(geometry, material),
            CustomItemDrawing::Fill { bounds, color } => Drawing::Fill(local(*bounds), *color),
            CustomItemDrawing::Circles { circles, color } => {
                Drawing::Circles(node, index, circles, *color)
            }
            CustomItemDrawing::Polyline {
                points,
                width,
                color,
            } => Drawing::Path(node, index, points, Some(*width), *color),
            CustomItemDrawing::Polygon { points, color } => {
                Drawing::Path(node, index, points, None, *color)
            }
            CustomItemDrawing::Image { bounds, image } => Drawing::Image(local(*bounds), image),
            CustomItemDrawing::MonospaceText {
                origin: [x, y],
                text,
                size,
                color,
            } => Drawing::Text(Point { x: *x, y: *y }, text, *size, *color, true),
            CustomItemDrawing::Text {
                origin: [x, y],
                text,
                size,
                color,
            } => Drawing::Text(Point { x: *x, y: *y }, text, *size, *color, false),
        })
}

fn build_path(points: &[[f32; 2]], width: Option<f32>) -> Option<Path> {
    if points.len() < if width.is_some() { 2 } else { 3 }
        || width.is_some_and(|w| !w.is_finite() || w <= 0.)
        || !points.iter().flatten().all(|v| v.is_finite())
    {
        return None;
    }
    let mut path = Path::new();
    path.move_to(points[0][0], points[0][1]);
    for &[x, y] in &points[1..] {
        path.line_to(x, y);
    }
    if width.is_none() {
        path.close();
    }
    Some(path)
}
impl Renderer {
    pub fn paint_node_stats(&self) -> PaintNodeStats {
        self.paint_node_stats
    }

    pub(crate) fn plain_native_leaf(node: &Node, layout: &LayoutNode, scale: f32) -> bool {
        let bounds = layout.bounds;
        if !node.children.is_empty()
            || !layout.local_transform().is_identity()
            || layout.has_ancestor_clip_chain()
            || layout.table_pane_clip().is_some()
            || layout.allows_overflow()
            || !usable_rect(bounds)
            || !crate::pixel_aligned(bounds, scale)
            || !node.properties.entries().all(|(key, _)| {
                use xrack_runtime::PropertyId as Prop;
                matches!(
                    key.id(),
                    Some(
                        Prop::IMPLEMENTATION
                            | Prop::DATA
                            | Prop::REVISION
                            | Prop::X
                            | Prop::Y
                            | Prop::WIDTH
                            | Prop::HEIGHT
                            | Prop::VISIBLE
                            | Prop::ENABLED
                            // Native focusability affects routing only. A focus
                            // handler that paints uses the mount's paint revision.
                            | Prop::FOCUSABLE
                            | Prop::Z
                            | Prop::CLIP
                    )
                ) || matches!(
                    key.name(),
                    "__custom-paint-revision"
                        | "__custom-layout-revision"
                        | "__xr-widget-inputs"
                        | "accessible-name"
                )
            })
        {
            return false;
        }
        true
    }

    // A damage region can bypass the canvas only when one opaque command
    // covers the entire item. More complex nodes retain normal ordering.
    pub(crate) fn native_solid(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        scale: f32,
    ) -> Option<[u8; 4]> {
        let definition = node.custom_item()?;
        let b = layout.bounds;
        node.with_custom_item_paint(
            &definition,
            [b.width, b.height],
            layout.enabled,
            scale,
            |paint, reused| {
                self.count_node(reused);
                let [CustomItemDrawing::Fill { bounds, color }] = paint.drawings() else {
                    return None;
                };
                let rect = local(*bounds);
                let area = Rect::new(0., 0., b.width, b.height);
                if color.0 & 255 != 255
                    || !usable_rect(rect)
                    || !crate::pixel_aligned(rect, scale)
                    || rect.intersect(area) != area
                {
                    return None;
                }
                self.paint_node_stats.solid_patches += 1;
                Some(color.0.to_be_bytes())
            },
        )
    }

    // A chain of plain rectangular clips can share its parent's fill batch.
    // Only descend through single-child groups. The prepared leaf clip already
    // contains all of these axis-aligned, device-aligned intersections.
    pub(crate) fn clipped_native_leaf<'a>(
        mut node: &'a Node,
        mut layout: &'a LayoutNode,
        scale: f32,
    ) -> Option<(&'a Node, &'a LayoutNode)> {
        for _ in 0..6 {
            if node.kind == xrack_runtime::ItemKind::CustomItem {
                return Some((node, layout));
            }
            if node.kind != xrack_runtime::ItemKind::Rectangle
                || node.children.len() != 1
                || !node.boolean(xrack_runtime::PropertyId::CLIP, false)
                || !Self::is_unpainted_group(node, layout)
                || layout.child_clip_shape().is_some()
                || layout.has_ancestor_clip_chain()
                || layout.allows_overflow()
                || !crate::pixel_aligned(layout.bounds, scale)
            {
                return None;
            }
            node = node.children.first()?;
            layout = layout.child_at(0)?;
            if !layout.visible || node.scene_texture_only() {
                return None;
            }
        }
        None
    }

    // Join adjacent siblings in the parent display list. Restrict this shortcut
    // to undecorated leaves. Unknown properties keep the normal surface path.
    pub(crate) fn collect_native_leaf(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        scale: f32,
        display: &mut crate::DisplayList<'_>,
    ) -> Result<bool, String> {
        let bounds = layout.bounds;
        if !Self::plain_native_leaf(node, layout, scale) {
            return Ok(false);
        }
        let Some(definition) = node.custom_item() else {
            return Ok(false);
        };
        let clip = layout.clip.intersect(bounds);
        if !usable_rect(clip) || !crate::pixel_aligned(clip, scale) {
            return Ok(false);
        }
        node.with_custom_item_paint(
            &definition,
            [bounds.width, bounds.height],
            layout.enabled,
            scale,
            |paint, reused| {
                // A single full-size fill is common for indicators. Its
                // visible rectangle was already checked above.
                if let [
                    CustomItemDrawing::Fill {
                        bounds: area,
                        color,
                    },
                ] = paint.drawings()
                    && *area == CustomItemRect::new(0., 0., bounds.width, bounds.height)
                {
                    display.push(Primitive::Rectangle(rectangle::Solid::aligned_fill(
                        clip, *color,
                    )));
                    self.count_node(reused);
                    self.paint_node_stats.collected_fills += 1;
                    self.paint_node_stats.opaque_leaves += u64::from(color.0 & 255 == 255);
                    return Ok(true);
                }
                self.count_recording(paint, reused);
                if let Some(parts) = paint.retained_parts() {
                    for part in parts.parts() {
                        if !self.collect_part(part, bounds, clip, scale, display)? {
                            self.collect_commands(part.commands(), bounds, clip, scale, display)?;
                        }
                    }
                } else {
                    self.collect_commands(paint, bounds, clip, scale, display)?;
                }
                Ok(true)
            },
        )
    }

    pub(crate) fn paint_native_item(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        frame: crate::PaintFrame<'_>,
    ) -> Result<(), String> {
        let scale = frame.scale;
        let bounds = layout.bounds;
        let Some(definition) = node.custom_item().filter(|_| usable_rect(bounds)) else {
            return Ok(());
        };
        node.with_custom_item_paint(
            &definition,
            [bounds.width, bounds.height],
            layout.enabled,
            scale,
            |paint, reused| {
                if let Some(damage) = frame.damage
                    && let Some(parts) = paint.retained_parts()
                    && matches!(scale, 1. | 2.)
                    && !self.using_capture_canvas()
                    && layout.world_transform().is_identity()
                    && bounds.intersect(layout.clip) == bounds
                    && Self::plain_native_leaf(node, layout, scale)
                    && self.prepare_part_replay(parts, bounds)
                {
                    self.count_recording(paint, reused);
                    self.replay_part_regions(parts, damage.regions, bounds, scale);
                    return Ok(());
                }
                self.replay_node(paint, reused, bounds, scale)
            },
        )
    }

    pub(super) fn replay_node(
        &mut self,
        paint: &PaintNode,
        reused: bool,
        bounds: Rect,
        scale: f32,
    ) -> Result<(), String> {
        self.count_recording(paint, reused);
        if paint.is_empty() {
            return Ok(());
        }
        self.draw_placed_geometry(retained(paint), bounds, bounds, scale)
    }

    fn count_recording(&mut self, node: &PaintNode, reused: bool) {
        self.count_node(reused);
        if let Some(parts) = node.retained_parts() {
            if reused {
                self.paint_node_stats.reused_parts += parts.parts().len() as u64;
            } else {
                self.paint_node_stats.record_parts(parts);
            }
        }
    }

    fn count_node(&mut self, reused: bool) {
        if reused {
            self.paint_node_stats.reuses += 1;
        } else {
            self.paint_node_stats.updates += 1;
        }
    }

    fn paint_indexed_mesh(
        &mut self,
        geometry: &xrack_runtime::PaintGeometry,
        material: &xrack_runtime::PaintMaterial,
    ) -> Result<(), String> {
        use xrack_painter::renderer::IndexedMesh;
        use xrack_runtime::PaintMaterial;
        let mesh = geometry
            .prepared_with_edits::<Option<IndexedMesh>>(|edits| {
                if let Some(edits) = edits
                    && let Some(old) = edits.previous
                    && let Some(mesh) = old.patched(
                        geometry.vertices().len(),
                        edits.vertices,
                        geometry.shared_indices(),
                        edits.indices,
                        |index| {
                            let v = geometry.vertices()[index];
                            (v.position, v.uv, color(v.color))
                        },
                    )
                {
                    self.paint_node_stats.mesh_patches += 1;
                    self.paint_node_stats.packed_vertices +=
                        edits.vertices.iter().map(|v| v.len() as u64).sum::<u64>();
                    return Some(mesh);
                }
                self.paint_node_stats.mesh_builds += 1;
                self.paint_node_stats.packed_vertices += geometry.vertices().len() as u64;
                IndexedMesh::new(
                    geometry
                        .vertices()
                        .iter()
                        .map(|v| (v.position, v.uv, color(v.color))),
                    geometry.shared_indices(),
                )
                .map(|mesh| mesh.with_family(geometry.stream_id()))
            })
            .and_then(Option::as_ref)
            .ok_or("invalid indexed paint geometry")?;
        let mut shader = None;
        let (start, end, texture) = match material {
            PaintMaterial::Shader {
                name,
                uniforms,
                image,
            } => {
                if !uniforms.iter().all(|f| f.is_finite()) {
                    return Err("non-finite material uniform".into());
                }
                let program = MATERIALS
                    .with(|m| m.borrow().get(name).cloned())
                    .ok_or_else(|| format!("unregistered mesh material {name}"))?;
                shader = Some((program, *uniforms));
                let texture = if let Some(image) = image {
                    let Some(id) =
                        self.images
                            .canvas_pattern(&mut self.canvas, image, [false; 2], false)?
                    else {
                        return Ok(());
                    };
                    Some(id)
                } else {
                    None
                };
                (Color(0xffffffff), Color(0xffffffff), texture)
            }
            PaintMaterial::Solid(tint) => (*tint, *tint, None),
            PaintMaterial::Gradient { start, end } => (*start, *end, None),
            PaintMaterial::Image { image, tint } => {
                let Some(id) =
                    self.images
                        .canvas_pattern(&mut self.canvas, image, [false; 2], false)?
                else {
                    return Ok(());
                };
                (*tint, *tint, Some(id))
            }
        };
        self.canvas.draw_indexed_mesh(
            mesh,
            geometry.index_count(),
            shader,
            color(start),
            color(end),
            texture,
        );
        self.paint_node_stats.mesh_draws += 1;
        Ok(())
    }

    pub(super) fn draw_placed_geometry<'a>(
        &mut self,
        geometry: impl Iterator<Item = Drawing<'a>>,
        bounds: Rect,
        clip: Rect,
        scale: f32,
    ) -> Result<(), String> {
        self.paint_group(clip, 1., |renderer| {
            let parent = renderer.canvas.transform();
            renderer.canvas.translate(bounds.x, bounds.y);
            renderer.draw_local_geometry(geometry, Placement { parent, bounds }, scale)
        })
    }

    fn draw_local_geometry<'a>(
        &mut self,
        geometry: impl Iterator<Item = Drawing<'a>>,
        placement: Placement,
        scale: f32,
    ) -> Result<(), String> {
        let bounds = placement.bounds;
        let local_bounds = Rect::new(0., 0., bounds.width, bounds.height);
        let mut display = crate::DisplayList::new(self, local_bounds, scale);
        let may_batch = !self.rectangle_batches.disabled
            && !self.retained_layers.vectors.opacity_passthrough
            && !self.using_capture_canvas()
            && has_pixel_aligned_scale(canvas_transform(&self.canvas), scale);

        for command in geometry {
            let primitive = match command {
                Drawing::Rect(panel) => {
                    display.submit(self)?;
                    // Compute gradient endpoints and normalize radii in
                    // exactly the same coordinate space as a native panel.
                    self.canvas.save();
                    self.canvas.reset_transform();
                    self.canvas.set_transform(&placement.parent);
                    self.paint_local_panel(panel, bounds);
                    self.canvas.restore();
                    continue;
                }
                Drawing::Parts(parts) => {
                    display.submit(self)?;
                    for part in parts.parts() {
                        self.draw_local_geometry(retained(part.commands()), placement, scale)?;
                    }
                    continue;
                }
                Drawing::Mesh(geometry, material) => {
                    // Finish earlier batched fills before issuing this draw.
                    display.submit(self)?;
                    self.paint_indexed_mesh(geometry, material)?;
                    continue;
                }
                Drawing::Fill(bounds, tint) => {
                    if may_batch
                        && let Some(rectangle) =
                            rectangle::Solid::from_rect(bounds, local_bounds, tint, scale)
                    {
                        display.push(Primitive::Rectangle(rectangle));
                        continue;
                    }
                    Primitive::FillRect(bounds, color(tint))
                }
                Drawing::Circles(node, index, circles, tint) => {
                    let path = node.prepared_path(index, || {
                        self.paint_node_stats.path_builds += 1;
                        let mut path = Path::new();
                        for &[x, y, r] in circles {
                            if x.is_finite() && y.is_finite() && r.is_finite() && r > 0. {
                                path.circle(x, y, r);
                            }
                        }
                        (!path.is_empty()).then_some(path)
                    });
                    Primitive::PreparedShape {
                        path,
                        stroke_width: None,
                        color: color(tint),
                    }
                }
                Drawing::Shape(points, stroke_width, tint) => Primitive::Shape {
                    points,
                    stroke_width,
                    color: color(tint),
                },
                Drawing::Path(node, index, points, stroke_width, tint) => {
                    let path = node.prepared_path(index, || {
                        self.paint_node_stats.path_builds += 1;
                        build_path(points, stroke_width)
                    });
                    Primitive::PreparedShape {
                        path,
                        stroke_width,
                        color: color(tint),
                    }
                }
                Drawing::Image(bounds, image) if usable_rect(bounds) => Primitive::Image {
                    quad: None,
                    bounds,
                    clip: None,
                    asset: image.clone(),
                    presentation: ImagePresentation::whole(image.size(), ImageFit::Fill),
                    colorize: image_colorize::Colorize::Original,
                    scale,
                },
                Drawing::Image(..) => continue,
                Drawing::Text(origin, text, size, tint, mono) => {
                    if size.is_finite()
                        && size > 0.0
                        && origin.x.is_finite()
                        && origin.y.is_finite()
                    {
                        let paint = if mono {
                            self.text.paint_monospace(size, color(tint))
                        } else {
                            self.text.paint(size, color(tint), false)
                        };
                        display.submit(self)?;
                        self.draw_primitive(Primitive::Text {
                            origin,
                            text,
                            paint: &paint,
                            cell_clip: None,
                            cell_fonts: None,
                        })?;
                    }
                    continue;
                }
            };
            display.push(primitive);
        }
        display.submit(self)
    }
}
