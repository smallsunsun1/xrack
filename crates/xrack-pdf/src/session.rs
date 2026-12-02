//! Background document loading and a bounded cache of recently rendered pages.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use hayro::RenderCache;
use xrack_runtime::{Image, ImageAsset, ImageIdentity};

use crate::{
    MAX_TILE_BATCH_PIXELS, PdfDocument, PdfError, PdfLink, PdfOutlineEntry, PdfPageText,
    PdfTextMatch, TileRaster, profile, region_union,
};

/// Source used to open a PDF on the document worker.
pub enum PdfSource {
    File(PathBuf),
    Bytes(Vec<u8>),
}

/// Raster dimensions are pixels. Pages are numbered from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PdfPageRequest {
    pub document: i64,
    pub page: usize,
    pub size: [u32; 2],
}

/// A region of a page at the requested full-page raster size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PdfTileRequest {
    pub page: PdfPageRequest,
    /// Visible [x, y, width, height] in top-left pixels.
    pub region: [u32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RasterRequest {
    Page(PdfPageRequest),
    Tile(PdfTileRequest),
}

impl RasterRequest {
    fn page(self) -> PdfPageRequest {
        match self {
            Self::Page(page) => page,
            Self::Tile(tile) => tile.page,
        }
    }

    fn render<'a>(self, pdf: &'a PdfDocument, cache: &RenderCache<'a>) -> Result<Image, PdfError> {
        match self {
            Self::Page(page) => pdf.render_image(page.page, page.size),
            Self::Tile(tile) => {
                pdf.render_tile_cached(tile.page.page, tile.page.size, tile.region, cache)
            }
        }
    }
}

/// Results are delivered on the worker thread.
pub enum PdfEvent {
    Opened {
        document: i64,
        result: Result<Vec<[f64; 2]>, PdfError>,
        outline: Vec<PdfOutlineEntry>,
    },
    Outline {
        document: i64,
        entries: Vec<PdfOutlineEntry>,
    },
    Page {
        request: PdfPageRequest,
        result: Result<Image, PdfError>,
        links: Vec<PdfLink>,
    },
    Tile {
        request: PdfTileRequest,
        result: Result<Image, PdfError>,
        links: Arc<[PdfLink]>,
    },
    Text {
        document: i64,
        page: usize,
        result: Result<PdfPageText, PdfError>,
    },
    SearchPage {
        document: i64,
        revision: u64,
        query: String,
        page: usize,
        matches: Vec<PdfTextMatch>,
        finished: bool,
    },
}

/// Owns one open PDF and the current group of page requests.
pub struct PdfSession(Arc<Queue>);

#[derive(Default)]
struct Queue {
    state: Mutex<State>,
    ready: Condvar,
}

#[derive(Default)]
struct State {
    closed: bool,
    wanted_document: Option<i64>,
    opening: Option<OpenDocument>,
    pending_outline: Option<i64>,
    wanted_pages: HashSet<RasterRequest>,
    pending: VecDeque<RasterRequest>,
    wanted_prefetch: HashSet<RasterRequest>,
    pending_prefetch: VecDeque<RasterRequest>,
    in_flight: Vec<RasterRequest>,
    first_in_viewport: bool,
    last_viewport_change: Option<Instant>,
    interactive_until: Option<Instant>,
    viewport_revision: u64,
    profile_pending: HashMap<RasterRequest, u64>,
    wanted_text: HashSet<usize>,
    pending_text: VecDeque<usize>,
    text_in_flight: Option<(i64, usize)>,
    search: Option<Search>,
    search_revision: u64,
}

struct OpenDocument {
    id: i64,
    source: PdfSource,
    password: String,
    defer_outline: bool,
}

enum Work {
    Open(OpenDocument),
    Outline(i64),
    Raster(RasterRequest, RasterPriority),
    Text(i64, usize),
    Search(Search),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RasterPriority {
    First,
    Visible,
    Prefetch,
}

struct Search {
    document: i64,
    query: String,
    revision: u64,
    page: usize,
}

const MOTION_INTERVAL: Duration = Duration::from_millis(80);
const CACHE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Default)]
struct PageCache {
    tiles: HashMap<RasterRequest, CachedRaster>,
    backings: HashMap<ImageIdentity, CachedBacking>,
    bytes: u64,
    clock: u64,
}

struct CachedRaster {
    image: Image,
    backing: ImageIdentity,
}

struct CachedBacking {
    bytes: u64,
    last_use: u64,
}

impl PageCache {
    fn contains(&self, request: RasterRequest) -> bool {
        self.tiles.contains_key(&request)
    }

    fn get(&mut self, request: RasterRequest) -> Option<Image> {
        let entry = self.tiles.get(&request)?;
        self.clock = self.clock.wrapping_add(1);
        if let Some(backing) = self.backings.get_mut(&entry.backing) {
            backing.last_use = self.clock;
        }
        Some(entry.image.clone())
    }

    fn insert_if_evictable(
        &mut self,
        request: RasterRequest,
        image: Image,
        budget: u64,
        can_evict: impl Fn(&RasterRequest) -> bool,
    ) {
        if self.contains(request) {
            return;
        }
        let asset = ImageAsset::from(image.clone());
        let Some(pixels) = asset.pixels() else { return };
        let identity = pixels.identity;
        let bytes = pixels.bytes.len() as u64;
        if bytes > budget {
            return;
        }
        self.clock = self.clock.wrapping_add(1);
        if let Some(backing) = self.backings.get_mut(&identity) {
            backing.last_use = self.clock;
        } else {
            while self.bytes + bytes > budget {
                let Some(key) = self
                    .backings
                    .iter()
                    .filter(|(key, _)| {
                        self.tiles
                            .iter()
                            .all(|(request, tile)| tile.backing != **key || can_evict(request))
                    })
                    .min_by_key(|(_, backing)| backing.last_use)
                    .map(|(key, _)| *key)
                else {
                    return;
                };
                let Some(removed) = self.backings.remove(&key) else {
                    return;
                };
                self.tiles.retain(|_, tile| tile.backing != key);
                self.bytes -= removed.bytes;
            }
            self.bytes += bytes;
            self.backings.insert(
                identity,
                CachedBacking {
                    bytes,
                    last_use: self.clock,
                },
            );
        }
        self.tiles.insert(
            request,
            CachedRaster {
                image,
                backing: identity,
            },
        );
    }
}

#[derive(Default)]
struct TextCache {
    pages: VecDeque<(usize, PdfPageText)>,
    bytes: usize,
}

impl TextCache {
    fn page(&mut self, pdf: &PdfDocument, page: usize) -> Result<PdfPageText, PdfError> {
        const MAX_BYTES: usize = 16 * 1024 * 1024;
        const MAX_PAGES: usize = 512;
        if let Some(index) = self.pages.iter().position(|(key, _)| *key == page)
            && let Some(entry) = self.pages.remove(index)
        {
            let text = entry.1.clone();
            self.pages.push_back(entry);
            return Ok(text);
        }
        let text = pdf.page_text(page)?;
        let size = text.allocated_bytes();
        if size <= MAX_BYTES {
            while self.bytes + size > MAX_BYTES || self.pages.len() >= MAX_PAGES {
                let Some((_, oldest)) = self.pages.pop_front() else {
                    break;
                };
                self.bytes -= oldest.allocated_bytes();
            }
            self.pages.push_back((page, text.clone()));
            self.bytes += size;
        }
        Ok(text)
    }
}

impl PdfSession {
    /// Start a worker. The callback can forward events to an application's UI thread.
    pub fn new(event: impl Fn(PdfEvent) + Send + 'static) -> std::io::Result<Self> {
        Self::new_batched(move |events| events.into_iter().for_each(&event))
    }

    /// Deliver consecutive tile results in one callback. The order of events
    /// within a batch matches the order of the requests.
    pub fn new_batched(event: impl Fn(Vec<PdfEvent>) + Send + 'static) -> std::io::Result<Self> {
        let queue = Arc::new(Queue::default());
        let worker = queue.clone();
        thread::Builder::new()
            .name("xrack-pdf".into())
            .spawn(move || serve(&worker, event))?;
        Ok(Self(queue))
    }

    /// Replace the active document. Use a fresh identifier for each open, including retries.
    pub fn open(&self, document: i64, source: PdfSource, password: String) {
        self.enqueue_open(document, source, password, false);
    }

    /// Deliver page geometry first and the outline as a separate event after
    /// the first visible raster. Use a fresh document identifier for each open.
    pub fn open_deferred_outline(&self, document: i64, source: PdfSource, password: String) {
        self.enqueue_open(document, source, password, true);
    }

    fn enqueue_open(&self, id: i64, source: PdfSource, password: String, defer_outline: bool) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.wanted_document = Some(id);
        state.opening = Some(OpenDocument {
            id,
            source,
            password,
            defer_outline,
        });
        state.pending_outline = None;
        state.first_in_viewport = false;
        state.last_viewport_change = None;
        state.interactive_until = None;
        state.profile_pending.clear();
        state.wanted_pages.clear();
        state.pending.clear();
        state.wanted_prefetch.clear();
        state.pending_prefetch.clear();
        state.wanted_text.clear();
        state.pending_text.clear();
        state.search = None;
        state.search_revision = state.search_revision.wrapping_add(1);
        self.0.ready.notify_one();
    }

    /// Replace the outstanding text requests used by an interactive selection.
    pub fn set_text_pages(&self, document: i64, pages: impl IntoIterator<Item = usize>) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.wanted_document != Some(document) {
            return;
        }
        let wanted: HashSet<_> = pages.into_iter().collect();
        state.pending_text = wanted
            .iter()
            .copied()
            .filter(|page| {
                state.text_in_flight != Some((document, *page))
                    && (!state.wanted_text.contains(page) || state.pending_text.contains(page))
            })
            .collect();
        state.wanted_text = wanted;
        self.0.ready.notify_one();
    }

    /// Search the active document one page at a time, after pending visible pages.
    /// An empty query cancels any current search.
    pub fn search(&self, document: i64, query: String) -> Option<u64> {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.wanted_document != Some(document) {
            return None;
        }
        state.search_revision = state.search_revision.wrapping_add(1);
        state.search = (!query.is_empty()).then_some(Search {
            document,
            query,
            revision: state.search_revision,
            page: 0,
        });
        self.0.ready.notify_one();
        Some(state.search_revision)
    }

    /// Replace the visible requests. Keep the requests sorted in rendering order.
    ///
    /// Already delivered requests stay valid while present. Removed requests may
    /// be requested again, in which case cached images retain their identity.
    pub fn set_pages(&self, document: i64, pages: impl IntoIterator<Item = PdfPageRequest>) {
        self.set_rasters(document, pages.into_iter().map(RasterRequest::Page), []);
    }

    /// Replace the visible requests with page regions in rendering order.
    /// Regions share the same cache budget as whole pages.
    pub fn set_tiles(&self, document: i64, tiles: impl IntoIterator<Item = PdfTileRequest>) {
        self.set_tiles_with_prefetch(document, tiles, []);
    }

    /// Queue visible tiles followed by up to two speculative tiles. A
    /// speculative tile is only emitted if it becomes visible while rendering.
    pub fn set_tiles_with_prefetch(
        &self,
        document: i64,
        tiles: impl IntoIterator<Item = PdfTileRequest>,
        prefetch: impl IntoIterator<Item = PdfTileRequest>,
    ) {
        self.set_rasters(
            document,
            tiles.into_iter().map(RasterRequest::Tile),
            prefetch,
        );
    }

    fn set_rasters(
        &self,
        document: i64,
        pages: impl IntoIterator<Item = RasterRequest>,
        prefetch: impl IntoIterator<Item = PdfTileRequest>,
    ) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.wanted_document != Some(document) {
            return;
        }
        let mut wanted = HashSet::new();
        let mut pending = VecDeque::new();
        for page in pages {
            if page.page().document == document
                && wanted.insert(page)
                && !state.in_flight.contains(&page)
                && (!state.wanted_pages.contains(&page) || state.pending.contains(&page))
            {
                pending.push_back(page);
            }
        }
        // Deliver the first newly wanted region separately, including when
        // panning retains some tiles from the previous viewport.
        if !wanted.is_subset(&state.wanted_pages) {
            state.first_in_viewport = true;
        }
        if wanted != state.wanted_pages {
            let now = Instant::now();
            if state
                .last_viewport_change
                .is_some_and(|previous| now - previous < MOTION_INTERVAL)
            {
                state.interactive_until = Some(now + MOTION_INTERVAL);
            }
            state.last_viewport_change = Some(now);
            state.viewport_revision = state.viewport_revision.wrapping_add(1);
        }
        let mut wanted_prefetch = HashSet::new();
        let mut pending_prefetch = VecDeque::new();
        for tile in prefetch.into_iter().take(2) {
            let request = RasterRequest::Tile(tile);
            if tile.page.document == document
                && !wanted.contains(&request)
                && wanted_prefetch.insert(request)
                && !state.in_flight.contains(&request)
                && (!state.wanted_prefetch.contains(&request)
                    || state.pending_prefetch.contains(&request))
            {
                pending_prefetch.push_back(request);
            }
        }
        if profile::enabled() {
            let now = profile::micros();
            let State {
                profile_pending,
                in_flight,
                ..
            } = &mut *state;
            profile_pending.retain(|request, _| {
                pending.contains(request)
                    || pending_prefetch.contains(request)
                    || in_flight.contains(request)
            });
            for request in pending.iter().chain(&pending_prefetch) {
                state.profile_pending.entry(*request).or_insert(now);
            }
        }
        state.wanted_prefetch = wanted_prefetch;
        state.pending_prefetch = pending_prefetch;
        state.wanted_pages = wanted;
        state.pending = pending;
        self.0.ready.notify_one();
    }
}

impl Drop for PdfSession {
    fn drop(&mut self) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.closed = true;
        self.0.ready.notify_one();
    }
}

fn next(queue: &Queue) -> Option<Work> {
    let prefetch_ready = std::time::Instant::now() + std::time::Duration::from_millis(12);
    let mut state = queue
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    loop {
        if state.closed {
            return None;
        }
        if let Some(open) = state.opening.take() {
            return Some(Work::Open(open));
        }
        if (state.first_in_viewport || state.pending_text.is_empty())
            && let Some(page) = state.pending.pop_front()
        {
            state.in_flight.push(page);
            let priority = if std::mem::take(&mut state.first_in_viewport) {
                RasterPriority::First
            } else {
                RasterPriority::Visible
            };
            return Some(Work::Raster(page, priority));
        }
        if let Some(document) = state.wanted_document
            && let Some(page) = state.pending_text.pop_front()
        {
            state.text_in_flight = Some((document, page));
            return Some(Work::Text(document, page));
        }
        if let Some(id) = state.pending_outline.take() {
            return Some(Work::Outline(id));
        }
        if let Some(search) = state.search.take() {
            return Some(Work::Search(search));
        }
        if !state.pending_prefetch.is_empty()
            && let Some(delay) = state
                .interactive_until
                .map_or(prefetch_ready, |until| until.max(prefetch_ready))
                .checked_duration_since(Instant::now())
        {
            let (waiting, _) = queue
                .ready
                .wait_timeout(state, delay)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = waiting;
            continue;
        }
        if let Some(tile) = state.pending_prefetch.pop_front() {
            state.in_flight.push(tile);
            return Some(Work::Raster(tile, RasterPriority::Prefetch));
        }
        state = queue
            .ready
            .wait(state)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

fn raster_batch(
    queue: &Queue,
    first: RasterRequest,
    cache: &PageCache,
    priority: RasterPriority,
) -> Vec<RasterRequest> {
    let mut state = queue
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if state.closed
        || !(state.wanted_pages.contains(&first)
            || (priority == RasterPriority::Prefetch && state.wanted_prefetch.contains(&first)))
    {
        state.in_flight.clear();
        return Vec::new();
    }
    let mut batch = vec![first];
    if priority != RasterPriority::Visible || cache.contains(first) {
        return batch;
    }
    let RasterRequest::Tile(first) = first else {
        return batch;
    };
    let Ok(first_raster) = TileRaster::new(first.page.size, first.region) else {
        return batch;
    };

    let max_tiles = if state
        .interactive_until
        .is_some_and(|until| Instant::now() < until)
    {
        2
    } else {
        4
    };
    let mut candidates: Vec<(usize, PdfTileRequest, TileRaster)> = Vec::new();
    for (index, request) in state.pending.iter().take(max_tiles - 1).enumerate() {
        let RasterRequest::Tile(tile) = request else {
            break;
        };
        if tile.page != first.page || cache.contains(*request) {
            break;
        }
        let Ok(raster) = TileRaster::new(tile.page.size, tile.region) else {
            break;
        };
        if !regions_overlap(first.region, tile.region)
            && !candidates
                .iter()
                .any(|(_, other, _)| regions_overlap(other.region, tile.region))
        {
            candidates.push((index, *tile, raster));
        }
    }

    // The priority order can place diagonally opposite tiles next to one
    // another. Try subsets of the next few requests to find a solid rectangle.
    let mut best = 0_usize;
    for mask in 1..(1_usize << candidates.len()) {
        if mask.count_ones() <= best.count_ones() {
            continue;
        }
        let (extent, padded, area) = candidates
            .iter()
            .enumerate()
            .filter(|(bit, _)| mask & (1 << bit) != 0)
            .fold(
                (first.region, first_raster.padded, region_area(first.region)),
                |(extent, padded, area), (_, (_, tile, raster))| {
                    (
                        region_union(extent, tile.region),
                        region_union(padded, raster.padded),
                        area + region_area(tile.region),
                    )
                },
            );
        if area == region_area(extent) && region_area(padded) <= MAX_TILE_BATCH_PIXELS {
            best = mask;
        }
    }

    // Remove from the back so the remaining offsets stay valid.
    for (bit, (index, _, _)) in candidates.iter().enumerate().rev() {
        if best & (1 << bit) != 0
            && let Some(request) = state.pending.remove(*index)
        {
            batch.push(request);
        }
    }
    batch[1..].reverse();
    state.in_flight.extend_from_slice(&batch[1..]);
    batch
}

fn region_area([_, _, width, height]: [u32; 4]) -> u64 {
    u64::from(width) * u64::from(height)
}

fn regions_overlap(a: [u32; 4], b: [u32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn render_batch<'a>(
    pdf: Option<&'a PdfDocument>,
    cache: &mut PageCache,
    renderer: &RenderCache<'a>,
    requests: &[RasterRequest],
) -> Vec<Result<Image, PdfError>> {
    let Some(pdf) = pdf else {
        return requests
            .iter()
            .map(|_| Err(PdfError::InvalidDocument))
            .collect();
    };
    if requests.len() > 1 {
        let page = requests[0].page();
        let regions = requests
            .iter()
            .filter_map(|req| match req {
                RasterRequest::Tile(tile) => Some(tile.region),
                RasterRequest::Page(_) => None,
            })
            .collect::<Vec<_>>();
        if let Ok(images) = pdf.render_tile_batch(page.page, page.size, &regions, renderer) {
            return images.into_iter().map(Ok).collect();
        }
    }
    // A failed batch must not turn otherwise valid tiles into errors.
    requests
        .iter()
        .copied()
        .map(|request| {
            cache
                .get(request)
                .map_or_else(|| request.render(pdf, renderer), Ok)
        })
        .collect()
}

fn serve(queue: &Queue, deliver: impl Fn(Vec<PdfEvent>)) {
    let mut work = next(queue);
    while let Some(Work::Open(OpenDocument {
        id,
        source,
        password,
        defer_outline,
    })) = work
    {
        let start = profile::enabled().then(profile::micros);
        let bytes = match source {
            PdfSource::File(path) => std::fs::read(path),
            PdfSource::Bytes(bytes) => Ok(bytes),
        };
        let read_done = start.map(|_| profile::micros());
        let mut parsed_at = None;
        let opened = bytes
            .map_err(PdfError::Read)
            .and_then(|bytes| PdfDocument::from_bytes_with_password(bytes, &password))
            .and_then(|pdf| {
                parsed_at = start.map(|_| profile::micros());
                let sizes = (0..pdf.page_count())
                    .map(|page| pdf.page_size(page))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((pdf, sizes))
            });
        let sizes_at = parsed_at.map(|_| profile::micros());
        let (document, sizes, outline) = match opened {
            Ok((pdf, sizes)) => {
                let outline = if defer_outline {
                    Vec::new()
                } else {
                    pdf.outline()
                };
                (Some(pdf), Ok(sizes), outline)
            }
            Err(error) => (None, Err(error), Vec::new()),
        };
        if let (Some(start), Some(read), Some(parsed_at), Some(sizes_at)) =
            (start, read_done, parsed_at, sizes_at)
        {
            profile::record(format_args!(
                "event=open document={id} time_us={} read_us={} parse_us={} sizes_us={} outline_us={}",
                profile::micros(),
                read - start,
                parsed_at - read,
                sizes_at - parsed_at,
                profile::micros() - sizes_at,
            ));
        }
        let state = queue
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let current = !state.closed && state.wanted_document == Some(id);
        drop(state);
        if current {
            deliver(vec![PdfEvent::Opened {
                document: id,
                result: sizes,
                outline,
            }]);
        }
        work = serve_document(queue, id, document.as_ref(), defer_outline, &deliver);
    }
}

fn serve_document(
    queue: &Queue,
    document_id: i64,
    document: Option<&PdfDocument>,
    mut defer_outline: bool,
    deliver: &impl Fn(Vec<PdfEvent>),
) -> Option<Work> {
    let event = |event| deliver(vec![event]);
    let mut cache = PageCache::default();
    let mut texts = TextCache::default();
    let mut last_links: Option<(usize, Arc<[PdfLink]>)> = None;
    let mut raster_cache = RenderCache::new();
    let mut last_page = None;
    let mut cached_renders = 0;
    while let Some(work) = next(queue) {
        match work {
            Work::Open(..) => return Some(work),
            Work::Outline(id) => {
                let Some(pdf) = document.filter(|_| id == document_id) else {
                    continue;
                };
                let started = profile::enabled().then(profile::micros);
                let entries = pdf.outline();
                if let Some(started) = started {
                    profile::record(format_args!(
                        "event=outline document={id} time_us={} elapsed_us={}",
                        profile::micros(),
                        profile::micros() - started
                    ));
                }
                let state = queue
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let current = !state.closed && state.wanted_document == Some(id);
                drop(state);
                if current {
                    event(PdfEvent::Outline {
                        document: id,
                        entries,
                    });
                }
            }
            Work::Raster(first, priority) => {
                let page = first.page();
                let pdf = document.filter(|_| page.document == document_id);
                let requests = raster_batch(queue, first, &cache, priority);
                if requests.is_empty() {
                    continue;
                }
                // Hayro owns its cache budget. Reset on page changes and
                // periodically during a long raster sequence on one page.
                if requests.iter().any(|request| !cache.contains(*request)) {
                    if last_page != Some(page.page) || cached_renders >= 24 {
                        raster_cache = RenderCache::new();
                        last_page = Some(page.page);
                        cached_renders = 0;
                    }
                    cached_renders += 1;
                }
                let prefetch = priority == RasterPriority::Prefetch;
                let trace = profile::enabled().then(|| {
                    let state = queue
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let time = profile::micros();
                    let queued = state.profile_pending.get(&first).copied().unwrap_or(time);
                    let revision = state.viewport_revision;
                    let hits = requests
                        .iter()
                        .filter(|request| cache.contains(**request))
                        .count();
                    (time, queued, revision, hits)
                });
                let results = render_batch(pdf, &mut cache, &raster_cache, &requests);
                if let Some((started, queued, revision, hits)) = trace {
                    let finished = profile::micros();
                    profile::record(format_args!(
                        "event=raster document={} revision={revision} page={} width={} height={} queued_us={queued} start_us={started} end_us={finished} tiles={} hits={hits} prefetch={prefetch}",
                        page.document,
                        page.page,
                        page.size[0],
                        page.size[1],
                        requests.len(),
                    ));
                }
                let mut state = queue
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.in_flight.clear();
                let mut ready = Vec::new();
                for (request, result) in requests.into_iter().zip(results) {
                    let visible = !state.closed && state.wanted_pages.contains(&request);
                    state.profile_pending.remove(&request);
                    if !cache.contains(request)
                        && let Ok(image) = &result
                        && (visible
                            || (prefetch
                                && !state.closed
                                && state.wanted_prefetch.contains(&request)))
                    {
                        cache.insert_if_evictable(request, image.clone(), CACHE_BYTES, |key| {
                            visible || !state.wanted_pages.contains(key)
                        });
                    }
                    if visible {
                        ready.push((request, result));
                    }
                }
                if defer_outline && pdf.is_some() && !ready.is_empty() {
                    state.pending_outline = Some(document_id);
                    defer_outline = false;
                }
                drop(state);
                if ready.is_empty() {
                    continue;
                }
                let links = last_links
                    .take()
                    .filter(|(index, _)| *index == page.page)
                    .map_or_else(
                        || {
                            Arc::from(
                                pdf.and_then(|pdf| pdf.page_links(page.page).ok())
                                    .unwrap_or_default(),
                            )
                        },
                        |(_, links)| links,
                    );
                last_links = Some((page.page, Arc::clone(&links)));
                deliver(
                    ready
                        .into_iter()
                        .map(|(request, result)| match request {
                            RasterRequest::Page(request) => PdfEvent::Page {
                                request,
                                result,
                                links: links.to_vec(),
                            },
                            RasterRequest::Tile(request) => PdfEvent::Tile {
                                request,
                                result,
                                links: links.clone(),
                            },
                        })
                        .collect(),
                );
            }
            Work::Text(id, page) => {
                let result = match document {
                    Some(pdf) if document_id == id => texts.page(pdf, page),
                    _ => Err(PdfError::InvalidDocument),
                };
                let mut state = queue
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.text_in_flight = None;
                let current = !state.closed
                    && state.wanted_document == Some(id)
                    && state.wanted_text.contains(&page);
                drop(state);
                if current {
                    event(PdfEvent::Text {
                        document: id,
                        page,
                        result,
                    });
                }
            }
            Work::Search(search) => {
                let Some(pdf) = document else {
                    continue;
                };
                if document_id != search.document {
                    continue;
                }
                let count = pdf.page_count();
                let matches = texts
                    .page(pdf, search.page)
                    .map(|text| text.find(&search.query).collect())
                    .unwrap_or_default();
                let finished = search.page.saturating_add(1) >= count;
                let mut state = queue
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let current = !state.closed && state.search_revision == search.revision;
                if current && !finished {
                    state.search = Some(Search {
                        document: search.document,
                        query: search.query.clone(),
                        revision: search.revision,
                        page: search.page + 1,
                    });
                }
                drop(state);
                if current {
                    event(PdfEvent::SearchPage {
                        document: search.document,
                        revision: search.revision,
                        query: search.query,
                        page: search.page,
                        matches,
                        finished,
                    });
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_are_delivered_after_visible_raster_in_deferred_mode()
    -> Result<(), Box<dyn std::error::Error>> {
        let bytes = crate::tests::pdf_objects(&[
            "<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>",
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 32 32] >>",
            "<< /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >>",
            "<< /Title (First Page) /Parent 4 0 R /Dest [3 0 R /Fit] >>",
        ])?;
        let (send, receive) = std::sync::mpsc::channel();
        let session = PdfSession::new(move |event| {
            let _ = send.send(event);
        })?;
        let wait = || receive.recv_timeout(Duration::from_secs(5));
        session.open_deferred_outline(1, PdfSource::Bytes(bytes.clone()), String::new());
        assert!(
            matches!(wait()?, PdfEvent::Opened { result: Ok(_), outline, .. } if outline.is_empty())
        );
        let page = PdfPageRequest {
            document: 1,
            page: 0,
            size: [32, 32],
        };
        session.set_pages(1, [page]);
        assert!(
            matches!(wait()?, PdfEvent::Page { request, result: Ok(_), .. } if request == page)
        );
        assert!(
            matches!(wait()?, PdfEvent::Outline { document: 1, entries } if entries.len() == 1 && entries[0].title == "First Page")
        );

        session.open(2, PdfSource::Bytes(bytes.clone()), String::new());
        assert!(
            matches!(wait()?, PdfEvent::Opened { document: 2, result: Ok(_), outline } if outline.len() == 1)
        );
        // A page raster failure must still leave the directory available for navigation.
        session.open_deferred_outline(3, PdfSource::Bytes(bytes), String::new());
        assert!(matches!(
            wait()?,
            PdfEvent::Opened {
                document: 3,
                result: Ok(_),
                ..
            }
        ));
        session.set_pages(
            3,
            [PdfPageRequest {
                document: 3,
                size: [0, 32],
                ..page
            }],
        );
        assert!(matches!(
            wait()?,
            PdfEvent::Page {
                result: Err(PdfError::RasterSize),
                ..
            }
        ));
        assert!(
            matches!(wait()?, PdfEvent::Outline { document: 3, entries } if entries.len() == 1)
        );
        Ok(())
    }

    #[test]
    fn rapid_viewport_changes_cap_batches_and_give_the_new_view_first_turn() {
        let page = PdfPageRequest {
            document: 1,
            page: 0,
            size: [1024, 256],
        };
        let tile = |x| {
            RasterRequest::Tile(PdfTileRequest {
                page,
                region: [x, 0, 256, 256],
            })
        };
        let requests = [tile(0), tile(256), tile(512), tile(768)];
        let queue = Queue {
            state: Mutex::new(State {
                wanted_document: Some(1),
                wanted_pages: requests.into_iter().collect(),
                pending: requests.into_iter().collect(),
                pending_text: [0].into_iter().collect(),
                first_in_viewport: true,
                interactive_until: Some(Instant::now() + Duration::from_secs(1)),
                ..State::default()
            }),
            ..Queue::default()
        };
        assert!(
            matches!(next(&queue), Some(Work::Raster(request, RasterPriority::First)) if request == requests[0])
        );
        assert!(matches!(next(&queue), Some(Work::Text(1, 0))));
        let batch = raster_batch(
            &queue,
            requests[0],
            &PageCache::default(),
            RasterPriority::Visible,
        );
        assert!(batch == requests[..2]);
    }

    #[test]
    fn prefetch_yields_to_visible_work_and_emits_only_visible_tiles()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::mpsc::{TryRecvError, channel};
        use std::time::{Duration, Instant};
        let (send, receive) = channel();
        let session = PdfSession::new(move |event| {
            let _ = send.send(event);
        })?;
        let wait = || receive.recv_timeout(Duration::from_secs(5));
        session.open(
            1,
            PdfSource::Bytes(crate::tests::two_page_pdf()?),
            String::new(),
        );
        assert!(matches!(wait()?, PdfEvent::Opened { result: Ok(_), .. }));
        let page = PdfPageRequest {
            document: 1,
            page: 0,
            size: [64, 32],
        };
        let visible = PdfTileRequest {
            page,
            region: [0, 0, 32, 32],
        };
        let speculative = PdfTileRequest {
            page,
            region: [32, 0, 32, 32],
        };
        session.set_tiles_with_prefetch(1, [visible], [speculative]);
        assert!(
            matches!(wait()?, PdfEvent::Tile { request, result: Ok(_), .. } if request == visible)
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let state = session
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.pending_prefetch.is_empty() && state.in_flight.is_empty() {
                break;
            }
            drop(state);
            if Instant::now() >= deadline {
                return Err("prefetch did not finish".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(matches!(receive.try_recv(), Err(TryRecvError::Empty)));
        session.set_tiles(1, [speculative]);
        assert!(
            matches!(wait()?, PdfEvent::Tile { request, result: Ok(_), .. } if request == speculative)
        );
        Ok(())
    }

    #[test]
    fn finds_a_dense_batch_after_a_diagonal_request() {
        let page = PdfPageRequest {
            document: 1,
            page: 0,
            size: [8192, 8192],
        };
        let tile = |x, y| {
            RasterRequest::Tile(PdfTileRequest {
                page,
                region: [x, y, 1024, 1024],
            })
        };
        let first = tile(0, 0);
        let diagonal = tile(1024, 1024);
        let adjacent = tile(0, 1024);
        let distant = tile(6144, 0);
        let queue = Queue {
            state: Mutex::new(State {
                wanted_pages: [first, diagonal, adjacent, distant].into_iter().collect(),
                pending: [diagonal, adjacent, distant].into_iter().collect(),
                in_flight: vec![first],
                ..State::default()
            }),
            ..Queue::default()
        };
        assert!(
            raster_batch(
                &queue,
                first,
                &PageCache::default(),
                RasterPriority::Visible
            ) == [first, adjacent]
        );
        let state = queue
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(state.pending.iter().copied().eq([diagonal, distant]));
        assert!(state.in_flight == [first, adjacent]);
    }

    #[test]
    fn delivers_the_first_tile_early_then_batches_adjacent_cache_misses()
    -> Result<(), Box<dyn std::error::Error>> {
        let (tx, rx) = std::sync::mpsc::channel();
        let session = PdfSession::new_batched(move |events| {
            let _ = tx.send(events);
        })?;
        let bytes = crate::tests::two_page_pdf()?;
        let pdf = PdfDocument::from_bytes(bytes.clone())?;
        session.open(1, PdfSource::Bytes(bytes), String::new());
        let wait = || rx.recv_timeout(std::time::Duration::from_secs(5));
        assert!(matches!(
            wait()?.as_slice(),
            [PdfEvent::Opened { result: Ok(_), .. }]
        ));

        let page = PdfPageRequest {
            document: 1,
            page: 0,
            size: [128, 64],
        };
        let regions = [
            [0, 0, 32, 64],
            [32, 0, 32, 64],
            [64, 0, 32, 64],
            [96, 0, 32, 64],
        ];
        let requests = regions.map(|region| PdfTileRequest { page, region });
        session.set_tiles(1, requests);
        let first = wait()?;
        assert_eq!(first.len(), 1);
        let rest = wait()?;
        assert_eq!(rest.len(), 3);
        let mut identities = Vec::new();
        for (event, expected) in first.into_iter().chain(rest).zip(requests) {
            let PdfEvent::Tile {
                request, result, ..
            } = event
            else {
                return Err("expected tile".into());
            };
            assert_eq!(request, expected);
            let asset = xrack_runtime::ImageAsset::from(result?);
            let reference = xrack_runtime::ImageAsset::from(pdf.render_tile_image(
                0,
                page.size,
                request.region,
            )?);
            let pixels = asset.pixels().ok_or("missing tile pixels")?;
            let expected = reference.pixels().ok_or("missing reference pixels")?;
            let region = |image: &ImageAsset, size: [u32; 2]| {
                image
                    .sampling_region()
                    .unwrap_or([0.0, 0.0, size[0] as f32, size[1] as f32])
                    .map(|value| value.round() as usize)
            };
            let [x, y, width, height] = region(&asset, pixels.size);
            let [reference_x, reference_y, reference_width, reference_height] =
                region(&reference, expected.size);
            assert_eq!([width, height], [reference_width, reference_height]);
            for row in 0..height {
                let left = ((row + y) * pixels.size[0] as usize + x) * 4;
                let right = ((row + reference_y) * expected.size[0] as usize + reference_x) * 4;
                assert_eq!(
                    &pixels.bytes[left..left + width * 4],
                    &expected.bytes[right..right + width * 4]
                );
            }
            identities.push(pixels.identity);
        }
        assert_ne!(identities[0], identities[1]);
        assert_eq!(identities[1], identities[2]);
        assert_eq!(identities[2], identities[3]);
        session.set_tiles(1, [requests[1]]);
        session.set_tiles(1, [requests[0], requests[1]]);
        let Some(PdfEvent::Tile {
            request, result, ..
        }) = wait()?.into_iter().next()
        else {
            return Err("expected cached tile".into());
        };
        assert_eq!(request, requests[0]);
        let asset = xrack_runtime::ImageAsset::from(result?);
        assert_eq!(
            asset.pixels().ok_or("missing cached pixels")?.identity,
            identities[0]
        );
        Ok(())
    }

    #[test]
    fn charges_shared_backing_once_and_evicts_its_tiles_together()
    -> Result<(), Box<dyn std::error::Error>> {
        use xrack_runtime::LoadedImage;
        let page = PdfPageRequest {
            document: 1,
            page: 0,
            size: [12, 4],
        };
        let request = |x| {
            RasterRequest::Tile(PdfTileRequest {
                page,
                region: [x, 0, 4, 4],
            })
        };
        let first = LoadedImage::from_rgba8([8, 4], vec![0; 128]).ok_or("invalid backing")?;
        let left = first
            .clone()
            .with_sampling_clip([0.0, 0.0, 0.5, 1.0])
            .ok_or("invalid left tile")?;
        let right = first
            .with_sampling_clip([0.5, 0.0, 1.0, 1.0])
            .ok_or("invalid right tile")?;
        let unrelated =
            Image::Loaded(LoadedImage::from_rgba8([4, 4], vec![0; 64]).ok_or("invalid tile")?);
        let mut cache = PageCache::default();
        cache.insert_if_evictable(request(0), Image::Loaded(left), 128, |_| true);
        cache.insert_if_evictable(request(4), Image::Loaded(right), 128, |_| true);
        assert_eq!(cache.bytes, 128);
        assert_eq!(cache.backings.len(), 1);
        assert_eq!(cache.tiles.len(), 2);
        // A speculative insert must protect the entire backing while a tile is visible.
        cache.insert_if_evictable(request(8), unrelated.clone(), 128, |key| *key != request(4));
        assert!(cache.get(request(0)).is_some());
        assert!(cache.get(request(4)).is_some());
        assert!(!cache.contains(request(8)));
        cache.insert_if_evictable(request(8), unrelated, 128, |_| true);
        assert!(!cache.contains(request(0)));
        assert!(!cache.contains(request(4)));
        assert!(cache.contains(request(8)));
        assert_eq!(cache.bytes, 64);
        Ok(())
    }

    #[test]
    fn search_and_selection_share_page_text_and_open_clears_the_cache()
    -> Result<(), Box<dyn std::error::Error>> {
        fn document(text: &str) -> std::io::Result<Vec<u8>> {
            let content = format!("BT /F 12 Tf 2 16 Td ({text}) Tj ET");
            let stream = format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            );
            crate::tests::pdf_objects(&[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 32] /Resources << /Font << /F 4 0 R >> >> /Contents 5 0 R >>",
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
                &stream,
            ])
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let session = PdfSession::new(move |event| {
            let _ = tx.send(event);
        })?;
        let wait = || rx.recv_timeout(std::time::Duration::from_secs(5));
        session.open(
            1,
            PdfSource::Bytes(document("Original text")?),
            String::new(),
        );
        assert!(matches!(wait()?, PdfEvent::Opened { result: Ok(_), .. }));
        session.set_text_pages(1, [0]);
        let PdfEvent::Text { result, .. } = wait()? else {
            return Err("expected text".into());
        };
        let original = result?;
        assert_eq!(original.text(), "Original text");

        session
            .search(1, "Original".into())
            .ok_or("search task not queued")?;
        let PdfEvent::SearchPage {
            matches,
            finished: true,
            ..
        } = wait()?
        else {
            return Err("expected search results".into());
        };
        assert_eq!(matches.len(), 1);
        session.set_text_pages(1, []);
        session.set_text_pages(1, [0]);
        let PdfEvent::Text { result, .. } = wait()? else {
            return Err("expected cached text".into());
        };
        assert_eq!(result?.text().as_ptr(), original.text().as_ptr());

        session.open(
            2,
            PdfSource::Bytes(document("Replacement text")?),
            String::new(),
        );
        assert!(matches!(
            wait()?,
            PdfEvent::Opened {
                document: 2,
                result: Ok(_),
                ..
            }
        ));
        session.set_text_pages(2, [0]);
        let PdfEvent::Text { result, .. } = wait()? else {
            return Err("expected new text".into());
        };
        assert_eq!(result?.text(), "Replacement text");
        Ok(())
    }

    #[test]
    fn opens_one_document_and_reuses_pages_in_the_current_viewport()
    -> Result<(), Box<dyn std::error::Error>> {
        let (tx, rx) = std::sync::mpsc::channel();
        let session = PdfSession::new(move |event| {
            let _ = tx.send(event);
        })?;
        let wait = || rx.recv_timeout(std::time::Duration::from_secs(5));
        session.open(
            1,
            PdfSource::Bytes(crate::tests::two_page_pdf()?),
            String::new(),
        );
        let PdfEvent::Opened {
            document: 1,
            result,
            ..
        } = wait()?
        else {
            return Err("expected open result".into());
        };
        assert_eq!(result?, vec![[8.0, 4.0]; 2]);
        let first = PdfPageRequest {
            document: 1,
            page: 0,
            size: [16, 8],
        };
        let second = PdfPageRequest { page: 1, ..first };
        session.set_pages(1, [first, second]);
        let PdfEvent::Page {
            request, result, ..
        } = wait()?
        else {
            return Err("expected first page".into());
        };
        assert_eq!(request, first);
        let original = result?;
        let PdfEvent::Page {
            request, result, ..
        } = wait()?
        else {
            return Err("expected second page".into());
        };
        assert_eq!(request, second);
        assert_ne!(result?, original);

        session.set_pages(1, [second]);
        session.set_pages(1, [first, second]);
        let PdfEvent::Page {
            request, result, ..
        } = wait()?
        else {
            return Err("expected cached page".into());
        };
        assert_eq!(request, first);
        assert_eq!(result?, original);
        Ok(())
    }
}
