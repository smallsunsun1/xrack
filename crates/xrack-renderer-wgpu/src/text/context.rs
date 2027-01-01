//! Create and update text contexts from bundled and native font resources.

use super::*;

#[cfg(target_os = "android")]
fn android_emoji_font(
    db: &Database,
    loaded: &HashMap<fontdb::ID, Option<FontId>>,
) -> Option<(FontId, std::path::PathBuf, u32)> {
    let id = db.query(&Query {
        families: &[Family::Name("Noto Color Emoji")],
        ..Default::default()
    })?;
    let font = loaded.get(&id).copied().flatten()?;
    let face = db.face(id)?;
    let fontdb::Source::File(path) = &face.source else {
        return None;
    };
    Some((font, path.clone(), face.index))
}

impl FontContext {
    /// Keep the fallback order, but use a bold face of each family if
    /// available. The primary face often has no glyphs for CJK scripts.
    /// Resolve once per context, and only for text requesting bold.
    fn bold_fallback_fonts(&self) -> &[FontId] {
        self.bold_fallback.get_or_init(|| {
            let regular = &self.fallback;
            #[cfg(target_os = "ios")]
            let regular = self
                .native_fallback
                .as_ref()
                .map_or(regular, |native| &native.bold_fonts);
            let mut catalog = self.catalog.borrow_mut();
            regular
                .iter()
                .map(|&font| {
                    // Native fallback and emoji faces can have no database entry.
                    let family = catalog.loaded.iter().find_map(|(&id, &loaded)| {
                        if loaded != Some(font) {
                            return None;
                        }
                        Some(catalog.db.face(id)?.families.first()?.0.clone())
                    });
                    let Some(family) = family else { return font };
                    catalog
                        .resolve(
                            &self.context,
                            &FontRequest {
                                family,
                                weight: 700,
                                style: Style::Normal,
                            },
                            false,
                        )
                        .unwrap_or(font)
                })
                .collect()
        })
    }

    pub(super) fn resolve(&self, request: FontRequest) -> StyledFace {
        let id = self
            .bundled
            .as_ref()
            .filter(|_| !request.family.is_empty() || self.fallback.is_empty())
            .and_then(|catalog| {
                catalog
                    .borrow_mut()
                    .resolve(&self.context, &request, self.fallback.is_empty())
            })
            .or_else(|| {
                self.catalog
                    .borrow_mut()
                    .resolve(&self.context, &request, true)
            });
        StyledFace {
            id,
            weight: request.weight,
            style: request.style,
        }
    }

    pub(super) fn apply_paint(
        &self,
        face: Option<StyledFace>,
        font_size: f32,
        mut paint: Paint,
        centered: bool,
        bold_fallback: bool,
    ) -> CellPaint {
        let fallback = if bold_fallback {
            self.bold_fallback_fonts()
        } else {
            &self.fallback
        };
        let primary = face.and_then(|face| face.id);
        let ordered = primary.into_iter().chain(
            fallback
                .iter()
                .copied()
                .filter(|font| Some(*font) != primary),
        );
        let mut fonts = [None; 8];
        for (slot, font) in fonts.iter_mut().zip(ordered) {
            *slot = Some(font);
        }
        if let Some(first) = fonts[0] {
            let paint_fonts = fonts.map(|font| font.unwrap_or(first));
            let count = fonts.iter().take_while(|font| font.is_some()).count();
            paint.set_font(&paint_fonts[..count]);
        }
        if let Some(face) = face {
            paint.set_font_weight(f32::from(face.weight));
            paint.set_font_italic(face.style == Style::Italic);
            if face.style == Style::Oblique {
                paint.set_font_slant(canvas_path::OBLIQUE_DEGREES);
            }
        }
        paint.set_font_size(font_size);
        paint.set_text_baseline(Baseline::Top);
        paint.set_text_align(if centered { Align::Center } else { Align::Left });
        CellPaint { paint, fonts }
    }

    fn with_bundle(&self, sources: &[FallbackFace], fonts: &SceneFonts) -> Self {
        // the painter tries its registered faces after the paint's fallback list.
        // A separate context keeps fonts from a previous scene out of that search.
        let context = TextContext::default();
        let mut loaded = HashMap::new();
        let fallback: Vec<_> = sources
            .iter()
            .filter_map(|source| {
                let font = source.source.load(&context).ok();
                if let Some(id) = source.id {
                    loaded.insert(id, font);
                }
                font
            })
            .collect();
        let system = self.catalog.borrow().db.clone();
        let mut db = Database::new();
        fonts.load(&mut db);
        let families = font_family_names(&system, Some(&db));
        #[cfg(target_os = "android")]
        let emoji_font = android_emoji_font(&system, &loaded);
        let catalog = RefCell::new(FontCatalog::new(
            system,
            loaded,
            fallback.first().copied(),
            sources,
        ));
        let bundled = Some(RefCell::new(FontCatalog::new(
            db,
            HashMap::new(),
            None,
            &[],
        )));
        let result = Self {
            identity: Rc::new(()),
            known_styled_fonts: RefCell::default(),
            families,
            context,
            fallback,
            bold_fallback: OnceCell::new(),
            catalog,
            bundled,
            #[cfg(target_os = "android")]
            emoji_font,
            #[cfg(target_os = "ios")]
            native_fallback: None,
            #[cfg(target_os = "ios")]
            native_emoji: None,
        };
        #[cfg(target_os = "ios")]
        let result = {
            let mut result = result;
            if let Some(native) = &self.native_fallback {
                result.install_native_fallback(
                    native.regular.1.clone(),
                    native.bold.as_ref().map(|(_, font)| font.clone()),
                );
            }
            if let Some((_, emoji)) = &self.native_emoji {
                result.install_native_emoji(emoji.clone());
            }
            result
        };
        result
    }

    #[cfg(target_os = "ios")]
    fn install_native_fallback(&mut self, regular: Rc<NativeFont>, bold: Option<Rc<NativeFont>>) {
        let Ok(regular_id) = self
            .context
            .add_shared_font_with_index(regular.data.clone(), 0)
        else {
            return;
        };
        let position = self.fallback.len().min(1);
        self.fallback.insert(position, regular_id);
        self.fallback.truncate(8);
        let bold = bold.and_then(|font| {
            let id = self
                .context
                .add_shared_font_with_index(font.data.clone(), 0)
                .ok()?;
            Some((id, font))
        });
        let mut bold_fonts = self.fallback.clone();
        if let Some((id, _)) = &bold {
            bold_fonts[position] = *id;
        }
        self.native_fallback = Some(NativeFallback {
            regular: (regular_id, regular),
            bold,
            bold_fonts,
        });
    }

    #[cfg(target_os = "ios")]
    fn install_native_emoji(&mut self, font: Rc<NativeFont>) {
        let Ok(id) = self
            .context
            .add_shared_font_with_index(font.data.clone(), 0)
        else {
            return;
        };
        let position = if self.native_fallback.is_some() { 2 } else { 1 };
        let insert = |fonts: &mut Vec<FontId>| {
            fonts.insert(position.min(fonts.len()), id);
            fonts.truncate(8);
        };
        insert(&mut self.fallback);
        if let Some(native) = &mut self.native_fallback {
            insert(&mut native.bold_fonts);
        }
        let catalog = self.catalog.get_mut();
        for face in catalog
            .db
            .faces()
            .filter(|face| face.post_script_name == "AppleColorEmoji")
        {
            catalog.loaded.insert(face.id, Some(id));
        }
        self.native_emoji = Some((id, font));
    }
}

impl TextSystem {
    /// Use only the fonts embedded in the scene's UI library.
    pub fn bundled_only() -> Self {
        Self::new(
            Database::new(),
            TextContext::default(),
            Vec::new(),
            HashMap::new(),
            Vec::new(),
        )
    }

    pub fn system() -> Result<Self, String> {
        Self::from_system_fonts(&SystemFonts::discover())
    }

    pub(crate) fn from_system_fonts(system: &SystemFonts) -> Result<Self, String> {
        let db = &system.database;
        let mut selected = Vec::new();
        if let Some(id) = db.query(&Query {
            families: &[Family::SansSerif],
            ..Default::default()
        }) {
            selected.push(id);
        }
        for family in [
            "Arial",
            "Segoe UI",
            "PingFang SC",
            "Microsoft YaHei",
            "Noto Sans CJK SC",
            "Noto Sans SC",
            "WenQuanYi Micro Hei",
            "Hiragino Sans",
            "Noto Sans Arabic",
            "Apple Color Emoji",
            "Segoe UI Emoji",
            "Noto Color Emoji",
        ] {
            if let Some(id) = db.query(&Query {
                families: &[Family::Name(family)],
                ..Default::default()
            }) && !selected.contains(&id)
            {
                selected.push(id);
            }
        }
        for face in db.faces() {
            if !selected.contains(&face.id) {
                selected.push(face.id);
            }
        }
        let context = TextContext::default();
        let mut fonts = Vec::new();
        let mut loaded = HashMap::new();
        let mut sources = Vec::new();
        #[cfg(target_os = "ios")]
        let color_emoji = NativeFont::with_post_script_name("AppleColorEmoji");
        // the painter's fallback list holds at most eight font faces.
        for id in selected {
            // Core Text supplies Apple Color Emoji's layout independently of the bitmap strikes.
            #[cfg(target_os = "ios")]
            if color_emoji.is_some()
                && db
                    .face(id)
                    .is_some_and(|face| face.post_script_name == "AppleColorEmoji")
            {
                continue;
            }
            if let Some((source, font)) = system.register_fallback(id, &context, !fonts.is_empty())
            {
                loaded.insert(id, font);
                if let Some(font) = font {
                    sources.push(FallbackFace {
                        id: Some(id),
                        source,
                    });
                    fonts.push(font);
                }
            }
            if fonts.len() == 8 {
                break;
            }
        }
        let system = Self::new(db.as_ref().clone(), context, fonts, loaded, sources);
        #[cfg(target_os = "ios")]
        let system = if let Some(regular) = NativeFont::with_post_script_name("PingFangSC-Regular")
        {
            let mut system = system;
            let bold = NativeFont::with_post_script_name("PingFangSC-Semibold").map(Rc::new);
            if let Some(base) = Rc::get_mut(&mut system.base) {
                base.install_native_fallback(Rc::new(regular), bold);
            }
            system
        } else {
            system
        };
        #[cfg(target_os = "ios")]
        let system = if let Some(emoji) = color_emoji {
            let mut system = system;
            if let Some(base) = Rc::get_mut(&mut system.base) {
                base.install_native_emoji(Rc::new(emoji));
            }
            system
        } else {
            system
        };
        Ok(system)
    }

    pub fn from_fonts(fonts: impl IntoIterator<Item = (Vec<u8>, u32)>) -> Result<Self, String> {
        let context = TextContext::default();
        let mut db = Database::new();
        let mut loaded = HashMap::new();
        let mut fallback = Vec::new();
        let mut sources = Vec::new();
        for (data, index) in fonts.into_iter().take(8) {
            let source = FontSource::new(FontBytes(Arc::new(data)), index);
            let font = source.load(&context)?;
            let ids = db.load_font_source(fontdb::Source::Binary(source.bytes.0.clone()));
            let id = ids
                .into_iter()
                .find(|&id| db.face(id).is_some_and(|face| face.index == index));
            if let Some(id) = id {
                loaded.insert(id, Some(font));
            }
            fallback.push(font);
            sources.push(FallbackFace { id, source });
        }
        if fallback.is_empty() {
            return Err("at least one font is required".into());
        }
        Ok(Self::new(db, context, fallback, loaded, sources))
    }

    pub(super) fn new(
        db: Database,
        context: TextContext,
        fallback: Vec<FontId>,
        loaded: HashMap<fontdb::ID, Option<FontId>>,
        fallback_sources: Vec<FallbackFace>,
    ) -> Self {
        let families = font_family_names(&db, None);
        #[cfg(target_os = "android")]
        let emoji_font = android_emoji_font(&db, &loaded);
        let catalog = RefCell::new(FontCatalog::new(
            db,
            loaded,
            fallback.first().copied(),
            &fallback_sources,
        ));
        let base = Rc::new(FontContext {
            identity: Rc::new(()),
            known_styled_fonts: RefCell::default(),
            families,
            context,
            fallback,
            bold_fallback: OnceCell::new(),
            catalog,
            bundled: None,
            #[cfg(target_os = "android")]
            emoji_font,
            #[cfg(target_os = "ios")]
            native_fallback: None,
            #[cfg(target_os = "ios")]
            native_emoji: None,
        });
        Self::from_font_context(base, fallback_sources)
    }

    #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
    pub(crate) fn canvas_capture_fonts(&self) -> (Rc<()>, impl Fn() -> Self + 'static + use<>) {
        let base = self.base.clone();
        let fallback = self.fallback_sources.clone();
        (base.identity.clone(), move || {
            Self::from_font_context(base.clone(), fallback.clone())
        })
    }

    pub(super) fn from_font_context(
        base: Rc<FontContext>,
        fallback_sources: Vec<FallbackFace>,
    ) -> Self {
        Self {
            base,
            fallback_sources,
            bundled: None,
            active_fonts: None,
            default_family: String::new(),
            default_weight: 400,
            default_italic: false,
            default_size: None,
            font_scale: FontScale::default(),
            system_bold_text: false,
            typography: Rc::new(()),
            intrinsic_measurements: Default::default(),
            edit_layout: RefCell::default(),
            editor_ink: RefCell::default(),
            edit_line: RefCell::default(),
            label_layouts: RefCell::default(),
            label_glyphs: RefCell::default(),
            label_snapshots_enabled: true,
            outline_glyphs: RefCell::default(),
            cell_shapes: RefCell::default(),
            cell_glyphs: RefCell::default(),
            styled_layouts: RefCell::default(),
            retained_styled_text_enabled: false,
            retained_text: RefCell::default(),
            styled_ink: RefCell::default(),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            native_styled_masks_pending: Cell::new(true),
            #[cfg(target_os = "android")]
            android_emoji: None,
            #[cfg(target_os = "ios")]
            color_glyphs: RefCell::default(),
        }
    }

    pub(crate) fn set_font_scale(&mut self, scale: FontScale) -> bool {
        if self.font_scale == scale {
            return false;
        }
        self.font_scale = scale;
        self.invalidate_intrinsic_measurements();
        self.edit_layout.get_mut().take();
        self.editor_ink.get_mut().clear();
        self.edit_line.get_mut().take();
        self.styled_layouts.get_mut().clear();
        true
    }

    pub(crate) fn set_system_bold_text(&mut self, enabled: bool) -> bool {
        if self.system_bold_text == enabled {
            return false;
        }
        self.system_bold_text = enabled;
        self.invalidate_intrinsic_measurements();
        self.edit_layout.get_mut().take();
        self.editor_ink.get_mut().clear();
        self.edit_line.get_mut().take();
        self.styled_layouts.get_mut().clear();
        true
    }

    pub(super) fn effective_weight(&self, weight: u16) -> u16 {
        if self.system_bold_text {
            (weight + 200).min(900)
        } else {
            weight
        }
    }

    pub fn set_window(&mut self, scene: &Node) {
        let fonts = SceneFonts::from_scene(scene);
        let fonts_changed = fonts != self.active_fonts;
        if fonts_changed {
            if let Some(fonts) = &fonts
                && self.bundled.as_ref().is_none_or(|(last, _)| last != fonts)
            {
                self.bundled = Some((
                    fonts.clone(),
                    Rc::new(self.base.with_bundle(&self.fallback_sources, fonts)),
                ));
            }
            self.active_fonts = fonts;
            self.edit_layout.get_mut().take();
            self.editor_ink.get_mut().clear();
            self.edit_line.get_mut().take();
            self.styled_layouts.get_mut().clear();
        }
        let font = scene.font("default-font");
        let family = scene
            .text("default-font-family")
            .or_else(|| font.map(|font| font.family.as_str()))
            .unwrap_or("")
            .trim();
        let weight = weight(
            scene
                .int("default-font-weight")
                .or_else(|| font.map(|font| font.weight)),
            400,
        );
        let italic = scene.boolean("default-font-italic", font.is_some_and(|font| font.italic));
        let size = scene
            .length("default-font-size")
            .or_else(|| font.and_then(xrack_runtime::Font::finite_size))
            .filter(|size| *size > 0.0);
        if fonts_changed
            || self.default_family != family
            || self.default_weight != weight
            || self.default_italic != italic
            || self.default_size != size
        {
            self.invalidate_intrinsic_measurements();
        }
        if self.default_family != family {
            self.default_family = family.to_owned();
        }
        self.default_weight = weight;
        self.default_italic = italic;
        self.default_size = size;
    }

    pub(super) fn invalidate_intrinsic_measurements(&mut self) {
        self.typography = Rc::new(());
        self.intrinsic_measurements = Default::default();
        self.label_layouts.get_mut().clear();
        *self.label_glyphs.get_mut() = Default::default();
        self.label_snapshots_enabled = true;
        self.outline_glyphs.get_mut().pages.clear();
        self.cell_glyphs.get_mut().clear();
    }

    pub(crate) fn outline_glyph(&self, font: FontId, glyph: u16) -> Option<OutlineGlyph> {
        self.outline_glyphs.borrow_mut().get(font, glyph, || {
            let context = self.font_context();
            context
                .bundled
                .as_ref()
                .and_then(|catalog| catalog.borrow().outline_glyph(font, glyph))
                .or_else(|| context.catalog.borrow().outline_glyph(font, glyph))
        })
    }

    pub(super) fn font_context(&self) -> &Rc<FontContext> {
        match (&self.bundled, &self.active_fonts) {
            (Some((_, context)), Some(_)) => context,
            _ => &self.base,
        }
    }
}
