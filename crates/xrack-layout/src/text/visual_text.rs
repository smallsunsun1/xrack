use crate::{TextPosition, edit::word_ranges, text_area::grapheme_boundaries};
use std::{
    ops::Range,
    sync::{Arc, OnceLock},
};
use unicode_bidi::{BidiClass, BidiInfo, bidi_class};

/// One grapheme's logical byte range and its two visual edges.
#[derive(Clone, Debug, PartialEq)]
pub struct VisualGrapheme {
    pub bytes: Range<usize>,
    pub leading: f32,
    pub trailing: f32,
    pub rtl: bool,
}

impl VisualGrapheme {
    pub fn span(&self) -> Range<f32> {
        self.leading.min(self.trailing)..self.leading.max(self.trailing)
    }

    fn edge(&self, right: bool) -> TextPosition {
        let trailing = right != self.rtl;
        TextPosition {
            offset: if trailing {
                self.bytes.end
            } else {
                self.bytes.start
            },
            trailing,
        }
    }
}

/// Maps logical grapheme boundaries to the advances of a shaped visual line.
#[derive(Clone, Debug)]
pub struct VisualTextLine(VisualLineStorage);

#[derive(Clone, Debug)]
enum VisualLineStorage {
    Ready(Arc<VisualLineGeometry>),
    Deferred(Arc<DeferredVisualLine>),
}

#[derive(Debug)]
struct DeferredVisualLine {
    text: Box<str>,
    glyphs: Advances,
    width: f32,
    geometry: OnceLock<VisualLineGeometry>,
}

#[derive(Clone, Debug, PartialEq)]
struct VisualLineGeometry {
    cells: Vec<VisualGrapheme>,
    visual: Vec<usize>,
    expanded: Vec<Range<usize>>,
    width: f32,
    rtl: bool,
}

impl PartialEq for VisualTextLine {
    fn eq(&self, other: &Self) -> bool {
        if let (VisualLineStorage::Deferred(left), VisualLineStorage::Deferred(right)) =
            (&self.0, &other.0)
            && (Arc::ptr_eq(left, right)
                || (left.text == right.text && left.glyphs == right.glyphs))
        {
            return true;
        }
        self.geometry() == other.geometry()
    }
}

/// A wrap that is no longer on screen needs only its shaped advances.
/// The owning paragraph has already retained the source text. Rebuild
/// caret and bidi geometry only if this break becomes active again.
pub(super) enum SavedLine {
    Complete(VisualTextLine),
    Advances(Advances, f32),
}

impl SavedLine {
    pub fn from_line(line: &VisualTextLine, text: &str, budget: usize) -> Option<Self> {
        let room = budget.checked_sub(std::mem::size_of::<Self>())?;
        if let VisualLineStorage::Deferred(d) = &line.0
            && d.text.as_ref() == text
        {
            (d.glyphs.bytes() <= room).then(|| Self::Advances(d.glyphs.clone(), d.width))
        } else {
            (line.allocated_bytes() <= room).then(|| Self::Complete(line.clone()))
        }
    }
    pub fn allocated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + match self {
                Self::Complete(line) => line.allocated_bytes(),
                Self::Advances(glyphs, _) => glyphs.bytes(),
            }
    }
    pub fn restore(self, text: &str) -> VisualTextLine {
        match self {
            Self::Complete(line) => line,
            Self::Advances(glyphs, width) => VisualTextLine::from_advances(text, glyphs, width),
        }
    }
}

/// One glyph per scalar in logical order needs no byte indices. Ligatures,
/// combining marks and reordered glyphs keep their precise source mapping.
/// The allocation can move between active layout and cached wraps intact.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Advances {
    Sequential(Arc<[f32]>),
    Indexed(Arc<[(u32, f32)]>),
    Wide(Arc<[(usize, f32)]>),
}

impl Advances {
    fn new(text: &str, glyphs: Vec<(usize, f32)>) -> Self {
        if glyphs
            .iter()
            .map(|g| g.0)
            .eq(text.char_indices().map(|(i, _)| i))
        {
            return Self::Sequential(glyphs.into_iter().map(|g| g.1).collect());
        }
        if u32::try_from(text.len()).is_ok() {
            // An invalid byte stays out of bounds when narrowed.
            Self::Indexed(
                glyphs
                    .into_iter()
                    .map(|(i, a)| (u32::try_from(i).unwrap_or(u32::MAX), a))
                    .collect(),
            )
        } else {
            Self::Wide(glyphs.into())
        }
    }
    fn bytes(&self) -> usize {
        std::mem::size_of::<[usize; 2]>()
            + match self {
                Self::Sequential(a) => std::mem::size_of_val(a.as_ref()),
                Self::Indexed(a) => std::mem::size_of_val(a.as_ref()),
                Self::Wide(a) => std::mem::size_of_val(a.as_ref()),
            }
    }
    fn geometry(&self, text: &str) -> VisualLineGeometry {
        match self {
            Self::Sequential(a) => VisualTextLine::build_geometry(
                text,
                text.char_indices().map(|(i, _)| i).zip(a.iter().copied()),
            ),
            Self::Indexed(a) => {
                VisualTextLine::build_geometry(text, a.iter().map(|&(i, v)| (i as usize, v)))
            }
            Self::Wide(a) => VisualTextLine::build_geometry(text, a.iter().copied()),
        }
    }
}

impl VisualTextLine {
    /// Reorder the measured graphemes for an authored paragraph direction.
    /// Preserve each shaped cluster's advance and all committed byte indices.
    #[doc(hidden)]
    pub fn with_base_direction(
        self,
        text: &str,
        direction: Option<xrack_runtime::LayoutDirection>,
    ) -> Self {
        let Some(direction) = direction else {
            return self;
        };
        let rtl = direction == xrack_runtime::LayoutDirection::RightToLeft;
        let base = if rtl {
            unicode_bidi::Level::rtl()
        } else {
            unicode_bidi::Level::ltr()
        };
        let bidi = BidiInfo::new(text, Some(base));
        let Some(para) = bidi.paragraphs.first() else {
            return Self::from_visual_graphemes(Vec::new(), 0., rtl);
        };
        let levels = bidi.reordered_levels(para, para.range.clone());
        let mut cells = self.graphemes().to_vec();
        let order: Vec<_> = cells
            .iter()
            .map(|cell| levels.get(cell.bytes.start).copied().unwrap_or(base))
            .collect();
        let mut x = 0.;
        for index in BidiInfo::reorder_visual(&order) {
            let cell = &mut cells[index];
            let next = x + (cell.trailing - cell.leading).abs();
            cell.rtl = order[index].is_rtl();
            (cell.leading, cell.trailing) = if cell.rtl { (next, x) } else { (x, next) };
            x = next;
        }
        Self::from_visual_graphemes(cells, x, rtl)
    }

    /// Places already shaped grapheme edges in logical and visual order.
    #[doc(hidden)]
    pub fn from_visual_graphemes(mut cells: Vec<VisualGrapheme>, width: f32, rtl: bool) -> Self {
        cells.sort_unstable_by_key(|cell| cell.bytes.start);
        let mut visual: Vec<_> = cells
            .iter()
            .enumerate()
            .filter_map(|(index, cell)| (cell.leading != cell.trailing).then_some(index))
            .collect();
        visual.sort_by(|&left, &right| {
            cells[left]
                .span()
                .start
                .total_cmp(&cells[right].span().start)
        });
        Self(VisualLineStorage::Ready(Arc::new(VisualLineGeometry {
            cells,
            visual,
            expanded: Vec::new(),
            width,
            rtl,
        })))
    }

    /// Retain shaped advances and build the caret geometry when it is used.
    #[doc(hidden)]
    pub fn deferred(text: &str, glyphs: impl IntoIterator<Item = (usize, f32)>) -> Self {
        let glyphs: Vec<_> = glyphs.into_iter().collect();
        let width = glyphs
            .iter()
            .filter_map(|&(byte, advance)| {
                (byte < text.len() && advance.is_finite()).then_some(advance)
            })
            .sum::<f32>()
            .max(0.);
        Self::from_advances(text, Advances::new(text, glyphs), width)
    }

    pub(super) fn matching_advance_bytes(&self, other: &Self) -> Option<usize> {
        match (&self.0, &other.0) {
            (VisualLineStorage::Deferred(a), VisualLineStorage::Deferred(b))
                if a.text.len() == b.text.len() && a.width == b.width && a.glyphs == b.glyphs =>
            {
                Some(a.text.len())
            }
            _ => None,
        }
    }

    /// Only used after proving glyph and break equivalence. Never retain a
    /// different row's source in a deferred caret map.
    pub(super) fn for_equivalent_text(&self, text: &str) -> Self {
        match &self.0 {
            VisualLineStorage::Deferred(line) if line.text.as_ref() != text => {
                Self::from_advances(text, line.glyphs.clone(), line.width)
            }
            _ => self.clone(),
        }
    }

    pub(super) fn sequential_advances(&self, text: &str) -> Option<Arc<[f32]>> {
        if let VisualLineStorage::Deferred(d) = &self.0
            && d.text.as_ref() == text
            && let Advances::Sequential(widths) = &d.glyphs
            && widths.iter().all(|n| n.is_finite())
        {
            return Some(widths.clone());
        }
        None
    }

    pub(super) fn from_sequential(text: &str, advances: &[f32]) -> Self {
        Self::from_advances(
            text,
            Advances::Sequential(advances.into()),
            advances.iter().sum::<f32>().max(0.),
        )
    }

    fn from_advances(text: &str, glyphs: Advances, width: f32) -> Self {
        Self(VisualLineStorage::Deferred(Arc::new(DeferredVisualLine {
            text: text.into(),
            glyphs,
            width,
            geometry: OnceLock::new(),
        })))
    }

    fn geometry(&self) -> &VisualLineGeometry {
        match &self.0 {
            VisualLineStorage::Ready(geometry) => geometry,
            VisualLineStorage::Deferred(line) => line
                .geometry
                .get_or_init(|| line.glyphs.geometry(&line.text)),
        }
    }

    #[doc(hidden)]
    pub fn allocated_bytes(&self) -> usize {
        let bytes = match &self.0 {
            VisualLineStorage::Ready(geometry) => {
                std::mem::size_of::<VisualLineGeometry>()
                    + geometry.cells.capacity() * std::mem::size_of::<VisualGrapheme>()
                    + geometry.visual.capacity() * std::mem::size_of::<usize>()
                    + geometry.expanded.capacity() * std::mem::size_of::<Range<usize>>()
            }
            VisualLineStorage::Deferred(line) => {
                // A grapheme takes at least one UTF-8 byte. Reserve space
                // for the eventual geometry without constructing it here.
                let geometry = line.text.len().saturating_mul(
                    1 + std::mem::size_of::<VisualGrapheme>() + std::mem::size_of::<usize>(),
                );
                std::mem::size_of::<DeferredVisualLine>()
                    .saturating_add(geometry)
                    .saturating_add(line.glyphs.bytes())
            }
        };
        std::mem::size_of::<Self>().saturating_add(bytes)
    }

    /// Each glyph supplies its source byte index and horizontal advance in drawing order.
    pub fn new(text: &str, glyphs: impl IntoIterator<Item = (usize, f32)>) -> Self {
        Self(VisualLineStorage::Ready(Arc::new(Self::build_geometry(
            text, glyphs,
        ))))
    }

    /// True when implicit direction preserves logical order in every run.
    #[doc(hidden)]
    pub fn is_simple_ltr(text: &str) -> bool {
        use BidiClass::{B, BN, CS, EN, ES, ET, L, NSM, ON, S, WS};
        // These classes stay at level zero in an implicit LTR paragraph.
        // Resolve the full bidi levels for any other class or directional control.
        text.is_ascii()
            || text.chars().all(|ch| {
                ch.is_ascii()
                    || matches!(
                        bidi_class(ch),
                        L | EN | ES | ET | CS | NSM | ON | WS | S | B | BN
                    )
            })
    }

    fn build_geometry(
        text: &str,
        glyphs: impl IntoIterator<Item = (usize, f32)>,
    ) -> VisualLineGeometry {
        let ltr = Self::is_simple_ltr(text);
        let bidi = (!ltr).then(|| BidiInfo::new(text, None));
        let paragraph = bidi.as_ref().and_then(|bidi| bidi.paragraphs.first());
        let rtl = paragraph.is_some_and(|paragraph| paragraph.level.is_rtl());
        let levels = bidi
            .as_ref()
            .zip(paragraph)
            .filter(|(bidi, _)| bidi.has_rtl())
            .map(|(bidi, paragraph)| bidi.reordered_levels(paragraph, paragraph.range.clone()));
        let boundaries = grapheme_boundaries(text);
        let mut cells: Vec<_> = boundaries
            .windows(2)
            .map(|pair| VisualGrapheme {
                bytes: pair[0]..pair[1],
                leading: 0.0,
                trailing: 0.0,
                rtl: levels
                    .as_ref()
                    .and_then(|levels| levels.get(pair[0]))
                    .is_some_and(|level| level.is_rtl()),
            })
            .collect();

        let mut clusters = vec![None; cells.len()];
        let mut pen = 0.0_f32;
        for (byte, advance) in glyphs {
            if byte >= text.len() || !advance.is_finite() {
                continue;
            }
            let next = pen + advance;
            let first = boundaries.partition_point(|&boundary| boundary <= byte) - 1;
            let start = pen.min(next);
            let end = pen.max(next);
            let span = clusters[first].get_or_insert(start..end);
            span.start = span.start.min(start);
            span.end = span.end.max(end);
            pen = next;
        }

        let mut clusters = clusters
            .into_iter()
            .enumerate()
            .filter_map(|(index, span)| span.map(|span| (index, span)))
            .peekable();
        if let Some(&(first, ref span)) = clusters.peek() {
            let x = if cells[first].rtl {
                span.end
            } else {
                span.start
            };
            for cell in &mut cells[..first] {
                cell.leading = x;
                cell.trailing = x;
            }
        }
        let cell_count = cells.len();
        while let Some((start, span)) = clusters.next() {
            let end = clusters.peek().map_or(cell_count, |(start, _)| *start);
            let count = (end - start) as f32;
            let rtl = cells[start].rtl;
            let (first, last) = if rtl {
                (span.end, span.start)
            } else {
                (span.start, span.end)
            };
            // Shapers can emit one cluster for several graphemes, as with ligatures.
            // Interpolate its internal stops without changing the measured cluster edges.
            let x = |index: usize| first + (last - first) * (index as f32 / count);
            for (index, cell) in cells[start..end].iter_mut().enumerate() {
                cell.leading = x(index);
                cell.trailing = x(index + 1);
                cell.rtl = rtl;
            }
        }
        let mut visual = Vec::with_capacity(cells.len());
        visual.extend(
            cells
                .iter()
                .enumerate()
                .filter_map(|(index, cell)| (cell.leading != cell.trailing).then_some(index)),
        );
        visual.sort_by(|&left, &right| {
            cells[left]
                .span()
                .start
                .total_cmp(&cells[right].span().start)
        });
        VisualLineGeometry {
            cells,
            visual,
            expanded: Vec::new(),
            width: pen.max(0.0),
            rtl,
        }
    }

    /// Apply extra advances in visual order. All hit testing, selection
    /// shapes and IME rectangles observe these same adjusted cluster edges.
    pub(super) fn justify(&mut self, text: &str, target: f32) -> bool {
        let spare = target - self.width();
        if !spare.is_finite() || spare < 0.01 {
            return false;
        }
        let gaps = super::paragraph_layout::gaps(text);
        if gaps.is_empty() {
            return false;
        }
        let mut ready = self.geometry().clone();
        let advance = spare / gaps.len() as f32;
        let mut shift = 0.;
        for index in &ready.visual {
            let cell = &mut ready.cells[*index];
            let slot = gaps
                .binary_search_by_key(&cell.bytes.start, |r| r.start)
                .is_ok();
            let add = if slot { advance } else { 0. };
            cell.leading += shift + if cell.rtl { add } else { 0. };
            cell.trailing += shift + if cell.rtl { 0. } else { add };
            shift += add;
        }
        ready.width += shift;
        ready.expanded = gaps;
        self.0 = VisualLineStorage::Ready(Arc::new(ready));
        true
    }

    /// A shaped substring can be painted in one call until an expanded
    /// advance or a bidi boundary breaks its visual continuity.
    #[doc(hidden)]
    pub fn paint_runs(
        &self,
        range: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, Range<f32>)> + '_ {
        let cells = self.graphemes();
        let mut i = cells.partition_point(|g| g.bytes.end <= range.start);
        let end = cells.partition_point(|g| g.bytes.start < range.end);
        std::iter::from_fn(move || {
            if i >= end {
                return None;
            }
            let first = &cells[i];
            i += 1;
            while i < end
                && !self.expanded_at(cells[i].bytes.start)
                && !self.expanded_at(cells[i - 1].bytes.start)
                && cells[i].rtl == cells[i - 1].rtl
                && (cells[i].leading - cells[i - 1].trailing).abs() < 0.01
            {
                i += 1;
            }
            let last = &cells[i - 1];
            Some((
                first.bytes.start..last.bytes.end,
                first.leading.min(last.trailing)..first.leading.max(last.trailing),
            ))
        })
    }

    fn expanded_at(&self, offset: usize) -> bool {
        self.geometry()
            .expanded
            .binary_search_by_key(&offset, |r| r.start)
            .is_ok()
    }

    pub fn width(&self) -> f32 {
        match &self.0 {
            VisualLineStorage::Ready(geometry) => geometry.width,
            VisualLineStorage::Deferred(line) => line.width,
        }
    }
    pub fn is_rtl(&self) -> bool {
        match &self.0 {
            VisualLineStorage::Ready(g) => g.rtl,
            VisualLineStorage::Deferred(line) => {
                if let Some(g) = line.geometry.get() {
                    return g.rtl;
                }
                // A direction query for alignment must not expand every
                // offscreen paragraph into grapheme and caret arrays.
                !Self::is_simple_ltr(&line.text)
                    && BidiInfo::new(&line.text, None)
                        .paragraphs
                        .first()
                        .is_some_and(|p| p.level.is_rtl())
            }
        }
    }
    pub fn graphemes(&self) -> &[VisualGrapheme] {
        &self.geometry().cells
    }

    pub fn caret_x(&self, position: TextPosition) -> f32 {
        let cells = &self.geometry().cells;
        let index = cells.partition_point(|cell| cell.bytes.start < position.offset);
        if let Some(cell) = index
            .checked_sub(1)
            .and_then(|previous| cells.get(previous))
            && (position.trailing || index == cells.len() || position.offset < cell.bytes.end)
        {
            cell.trailing
        } else {
            cells.get(index).map_or(0.0, |cell| cell.leading)
        }
    }

    pub fn hit(&self, x: f32) -> TextPosition {
        let geometry = self.geometry();
        let index = geometry
            .visual
            .partition_point(|&index| geometry.cells[index].span().end <= x);
        let Some(&index) = geometry
            .visual
            .get(index)
            .or_else(|| geometry.visual.last())
        else {
            return TextPosition::default();
        };
        let cell = &geometry.cells[index];
        cell.edge(x > cell.leading.midpoint(cell.trailing))
    }

    pub fn edge(&self, right: bool) -> TextPosition {
        self.hit(if right {
            f32::INFINITY
        } else {
            f32::NEG_INFINITY
        })
    }

    fn step_index(&self, position: TextPosition, right: bool) -> Option<usize> {
        let geometry = self.geometry();
        let x = self.caret_x(position);
        let index = if right {
            geometry
                .visual
                .partition_point(|&index| geometry.cells[index].span().end <= x + 0.001)
        } else {
            geometry
                .visual
                .partition_point(|&index| geometry.cells[index].span().start < x - 0.001)
                .checked_sub(1)?
        };
        (index < geometry.visual.len()).then_some(index)
    }

    pub fn step(&self, position: TextPosition, right: bool) -> Option<TextPosition> {
        let geometry = self.geometry();
        self.step_index(position, right)
            .map(|index| geometry.cells[geometry.visual[index]].edge(right))
    }

    /// Seek the edge of the next Unicode word in visual order.
    pub fn word_step(
        &self,
        text: &str,
        position: TextPosition,
        right: bool,
    ) -> Option<TextPosition> {
        let geometry = self.geometry();
        let start = self.step_index(position, right)?;
        let words: Vec<_> = word_ranges(text).collect();
        let mut chosen = None;
        let mut end = None;
        let indices = std::iter::successors(Some(start), |&index| {
            if right {
                (index + 1 < geometry.visual.len()).then_some(index + 1)
            } else {
                index.checked_sub(1)
            }
        });
        for index in indices {
            let cell = &geometry.cells[geometry.visual[index]];
            let slot = words.partition_point(|word| word.end <= cell.bytes.start);
            let word = words.get(slot).filter(|word| word.start < cell.bytes.end);
            if chosen.is_some() && word.map(|_| slot) != chosen {
                break;
            }
            chosen = word.map(|_| slot);
            end = Some(cell.edge(right));
        }
        end
    }

    fn selected(&self, bytes: Range<usize>) -> impl DoubleEndedIterator<Item = &VisualGrapheme> {
        let geometry = self.geometry();
        geometry
            .visual
            .iter()
            .map(|&index| &geometry.cells[index])
            .filter(move |cell| {
                !bytes.is_empty() && bytes.start < cell.bytes.end && cell.bytes.start < bytes.end
            })
    }

    pub fn selection_edge(&self, bytes: Range<usize>, right: bool) -> Option<TextPosition> {
        if bytes.is_empty() {
            return None;
        }
        let mut selected = self.selected(bytes);
        let cell = if right {
            selected.next_back()
        } else {
            selected.next()
        }?;
        Some(cell.edge(right))
    }

    pub fn selection_spans(&self, bytes: Range<usize>) -> Vec<Range<f32>> {
        let mut spans: Vec<Range<f32>> = Vec::new();
        if bytes.is_empty() {
            return spans;
        }
        for cell in self.selected(bytes) {
            let span = cell.span();
            if let Some(last) = spans.last_mut()
                && span.start <= last.end + 0.001
            {
                last.end = last.end.max(span.end);
            } else {
                spans.push(span);
            }
        }
        spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_advances_prove_every_source_offset_before_omitting_indices() {
        for text in ["", "plain", "a\u{301}b", "🌊北岸 👩‍💻", "12 שלום"] {
            let sequential = text
                .char_indices()
                .map(|(i, _)| (i, 2.25))
                .collect::<Vec<_>>();
            let mut duplicate = sequential.clone();
            duplicate.insert(0, (0, 0.5));
            let mut reordered = sequential.clone();
            reordered.reverse();
            for glyphs in [sequential.clone(), duplicate, reordered] {
                let line = VisualTextLine::deferred(text, glyphs.clone());
                let VisualLineStorage::Deferred(d) = &line.0 else {
                    panic!()
                };
                assert_eq!(
                    matches!(d.glyphs, Advances::Sequential(_)),
                    glyphs == sequential
                );
                assert!(d.geometry.get().is_none());
                let stored = SavedLine::from_line(&line, text, 4096).unwrap();
                assert!(d.geometry.get().is_none());
                let reactivated = stored.restore(text);
                let ready = VisualTextLine::new(text, glyphs);
                assert_eq!(reactivated, ready);
                assert_eq!(reactivated.width(), line.width());
                for i in 0..25 {
                    assert_eq!(reactivated.hit(i as f32), ready.hit(i as f32));
                }
            }
        }
    }

    #[test]
    fn inactive_advances_rebuild_exact_carets_without_retaining_a_geometry_table() {
        let text = "e\u{301}𐐨 👩‍💻 مرحبا";
        let mut glyphs = text
            .char_indices()
            .map(|(byte, _)| (byte, 3.125))
            .collect::<Vec<_>>();
        glyphs.extend([(0, 2.), (usize::MAX, 180.), (0, f32::NAN)]);
        let active = VisualTextLine::deferred(text, glyphs);
        let bytes = active.allocated_bytes();
        let mut position = active.hit(10.);
        assert!(SavedLine::from_line(&active, text, 1).is_none());
        let unmodified = SavedLine::from_line(&active, "unrelated", usize::MAX).unwrap();
        assert_eq!(unmodified.restore("other"), active);
        let retained = SavedLine::from_line(&active, text, bytes).unwrap();
        assert!(retained.allocated_bytes() < bytes);
        let restored = retained.restore(text);
        assert_eq!(restored.width(), active.width());
        assert_eq!(restored.graphemes(), active.graphemes());
        assert_eq!(restored.hit(10.), position);
        position.trailing = !position.trailing;
        assert_eq!(restored.caret_x(position), active.caret_x(position));
        assert_eq!(
            restored.selection_spans(0..text.len()),
            active.selection_spans(0..text.len())
        );
    }

    #[test]
    fn deferred_visual_line_resolves_on_first_selection_query() {
        let glyphs = [0, 3, 1, 5].map(|index| (index, 10.0));
        let deferred = VisualTextLine::deferred("aאבb", glyphs);
        let same = VisualTextLine::deferred("aאבb", glyphs);
        let VisualLineStorage::Deferred(line) = &deferred.0 else {
            panic!("expected deferred geometry");
        };
        assert_eq!(deferred, same);
        assert_eq!(deferred.width(), 40.);
        assert!(deferred.allocated_bytes() > std::mem::size_of::<VisualTextLine>());
        assert!(line.geometry.get().is_none());
        let eager = VisualTextLine::new("aאבb", glyphs);
        assert_eq!(deferred.hit(22.0), eager.hit(22.0));
        assert_eq!(deferred.selection_spans(0..3), eager.selection_spans(0..3));
        assert!(line.geometry.get().is_some());
        assert_eq!(deferred, eager);
    }

    #[test]
    fn words_follow_shaped_order_across_a_bidirectional_run() {
        let text = "foo אבג baz";
        let line = VisualTextLine::new(
            text,
            [0, 1, 2, 3, 8, 6, 4, 10, 11, 12, 13].map(|index| (index, 10.0)),
        );
        let start = TextPosition {
            offset: 3,
            trailing: true,
        };
        let position = line.word_step(text, start, true).unwrap();
        assert_eq!(
            position,
            TextPosition {
                offset: 4,
                trailing: false
            }
        );
        assert_eq!(line.caret_x(position), 70.0);
        let position = line.word_step(text, position, true).unwrap();
        assert_eq!(position.offset, text.len());
        let position = line.word_step(text, position, false).unwrap();
        assert_eq!(position.offset, 11);
        let position = line.word_step(text, position, false).unwrap();
        assert_eq!(
            position,
            TextPosition {
                offset: 10,
                trailing: true
            }
        );
        assert_eq!(line.caret_x(position), 40.0);
    }

    #[test]
    fn mixed_runs_keep_distinct_caret_edges_and_split_logical_selections() {
        let line = VisualTextLine::new("aאבb", [0, 3, 1, 5].map(|index| (index, 10.0)));
        let before = TextPosition {
            offset: 1,
            trailing: true,
        };
        let after = TextPosition {
            offset: 1,
            trailing: false,
        };
        assert_eq!(line.caret_x(before), 10.0);
        assert_eq!(line.caret_x(after), 30.0);
        assert_eq!(
            line.hit(22.0),
            TextPosition {
                offset: 3,
                trailing: true
            }
        );
        assert_eq!(
            line.step(before, true),
            Some(TextPosition {
                offset: 3,
                trailing: false
            })
        );
        assert_eq!(line.selection_spans(0..3), [0.0..10.0, 20.0..30.0]);
    }

    #[test]
    fn ligatures_and_combining_marks_preserve_grapheme_boundaries() {
        let line = VisualTextLine::new("fi", [(0, 12.0)]);
        assert_eq!(line.hit(6.0).offset, 1);
        let line = VisualTextLine::new("a\u{301}b", [(0, 8.0), (1, 0.0), (3, 8.0)]);
        assert_eq!(line.hit(7.0).offset, 3);
        assert_eq!(line.selection_spans(0..3), [0.0..8.0]);
        let mixed = VisualTextLine::new(
            "中a\u{301}12",
            [(0, 9.0), (3, 5.0), (4, 0.0), (6, 6.0), (7, 6.0)],
        );
        assert_eq!(mixed.selection_spans(3..6), [9.0..14.0]);
        assert_eq!(mixed.width(), 26.0);
    }
}
