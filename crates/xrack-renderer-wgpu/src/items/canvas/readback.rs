//! Tile canvas captures and process synchronous and asynchronous readbacks.

use super::*;

impl FrozenCanvasCapture {
    pub(super) fn capture(renderer: &Renderer, window: &Node, theme: Palette) -> Self {
        Self {
            textures: renderer.freeze_canvas_item_textures(window),
            theme,
            text_settings: renderer.text.canvas_text_settings(),
        }
    }
}

impl<'a> CanvasCaptureSources<'a> {
    pub(super) fn readback(
        overrides: &'a [Node],
        region: CanvasSnapshotRegion,
        frozen: &'a mut Option<FrozenCanvasCapture>,
    ) -> Self {
        if region.tile.is_none() {
            return Self::Live {
                overrides,
                isolate: true,
            };
        }
        match frozen {
            Some(capture) => Self::Frozen(capture),
            None => Self::Pin {
                overrides,
                target: frozen,
            },
        }
    }
}

pub(super) fn snapshot_tile_side(device: &wgpu::Device) -> u32 {
    device
        .limits()
        .max_texture_dimension_2d
        .saturating_sub(2 * SNAPSHOT_TILE_MARGIN)
        .clamp(1, PIXEL_READ_TILE_SIDE)
}

pub(super) fn pixel_tiles(size: [u32; 2], side: u32) -> impl Iterator<Item = CanvasSnapshotTile> {
    (0..size[1]).step_by(side as usize).flat_map(move |y| {
        (0..size[0])
            .step_by(side as usize)
            .map(move |x| CanvasSnapshotTile {
                size: [(size[0] - x).min(side), (size[1] - y).min(side)],
                offset: [x, y],
            })
    })
}

fn copy_pixel_tile(rgba: &mut [u8], width: u32, pixels: &[u8], tile: CanvasSnapshotTile) {
    let stride = width as usize * 4;
    let [x, y] = tile.offset;
    let left = x as usize * 4;
    let margin = SNAPSHOT_TILE_MARGIN as usize;
    let inset = margin * 4;
    let row_pixels = tile.size[0] as usize * 4;
    let tile_stride = row_pixels + 2 * inset;
    for (row, bytes) in rgba
        .chunks_exact_mut(stride)
        .skip(y as usize)
        .zip(pixels.chunks_exact(tile_stride).skip(margin))
        .take(tile.size[1] as usize)
    {
        row[left..left + row_pixels].copy_from_slice(&bytes[inset..inset + row_pixels]);
    }
}

pub(super) fn allocate_readback([width, height]: [u32; 2]) -> Result<Vec<u8>, String> {
    let len = width as usize * height as usize * 4;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(len)
        .map_err(|error| error.to_string())?;
    rgba.resize(len, 0);
    Ok(rgba)
}

pub(super) fn read_snapshot_tiles(
    region: CanvasSnapshotRegion,
    side: u32,
    mut read: impl FnMut(CanvasSnapshotRegion) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let size = region.output_size();
    if size.into_iter().all(|edge| edge <= side) {
        return read(region);
    }
    let mut rgba = allocate_readback(size)?;
    for tile in pixel_tiles(size, side) {
        let pixels = read(region.for_tile(tile))?;
        copy_pixel_tile(&mut rgba, size[0], &pixels, tile);
    }
    Ok(rgba)
}

pub(super) fn read_device_viewport(
    region: CanvasSnapshotRegion,
    viewport: [u32; 2],
    side: u32,
    read: impl FnMut(CanvasSnapshotRegion) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let [columns, rows] = std::array::from_fn(|axis| {
        let origin = region.origin[axis];
        let index = |pixel: u32| {
            i64::from(pixel)
                .saturating_sub(origin)
                .clamp(0, i64::from(region.size[axis]))
        };
        index(0) as usize..index(viewport[axis]) as usize
    });
    if columns.is_empty() || rows.is_empty() {
        return allocate_readback(region.size);
    }
    // A padded export must rasterize the same viewport as get-image-data.
    // Changing the target dimensions can round fractional edge coverage
    // differently even when the drawing and device scale are identical.
    if region.origin == [0, 0]
        && region.size != viewport
        && region.size[0] >= viewport[0]
        && region.size[1] >= viewport[1]
    {
        let pixels = read_snapshot_tiles(
            CanvasSnapshotRegion {
                size: viewport,
                ..region
            },
            side,
            read,
        )?;
        let mut padded = allocate_readback(region.size)?;
        for (src, dst) in pixels
            .chunks_exact(viewport[0] as usize * 4)
            .zip(padded.chunks_exact_mut(region.size[0] as usize * 4))
        {
            dst[..src.len()].copy_from_slice(src);
        }
        return Ok(padded);
    }
    // Preserve the crop and tile origins used to rasterize shadows and paths.
    // A larger target can cover the fractional edge beyond the rounded bitmap.
    let mut rgba = read_snapshot_tiles(region, side, read)?;
    let [width, height] = region.size.map(|side| side as usize);
    if columns.len() != width || rows.len() != height {
        for (y, row) in rgba.chunks_exact_mut(width * 4).enumerate() {
            if rows.contains(&y) {
                row[..columns.start * 4].fill(0);
                row[columns.end * 4..].fill(0);
            } else {
                row.fill(0);
            }
        }
    }
    Ok(rgba)
}

impl CanvasExport {
    pub(super) fn from_request(node: &Node, kind: i64) -> Result<Option<Self>, String> {
        use crate::items::canvas_images::CanvasImageFormat;
        let value = node.text("canvas-request-text").unwrap_or_default();
        let directory = node
            .text("canvas-request-directory")
            .or_else(|| node.text("canvas-resource-directory"))
            .unwrap_or_default();
        let png = CanvasImageFormat::Standard(::image::ImageFormat::Png);
        let (format, path) = match kind {
            2 => (png, None),
            4 => (
                png,
                Some(crate::items::canvas_images::output_path(directory, value)),
            ),
            6 => {
                let path = crate::items::canvas_images::output_path(directory, value);
                (CanvasImageFormat::from_path(&path)?, Some(path))
            }
            7 => (CanvasImageFormat::from_mime_type(value)?, None),
            _ => return Ok(None),
        };
        Ok(Some(Self { format, path }))
    }

    pub(super) fn encode(self, size: [u32; 2], mut rgba: Vec<u8>) -> Result<String, String> {
        if !self.format.uses_premultiplied_pixels() {
            straight_alpha(&mut rgba);
        }
        if let Some(path) = self.path {
            crate::items::canvas_images::save(self.format, size, rgba, &path)?;
            Ok(String::new())
        } else {
            let bytes = crate::items::canvas_images::encode(self.format, size, rgba)?;
            let mut url = format!("data:{};base64,", self.format.mime_type());
            base64::engine::general_purpose::STANDARD.encode_string(bytes, &mut url);
            Ok(url)
        }
    }

    pub(super) fn start(
        self,
        size: [u32; 2],
        rgba: Vec<u8>,
    ) -> Result<mpsc::Receiver<Result<String, String>>, String> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let encode = move || {
            let _ = sender.send(self.encode(size, rgba));
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::Builder::new()
            .name("xrack-canvas-export".into())
            .spawn(encode)
            .map_err(|error| error.to_string())?;
        #[cfg(target_arch = "wasm32")]
        encode();
        Ok(receiver)
    }
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn canvas_export_crop_axis(offset: f64, extent: f64, scale: f32) -> (i64, u32) {
    let scale = f64::from(scale);
    let start = offset * scale;
    let rounded_start = start.round();
    if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&rounded_start) {
        let rounded_end = ((offset + extent) * scale).round();
        return (rounded_start as i64, (rounded_end - rounded_start) as u32);
    }

    // Compute the span after cancelling the large integer part. The crop
    // coordinate is only needed later when intersecting the device buffer.
    let phase = if start.is_finite() {
        offset.mul_add(scale, -start.trunc()).fract()
    } else {
        0.0
    };
    let round_relative = |value: f64, nonnegative: bool| {
        let lower = value.floor();
        let fraction = value - lower;
        if fraction > 0.5 || (fraction == 0.5 && nonnegative) {
            lower + 1.0
        } else {
            lower
        }
    };
    let rounded_end = round_relative(phase + extent * scale, offset >= -extent);
    let rounded_phase = round_relative(phase, offset >= 0.0);
    (rounded_start as i64, (rounded_end - rounded_phase) as u32)
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub(super) fn synchronous_canvas_export(
    drawing: &Node,
    target: CanvasExportTarget<'_>,
    scale: f32,
) -> Result<(CanvasExport, CanvasSnapshotRegion), String> {
    use crate::items::canvas_images::CanvasImageFormat;
    let (export, image_size) = match target {
        CanvasExportTarget::DataUrl(mime) => {
            let format = match mime.to_ascii_lowercase().as_str() {
                "" => CanvasImageFormat::Standard(::image::ImageFormat::Png),
                "image/png"
                | "image/bmp"
                | "image/jpeg"
                | "image/x-portable-pixmap"
                | "image/tiff"
                | "image/xpm" => CanvasImageFormat::from_mime_type(mime)?,
                _ => return Err("unsupported Canvas data URL MIME type".into()),
            };
            (CanvasExport { format, path: None }, [0, 0])
        }
        CanvasExportTarget::File { path, size } => {
            if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
                return Err("Canvas cannot save to a local path in a browser".into());
            }
            let path = crate::items::canvas_images::output_path(
                drawing
                    .text("canvas-resource-directory")
                    .unwrap_or_default(),
                path,
            );
            let format = CanvasImageFormat::from_path(&path)?;
            (
                CanvasExport {
                    format,
                    path: Some(path),
                },
                size,
            )
        }
    };
    let (origin, size) = if image_size.iter().all(|&side| side > 0) {
        let [width, height] = image_size.map(u32::try_from);
        (
            [0, 0],
            [
                width.map_err(|_| "invalid Canvas export width")?,
                height.map_err(|_| "invalid Canvas export height")?,
            ],
        )
    } else {
        // Qt crops its backing viewport image in device pixels. On a virtual
        // Canvas the crop origin is canvasWindow.topLeft(), including when
        // that origin causes part of the crop to fall outside the buffer.
        let [x, y] = ["canvas-offset-x", "canvas-offset-y"]
            .map(|name| xrack_runtime::canvas_logical_length(drawing, name).unwrap_or_default());
        let [width, height] = xrack_runtime::canvas_logical_viewport_size(drawing);
        let (x, width) = canvas_export_crop_axis(x, width, scale);
        let (y, height) = canvas_export_crop_axis(y, height, scale);
        ([x, y], [width, height])
    };
    Ok((
        export,
        CanvasSnapshotRegion {
            origin,
            size,
            resolution: CanvasResolution::DevicePixels(scale),
            content_coordinates: false,
            dither_origin: CanvasDitherOrigin::Source,
            tile: None,
        },
    ))
}

impl TiledCanvasReadback {
    pub(super) fn poll(&mut self, renderer: &mut Renderer) -> Poll<Result<Vec<u8>, String>> {
        let Some((tile, readback)) = self.pending.take() else {
            return Poll::Ready(Err("Canvas tile mapping is missing".into()));
        };
        match readback.try_pixels()? {
            Some(pixels) => {
                copy_pixel_tile(&mut self.rgba, self.region.output_size()[0], &pixels, tile)
            }
            None => {
                self.pending = Some((tile, readback));
                return Poll::Pending;
            }
        }
        // Release the mapped buffer before asking the next frame for another.
        drop(readback);
        let Some(tile) = self.tiles.next() else {
            return Poll::Ready(Ok(std::mem::take(&mut self.rgba)));
        };
        let (readback, _) = renderer.with_canvas_snapshot_frame(
            &self.scene,
            &self.drawing,
            self.region.for_tile(tile),
            CanvasCaptureSources::Frozen(&self.frozen),
            |renderer, window, size, frame| {
                renderer.begin_snapshot_frame(window, size[0], size[1], None, frame)
            },
        )?;
        self.pending = Some((tile, readback));
        Poll::Pending
    }
}

impl CanvasTransfer {
    pub(super) fn poll(
        &mut self,
        renderer: &mut Renderer,
        id: i64,
        poll_error: Option<&str>,
    ) -> Poll<Result<CanvasFrameResult, String>> {
        let mut result = CanvasFrameResult::new(id);
        match self {
            Self::Mapping { pixels, export } => {
                if let Some(error) = poll_error {
                    return Poll::Ready(Err(error.into()));
                }
                let Some(mut rgba) = pixels.try_pixels()? else {
                    return Poll::Pending;
                };
                let size = [pixels.width, pixels.height];
                if let Some(export) = export.take() {
                    *self = Self::Encoding(export.start(size, rgba)?);
                    return Poll::Pending;
                }
                straight_alpha(&mut rgba);
                result.pixels = TextureData2D::from_rgba8(size[0].into(), size[1].into(), rgba);
            }
            Self::Tiled { readback, export } => {
                if let Some(error) = poll_error {
                    return Poll::Ready(Err(error.into()));
                }
                let Poll::Ready(rgba) = readback.poll(renderer) else {
                    return Poll::Pending;
                };
                let mut rgba = rgba?;
                let [width, height] = readback.region.output_size();
                if let Some(export) = export.take() {
                    *self = Self::Encoding(export.start([width, height], rgba)?);
                    return Poll::Pending;
                }
                straight_alpha(&mut rgba);
                result.pixels = TextureData2D::from_rgba8(width.into(), height.into(), rgba);
            }
            Self::Encoding(receiver) => match receiver.try_recv() {
                Ok(url) => result.data_url = url?,
                Err(mpsc::TryRecvError::Empty) => return Poll::Pending,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Poll::Ready(Err("Canvas image encoder stopped".into()));
                }
            },
        }
        Poll::Ready(Ok(result))
    }
}

impl CanvasSnapshotRegion {
    pub(super) fn output_size(self) -> [u32; 2] {
        match self.resolution {
            CanvasResolution::Scale(scale) => self.size.map(|side| {
                let pixels = f64::from(side) * f64::from(scale);
                // Match device-space coordinate precision while it still
                // distinguishes consecutive pixel indices.
                if pixels <= f64::from(1_u32 << f32::MANTISSA_DIGITS) {
                    (pixels as f32).ceil() as u32
                } else {
                    pixels.ceil() as u32
                }
            }),
            CanvasResolution::ExplicitScale(scale) => self.size.map(|side| {
                let pixels = f64::from(side) * scale;
                let nearest = pixels.round();
                // A decimal product can land one floating-point step above
                // a whole pixel, as with 50 times 0.14.
                if (pixels - nearest).abs() <= f64::EPSILON * pixels {
                    nearest as u32
                } else {
                    pixels.ceil() as u32
                }
            }),
            CanvasResolution::DevicePixels(_) => self.size,
            CanvasResolution::Exact(size) => size,
        }
    }

    pub(super) fn export_size(self) -> Result<[u32; 2], String> {
        let size = self.output_size();
        if !TextureData2D::accepts_size(size) {
            return Err("invalid Canvas export size".into());
        }
        Ok(size)
    }

    pub(super) fn for_tile(self, tile: CanvasSnapshotTile) -> Self {
        Self {
            tile: Some(tile),
            ..self
        }
    }
}
