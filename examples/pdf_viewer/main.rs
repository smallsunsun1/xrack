use clap::Parser;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use pdf_viewer_ui::{PdfOutlineItem, PdfViewerDemo};
use xrack::pdf::{
    PdfError, PdfEvent, PdfLink, PdfOutlineEntry, PdfPageBounds, PdfPageLayout, PdfPageRequest,
    PdfSession, PdfSource, PdfTileRequest, profile,
};
use xrack::{Image, Length};

mod interaction;
use interaction::{Selection, ViewPosition};

const SAMPLE: &[u8] = include_bytes!("sample.pdf");
const PAGE_MARGIN: f64 = 12.0;

#[derive(Default)]
struct Reader {
    options: ViewerOptions,
    sizes: Vec<[f64; 2]>,
    layout: Option<PdfPageLayout>,
    zoom: f64,
    viewport_width: f64,
    viewport_height: f64,
    viewport_offset: [f64; 2],
    outline: Vec<PdfOutlineEntry>,
    history: Vec<ViewPosition>,
    selection: Selection,
    single: Option<(PdfPageRequest, f64)>,
    visible: BTreeMap<usize, VisiblePage>,
    frame_tiles: BTreeMap<usize, Vec<TileUpdate>>,
    first_tile_published: bool,
    current: Option<usize>,
    jump_target: Option<usize>,
    query: String,
    search_revision: Option<i64>,
    matches: Vec<(usize, PdfPageBounds)>,
    selected_match: Option<usize>,
    searching: bool,
}

struct VisiblePage {
    request: PdfPageRequest,
    bounds: PdfPageBounds,
    tiles: BTreeMap<[u32; 2], VisibleTile>,
    fallback: Vec<FallbackTile>,
    next_fallback: u64,
    links: Arc<[PdfLink]>,
}

struct VisibleTile {
    request: PdfTileRequest,
    image: Option<Image>,
    error: String,
}

/// A still-visible portion of a tile from an earlier zoom. Its bounds are
/// stored in page-relative coordinates so it follows subsequent zoom changes.
struct FallbackTile {
    key: String,
    region: PageRegion,
    image: Image,
}

#[derive(Clone, Copy)]
struct PageRegion {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl PageRegion {
    fn in_page(self, page: PdfPageBounds) -> PdfPageBounds {
        PdfPageBounds {
            x: page.x + self.left * page.width,
            y: page.y + self.top * page.height,
            width: (self.right - self.left) * page.width,
            height: (self.bottom - self.top) * page.height,
        }
    }

    fn intersection(self, other: Self) -> Option<Self> {
        let result = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (result.left < result.right && result.top < result.bottom).then_some(result)
    }

    fn subtract(self, cut: Self) -> impl Iterator<Item = Self> {
        [
            PageRegion {
                bottom: cut.top,
                ..self
            },
            PageRegion {
                top: cut.bottom,
                ..self
            },
            PageRegion {
                top: cut.top,
                bottom: cut.bottom,
                right: cut.left,
                ..self
            },
            PageRegion {
                top: cut.top,
                bottom: cut.bottom,
                left: cut.right,
                ..self
            },
        ]
        .into_iter()
        .filter(|piece| piece.left < piece.right && piece.top < piece.bottom)
    }
}

impl FallbackTile {
    fn publish(&self, ui: &mut PdfViewerDemo, page: PdfPageBounds) {
        let bounds = self.region.in_page(page);
        ui.invoke_multi_tile(
            self.key.clone(),
            Length(bounds.x),
            Length(bounds.y),
            Length(bounds.width),
            Length(bounds.height),
            self.image.clone(),
        );
    }

    fn clip(&self, piece: PageRegion) -> Option<Image> {
        let old = self.region;
        let dx = old.right - old.left;
        let dy = old.bottom - old.top;
        let Image::Loaded(image) = &self.image else {
            return None;
        };
        image
            .clone()
            .with_sampling_clip([
                (piece.left - old.left) / dx,
                (piece.top - old.top) / dy,
                (piece.right - old.left) / dx,
                (piece.bottom - old.top) / dy,
            ])
            .map(Image::Loaded)
    }
}

struct TileUpdate {
    request: PdfTileRequest,
    result: Result<Image, PdfError>,
    links: Arc<[PdfLink]>,
}

const TILE_EDGE: u32 = 1024;
const MAX_FALLBACK_FRAGMENTS: usize = 128;

#[derive(Clone, Copy)]
struct ViewerOptions {
    tile_edge: u32,
    frame_coalesce: bool,
}

impl Default for ViewerOptions {
    fn default() -> Self {
        Self {
            tile_edge: TILE_EDGE,
            frame_coalesce: false,
        }
    }
}

fn tile_edge([width, height]: [u32; 2], configured: u32) -> u32 {
    let longest = width.max(height);
    // An ordinary page can fit the same pixel budget even if one side is longer.
    if longest <= 1536 && width * height <= TILE_EDGE * TILE_EDGE {
        longest
    } else {
        configured
    }
}

impl VisibleTile {
    fn new(page: PdfPageRequest, x: u32, y: u32, edge: u32) -> Self {
        let right = x.saturating_add(edge).min(page.size[0]);
        let bottom = y.saturating_add(edge).min(page.size[1]);
        Self {
            request: PdfTileRequest {
                page,
                region: [x, y, right - x, bottom - y],
            },
            image: None,
            error: String::new(),
        }
    }

    fn ready(&self) -> bool {
        self.image.is_some() || !self.error.is_empty()
    }

    fn key(&self) -> String {
        let [x, y, ..] = self.request.region;
        format!("{}:{x}:{y}", self.request.page.page)
    }

    fn unpublish(&self, ui: &mut PdfViewerDemo) {
        if self.image.is_some() {
            ui.invoke_remove_multi_tile(self.key());
        }
    }

    fn publish(&self, ui: &mut PdfViewerDemo, bounds: PdfPageBounds) {
        let Some(image) = self.image.as_ref() else {
            return;
        };
        let bounds = self.bounds_in(bounds);
        ui.invoke_multi_tile(
            self.key(),
            Length(bounds.x),
            Length(bounds.y),
            Length(bounds.width),
            Length(bounds.height),
            image.clone(),
        );
    }

    fn region(&self) -> PageRegion {
        let [full_width, full_height] = self.request.page.size.map(f64::from);
        let [x, y, width, height] = self.request.region;
        PageRegion {
            left: f64::from(x) / full_width,
            top: f64::from(y) / full_height,
            right: f64::from(x + width) / full_width,
            bottom: f64::from(y + height) / full_height,
        }
    }

    fn bounds_in(&self, page: PdfPageBounds) -> PdfPageBounds {
        self.region().in_page(page)
    }

    fn distance_to(&self, page: PdfPageBounds, [x, y]: [f64; 2]) -> f64 {
        let bounds = self.bounds_in(page);
        let dx = bounds.x + bounds.width / 2.0 - x;
        let dy = bounds.y + bounds.height / 2.0 - y;
        dx * dx + dy * dy
    }
}

fn tile_origins(
    page_start: f64,
    page_length: f64,
    pixels: u32,
    viewport_start: f64,
    viewport_length: f64,
    edge: u32,
) -> std::ops::Range<u32> {
    let start = (viewport_start - page_start).max(0.0);
    let end = (viewport_start + viewport_length - page_start).min(page_length);
    if start >= end {
        return 0..0;
    }
    let scale = f64::from(pixels) / page_length;
    let first = (start * scale).floor() as u32 / edge * edge;
    let end = ((end * scale).ceil() as u32).min(pixels);
    first..end
}

impl VisiblePage {
    fn publish_paper(&self, ui: &mut PdfViewerDemo) {
        let bounds = self.bounds;
        ui.invoke_multi_page(
            self.request.page as i64,
            Length(bounds.x),
            Length(bounds.y),
            Length(bounds.width),
            Length(bounds.height),
            Image::default(),
        );
    }

    fn unpublish(&self, ui: &mut PdfViewerDemo) {
        for tile in self.tiles.values() {
            tile.unpublish(ui);
        }
        for tile in &self.fallback {
            ui.invoke_remove_multi_tile(tile.key.clone());
        }
    }

    fn add_fallback(&mut self, ui: &mut PdfViewerDemo, region: PageRegion, image: Image) {
        let key = format!("fallback:{}:{}", self.request.page, self.next_fallback);
        self.next_fallback += 1;
        let tile = FallbackTile { key, region, image };
        tile.publish(ui, self.bounds);
        self.fallback.push(tile);
    }

    fn trim_fallback(&mut self, ui: &mut PdfViewerDemo) {
        let keep = if self.tiles.values().all(|tile| tile.image.is_some()) {
            0
        } else {
            MAX_FALLBACK_FRAGMENTS
        };
        let discard = self.fallback.len().saturating_sub(keep);
        for tile in self.fallback.drain(..discard) {
            ui.invoke_remove_multi_tile(tile.key);
        }
    }

    fn reconcile_fallback(&mut self, ui: &mut PdfViewerDemo, coverage: &[PageRegion]) {
        if self.tiles.values().all(|tile| tile.image.is_some()) {
            // An entire visible batch is ready. No intermediate cuts are needed.
            self.trim_fallback(ui);
            return;
        }
        for old in std::mem::take(&mut self.fallback) {
            if !coverage
                .iter()
                .any(|region| old.region.intersection(*region).is_some())
            {
                self.fallback.push(old);
                continue;
            }
            let mut uncovered = vec![old.region];
            let mut next = Vec::new();
            for &region in coverage {
                for piece in uncovered.drain(..) {
                    if let Some(cut) = piece.intersection(region) {
                        next.extend(piece.subtract(cut));
                    } else {
                        next.push(piece);
                    }
                }
                std::mem::swap(&mut uncovered, &mut next);
            }
            ui.invoke_remove_multi_tile(old.key.clone());
            for piece in uncovered {
                if let Some(image) = old.clip(piece) {
                    self.add_fallback(ui, piece, image);
                }
            }
        }
        self.trim_fallback(ui);
    }

    fn update(
        &mut self,
        ui: &mut PdfViewerDemo,
        request: PdfPageRequest,
        bounds: PdfPageBounds,
        viewport: PdfPageBounds,
        configured_edge: u32,
    ) -> bool {
        let mut added = false;
        if self.request != request {
            for tile in std::mem::take(&mut self.tiles).into_values() {
                tile.unpublish(ui);
                let region = tile.region();
                if let Some(image) = tile.image {
                    self.add_fallback(ui, region, image);
                }
            }
            self.request = request;
        }
        let edge = tile_edge(request.size, configured_edge);
        let xs = tile_origins(
            bounds.x,
            bounds.width,
            request.size[0],
            viewport.x,
            viewport.width,
            edge,
        );
        let ys = tile_origins(
            bounds.y,
            bounds.height,
            request.size[1],
            viewport.y,
            viewport.height,
            edge,
        );
        self.tiles.retain(|[y, x], tile| {
            let keep = xs.contains(x) && ys.contains(y);
            if !keep {
                tile.unpublish(ui);
            }
            keep
        });
        if !xs.is_empty() {
            for y in ys.step_by(edge as usize) {
                for x in xs.clone().step_by(edge as usize) {
                    if let std::collections::btree_map::Entry::Vacant(slot) =
                        self.tiles.entry([y, x])
                    {
                        slot.insert(VisibleTile::new(request, x, y, edge));
                        added = true;
                    }
                }
            }
        }
        let geometry_changed = self.bounds != bounds;
        if geometry_changed {
            self.bounds = bounds;
            self.publish_paper(ui);
            for tile in self.tiles.values() {
                tile.publish(ui, bounds);
            }
        }
        self.fallback.retain(|tile| {
            let rect = tile.region.in_page(bounds);
            let visible = rect.x < viewport.x + viewport.width
                && viewport.x < rect.x + rect.width
                && rect.y < viewport.y + viewport.height
                && viewport.y < rect.y + rect.height;
            if !visible {
                ui.invoke_remove_multi_tile(tile.key.clone());
            } else if geometry_changed {
                tile.publish(ui, bounds);
            }
            visible
        });
        self.trim_fallback(ui);
        added
    }

    fn wants_tile(&self, request: PdfTileRequest) -> bool {
        let [x, y, ..] = request.region;
        self.request == request.page
            && self
                .tiles
                .get(&[y, x])
                .is_some_and(|tile| tile.request == request)
    }

    fn tile_results(
        &mut self,
        ui: &mut PdfViewerDemo,
        updates: impl IntoIterator<Item = TileUpdate>,
    ) -> bool {
        let started = profile::enabled().then(profile::micros);
        let old_fragments = self.fallback.len();
        let mut changed = false;
        let mut published = Vec::new();
        let mut coverage = Vec::new();
        for TileUpdate {
            request,
            result,
            links,
        } in updates
        {
            let [x, y, ..] = request.region;
            if request.page != self.request {
                continue;
            }
            let Some(tile) = self
                .tiles
                .get_mut(&[y, x])
                .filter(|tile| tile.request == request)
            else {
                continue;
            };
            changed = true;
            self.links = links;
            match result {
                Ok(image) => {
                    tile.image = Some(image);
                    tile.error.clear();
                    if !published.contains(&[y, x]) {
                        published.push([y, x]);
                        coverage.push(tile.region());
                    }
                }
                Err(error) => tile.error = error.to_string(),
            }
        }
        if !coverage.is_empty() {
            self.reconcile_fallback(ui, &coverage);
            for key in &published {
                self.tiles[key].publish(ui, self.bounds);
            }
        }
        if changed && let Some(started) = started {
            let request = self.request;
            profile::record(format_args!(
                "event=ui_tiles document={} page={} width={} height={} start_us={started} end_us={} ready={} fallback_before={old_fragments} fallback_after={}",
                request.document,
                request.page,
                request.size[0],
                request.size[1],
                profile::micros(),
                published.len(),
                self.fallback.len(),
            ));
        }
        changed
    }

    #[cfg(test)]
    fn tile_result(
        &mut self,
        ui: &mut PdfViewerDemo,
        request: PdfTileRequest,
        result: Result<Image, PdfError>,
        links: Arc<[PdfLink]>,
    ) -> bool {
        self.tile_results(
            ui,
            [TileUpdate {
                request,
                result,
                links,
            }],
        )
    }
}

fn request(
    document: i64,
    page: usize,
    points: [f64; 2],
    zoom: f64,
    pixel_ratio: f64,
) -> PdfPageRequest {
    let max_edge = f64::from(xrack::assets::MAX_IMAGE_DIMENSION);
    let scale = (zoom * pixel_ratio).min(max_edge / points[0].max(points[1]));
    let size = points.map(|side| (side * scale).round().clamp(1.0, max_edge) as u32);
    PdfPageRequest {
        document,
        page,
        size,
    }
}

fn source(path: String) -> PdfSource {
    if path.is_empty() {
        PdfSource::Bytes(SAMPLE.to_vec())
    } else {
        PdfSource::File(path.into())
    }
}

impl Reader {
    fn reset_document(&mut self) {
        *self = Self {
            options: self.options,
            ..Self::default()
        };
    }

    fn viewport(
        &mut self,
        ui: &mut PdfViewerDemo,
        session: &PdfSession,
        [x, mut y]: [f64; 2],
        [width, height]: [f64; 2],
        zoom: f64,
    ) {
        if self.sizes.is_empty() || width <= 0.0 || height <= 0.0 {
            return;
        }
        let geometry_changed =
            self.layout.is_none() || self.zoom != zoom || self.viewport_width != width;
        if geometry_changed {
            let anchor = self.layout.as_ref().and_then(|layout| {
                let page = layout.page_at(y)?;
                let bounds = layout.page(page)?;
                Some((page, (y - bounds.y) / bounds.height))
            });
            let layout = PdfPageLayout::new(&self.sizes, zoom, PAGE_MARGIN, width);
            let [w, h] = layout.extent();
            ui.invoke_multi_size(Length(w), Length(h));
            if self.zoom != zoom
                && let Some((page, fraction)) = anchor
                && let Some(bounds) = layout.page(page)
            {
                y = (bounds.y + bounds.height * fraction).clamp(0.0, (h - height).max(0.0));
                ui.invoke_multi_scroll(Length(x), Length(y));
            }
            self.layout = Some(layout);
            self.zoom = zoom;
            self.viewport_width = width;
        }

        let [previous_x, previous_y] = self.viewport_offset;
        let direction = if geometry_changed {
            [0.0, 0.0]
        } else {
            [x - previous_x, y - previous_y]
        };
        let priority_point = [
            x + width / 2.0 + direction[0].clamp(-width / 4.0, width / 4.0),
            y + height / 2.0 + direction[1].clamp(-height / 4.0, height / 4.0),
        ];
        self.viewport_height = height;
        self.viewport_offset = [x, y];
        let Some(layout) = &self.layout else { return };
        let rows = layout.visible_pages(y, height);
        let selection_geometry_changed =
            geometry_changed || self.visible.keys().copied().ne(rows.clone());
        self.current = self
            .jump_target
            .take()
            .filter(|page| rows.contains(page))
            .or_else(|| layout.page_at(y));
        let document = ui.get_document_id();
        let viewport = PdfPageBounds {
            x,
            y,
            width,
            height,
        };
        let pixel_ratio = ui.get_device_pixel_ratio();
        self.visible.retain(|index, visible| {
            if rows.contains(index) {
                return true;
            }
            visible.unpublish(ui);
            ui.invoke_remove_multi_page(*index as i64);
            false
        });
        for page in rows {
            let Some(bounds) = layout.page(page) else {
                continue;
            };
            let req = PdfPageRequest {
                document,
                page,
                size: [bounds.width, bounds.height]
                    .map(|side| (side * pixel_ratio).round().max(1.0) as u32),
            };
            let visible = self.visible.entry(page).or_insert_with(|| {
                let visible = VisiblePage {
                    request: req,
                    bounds,
                    tiles: BTreeMap::new(),
                    fallback: Vec::new(),
                    next_fallback: 0,
                    links: Arc::default(),
                };
                visible.publish_paper(ui);
                visible
            });
            if visible.update(ui, req, bounds, viewport, self.options.tile_edge) {
                self.first_tile_published = false;
            }
        }
        let visible = &self.visible;
        self.frame_tiles.retain(|index, updates| {
            updates.retain(|update| {
                visible
                    .get(index)
                    .is_some_and(|page| page.wants_tile(update.request))
            });
            !updates.is_empty()
        });
        let mut requests = self
            .visible
            .values()
            .flat_map(|page| {
                page.tiles
                    .values()
                    .map(move |tile| (tile.distance_to(page.bounds, priority_point), tile.request))
            })
            .collect::<Vec<_>>();
        requests.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        let prefetch = self.prefetch_tiles(document, viewport, direction, pixel_ratio);
        session.set_tiles_with_prefetch(
            document,
            requests.into_iter().map(|(_, request)| request),
            prefetch,
        );
        if profile::enabled() {
            profile::record(format_args!(
                "event=viewport document={document} time_us={} zoom={zoom} x={x} y={y} width={width} height={height}",
                profile::micros(),
            ));
        }
        self.publish_status(ui);
        self.highlight(ui);
        if selection_geometry_changed {
            self.refresh_selection(ui);
        }
    }

    fn prefetch_tiles(
        &self,
        document: i64,
        viewport: PdfPageBounds,
        direction: [f64; 2],
        pixel_ratio: f64,
    ) -> Vec<PdfTileRequest> {
        let Some(layout) = &self.layout else {
            return Vec::new();
        };
        let distance = f64::from(self.options.tile_edge) / pixel_ratio;
        let [dx, dy] = direction;
        let strip = if dx.abs() > dy.abs() {
            PdfPageBounds {
                x: if dx > 0.0 {
                    viewport.x + viewport.width
                } else {
                    viewport.x - distance
                },
                width: distance,
                ..viewport
            }
        } else if dy != 0.0 {
            PdfPageBounds {
                y: if dy > 0.0 {
                    viewport.y + viewport.height
                } else {
                    viewport.y - distance
                },
                height: distance,
                ..viewport
            }
        } else {
            return Vec::new();
        };
        let target = [strip.x + strip.width / 2.0, strip.y + strip.height / 2.0];
        let mut nearest = Vec::new();
        for page in layout.visible_pages(strip.y, strip.height) {
            let Some(bounds) = layout.page(page) else {
                continue;
            };
            let request = PdfPageRequest {
                document,
                page,
                size: [bounds.width, bounds.height]
                    .map(|side| (side * pixel_ratio).round().max(1.0) as u32),
            };
            let edge = tile_edge(request.size, self.options.tile_edge);
            let xs = tile_origins(
                bounds.x,
                bounds.width,
                request.size[0],
                strip.x,
                strip.width,
                edge,
            );
            let ys = tile_origins(
                bounds.y,
                bounds.height,
                request.size[1],
                strip.y,
                strip.height,
                edge,
            );
            for y in ys.step_by(edge as usize) {
                for x in xs.clone().step_by(edge as usize) {
                    if self
                        .visible
                        .get(&page)
                        .is_some_and(|visible| visible.tiles.contains_key(&[y, x]))
                    {
                        continue;
                    }
                    let tile = VisibleTile::new(request, x, y, edge);
                    let distance = tile.distance_to(bounds, target);
                    nearest.push((distance, tile.request));
                }
            }
        }
        nearest.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        nearest
            .into_iter()
            .take(2)
            .map(|(_, request)| request)
            .collect()
    }

    fn highlight(&self, ui: &mut PdfViewerDemo) {
        let selected = self
            .selected_match
            .and_then(|index| self.matches.get(index));
        if let Some(&(page, hit)) = selected
            && let Some(bounds) = self.layout.as_ref().and_then(|layout| layout.page(page))
        {
            ui.invoke_highlight(
                Length(bounds.x + hit.x * self.zoom),
                Length(bounds.y + hit.y * self.zoom),
                Length(hit.width * self.zoom),
                Length(hit.height * self.zoom),
            );
        } else {
            ui.invoke_highlight(Length(0.0), Length(0.0), Length(0.0), Length(0.0));
        }
    }

    fn search_step(&mut self, ui: &mut PdfViewerDemo, delta: i64) {
        if self.matches.is_empty() {
            return;
        }
        let current = self
            .selected_match
            .map_or(if delta < 0 { 0 } else { -1 }, |index| index as i64);
        let target = (current + delta).rem_euclid(self.matches.len() as i64) as usize;
        self.selected_match = Some(target);
        let (page, hit) = self.matches[target];
        if let Some(bounds) = self.layout.as_ref().and_then(|layout| layout.page(page)) {
            self.current = Some(page);
            self.jump_target = Some(page);
            ui.invoke_multi_scroll(
                Length(0.0),
                Length((bounds.y + hit.y * self.zoom - 48.0).max(0.0)),
            );
            self.publish_status(ui);
        }
        self.highlight(ui);
        self.search_status(ui);
    }

    fn search_status(&self, ui: &mut PdfViewerDemo) {
        ui.invoke_set_search_status(
            self.matches.len() as i64,
            self.selected_match.map_or(-1, |i| i as i64),
            self.searching,
        );
    }

    fn publish_status(&self, ui: &mut PdfViewerDemo) {
        let page = self.current.map_or(-1, |page| page as i64);
        let mut tiles = self.visible.values().flat_map(|page| page.tiles.values());
        let rendering = tiles.clone().any(|tile| !tile.ready());
        let error = tiles
            .find_map(|tile| (!tile.error.is_empty()).then(|| tile.error.clone()))
            .unwrap_or_default();
        ui.invoke_multi_status(page, rendering, error);
    }

    fn page_result(
        &mut self,
        ui: &mut PdfViewerDemo,
        request: PdfPageRequest,
        result: Result<Image, PdfError>,
    ) {
        if ui.get_continuous() || request.document != ui.get_document_id() {
            return;
        }
        if let Some((pending, zoom)) = self.single
            && pending == request
            && let Some(&[w, h]) = self.sizes.get(request.page)
        {
            let (bitmap, error) = match result {
                Ok(image) => (image, String::new()),
                Err(error) => (Image::default(), error.to_string()),
            };
            ui.invoke_page_result(
                request.document,
                request.page as i64,
                zoom,
                Length(w),
                Length(h),
                bitmap,
                error,
            );
        }
    }
}

fn connect(
    ui: &mut PdfViewerDemo,
    options: ViewerOptions,
    open_uri: impl Fn(&str) -> Result<(), String> + 'static,
    copy: impl Fn(&str) -> Result<(), String> + 'static,
) -> std::io::Result<Arc<Mutex<Reader>>> {
    let state = Arc::new(Mutex::new(Reader {
        options,
        ..Reader::default()
    }));
    let weak = ui.as_weak();
    let events = state.clone();
    const BUFFERED_BATCHES: usize = 2;
    let (sender, receiver) = std::sync::mpsc::sync_channel(BUFFERED_BATCHES);
    let receiver = Arc::new(Mutex::new(receiver));
    let pending = Arc::downgrade(&receiver);
    let scheduled = Arc::new(AtomicBool::new(false));
    let session = Rc::new(PdfSession::new_batched(move |batch| {
        // Backpressure starts only when the UI has two unconsumed batches.
        if sender.send(batch).is_err() || scheduled.swap(true, Ordering::AcqRel) {
            return;
        }
        let updates = pending.clone();
        let drain = scheduled.clone();
        let events = events.clone();
        if weak
            .upgrade_in_event_loop(move |mut ui| {
                // Clear the flag before draining so a racing producer can arrange
                // another wakeup. A redundant wakeup sees an empty queue.
                drain.store(false, Ordering::Release);
                if let Some(updates) = updates.upgrade() {
                    let queued = lock(&updates)
                        .try_iter()
                        .take(BUFFERED_BATCHES)
                        .collect::<Vec<_>>();
                    apply_events(&mut ui, &events, queued.into_iter().flatten());
                }
            })
            .is_err()
        {
            scheduled.store(false, Ordering::Release);
            // No receiver callback will run if posting failed.
            if let Some(updates) = pending.upgrade() {
                lock(&updates).try_iter().for_each(drop);
            }
        }
    })?);
    let frame_state = state.clone();
    let frame_ui = ui.as_weak();
    ui.on_tile_frame_ready(move || {
        if let Some(mut ui) = frame_ui.upgrade() {
            flush_tile_frame(&mut ui, &frame_state);
        }
    });
    let opened = state.clone();
    let reader_session = session.clone();
    ui.on_open_document(move |document, path| {
        // Tie the receiver to the UI. Closing it lets a blocked worker exit.
        let _keep_receiver = &receiver;
        lock(&opened).reset_document();
        reader_session.open_deferred_outline(document, source(path), String::new());
    });
    let opened = state.clone();
    let reader_session = session.clone();
    ui.on_retry_document(move |document, path, password| {
        lock(&opened).reset_document();
        reader_session.open_deferred_outline(document, source(path), password);
    });
    let pages = state.clone();
    let reader_session = session.clone();
    let weak = ui.as_weak();
    ui.on_page_requested(move |document, page, zoom| {
        let mut reader = lock(&pages);
        if let Some(&size) = reader.sizes.get(page as usize)
            && let Some(ui) = weak.upgrade()
            && !ui.get_continuous()
        {
            let req = request(
                document,
                page as usize,
                size,
                zoom,
                ui.get_device_pixel_ratio(),
            );
            reader.single = Some((req, zoom));
            reader_session.set_pages(document, [req]);
        }
    });
    let weak = ui.as_weak();
    let view = state.clone();
    let reader_session = session.clone();
    ui.on_viewport_changed(move |x, y, w, h, zoom| {
        if let Some(mut ui) = weak.upgrade()
            && ui.get_continuous()
        {
            lock(&view).viewport(&mut ui, &reader_session, [x.0, y.0], [w.0, h.0], zoom);
        }
    });
    let weak = ui.as_weak();
    let jump = state.clone();
    ui.on_locate_page(move |page| {
        let mut reader = lock(&jump);
        let page = page as usize;
        let bounds = reader.layout.as_ref().and_then(|layout| layout.page(page));
        if let Some(bounds) = bounds
            && let Some(mut ui) = weak.upgrade()
        {
            reader.current = Some(page);
            reader.jump_target = Some(page);
            ui.invoke_multi_scroll(Length(0.0), Length(bounds.y));
            reader.publish_status(&mut ui);
        }
    });
    let weak = ui.as_weak();
    let search = state.clone();
    let reader_session = session.clone();
    ui.on_search_document(move |document, query| {
        let query = query.trim().to_owned();
        let mut reader = lock(&search);
        reader.query.clone_from(&query);
        reader.matches.clear();
        reader.selected_match = None;
        reader.searching = !query.is_empty();
        reader.search_revision = reader_session
            .search(document, query)
            .map(|revision| revision as i64);
        if let Some(mut ui) = weak.upgrade() {
            reader.search_status(&mut ui);
            reader.highlight(&mut ui);
        }
    });
    let weak = ui.as_weak();
    let search = state.clone();
    ui.on_search_step(move |delta| {
        if let Some(mut ui) = weak.upgrade() {
            lock(&search).search_step(&mut ui, delta);
        }
    });
    let weak = ui.as_weak();
    let fits = state.clone();
    ui.on_fit_request(move |page, width, height, whole_page| {
        let size = lock(&fits).sizes.get(page as usize).copied();
        if let Some([w, h]) = size
            && let Some(mut ui) = weak.upgrade()
        {
            let horizontal = (width.0 - 2.0 * PAGE_MARGIN) / w;
            let vertical = (height.0 - 2.0 * PAGE_MARGIN) / h;
            ui.invoke_set_zoom(if whole_page {
                horizontal.min(vertical)
            } else {
                horizontal
            });
        }
    });

    let open_uri = Rc::new(open_uri);
    let weak = ui.as_weak();
    let links = state.clone();
    let reader_session = session.clone();
    let open = open_uri.clone();
    ui.on_page_pointer(move |page, event| {
        if let Some(mut ui) = weak.upgrade() {
            let uri = {
                let mut reader = lock(&links);
                reader
                    .pointer(&mut ui, &reader_session, page as usize, event)
                    .and_then(|destination| reader.follow(&mut ui, &reader_session, destination))
            };
            report_uri(&mut ui, uri, open.as_ref());
        }
    });
    let weak = ui.as_weak();
    let outline = state.clone();
    let reader_session = session.clone();
    ui.on_outline_selected(move |index| {
        if let Some(mut ui) = weak.upgrade() {
            let uri = {
                let mut reader = lock(&outline);
                reader
                    .outline
                    .get(index as usize)
                    .and_then(|entry| entry.destination.clone())
                    .and_then(|destination| reader.follow(&mut ui, &reader_session, destination))
            };
            report_uri(&mut ui, uri, open_uri.as_ref());
        }
    });
    let weak = ui.as_weak();
    let history = state.clone();
    ui.on_go_back(move || {
        if let Some(mut ui) = weak.upgrade() {
            lock(&history).back(&mut ui, &session);
        }
    });
    let weak = ui.as_weak();
    let selection = state.clone();
    ui.on_copy_selection(move || {
        if let Some(mut ui) = weak.upgrade() {
            let text = lock(&selection).selection.text();
            let text = if text.is_empty() {
                ui.get_selected_text()
            } else {
                text
            };
            if !text.is_empty() {
                ui.invoke_set_interaction_error(copy(&text).err().unwrap_or_default());
            }
        }
    });
    Ok(state)
}

fn lock<T>(state: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn report_uri(
    ui: &mut PdfViewerDemo,
    uri: Option<String>,
    open: &impl Fn(&str) -> Result<(), String>,
) {
    if let Some(uri) = uri {
        ui.invoke_set_interaction_error(open(&uri).err().unwrap_or_default());
    }
}

fn apply_events(
    ui: &mut PdfViewerDemo,
    state: &Mutex<Reader>,
    events: impl IntoIterator<Item = PdfEvent>,
) {
    let mut tiles = BTreeMap::<usize, Vec<TileUpdate>>::new();
    for event in events {
        match event {
            PdfEvent::Tile {
                request,
                result,
                links,
            } => {
                if ui.get_continuous() && ui.get_document_id() == request.page.document {
                    tiles
                        .entry(request.page.page)
                        .or_default()
                        .push(TileUpdate {
                            request,
                            result,
                            links,
                        });
                }
            }
            _ => {
                stage_tiles(ui, state, std::mem::take(&mut tiles));
                apply_event(ui, state, event);
            }
        }
    }
    stage_tiles(ui, state, tiles);
}

fn stage_tiles(
    ui: &mut PdfViewerDemo,
    state: &Mutex<Reader>,
    tiles: BTreeMap<usize, Vec<TileUpdate>>,
) {
    if tiles.is_empty() {
        return;
    }
    let mut reader = lock(state);
    if !reader.options.frame_coalesce || !reader.first_tile_published {
        // Do not defer the first usable update for a newly requested viewport.
        let mut all = std::mem::take(&mut reader.frame_tiles);
        for (page, updates) in tiles {
            all.entry(page).or_default().extend(updates);
        }
        drop(reader);
        commit_tiles(ui, state, all);
        return;
    }
    for (index, updates) in tiles {
        for update in updates {
            if !reader
                .visible
                .get(&index)
                .is_some_and(|page| page.wants_tile(update.request))
            {
                continue;
            }
            let pending = reader.frame_tiles.entry(index).or_default();
            if let Some(older) = pending
                .iter_mut()
                .find(|older| older.request == update.request)
            {
                *older = update;
            } else {
                pending.push(update);
            }
        }
    }
    let queued = !reader.frame_tiles.is_empty();
    drop(reader);
    if queued {
        ui.invoke_schedule_tile_frame();
    }
}

fn flush_tile_frame(ui: &mut PdfViewerDemo, state: &Mutex<Reader>) {
    let tiles = std::mem::take(&mut lock(state).frame_tiles);
    commit_tiles(ui, state, tiles);
}

fn commit_tiles(
    ui: &mut PdfViewerDemo,
    state: &Mutex<Reader>,
    tiles: BTreeMap<usize, Vec<TileUpdate>>,
) {
    if tiles.is_empty() {
        return;
    }
    let mut reader = lock(state);
    let mut changed = false;
    let mut tile_published = false;
    for (index, updates) in tiles {
        if let Some(page) = reader.visible.get_mut(&index) {
            tile_published |= updates
                .iter()
                .any(|update| update.result.is_ok() && page.wants_tile(update.request));
            changed |= page.tile_results(ui, updates);
        }
    }
    reader.first_tile_published |= tile_published;
    if changed {
        reader.publish_status(ui);
        if profile::enabled() {
            profile::record(format_args!(
                "event=ui_commit document={} time_us={} rendering={}",
                ui.get_document_id(),
                profile::micros(),
                ui.get_rendering()
            ));
        }
    }
}

fn apply_outline(ui: &mut PdfViewerDemo, reader: &mut Reader, entries: Vec<PdfOutlineEntry>) {
    let items = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| PdfOutlineItem {
            title: entry.title.clone(),
            depth: entry.depth as i64,
            index: index as i64,
            enabled: entry.destination.is_some(),
        })
        .collect();
    reader.outline = entries;
    ui.invoke_set_outline(items);
}

fn apply_event(ui: &mut PdfViewerDemo, state: &Mutex<Reader>, event: PdfEvent) {
    match event {
        PdfEvent::Opened {
            document,
            result,
            outline,
        } if document == ui.get_document_id() => match result {
            Ok(sizes) if !sizes.is_empty() => {
                let count = sizes.len() as i64;
                {
                    let mut reader = lock(state);
                    reader.sizes = sizes;
                    if !outline.is_empty() {
                        apply_outline(ui, &mut reader, outline);
                    }
                }
                ui.invoke_open_result(document, count, String::new());
                if ui.get_continuous() {
                    ui.invoke_refresh_multi();
                }
            }
            Err(PdfError::Password) => ui.invoke_need_password(document),
            result => ui.invoke_open_result(
                document,
                0,
                result
                    .err()
                    .map_or_else(|| "PDF No pages to show".into(), |error| error.to_string()),
            ),
        },
        PdfEvent::Page {
            request, result, ..
        } => {
            lock(state).page_result(ui, request, result);
        }
        PdfEvent::Outline { document, entries } if document == ui.get_document_id() => {
            apply_outline(ui, &mut lock(state), entries);
        }
        PdfEvent::Text {
            document,
            page,
            result: Ok(text),
        } if document == ui.get_document_id() => {
            lock(state).text_ready(ui, page, text);
        }
        PdfEvent::SearchPage {
            document,
            revision,
            query,
            page,
            matches,
            finished,
        } if document == ui.get_document_id() => {
            let mut reader = lock(state);
            if reader.search_revision != Some(revision as i64) || query != reader.query {
                return;
            }
            reader.matches.extend(matches.into_iter().filter_map(|hit| {
                let mut boxes = hit.bounds.into_iter();
                let first = boxes.next()?;
                let (x, y, right, bottom) = boxes.fold(
                    (
                        first.x,
                        first.y,
                        first.x + first.width,
                        first.y + first.height,
                    ),
                    |(x, y, right, bottom), rect| {
                        (
                            x.min(rect.x),
                            y.min(rect.y),
                            right.max(rect.x + rect.width),
                            bottom.max(rect.y + rect.height),
                        )
                    },
                );
                Some((
                    page,
                    PdfPageBounds {
                        x,
                        y,
                        width: right - x,
                        height: bottom - y,
                    },
                ))
            }));
            reader.searching = !finished;
            reader.search_status(ui);
        }
        _ => {}
    }
}

fn open_web_uri(uri: &str) -> Result<(), String> {
    if !uri.split_once("://").is_some_and(|(scheme, rest)| {
        !rest.is_empty()
            && (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
    }) {
        return Err("PDF link must use HTTP or HTTPS".into());
    }
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "linux")]
    let mut command = std::process::Command::new("xdg-open");
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    {
        let mut child = command
            .arg(uri)
            .spawn()
            .map_err(|error| error.to_string())?;
        std::thread::Builder::new()
            .name("xrack-pdf-link".into())
            .spawn(move || {
                let _ = child.wait();
            })
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Err("This host cannot open PDF External link".into())
    }
}

#[derive(Parser)]
struct Args {
    /// PDF file to open on startup.
    #[arg(value_name = "PDF")]
    path: Option<String>,
    /// Tile edge in device pixels for pages that need tiling.
    #[arg(long, default_value_t = TILE_EDGE, value_parser = parse_tile_edge)]
    tile_edge: u32,
    /// Coalesce tile updates on the next display frame.
    #[arg(long)]
    frame_coalesce: bool,
    /// Capture macOS Metal drawable presentation feedback.
    #[arg(long)]
    profile_present: bool,
    /// Include the Metal GPU completion probe.
    #[arg(long, requires = "profile_present")]
    profile_gpu: bool,
}

fn parse_tile_edge(value: &str) -> Result<u32, String> {
    match value {
        "512" => Ok(512),
        "768" => Ok(768),
        "1024" => Ok(1024),
        _ => Err("tile edge must be 512, 768 or 1024".into()),
    }
}

fn run(args: Args) -> Result<(), String> {
    let mut ui = PdfViewerDemo::new();
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    let clipboard = RefCell::new(None);
    let options = ViewerOptions {
        tile_edge: args.tile_edge,
        frame_coalesce: args.frame_coalesce,
    };
    connect(&mut ui, options, open_web_uri, move |text| {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            let mut clipboard = clipboard.borrow_mut();
            if clipboard.is_none() {
                *clipboard = Some(arboard::Clipboard::new().map_err(|error| error.to_string())?);
            }
            clipboard
                .as_mut()
                .ok_or_else(|| "Clipboard unavailable".to_owned())?
                .set_text(text)
                .map_err(|error| error.to_string())
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = text;
            Err("Cannot write clipboard".into())
        }
    })
    .map_err(|error| error.to_string())?;
    ui.set_initial_path(args.path.unwrap_or_default());
    ui.set_continuous(true);
    ui.set_open_initial(true);
    use xrack::platform::{FrameProfileOptions, PresentationProfile};
    let presentation = match (args.profile_present, args.profile_gpu) {
        (_, true) => PresentationProfile::PresentedAndGpu,
        (true, false) => PresentationProfile::Presented,
        _ => PresentationProfile::Disabled,
    };
    xrack::platform::run_with_viewport_metrics_and_frame_profile(
        ui,
        |viewer, metrics| {
            viewer.invoke_set_device_pixel_ratio(metrics.scale_factor);
        },
        FrameProfileOptions {
            presentation,
            ..Default::default()
        },
    )
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use xrack::pdf::PdfDocument;
    use xrack::{EventLoopError, EventLoopRegistration, PointerEvent, PointerEventKind};

    #[test]
    fn opening_another_document_retains_viewer_options() {
        let mut reader = Reader {
            options: ViewerOptions {
                tile_edge: 768,
                frame_coalesce: true,
            },
            current: Some(1),
            ..Reader::default()
        };
        reader.reset_document();
        assert_eq!(reader.current, None);
        assert_eq!(reader.options.tile_edge, 768);
        assert!(reader.options.frame_coalesce);
    }

    #[test]
    fn frame_coalescing_publishes_the_first_tile_then_defers_current_siblings()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut ui = PdfViewerDemo::new();
        let pdf = PdfDocument::from_bytes(SAMPLE.to_vec())?;
        let source = PdfPageRequest {
            document: 1,
            page: 0,
            size: [3072, 1024],
        };
        let bounds = PdfPageBounds {
            x: 0.0,
            y: 0.0,
            width: 3072.0,
            height: 1024.0,
        };
        let image = pdf.render_tile_image(0, [8, 4], [0, 0, 8, 4])?;
        let mut page = VisiblePage {
            request: source,
            bounds,
            tiles: BTreeMap::new(),
            fallback: Vec::new(),
            next_fallback: 0,
            links: Arc::default(),
        };
        assert!(page.update(&mut ui, source, bounds, bounds, TILE_EDGE));
        let updates = page
            .tiles
            .values()
            .map(|tile| tile.request)
            .collect::<Vec<_>>();
        let state = Mutex::new(Reader {
            options: ViewerOptions {
                frame_coalesce: true,
                ..ViewerOptions::default()
            },
            visible: BTreeMap::from([(0, page)]),
            ..Reader::default()
        });
        let tile = |request| TileUpdate {
            request,
            result: Ok(image.clone()),
            links: Arc::default(),
        };

        stage_tiles(
            &mut ui,
            &state,
            BTreeMap::from([(0, vec![tile(updates[0])])]),
        );
        assert!(lock(&state).visible[&0].tiles[&[0, 0]].image.is_some());
        assert!(lock(&state).first_tile_published);
        stage_tiles(
            &mut ui,
            &state,
            BTreeMap::from([(0, vec![tile(updates[1])])]),
        );
        stage_tiles(
            &mut ui,
            &state,
            BTreeMap::from([(0, vec![tile(updates[2])])]),
        );
        {
            let reader = lock(&state);
            assert_eq!(reader.frame_tiles[&0].len(), 2);
            assert!(reader.visible[&0].tiles[&[0, 1024]].image.is_none());
        }
        flush_tile_frame(&mut ui, &state);
        let reader = lock(&state);
        assert!(reader.frame_tiles.is_empty());
        assert!(
            reader.visible[&0]
                .tiles
                .values()
                .all(|tile| tile.image.is_some())
        );
        Ok(())
    }

    #[test]
    fn zoom_replaces_only_the_ready_region_and_preserves_failed_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut ui = PdfViewerDemo::new();
        let old = PdfPageRequest {
            document: 1,
            page: 0,
            size: [8, 4],
        };
        let new = PdfPageRequest {
            size: [2048, 1024],
            ..old
        };
        let bounds = PdfPageBounds {
            x: 0.0,
            y: 0.0,
            width: 2048.0,
            height: 1024.0,
        };
        let pdf = PdfDocument::from_bytes(SAMPLE.to_vec())?;
        let image = pdf.render_tile_image(0, old.size, [0, 0, 8, 4])?;
        let old_tile = VisibleTile {
            image: Some(image.clone()),
            ..VisibleTile::new(old, 0, 0, tile_edge(old.size, TILE_EDGE))
        };
        let mut page = VisiblePage {
            request: old,
            bounds,
            tiles: BTreeMap::from([([0, 0], old_tile)]),
            fallback: Vec::new(),
            next_fallback: 0,
            links: Arc::default(),
        };
        page.update(&mut ui, new, bounds, bounds, TILE_EDGE);
        let left = page.tiles[&[0, 0]].request;
        let right = page.tiles[&[0, 1024]].request;
        assert!(page.tile_result(&mut ui, left, Ok(image.clone()), Arc::default()));
        assert!(page.tiles[&[0, 0]].image.is_some());
        assert!(page.tiles[&[0, 1024]].image.is_none());
        assert_eq!(page.fallback.len(), 1);
        assert_eq!(
            [page.fallback[0].region.left, page.fallback[0].region.right],
            [0.5, 1.0]
        );
        let Image::Loaded(clipped) = &page.fallback[0].image else {
            return Err("missing fallback image".into());
        };
        assert_eq!(clipped.sampling_region(), Some([4.0, 0.0, 4.0, 4.0]));

        assert!(page.tile_result(&mut ui, right, Err(PdfError::RasterSize), Arc::default()));
        assert_eq!(page.fallback.len(), 1);
        assert!(page.tile_result(&mut ui, right, Ok(image), Arc::default()));
        assert!(page.fallback.is_empty());
        Ok(())
    }

    #[test]
    fn a_complete_ui_batch_replaces_old_tiles_without_intermediate_fragments()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut ui = PdfViewerDemo::new();
        let pdf = PdfDocument::from_bytes(SAMPLE.to_vec())?;
        let old = PdfPageRequest {
            document: 1,
            page: 0,
            size: [8, 4],
        };
        let new = PdfPageRequest {
            size: [2048, 1024],
            ..old
        };
        let bounds = PdfPageBounds {
            x: 0.0,
            y: 0.0,
            width: 2048.0,
            height: 1024.0,
        };
        let image = pdf.render_tile_image(0, old.size, [0, 0, 8, 4])?;
        let old_tile = VisibleTile {
            image: Some(image.clone()),
            ..VisibleTile::new(old, 0, 0, tile_edge(old.size, TILE_EDGE))
        };
        let mut page = VisiblePage {
            request: old,
            bounds,
            tiles: BTreeMap::from([([0, 0], old_tile)]),
            fallback: Vec::new(),
            next_fallback: 0,
            links: Arc::default(),
        };
        page.update(&mut ui, new, bounds, bounds, TILE_EDGE);
        assert_eq!(page.fallback.len(), 1);
        let before = page.next_fallback;
        let updates = page
            .tiles
            .values()
            .map(|tile| TileUpdate {
                request: tile.request,
                result: Ok(image.clone()),
                links: Arc::default(),
            })
            .collect::<Vec<_>>();
        assert!(page.tile_results(&mut ui, updates));
        assert!(page.fallback.is_empty());
        assert_eq!(page.next_fallback, before);
        assert!(page.tiles.values().all(|tile| tile.image.is_some()));
        Ok(())
    }

    #[test]
    fn requests_only_tiles_intersecting_the_scrolled_viewport() {
        assert_eq!(
            tile_origins(12.0, 6000.0, 12_000, 700.0, 480.0, TILE_EDGE),
            1024..2336
        );
        assert_eq!(
            tile_origins(12.0, 6000.0, 12_000, 524.0, 512.0, TILE_EDGE),
            1024..2048
        );
        assert!(tile_origins(900.0, 200.0, 400, 0.0, 800.0, TILE_EDGE).is_empty());
        assert!(tile_origins(12.0, 6000.0, 12_000, 6012.0, 100.0, TILE_EDGE).is_empty());
        let request = PdfPageRequest {
            document: 1,
            page: 0,
            size: [12_000, 7000],
        };
        let tile = VisibleTile::new(request, 11_264, 6144, tile_edge(request.size, TILE_EDGE));
        assert_eq!(tile.request.region, [11_264, 6144, 736, 856]);
    }

    #[test]
    fn native_session_opens_renders_visible_pages_and_finds_text()
    -> Result<(), Box<dyn std::error::Error>> {
        let (tx, rx) = mpsc::channel();
        let _registered = EventLoopRegistration::new(move |callback| {
            tx.send(callback).map_err(|_| EventLoopError::NotRunning)
        })?;
        let mut ui = PdfViewerDemo::new();
        let opened_uris = Rc::new(RefCell::new(Vec::new()));
        let copied = Rc::new(RefCell::new(Vec::new()));
        let open = opened_uris.clone();
        let clipboard = copied.clone();
        let reader = connect(
            &mut ui,
            ViewerOptions::default(),
            move |url| {
                open.borrow_mut().push(url.to_owned());
                Ok(())
            },
            move |text| {
                clipboard.borrow_mut().push(text.to_owned());
                Ok(())
            },
        )?;
        ui.set_continuous(true);
        let frame_ui = ui.as_weak();
        let await_state = |ready: &dyn Fn() -> bool| -> Result<(), Box<dyn std::error::Error>> {
            let deadline = Instant::now() + Duration::from_secs(6);
            while !ready() {
                rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?();
                if let Some(mut ui) = frame_ui.upgrade() {
                    ui.invoke_tile_frame_ready();
                }
            }
            Ok(())
        };

        ui.invoke_begin_open(String::new());
        await_state(&|| !ui.get_opening())?;
        assert_eq!(ui.get_page_count(), 2, "{}", ui.get_document_error());

        ui.invoke_viewport_changed(Length(0.0), Length(0.0), Length(660.0), Length(650.0), 1.0);
        assert_eq!(ui.get_current_page(), 0);
        await_state(&|| !ui.get_rendering())?;
        assert!(ui.get_render_error().is_empty());

        let old = {
            let state = lock(&reader);
            let page = &state.visible[&0];
            assert_eq!(page.request.size, [420, 540]);
            let tile = &page.tiles[&[0, 0]];
            (tile.request, tile.image.clone())
        };
        ui.invoke_set_device_pixel_ratio(2.0);
        ui.invoke_viewport_changed(Length(0.0), Length(0.0), Length(660.0), Length(650.0), 1.0);
        {
            let mut state = lock(&reader);
            let page = state.visible.get_mut(&0).ok_or("missing visible page")?;
            assert_eq!(Some(&page.fallback[0].image), old.1.as_ref());
            assert!(!page.tile_result(&mut ui, old.0, Err(PdfError::RasterSize), Arc::default()));
            assert!(page.tiles.values().all(|tile| !tile.ready()));
        }
        await_state(&|| !ui.get_rendering())?;
        {
            let state = lock(&reader);
            assert_eq!(state.visible[&0].request.size, [840, 1080]);
            let page = &state.visible[&0];
            assert_eq!(page.tiles.len(), 1);
            let tile = &page.tiles[&[0, 0]];
            assert_eq!(tile.image.as_ref().map(Image::size), Some([840, 1080]));
            assert!(page.fallback.is_empty());
            assert_eq!(state.visible[&0].bounds.width, 420.0);
            assert_eq!(state.visible[&0].bounds.height, 540.0);
        }
        ui.invoke_set_device_pixel_ratio(1.0);
        ui.invoke_viewport_changed(Length(0.0), Length(0.0), Length(660.0), Length(650.0), 1.0);
        await_state(&|| !ui.get_rendering())?;

        // Re-enter a tile after horizontal panning and reuse its image identity.
        ui.invoke_set_device_pixel_ratio(2.0);
        let viewport = |ui: &mut PdfViewerDemo, x| {
            ui.invoke_viewport_changed(Length(x), Length(0.0), Length(400.0), Length(400.0), 4.0);
        };
        viewport(&mut ui, 0.0);
        await_state(&|| !ui.get_rendering())?;
        let first_tile = {
            let state = lock(&reader);
            let page = &state.visible[&0];
            assert_eq!(page.request.size, [3360, 4320]);
            assert_eq!(page.tiles.len(), 1);
            page.tiles[&[0, 0]]
                .image
                .clone()
                .ok_or("missing first tile")?
        };
        viewport(&mut ui, 600.0);
        await_state(&|| !ui.get_rendering())?;
        {
            let state = lock(&reader);
            let page = &state.visible[&0];
            assert_eq!(
                page.tiles.keys().copied().collect::<Vec<_>>(),
                vec![[0, 1024]]
            );
        }
        viewport(&mut ui, 0.0);
        await_state(&|| !ui.get_rendering())?;
        assert_eq!(
            lock(&reader).visible[&0].tiles[&[0, 0]].image.as_ref(),
            Some(&first_tile)
        );
        ui.invoke_set_device_pixel_ratio(1.0);
        ui.invoke_viewport_changed(Length(0.0), Length(0.0), Length(660.0), Length(650.0), 1.0);
        await_state(&|| !ui.get_rendering())?;

        let pdf = PdfDocument::from_bytes(SAMPLE.to_vec())?;
        let first_link = pdf
            .page_links(0)?
            .into_iter()
            .next()
            .ok_or("missing example link")?
            .bounds;
        let pointer = |kind, x: f64, y: f64| PointerEvent {
            kind,
            x: Length(x),
            y: Length(y),
            inside: true,
            ..Default::default()
        };
        let x = first_link.x + first_link.width / 2.0;
        let y = first_link.y + first_link.height / 2.0;
        ui.invoke_page_pointer(0, pointer(PointerEventKind::Down, x, y));
        ui.invoke_page_pointer(0, pointer(PointerEventKind::Up, x, y));
        assert_eq!(ui.get_current_page(), 1);
        assert_eq!(ui.get_current_zoom(), 1.5);
        assert!(ui.get_can_go_back());
        ui.invoke_go_back();
        assert_eq!(ui.get_current_page(), 0);
        assert_eq!(ui.get_current_zoom(), 1.0);
        assert!(!ui.get_can_go_back());
        await_state(&|| !lock(&reader).outline.is_empty())?;
        ui.invoke_outline_selected(1);
        assert_eq!(ui.get_current_page(), 1);
        assert_eq!(ui.get_current_zoom(), 1.25);

        // Drag across actual glyph geometry. Text is loaded lazily by the session.
        let text = pdf.page_text(1)?;
        let hit = text
            .find("Second page")
            .next()
            .ok_or("PDF text not found")?;
        let first = hit.bounds.first().ok_or("missing first glyph bounds")?;
        let last = hit.bounds.last().ok_or("missing last glyph bounds")?;
        let zoom = ui.get_current_zoom();
        let y = (first.y + first.height / 2.0) * zoom;
        let start = (first.x + first.width * 0.15) * zoom;
        let end = (last.x + last.width * 0.85) * zoom;
        ui.invoke_page_pointer(1, pointer(PointerEventKind::Down, start, y));
        ui.invoke_page_pointer(1, pointer(PointerEventKind::Move, end, y));
        ui.invoke_page_pointer(1, pointer(PointerEventKind::Up, end, y));
        await_state(&|| !ui.get_selected_text().is_empty())?;
        assert_eq!(ui.get_selected_text(), "Second page");
        ui.invoke_copy_selection();
        assert_eq!(&*copied.borrow(), &["Second page"]);

        await_state(&|| !ui.get_rendering())?;
        let uri = pdf
            .page_links(1)?
            .into_iter()
            .next()
            .ok_or("missing external link")?
            .bounds;
        let x = (uri.x + uri.width / 2.0) * zoom;
        let y = (uri.y + uri.height / 2.0) * zoom;
        ui.invoke_page_pointer(1, pointer(PointerEventKind::Down, x, y));
        ui.invoke_page_pointer(1, pointer(PointerEventKind::Up, x, y));
        assert_eq!(
            &*opened_uris.borrow(),
            &["https://github.com/smallsunsun1/xrack"]
        );
        ui.invoke_go_back();
        assert_eq!(ui.get_current_page(), 0);
        ui.invoke_viewport_changed(
            Length(0.0),
            Length(250.0),
            Length(660.0),
            Length(650.0),
            1.0,
        );
        await_state(&|| !ui.get_rendering())?;
        let first_page_text = pdf.page_text(0)?;
        let first_page_hit = first_page_text
            .find("Jump to page 2")
            .next()
            .ok_or("missing start page text")?;
        let start = first_page_hit.bounds.first().ok_or("missing start glyph")?;
        let end = hit.bounds.last().ok_or("missing end glyph")?;
        ui.invoke_page_pointer(
            0,
            pointer(
                PointerEventKind::Down,
                start.x + start.width * 0.15,
                start.y + start.height / 2.0,
            ),
        );
        let between_pages = pdf.page_size(0)?[1] + PAGE_MARGIN;
        let drag = PointerEvent {
            inside: false,
            ..pointer(
                PointerEventKind::Move,
                end.x + end.width * 0.85,
                between_pages + end.y + end.height / 2.0,
            )
        };
        ui.invoke_page_pointer(0, drag);
        ui.invoke_page_pointer(
            0,
            PointerEvent {
                kind: PointerEventKind::Up,
                ..drag
            },
        );
        await_state(&|| !ui.get_selected_text().is_empty())?;
        assert_eq!(ui.get_selected_text(), "Jump to page 2\nSecond page");
        ui.invoke_viewport_changed(
            Length(0.0),
            Length(570.0),
            Length(660.0),
            Length(280.0),
            1.5,
        );
        await_state(&|| !ui.get_rendering())?;
        assert!(ui.get_render_error().is_empty());

        ui.invoke_search_document(ui.get_document_id(), "Second page".into());
        await_state(&|| !ui.get_searching())?;
        assert_eq!(ui.get_match_count(), 1);
        ui.invoke_search_step(1);
        assert_eq!(ui.get_match_index(), 0);
        assert_eq!(ui.get_current_page(), 1);

        ui.invoke_begin_open("/missing-xrack-pdf-test/absent.pdf".into());
        await_state(&|| !ui.get_opening())?;
        assert_eq!(ui.get_page_count(), 0);
        assert_eq!(ui.get_match_count(), 0);
        assert!(!ui.get_document_error().is_empty());

        let fixture = runfiles::Runfiles::create()?
            .rlocation(std::env::var("XRACK_PDF_PASSWORD_FIXTURE")?)
            .ok_or("missing encrypted PDF fixture")?;
        ui.invoke_begin_open(fixture.to_string_lossy().into_owned());
        await_state(&|| !ui.get_opening())?;
        assert!(ui.get_password_required(), "{}", ui.get_document_error());
        ui.invoke_retry_password("wrong-password".into());
        await_state(&|| !ui.get_opening())?;
        assert!(ui.get_password_required());
        ui.invoke_retry_password("xrack-test".into());
        await_state(&|| !ui.get_opening())?;
        assert_eq!(ui.get_page_count(), 2, "{}", ui.get_document_error());
        assert!(!ui.get_password_required());
        Ok(())
    }
}
