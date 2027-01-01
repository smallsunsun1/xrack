//! Shape text, lay out visual lines, and supply metrics to the layout engine.

use super::*;

impl TextSystem {
    pub(crate) fn shape_display_text(
        &self,
        text: &str,
        paint: &Paint,
        transform: xrack_runtime::TextTransform,
    ) -> VisualTextLine {
        if transform == xrack_runtime::TextTransform::None {
            return self.shape_visual_line(text, paint, false);
        }
        let (display, offsets) = transform.shape_text(text);
        let metrics = self
            .context()
            .measure_text(0., 0., &display, paint)
            .unwrap_or_default();
        VisualTextLine::new(
            text,
            metrics.glyphs.into_iter().map(|g| {
                (
                    offsets.get(g.byte_index).copied().unwrap_or(g.byte_index),
                    g.advance_x,
                )
            }),
        )
    }

    pub(crate) fn shape_visual_line(
        &self,
        text: &str,
        paint: &Paint,
        defer_geometry: bool,
    ) -> VisualTextLine {
        let advances = self
            .context()
            .measure_text(0.0, 0.0, text, paint)
            .unwrap_or_default()
            .glyphs
            .into_iter()
            .map(|glyph| (glyph.byte_index, glyph.advance_x));
        if defer_geometry {
            VisualTextLine::deferred(text, advances)
        } else {
            VisualTextLine::new(text, advances)
        }
    }

    pub fn single_line_layout(&self, node: &Node, text: &str) -> Rc<VisualTextLine> {
        self.single_line_layout_at_size(node, text, self.font_size(node))
    }

    #[doc(hidden)]
    pub fn single_line_layout_at_size(
        &self,
        node: &Node,
        text: &str,
        size: f32,
    ) -> Rc<VisualTextLine> {
        let face = self.face(Some(node), TextStyle::default());
        if let Some(last) = &*self.edit_line.borrow()
            && last.size == size
            && last.face == face
            && last.text == text
        {
            return last.geometry.clone();
        }
        let paint = self.paint_face(face, size, Color::white(), false);
        let geometry = Rc::new(self.shape_visual_line(text, &paint, false));
        self.edit_line.replace(Some(EditLine {
            text: text.into(),
            size,
            face,
            geometry: geometry.clone(),
        }));
        geometry
    }

    pub fn text_area_layout(&self, node: &Node, bounds: Rect, text: &str) -> TextAreaLayout {
        self.text_area_layout_in_direction(node, bounds, text, node.layout_direction())
    }

    #[doc(hidden)]
    pub fn text_area_layout_in_direction(
        &self,
        node: &Node,
        bounds: Rect,
        text: &str,
        direction: Option<LayoutDirection>,
    ) -> TextAreaLayout {
        self.text_area_layout_with_styles(
            node,
            bounds,
            text,
            direction,
            editor::content(node, text),
        )
    }

    pub(crate) fn text_area_layout_with_styles(
        &self,
        node: &Node,
        bounds: Rect,
        text: &str,
        direction: Option<LayoutDirection>,
        styles: Option<&xrack_runtime::StyledText>,
    ) -> TextAreaLayout {
        debug_assert!(styles.is_none_or(|s| s.text() == text));
        let alignment = TextAlignment::editor(node, direction);
        let area = text_editor_viewport(node, bounds);
        let size = self.font_size(node);
        let face = self.face(Some(node), TextStyle::default());
        let wrap = node.text_wrap();
        let family = self.font_attributes(Some(node)).0;
        if let Some(last) = &*self.edit_layout.borrow()
            && last.family == family
            && last.layout.area.width == area.width
            && last.size == size
            && last.face == face
            && last.wrap == wrap
            && last.alignment == alignment
            && last.content.matches(text, styles)
        {
            return last.layout.clone().with_viewport(area);
        }
        let paint = self.paint_face(face, size, Color::white(), false);
        let mut shapes = self
            .edit_layout
            .borrow_mut()
            .take()
            .filter(|last| {
                styles.is_some() && last.family == family && last.face == face && last.size == size
            })
            .map(|last| last.shapes)
            .unwrap_or_else(xrack_layout::EditorShapeCache::word_shaped);
        let layout = if let Some(styles) = styles {
            let projected = self.styled_projection(node, styles);
            let styles = &projected;
            let lists = xrack_layout::ListLayout::measure(styles, size, |text| {
                self.advance_node(node, text)
            });
            let styled = editor::StyledEditor::new(self, node, styles);
            shapes.layout_aligned(
                styles,
                area,
                size * 1.4,
                wrap,
                &lists,
                alignment,
                |range| styled.advance(range),
                |range| styled.shape(range),
                {
                    // Font ascents are properties of a style in this node.
                    // Resolving the same face for every repeated run can
                    // otherwise dominate a one-character edit in a large file.
                    let mut metrics = std::collections::HashMap::<TextStyle, _>::new();
                    move |style| {
                        if let Some(value) = metrics.get(style) {
                            return *value;
                        }
                        let value = self.inline_line(node, style);
                        if metrics.len() < 64 {
                            metrics.insert(style.clone(), value);
                        }
                        value
                    }
                },
            )
        } else {
            TextAreaLayout::shaped(
                text,
                area,
                size * 1.4,
                wrap,
                |text| self.advance_painted(text, &paint),
                |text| {
                    self.context()
                        .break_text(area.width + 0.01, text, &paint)
                        .unwrap_or(text.len())
                },
                |text| self.shape_visual_line(text, &paint, false),
            )
            .aligned_paragraphs(text, None, alignment, |text| {
                self.advance_painted(text, &paint)
            })
        };
        self.edit_layout.replace(Some(EditLayout {
            shapes,
            family: family.to_owned(),
            content: styles.map_or_else(
                || EditorContent::Plain(text.to_owned()),
                |v| EditorContent::Styled(v.clone()),
            ),
            size,
            face,
            wrap,
            alignment,
            layout: layout.clone(),
        }));
        layout
    }

    pub(crate) fn lines(&self, text: &str, paint: &Paint, width: f32) -> Vec<Range<usize>> {
        if text.is_empty() || width <= 0.0 {
            return vec![];
        }
        // the painter wraps on equality. Allow rounding when layout reapplies measured widths.
        self.context()
            .break_text_vec(width + 0.001, text, paint)
            .unwrap_or_else(|_| std::iter::once(0..text.len()).collect())
    }

    pub(crate) fn prepared_label(
        &self,
        node: &Node,
        available: Size,
        direction: Option<LayoutDirection>,
    ) -> Rc<PreparedLabel> {
        if let Some(label) = self.cached_prepared_label(node, available, direction) {
            return label;
        }
        let font = self.label_font(self.font_attributes(Some(node)), self.font_size(node));
        self.prepared_label_with_font(node, available, direction, font)
    }

    fn measure_painted(&self, text: &str, paint: &Paint, font_size: f32, max_width: f32) -> Size {
        if max_width <= 0.0 {
            return Size::default();
        }
        let lines = self.lines(text, paint, max_width);
        let width = lines
            .iter()
            .filter_map(|range| {
                self.context()
                    .measure_text(0.0, 0.0, &text[range.clone()], paint)
                    .ok()
            })
            .map(|m| m.width())
            .fold(0.0, f32::max);
        Size::new(
            width.min(max_width),
            lines.len().max(1) as f32 * font_size * 1.4,
        )
    }
}

impl TextMeasurer for TextSystem {
    fn shape_observed_span(
        &mut self,
        node: &Node,
        value: &str,
        style: xrack_runtime::TextStyle,
    ) -> VisualTextLine {
        self.shape_visual_line(
            value,
            &self.paint_styled(node, Color::white(), style),
            false,
        )
    }
    fn observed_label(
        &mut self,
        node: &Node,
        available: Size,
        direction: Option<LayoutDirection>,
    ) -> xrack_runtime::TextViewMetrics {
        self.prepared_label(node, available, direction).metrics
    }

    fn measure_editor(
        &mut self,
        node: &Node,
        request: xrack_layout::EditorMeasure<'_>,
    ) -> TextAreaLayout {
        if xrack_runtime::is_multiline_text_input(node.kind) {
            return self.text_area_layout_with_styles(
                node,
                request.bounds,
                request.value,
                request.direction,
                request.styles,
            );
        }
        let size = self.entry_font_size(node, request.bounds);
        let line = self.single_line_layout_at_size(node, request.value, size);
        let area = xrack_layout::text_editor_viewport(node, request.bounds);
        let (x, _) = xrack_layout::entry_origin(
            node,
            area,
            &line,
            request.caret,
            false,
            request.direction,
            request.drag_scroll,
        );
        let x = request
            .completion
            .and_then(|hint| self.inline_completion_positions(node, area, &line, x, hint))
            .map_or(x, |(draft, _)| draft);
        TextAreaLayout::single_line(
            (*line).clone(),
            request.value.len(),
            xrack_layout::text_editor_line_bounds(area, size * 1.4),
            x,
        )
    }
    fn begin_window(&mut self, scene: &Node) {
        self.set_window(scene);
    }

    fn typography_revision(&self) -> Option<Rc<()>> {
        Some(self.typography.clone())
    }

    fn intrinsic_measurements(&mut self) -> Option<&mut xrack_layout::IntrinsicMeasurements> {
        Some(&mut self.intrinsic_measurements)
    }

    fn frame_intrinsic_measurements(&mut self) -> Option<&mut xrack_layout::IntrinsicMeasurements> {
        let fonts = self.registered_font_counts();
        self.intrinsic_measurements.set_frame_fonts(fonts);
        Some(&mut self.intrinsic_measurements)
    }

    fn font_families(&self) -> &[String] {
        &self.font_context().families
    }

    fn default_font_size(&self) -> Option<f32> {
        self.default_size
    }

    fn text_scale(&self) -> f32 {
        self.font_scale.body_ratio()
    }

    fn font_scale(&self) -> FontScale {
        self.font_scale.clone()
    }

    fn layout_styled_text(&mut self, node: &Node, available: Size) -> Option<StyledTextLayout> {
        self.shared_styled_text_layout(node, available)
            .map(|plan| (*plan).clone())
    }

    fn shared_styled_text_layout(
        &mut self,
        node: &Node,
        available: Size,
    ) -> Option<Rc<StyledTextLayout>> {
        self.styled_text_plan(node, available)
    }

    fn can_defer_styled_text(&self, node: &Node) -> bool {
        if self.retained_styled_text_available() {
            return false;
        }
        let Some(document) = node.styled_text("text") else {
            return false;
        };
        if document.has_typography() || LabelStyle::for_node(node, None).is_justified() {
            return false;
        }
        let attributes = self.font_attributes(Some(node));
        let fonts = self.font_context();
        let base = fonts.catalog.borrow();
        let bundled = fonts.bundled.as_ref().map(|catalog| catalog.borrow());
        let (family, weight, italic) = attributes;
        let catalog_generations = [
            base.match_generation,
            bundled
                .as_ref()
                .map_or(0, |catalog| catalog.match_generation),
        ];
        // Adjacent clipped rows often use the same fonts. Preserve successful
        // checks while the catalogs still retain their matching decisions.
        let mut known = fonts.known_styled_fonts.borrow_mut();
        if known.family != family
            || known.weight != weight
            || known.italic != italic
            || known.system_bold != self.system_bold_text
            || known.catalog_generations != catalog_generations
        {
            family.clone_into(&mut known.family);
            known.weight = weight;
            known.italic = italic;
            known.system_bold = self.system_bold_text;
            known.catalog_generations = catalog_generations;
            known.styles = 0;
        }
        for style in std::iter::once(TextStyle::default())
            .chain(document.runs().iter().map(|run| run.style.clone()))
        {
            let bit = 1 << crate::styled_text::shaping_style_index(&style);
            if known.styles & bit != 0 {
                continue;
            }
            if let Some(request) = self.font_request(attributes, style) {
                if let Some(bundled) = &bundled
                    && (!request.family.is_empty() || fonts.fallback.is_empty())
                {
                    match bundled.cached_match(&request, fonts.fallback.is_empty()) {
                        Some(Some(_)) => {
                            known.styles |= bit;
                            continue;
                        }
                        Some(None) => {}
                        None => return false,
                    }
                }
                if base.cached_match(&request, true).is_none() {
                    return false;
                }
            }
            known.styles |= bit;
        }
        true
    }

    fn measure_label(&mut self, node: &Node, max_width: f32) -> Size {
        let available = Size::new(max_width, f32::INFINITY);
        if self.retained_styled_text_available()
            && let Some(size) = self
                .retained_text
                .borrow_mut()
                .get_or_insert_with(Default::default)
                .measure(self, node, max_width)
        {
            return size;
        }
        self.styled_layouts
            .borrow_mut()
            .get(self, node, available, false)
            .map_or_else(
                || {
                    self.prepared_label(node, available, node.layout_direction())
                        .size
                },
                |plan| plan.size,
            )
    }

    fn font_size(&self, node: &Node) -> f32 {
        let size = node
            .font_size()
            .or(self.default_size)
            .unwrap_or(xrack_layout::DEFAULT_FONT_SIZE);
        self.font_scale.layout_size(size)
    }

    fn font_ascent(&mut self, node: &Node, size: f32) -> f32 {
        let paint = self.paint_node_at_size(node, size, Color::white(), false);
        self.context()
            .measure_font(&paint)
            .map_or(size * 0.8, |metrics| metrics.ascender())
    }

    fn measure_node(&mut self, node: &Node, text: &str, max_width: f32) -> Size {
        let size = self.font_size(node);
        self.measure_node_at_size(node, text, size, max_width)
    }

    fn measure_node_at_size(&mut self, node: &Node, text: &str, size: f32, max_width: f32) -> Size {
        let paint = self.paint_node_at_size(node, size, Color::white(), false);
        self.measure_painted(text, &paint, size, max_width)
    }

    fn measure(&mut self, text: &str, size: f32, max_width: f32) -> Size {
        self.measure_painted(
            text,
            &self.paint(size, Color::white(), false),
            size,
            max_width,
        )
    }
}
