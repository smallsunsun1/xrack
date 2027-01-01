//! Prepare canvas subtree playback and retain viewport state for later frames.

use super::*;

impl Renderer {
    /// Make mounted canvases available before dispatching the window's frame callbacks.
    #[doc(hidden)]
    pub fn prepare_canvas_frame(&mut self, scene: &Node) -> bool {
        if !scene.contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame) {
            self.canvas_availability_scene = None;
            return false;
        }
        if self
            .canvas_availability_scene
            .as_ref()
            .is_some_and(|previous| previous.matches(scene))
        {
            return false;
        }
        self.canvas_availability_scene = Some(scene.snapshot_identity());
        let mut pending = Vec::new();
        collect_unavailable_canvases(scene, &mut pending);
        if pending.is_empty() {
            return false;
        }
        let _scope = self.canvas_callback_scope(Rc::new(scene.clone()));
        let mut notified = false;
        for node in pending {
            if let Some(registrations) = node.window_registrations()
                && let Some(canvas) = &registrations.canvas
            {
                notified |= canvas.notify_available(node);
            }
        }
        notified
    }

    /// Service queued Canvas operations after drawing this prepared scene.
    #[doc(hidden)]
    pub fn finish_canvas_frame(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        let needs_redraw = self.needs_redraw;
        let available = self.prepare_canvas_frame(scene);
        let waiting = self.canvas_tiles.take_waiting();
        self.canvas_images.begin_frame();
        self.canvas_readbacks
            .retain(|_, pending| pending.owner.is_live());
        self.hidden_canvas_paints
            .retain(|_, pending| pending.owner.is_live());
        let poll_error = if self.canvas_readbacks.is_empty() && self.hidden_canvas_paints.is_empty()
        {
            None
        } else {
            self.device
                .poll(wgpu::PollType::Poll)
                .err()
                .map(|error| error.to_string())
        };
        let viewports = self.canvas_viewports.clone();
        let _scope = scene
            .contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame)
            .then(|| {
                xrack_runtime::CanvasPixelScope::for_viewport_pinning(
                    move |owner, model, drawing| viewports.pin(owner, model, drawing),
                )
            });
        let notified =
            self.finish_canvas_subtree(scene, scene, layout, &waiting, poll_error.as_deref(), true);
        self.canvas_tiles.clear_strategies();
        self.canvas_images.end_frame();
        self.canvas_tiles.restore_waiting(waiting);
        self.needs_redraw = needs_redraw;
        available || notified
    }

    fn finish_canvas_subtree(
        &mut self,
        scene: &Node,
        node: &Node,
        layout: &LayoutNode,
        waiting: &[SharedNodeIdentity],
        poll_error: Option<&str>,
        ancestor_shown: bool,
    ) -> bool {
        if !node.contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame) {
            return false;
        }
        let (shown, children_shown) =
            self.canvas_frame_visibility(scene, node, layout, ancestor_shown);
        let mut notified = false;
        if let Some(registrations) = node.window_registrations()
            && let Some(canvas) = &registrations.canvas
        {
            if let Some(id) = canvas.pending_request() {
                if CanvasFrameRegistration::needs_drawing(node) {
                    match self.poll_canvas_transfer(
                        scene,
                        node,
                        id,
                        layout.layout_direction_override(),
                        poll_error,
                    ) {
                        Poll::Pending => notified = true,
                        Poll::Ready(transfer) => {
                            let result = transfer.unwrap_or_else(|error| {
                                let mut result = CanvasFrameResult::new(id);
                                result.error = error;
                                result
                            });
                            if canvas.take_request().is_some() {
                                notified |= canvas.deliver(result);
                            }
                        }
                    }
                } else if canvas.take_request().is_some() {
                    let mut result = CanvasFrameResult::new(id);
                    if let Err(error) = self.canvas_text_job(scene, node, &mut result) {
                        result.error = error;
                    }
                    notified |= canvas.deliver(result);
                }
            }
            if let Some(owner) = node.mounted_item() {
                for request in canvas.pending_images() {
                    match self.poll_canvas_image(owner.id(), request) {
                        Poll::Pending => notified = true,
                        Poll::Ready(loaded) => {
                            let mut result = CanvasFrameResult::new(request.id);
                            match loaded {
                                Ok(image) => result.image = image,
                                Err(error) => result.error = error,
                            }
                            notified |= canvas.finish_image(result);
                        }
                    }
                }
            }
            let idle = node.boolean("canvas-context-idle", false);
            let viewport =
                xrack_layout::canvas_viewport_bounds(node, layout.bounds).unwrap_or(layout.bounds);
            let size = if layout.visible {
                [viewport.width, viewport.height]
            } else {
                xrack_runtime::canvas_viewport_size(node)
            };
            let empty = size.iter().any(|side| !side.is_finite() || *side <= 0.0);
            if empty {
                canvas.invalidate_paint();
                if let Some(owner) = node.mounted_item() {
                    self.hidden_canvas_paints.remove(&owner.id());
                }
            }
            let presented = !empty
                && (self.canvas_texture_was_drawn(scene, node, layout)
                    || shown && {
                        let bounds = if layout.allows_overflow() {
                            viewport
                        } else {
                            viewport.intersect(layout.bounds)
                        };
                        layout.may_draw_in_clip(bounds)
                    });
            let logical_viewport = if layout.visible {
                canvas_layout_viewport_size(node, viewport)
            } else {
                xrack_runtime::canvas_logical_viewport_size(node)
            };
            let painted = if idle || empty || canvas_viewport_outside(node, logical_viewport) {
                false
            } else if presented {
                if !self.hidden_canvas_paints.is_empty()
                    && let Some(owner) = node.mounted_item()
                {
                    self.hidden_canvas_paints.remove(&owner.id());
                }
                !node
                    .children
                    .iter()
                    .any(|child| waiting.iter().any(|pending| pending.matches(child)))
                    && canvas.take_painted(
                        node,
                        self.canvas_texture_stamps(node),
                        Some(self.canvas_presentation(node, layout, logical_viewport)),
                    )
            } else {
                let item = if layout.visible {
                    [layout.bounds.width, layout.bounds.height]
                } else if xrack_runtime::canvas_viewport_override(node)
                    .iter()
                    .any(Option::is_some)
                {
                    canvas_item_size(node).unwrap_or(size)
                } else {
                    size
                };
                let geometry = CanvasOffscreenGeometry {
                    item,
                    viewport: size,
                };
                match self.poll_hidden_canvas_paint(scene, node, canvas, geometry, poll_error) {
                    Ok(Poll::Ready(painted)) => painted,
                    Ok(Poll::Pending) => {
                        notified = true;
                        false
                    }
                    Err(error) => {
                        tracing::debug!(%error, "Canvas offscreen paint failed");
                        false
                    }
                }
            };
            let strategy = self.canvas_tiles.take_strategy(node).or_else(|| {
                if !presented {
                    return painted.then_some(CanvasRenderStrategy::Immediate);
                }
                (!node.boolean("canvas-threaded", false)
                    && !node.boolean("canvas-cooperative", false))
                .then_some(CanvasRenderStrategy::Immediate)
            });
            if !idle
                && !empty
                && let Some(strategy) = strategy
            {
                notified |= canvas.notify_render_strategy(strategy);
            }
            if painted {
                notified |= canvas.deliver(CanvasFrameResult::new(0));
            }
        }
        for (_, child, item) in layout.children_in_paint_order(node) {
            notified |=
                self.finish_canvas_subtree(scene, child, item, waiting, poll_error, children_shown);
        }
        notified
    }

    pub(crate) fn prepare_canvas_viewport_scaling(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        if self.canvas_viewports.0.borrow().visible.is_empty() {
            return Ok(());
        }
        self.visit_canvas_viewports(scene, scene, layout, true, &mut |renderer, node, layout| {
            let viewport =
                xrack_layout::canvas_viewport_bounds(node, layout.bounds).unwrap_or(layout.bounds);
            if let Some(previous) = renderer
                .canvas_viewports
                .get(node, canvas_layout_viewport_size(node, viewport))
                && (previous.size() != [viewport.width, viewport.height]
                    || previous.scale != frame.scale
                    || previous.typography_changed(renderer))
                && previous.raster_on(&renderer.device).is_none()
            {
                renderer.rasterize_canvas_viewport(&previous, frame)?;
            }
            Ok(())
        })
    }

    pub(crate) fn record_canvas_viewports(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        {
            let mut history = self.canvas_viewports.0.borrow_mut();
            history.visible.retain(|_, entry| entry.owner.is_live());
            history
                .queued
                .retain(|_, entry| entry.drawing.strong_count() != 0);
        }
        self.visit_canvas_viewports(scene, scene, layout, true, &mut |renderer, node, layout| {
            let Some(owner) = node.mounted_item().filter(|owner| owner.is_live()) else {
                return Ok(());
            };
            let viewport =
                xrack_layout::canvas_viewport_bounds(node, layout.bounds).unwrap_or(layout.bounds);
            let logical_viewport = canvas_layout_viewport_size(node, viewport);
            let visible_viewport = if layout.allows_overflow() {
                viewport
            } else {
                viewport.intersect(layout.bounds)
            };
            if node.boolean("canvas-context-idle", false)
                || canvas_viewport_outside(node, logical_viewport)
                || (!layout.may_draw_in_clip(visible_viewport)
                    && !renderer.canvas_texture_was_drawn(scene, node, layout))
            {
                return Ok(());
            }
            let commands = if let Some(start) = xrack_runtime::canvas_drawing_start(node) {
                &node.children[start..]
            } else if let Some(content) = node
                .children
                .iter()
                .find(|child| child.boolean("__canvas-content", false))
            {
                std::slice::from_ref(content)
            } else {
                return Ok(());
            };
            let waiting = renderer.canvas_tiles.waiting_for_viewports();
            if !waiting.is_empty()
                && commands
                    .iter()
                    .any(|command| waiting.iter().any(|pending| pending.matches(command)))
            {
                return Ok(());
            }
            let (content, layered) = match commands {
                [layer] if layer.boolean("__canvas-content", false) => (layer.clone(), true),
                _ => {
                    // Ordinary Canvas commands are direct children. Only the saved drawing
                    // needs a layer so it can later replace a virtual viewport's content.
                    let mut layer = canvas_drawing_box([viewport.width, viewport.height], false);
                    layer.write_input("__canvas-content", true);
                    layer.extend_children(commands.iter().cloned());
                    (layer, false)
                }
            };
            let textures = renderer.canvas_texture_stamps(&content);
            let fonts = canvas_contains_text(&content).then(|| renderer.text.canvas_fonts());
            let separate_item_bounds =
                [viewport.width, viewport.height] != [layout.bounds.width, layout.bounds.height];
            // Keep the drawn commands and their item's clip inside the saved viewport.
            let mut drawing = canvas_drawing_box(
                [layout.bounds.width, layout.bounds.height],
                !separate_item_bounds || !layout.allows_overflow(),
            );
            for key in [
                "canvas-content-w",
                "canvas-content-h",
                "canvas-offset-x",
                "canvas-offset-y",
                "background",
                "border-radius",
                "border-top-left-radius",
                "border-top-right-radius",
                "border-bottom-right-radius",
                "border-bottom-left-radius",
                "canvas-resource-directory",
            ] {
                if let Some(value) = node.properties.get(key) {
                    drawing.write_input(key, value.to_input());
                }
            }
            if node.boolean("clip", false)
                && let Some(width) = node.length("border-width").filter(|width| *width > 0.0)
            {
                drawing.write_input("border-width", Length(f64::from(width)));
                drawing.write_input("border-color", xrack_runtime::Color(0));
            }
            drawing.push_child(content);
            if separate_item_bounds {
                let mut frame = canvas_drawing_box([viewport.width, viewport.height], true);
                frame.push_child(drawing);
                drawing = frame;
            }
            for (name, extent) in ["canvas-viewport-w", "canvas-viewport-h"]
                .into_iter()
                .zip(logical_viewport)
            {
                drawing.write_input(name, Length(extent));
            }
            drawing.write_input(
                "layout-direction",
                layout.layout_direction_override().unwrap_or_default(),
            );
            let id = owner.id().raw();
            if let Some(previous) = renderer.canvas_viewports.by_id(id)
                && previous.scale == frame.scale
                && previous.drawing == drawing
                && previous.textures == textures
                && previous.fonts() == fonts.as_ref()
            {
                return Ok(());
            }
            let viewport = CanvasViewport {
                owner: owner.clone(),
                queued_model: None,
                separate_item_bounds,
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                portable_sources: (!textures.is_empty())
                    .then(|| renderer.canvas_viewport_sources(&drawing).map(Rc::from))
                    .flatten(),
                drawing,
                scale: frame.scale,
                typography: fonts.map(|fonts| {
                    Rc::new(CanvasViewportText {
                        fonts,
                        replay: RefCell::default(),
                    })
                }),
                textures,
                image: Rc::default(),
            };
            // A texture producer can replace its pixels before the next
            // frame. Store this viewport while its inputs still match it.
            let rasterized = if viewport.textures.is_empty() {
                Ok(())
            } else {
                // Flat drawings can pin their sampled inputs and rasterize later if replay
                // needs it. Their regular frame already painted directly into the window.
                let result = if layered {
                    renderer.rasterize_canvas_viewport(&viewport, frame)
                } else {
                    Ok(())
                };
                if viewport.raster_on(&renderer.device).is_none() {
                    *viewport.image.borrow_mut() = Some(CanvasViewportImage::Sources {
                        device: renderer.device.clone(),
                        textures: Rc::new(renderer.freeze_canvas_item_textures(&viewport.drawing)),
                    });
                }
                result
            };
            renderer
                .canvas_viewports
                .0
                .borrow_mut()
                .visible
                .insert(id, viewport);
            rasterized
        })
    }

    fn visit_canvas_viewports(
        &mut self,
        scene: &Node,
        node: &Node,
        layout: &LayoutNode,
        ancestor_shown: bool,
        visit: &mut impl FnMut(&mut Self, &Node, &LayoutNode) -> Result<(), String>,
    ) -> Result<(), String> {
        if !layout.visible || !node.contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame)
        {
            return Ok(());
        }
        let (shown, children_shown) =
            self.canvas_frame_visibility(scene, node, layout, ancestor_shown);
        if node
            .window_registrations()
            .is_some_and(|registrations| registrations.canvas.is_some())
            && (shown || self.canvas_texture_was_drawn(scene, node, layout))
        {
            visit(self, node, layout)?;
        }
        for (_, child, child_layout) in layout.children_in_paint_order(node) {
            self.visit_canvas_viewports(scene, child, child_layout, children_shown, visit)?;
        }
        Ok(())
    }
}
