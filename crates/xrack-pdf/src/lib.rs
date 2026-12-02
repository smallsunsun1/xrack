//! Open a PDF once and render its pages independently of the UI renderer.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use hayro::hayro_syntax::object::ObjectIdentifier;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::TRANSPARENT;
use hayro::vello_cpu::{
    Pixmap, PixmapMut, RasterizerSettings, RenderContext, Resources, TargetInit,
};
use hayro::{RenderCache, RenderSettings, hayro_interpret::util::TransformExt};
use xrack_assets::{Raster, unpremultiply_rgba};
use xrack_runtime::{Image, LoadedImage};

mod layout;
pub use layout::{PdfPageBounds, PdfPageLayout};
mod text;
pub use text::{PdfPageText, PdfTextMatch};
mod navigation;
pub use navigation::{PdfDestination, PdfLink, PdfLocation, PdfOutlineEntry};

#[cfg(not(target_arch = "wasm32"))]
mod session;
#[cfg(not(target_arch = "wasm32"))]
pub use session::{PdfEvent, PdfPageRequest, PdfSession, PdfSource, PdfTileRequest};

/// Opt-in diagnostics for PDF work and viewer updates.
#[doc(hidden)]
pub mod profile {
    use std::sync::OnceLock;
    use std::time::Instant;

    pub fn enabled() -> bool {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED.get_or_init(|| std::env::var_os("XRACK_PROFILE_PDF").is_some_and(|v| v == "1"))
    }

    /// Monotonic microseconds from the first timestamp in this process.
    pub fn micros() -> u64 {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_micros() as u64
    }

    pub fn record(fields: std::fmt::Arguments<'_>) {
        eprintln!("xrack_pdf {fields}");
    }
}

/// A parsed PDF with zero-based page indices.
pub struct PdfDocument {
    document: Pdf,
    page_indices: OnceLock<HashMap<ObjectIdentifier, usize>>,
}

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("could not read PDF: {0}")]
    Read(#[from] std::io::Error),
    #[error("invalid PDF document")]
    InvalidDocument,
    #[error("PDF requires a password or the supplied password is incorrect")]
    Password,
    #[error("unsupported or invalid PDF encryption: {0}")]
    Encryption(String),
    #[error("PDF page index {index} is outside the {count} available pages")]
    PageIndex { index: usize, count: usize },
    #[error("invalid PDF page size")]
    PageSize,
    #[error("PDF page raster exceeds its size budget")]
    RasterSize,
    #[error("could not allocate PDF page pixels: {0}")]
    Allocation(#[source] std::collections::TryReserveError),
    #[error("could not encode PDF page image: {0}")]
    Encode(String),
}

impl PdfDocument {
    /// Open a local PDF.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, PdfError> {
        Self::from_bytes(std::fs::read(path)?)
    }

    /// Open PDF data from any source.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, PdfError> {
        Self::from_bytes_with_password(bytes, "")
    }

    /// Open PDF data with an optional document password.
    pub fn from_bytes_with_password(bytes: Vec<u8>, password: &str) -> Result<Self, PdfError> {
        let document = Pdf::new_with_password(bytes, password).map_err(|error| match error {
            LoadPdfError::Invalid => PdfError::InvalidDocument,
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => PdfError::Password,
            LoadPdfError::Decryption(error) => PdfError::Encryption(format!("{error:?}")),
        })?;
        Ok(Self {
            document,
            page_indices: OnceLock::new(),
        })
    }

    pub fn page_count(&self) -> usize {
        self.document.pages().len()
    }

    /// Dimensions of the visible page in PDF points, including its rotation.
    pub fn page_size(&self, index: usize) -> Result<[f64; 2], PdfError> {
        page_size(self.page(index)?)
    }

    /// Read the document's bookmark outline.
    pub fn outline(&self) -> Vec<PdfOutlineEntry> {
        navigation::outline(
            &self.document,
            self.page_indices
                .get_or_init(|| navigation::page_indices(&self.document)),
        )
    }

    /// Read the visible link annotation bounds and supported targets for a page.
    pub fn page_links(&self, index: usize) -> Result<Vec<PdfLink>, PdfError> {
        let page = self.page(index)?;
        Ok(navigation::links(
            page,
            &self.document,
            self.page_indices
                .get_or_init(|| navigation::page_indices(&self.document)),
        ))
    }

    /// Extract Unicode text and glyph bounds in the page's visible coordinate system.
    pub fn page_text(&self, index: usize) -> Result<PdfPageText, PdfError> {
        let page = self.page(index)?;
        Ok(text::extract(page, page_size(page)?))
    }

    /// Render a page to exact pixel dimensions with straight RGBA8 and a transparent background.
    pub fn render_page(&self, index: usize, size: [u32; 2]) -> Result<Raster, PdfError> {
        let page = self.page(index)?;
        let dimensions = page_size(page)?;
        let size =
            xrack_assets::validate_canvas_image_size(size).map_err(|_| PdfError::RasterSize)?;
        rasterize(
            page,
            dimensions,
            size,
            [0, 0, size[0], size[1]],
            &RenderCache::new(),
        )
    }

    /// Render a page for use as an XRack `image` value.
    pub fn render_image(&self, index: usize, size: [u32; 2]) -> Result<Image, PdfError> {
        xrack_assets::validate_image_size(size).map_err(|_| PdfError::RasterSize)?;
        raster_image(self.render_page(index, size)?)
    }

    /// Render part of a page directly into a local pixel buffer. The region
    /// is [x, y, width, height] in top-left pixels at the given full-page size.
    /// Only the region counts toward the output raster budget.
    pub fn render_region(
        &self,
        index: usize,
        page_pixels: [u32; 2],
        region: [u32; 4],
    ) -> Result<Raster, PdfError> {
        self.render_region_cached(index, page_pixels, region, &RenderCache::new())
    }

    fn render_region_cached<'a>(
        &'a self,
        index: usize,
        page_pixels: [u32; 2],
        region: [u32; 4],
        cache: &RenderCache<'a>,
    ) -> Result<Raster, PdfError> {
        let [_, _, width, height] = region;
        region_end(page_pixels, region)?;
        xrack_assets::validate_canvas_image_size([width, height])
            .map_err(|_| PdfError::RasterSize)?;
        let page = self.page(index)?;
        rasterize(page, page_size(page)?, page_pixels, region, cache)
    }

    /// Render a page region for use as an XRack image.
    pub fn render_region_image(
        &self,
        index: usize,
        page_pixels: [u32; 2],
        region: [u32; 4],
    ) -> Result<Image, PdfError> {
        xrack_assets::validate_image_size([region[2], region[3]])
            .map_err(|_| PdfError::RasterSize)?;
        raster_image(self.render_region(index, page_pixels, region)?)
    }

    /// Render a page tile with a one-pixel sampling border inside the page.
    /// The specified region is the visible interior of the image.
    pub fn render_tile_image(
        &self,
        index: usize,
        page_pixels: [u32; 2],
        region: [u32; 4],
    ) -> Result<Image, PdfError> {
        self.render_tile_cached(index, page_pixels, region, &RenderCache::new())
    }

    fn render_tile_cached<'a>(
        &'a self,
        index: usize,
        page_pixels: [u32; 2],
        region: [u32; 4],
        cache: &RenderCache<'a>,
    ) -> Result<Image, PdfError> {
        let tile = TileRaster::new(page_pixels, region)?;
        tile.image(
            self.render_region_cached(index, page_pixels, tile.padded, cache)?
                .rgba,
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn render_tile_batch<'a>(
        &'a self,
        index: usize,
        page_pixels: [u32; 2],
        regions: &[[u32; 4]],
        cache: &RenderCache<'a>,
    ) -> Result<Vec<Image>, PdfError> {
        let tiles = regions
            .iter()
            .map(|&region| TileRaster::new(page_pixels, region))
            .collect::<Result<Vec<_>, _>>()?;
        let union = tiles
            .iter()
            .map(|tile| tile.padded)
            .reduce(region_union)
            .ok_or(PdfError::RasterSize)?;
        let [left, top, width, height] = union;
        if u64::from(width) * u64::from(height) > MAX_TILE_BATCH_PIXELS {
            return Err(PdfError::RasterSize);
        }
        xrack_assets::validate_image_size([width, height]).map_err(|_| PdfError::RasterSize)?;
        let raster = self.render_region_cached(index, page_pixels, union, cache)?;
        let backing = LoadedImage::from_rgba8(raster.size, raster.rgba)
            .ok_or(PdfError::RasterSize)?
            .with_recent_texture();
        let [width, height] = [width, height].map(f64::from);
        tiles
            .into_iter()
            .map(|tile| {
                let [x, y, ..] = tile.padded;
                let [offset_x, offset_y, visible_width, visible_height] = tile.window;
                let x = f64::from(x + offset_x - left);
                let y = f64::from(y + offset_y - top);
                backing
                    .clone()
                    .with_sampling_clip([
                        x / width,
                        y / height,
                        (x + f64::from(visible_width)) / width,
                        (y + f64::from(visible_height)) / height,
                    ])
                    .map(Image::Loaded)
                    .ok_or(PdfError::RasterSize)
            })
            .collect()
    }

    fn page(&self, index: usize) -> Result<&Page<'_>, PdfError> {
        self.document
            .pages()
            .get(index)
            .ok_or_else(|| PdfError::PageIndex {
                index,
                count: self.page_count(),
            })
    }
}

#[cfg(not(target_arch = "wasm32"))]
const MAX_TILE_BATCH_PIXELS: u64 = 2050 * 2050;

struct TileRaster {
    padded: [u32; 4],
    window: [u32; 4],
}

impl TileRaster {
    fn new(page_pixels: [u32; 2], region: [u32; 4]) -> Result<Self, PdfError> {
        let [x, y, width, height] = region;
        let [right, bottom] = region_end(page_pixels, region)?;
        let left = x.saturating_sub(1);
        let top = y.saturating_sub(1);
        let padded = [
            left,
            top,
            right.saturating_add(1).min(page_pixels[0]) - left,
            bottom.saturating_add(1).min(page_pixels[1]) - top,
        ];
        xrack_assets::validate_image_size([padded[2], padded[3]])
            .map_err(|_| PdfError::RasterSize)?;
        Ok(Self {
            padded,
            window: [x - left, y - top, width, height],
        })
    }

    fn image(&self, rgba: Vec<u8>) -> Result<Image, PdfError> {
        let size = [self.padded[2], self.padded[3]];
        let image = if self.window == [0, 0, size[0], size[1]] {
            LoadedImage::from_rgba8(size, rgba)
        } else {
            LoadedImage::from_rgba8_window(size, rgba, self.window)
        };
        image
            .map(|image| Image::Loaded(image.with_recent_texture()))
            .ok_or(PdfError::RasterSize)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn region_union(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let x = a[0].min(b[0]);
    let y = a[1].min(b[1]);
    [
        x,
        y,
        (a[0] + a[2]).max(b[0] + b[2]) - x,
        (a[1] + a[3]).max(b[1] + b[3]) - y,
    ]
}

fn region_end(
    [page_width, page_height]: [u32; 2],
    [x, y, width, height]: [u32; 4],
) -> Result<[u32; 2], PdfError> {
    let right = x
        .checked_add(width)
        .filter(|&end| width != 0 && end <= page_width);
    let bottom = y
        .checked_add(height)
        .filter(|&end| height != 0 && end <= page_height);
    right
        .zip(bottom)
        .map(|(right, bottom)| [right, bottom])
        .ok_or(PdfError::RasterSize)
}

fn raster_image(raster: Raster) -> Result<Image, PdfError> {
    LoadedImage::from_rgba8(raster.size, raster.rgba)
        .map(Image::Loaded)
        .ok_or(PdfError::RasterSize)
}

fn page_size(page: &Page<'_>) -> Result<[f64; 2], PdfError> {
    let (width, height) = page.render_dimensions();
    let dimensions = [f64::from(width), f64::from(height)];
    if dimensions
        .into_iter()
        .any(|side| !side.is_finite() || side <= 0.0 || side > f64::from(u32::MAX))
    {
        return Err(PdfError::PageSize);
    }
    Ok(dimensions)
}

// Use the same page transform for every tile. The software rasterizer accepts
// u16 dimensions per target, so wide page output is assembled row by row.
const TILE_EDGE: u32 = 8192;

fn rasterize<'a>(
    page: &'a Page<'a>,
    [page_width, page_height]: [f64; 2],
    [full_width, full_height]: [u32; 2],
    [left, top, width, height]: [u32; 4],
    cache: &RenderCache<'a>,
) -> Result<Raster, PdfError> {
    let started = profile::enabled().then(profile::micros);
    let mut interpret_us = 0;
    let mut raster_us = 0;
    let stride = width as usize * 4;
    let len = stride * height as usize;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(len).map_err(PdfError::Allocation)?;
    rgba.resize(len, 0);

    let page_transform = Affine::scale_non_uniform(
        f64::from(full_width) / page_width,
        f64::from(full_height) / page_height,
    ) * page.initial_transform(true).to_kurbo();
    let interpret = Default::default();
    let render = RenderSettings::default();
    let raster = RasterizerSettings {
        target_init: TargetInit::Clear(TRANSPARENT),
        ..Default::default()
    };
    let mut resources = Resources::default();
    for y in (0..height).step_by(TILE_EDGE as usize) {
        for x in (0..width).step_by(TILE_EDGE as usize) {
            let tile_width = (width - x).min(TILE_EDGE) as u16;
            let tile_height = (height - y).min(TILE_EDGE) as u16;
            let mut ctx = RenderContext::new(tile_width, tile_height);
            let transform =
                Affine::translate((-f64::from(left + x), -f64::from(top + y))) * page_transform;
            let interpret_started = started.map(|_| profile::micros());
            hayro::render_into(page, cache, &interpret, &render, &mut ctx, transform);
            ctx.flush();
            let raster_started = interpret_started.map(|start| {
                let end = profile::micros();
                interpret_us += end - start;
                end
            });
            // Most viewer requests fit one target. Let Vello write into the
            // already allocated output instead of copying a second pixmap.
            if width <= TILE_EDGE && height <= TILE_EDGE {
                let target = PixmapMut::new(tile_width, tile_height, &mut rgba)
                    .ok_or(PdfError::RasterSize)?;
                ctx.render_with(target, &mut resources, raster);
                if let Some(start) = raster_started {
                    raster_us += profile::micros() - start;
                }
                break;
            }
            let mut pixmap = Pixmap::new(tile_width, tile_height);
            ctx.render_with(&mut pixmap, &mut resources, raster);
            let row_bytes = usize::from(tile_width) * 4;
            let base = y as usize * stride + x as usize * 4;
            for (row, pixels) in pixmap
                .data_as_u8_slice()
                .chunks_exact(row_bytes)
                .enumerate()
            {
                let start = base + row * stride;
                rgba[start..start + row_bytes].copy_from_slice(pixels);
            }
            if let Some(start) = raster_started {
                raster_us += profile::micros() - start;
            }
        }
    }
    let alpha_started = started.map(|_| profile::micros());
    unpremultiply_rgba(&mut rgba);
    if let (Some(start), Some(alpha)) = (started, alpha_started) {
        let end = profile::micros();
        profile::record(format_args!(
            "event=raster_detail start_us={start} end_us={end} interpret_us={interpret_us} pixels_us={raster_us} alpha_us={} width={width} height={height}",
            end - alpha,
        ));
    }
    Ok(Raster {
        size: [width, height],
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    pub(super) fn two_page_pdf() -> std::io::Result<Vec<u8>> {
        let first = "q /A gs 1 0 0 rg 0 0 4 4 re f Q";
        let second = "0 0 1 rg 0 0 8 4 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 8 4] /Resources << /ExtGState << /A 5 0 R >> >> /Contents 6 0 R >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 8 4] /Contents 7 0 R >>".to_owned(),
            "<< /Type /ExtGState /ca 0.5 >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{first}\nendstream", first.len()),
            format!("<< /Length {} >>\nstream\n{second}\nendstream", second.len()),
        ];
        pdf_objects(&objects.iter().map(String::as_str).collect::<Vec<_>>())
    }

    pub(super) fn pdf_objects(objects: &[&str]) -> std::io::Result<Vec<u8>> {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            writeln!(bytes, "{} 0 obj\n{object}\nendobj", i + 1)?;
        }
        let xref = bytes.len();
        writeln!(bytes, "xref\n0 {}\n0000000000 65535 f ", objects.len() + 1)?;
        for offset in offsets {
            writeln!(bytes, "{offset:010} 00000 n ")?;
        }
        writeln!(
            bytes,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            objects.len() + 1
        )?;
        Ok(bytes)
    }

    #[test]
    fn a_shared_hayro_cache_matches_fresh_tiles_across_zoom_and_offsets()
    -> Result<(), Box<dyn std::error::Error>> {
        let pdf = PdfDocument::from_bytes(two_page_pdf()?)?;
        let cache = RenderCache::new();
        for (size, region) in [
            ([128, 64], [10, 20, 35, 40]),
            ([256, 128], [60, 20, 64, 64]),
            ([128, 64], [37, 3, 40, 51]),
        ] {
            let cached = pdf.render_tile_cached(0, size, region, &cache)?;
            assert_eq!(cached, pdf.render_tile_image(0, size, region)?);
        }
        Ok(())
    }

    #[test]
    fn cropped_rotated_page_matches_full_raster_and_budgets_only_the_region()
    -> Result<(), Box<dyn std::error::Error>> {
        let document = PdfDocument::from_bytes(pdf_objects(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 8 4] /CropBox [1 0 7 4] /Rotate 90 /Resources << /ExtGState << /A 4 0 R >> >> /Contents 5 0 R >>",
            "<< /Type /ExtGState /ca 0.5 >>",
            "<< /Length 27 >>\nstream\n/A gs 1 0 0 rg 2 1 3 2 re f\nendstream",
        ])?)?;
        let size = [32, 48];
        let full = document.render_page(0, size)?;
        assert!(full.rgba.chunks_exact(4).any(|p| p == [255, 0, 0, 128]));
        let region = document.render_region(0, size, [6, 13, 17, 25])?;
        assert_eq!(region.size, [17, 25]);
        for (row, actual) in region.rgba.chunks_exact(17 * 4).enumerate() {
            let start = ((row + 13) * 32 + 6) * 4;
            assert_eq!(actual, &full.rgba[start..start + actual.len()]);
        }
        let tile = document.render_tile_image(0, size, [6, 13, 17, 25])?;
        let tile = xrack_runtime::ImageAsset::from(tile);
        assert_eq!(tile.sampling_window(), Some([1, 1, 17, 25]));
        assert_eq!(
            tile.pixels().ok_or("missing tile pixels")?.bytes,
            document.render_region(0, size, [5, 12, 19, 27])?.rgba,
        );
        assert_eq!(
            document
                .render_region_image(0, [70_000, 60_000], [30_000, 30_000, 32, 40])?
                .size(),
            [32, 40],
        );
        for region in [
            [u32::MAX, 0, 1, 1],
            [31, 0, 2, 1],
            [0, 0, 0, 1],
            [0, 48, 1, 1],
        ] {
            assert!(matches!(
                document.render_region(0, size, region),
                Err(PdfError::RasterSize)
            ));
        }
        Ok(())
    }

    #[test]
    fn renders_each_page_at_requested_size_and_preserves_alpha()
    -> Result<(), Box<dyn std::error::Error>> {
        let document = PdfDocument::from_bytes(two_page_pdf()?)?;
        assert_eq!(document.page_count(), 2);
        assert_eq!(document.page_size(1)?, [8.0, 4.0]);
        assert!(matches!(
            document.page_size(2),
            Err(PdfError::PageIndex { index: 2, count: 2 })
        ));

        for size in [[8, 4], [16, 8], [32, 8], [8200, 4]] {
            let page = document.render_page(0, size)?;
            assert_eq!(page.size, size);
            assert_eq!(&page.rgba[..4], &[255, 0, 0, 128]);
            assert_eq!(&page.rgba[page.rgba.len() - 4..], &[0, 0, 0, 0]);
        }
        let next = document.render_page(1, [16, 8])?;
        assert!(
            next.rgba
                .chunks_exact(4)
                .all(|pixel| pixel == [0, 0, 255, 255])
        );
        let image = xrack_runtime::ImageAsset::from(document.render_image(1, [16, 8])?);
        let pixels = image.pixels().ok_or("missing PDF image pixels")?;
        assert_eq!(pixels.format, xrack_runtime::ImageFormat::Rgba8);
        assert_eq!(pixels.size, [16, 8]);
        assert_eq!(pixels.bytes, next.rgba);
        assert!(matches!(
            document.render_page(0, [20_000, 20_000]),
            Err(PdfError::RasterSize)
        ));
        assert!(PdfDocument::from_bytes(b"%PDF-1.4\n".to_vec()).is_err());
        Ok(())
    }
}
