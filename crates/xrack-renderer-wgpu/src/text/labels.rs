//! Reuse, fit, and account for label plans and snapshot entries.

use super::*;

impl PreparedLabel {
    const MAX_CACHED_TEXT_BYTES: usize = 64;

    pub(crate) fn source_text(&self) -> Option<&str> {
        self.source.as_ref().map(|source| source.text.as_ref())
    }

    pub(crate) fn prefers_visible_glyphs(&self) -> bool {
        const DISTINCT_CHARACTERS: usize = 4096;
        self.source.as_ref().is_some_and(|source| {
            source.text.len() >= LARGE_LABEL_BYTES
                && *source.large_glyph_repertoire.get_or_init(|| {
                    // Width changes share the source and this admission decision.
                    let mut seen = HashSet::new();
                    source.text.chars().any(|character| {
                        !character.is_ascii()
                            && seen.insert(character)
                            && seen.len() == DISTINCT_CHARACTERS
                    })
                })
        })
    }

    pub(crate) fn shares_text_with(&self, other: &Self) -> bool {
        self.source
            .as_ref()
            .zip(other.source.as_ref())
            .is_some_and(|(this, other)| Rc::ptr_eq(this, other) || this.text == other.text)
    }

    fn line_text(&self, line: &PreparedLabelLine) -> &str {
        match &line.text {
            PreparedLineText::Source(range) => self
                .source_text()
                .and_then(|source| source.get(range.start as usize..range.end as usize))
                .unwrap_or(""),
            PreparedLineText::Owned(index) => &self.owned_lines[*index],
        }
    }

    pub(crate) fn lines(&self) -> impl ExactSizeIterator<Item = (Point, &str)> {
        self.lines
            .iter()
            .map(|line| (line.origin, self.line_text(line)))
    }

    pub(crate) fn only_line(&self) -> Option<(Point, &str)> {
        let [line] = self.lines.as_slice() else {
            return None;
        };
        Some((line.origin, self.line_text(line)))
    }

    // Plain Text uses the painter's line breaks, whereas Label uses the
    // layout engine's word plan. Share the label path only when both
    // painters would draw the exact same text at the same origin.
    pub(crate) fn matches_plain_line(&self, system: &TextSystem, text: &str, width: f32) -> bool {
        if let Some((key, matches)) = self.plain_line.get()
            && key == width.to_bits()
        {
            return matches;
        }
        let matches = self.only_line().is_some_and(|(origin, line)| {
            origin.x == 0.0 && origin.y == 0.0 && line == text
                && matches!(system.lines(text, &self.paint, width).as_slice(), [range] if *range == (0..text.len()))
        });
        self.plain_line.set(Some((width.to_bits(), matches)));
        matches
    }

    pub(crate) fn paint(&self, tint: Color) -> Paint {
        self.paint.clone().with_color(tint)
    }

    pub(crate) fn visit_glyphs(
        &self,
        context: &TextContext,
        origin: Point,
        scale: f32,
        mut visit: impl FnMut(FontId, u16, f32, f32) -> bool,
    ) -> Option<bool> {
        let (_, text) = self.only_line()?;
        if text.len() > Self::MAX_CACHED_TEXT_BYTES || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let mut cached = self.glyphs.borrow_mut();
        if cached
            .as_ref()
            .is_none_or(|(measured_scale, _)| *measured_scale != scale)
        {
            let paint = self
                .paint
                .clone()
                .with_font_size(self.paint.font_size() * scale);
            let metrics = context.measure_text(0.0, 0.0, text, &paint).ok()?;
            if metrics.glyphs.len() > text.len() {
                return None;
            }
            *cached = Some((scale, crate::cell_glyphs::Run::from_metrics(&metrics)));
        }
        let (_, run) = cached.as_ref()?;
        Some(
            crate::cell_glyphs::placed_glyphs(
                run.glyphs.iter().copied(),
                run.baseline,
                [origin.x, origin.y],
                scale,
            )
            .all(|(font, glyph, x, y)| visit(font, glyph, x, y)),
        )
    }
}

impl LabelCache {
    const SNAPSHOT_SLOTS: usize = 4096;
    const RECENT_WIDTH_INTERVALS: usize = 16;

    pub(super) fn clear(&mut self) {
        self.advances = LabelAdvances::default();
        self.recent_wrap = None;
        self.rejected_wrap = None;
        self.recent_source = Weak::new();
        self.measurements = None;
        self.reusable.clear();
        self.entries.clear();
        self.snapshots.clear();
        self.snapshot_probes.set(0);
        self.snapshot_hits.set(0);
        self.low_hit_frames = 0;
        self.retry_snapshots_in = 0;
        self.order.clear();
        self.bytes = 0;
    }

    fn begin_snapshot_frame(&mut self) -> bool {
        if self.retry_snapshots_in > 0 {
            self.retry_snapshots_in -= 1;
            return self.retry_snapshots_in == 0;
        }
        let probes = self.snapshot_probes.replace(0);
        let hits = self.snapshot_hits.replace(0);
        // Allow initial admission and warming. A workload that keeps
        // rebuilding most labels should spend its time in the text cache.
        if probes >= 64 && hits < probes.div_ceil(8) {
            self.low_hit_frames += 1;
        } else {
            self.low_hit_frames = 0;
        }
        if self.low_hit_frames < 3 {
            return true;
        }
        self.low_hit_frames = 0;
        self.retry_snapshots_in = 64;
        self.snapshots.clear();
        false
    }

    fn snapshot_key(node: &Node) -> (usize, usize) {
        let address = std::ptr::from_ref(&**node).addr();
        let slot = ((address >> 4) ^ (address >> 16)) % Self::SNAPSHOT_SLOTS;
        (address, slot)
    }

    pub(super) fn snapshot(
        &self,
        node: &Node,
        available: Size,
        direction: Option<LayoutDirection>,
        registered_fonts: impl FnOnce() -> [usize; 2],
    ) -> Option<Rc<PreparedLabel>> {
        self.snapshot_probes.set(self.snapshot_probes.get() + 1);
        let (_, slot) = Self::snapshot_key(node);
        let entry = self.snapshots.get(slot)?.prepared.as_ref()?;
        if !entry.node.matches(node) || entry.available != available || entry.direction != direction
        {
            return None;
        }
        // The text/layout cache still owns the plan and its memory budget.
        let label = entry.label.upgrade()?;
        if entry.registered_fonts != registered_fonts() {
            return None;
        }
        self.snapshot_hits.set(self.snapshot_hits.get() + 1);
        Some(label)
    }

    fn remember_snapshot(
        &mut self,
        node: &Node,
        available: Size,
        direction: Option<LayoutDirection>,
        registered_fonts: [usize; 2],
        label: &Rc<PreparedLabel>,
    ) {
        let (address, index) = Self::snapshot_key(node);
        if self.snapshots.is_empty() {
            self.snapshots
                .resize_with(Self::SNAPSHOT_SLOTS, LabelSnapshotSlot::default);
        }
        let slot = &mut self.snapshots[index];
        // A first sighting alone should not retain weak references to a
        // freshly rebuilt node or its label plan.
        if std::mem::replace(&mut slot.seen, address) != address {
            return;
        }
        slot.prepared = Some(LabelSnapshot {
            plain_tint: Cell::new(None),
            node: node.snapshot_identity(),
            available,
            direction,
            registered_fonts,
            label: Rc::downgrade(label),
        });
    }

    pub(super) fn get(
        &mut self,
        text: &str,
        settings: LabelSettings,
        build: impl FnOnce(&mut LabelAdvances, Option<&LabelMeasurements>) -> (LabelPlan, Paint),
    ) -> Rc<PreparedLabel> {
        const MAX_ENTRIES: usize = 2048;
        const MAX_BYTES: usize = LabelMeasurements::MAX_SOURCE_BYTES;

        let shared_settings = LabelSettings {
            available: [0, settings.available[1]],
            ..settings
        };
        let width = f32::from_bits(settings.available[0]);
        let reusable = self.reusable.iter().enumerate().find_map(|(index, entry)| {
            if entry.settings != shared_settings || !entry.widths.contains(&width) {
                return None;
            }
            let label = entry.label.upgrade()?;
            (label.source_text() == Some(text)).then_some((index, label))
        });
        if let Some((index, label)) = reusable {
            if index != 0
                && let Some(entry) = self.reusable.remove(index)
            {
                self.reusable.push_front(entry);
            }
            return label;
        }
        let reflow_document = (1024..=MAX_BYTES).contains(&text.len()) && settings.style.reflows();
        let shared_source = if reflow_document {
            self.recent_source
                .upgrade()
                .filter(|source| source.text.as_ref() == text)
        } else {
            None
        };
        // Resize frames change the settings while retaining the same bytes.
        // Once their source matches, use its existing fingerprint for both
        // the layout cache key and the admission of retained measurements.
        let fingerprint = reflow_document.then(|| {
            shared_source.as_ref().map_or_else(
                || self.entries.hasher().hash_one(text),
                |source| source.fingerprint,
            )
        });
        let key = match fingerprint {
            Some(fingerprint) => self.entries.hasher().hash_one((fingerprint, settings)),
            None => self.entries.hasher().hash_one((text, settings)),
        };
        // Compare the full inputs on lookup, including collisions of the hash.
        if let Some(entry) = self.entries.get(&key)
            && entry.settings == settings
            && (shared_source
                .as_ref()
                .zip(entry.label.source.as_ref())
                .is_some_and(|(current, cached)| Rc::ptr_eq(current, cached))
                || entry.label.source_text() == Some(text))
        {
            let label = entry.label.clone();
            if let Some(widths) = entry.reusable_widths.clone() {
                self.remember_reusable(widths, shared_settings, &label);
            }
            return label;
        }
        let mut measurements = None;
        if let Some(source) = fingerprint {
            let repeated = self.recent_wrap.replace(source) == Some(source);
            let font = LabelAdvanceFont {
                face: settings.face,
                size: settings.font_size,
                registered_fonts: settings.registered_fonts,
            };
            // Admit a document that reflows more than once. Consecutive edits
            // to different documents keep the existing small layout path.
            // Remember a document exceeding the preparation budget so the
            // next width change does not repeat its boundary scan.
            let mut matches = self
                .measurements
                .as_ref()
                .is_some_and(|(_, cached)| cached.matches(text, settings.style));
            if repeated && self.rejected_wrap != Some(source) && !matches {
                self.measurements = LabelMeasurements::new(text, settings.style)
                    .map(|measurements| (font, measurements));
                matches = self.measurements.is_some();
                if !matches {
                    self.rejected_wrap = Some(source);
                }
                self.reusable.clear();
            }
            if matches && let Some((previous_font, cached)) = &mut self.measurements {
                if *previous_font != font {
                    cached.clear_widths();
                    *previous_font = font;
                    self.reusable.clear();
                }
                measurements = Some(&*cached);
            }
        }
        let (plan, paint) = build(&mut self.advances, measurements);
        let reusable_widths = measurements.and_then(LabelMeasurements::reusable_widths);
        let source_cost = text.len().saturating_add(size_of::<LabelSource>());
        let line_cost = plan
            .lines
            .len()
            .saturating_mul(size_of::<PreparedLabelLine>());
        let source = (source_cost.saturating_add(line_cost) <= MAX_BYTES).then(|| {
            shared_source.unwrap_or_else(|| {
                Rc::new(LabelSource {
                    text: text.into(),
                    fingerprint: fingerprint.unwrap_or_default(),
                    cached_plans: Cell::new(0),
                    large_glyph_repertoire: OnceCell::new(),
                })
            })
        });
        let mut owned_lines = Vec::new();
        let lines: Vec<_> = plan
            .lines
            .into_iter()
            .map(|line| {
                let content = if source.is_some() && !line.ellipsis {
                    PreparedLineText::Source(line.range.start as u32..line.range.end as u32)
                } else {
                    let index = owned_lines.len();
                    owned_lines.push(line.text(text).into_owned());
                    PreparedLineText::Owned(index)
                };
                PreparedLabelLine {
                    origin: line.origin,
                    text: content,
                }
            })
            .collect();
        let label = Rc::new(PreparedLabel {
            size: plan.size,
            metrics: plan.metrics,
            lines,
            owned_lines,
            source,
            font: LabelFont {
                size: f32::from_bits(settings.font_size),
                face: settings.face,
            },
            paint,
            plain_line: Cell::new(None),
            glyphs: RefCell::new(None),
        });
        let Some(source) = &label.source else {
            return label;
        };
        let glyph_bytes = label.only_line().map_or(0, |(_, text)| {
            // Reserve the short line's glyph allocation in the cache budget.
            if text.len() <= PreparedLabel::MAX_CACHED_TEXT_BYTES {
                text.len() * size_of::<crate::cell_glyphs::Glyph>()
            } else {
                0
            }
        });
        let bytes = size_of::<CachedLabel>()
            .saturating_add(size_of::<PreparedLabel>())
            .saturating_add(label.lines.capacity() * size_of::<PreparedLabelLine>())
            .saturating_add(label.owned_lines.capacity() * size_of::<String>())
            .saturating_add(
                label
                    .owned_lines
                    .iter()
                    .map(String::capacity)
                    .sum::<usize>(),
            )
            .saturating_add(glyph_bytes);
        if bytes.saturating_add(source.bytes()) > MAX_BYTES {
            return label;
        }
        if self.remove_entry(key) {
            self.order.retain(|old| *old != key);
        }
        let source_charge = || {
            if source.cached_plans.get() == 0 {
                source.bytes()
            } else {
                0
            }
        };
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes + source_charge() > MAX_BYTES
        {
            let Some(old) = self.order.pop_front() else {
                return label;
            };
            self.remove_entry(old);
        }
        self.bytes += bytes + source_charge();
        source.cached_plans.set(source.cached_plans.get() + 1);
        if reflow_document {
            self.recent_source = Rc::downgrade(source);
        }
        self.entries.insert(
            key,
            CachedLabel {
                settings,
                label: label.clone(),
                reusable_widths: reusable_widths.clone(),
                bytes,
            },
        );
        self.order.push_back(key);
        if let Some(widths) = reusable_widths {
            self.remember_reusable(widths, shared_settings, &label);
        }
        label
    }

    fn remember_reusable(
        &mut self,
        widths: Range<f32>,
        settings: LabelSettings,
        label: &Rc<PreparedLabel>,
    ) {
        // Width animations can return to an earlier set of line breaks. The
        // normal layout cache still owns the plans and their memory budget.
        let label = Rc::downgrade(label);
        self.reusable
            .retain(|entry| entry.label.strong_count() != 0 && !entry.label.ptr_eq(&label));
        self.reusable.truncate(Self::RECENT_WIDTH_INTERVALS - 1);
        self.reusable.push_front(ReusableLabel {
            widths,
            settings,
            label,
        });
    }

    pub(super) fn remove_entry(&mut self, key: u64) -> bool {
        let Some(entry) = self.entries.remove(&key) else {
            return false;
        };
        self.bytes -= entry.bytes;
        if let Some(source) = &entry.label.source
            && source.cached_plans.get() == 1
        {
            self.bytes -= source.bytes();
        }
        true
    }
}

impl TextSystem {
    pub(crate) fn plain_label_tint(
        &self,
        node: &Node,
        classify: impl FnOnce() -> bool,
    ) -> Option<Option<xrack_runtime::Color>> {
        if self.label_snapshots_enabled && node.has_shared_storage() {
            let cache = self.label_layouts.borrow();
            let (_, index) = LabelCache::snapshot_key(node);
            if let Some(entry) = cache
                .snapshots
                .get(index)
                .and_then(|slot| slot.prepared.as_ref())
                && entry.node.matches(node)
            {
                if let Some(tint) = entry.plain_tint.get() {
                    return Some(tint);
                }
                let tint = classify().then(|| node.color("color"))?;
                entry.plain_tint.set(Some(tint));
                return Some(tint);
            }
        }
        classify().then(|| node.color("color"))
    }

    pub(crate) fn cached_prepared_label(
        &self,
        node: &Node,
        available: Size,
        direction: Option<LayoutDirection>,
    ) -> Option<Rc<PreparedLabel>> {
        if !self.label_snapshots_enabled || !node.has_shared_storage() {
            return None;
        }
        self.label_layouts
            .borrow()
            .snapshot(node, available, direction, || self.registered_font_counts())
    }

    pub(crate) fn label_word_index(&self, source: &str) -> Option<Rc<LabelWordIndex>> {
        let cache = self.label_layouts.borrow();
        let retained = cache.advances.word_advances.as_ref()?;
        (retained.source.as_ref() == source).then(|| retained.index.clone())
    }

    pub(crate) fn label_font(&self, attributes: (&str, u16, bool), size: f32) -> LabelFont {
        LabelFont {
            size,
            face: self.resolve_face(attributes, TextStyle::default()),
        }
    }

    pub(crate) fn prepared_label_with_font(
        &self,
        node: &Node,
        available: Size,
        direction: Option<LayoutDirection>,
        LabelFont { size, face }: LabelFont,
    ) -> Rc<PreparedLabel> {
        let text = node.text("text").unwrap_or("");
        let style = LabelStyle::for_node(node, direction);
        let settings = LabelSettings {
            available: [available.width.to_bits(), available.height.to_bits()],
            style,
            font_size: size.to_bits(),
            face,
            registered_fonts: self.registered_font_counts(),
        };
        let mut cache = self.label_layouts.borrow_mut();
        let label = cache.get(text, settings, |advances, measurements| {
            let CellPaint { paint, fonts } =
                self.paint_with_fonts(face, size, Color::white(), false);
            let cache_ideograph_widths = measurements.is_none()
                && text.len() >= LARGE_LABEL_BYTES
                && !cfg!(any(target_os = "android", target_os = "ios"));
            // Width changes can revisit the same word-wrap probes many times.
            // Keep their advances across line plans for long labels.
            let mut retained = (text.len() >= 1024).then(|| {
                advances.select(LabelAdvanceFont {
                    face,
                    size: size.to_bits(),
                    registered_fonts: self.registered_font_counts(),
                });
                advances
            });
            let context = self.context();
            if measurements.is_none()
                && let Some(advances) = retained.as_mut()
            {
                advances.prepare_ideograph_widths(text, context);
            }
            let indexed_source = retained
                .as_mut()
                .filter(|_| style.reflows())
                .is_some_and(|advances| advances.retain_word_advances(text, measurements.is_some()))
                .then_some(text);
            let ascii_metrics = OnceCell::new();
            let mut layout =
                LabelPlan::measured_text(text, available, size, style, measurements, |value| {
                    let measure = |word: &str| {
                        if indexed_source.is_some()
                            && let Some(width) = self
                                .ascii_metrics_for_word(
                                    LabelFont { size, face },
                                    word,
                                    size,
                                    &ascii_metrics,
                                )
                                .and_then(|metrics| metrics.width(word))
                        {
                            return width;
                        }
                        if indexed_source.is_some()
                            && let Some(width) = self.with_primary_label_word(
                                LabelFont { size, face },
                                word,
                                size,
                                |glyphs, scale| {
                                    glyphs.iter().fold(0.0, |width, glyph| {
                                        width + (glyph.advance[0] * scale + 0.0)
                                    })
                                },
                            )
                        {
                            return width;
                        }
                        // A standalone unified ideograph is a single LTR word.
                        // Try the paint's font list with cached face and shape
                        // plans before measuring through the full text context.
                        if cache_ideograph_widths
                            && word.len() == 3
                            && word.chars().next().is_some_and(|character| {
                                matches!(character, '\u{4e00}'..='\u{9fff}')
                            })
                            && let Some(width) = self
                                .cell_shapes
                                .borrow_mut()
                                .word_advance(self, word, &fonts, size)
                        {
                            return width;
                        }
                        self.advance_painted(word, &paint)
                    };
                    if let Some(advances) = &mut retained {
                        advances.measure(value, indexed_source, context, measure)
                    } else {
                        measure(value)
                    }
                });
            if style.is_justified() && style.reflows() {
                layout.justify_for_paint(text, available.width, |line| {
                    self.shape_visual_line(line, &paint, false)
                });
            }
            if let Some(advances) = retained
                && advances.unretained >= LabelAdvances::CACHE_PRESSURE
                && let Some(measurements) = measurements
            {
                measurements.retain_range_advances();
            }
            (layout, paint)
        });
        if self.label_snapshots_enabled && node.has_shared_storage() {
            cache.remember_snapshot(
                node,
                available,
                direction,
                settings.registered_fonts,
                &label,
            );
        }
        label
    }

    pub(crate) fn begin_label_frame(&mut self) {
        self.label_snapshots_enabled = self.label_layouts.get_mut().begin_snapshot_frame();
    }
}
