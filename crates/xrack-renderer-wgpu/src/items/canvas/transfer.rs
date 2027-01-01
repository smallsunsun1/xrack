//! Schedule hidden canvases and complete pending image transfers.

use super::*;

impl Renderer {
    pub(super) fn poll_hidden_canvas_paint(
        &mut self,
        scene: &Node,
        node: &Node,
        canvas: &CanvasFrameRegistration,
        geometry: CanvasOffscreenGeometry,
        poll_error: Option<&str>,
    ) -> Result<Poll<bool>, String> {
        let Some(owner) = node.mounted_item().filter(|owner| owner.is_live()) else {
            return Ok(Poll::Ready(false));
        };
        let id = owner.id();
        if !canvas.pending_paint() || poll_error.is_some() {
            self.hidden_canvas_paints.remove(&id);
            return Ok(Poll::Ready(false));
        }
        if self
            .hidden_canvas_paints
            .get(&id)
            .is_some_and(|pending| !pending.finished.load(Ordering::Acquire))
        {
            return Ok(Poll::Pending);
        }
        let scale = self.canvas_frame_scale;
        let typography = canvas_drawing_has_text(node).then(|| {
            self.text.set_window(scene);
            (
                self.text.canvas_fonts(),
                canvas_capture_direction(scene, node),
            )
        });
        if let Some(pending) = self.hidden_canvas_paints.remove(&id)
            && pending.drawing.matches(node)
            && pending.geometry == geometry
            && pending.scale == scale
            && pending.typography == typography
            && pending.textures == self.canvas_texture_stamps(node)
        {
            return Ok(Poll::Ready(canvas.take_painted(
                node,
                pending.textures,
                None,
            )));
        }
        if self
            .hidden_canvas_paints
            .values()
            .filter(|pending| !pending.finished.load(Ordering::Acquire))
            .take(4)
            .count()
            == 4
        {
            return Ok(Poll::Pending);
        }
        let size = geometry.viewport.map(|side| side.ceil() as u32);
        if size.contains(&0) {
            return Ok(Poll::Ready(false));
        }
        let region = CanvasSnapshotRegion {
            origin: [0, 0],
            size,
            resolution: CanvasResolution::Scale(scale),
            content_coordinates: false,
            dither_origin: CanvasDitherOrigin::Target,
            tile: None,
        };
        let mut drawing = node.clone();
        if node.opacity() == 0.0 {
            drawing.remove_input("opacity");
        }
        for (name, side) in [
            ("canvas-item-w", geometry.item[0]),
            ("canvas-item-h", geometry.item[1]),
            ("canvas-viewport-w", geometry.viewport[0]),
            ("canvas-viewport-h", geometry.viewport[1]),
        ] {
            drawing.write_input(name, Length(f64::from(side)));
        }
        let rendered = self.with_canvas_snapshot_frame(
            scene,
            &drawing,
            region,
            CanvasCaptureSources::Live {
                overrides: &[],
                isolate: false,
            },
            |renderer, drawing, size, frame| {
                let bounds = Rect::new(
                    0.0,
                    0.0,
                    size[0] as f32 / frame.scale,
                    size[1] as f32 / frame.scale,
                );
                let layout = renderer.layout_with_input(
                    drawing,
                    xrack_layout::Size::new(bounds.width, bounds.height),
                    frame.input,
                );
                let (target, _) = renderer
                    .scene3d
                    .transient_textures
                    .acquire(&renderer.device, size);
                let result =
                    renderer.paint_capture_target(&target, bounds, frame.scale, |renderer| {
                        renderer.paint_subtree(drawing, &layout, &mut Vec::new(), frame, false)
                    });
                renderer
                    .scene3d
                    .transient_textures
                    .finish_frame(&renderer.queue);
                result
            },
        )?;
        if rendered.is_none() {
            return Err("Canvas offscreen render target is unavailable".into());
        }
        let finished = Arc::new(AtomicBool::new(false));
        let signal = finished.clone();
        self.queue
            .on_submitted_work_done(move || signal.store(true, Ordering::Release));
        self.hidden_canvas_paints.insert(
            id,
            HiddenCanvasPaint {
                owner: owner.clone(),
                drawing: node.snapshot_identity(),
                geometry,
                scale,
                typography,
                textures: self.canvas_texture_stamps(node),
                finished,
            },
        );
        Ok(Poll::Pending)
    }

    pub(super) fn poll_canvas_transfer(
        &mut self,
        scene: &Node,
        node: &Node,
        id: i64,
        direction: Option<LayoutDirection>,
        poll_error: Option<&str>,
    ) -> Poll<Result<CanvasFrameResult, String>> {
        let Some(owner) = node.mounted_item().filter(|owner| owner.is_live()) else {
            return Poll::Ready(Err("Canvas is no longer mounted".into()));
        };
        if let Some(mut pending) = self.canvas_readbacks.remove(&owner.id())
            && pending.id == id
        {
            let result = pending.transfer.poll(self, id, poll_error);
            if result.is_pending() {
                self.canvas_readbacks.insert(owner.id(), pending);
            }
            return result;
        }
        if self.canvas_readbacks.len() >= 4 {
            return Poll::Pending;
        }
        if let Some(error) = poll_error {
            return Poll::Ready(Err(error.into()));
        }
        let kind = node.int("canvas-request-kind").unwrap_or_default();
        let mut drawing = request_drawing(node)?;
        let direction = direction.unwrap_or_else(|| canvas_capture_direction(scene, node));
        drawing.write_input("layout-direction", direction);
        if kind == 9 && drawing.children.is_empty() {
            return Poll::Ready(Ok(CanvasFrameResult::new(id)));
        }
        let export = CanvasExport::from_request(node, kind)?;
        let (origin, size) = Self::canvas_region(node)?;
        let resolution = self.canvas_resolution(node, kind)?;
        let region = CanvasSnapshotRegion {
            origin,
            size,
            resolution,
            content_coordinates: true,
            dither_origin: if export.is_some() {
                CanvasDitherOrigin::Output
            } else {
                CanvasDitherOrigin::Source
            },
            tile: None,
        };
        let size = if export.is_some() {
            region.export_size()?
        } else {
            if !TextureData2D::accepts_size(size) {
                return Poll::Ready(Err("invalid Canvas pixel readback size".into()));
            }
            size
        };
        let side = snapshot_tile_side(&self.device);
        let sources = snapshot_sources(node);
        let transfer = if size.into_iter().any(|edge| edge > side) {
            let rgba = allocate_readback(size)?;
            let mut tiles = Box::new(pixel_tiles(size, side));
            let Some(tile) = tiles.next() else {
                return Poll::Ready(Err("Canvas readback has no tiles".into()));
            };
            let (frozen, first) = self.with_canvas_snapshot_frame(
                scene,
                &drawing,
                region.for_tile(tile),
                CanvasCaptureSources::Live {
                    overrides: &sources,
                    isolate: false,
                },
                |renderer, window, size, frame| {
                    let frozen = FrozenCanvasCapture::capture(renderer, window, frame.theme);
                    let (readback, _) =
                        renderer.begin_snapshot_frame(window, size[0], size[1], None, frame)?;
                    Ok((frozen, readback))
                },
            )?;
            let mut window = Node::new(ItemKind::Window, None);
            inherit_canvas_fonts(scene, &mut window);
            CanvasTransfer::Tiled {
                readback: Box::new(TiledCanvasReadback {
                    scene: window,
                    drawing,
                    region,
                    frozen,
                    tiles,
                    pending: Some((tile, first)),
                    rgba,
                }),
                export,
            }
        } else {
            CanvasTransfer::Mapping {
                pixels: self
                    .begin_canvas_snapshot(
                        scene,
                        &drawing,
                        region,
                        CanvasCaptureSources::Live {
                            overrides: &sources,
                            isolate: false,
                        },
                    )?
                    .0,
                export,
            }
        };
        self.canvas_readbacks.insert(
            owner.id(),
            CanvasReadback {
                id,
                owner: owner.clone(),
                transfer,
            },
        );
        Poll::Pending
    }

    fn canvas_region(node: &Node) -> Result<([i64; 2], [u32; 2]), String> {
        let extent = |key| {
            u32::try_from(node.int(key).unwrap_or_default())
                .ok()
                .filter(|side| *side > 0)
                .ok_or("invalid Canvas pixel extent")
        };
        Ok((
            ["canvas-request-x", "canvas-request-y"].map(|key| node.int(key).unwrap_or_default()),
            [extent("canvas-request-w")?, extent("canvas-request-h")?],
        ))
    }

    pub(super) fn poll_canvas_image(
        &mut self,
        owner: xrack_runtime::MountedItemId,
        request: &xrack_runtime::CanvasImageRequest,
    ) -> Poll<Result<xrack_runtime::Image, String>> {
        let [Ok(width), Ok(height)] = request.size.map(u32::try_from) else {
            return Poll::Ready(Err("invalid Canvas image dimensions".into()));
        };
        self.canvas_images
            .poll(owner, request.id, &request.source, [width, height])
    }
}
