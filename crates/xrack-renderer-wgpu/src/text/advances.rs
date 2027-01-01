//! Index words and retain advances for incremental label reflow.

use super::*;

impl LabelAdvances {
    pub(super) const CACHE_PRESSURE: u16 = 1024;
    pub(super) const MAX_TOKEN_BYTES: usize = 48;
    const FIRST_IDEOGRAPH: u32 = 0x4e00;
    const LAST_IDEOGRAPH: u32 = 0x9fff;

    pub(super) fn select(&mut self, font: LabelAdvanceFont) {
        if self.font != Some(font) {
            self.font = Some(font);
            self.widths.clear();
            self.token_widths.clear();
            self.word_advances = None;
            self.ideograph_widths = None;
            self.bytes = 0;
            self.unretained = 0;
        }
    }

    pub(super) fn retain_word_advances(&mut self, source: &str, has_measurements: bool) -> bool {
        if self
            .word_advances
            .as_ref()
            .is_some_and(|index| index.source.as_ref() == source)
        {
            return true;
        }
        // Mostly ASCII documents can reuse long prefixes during the first
        // wrap. Keep early admission bounded for documents with many words.
        const MAX_EARLY_INDEX_BYTES: usize = 256 * 1024;
        let under_pressure = has_measurements && self.unretained >= Self::CACHE_PRESSURE;
        let admit = under_pressure
            || (LARGE_LABEL_BYTES..=MAX_EARLY_INDEX_BYTES).contains(&source.len())
                && (source.is_ascii()
                    || source.bytes().filter(u8::is_ascii).count()
                        >= source.len() - source.len() / 8);
        if !admit {
            return false;
        }
        self.word_advances = Some(LabelWordAdvances::new(source));
        true
    }

    pub(super) fn prepare_ideograph_widths(&mut self, text: &str, context: &TextContext) {
        const MIN_IDEOGRAPHS: usize = 4096;
        if self.ideograph_widths.is_some()
            || !(LARGE_LABEL_BYTES..=LabelMeasurements::MAX_SOURCE_BYTES).contains(&text.len())
            || text
                .chars()
                .filter(|&ch| {
                    (Self::FIRST_IDEOGRAPH..=Self::LAST_IDEOGRAPH).contains(&u32::from(ch))
                })
                .nth(MIN_IDEOGRAPHS - 1)
                .is_none()
        {
            return;
        }
        let slots = (Self::LAST_IDEOGRAPH - Self::FIRST_IDEOGRAPH + 1) as usize;
        self.ideograph_widths = Some(vec![f32::NAN; slots].into_boxed_slice());
        // Width probes and the glyph pass share the painter's shaped words.
        reserve_reflow_words(context);
    }

    fn ideograph_width(
        widths: &mut Option<Box<[f32]>>,
        text: &str,
        measure: &impl Fn(&str) -> f32,
    ) -> Option<f32> {
        let widths = widths.as_mut()?;
        // Unified ideographs in the indexed range occupy exactly three bytes.
        if text.len() != 3 {
            return None;
        }
        let index = u32::from(text.chars().next()?).checked_sub(Self::FIRST_IDEOGRAPH)? as usize;
        let width = widths.get_mut(index)?;
        if width.is_nan() {
            *width = measure(text);
        }
        Some(*width)
    }

    pub(super) fn measure(
        &mut self,
        text: &str,
        source: Option<&str>,
        context: &TextContext,
        measure: impl Fn(&str) -> f32,
    ) -> f32 {
        if let Some(width) = Self::ideograph_width(&mut self.ideograph_widths, text, &measure) {
            return width;
        }
        let indexed = source
            .filter(|_| text.len() >= 16)
            .zip(self.word_advances.as_mut());
        // Varied ASCII ranges rarely share a cache entry across paragraphs.
        // Use their source offsets first. Keep whole-string hits first for
        // other text, where the same phrases can recur many times.
        let index_first = indexed.is_some() && text.is_ascii();
        if !index_first && let Some(&width) = self.widths.get(text) {
            return width;
        }
        if let Some((source, index)) = indexed
            && let Some(width) = index.measure(source, text, |word| {
                Self::ideograph_width(&mut self.ideograph_widths, word, &measure)
                    .or_else(|| self.widths.get(word).copied())
                    .unwrap_or_else(|| Self::measure_token(&mut self.token_widths, word, &measure))
            })
        {
            return if index_first {
                width
            } else {
                self.remember(text, width, context)
            };
        }
        if index_first && let Some(&width) = self.widths.get(text) {
            return width;
        }
        let under_pressure = self.unretained >= Self::CACHE_PRESSURE;
        if text.len() >= 16 {
            let width = if let Some(words) = ascii_word_bounds(text) {
                self.measure_words(words, under_pressure, context, &measure)
            } else if let Some(words) = han_word_bounds(text) {
                self.measure_words(words, under_pressure, context, &measure)
            } else if single_ltr_shaping_run(text) {
                self.measure_words(text.split_word_bounds(), under_pressure, context, &measure)
            } else {
                None
            };
            if let Some(width) = width {
                return self.remember(text, width, context);
            }
        }
        if under_pressure && text.len() <= 16 {
            return Self::measure_token(&mut self.token_widths, text, &measure);
        }
        self.remember(text, measure(text), context)
    }

    fn measure_words<'a>(
        &mut self,
        words: impl Iterator<Item = &'a str>,
        under_pressure: bool,
        context: &TextContext,
        measure: &impl Fn(&str) -> f32,
    ) -> Option<f32> {
        let mut words = words.peekable();
        let first = words.next()?;
        words.peek()?;
        // the painter shapes words independently within a single LTR run.
        // Preserve its original addition order.
        Some(
            std::iter::once(first)
                .chain(words)
                .fold(0.0, |width, word| {
                    width
                        + Self::ideograph_width(&mut self.ideograph_widths, word, measure)
                            .unwrap_or_else(|| match self.widths.get(word) {
                                Some(&advance) => advance,
                                None if under_pressure => {
                                    Self::measure_token(&mut self.token_widths, word, measure)
                                }
                                None => self.remember(word, measure(word), context),
                            })
                }),
        )
    }

    fn measure_token(
        token_widths: &mut HashMap<Box<str>, f32>,
        text: &str,
        measure: &impl Fn(&str) -> f32,
    ) -> f32 {
        if let Some(&width) = token_widths.get(text) {
            return width;
        }
        let width = measure(text);
        // Whole probe strings can fill the general cache. Keep the words
        // and short probes that still recur in otherwise new ranges.
        if text.len() <= Self::MAX_TOKEN_BYTES && token_widths.len() < 16_384 {
            token_widths.insert(text.into(), width);
        }
        width
    }

    fn remember(&mut self, text: &str, width: f32, context: &TextContext) -> f32 {
        const MAX_ADVANCES: usize = 8192;
        const MAX_TEXT_BYTES: usize = 512 * 1024;
        if self.widths.len() < MAX_ADVANCES && text.len() <= MAX_TEXT_BYTES - self.bytes {
            self.widths.insert(text.into(), width);
            self.bytes += text.len();
        } else {
            self.unretained = self.unretained.saturating_add(1);
            if self.unretained == Self::CACHE_PRESSURE {
                // Reflow probes exceed the advance cache on long, varied text.
                // Keep frequently shaped words available across those probes.
                reserve_reflow_words(context);
            }
        }
        width
    }
}

pub(crate) fn reserve_reflow_words(context: &TextContext) {
    context.resize_shaped_words_cache(NonZeroUsize::new(32_768).unwrap_or(NonZeroUsize::MIN));
}

impl LabelWordAdvances {
    pub(super) fn new(source: &str) -> Self {
        let index = Rc::new(LabelWordIndex::new(source));
        Self {
            source: source.into(),
            widths: vec![f32::NAN; index.len()],
            index,
            probe_start: None,
            probe_prefixes: vec![0.0],
        }
    }

    pub(super) fn measure(
        &mut self,
        source: &str,
        probe: &str,
        mut advance: impl FnMut(&str) -> f32,
    ) -> Option<f32> {
        let span = self.index.span(source, probe)?;
        if span.first == span.last {
            return None;
        }
        let partial_end = self.index.words[span.last].end as usize != span.end;
        let prefix_count = span.last - span.first + usize::from(!partial_end);
        if self.probe_start != Some(span.start) {
            self.probe_start = Some(span.start);
            self.probe_prefixes.truncate(1);
        }
        // Line fitting probes several ends from the same start. Retain each
        // prefix in the original f32 addition order, excluding the cut at the end.
        let probe_range = span.start..span.end;
        let first_start = self.index.word_start(span.first);
        if self.probe_prefixes.len() == 1 && span.start != first_start {
            let mut width = 0.0;
            self.index.words[span.first].visit(
                source,
                span.first,
                first_start,
                &probe_range,
                |word, _| {
                    width += advance(word);
                    Some(())
                },
            )?;
            self.probe_prefixes.push(width);
        }
        for offset in self.probe_prefixes.len() - 1..prefix_count {
            let index = span.first + offset;
            let cached = &mut self.widths[index];
            if cached.is_nan() {
                let start = self.index.word_start(index);
                let end = self.index.words[index].end as usize;
                *cached = advance(&source[start..end]);
            }
            self.probe_prefixes
                .push(self.probe_prefixes[offset] + *cached);
        }
        let mut width = self.probe_prefixes[prefix_count];
        if partial_end {
            self.index.words[span.last].visit(
                source,
                span.last,
                self.index.word_start(span.last),
                &probe_range,
                |word, _| {
                    width += advance(word);
                    Some(())
                },
            )?;
        }
        Some(width)
    }
}

impl IndexedLabelWord {
    pub(super) fn visit(
        &self,
        source: &str,
        index: usize,
        word_start: usize,
        probe: &Range<usize>,
        mut visit: impl FnMut(&str, Option<usize>) -> Option<()>,
    ) -> Option<()> {
        let word_end = self.end as usize;
        let from = word_start.max(probe.start);
        let to = word_end.min(probe.end);
        let fragment = &source[from..to];
        if from == word_start && to == word_end {
            visit(fragment, Some(index))
        } else if self.may_split {
            // A cut through contextual punctuation can split the word.
            fragment
                .split_word_bounds()
                .try_for_each(|piece| visit(piece, None))
        } else {
            visit(fragment, None)
        }
    }
}

impl LabelWordIndex {
    pub(crate) fn new(source: &str) -> Self {
        let mut byte_to_word = Vec::with_capacity(source.len());
        let mut words = Vec::new();
        let mut group = 0;
        let mut chars = source.char_indices().peekable();
        while let Some((start, first)) = chars.next() {
            let supported = indexed_word_char(first);
            while chars
                .next_if(|&(_, ch)| indexed_word_char(ch) == supported)
                .is_some()
            {}
            let end = chars.peek().map_or(source.len(), |&(offset, _)| offset);
            if !supported {
                byte_to_word.resize(end, words.len() as u32);
                words.push(IndexedLabelWord {
                    end: end as u32,
                    group: 0,
                    may_split: false,
                });
                continue;
            }
            // Each nonempty group is separated by an unsupported byte.
            // Group and word IDs cannot exceed the retained source length.
            group += 1;
            let segment = &source[start..end];
            let mut record = |word: &str| {
                let end = byte_to_word.len() + word.len();
                byte_to_word.resize(end, words.len() as u32);
                words.push(IndexedLabelWord {
                    end: end as u32,
                    group,
                    may_split: !word.bytes().all(simple_ascii),
                });
            };
            if let Some(words) = ascii_word_bounds(segment) {
                words.for_each(&mut record);
            } else if let Some(words) = han_word_bounds(segment) {
                words.for_each(record);
            } else {
                segment.split_word_bounds().for_each(record);
            }
        }
        Self {
            byte_to_word: byte_to_word.into_boxed_slice(),
            words,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.words.len()
    }

    fn word_start(&self, index: usize) -> usize {
        index
            .checked_sub(1)
            .map_or(0, |i| self.words[i].end as usize)
    }

    pub(crate) fn span(&self, source: &str, probe: &str) -> Option<IndexedWordSpan> {
        // Borrowed probes and prepared lines are slices of the current
        // source. Owned text, such as an ellipsized line, has no source range.
        let start = probe.as_ptr().addr().checked_sub(source.as_ptr().addr())?;
        let end = start.checked_add(probe.len())?;
        if start == end {
            return None;
        }
        let first = *self.byte_to_word.get(start)? as usize;
        let last = *self.byte_to_word.get(end - 1)? as usize;
        let group = self.words[first].group;
        (group != 0 && self.words[last].group == group).then_some(IndexedWordSpan {
            start,
            end,
            first,
            last,
        })
    }

    pub(crate) fn visit(
        &self,
        source: &str,
        span: IndexedWordSpan,
        mut visit: impl FnMut(&str, Option<usize>) -> Option<()>,
    ) -> Option<()> {
        let IndexedWordSpan {
            start,
            end,
            first,
            last,
        } = span;
        let probe = start..end;
        let mut word_start = self.word_start(first);
        for (offset, word) in self.words[first..=last].iter().enumerate() {
            word.visit(source, first + offset, word_start, &probe, &mut visit)?;
            word_start = word.end as usize;
        }
        Some(())
    }
}

fn indexed_word_char(ch: char) -> bool {
    // These LTR characters have no extending marks, joiners, or regional
    // indicators. Cutting a probe can split its edge words, while complete
    // interior words retain their boundaries.
    matches!(
        ch,
        ' '..='~' | '\u{3000}'..='\u{3002}' | '\u{3008}'..='\u{3011}'
            | '\u{4e00}'..='\u{9fff}' | '\u{ff01}'..='\u{ff5e}'
    )
}

fn simple_ascii(byte: u8) -> bool {
    (b' '..=b'~').contains(&byte) && !matches!(byte, b'"' | b'\'' | b',' | b'.' | b':' | b';')
}

fn ascii_word_len(bytes: &[u8]) -> usize {
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    match bytes[0] {
        b' ' => bytes.iter().take_while(|&&byte| byte == b' ').count(),
        byte if word(byte) => bytes.iter().take_while(|&&byte| word(byte)).count(),
        _ => 1,
    }
}

pub(crate) fn ascii_word_bounds(mut text: &str) -> Option<impl Iterator<Item = &str>> {
    // The contextual punctuation categories in UAX #29 need the general
    // iterator. The remaining printable ASCII forms words, space runs, or
    // single-character punctuation.
    if !text.bytes().all(simple_ascii) {
        return None;
    }
    Some(std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let (part, rest) = text.split_at(ascii_word_len(text.as_bytes()));
        text = rest;
        Some(part)
    }))
}

pub(crate) fn single_ltr_shaping_run(text: &str) -> bool {
    if text.is_ascii() {
        return text.bytes().all(|byte| (b' '..=b'~').contains(&byte));
    }
    text.chars().all(|character| {
        matches!(
            bidi_class(character),
            BidiClass::L
                | BidiClass::EN
                | BidiClass::ES
                | BidiClass::ET
                | BidiClass::CS
                | BidiClass::ON
                | BidiClass::WS
                | BidiClass::NSM
        )
    })
}

pub(crate) fn han_word_bounds(text: &str) -> Option<impl Iterator<Item = &str>> {
    xrack_layout::is_basic_han_text(text)
        .then(|| (0..text.len()).step_by(3).map(|byte| &text[byte..byte + 3]))
}
