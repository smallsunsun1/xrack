mod advances;
mod context;
mod fonts;
mod labels;
mod measurement;
mod painting;

pub(super) use advances::{
    ascii_word_bounds, han_word_bounds, reserve_reflow_words, single_ltr_shaping_run,
};
pub(super) use fonts::atlas_size_range;
use fonts::font_family_names;
pub(super) use painting::with_text_slant;
pub(crate) use painting::{fill_selected_text, fill_with_selection};

#[cfg(target_os = "android")]
pub(crate) mod android_emoji;
pub(crate) mod cell_glyphs;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) mod color_glyphs;
pub(crate) mod editor;
pub(crate) mod editor_ink;
pub use editor_ink::EditorInkStats;
pub(crate) mod glyph_masks;
pub(crate) mod inline_images;
mod inspection;
#[cfg(target_os = "ios")]
pub(crate) mod ios_font;
pub(crate) mod label_glyphs;
pub(crate) mod retained_text;
pub(crate) mod styled_ink;
pub(crate) mod styled_text;
mod table_borders;
use fontdb::{Database, Family, Query, Style, Weight};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    hash::BuildHasher,
    num::NonZeroUsize,
    ops::Range,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::{Arc, Mutex},
};
use xrack_layout::{
    FontScale, LabelMeasurements, LabelPlan, LabelStyle, LayoutNode, Point, Rect, Size,
    StyledTextLayout, TextAlignment, TextAreaLayout, TextMeasurer, VisualTextLine,
    text_editor_viewport,
};
use xrack_painter::{
    Align, Baseline, Canvas, Color, ErrorKind, FillRule, FontId, Paint, Path, TextContext,
    TextDecoration, TextMetrics, renderer::WGPURenderer,
};
use xrack_runtime::{
    EmbeddedFonts, LayoutDirection, Node, SharedNodeIdentity, TextStyle, TextWrap,
};

pub(super) use cell_shaping::AsciiMetrics;
use unicode_bidi::{BidiClass, bidi_class};
use unicode_segmentation::UnicodeSegmentation;

#[cfg(target_os = "android")]
use crate::{AndroidGlyphBitmap, android_emoji::Emoji};
#[cfg(target_os = "ios")]
use crate::{color_glyphs::ColorGlyphs, ios_font::NativeFont};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct FontRequest {
    family: String,
    weight: u16,
    style: Style,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct StyledFace {
    id: Option<FontId>,
    weight: u16,
    style: Style,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct LabelFont {
    size: f32,
    face: Option<StyledFace>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct LabelSettings {
    available: [u32; 2],
    style: LabelStyle,
    font_size: u32,
    face: Option<StyledFace>,
    registered_fonts: [usize; 2],
}

struct CachedLabel {
    settings: LabelSettings,
    label: Rc<PreparedLabel>,
    reusable_widths: Option<Range<f32>>,
    bytes: usize,
}

impl Drop for CachedLabel {
    fn drop(&mut self) {
        if let Some(source) = &self.label.source {
            source.cached_plans.set(source.cached_plans.get() - 1);
        }
    }
}

const LARGE_LABEL_BYTES: usize = 48 * 1024;

struct LabelSource {
    text: Box<str>,
    fingerprint: u64,
    cached_plans: Cell<usize>,
    large_glyph_repertoire: OnceCell<bool>,
}

impl LabelSource {
    fn bytes(&self) -> usize {
        size_of::<Self>() + self.text.len()
    }
}

struct ReusableLabel {
    widths: Range<f32>,
    settings: LabelSettings,
    label: Weak<PreparedLabel>,
}

struct LabelSnapshot {
    // An admitted plain label keeps its own color, if any. Resolve the theme
    // and enabled state from the current frame.
    plain_tint: Cell<Option<Option<xrack_runtime::Color>>>,
    node: SharedNodeIdentity,
    available: Size,
    direction: Option<LayoutDirection>,
    registered_fonts: [usize; 2],
    label: Weak<PreparedLabel>,
}

#[derive(Default)]
struct LabelSnapshotSlot {
    seen: usize,
    prepared: Option<LabelSnapshot>,
}

enum PreparedLineText {
    Source(Range<u32>),
    Owned(usize),
}

struct PreparedLabelLine {
    origin: Point,
    text: PreparedLineText,
}

pub(crate) struct PreparedLabel {
    size: Size,
    metrics: xrack_runtime::TextViewMetrics,
    lines: Vec<PreparedLabelLine>,
    owned_lines: Vec<String>,
    source: Option<Rc<LabelSource>>,
    pub(super) font: LabelFont,
    paint: Paint,
    plain_line: Cell<Option<(u32, bool)>>,
    glyphs: RefCell<Option<(f32, crate::cell_glyphs::Run)>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LabelAdvanceFont {
    face: Option<StyledFace>,
    size: u32,
    registered_fonts: [usize; 2],
}

#[derive(Default)]
struct LabelAdvances {
    font: Option<LabelAdvanceFont>,
    widths: HashMap<Box<str>, f32>,
    token_widths: HashMap<Box<str>, f32>,
    word_advances: Option<LabelWordAdvances>,
    ideograph_widths: Option<Box<[f32]>>,
    bytes: usize,
    unretained: u16,
}

struct LabelWordAdvances {
    source: Box<str>,
    index: Rc<LabelWordIndex>,
    widths: Vec<f32>,
    probe_start: Option<usize>,
    probe_prefixes: Vec<f32>,
}

pub(super) struct LabelWordIndex {
    byte_to_word: Box<[u32]>,
    words: Vec<IndexedLabelWord>,
}

struct IndexedLabelWord {
    end: u32,
    group: u32,
    may_split: bool,
}

pub(super) struct IndexedWordSpan {
    start: usize,
    end: usize,
    first: usize,
    last: usize,
}

#[derive(Default)]
struct LabelCache {
    advances: LabelAdvances,
    recent_wrap: Option<u64>,
    rejected_wrap: Option<u64>,
    recent_source: Weak<LabelSource>,
    measurements: Option<(LabelAdvanceFont, LabelMeasurements)>,
    reusable: VecDeque<ReusableLabel>,
    entries: HashMap<u64, CachedLabel>,
    snapshots: Vec<LabelSnapshotSlot>,
    snapshot_probes: Cell<usize>,
    snapshot_hits: Cell<usize>,
    low_hit_frames: u8,
    retry_snapshots_in: u8,
    order: VecDeque<u64>,
    bytes: usize,
}

struct FontCatalog {
    db: Database,
    primary: String,
    loaded: HashMap<fontdb::ID, Option<FontId>>,
    // Glyph bounds use the same bytes as the registered font.
    outline_faces: HashMap<FontId, FontSource>,
    parsed_outlines: RefCell<HashMap<FontId, ParsedOutlineFace>>,
    matches: HashMap<FontRequest, [Option<Option<FontId>>; 2]>,
    match_generation: u64,
}

type OutlineFace<'a> = ttf_parser::Face<'a>;

self_cell::self_cell!(
    struct ParsedOutlineFace {
        owner: FontSource,
        #[covariant]
        dependent: OutlineFace,
    }
);

#[derive(Clone, Copy)]
pub(crate) struct OutlineGlyph {
    pub(crate) bounds: Option<ttf_parser::Rect>,
    pub(crate) units_per_em: u16,
}

const OUTLINE_PAGE_SIZE: usize = 128;
type OutlinePage = [Option<Option<OutlineGlyph>>; OUTLINE_PAGE_SIZE];

#[derive(Default)]
struct OutlineGlyphCache {
    pages: HashMap<(FontId, usize), Box<OutlinePage>>,
}

#[derive(Clone, Copy)]
pub(super) struct GlyphExtents {
    pub(super) min_bearing: [f32; 2],
    pub(super) max_bearing: [f32; 2],
    pub(super) size: [f32; 2],
}

type FontData = dyn AsRef<[u8]> + Send + Sync;

#[derive(Clone)]
struct FontBytes(Arc<FontData>);

#[derive(Clone)]
struct FontSource {
    bytes: FontBytes,
    index: u32,
}

/// System font metadata and a cache of file data used by live renderers.
/// Font IDs and mutable shaping state belong to each renderer's own context.
pub(super) struct SystemFonts {
    database: Arc<Database>,
    fallback_files: Mutex<HashMap<PathBuf, std::sync::Weak<FontData>>>,
}

/// Keep the system font files alive between worker discovery and registration
/// on the renderer's own text context.
#[cfg(target_os = "macos")]
pub(super) struct PreparedSystemFonts {
    system: SystemFonts,
    fallback_sources: Vec<FallbackFace>,
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn system_fallback_files_are_shared_across_independent_font_contexts() {
    let prepared = PreparedSystemFonts::spawn(false).recv().unwrap();
    let prepared_files = prepared.system.fallback_files.lock().unwrap().clone();
    let storage = std::sync::OnceLock::new();
    let first = prepared.register(&storage).unwrap();
    let fonts = storage.get().unwrap();
    let second = TextSystem::from_system_fonts(fonts).unwrap();
    let files = fonts.fallback_files.lock().unwrap();
    assert!(prepared_files.iter().all(|(path, bytes)| {
        files
            .get(path)
            .is_some_and(|registered| bytes.ptr_eq(registered))
    }));
    drop(files);
    assert!(!Rc::ptr_eq(first.context_key(), second.context_key()));
    assert_eq!(first.fallback_sources.len(), second.fallback_sources.len());
    let mut shared_files = 0;
    for (first, second) in first.fallback_sources.iter().zip(&second.fallback_sources) {
        assert_eq!(first.id, second.id);
        assert_eq!(first.source.index, second.source.index);
        if first
            .id
            .and_then(|id| fonts.database.face(id))
            .is_some_and(|face| matches!(face.source, fontdb::Source::File(_)))
        {
            assert!(Arc::ptr_eq(&first.source.bytes.0, &second.source.bytes.0));
            shared_files += 1;
        }
    }
    assert!(shared_files > 0);
    drop(first);
    drop(second);
    assert!(
        fonts
            .fallback_files
            .lock()
            .unwrap()
            .values()
            .all(|bytes| bytes.strong_count() == 0)
    );
}

#[derive(Clone)]
struct FallbackFace {
    id: Option<fontdb::ID>,
    source: FontSource,
}

#[derive(Clone, PartialEq)]
enum SceneFonts {
    Embedded(&'static EmbeddedFonts),
    Loaded(xrack_runtime::LoadedFonts),
}

#[derive(Clone, PartialEq)]
pub(crate) struct CanvasFonts {
    bundled: Option<SceneFonts>,
    family: String,
    weight: u16,
    italic: bool,
    size: Option<f32>,
    scale: FontScale,
    bold: bool,
}

#[cfg(target_os = "ios")]
struct NativeFallback {
    regular: (FontId, Rc<NativeFont>),
    bold: Option<(FontId, Rc<NativeFont>)>,
    bold_fonts: Vec<FontId>,
}

#[derive(Default)]
struct KnownStyledFonts {
    family: String,
    weight: u16,
    italic: bool,
    system_bold: bool,
    catalog_generations: [u64; 2],
    styles: u8,
}

struct FontContext {
    identity: Rc<()>,
    known_styled_fonts: RefCell<KnownStyledFonts>,
    families: Vec<String>,
    context: TextContext,
    fallback: Vec<FontId>,
    bold_fallback: OnceCell<Box<[FontId]>>,
    catalog: RefCell<FontCatalog>,
    bundled: Option<RefCell<FontCatalog>>,
    #[cfg(target_os = "android")]
    emoji_font: Option<(FontId, std::path::PathBuf, u32)>,
    #[cfg(target_os = "ios")]
    native_fallback: Option<NativeFallback>,
    #[cfg(target_os = "ios")]
    native_emoji: Option<(FontId, Rc<NativeFont>)>,
}

// The styled projection already owns the verified text. Keep only one
// source and avoid copying or comparing a second document-sized string.
enum EditorContent {
    Plain(String),
    Styled(xrack_runtime::StyledText),
}
impl EditorContent {
    fn matches(&self, text: &str, styles: Option<&xrack_runtime::StyledText>) -> bool {
        match (self, styles) {
            (Self::Styled(previous), Some(next)) => previous == next,
            (Self::Plain(previous), None) => previous == text,
            _ => false,
        }
    }
}
struct EditLayout {
    shapes: xrack_layout::EditorShapeCache,
    family: String,
    content: EditorContent,
    size: f32,
    face: Option<StyledFace>,
    wrap: TextWrap,
    alignment: TextAlignment,
    layout: TextAreaLayout,
}

struct EditLine {
    text: String,
    size: f32,
    face: Option<StyledFace>,
    geometry: Rc<VisualTextLine>,
}

mod canvas_path;
mod cell_shaping;

pub(super) type CellFonts = [Option<FontId>; 8];

pub(super) struct CellPaint {
    pub(super) paint: Paint,
    pub(super) fonts: CellFonts,
}

/// One font registry and shaping cache shared by measurement and drawing.
pub struct TextSystem {
    base: Rc<FontContext>,
    fallback_sources: Vec<FallbackFace>,
    bundled: Option<(SceneFonts, Rc<FontContext>)>,
    active_fonts: Option<SceneFonts>,
    default_family: String,
    default_weight: u16,
    default_italic: bool,
    default_size: Option<f32>,
    font_scale: FontScale,
    system_bold_text: bool,
    typography: Rc<()>,
    intrinsic_measurements: xrack_layout::IntrinsicMeasurements,
    edit_layout: RefCell<Option<EditLayout>>,
    pub(crate) editor_ink: RefCell<editor_ink::Lines>,
    edit_line: RefCell<Option<EditLine>>,
    label_layouts: RefCell<LabelCache>,
    pub(super) label_glyphs: RefCell<crate::label_glyphs::Cache>,
    label_snapshots_enabled: bool,
    outline_glyphs: RefCell<OutlineGlyphCache>,
    cell_shapes: RefCell<cell_shaping::Cache>,
    pub(super) cell_glyphs: RefCell<crate::cell_glyphs::Cache>,
    styled_layouts: RefCell<crate::styled_text::LayoutCache>,
    retained_styled_text_enabled: bool,
    retained_text: RefCell<Option<crate::retained_text::Cache>>,
    pub(crate) styled_ink: RefCell<crate::styled_ink::InkCache>,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub(super) native_styled_masks_pending: Cell<bool>,
    #[cfg(target_os = "android")]
    android_emoji: Option<RefCell<Emoji>>,
    #[cfg(target_os = "ios")]
    color_glyphs: RefCell<ColorGlyphs>,
}

fn weight(value: Option<i64>, fallback: u16) -> u16 {
    value
        .filter(|&weight| weight != 0)
        .map_or(fallback, |weight| weight.clamp(100, 900) as u16)
}

mod word_advances_tests;

mod prepared_labels_tests;

#[test]
fn right_to_left_breaks_return_logical_source_ranges() -> Result<(), String> {
    let text = TextSystem::system()?;
    let paint = text.paint(14., Color::white(), false);
    for value in [
        "حرارة 1234",
        "מהירות 1234",
        "A לחץ 1234",
        "ضغط 123 V",
        "مَرْحَبًا 12",
        "東京 1234",
    ] {
        let ranges = text.lines(value, &paint, 1000.);
        assert_eq!(ranges.as_slice(), [0..value.len()], "{value}");
        for width in [0.5, 18., 45.] {
            let ranges = text.lines(value, &paint, width);
            let mut end = 0;
            for line in ranges {
                assert_eq!(line.start, end);
                assert!(!line.is_empty() && value.get(line.clone()).is_some());
                end = line.end;
            }
            assert_eq!(
                end,
                value.len(),
                "lost source bytes at width {width} for {value}"
            );
        }
    }
    Ok(())
}
