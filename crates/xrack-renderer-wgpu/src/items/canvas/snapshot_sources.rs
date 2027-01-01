//! Resolve canvas snapshot sources, inherited fonts, and capture geometry.

use super::*;

pub(super) fn canvas_item_size(node: &Node) -> Option<[f32; 2]> {
    let side = |resolved, requested| {
        node.length(resolved)
            .filter(|side| *side >= 0.0)
            .or_else(|| node.length(requested))
            .map(|side| side.max(0.0))
    };
    Some([
        side("canvas-item-w", "width")?,
        side("canvas-item-h", "height")?,
    ])
}

fn measured_canvas_item_size(node: &Node) -> Option<[f32; 2]> {
    let size = [node.length("canvas-item-w")?, node.length("canvas-item-h")?];
    size.iter().all(|side| *side >= 0.0).then_some(size)
}

pub(super) fn canvas_item_size_at(layout: &LayoutNode, path: &[usize]) -> Option<[f32; 2]> {
    let item = path
        .iter()
        .try_fold(layout, |item, &index| item.child_at(index))?;
    item.visible
        .then_some([item.bounds.width, item.bounds.height])
}

pub(super) fn find_canvas_capture_value<T: PartialEq>(
    scene: &Node,
    drawing: &Node,
    mut value: impl FnMut(&Node, LayoutDirection, &[usize]) -> Option<T>,
) -> Option<T> {
    fn find<T>(
        node: &Node,
        inherited: LayoutDirection,
        path: &mut Vec<usize>,
        value: &mut impl FnMut(&Node, LayoutDirection, &[usize]) -> Option<T>,
    ) -> Option<T> {
        let direction = node.layout_direction().unwrap_or(inherited);
        value(node, direction, path).or_else(|| {
            node.materialized_children().find_map(|(index, child)| {
                path.push(index);
                let result = find(child, direction, path, value);
                path.pop();
                result
            })
        })
    }

    let fallback = scene.layout_direction().unwrap_or_default();
    let owner = drawing
        .mounted_item()
        .map(|owner| owner.id().raw())
        .or_else(|| drawing.text("__canvas-viewport-id")?.parse().ok());
    let exact = |node: &Node| {
        node.shares_storage_with(drawing)
            || owner.is_some() && node.mounted_item().map(|owner| owner.id().raw()) == owner
    };
    let mut path = Vec::new();
    if let Some(value) = find(scene, fallback, &mut path, &mut |node, direction, path| {
        exact(node).then(|| value(node, direction, path)).flatten()
    }) {
        return Some(value);
    }
    // Before availability is delivered a detached source has no mount ID.
    // Match its command model only when all matching canvases agree.
    if owner.is_none()
        && let Some(model) = drawing.int("__canvas-model")
    {
        let mut from_model = |node: &Node, direction, path: &[usize]| {
            (node.int("__canvas-model") == Some(model))
                .then(|| value(node, direction, path))
                .flatten()
        };
        let matched = find(scene, fallback, &mut path, &mut from_model)?;
        return find(scene, fallback, &mut path, &mut |node, direction, path| {
            from_model(node, direction, path).filter(|other| *other != matched)
        })
        .is_none()
        .then_some(matched);
    }
    None
}

pub(super) fn canvas_capture_direction(scene: &Node, drawing: &Node) -> LayoutDirection {
    drawing
        .layout_direction()
        .or_else(|| find_canvas_capture_value(scene, drawing, |_, direction, _| Some(direction)))
        .unwrap_or_else(|| scene.layout_direction().unwrap_or_default())
}

pub(super) fn canvas_snapshot_item_geometry(
    scene: &Node,
    source: &Node,
    mut measure: impl FnMut(&[usize]) -> Option<[f32; 2]>,
) -> Option<([f32; 2], bool)> {
    if let Some(size) = measured_canvas_item_size(source) {
        return Some((size, source.boolean("clip", true)));
    }
    let viewport = xrack_runtime::canvas_viewport_size(source);
    let rounded = source
        .length("border-radius")
        .is_some_and(|radius| radius > 0.0);
    find_canvas_capture_value(scene, source, |node, _, path| {
        let size = measured_canvas_item_size(node)
            .or_else(|| measure(path))
            .or_else(|| canvas_item_size(node))?;
        let explicit = xrack_runtime::canvas_viewport_override(node)
            .iter()
            .any(Option::is_some);
        let default_clip = !explicit
            || node
                .length("border-radius")
                .is_some_and(|radius| radius > 0.0);
        let clip = node.boolean("clip", true);
        // Preserve authored clipping and use the source's current radius for the default.
        let clip = if clip == default_clip {
            rounded || (!explicit && size == viewport)
        } else {
            clip
        };
        Some((size, clip))
    })
}

pub(super) fn inherit_canvas_fonts(scene: &Node, window: &mut Node) {
    for name in [
        "default-font",
        "default-font-family",
        "default-font-weight",
        "default-font-size",
        "default-font-italic",
    ] {
        if let Some(value) = scene.properties.get(name) {
            window.write_input(name, value.to_input());
        }
    }
    if let Some(fonts) = scene.common.fonts {
        window.set_embedded_fonts(Some(fonts));
    }
    window.set_loaded_fonts(scene.common.loaded_fonts.clone());
}

pub(super) fn collect_unavailable_canvases<'a>(node: &'a Node, pending: &mut Vec<&'a Node>) {
    if !node.contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame) {
        return;
    }
    if node.window_registrations().is_some_and(|registrations| {
        registrations
            .canvas
            .as_ref()
            .is_some_and(CanvasFrameRegistration::awaiting_availability)
    }) {
        pending.push(node);
    }
    for (_, child) in node.materialized_children() {
        collect_unavailable_canvases(child, pending);
    }
}

fn pending_drawing(canvas: &Node) -> Option<Node> {
    canvas
        .window_registrations()?
        .canvas
        .as_ref()?
        .drawing()
        .cloned()
}

pub(super) fn request_drawing(canvas: &Node) -> Result<Node, String> {
    pending_drawing(canvas).ok_or_else(|| "missing drawing for Canvas request".to_owned())
}

pub(super) fn snapshot_sources(canvas: &Node) -> Vec<Node> {
    canvas
        .window_registrations()
        .and_then(|registrations| Some(registrations.canvas.as_ref()?.sources().to_vec()))
        .unwrap_or_default()
}

pub(super) fn decode_canvas_image(
    image: &xrack_runtime::ImageAsset,
) -> Result<TextureData2D, String> {
    let frame = image.frame(0);
    if let Some(pixels) = frame.canvas_pixels() {
        return Ok(pixels.clone());
    }
    let Some(image) = frame.pixels() else {
        return Ok(TextureData2D::default());
    };
    let raster = match image.format {
        xrack_runtime::ImageFormat::Png | xrack_runtime::ImageFormat::Rgba8 => {
            xrack_assets::decode_bitmap(image.format, image.bytes, image.size)?
        }
        xrack_runtime::ImageFormat::Svg => {
            let mut raster = xrack_assets::rasterize_svg(image.bytes, image.size)?;
            straight_alpha(&mut raster.rgba);
            raster
        }
    };
    let [width, height] = raster.size.map(i64::from);
    Ok(TextureData2D::from_rgba8(width, height, raster.rgba))
}

pub(crate) fn has_effects(node: &Node) -> bool {
    node.boolean(xrack_runtime::scene_key!("__canvas-effect"), false)
}

pub(crate) fn uses_ancestor_clip(node: &Node) -> bool {
    // Clipping a command to its own layout frame would apply its fractional
    // edge coverage a second time. The Canvas and its authored clips own it.
    node.boolean(xrack_runtime::scene_key!("__canvas-local-blend"), false)
        || (node.kind == ItemKind::Rectangle
            && (node.boolean("__canvas-command-state", false)
                || node.boolean(xrack_runtime::scene_key!("__canvas-device-coverage"), false)))
}

pub(crate) fn immediate_canvas_drawing_start(node: &Node) -> Option<usize> {
    let start = xrack_runtime::canvas_drawing_start(node)?;
    let first = node.children.get(start)?;
    // Tiled, threaded and explicitly isolated drawings own a separate paint pass.
    (!(first.boolean(xrack_runtime::scene_key!("__canvas-effect"), false)
        && first.boolean(xrack_runtime::PropertyId::CANVAS_CONTENT, false)))
    .then_some(start)
}

impl Renderer {
    pub(crate) fn layout_canvas_texture(
        &mut self,
        node: &Node,
        placed: &LayoutNode,
    ) -> (Node, LayoutNode) {
        let mut drawing = node.clone();
        let bounds = placed.bounds;
        let viewport = xrack_layout::canvas_viewport_bounds(node, bounds).unwrap_or(bounds);
        for (name, length) in [("width", bounds.width), ("height", bounds.height)] {
            drawing.write_input(name, Length(f64::from(length)));
        }
        drawing.write_input("texture-only", true);
        drawing.write_input(
            "layout-direction",
            placed.layout_direction_override().unwrap_or_default(),
        );
        self.text.canvas_fonts().apply_to_window(&mut drawing);
        let layout = self.layout_with_input(
            &drawing,
            xrack_layout::Size::new(viewport.width, viewport.height),
            &Interaction::default(),
        );
        (drawing, layout)
    }

    pub(crate) fn canvas_target_bounds(&self) -> Rect {
        let target = Rect::new(
            0.0,
            0.0,
            self.canvas.width() as f32,
            self.canvas.height() as f32,
        );
        crate::image::canvas_source_bounds(&self.canvas, target)
    }

    pub(super) fn with_canvas_layer_capture<T>(&mut self, paint: impl FnOnce(&mut Self) -> T) -> T {
        let previous = std::mem::replace(&mut self.canvas_layer_capture, true);
        let result = paint(self);
        self.canvas_layer_capture = previous;
        result
    }

    pub(crate) fn fractional_canvas_drawing_range(
        &self,
        node: &Node,
        layout: &LayoutNode,
        children: std::ops::Range<usize>,
    ) -> Option<std::ops::Range<usize>> {
        let start = immediate_canvas_drawing_start(node)?;
        if self.canvas_layer_capture || self.canvas_viewport_clip().is_none() {
            return None;
        }
        // Layout orders generated Canvas drawings in one consecutive run
        // between the authored children beneath and above the drawing.
        let mut indices = layout
            .paint_entries(node)
            .enumerate()
            .take(children.end)
            .skip(children.start)
            .filter_map(|(index, (path, _, _))| {
                path.direct_index()
                    .is_some_and(|index| index >= start)
                    .then_some(index)
            });
        let first = indices.next()?;
        Some(first..indices.last().unwrap_or(first) + 1)
    }

    pub(crate) fn canvas_source_touches_fractional_edge(
        &self,
        node: &Node,
        layout: &LayoutNode,
    ) -> bool {
        self.canvas_composite_target.as_ref().is_some_and(|target| {
            target.has_fractional_viewport()
                && target.crosses_fractional_edge(
                    composite::ink_bounds(node, layout)
                        .map(|bounds| canvas_transform(&self.canvas).map_rect(bounds)),
                )
        })
    }

    /// Set the drawable scale before servicing callbacks in a new window.
    #[doc(hidden)]
    pub fn set_canvas_device_scale(&mut self, scale: f32) {
        if scale.is_finite() && scale > 0.0 {
            self.canvas_frame_scale = scale;
        }
    }

    /// Bind synchronous Canvas operations to a window without borrowing its
    /// renderer while user callbacks execute.
    #[doc(hidden)]
    pub fn canvas_callback_scope(&mut self, scene: Rc<Node>) -> CanvasCallbackScope {
        let text = self.text.canvas_text_scope(&scene);
        let viewports = self.canvas_viewports.clone();
        let pixels = xrack_runtime::CanvasPixelScope::enter(decode_canvas_image)
            .with_viewport_pinner(move |owner, model, drawing| {
                viewports.pin(owner, model, drawing)
            });
        #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
        let pixels = {
            let window_scale = self.canvas_frame_scale;
            let tile_side = snapshot_tile_side(&self.device);
            let layout = self.canvas_snapshot_layout(scene.clone());
            let read = Rc::new(self.synchronous_canvas_reader(scene));
            let export = read.clone();
            let viewports = self.canvas_viewports.clone();
            let export_viewports = viewports.clone();
            pixels
                .with_viewport_layout(layout)
                .with_reader(move |drawing, sources, mut origin, mut size, coordinates| {
                    let viewport = (coordinates == CanvasPixelCoordinates::DeviceViewport)
                        .then(|| viewports.device_size(drawing, window_scale));
                    if size == [0, 0] && coordinates != CanvasPixelCoordinates::Content {
                        origin = [0, 0];
                        size = viewport.unwrap_or_else(|| {
                            xrack_runtime::canvas_logical_viewport_size(drawing)
                                .map(|extent| extent.ceil() as u32)
                        });
                        if !TextureData2D::accepts_size(size) {
                            return Err("invalid Canvas viewport pixel size".into());
                        }
                    }
                    let resolution = if viewport.is_some() {
                        CanvasResolution::DevicePixels(window_scale)
                    } else {
                        CanvasResolution::Scale(1.0)
                    };
                    let content_coordinates = coordinates == CanvasPixelCoordinates::Content;
                    let region = CanvasSnapshotRegion {
                        origin,
                        size,
                        resolution,
                        content_coordinates,
                        dither_origin: CanvasDitherOrigin::Source,
                        tile: None,
                    };
                    let mut frozen = None;
                    let read = |part| {
                        let capture = CanvasCaptureSources::readback(sources, part, &mut frozen);
                        read(drawing, part, capture).map(|snapshot| snapshot.rgba)
                    };
                    let mut rgba = match viewport {
                        Some(viewport) => read_device_viewport(region, viewport, tile_side, read)?,
                        None => read_snapshot_tiles(region, tile_side, read)?,
                    };
                    straight_alpha(&mut rgba);
                    Ok(TextureData2D::from_rgba8(
                        size[0].into(),
                        size[1].into(),
                        rgba,
                    ))
                })
                .with_exporter(move |drawing, sources, target| {
                    let (writer, region) =
                        synchronous_canvas_export(drawing, target, window_scale)?;
                    let size = region.export_size()?;
                    let viewport = export_viewports.device_size(drawing, window_scale);
                    let mut frozen = None;
                    let pixels = read_device_viewport(region, viewport, tile_side, |part| {
                        let capture = CanvasCaptureSources::readback(sources, part, &mut frozen);
                        export(drawing, part, capture).map(|snapshot| snapshot.rgba)
                    })?;
                    writer.encode(size, pixels)
                })
        };
        CanvasCallbackScope {
            _text: text,
            _pixels: pixels,
        }
    }

    #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
    fn canvas_snapshot_layout(
        &self,
        scene: Rc<Node>,
    ) -> impl Fn(&Node, Option<[f32; 2]>) -> Option<[f32; 2]> + 'static + use<> {
        let (_, make_fonts) = self.text.canvas_capture_fonts();
        let (text_scale, bold) = self.text.canvas_text_settings();
        let layout = std::cell::OnceCell::new();
        move |drawing, submitted| {
            find_canvas_capture_value(&scene, drawing, |node, _, path| {
                if submitted.is_none()
                    && let Some(size) = measured_canvas_item_size(node)
                {
                    return Some(size);
                }
                let layout = layout.get_or_init(|| {
                    let [width, height] = xrack_runtime::canvas_viewport_size(drawing);
                    let size = xrack_layout::Size::new(
                        scene.length("width").unwrap_or(width),
                        scene.length("height").unwrap_or(height),
                    );
                    let mut text = make_fonts();
                    text.set_font_scale(text_scale.clone());
                    text.set_system_bold_text(bold);
                    xrack_layout::layout_with_input(
                        &scene,
                        size,
                        &mut text,
                        &Interaction::default(),
                    )
                });
                let measured = canvas_item_size_at(layout, path)?;
                let Some(submitted) = submitted else {
                    return Some(measured);
                };
                let before_callback = canvas_item_size(node).unwrap_or(submitted);
                // An authored resize inside the callback is newer than its scene.
                Some(std::array::from_fn(|axis| {
                    if submitted[axis] == before_callback[axis] {
                        measured[axis]
                    } else {
                        submitted[axis]
                    }
                }))
            })
        }
    }
}
