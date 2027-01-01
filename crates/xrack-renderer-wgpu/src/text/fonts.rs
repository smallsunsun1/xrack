//! Discover system fonts and resolve registered outlines, families, and fallback faces.

use super::*;

impl OutlineGlyphCache {
    pub(super) fn get(
        &mut self,
        font: FontId,
        glyph: u16,
        read: impl FnOnce() -> Option<OutlineGlyph>,
    ) -> Option<OutlineGlyph> {
        // Bounds for a large character set fit in the cache without a
        // hash-table entry for every glyph. Allocate only pages in use.
        const MAX_PAGES: usize = 512;
        let glyph = usize::from(glyph);
        let key = (font, glyph / OUTLINE_PAGE_SIZE);
        if self.pages.len() == MAX_PAGES && !self.pages.contains_key(&key) {
            self.pages.clear();
        }
        let page = self
            .pages
            .entry(key)
            .or_insert_with(|| Box::new([None; OUTLINE_PAGE_SIZE]));
        *page[glyph % OUTLINE_PAGE_SIZE].get_or_insert_with(read)
    }
}

pub(crate) fn atlas_size_range(size: f32, scale: f32) -> [f32; 2] {
    // A previous paint in the same the painter size bin may have produced
    // slightly different rounded bearings and texel extents.
    let size_bin = (size * scale * 10.0).trunc();
    [
        (size_bin / 10.0 - 0.0001).max(0.0),
        (size_bin + 1.0) / 10.0 + 0.0001,
    ]
}

impl OutlineGlyph {
    pub(crate) fn atlas_extents(self, size_range: [f32; 2]) -> Option<GlyphExtents> {
        let ink = self.bounds?;
        let [small, large] = size_range.map(|size| size / f32::from(self.units_per_em));
        let bearing = [f32::from(ink.x_min), -f32::from(ink.y_max)];
        Some(GlyphExtents {
            min_bearing: bearing.map(|value| (value * small).min(value * large).round()),
            max_bearing: bearing.map(|value| (value * small).max(value * large).round()),
            size: [ink.width(), ink.height()].map(|extent| (f32::from(extent) * large).ceil()),
        })
    }
}

impl GlyphExtents {
    pub(crate) fn padded_edges(self) -> [f32; 4] {
        [
            self.min_bearing[0] - 1.0,
            self.min_bearing[1] - 1.0,
            self.max_bearing[0] + self.size[0] + 1.0,
            self.max_bearing[1] + self.size[1] + 1.0,
        ]
    }
}

impl FontCatalog {
    pub(super) fn with_outline_face<R>(
        &self,
        font: FontId,
        read: impl FnOnce(&OutlineFace<'_>) -> R,
    ) -> Option<R> {
        use std::collections::hash_map::Entry;

        let mut parsed = self.parsed_outlines.borrow_mut();
        let face = match parsed.entry(font) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let source = self.outline_faces.get(&font)?.clone();
                let face = ParsedOutlineFace::try_new(source, |source| {
                    ttf_parser::Face::parse(source.bytes.as_ref(), source.index)
                })
                .ok()?;
                entry.insert(face)
            }
        }
        .borrow_dependent();
        Some(read(face))
    }

    pub(super) fn outline_glyph(&self, font: FontId, glyph: u16) -> Option<OutlineGlyph> {
        self.with_outline_face(font, |face| {
            let glyph = ttf_parser::GlyphId(glyph);
            if face.is_variable()
                || face.is_color_glyph(glyph)
                || face.glyph_svg_image(glyph).is_some()
                || face.glyph_raster_image(glyph, u16::MAX).is_some()
            {
                return None;
            }
            Some(OutlineGlyph {
                bounds: face.glyph_bounding_box(glyph),
                units_per_em: face.units_per_em(),
            })
        })
        .flatten()
    }

    pub(super) fn new(
        db: Database,
        loaded: HashMap<fontdb::ID, Option<FontId>>,
        first: Option<FontId>,
        fallback: &[FallbackFace],
    ) -> Self {
        let primary = db
            .faces()
            .find(|face| first.is_some() && loaded.get(&face.id) == Some(&first))
            .or_else(|| db.faces().next())
            .and_then(|face| face.families.first())
            .map(|(family, _)| family.clone())
            .unwrap_or_default();
        let outline_faces = fallback
            .iter()
            .filter_map(|fallback| {
                let font = loaded.get(&fallback.id?).copied().flatten()?;
                Some((font, fallback.source.clone()))
            })
            .collect();
        Self {
            db,
            primary,
            loaded,
            outline_faces,
            parsed_outlines: RefCell::default(),
            matches: HashMap::new(),
            match_generation: 0,
        }
    }

    pub(super) fn cached_match(
        &self,
        request: &FontRequest,
        fallback: bool,
    ) -> Option<Option<FontId>> {
        self.matches
            .get(request)
            .and_then(|cached| cached[usize::from(fallback)])
    }

    pub(super) fn resolve(
        &mut self,
        context: &TextContext,
        request: &FontRequest,
        fallback: bool,
    ) -> Option<FontId> {
        if let Some(font) = self.cached_match(request, fallback) {
            return font;
        }
        let family = match request.family.as_str() {
            "" => self.primary.as_str(),
            "sans-serif" => self.db.family_name(&Family::SansSerif),
            "serif" => self.db.family_name(&Family::Serif),
            // Respect the configured generic family before considering
            // other faces. Discovery order can put a symbol font first.
            "monospace" => self
                .db
                .query(&Query {
                    families: &[Family::Monospace],
                    ..Default::default()
                })
                .and_then(|id| self.db.face(id))
                .filter(|face| face.monospaced)
                .or_else(|| self.db.faces().find(|face| face.monospaced))
                .and_then(|face| face.families.first())
                .map_or(self.db.family_name(&Family::Monospace), |(name, _)| name),
            name => self
                .db
                .faces()
                .flat_map(|face| &face.families)
                .find(|(family, _)| family.eq_ignore_ascii_case(name))
                .map_or(name, |(family, _)| family),
        };
        let families = [Family::Name(family), Family::Name(&self.primary)];
        let id = self.db.query(&Query {
            families: &families[..if fallback { 2 } else { 1 }],
            weight: Weight(request.weight),
            style: request.style,
            ..Default::default()
        });
        let font = id.and_then(|id| {
            *self.loaded.entry(id).or_insert_with(|| {
                let source = FontSource::from_database(&self.db, id)?;
                let font = source.load(context).ok()?;
                self.outline_faces.insert(font, source);
                Some(font)
            })
        });
        // Bound memoization of requests supplied by dynamic application bindings.
        if self.matches.len() >= 128 {
            self.matches.clear();
            self.match_generation = self.match_generation.wrapping_add(1);
        }
        self.matches.entry(request.clone()).or_default()[usize::from(fallback)] = Some(font);
        font
    }
}

impl AsRef<[u8]> for FontBytes {
    fn as_ref(&self) -> &[u8] {
        self.0.as_ref().as_ref()
    }
}

impl FontSource {
    pub(super) fn new(bytes: FontBytes, index: u32) -> Self {
        Self { bytes, index }
    }

    fn from_database(db: &Database, id: fontdb::ID) -> Option<Self> {
        let face = db.face(id)?;
        let bytes = if let fontdb::Source::Binary(data) = &face.source {
            FontBytes(data.clone())
        } else {
            db.with_face_data(id, |data, _| FontBytes(Arc::new(Arc::<[u8]>::from(data))))?
        };
        Some(Self::new(bytes, face.index))
    }

    pub(super) fn load(&self, context: &TextContext) -> Result<FontId, String> {
        context
            .add_shared_font_with_index(self.bytes.clone(), self.index)
            .map_err(|error| error.to_string())
    }
}

impl SystemFonts {
    pub(crate) fn discover() -> Self {
        let mut database = Database::new();
        database.load_system_fonts();
        // A minimal Linux installation can keep fontdb's defaults (Arial
        // and Courier New) without either font. Prefer a text family over
        // a script-specific fallback or the first face in a collection.
        #[cfg(target_os = "linux")]
        {
            let has_family = |db: &Database, family| {
                db.query(&Query {
                    families: &[family],
                    ..Default::default()
                })
            };
            if has_family(&database, Family::SansSerif).is_none() {
                for name in ["DejaVu Sans", "Liberation Sans", "Noto Sans"] {
                    if has_family(&database, Family::Name(name)).is_some() {
                        database.set_sans_serif_family(name);
                        break;
                    }
                }
            }
            if !has_family(&database, Family::Monospace)
                .and_then(|id| database.face(id))
                .is_some_and(|face| face.monospaced)
            {
                for name in ["DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono"] {
                    if has_family(&database, Family::Name(name)).is_some() {
                        database.set_monospace_family(name);
                        break;
                    }
                }
            }
        }
        // fontdb's Apple system font discovery targets macOS.
        #[cfg(target_os = "ios")]
        database.load_fonts_dir("/System/Library/Fonts");
        #[cfg(target_os = "android")]
        {
            database.load_fonts_dir("/system/fonts");
            database.set_sans_serif_family("Roboto");
        }
        Self {
            database: Arc::new(database),
            fallback_files: Mutex::default(),
        }
    }

    pub(super) fn register_fallback(
        &self,
        id: fontdb::ID,
        context: &TextContext,
        allow_deferred: bool,
    ) -> Option<(FontSource, Option<FontId>)> {
        let face = self.database.face(id)?;
        let fontdb::Source::File(path) = &face.source else {
            let source = FontSource::from_database(&self.database, id)?;
            let font = source.load(context).ok();
            return Some((source, font));
        };
        let mut files = self
            .fallback_files
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cached = files.get(path).and_then(std::sync::Weak::upgrade);
        let was_cached = cached.is_some();
        let _ = allow_deferred;
        let source = 'source: {
            break 'source match cached {
                Some(bytes) => FontSource::new(FontBytes(bytes), face.index),
                None => FontSource::from_database(&self.database, id)?,
            };
        };
        let font = source.load(context).ok();
        if !was_cached && font.is_some() {
            // A font collection can supply multiple faces. Store its bytes
            // once and let the last renderer release them.
            files.insert(path.clone(), Arc::downgrade(&source.bytes.0));
        }
        Some((source, font))
    }
}

#[cfg(target_os = "macos")]
impl PreparedSystemFonts {
    pub(super) fn discover() -> Result<Self, String> {
        let system = SystemFonts::discover();
        let fallback_sources = TextSystem::from_system_fonts(&system)?.fallback_sources;
        Ok(Self {
            system,
            fallback_sources,
        })
    }

    pub(crate) fn spawn(prepare_emoji: bool) -> std::sync::mpsc::Receiver<Self> {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("xrack-system-fonts".into())
            .spawn(move || {
                let Ok(prepared) = Self::discover() else {
                    return;
                };
                let _ = prepare_emoji;
                if send.send(prepared).is_err() {
                    return;
                }
            });
        receive
    }

    pub(crate) fn register(
        self,
        storage: &std::sync::OnceLock<SystemFonts>,
    ) -> Result<TextSystem, String> {
        let Self {
            system,
            fallback_sources,
        } = self;
        // The retained bytes are still live when this context registers them
        // through the system cache. Font IDs never leave the worker context.
        let text = TextSystem::from_system_fonts(storage.get_or_init(|| system));
        drop(fallback_sources);
        text
    }
}

impl CanvasFonts {
    pub(crate) fn apply(self, renderer: &mut crate::Renderer, window: &mut Node) {
        let (scale, bold) = self.text_settings();
        self.apply_to_window(window);
        renderer.set_font_scale(scale);
        renderer.set_system_bold_text(bold);
    }

    pub(crate) fn text_settings(&self) -> (FontScale, bool) {
        (self.scale.clone(), self.bold)
    }

    pub(crate) fn replay_text(&self, live: &TextSystem) -> TextSystem {
        let mut text =
            TextSystem::from_font_context(live.base.clone(), live.fallback_sources.clone());
        text.bundled = live.bundled.clone();
        let mut style = Node::new(xrack_runtime::ItemKind::Window, None);
        self.clone().apply_to_window(&mut style);
        text.set_window(&style);
        let (scale, bold) = self.text_settings();
        text.set_font_scale(scale);
        text.set_system_bold_text(bold);
        text
    }

    pub(crate) fn apply_to_window(self, window: &mut Node) {
        match self.bundled {
            Some(SceneFonts::Embedded(fonts)) => window.set_embedded_fonts(Some(fonts)),
            Some(SceneFonts::Loaded(fonts)) => window.set_loaded_fonts(Some(fonts)),
            None => {}
        }
        window.write_input("default-font-family", self.family);
        window.write_input("default-font-weight", i64::from(self.weight));
        window.write_input("default-font-italic", self.italic);
        if let Some(size) = self.size {
            window.write_input("default-font-size", xrack_runtime::Length(f64::from(size)));
        }
    }
}

impl SceneFonts {
    pub(super) fn from_scene(scene: &Node) -> Option<Self> {
        scene
            .common
            .fonts
            .map(Self::Embedded)
            .or_else(|| scene.common.loaded_fonts.clone().map(Self::Loaded))
    }

    pub(super) fn load(&self, database: &mut Database) {
        match self {
            Self::Embedded(fonts) => {
                for &source in fonts.sources() {
                    database.load_font_source(fontdb::Source::Binary(Arc::new(source)));
                }
            }
            Self::Loaded(fonts) => {
                for source in fonts.sources() {
                    database.load_font_source(fontdb::Source::Binary(source.clone()));
                }
            }
        }
    }
}

pub(super) fn font_family_names(system: &Database, bundled: Option<&Database>) -> Vec<String> {
    let mut families: Vec<_> = system
        .faces()
        .chain(bundled.into_iter().flat_map(Database::faces))
        .filter_map(|face| face.families.first())
        .map(|(family, _)| family.clone())
        .collect();
    families.sort_by_cached_key(|family| (family.to_ascii_lowercase(), family.clone()));
    families.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    families
}
