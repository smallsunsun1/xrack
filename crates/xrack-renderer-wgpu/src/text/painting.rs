//! Measure editor cells and paint text, styled runs, and selected ranges.

use super::*;

pub(crate) fn fill_selected_text(
    canvas: &mut Canvas<WGPURenderer>,
    text_system: &TextSystem,
    clip: Rect,
    origin: Point,
    text: &str,
    paint: &Paint,
    spans: &[Range<f32>],
    selected_color: Option<Color>,
) -> Result<(), ErrorKind> {
    fill_with_selection(
        canvas,
        clip,
        origin.x,
        paint,
        spans,
        selected_color,
        |canvas, paint| text_system.fill_editor_run(canvas, origin.x, origin.y, text, paint),
    )
}

/// Keep the alphabetic baseline, advance widths and selection clips fixed.
/// The transform applies to the ink, never to the layout or hit regions.
pub(crate) fn with_text_slant(
    canvas: &mut Canvas<WGPURenderer>,
    baseline: f32,
    angle: f32,
    draw: impl FnOnce(&mut Canvas<WGPURenderer>) -> Result<(), ErrorKind>,
) -> Result<(), ErrorKind> {
    if angle == 0. {
        return draw(canvas);
    }
    canvas.save();
    canvas.translate(0., baseline);
    canvas.skew_x(angle);
    canvas.translate(0., -baseline);
    let result = draw(canvas);
    canvas.restore();
    result
}

pub(crate) fn fill_with_selection(
    canvas: &mut Canvas<WGPURenderer>,
    clip: Rect,
    origin_x: f32,
    paint: &Paint,
    spans: &[Range<f32>],
    selected_color: Option<Color>,
    mut draw: impl FnMut(&mut Canvas<WGPURenderer>, &Paint) -> Result<(), ErrorKind>,
) -> Result<(), ErrorKind> {
    let Some(selected_color) = selected_color.filter(|_| !spans.is_empty()) else {
        return draw(canvas, paint);
    };

    // Draw the complete shaped line through disjoint clips. Splitting the
    // string here would reshape ligatures and could reorder bidi fragments.
    let mut normal = Path::new();
    let mut selected = Path::new();
    let right = clip.x + clip.width;
    let mut left = clip.x;
    for span in spans {
        let start = (origin_x + span.start).max(left);
        let end = (origin_x + span.end).min(right);
        if end <= start {
            continue;
        }
        if start > left {
            normal.rect(left, clip.y, start - left, clip.height);
        }
        selected.rect(start, clip.y, end - start, clip.height);
        left = end;
    }
    if selected.is_empty() {
        return draw(canvas, paint);
    }
    if left < right {
        normal.rect(left, clip.y, right - left, clip.height);
    }
    let mut fill = |path: &Path, paint: &Paint| {
        canvas.save();
        canvas.clip_path(path, FillRule::NonZero);
        let result = draw(canvas, paint);
        canvas.restore();
        result
    };
    if !normal.is_empty() {
        fill(&normal, paint)?;
    }
    if selected_color.a > 0.0 {
        fill(&selected, &paint.clone().with_color(selected_color))?;
    }
    Ok(())
}

impl TextSystem {
    /// Use the same face list as ordinary label paint, including fallback.
    pub(crate) fn edited_line(
        &self,
        node: &Node,
        width: f32,
        dpi: f32,
    ) -> Option<(Paint, crate::cell_glyphs::Run)> {
        if cfg!(any(target_os = "android", target_os = "ios"))
            || node.kind != xrack_runtime::ItemKind::Text
            || xrack_layout::uses_label_layout(node)
        {
            return None;
        }
        let text = node.text(xrack_runtime::PropertyId::TEXT)?;
        let size = self.font_size(node);
        let CellPaint { paint, fonts } = self.cell_paint(node, size, Color::white());
        let run = self.cell_shapes.borrow_mut().plain_line(
            self,
            text,
            size,
            crate::cell_glyphs::measurement_scale(dpi),
            width,
            &fonts,
        )?;
        Some((paint, run))
    }

    pub(crate) fn shape_cell(
        &self,
        text: &str,
        size: f32,
        fonts: &CellFonts,
    ) -> Option<crate::cell_glyphs::Run> {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            return None;
        }
        self.cell_shapes.borrow_mut().shape(self, text, size, fonts)
    }

    pub(crate) fn ascii_metrics_for_word<'a>(
        &self,
        font: LabelFont,
        text: &str,
        size: f32,
        cached: &'a OnceCell<Option<AsciiMetrics>>,
    ) -> Option<&'a AsciiMetrics> {
        if text.is_empty() || text.len() > LabelAdvances::MAX_TOKEN_BYTES || !text.is_ascii() {
            return None;
        }
        cached
            .get_or_init(|| {
                self.cell_shapes
                    .borrow_mut()
                    .ascii_metrics(self, size, font.face?.id?)
            })
            .as_ref()
    }

    pub(crate) fn with_primary_label_word<T>(
        &self,
        font: LabelFont,
        text: &str,
        size: f32,
        visit: impl FnOnce(&[crate::cell_glyphs::Glyph], f32) -> T,
    ) -> Option<T> {
        if cfg!(any(target_os = "android", target_os = "ios"))
            || text.is_empty()
            || text.len() > LabelAdvances::MAX_TOKEN_BYTES
            || !text.bytes().all(|byte| byte.is_ascii_alphanumeric())
        {
            return None;
        }
        // These tokens are single LTR shaping runs. The paint puts this
        // face first, and the word cache declines missing or variable glyphs.
        let primary = font.face.and_then(|face| face.id)?;
        let mut shapes = self.cell_shapes.borrow_mut();
        let word = shapes.label_word(self, text, primary)?;
        Some(visit(&word.glyphs, size / word.units_per_em))
    }

    pub(crate) fn measure_cell(
        &self,
        text: &str,
        paint: &Paint,
        fonts: Option<&CellFonts>,
    ) -> Option<crate::cell_glyphs::Measurement> {
        use crate::cell_glyphs::Measurement;
        if let Some(fonts) = fonts
            && let Some(run) = self.shape_cell(text, paint.font_size(), fonts)
        {
            return Some(Measurement::Portable(run));
        }
        self.context()
            .measure_text(0.0, 0.0, text, paint)
            .ok()
            .map(Measurement::Legacy)
    }

    pub(crate) fn context(&self) -> &TextContext {
        &self.font_context().context
    }

    /// Resolve a clipped text item when a scroll command targets its content.
    #[doc(hidden)]
    pub fn measure_styled_text(
        &self,
        node: &Node,
        item: &LayoutNode,
    ) -> Option<Rc<StyledTextLayout>> {
        item.measure_styled_text(node, |available| self.styled_text_plan(node, available))
    }

    pub(super) fn styled_text_plan(
        &self,
        node: &Node,
        available: Size,
    ) -> Option<Rc<StyledTextLayout>> {
        if self.retained_styled_text_available()
            && let Some(plan) = self
                .retained_text
                .borrow_mut()
                .get_or_insert_with(Default::default)
                .layout(self, node, available)
        {
            return Some(plan);
        }
        self.styled_layouts
            .borrow_mut()
            .get(self, node, available, true)
    }

    pub(crate) fn set_styled_text_incremental_enabled(&mut self, enabled: bool) {
        self.styled_layouts
            .get_mut()
            .set_incremental_enabled(enabled);
        self.styled_ink.get_mut().set_incremental_enabled(enabled);
    }

    pub(crate) fn styled_text_reused_fragments(&self) -> u64 {
        self.styled_layouts.borrow().reused_fragments
    }

    pub(crate) fn reused_styled_prefix(
        &self,
        plan: &Rc<StyledTextLayout>,
        document: crate::styled_text::DocumentIdentity,
    ) -> Option<crate::styled_text::ReusedPrefix> {
        self.styled_layouts.borrow().reused_prefix(plan, document)
    }

    pub(crate) fn cached_styled_ink(
        &self,
        node: &Node,
    ) -> Option<crate::styled_text::CachedStyledInk<'_>> {
        crate::styled_text::LayoutCache::cached_ink(self.styled_layouts.borrow(), self, node)
    }

    pub(crate) fn registered_font_counts(&self) -> [usize; 2] {
        let fonts = self.font_context();
        [
            fonts.catalog.borrow().loaded.len(),
            fonts
                .bundled
                .as_ref()
                .map_or(0, |catalog| catalog.borrow().loaded.len()),
        ]
    }

    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn set_android_glyph_rasterizer(
        &mut self,
        rasterize: impl Fn(&std::path::Path, u32, u16, u16) -> Option<AndroidGlyphBitmap> + 'static,
    ) {
        self.android_emoji = Some(RefCell::new(Emoji::new(Box::new(rasterize))));
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(crate) fn begin_color_glyph_frame(&mut self, canvas_changed: bool) {
        #[cfg(target_os = "android")]
        if let Some(emoji) = &mut self.android_emoji {
            emoji.get_mut().begin_frame(canvas_changed);
        }
        #[cfg(target_os = "ios")]
        self.color_glyphs.get_mut().begin_frame(canvas_changed);
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(crate) fn end_color_glyph_frame(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        #[cfg(target_os = "android")]
        if let Some(emoji) = &mut self.android_emoji {
            emoji.get_mut().end_frame(canvas);
        }
        #[cfg(target_os = "ios")]
        self.color_glyphs.get_mut().end_frame(canvas);
    }

    #[cfg(target_os = "android")]
    pub(crate) fn needs_native_glyph_paint(&self, id: FontId) -> bool {
        self.font_context()
            .emoji_font
            .as_ref()
            .is_some_and(|font| font.0 == id)
    }

    #[cfg(target_os = "ios")]
    pub(crate) fn needs_native_glyph_paint(&self, id: FontId) -> bool {
        let context = self.font_context();
        context
            .native_emoji
            .as_ref()
            .is_some_and(|font| font.0 == id)
            || context.native_fallback.as_ref().is_some_and(|fallback| {
                fallback.regular.0 == id || fallback.bold.as_ref().is_some_and(|font| font.0 == id)
            })
    }

    pub(super) fn fill_editor_run(
        &self,
        canvas: &mut Canvas<WGPURenderer>,
        x: f32,
        y: f32,
        text: &str,
        paint: &Paint,
    ) -> Result<(), ErrorKind> {
        let draw = |canvas: &mut Canvas<WGPURenderer>| {
            self.fill_text(canvas, x, y, text, paint).map(|_| ())
        };
        if paint.font_italic() != Some(true) || text.is_empty() {
            return draw(canvas);
        }
        // Font fallback may use a different family for part of this run.
        // Never slant an already-italic face or a variable ital/slnt axis.
        let fonts = self.font_context();
        let metrics = self.context().measure_text(0., y, text, paint)?;
        let mut previous = None;
        for glyph in &metrics.glyphs {
            let font = glyph.font_id;
            if previous == Some(font) {
                continue;
            }
            if !fonts.needs_synthetic_slant(font, Style::Italic) {
                return draw(canvas);
            }
            previous = Some(font);
        }
        with_text_slant(
            canvas,
            metrics.baseline(),
            canvas_path::OBLIQUE_DEGREES.to_radians(),
            draw,
        )
    }

    pub(crate) fn fill_text(
        &self,
        canvas: &mut Canvas<WGPURenderer>,
        x: f32,
        y: f32,
        text: &str,
        paint: &Paint,
    ) -> Result<TextMetrics, ErrorKind> {
        let metrics = canvas.fill_text(x, y, text, paint)?;
        #[cfg(target_os = "android")]
        if let Some((emoji, font)) = self
            .android_emoji
            .as_ref()
            .zip(self.font_context().emoji_font.as_ref())
        {
            emoji.borrow_mut().draw(canvas, &metrics, paint, font);
        }
        #[cfg(target_os = "ios")]
        if let Some((id, font)) = &self.font_context().native_emoji {
            self.color_glyphs
                .borrow_mut()
                .draw(canvas, &metrics, paint, *id, |glyph, size| {
                    font.rasterize_color_glyph(glyph, size)
                });
        }
        #[cfg(target_os = "ios")]
        if let Some(native) = &self.font_context().native_fallback {
            for (font_id, font) in std::iter::once(&native.regular).chain(native.bold.as_ref()) {
                for glyph in metrics
                    .glyphs
                    .iter()
                    .filter(|glyph| glyph.font_id == *font_id)
                {
                    font.draw(
                        canvas,
                        glyph.glyph_id,
                        Point {
                            x: glyph.x,
                            y: glyph.y,
                        },
                        paint,
                    );
                }
            }
        }
        Ok(metrics)
    }

    pub(crate) fn context_key(&self) -> &Rc<()> {
        &self.font_context().identity
    }

    pub(crate) fn default_style(&self) -> (&str, u16, bool, Option<f32>) {
        (
            &self.default_family,
            self.effective_weight(self.default_weight),
            self.default_italic,
            Some(self.font_scale.scale(f64::from(
                self.default_size.unwrap_or(xrack_layout::DEFAULT_FONT_SIZE),
            )) as f32),
        )
    }

    pub(crate) fn canvas_text_settings(&self) -> (FontScale, bool) {
        (self.font_scale.clone(), self.system_bold_text)
    }

    pub(crate) fn canvas_fonts(&self) -> CanvasFonts {
        CanvasFonts {
            bundled: self.active_fonts.clone(),
            family: self.default_family.clone(),
            weight: self.default_weight,
            italic: self.default_italic,
            size: self.default_size,
            scale: self.font_scale.clone(),
            bold: self.system_bold_text,
        }
    }

    pub(crate) fn swap_canvas_replay(&mut self, replay: &mut Self) {
        // Platform glyph textures belong to the live painter and its image store.
        #[cfg(target_os = "android")]
        std::mem::swap(&mut self.android_emoji, &mut replay.android_emoji);
        #[cfg(target_os = "ios")]
        std::mem::swap(&mut self.color_glyphs, &mut replay.color_glyphs);
        std::mem::swap(self, replay);
    }

    pub(crate) fn canvas_typography(&self) -> Rc<()> {
        self.typography.clone()
    }

    pub(crate) fn font_attributes<'a>(&'a self, node: Option<&'a Node>) -> (&'a str, u16, bool) {
        let font = node.and_then(|node| node.font(xrack_runtime::scene_key!("font")));
        let family = node
            .and_then(|node| node.text("font-family"))
            .or_else(|| font.map(|font| font.family.as_str()))
            .map(str::trim)
            .filter(|family| !family.is_empty())
            .unwrap_or(&self.default_family);
        let weight = weight(
            node.and_then(|node| node.int("font-weight"))
                .or_else(|| font.map(|font| font.weight)),
            self.default_weight,
        );
        let italic = node.map_or(self.default_italic, |node| {
            node.boolean(
                "font-italic",
                font.map_or(self.default_italic, |font| font.italic),
            )
        });
        (family, weight, italic)
    }

    pub(crate) fn set_retained_styled_text_enabled(&mut self, enabled: bool) -> bool {
        if self.retained_styled_text_enabled == enabled {
            return false;
        }
        self.retained_styled_text_enabled = enabled;
        self.invalidate_intrinsic_measurements();
        self.styled_layouts.get_mut().clear();
        true
    }

    pub(super) fn retained_styled_text_available(&self) -> bool {
        self.retained_styled_text_enabled
            && !cfg!(any(
                target_os = "ios",
                target_os = "android",
                target_arch = "wasm32"
            ))
            && self.active_fonts.is_none()
            && !self.base.fallback.is_empty()
    }

    pub(crate) fn retained_text_font<'a>(&'a self, node: &'a Node) -> (&'a str, u16, bool) {
        let (family, weight, italic) = self.font_attributes(Some(node));
        (family, self.effective_weight(weight), italic)
    }

    pub(crate) fn retained_glyph_font(
        &self,
        font: &xrack_layout::StyledGlyphFont,
    ) -> Result<FontId, ErrorKind> {
        self.retained_text
            .borrow_mut()
            .get_or_insert_with(Default::default)
            .register_font(self, font)
    }

    pub(super) fn face(&self, node: Option<&Node>, style: TextStyle) -> Option<StyledFace> {
        self.resolve_face(self.font_attributes(node), style)
    }

    pub(super) fn font_request(
        &self,
        (family, weight, italic): (&str, u16, bool),
        style: TextStyle,
    ) -> Option<FontRequest> {
        let family = if style.monospace {
            "monospace"
        } else {
            style
                .font_family
                .as_ref()
                .map_or(family, |family| family.as_str())
        };
        let weight = self.effective_weight(style.effective_weight(weight));
        let italic = italic || style.italic;
        if family.is_empty() && weight == 400 && !italic && !self.font_context().fallback.is_empty()
        {
            return None;
        }
        Some(FontRequest {
            family: family.into(),
            weight,
            style: if italic { Style::Italic } else { Style::Normal },
        })
    }

    pub(super) fn resolve_face(
        &self,
        attributes: (&str, u16, bool),
        style: TextStyle,
    ) -> Option<StyledFace> {
        let request = self.font_request(attributes, style)?;
        Some(self.font_context().resolve(request))
    }

    pub(crate) fn paint_monospace(&self, size: f32, color: Color) -> Paint {
        self.paint_face(
            self.face(
                None,
                TextStyle {
                    monospace: true,
                    ..Default::default()
                },
            ),
            size,
            color,
            false,
        )
    }

    pub fn paint(&self, font_size: f32, color: Color, centered: bool) -> Paint {
        self.paint_face(
            self.face(None, TextStyle::default()),
            font_size,
            color,
            centered,
        )
    }

    pub(crate) fn paint_node(&self, node: &Node, color: Color, centered: bool) -> Paint {
        self.paint_node_at_size(node, self.font_size(node), color, centered)
    }

    pub(crate) fn paint_node_at_size(
        &self,
        node: &Node,
        size: f32,
        color: Color,
        centered: bool,
    ) -> Paint {
        self.paint_face(
            self.face(Some(node), TextStyle::default()),
            size,
            color,
            centered,
        )
    }

    pub(crate) fn cell_paint(&self, node: &Node, size: f32, color: Color) -> CellPaint {
        self.paint_with_fonts(
            self.face(Some(node), TextStyle::default()),
            size,
            color,
            false,
        )
    }

    pub(crate) fn paint_styled(&self, node: &Node, tint: Color, style: TextStyle) -> Paint {
        self.styled_paint_with_fonts(node, tint, style).paint
    }

    #[doc(hidden)]
    pub fn inline_font(&self, node: &Node, style: &TextStyle) -> xrack_layout::InlineFontMetrics {
        xrack_layout::InlineFontMetrics::resolve(style, self.font_size(node), &self.font_scale)
    }

    #[doc(hidden)]
    pub fn styled_projection(
        &self,
        node: &Node,
        document: &xrack_runtime::StyledText,
    ) -> xrack_runtime::StyledText {
        document.resolve_headings(
            node.font_size()
                .or(self.default_size)
                .unwrap_or(xrack_layout::DEFAULT_FONT_SIZE),
        )
    }

    pub(crate) fn inline_line(
        &self,
        node: &Node,
        style: &TextStyle,
    ) -> xrack_layout::InlineLineMetrics {
        let font = self.inline_font(node, style);
        let paint = self.paint_styled(node, Color::white(), style.clone());
        self.context().measure_font(&paint).map_or_else(
            |_| font.estimated_line(),
            |metrics| font.line(metrics.ascender(), metrics.descender()),
        )
    }

    pub(crate) fn styled_paint_with_fonts(
        &self,
        node: &Node,
        tint: Color,
        style: TextStyle,
    ) -> CellPaint {
        let CellPaint { mut paint, fonts } = self.font_context().apply_paint(
            self.face(Some(node), style.clone()),
            self.inline_font(node, &style).size,
            Paint::color(tint),
            false,
            self.system_bold_text || style.bold,
        );
        paint.set_text_baseline(Baseline::Alphabetic);
        if let Some(features) = style.shaping_features() {
            paint.set_font_features(features.settings());
        }
        if let Some(axes) = &style.font_variations {
            for (tag, value) in axes.settings() {
                paint.set_font_variation(&tag, value as f32);
            }
        }
        if let Some(gap) = style.word_spacing {
            paint.set_word_spacing(gap.pixels());
        }
        if let Some(gap) = style.letter_spacing {
            paint.set_letter_spacing(gap.pixels());
        }
        paint.set_text_decoration(TextDecoration {
            underline: style.underline,
            strikethrough: style.strikethrough,
            overline: style.overline,
        });
        CellPaint { paint, fonts }
    }

    pub(crate) fn measure_styled_ltr(
        &self,
        text: &str,
        paint: &CellPaint,
    ) -> Option<(f32, Option<[f32; 2]>)> {
        if cfg!(any(target_os = "ios", target_os = "android"))
            || paint.paint.letter_spacing() != 0.0
            || paint.paint.word_spacing() != 0.
            || paint.paint.has_font_features()
        {
            return None;
        }
        self.cell_shapes.borrow_mut().ltr_width_and_ink(
            self,
            text,
            &paint.fonts,
            paint.paint.font_size(),
        )
    }

    pub(super) fn paint_face(
        &self,
        face: Option<StyledFace>,
        font_size: f32,
        color: Color,
        centered: bool,
    ) -> Paint {
        self.paint_with_fonts(face, font_size, color, centered)
            .paint
    }

    pub(super) fn paint_with_fonts(
        &self,
        face: Option<StyledFace>,
        font_size: f32,
        color: Color,
        centered: bool,
    ) -> CellPaint {
        self.apply_font_paint(face, font_size, Paint::color(color), centered)
    }

    fn apply_font_paint(
        &self,
        face: Option<StyledFace>,
        font_size: f32,
        paint: Paint,
        centered: bool,
    ) -> CellPaint {
        self.font_context()
            .apply_paint(face, font_size, paint, centered, self.system_bold_text)
    }

    pub fn shape(&self, text: &str, size: f32) -> Result<TextMetrics, String> {
        self.context()
            .measure_text(0.0, 0.0, text, &self.paint(size, Color::white(), false))
            .map_err(|e| e.to_string())
    }

    pub fn advance(&self, text: &str, size: f32) -> f32 {
        self.advance_painted(text, &self.paint(size, Color::white(), false))
    }

    pub fn advance_node(&self, node: &Node, text: &str) -> f32 {
        self.advance_painted(text, &self.paint_node(node, Color::white(), false))
    }

    pub(crate) fn advance_painted(&self, text: &str, paint: &Paint) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        {
            self.context()
                .measure_text(0.0, 0.0, text, paint)
                .map_or(0.0, |metrics| metrics.width())
        }
    }
}
