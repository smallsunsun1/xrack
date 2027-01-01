//! Prepare a consistent frame for canvas, item, and pixel snapshots.

use super::*;

impl Renderer {
    #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
    pub(super) fn synchronous_canvas_reader(
        &self,
        scene: Rc<Node>,
    ) -> impl Fn(&Node, CanvasSnapshotRegion, CanvasCaptureSources<'_>) -> Result<Snapshot, String>
    + 'static
    + use<> {
        let device = crate::RenderDevice {
            instance: self.instance.clone(),
            adapter: self.adapter.clone(),
            device: self.device.clone(),
            queue: self.queue.clone(),
            compute: self.compute.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            programs: self.programs.clone(),
            system_fonts: self.system_fonts.clone(),
        };
        let cached = self.canvas_pixel_renderer.clone();
        let viewports = self.canvas_viewports.clone();
        let window_scale = self.canvas_frame_scale;
        let (font_context, make_fonts) = self.text.canvas_capture_fonts();
        let fonts = self.text.canvas_fonts();
        let theme = self.theme;
        let color_scheme = self.system_color_scheme;
        let increased_contrast = self.system_increased_contrast;
        let switch_labels = self.system_switch_labels;
        let button_shapes = self.system_button_shapes;
        let differentiate_without_color = self.system_differentiate_without_color;
        move |drawing, region, capture| {
            let mut guard = cached
                .try_borrow_mut()
                .map_err(|_| "Canvas pixel read is already running")?;
            let needs_renderer = guard
                .as_ref()
                .is_none_or(|state| !Rc::ptr_eq(&state.fonts, &font_context));
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            let needs_renderer =
                needs_renderer || guard.as_ref().is_some_and(|state| state.surface.is_lost());
            if needs_renderer {
                #[cfg(not(target_arch = "wasm32"))]
                let capture_device = device.clone();
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                let (surface, capture_device) =
                    crate::items::canvas_readback_web::ReadbackSurface::new(device.clone())?;
                *guard = Some(CachedCanvasRenderer {
                    fonts: font_context.clone(),
                    renderer: Renderer::with_device_and_text(capture_device, make_fonts())?,
                    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                    surface,
                });
            }
            let state = guard.as_mut().ok_or("Canvas pixel renderer unavailable")?;
            let renderer = &mut state.renderer;
            renderer.canvas_viewports = viewports.clone();
            renderer.canvas_frame_scale = window_scale;
            renderer.theme = theme;
            renderer.system_color_scheme = color_scheme;
            renderer.system_increased_contrast = increased_contrast;
            renderer.system_switch_labels = switch_labels;
            renderer.system_button_shapes = button_shapes;
            renderer.system_differentiate_without_color = differentiate_without_color;
            let mut window = scene.as_ref().clone();
            fonts.clone().apply(renderer, &mut window);
            #[cfg(not(target_arch = "wasm32"))]
            let snapshot = {
                let (pixels, layout) =
                    renderer.begin_canvas_snapshot(&window, drawing, region, capture)?;
                Snapshot {
                    width: pixels.width,
                    height: pixels.height,
                    rgba: pixels.wait(&renderer.device)?,
                    layout,
                }
            };
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            let snapshot = renderer.read_canvas_surface(
                &mut state.surface,
                &window,
                drawing,
                region,
                capture,
            )?;
            Ok(snapshot)
        }
    }

    /// Render a Canvas item by itself. The origin and size are in the item's
    /// visible logical coordinates. Outside the item, pixels stay transparent.
    /// Live captures resolve named textures at their current revisions.
    pub fn snapshot_canvas(
        &mut self,
        scene: &Node,
        id: &str,
        origin: [i32; 2],
        size: [u32; 2],
        scale: f32,
    ) -> Result<Snapshot, String> {
        let region = CanvasSnapshotRegion {
            origin: origin.map(i64::from),
            size,
            resolution: CanvasResolution::Scale(scale),
            content_coordinates: false,
            dither_origin: CanvasDitherOrigin::Target,
            tile: None,
        };
        let canvas = self.canvas_host_snapshot_source(scene, id, size)?;
        self.snapshot_canvas_region(
            scene,
            &canvas,
            region,
            CanvasCaptureSources::Live {
                overrides: &[],
                isolate: true,
            },
        )
    }

    fn canvas_host_snapshot_source<'a>(
        &mut self,
        scene: &'a Node,
        id: &str,
        fallback_size: [u32; 2],
    ) -> Result<Cow<'a, Node>, String> {
        let canvas = scene.find(id).ok_or("Canvas item was not found")?;
        if !canvas.properties.contains_key("canvas-content-w") {
            return Err(format!("item `{id}` is not a Canvas"));
        }
        let viewport = xrack_layout::Size::new(
            scene.length("width").unwrap_or(fallback_size[0] as f32),
            scene.length("height").unwrap_or(fallback_size[1] as f32),
        );
        // The host can capture a scene before its geometry observers run,
        // or after its parent layout changed since the last window frame.
        let layout = self.layout_with_input(scene, viewport, &Interaction::default());
        let Some(([width, height], direction)) =
            find_canvas_capture_value(scene, canvas, |_, direction, path| {
                canvas_item_size_at(&layout, path).map(|size| (size, direction))
            })
        else {
            return Ok(Cow::Borrowed(canvas));
        };
        let bounds = Rect::new(0.0, 0.0, width, height);
        let viewport = xrack_layout::canvas_viewport_bounds(canvas, bounds).unwrap_or(bounds);
        let [viewport_width, viewport_height] = canvas_layout_viewport_size(canvas, viewport);
        let mut drawing = canvas.clone();
        drawing.write_input("layout-direction", direction);
        for (name, side) in [
            ("canvas-item-w", f64::from(width)),
            ("canvas-item-h", f64::from(height)),
            ("canvas-viewport-w", viewport_width),
            ("canvas-viewport-h", viewport_height),
        ] {
            drawing.write_input(name, Length(side));
        }
        Ok(Cow::Owned(drawing))
    }

    fn snapshot_canvas_region(
        &mut self,
        scene: &Node,
        canvas: &Node,
        region: CanvasSnapshotRegion,
        capture: CanvasCaptureSources<'_>,
    ) -> Result<Snapshot, String> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            self.text.set_window(scene);
            let mut snapshot =
                self.synchronous_canvas_reader(Rc::new(scene.clone()))(canvas, region, capture)?;
            straight_alpha(&mut snapshot.rgba);
            Ok(snapshot)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let (readback, layout) = self.begin_canvas_snapshot(scene, canvas, region, capture)?;
            let mut rgba = readback.wait(&self.device)?;
            straight_alpha(&mut rgba);
            self.poll_viewport_gpu_timing();
            Ok(Snapshot {
                width: readback.width,
                height: readback.height,
                rgba,
                layout,
            })
        }
    }

    pub(super) fn begin_canvas_snapshot(
        &mut self,
        scene: &Node,
        canvas: &Node,
        region: CanvasSnapshotRegion,
        capture: CanvasCaptureSources<'_>,
    ) -> Result<(PixelReadback, LayoutNode), String> {
        self.with_canvas_snapshot_frame(
            scene,
            canvas,
            region,
            capture,
            |renderer, window, size, frame| {
                renderer.begin_snapshot_frame(window, size[0], size[1], None, frame)
            },
        )
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    fn read_canvas_surface(
        &mut self,
        surface: &mut crate::items::canvas_readback_web::ReadbackSurface,
        scene: &Node,
        canvas: &Node,
        region: CanvasSnapshotRegion,
        capture: CanvasCaptureSources<'_>,
    ) -> Result<Snapshot, String> {
        self.with_canvas_snapshot_frame(
            scene,
            canvas,
            region,
            capture,
            |renderer, window, size, frame| {
                let current = surface.frame(&renderer.adapter, &renderer.device, size)?;
                let layout = renderer.layout_with_input(
                    window,
                    xrack_layout::Size::new(
                        size[0] as f32 / frame.scale,
                        size[1] as f32 / frame.scale,
                    ),
                    frame.input,
                );
                renderer.paint_frame(window, &layout, &current.texture, frame)?;
                renderer.queue.present(current);
                Ok(Snapshot {
                    width: size[0],
                    height: size[1],
                    rgba: surface.rgba()?,
                    layout,
                })
            },
        )
    }

    pub(super) fn with_canvas_snapshot_frame<T>(
        &mut self,
        scene: &Node,
        canvas: &Node,
        region: CanvasSnapshotRegion,
        capture: CanvasCaptureSources<'_>,
        render: impl FnOnce(&mut Self, &Node, [u32; 2], PaintFrame<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let CanvasSnapshotRegion {
            origin,
            size,
            mut resolution,
            content_coordinates,
            dither_origin,
            tile,
        } = region;
        let (sources, isolate_sources, frozen, pin) = match capture {
            CanvasCaptureSources::Live { overrides, isolate } => (overrides, isolate, None, None),
            CanvasCaptureSources::Pin { overrides, target } => {
                (overrides, true, None, Some(target))
            }
            CanvasCaptureSources::Frozen(frozen) => (&[][..], false, Some(frozen), None),
        };
        let previous = (!content_coordinates)
            .then(|| {
                self.canvas_viewports
                    .get(canvas, xrack_runtime::canvas_logical_viewport_size(canvas))
            })
            .flatten();
        let source_scale = previous
            .as_ref()
            .map_or(self.canvas_frame_scale, |viewport| viewport.scale);
        let raster = previous.as_ref().and_then(|viewport| {
            let texture = viewport.raster_on(&self.device)?;
            Some((viewport, texture))
        });
        let retained_textures = previous
            .as_ref()
            .and_then(|viewport| viewport.sources_on(&self.device));
        let fixed_textures = frozen
            .map(|capture| &capture.textures)
            .or(retained_textures.as_deref());
        let retained_fonts = if raster.is_none() {
            previous.as_ref().and_then(CanvasViewport::fonts)
        } else {
            None
        };
        let canvas = if let Some(previous) = &previous {
            if matches!(resolution, CanvasResolution::DevicePixels(_)) {
                resolution = CanvasResolution::DevicePixels(previous.scale);
            }
            &previous.drawing
        } else {
            canvas
        };
        let viewport_source = canvas;
        let drawing = canvas_drawing_only(canvas);
        let canvas = drawing.as_ref();
        let sources = if raster.is_some() || fixed_textures.is_some() {
            &[][..]
        } else {
            sources
        };
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let sources = if raster.is_none() && fixed_textures.is_none() {
            previous
                .as_ref()
                .and_then(|viewport| viewport.portable_sources.as_deref())
                .unwrap_or(sources)
        } else {
            sources
        };
        let viewport = xrack_layout::Size::new(
            scene.length("width").unwrap_or(size[0] as f32),
            scene.length("height").unwrap_or(size[1] as f32),
        );
        let input = Interaction::default();
        let mut scene_layout = None;
        let (sources, item_geometry) = {
            let mut geometry = |source: &Node| {
                canvas_snapshot_item_geometry(scene, source, |path| {
                    let root = scene_layout
                        .get_or_insert_with(|| self.layout_with_input(scene, viewport, &input));
                    canvas_item_size_at(root, path)
                })
            };
            let sources = sources
                .iter()
                .map(|source| {
                    let mut resolved = source.clone();
                    resolved
                        .write_input("layout-direction", canvas_capture_direction(scene, source));
                    if isolate_sources
                        && previous.is_none()
                        && let Some(([width, height], clip)) = geometry(source)
                    {
                        let [viewport_width, viewport_height] =
                            xrack_runtime::canvas_viewport_size(source);
                        for (name, side) in [
                            ("width", width),
                            ("height", height),
                            ("canvas-view-w", viewport_width),
                            ("canvas-view-h", viewport_height),
                            ("canvas-viewport-w", viewport_width),
                            ("canvas-viewport-h", viewport_height),
                        ] {
                            resolved.write_input(name, Length(f64::from(side)));
                        }
                        resolved.write_input("clip", clip);
                    }
                    resolved
                })
                .collect::<Vec<_>>();
            let item_geometry = if previous.is_none()
                && !content_coordinates
                && (canvas.boolean("__canvas-snapshot-source", false)
                    || xrack_runtime::canvas_viewport_override(canvas)
                        .iter()
                        .any(Option::is_some))
            {
                geometry(viewport_source)
            } else {
                None
            };
            (sources, item_geometry)
        };
        let cached_scene = self
            .canvas_texture_scene
            .as_ref()
            .is_some_and(|(last, scale)| last.matches(scene) && *scale == source_scale);
        let samples_texture = |node: &Node| {
            node.contains_scene_feature(xrack_runtime::SceneFeature::SceneImageTexture)
        };
        if fixed_textures.is_none()
            && raster.is_none()
            && (isolate_sources || !cached_scene)
            && (samples_texture(canvas) || sources.iter().any(samples_texture))
        {
            // The Rust snapshot API may be called before the first window draw.
            self.text.set_window(scene);
            let layout =
                scene_layout.get_or_insert_with(|| self.layout_with_input(scene, viewport, &input));
            let frame = PaintFrame {
                input: &input,
                scale: source_scale,
                theme: self.palette(scene),
                transitions: None,
                indicator_phase: None,
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            };
            if isolate_sources {
                self.prepare_sync_canvas_textures(scene, layout, frame, canvas, &sources)?;
            } else {
                self.prepare_scene_item_textures(scene, layout, frame)?;
            }
        }
        let direction = canvas_capture_direction(scene, canvas);
        let mut canvas = if let Some((viewport, texture)) = raster {
            let ([width, height], rendering) = match resolution {
                CanvasResolution::DevicePixels(scale) => (
                    [
                        texture.width() as f32 / scale,
                        texture.height() as f32 / scale,
                    ],
                    ImageRendering::Pixelated,
                ),
                _ => (viewport.size(), ImageRendering::Smooth),
            };
            viewport.image_node(width, height, rendering)
        } else {
            drawing.into_owned()
        };
        // An isolated viewport has its own coordinate system and dimensions.
        // Its window anchors and transforms belong to the presentation.
        let viewport_size = xrack_runtime::canvas_viewport_size(&canvas);
        let item_size = if previous.is_some() || content_coordinates {
            viewport_size
        } else if let Some((size, clip)) = item_geometry {
            canvas.write_input("clip", clip);
            size
        } else if xrack_runtime::canvas_viewport_override(&canvas)
            .iter()
            .any(Option::is_some)
        {
            canvas_item_size(&canvas).unwrap_or(viewport_size)
        } else {
            viewport_size
        };
        canvas.retain_properties(|name, _| !name.starts_with("anchor-"));
        canvas.remove_input("transform");
        canvas.write_input("layout-direction", direction);
        for (name, size) in ["width", "height"].into_iter().zip(item_size) {
            canvas.write_input(name, Length(f64::from(size)));
        }
        canvas.write_input("visible", true);
        canvas.write_input("texture-only", false);
        if item_size != viewport_size {
            // The isolated viewport crops the item without resizing its background or rounded clip.
            canvas.write_input("x", Length(0.0));
            canvas.write_input("y", Length(0.0));
            let mut viewport = canvas_drawing_box(viewport_size, true);
            viewport.push_child(canvas);
            canvas = viewport;
        }
        canvas.remove_input("canvas-viewport-w");
        canvas.remove_input("canvas-viewport-h");
        let full = region.output_size();
        let scale = match resolution {
            CanvasResolution::Scale(scale) | CanvasResolution::DevicePixels(scale) => scale,
            CanvasResolution::ExplicitScale(scale) => scale as f32,
            CanvasResolution::Exact(_) => 1.0,
        };
        let [width, height] = tile.map_or(full, |tile| {
            tile.size.map(|edge| edge + 2 * SNAPSHOT_TILE_MARGIN)
        });
        crate::validate_extent(
            width,
            height,
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        let divisor = match resolution {
            CanvasResolution::DevicePixels(_) => f64::from(scale),
            _ => 1.0,
        };
        let logical = if tile.is_some() {
            [width, height].map(|side| f64::from(side) / f64::from(scale))
        } else {
            let extent = match resolution {
                CanvasResolution::Scale(_) | CanvasResolution::ExplicitScale(_) => size,
                CanvasResolution::Exact(_) | CanvasResolution::DevicePixels(_) => full,
            };
            extent.map(|side| f64::from(side) / divisor)
        };
        let offset = tile.map_or([0.0; 2], |tile| {
            tile.offset
                .map(|offset| f64::from(offset) - f64::from(SNAPSHOT_TILE_MARGIN))
        });
        let mut window = Node::new(ItemKind::Window, None);
        window.write_input("background", xrack_runtime::Color(0));
        window.write_input("width", Length(logical[0]));
        window.write_input("height", Length(logical[1]));
        if let Some(fonts) = retained_fonts {
            fonts.clone().apply_to_window(&mut window);
        } else {
            inherit_canvas_fonts(scene, &mut window);
        }
        let exact = matches!(resolution, CanvasResolution::Exact(_));
        let crop = origin.map(|axis| axis as f64 / divisor);
        let device_scale = if exact {
            [
                f64::from(full[0]) / f64::from(size[0]),
                f64::from(full[1]) / f64::from(size[1]),
            ]
        } else {
            [f64::from(scale); 2]
        };
        let tile_shift: [f64; 2] = std::array::from_fn(|axis| offset[axis] / device_scale[axis]);
        let mut base = [0; 2];
        if content_coordinates {
            canvas.write_input("__canvas-layout", true);
            if canvas.boolean("__canvas-snapshot-source", false) {
                canvas.write_input("clip", true);
            }
            canvas.remove_input("canvas-view-w");
            canvas.remove_input("canvas-view-h");
            let tile_origin = std::array::from_fn(|axis| {
                origin[axis].saturating_add(tile_shift[axis].floor() as i64)
            });
            if let Some((origin, extent)) =
                xrack_runtime::rebase_canvas_content(&mut canvas, tile_origin)
            {
                base = origin;
                for (name, length) in [("width", extent[0]), ("height", extent[1])] {
                    canvas.write_input(name, Length(length));
                }
            } else {
                for (property, extent) in [
                    ("width", "canvas-content-w"),
                    ("height", "canvas-content-h"),
                ] {
                    if let Some(size) = xrack_runtime::canvas_logical_length(&canvas, extent) {
                        canvas.write_input(property, Length(size));
                    }
                }
                if let Some(content) = canvas
                    .children_mut()
                    .iter_mut()
                    .find(|child| child.boolean("__canvas-content", false))
                {
                    content.write_input("x", Length(0.0));
                    content.write_input("y", Length(0.0));
                }
            }
        }
        let pixel_origin =
            std::array::from_fn(|axis| (crop[axis] * device_scale[axis]).round() + offset[axis]);
        // A content export is a new image. Its tiles share that image's grid
        // even when the authored drawing and export region move together.
        let gradient_origin = match dither_origin {
            CanvasDitherOrigin::Target => None,
            // Keep the exact source phase for unit-scale content readback.
            // The painter's gradient dither repeats every 256 device pixels.
            CanvasDitherOrigin::Source if content_coordinates && device_scale == [1.0; 2] => {
                Some(std::array::from_fn(|axis| {
                    origin[axis].rem_euclid(256) as f64 + offset[axis]
                }))
            }
            CanvasDitherOrigin::Source => Some(pixel_origin),
            CanvasDitherOrigin::Output => Some(offset),
        };
        let mut text_origin = [0.0; 2];
        for (axis, name) in ["x", "y"].into_iter().enumerate() {
            // Keep integer crops on the full image's glyph grid. A
            // fractional crop still changes the sampled pixel phase.
            let local_crop = if content_coordinates {
                (i128::from(origin[axis]) - i128::from(base[axis])) as f64
            } else {
                crop[axis]
            };
            let text_offset = if content_coordinates && device_scale[axis] == 1.0 {
                local_crop + offset[axis]
            } else {
                let base_pixels = (base[axis] as f64 * device_scale[axis]).round();
                pixel_origin[axis] - base_pixels
            };
            text_origin[axis] = text_offset as f32;
            let position = if exact {
                local_crop
            } else {
                local_crop + tile_shift[axis]
            };
            canvas.write_input(name, Length(-position));
        }
        if exact {
            let mut scaled = Node::new(ItemKind::Rectangle, None);
            scaled.write_input("__canvas-layout", true);
            scaled.write_input("width", Length(f64::from(size[0])));
            scaled.write_input("height", Length(f64::from(size[1])));
            // Translate after scaling to keep the tile's pixel offset out of the
            // scale pivot and preserve precision for large output transforms.
            let scale = xrack_runtime::Transform2D::scale(
                f64::from(full[0]) / f64::from(size[0]),
                f64::from(full[1]) / f64::from(size[1]),
            );
            let shift =
                xrack_runtime::Transform2D::translation(Length(-offset[0]), Length(-offset[1]));
            scaled.write_input("transform", scale.then(shift));
            scaled.push_child(canvas);
            window.push_child(scaled);
        } else {
            window.push_child(canvas);
        }
        let synchronous = std::mem::replace(&mut self.canvas_tiles.synchronous, true);
        let theme = frozen.map_or_else(
            || self.palette(scene).with_window(xrack_runtime::Color(0)),
            |frozen| frozen.theme,
        );
        let capture = |renderer: &mut Self| {
            // Named 3D producers can record into the scene encoder before the
            // isolated Canvas frame starts and resets its recording state.
            renderer.submit_scene_prefix(crate::render_graph::Stage::Canvas);
            let previous_origin = std::mem::replace(&mut renderer.canvas_text_origin, text_origin);
            let previous_gradient_origin =
                renderer.canvas.set_gradient_dither_origin(gradient_origin);
            let frame = PaintFrame {
                input: &Interaction::default(),
                scale,
                theme,
                transitions: None,
                indicator_phase: None,
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            };
            if let Some(pin) = pin {
                *pin = Some(FrozenCanvasCapture::capture(renderer, &window, frame.theme));
            }
            let result = render(renderer, &window, [width, height], frame);
            renderer
                .canvas
                .set_gradient_dither_origin(previous_gradient_origin);
            renderer.canvas_text_origin = previous_origin;
            result
        };
        // Retained viewports use their last visible typography. Pending
        // tiled readbacks use the same preferences in every tile.
        let capture_settings = retained_fonts
            .map(CanvasFonts::text_settings)
            .or_else(|| frozen.map(|capture| capture.text_settings.clone()));
        let (text_scale, bold_text) = self.text.canvas_text_settings();
        if let Some((scale, bold)) = &capture_settings {
            self.set_font_scale(scale.clone());
            self.set_system_bold_text(*bold);
        }
        let snapshot = match fixed_textures {
            Some(textures) => self.with_frozen_canvas_textures(textures, capture),
            None => self.with_canvas_snapshot_sources(&window, &sources, source_scale, capture),
        };
        if capture_settings.is_some() {
            self.set_font_scale(text_scale);
            self.set_system_bold_text(bold_text);
        }
        if retained_fonts.is_some() {
            self.text.set_window(scene);
        }
        self.canvas_tiles.synchronous = synchronous;
        snapshot
    }

    /// Read Canvas pixels at scale 1 for subsequent use in `replace-image-data`.
    pub fn read_canvas_pixels(
        &mut self,
        scene: &Node,
        id: &str,
        origin: [i32; 2],
        size: [u32; 2],
    ) -> Result<TextureData2D, String> {
        if !TextureData2D::accepts_size(size) {
            return Err("invalid Canvas pixel readback size".into());
        }
        let canvas = self.canvas_host_snapshot_source(scene, id, size)?;
        let region = CanvasSnapshotRegion {
            origin: origin.map(i64::from),
            size,
            resolution: CanvasResolution::Scale(1.0),
            content_coordinates: false,
            dither_origin: CanvasDitherOrigin::Source,
            tile: None,
        };
        let mut frozen = None;
        let rgba = read_snapshot_tiles(region, snapshot_tile_side(&self.device), |part| {
            let capture = CanvasCaptureSources::readback(&[], part, &mut frozen);
            self.snapshot_canvas_region(scene, &canvas, part, capture)
                .map(|snapshot| snapshot.rgba)
        })?;
        Ok(TextureData2D::from_rgba8(
            size[0].into(),
            size[1].into(),
            rgba,
        ))
    }

    /// Measure text with the window's currently registered font resources.
    pub fn measure_canvas_text(
        &mut self,
        scene: &Node,
        text: &str,
        font: &Font,
    ) -> Result<f32, String> {
        self.text.set_window(scene);
        self.text
            .canvas_text_width(text, font, false, false)
            .map(|width| width.0 as f32)
    }
}
