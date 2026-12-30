use crate::StyledFragment;
use std::{
    cmp::Ordering,
    fmt,
    ops::{Deref, DerefMut, Range},
    slice,
    sync::{Arc, OnceLock},
};

/// Shaped text fragments in visual order.
///
/// A slice can be requested through dereferencing. Retained paragraphs can
/// also be traversed directly with their placement offsets.
#[derive(Clone)]
pub struct StyledFragments {
    grid: super::table_grid::TableGrid,
    bands: Option<Arc<[crate::ParagraphBand]>>,
    storage: Storage,
    duplicate_ink: Option<DuplicateInk>,
    selection_bounds: Option<Arc<[Option<SelectionBounds>]>>,
    ordered_line_height: Option<f32>,
}

#[derive(Clone)]
pub(crate) struct SelectionBounds {
    pub y: Range<f32>,
    pub source: Range<usize>,
}

#[derive(Clone)]
struct DuplicateInk {
    ranges: Arc<[Range<usize>]>,
    end: usize,
}

#[derive(Clone)]
enum Storage {
    Flat(Vec<StyledFragment>),
    Chunked(Arc<FragmentChunks>),
    Paragraphs(Arc<Paragraphs>),
}

const FRAGMENTS_PER_CHUNK: usize = 256;
const SELECTION_GROUP_SIZE: usize = 256;

struct FragmentChunks {
    // Every chunk except the last is full. Indexed access can skip to the
    // chunk containing a fragment without scanning the preceding chunks.
    chunks: Vec<Arc<Vec<StyledFragment>>>,
    len: usize,
    flat: OnceLock<Vec<StyledFragment>>,
}

impl Clone for FragmentChunks {
    fn clone(&self) -> Self {
        Self {
            chunks: self.chunks.clone(),
            len: self.len,
            flat: OnceLock::new(),
        }
    }
}

struct Paragraphs {
    blocks: Vec<StyledFragmentBlock>,
    len: OnceLock<usize>,
    flat: OnceLock<Vec<StyledFragment>>,
}

/// A reusable group of paragraph-local fragments placed at a document offset.
#[doc(hidden)]
pub struct StyledFragmentBlock {
    content: BlockContent,
    y: f32,
    /// The union of ink and selection bounds, relative to the paragraph.
    ink: Option<[f32; 2]>,
}

enum BlockContent {
    Ready(Arc<Vec<StyledFragment>>, usize),
    Deferred(Arc<dyn StyledFragmentSource>, f32),
}

/// Paragraph geometry created when a consumer reaches the paragraph.
#[doc(hidden)]
pub trait StyledFragmentSource: Send + Sync {
    fn fragments(&self) -> &[StyledFragment];
}

impl StyledFragmentBlock {
    pub fn new(
        fragments: Arc<Vec<StyledFragment>>,
        len: usize,
        y: f32,
        ink: Option<[f32; 2]>,
    ) -> Self {
        let len = len.min(fragments.len());
        Self {
            content: BlockContent::Ready(fragments, len),
            y,
            ink,
        }
    }

    pub fn deferred(
        source: Arc<dyn StyledFragmentSource>,
        y: f32,
        height: f32,
        ink: Option<[f32; 2]>,
    ) -> Self {
        Self {
            content: BlockContent::Deferred(source, height),
            y,
            ink,
        }
    }

    fn fragments(&self) -> &[StyledFragment] {
        match &self.content {
            BlockContent::Ready(fragments, len) => &fragments[..*len],
            BlockContent::Deferred(source, height) => {
                let fragments = source.fragments();
                let end =
                    fragments.partition_point(|fragment| self.y + fragment.bounds.y < *height);
                &fragments[..end]
            }
        }
    }

    fn intersect_y(&self, clip: Option<(f32, f32)>) -> bool {
        self.ink
            .zip(clip)
            .is_none_or(|([top, bottom], (clip_top, clip_bottom))| {
                self.y + bottom >= clip_top && self.y + top <= clip_bottom
            })
    }
}

impl StyledFragments {
    pub(super) fn with_bands(mut self, bands: Vec<crate::ParagraphBand>) -> Self {
        self.bands = (!bands.is_empty()).then(|| bands.into());
        self
    }
    pub fn paragraph_bands(&self) -> &[crate::ParagraphBand] {
        self.bands.as_deref().unwrap_or_default()
    }
    pub(super) fn with_grid(mut self, grid: super::table_grid::TableGrid) -> Self {
        self.grid = grid;
        self
    }
    #[doc(hidden)]
    pub fn table_cells(&self) -> impl Iterator<Item = (crate::Rect, bool)> + '_ {
        self.grid.frames().map(|c| (c.bounds, c.header))
    }
    pub fn table_frames(&self) -> impl Iterator<Item = crate::TableCellFrame<'_>> + '_ {
        self.grid.frames()
    }
    #[doc(hidden)]
    pub fn from_blocks(blocks: Vec<StyledFragmentBlock>) -> Self {
        Self {
            storage: Storage::Paragraphs(Arc::new(Paragraphs {
                blocks,
                len: OnceLock::new(),
                flat: OnceLock::new(),
            })),
            duplicate_ink: None,
            selection_bounds: None,
            grid: Default::default(),
            bands: None,
            ordered_line_height: None,
        }
    }

    pub fn len(&self) -> usize {
        match &self.storage {
            Storage::Flat(fragments) => fragments.len(),
            Storage::Chunked(chunks) => chunks.len,
            Storage::Paragraphs(paragraphs) => *paragraphs.len.get_or_init(|| {
                paragraphs
                    .blocks
                    .iter()
                    .map(|block| block.fragments().len())
                    .sum()
            }),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.placed().next().is_none()
    }

    pub fn capacity(&self) -> usize {
        match &self.storage {
            Storage::Flat(fragments) => fragments.capacity(),
            Storage::Chunked(chunks) => chunks.len + chunks.flat.get().map_or(0, Vec::capacity),
            Storage::Paragraphs(_) => self.len(),
        }
    }

    pub(crate) fn from_replayed_layout(
        fragments: Vec<StyledFragment>,
        ranges: Vec<Range<usize>>,
        line_height: f32,
    ) -> Self {
        let duplicate_ink = (!ranges.is_empty()).then(|| DuplicateInk {
            ranges: ranges.into(),
            end: fragments.len(),
        });
        // LabelPlan places lines in increasing Y order at a common height.
        let ordered_line_height = (line_height.is_finite()
            && line_height >= 0.0
            && fragments.first().is_none_or(|f| f.bounds.y.is_finite())
            && fragments.last().is_none_or(|f| f.bounds.y.is_finite()))
        .then_some(line_height);
        Self {
            storage: Storage::Flat(fragments),
            duplicate_ink,
            selection_bounds: None,
            grid: Default::default(),
            bands: None,
            ordered_line_height,
        }
    }

    #[doc(hidden)]
    pub fn allocated_bytes(&self) -> usize {
        self.capacity() * std::mem::size_of::<StyledFragment>()
            + self.grid.allocated_bytes()
            + std::mem::size_of_val(self.paragraph_bands())
            + self
                .duplicate_ink
                .as_ref()
                .map_or(0, |ink| std::mem::size_of_val(&*ink.ranges))
            + self
                .selection_bounds
                .as_deref()
                .map_or(0, std::mem::size_of_val)
    }

    /// A full ink scan can measure one representative for each repeated run.
    #[doc(hidden)]
    pub fn ink_representatives(&self) -> Option<impl Iterator<Item = &StyledFragment> + Clone> {
        let duplicates = self.duplicate_ink.as_ref()?;
        let len = self.len();
        let ranges = duplicates
            .ranges
            .iter()
            .take_while(|range| range.start < duplicates.end)
            .map(|range| range.start..range.end.min(duplicates.end))
            .chain(std::iter::once(len..len))
            .scan(0, |next, duplicate| {
                let kept = *next..duplicate.start;
                *next = duplicate.end;
                Some(kept)
            });
        Some(ranges.flat_map(|range| self.iter_range(range)))
    }

    pub(crate) fn replace_tail(&self, prefix: usize, tail: Vec<StyledFragment>) -> Self {
        let duplicate_ink = self.duplicate_ink.as_ref().and_then(|old| {
            // Every omitted run has a representative earlier in the plan.
            let end = old.end.min(prefix);
            (old.ranges.first()?.start < end).then(|| DuplicateInk {
                ranges: old.ranges.clone(),
                end,
            })
        });
        let ordered_line_height = self.ordered_line_height.and_then(|height| {
            let mut previous = if let Some(last) = prefix.checked_sub(1) {
                self.iter_range(last..prefix).next()?.bounds.y
            } else {
                f32::NEG_INFINITY
            };
            let ordered = tail.iter().all(|fragment| {
                let y = fragment.bounds.y;
                let ordered = y.is_finite() && y >= previous && fragment.bounds.height == height;
                previous = y;
                ordered
            });
            ordered.then_some(height)
        });
        if prefix < FRAGMENTS_PER_CHUNK {
            let mut fragments = Vec::with_capacity(prefix + tail.len());
            fragments.extend(self.iter_range(0..prefix).cloned());
            fragments.extend(tail);
            return Self {
                storage: Storage::Flat(fragments),
                duplicate_ink,
                selection_bounds: None,
                grid: Default::default(),
                bands: None,
                ordered_line_height,
            };
        }

        let len = prefix + tail.len();
        let retained = prefix / FRAGMENTS_PER_CHUNK;
        let boundary = retained * FRAGMENTS_PER_CHUNK;
        let mut chunks = match &self.storage {
            Storage::Chunked(old) => old.chunks[..retained].to_vec(),
            _ => self.as_slice()[..boundary]
                .chunks_exact(FRAGMENTS_PER_CHUNK)
                .map(|chunk| Arc::new(chunk.to_vec()))
                .collect(),
        };
        // Copy only the prefix that shares a chunk with the replacement.
        // Published layouts can still use the old tail and its selection data.
        let mut replacement = self.iter_range(boundary..prefix).cloned().chain(tail);
        loop {
            let chunk: Vec<_> = replacement.by_ref().take(FRAGMENTS_PER_CHUNK).collect();
            if chunk.is_empty() {
                break;
            }
            chunks.push(Arc::new(chunk));
        }
        let mut result = Self {
            storage: Storage::Chunked(Arc::new(FragmentChunks {
                chunks,
                len,
                flat: OnceLock::new(),
            })),
            duplicate_ink,
            selection_bounds: self.selection_bounds.clone(),
            grid: Default::default(),
            bands: None,
            ordered_line_height,
        };
        if result.selection_bounds.is_some() {
            result.update_selection_bounds(prefix);
        }
        result
    }

    pub(crate) fn update_selection_bounds(&mut self, changed: usize) {
        let len = self.len();
        if len < 2 * SELECTION_GROUP_SIZE {
            self.selection_bounds = None;
            return;
        }

        let groups = len.div_ceil(SELECTION_GROUP_SIZE);
        let old = self.selection_bounds.as_deref().unwrap_or_default();
        let retained = (changed / SELECTION_GROUP_SIZE).min(old.len());
        let mut bounds = Vec::with_capacity(groups);
        bounds.extend_from_slice(&old[..retained]);
        for group in retained..groups {
            let first = group * SELECTION_GROUP_SIZE;
            let Ok(union) =
                self.selection_group_bounds(first..(first + SELECTION_GROUP_SIZE).min(len))
            else {
                self.selection_bounds = None;
                return;
            };
            bounds.push(union);
        }
        self.selection_bounds = Some(bounds.into());
    }

    fn selection_group_bounds(&self, range: Range<usize>) -> Result<Option<SelectionBounds>, ()> {
        let mut union: Option<SelectionBounds> = None;
        for fragment in self.iter_range(range) {
            let Some((_, source, _)) = fragment.selection_geometry() else {
                if fragment.visual().is_some() {
                    return Err(());
                }
                continue;
            };
            let top = fragment.bounds.y;
            let bottom = top + fragment.bounds.height;
            if !top.is_finite() || !bottom.is_finite() || bottom < top {
                return Err(());
            }
            match &mut union {
                Some(bounds) => {
                    bounds.y.start = bounds.y.start.min(top);
                    bounds.y.end = bounds.y.end.max(bottom);
                    bounds.source.start = bounds.source.start.min(source.start);
                    bounds.source.end = bounds.source.end.max(source.end);
                }
                None => {
                    union = Some(SelectionBounds {
                        y: top..bottom,
                        source,
                    });
                }
            }
        }
        Ok(union)
    }

    /// The closest group by its bounds gives a quick upper bound on the best
    /// fragment distance. Check every group that can still tie or beat it.
    pub(crate) fn closest_selection<S>(
        &self,
        bound: impl Fn(&SelectionBounds) -> S,
        score: impl Fn(&StyledFragment, f32) -> Option<S>,
        compare: impl Fn(&S, &S) -> Ordering,
    ) -> Option<(usize, &StyledFragment, f32)> {
        let Some(bounds) = &self.selection_bounds else {
            return self
                .placed()
                .enumerate()
                .filter_map(|(index, (fragment, y))| {
                    Some(((index, fragment, y), score(fragment, y)?))
                })
                .min_by(|(_, left), (_, right)| compare(left, right))
                .map(|(entry, _)| entry);
        };

        let groups = bounds
            .iter()
            .enumerate()
            .filter_map(|(group, bounds)| Some((group, bound(bounds.as_ref()?))));
        let first = groups
            .clone()
            .min_by(|(_, left), (_, right)| compare(left, right))?;
        let nearest = first.0;
        let len = self.len();
        let mut best: Option<((usize, &StyledFragment, f32), S)> = None;
        for (group, lower) in
            std::iter::once(first).chain(groups.filter(|(group, _)| *group != nearest))
        {
            if best
                .as_ref()
                .is_some_and(|(_, upper)| compare(&lower, upper).is_gt())
            {
                continue;
            }
            let start = group * SELECTION_GROUP_SIZE;
            for (offset, fragment) in self
                .iter_range(start..(start + SELECTION_GROUP_SIZE).min(len))
                .enumerate()
            {
                let index = start + offset;
                let Some(score) = score(fragment, 0.0) else {
                    continue;
                };
                if best.as_ref().is_none_or(|((previous, _, _), upper)| {
                    compare(&score, upper)
                        .then_with(|| index.cmp(previous))
                        .is_lt()
                }) {
                    best = Some(((index, fragment, 0.0), score));
                }
            }
        }
        best.map(|(entry, _)| entry)
    }

    pub(crate) fn adjacent_selection(
        &self,
        index: usize,
        right: bool,
    ) -> Option<(&StyledFragment, f32)> {
        if matches!(self.storage, Storage::Paragraphs(_)) {
            return if right {
                self.placed()
                    .skip(index + 1)
                    .find(|(fragment, _)| fragment.visual().is_some())
            } else {
                self.placed()
                    .rev()
                    .skip(self.len() - index)
                    .find(|(fragment, _)| fragment.visual().is_some())
            };
        }
        let adjacent = if right {
            self.iter_range(index + 1..self.len())
                .find(|fragment| fragment.visual().is_some())
        } else {
            self.iter_range(0..index)
                .rev()
                .find(|fragment| fragment.visual().is_some())
        }?;
        Some((adjacent, 0.0))
    }

    pub(crate) fn align_horizontally(&mut self, mut offset: impl FnMut(f32, Option<usize>) -> f32) {
        let selection_bounds = self.selection_bounds.take();
        let ordered_line_height = self.ordered_line_height;
        for line in self.chunk_by_mut(|left, right| left.bounds.y == right.bounds.y) {
            let first = line[0].bounds.x;
            let last = line[line.len() - 1].bounds;
            let source = line
                .iter()
                .find_map(|part| part.source_span().0.map(|range| range.start));
            let shift = offset(last.x + last.width - first, source) - first;
            for fragment in line {
                fragment.bounds.x += shift;
            }
        }
        self.selection_bounds = selection_bounds;
        self.ordered_line_height = ordered_line_height;
    }

    /// Find fragments whose layout bounds can contribute to visible link regions.
    pub(crate) fn link_candidates(
        &self,
        origin_y: f32,
        top: f32,
        bottom: f32,
    ) -> impl Iterator<Item = (&StyledFragment, f32)> {
        let range = if let Some(height) = self.ordered_line_height
            && self.len() >= 32
            && origin_y.is_finite()
            && top <= bottom
        {
            // Keep the same additions as the final clip test. Subtracting
            // the origin from the clip can round differently at a boundary.
            let y = |fragment: &StyledFragment| origin_y + (fragment.bounds.y + 0.0);
            let first = self.partition_point(|fragment| y(fragment) + height < top);
            let end = self.partition_point(|fragment| y(fragment) <= bottom);
            Some(first..end)
        } else {
            None
        };
        let unindexed = range
            .is_none()
            .then(|| self.placed_in_y_range(Some((top - origin_y, bottom - origin_y))));
        range
            .map(|range| self.iter_range(range))
            .into_iter()
            .flatten()
            .map(|fragment| (fragment, 0.0))
            .chain(unindexed.into_iter().flatten())
    }

    /// Iterates a range in document coordinates without flattening an indexed layout.
    #[doc(hidden)]
    pub fn iter_range(
        &self,
        range: Range<usize>,
    ) -> impl DoubleEndedIterator<Item = &StyledFragment> + Clone {
        let (flat, chunks, start, end) = match &self.storage {
            Storage::Chunked(storage) => {
                assert!(range.start <= range.end && range.end <= storage.len);
                let first = range.start / FRAGMENTS_PER_CHUNK;
                let end_chunk = range.end.div_ceil(FRAGMENTS_PER_CHUNK);
                let origin = first * FRAGMENTS_PER_CHUNK;
                (
                    &[][..],
                    &storage.chunks[first..end_chunk],
                    range.start - origin,
                    range.end - origin,
                )
            }
            _ => (&self.as_slice()[range], &[][..], 0, 0),
        };
        flat.iter()
            .chain(chunks.iter().enumerate().flat_map(move |(index, chunk)| {
                let origin = index * FRAGMENTS_PER_CHUNK;
                let first = start.saturating_sub(origin);
                let last = end.saturating_sub(origin).min(chunk.len());
                chunk[first..last].iter()
            }))
    }

    // Only assign caret geometry here. The text, decoration and positions
    // still back the placement bounds and duplicate ink information.
    pub(crate) fn selection_fragments_mut(
        &mut self,
        start: usize,
    ) -> impl Iterator<Item = &mut StyledFragment> {
        if matches!(self.storage, Storage::Paragraphs(_)) {
            self.storage = Storage::Flat(self.as_slice().to_vec());
        }
        let (flat, chunks, skip) = match &mut self.storage {
            Storage::Flat(fragments) => (&mut fragments[start..], &mut [][..], 0),
            Storage::Chunked(storage) => {
                assert!(start <= storage.len);
                let storage = Arc::make_mut(storage);
                storage.flat.take();
                let first = start / FRAGMENTS_PER_CHUNK;
                (
                    &mut [][..],
                    &mut storage.chunks[first..],
                    start % FRAGMENTS_PER_CHUNK,
                )
            }
            Storage::Paragraphs(_) => unreachable!(),
        };
        flat.iter_mut().chain(
            chunks
                .iter_mut()
                .flat_map(|chunk| Arc::make_mut(chunk).iter_mut())
                .skip(skip),
        )
    }

    /// Finds the first fragment for which a monotone predicate is false.
    #[doc(hidden)]
    pub fn partition_point(&self, mut predicate: impl FnMut(&StyledFragment) -> bool) -> usize {
        let Storage::Chunked(storage) = &self.storage else {
            return self.as_slice().partition_point(predicate);
        };
        let index = storage
            .chunks
            .partition_point(|chunk| chunk.last().is_some_and(&mut predicate));
        storage.chunks.get(index).map_or(storage.len, |chunk| {
            index * FRAGMENTS_PER_CHUNK + chunk.partition_point(predicate)
        })
    }

    /// Reports whether the first fragment carries positioned glyph geometry.
    #[doc(hidden)]
    pub fn has_shaped_runs(&self) -> bool {
        match &self.storage {
            Storage::Flat(fragments) => fragments
                .first()
                .is_some_and(|fragment| fragment.shaped_run().is_some()),
            Storage::Chunked(chunks) => chunks
                .chunks
                .first()
                .and_then(|chunk| chunk.first())
                .is_some_and(|fragment| fragment.shaped_run().is_some()),
            Storage::Paragraphs(paragraphs) => {
                match paragraphs.blocks.first().map(|block| &block.content) {
                    Some(BlockContent::Deferred(..)) => true,
                    Some(BlockContent::Ready(..)) => self
                        .placed()
                        .next()
                        .is_some_and(|(fragment, _)| fragment.shaped_run().is_some()),
                    None => false,
                }
            }
        }
    }

    /// Iterates paragraph-local fragments and their document Y offsets.
    pub fn placed(&self) -> impl DoubleEndedIterator<Item = (&StyledFragment, f32)> {
        self.placed_in_y_range(None)
    }

    /// Restricts traversal to paragraphs with ink or selection inside the range.
    #[doc(hidden)]
    pub fn placed_in_y_range(
        &self,
        clip: Option<(f32, f32)>,
    ) -> impl DoubleEndedIterator<Item = (&StyledFragment, f32)> {
        let (flat, chunks, blocks) = match &self.storage {
            Storage::Flat(fragments) => (fragments.as_slice(), &[][..], &[][..]),
            Storage::Chunked(storage) => (&[][..], storage.chunks.as_slice(), &[][..]),
            Storage::Paragraphs(paragraphs) => (&[][..], &[][..], paragraphs.blocks.as_slice()),
        };
        flat.iter()
            .chain(chunks.iter().flat_map(|chunk| chunk.iter()))
            .map(|fragment| (fragment, 0.0))
            .chain(
                blocks
                    .iter()
                    .filter(move |block| block.intersect_y(clip))
                    .flat_map(|block| block.fragments().iter().map(|fragment| (fragment, block.y))),
            )
    }

    pub fn as_slice(&self) -> &[StyledFragment] {
        self.as_vec().as_slice()
    }

    fn as_vec(&self) -> &Vec<StyledFragment> {
        match &self.storage {
            Storage::Flat(fragments) => fragments,
            Storage::Chunked(storage) => storage.flat.get_or_init(|| {
                let mut flat = Vec::with_capacity(storage.len);
                flat.extend(
                    storage
                        .chunks
                        .iter()
                        .flat_map(|chunk| chunk.iter().cloned()),
                );
                flat
            }),
            Storage::Paragraphs(paragraphs) => paragraphs.flat.get_or_init(|| {
                let mut flat = Vec::with_capacity(self.len());
                flat.extend(self.placed().map(|(fragment, y)| {
                    let mut fragment = fragment.clone();
                    fragment.bounds.y += y;
                    fragment
                }));
                flat
            }),
        }
    }

    pub(crate) fn into_vec(self) -> Vec<StyledFragment> {
        match self.storage {
            Storage::Flat(fragments) => fragments,
            Storage::Chunked(_) | Storage::Paragraphs(_) => self.as_slice().to_vec(),
        }
    }
}

impl From<Vec<StyledFragment>> for StyledFragments {
    fn from(fragments: Vec<StyledFragment>) -> Self {
        Self {
            storage: Storage::Flat(fragments),
            duplicate_ink: None,
            selection_bounds: None,
            grid: Default::default(),
            bands: None,
            ordered_line_height: None,
        }
    }
}

impl Default for StyledFragments {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl Deref for StyledFragments {
    type Target = Vec<StyledFragment>;

    fn deref(&self) -> &Self::Target {
        self.as_vec()
    }
}

impl DerefMut for StyledFragments {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.duplicate_ink = None;
        self.selection_bounds = None;
        self.ordered_line_height = None;
        if !matches!(self.storage, Storage::Flat(_)) {
            self.storage = Storage::Flat(self.as_slice().to_vec());
        }
        match &mut self.storage {
            Storage::Flat(fragments) => fragments,
            Storage::Chunked(_) | Storage::Paragraphs(_) => unreachable!(),
        }
    }
}

impl fmt::Debug for StyledFragments {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(formatter)
    }
}

impl PartialEq for StyledFragments {
    fn eq(&self, other: &Self) -> bool {
        if self.grid != other.grid || self.bands != other.bands {
            return false;
        }
        if let (Storage::Flat(left), Storage::Flat(right)) = (&self.storage, &other.storage) {
            return left == right;
        }
        if let (Storage::Paragraphs(left), Storage::Paragraphs(right)) =
            (&self.storage, &other.storage)
            && Arc::ptr_eq(left, right)
        {
            return true;
        }
        let mut left = self.placed();
        let mut right = other.placed();
        loop {
            match (left.next(), right.next()) {
                (None, None) => return true,
                (Some((left, y)), Some((right, other_y))) if left.eq_placed(y, right, other_y) => {}
                _ => return false,
            }
        }
    }
}

impl<'a> IntoIterator for &'a StyledFragments {
    type Item = &'a StyledFragment;
    type IntoIter = slice::Iter<'a, StyledFragment>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl<'a> IntoIterator for &'a mut StyledFragments {
    type Item = &'a mut StyledFragment;
    type IntoIter = slice::IterMut<'a, StyledFragment>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl IntoIterator for StyledFragments {
    type Item = StyledFragment;
    type IntoIter = std::vec::IntoIter<StyledFragment>;

    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Size, StyledTextLayout};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use xrack_runtime::{Node, StyledText};

    #[test]
    fn appended_fragments_share_complete_chunks_and_keep_old_layouts() {
        let mut node = Node::new("StyledText", None);
        let document = StyledText::from_plain_text("text");
        node.properties.insert("text", document.clone().into());
        let plan =
            StyledTextLayout::new(&node, &document, Size::new(80.0, 40.0), 12.0, |_, _| 24.0);
        let template = &plan.fragments[0];
        let at = |y| {
            let mut fragment = template.clone();
            fragment.bounds.y = y as f32;
            fragment
        };
        let count = 2 * FRAGMENTS_PER_CHUNK;
        let flat: StyledFragments = (0..count).map(at).collect::<Vec<_>>().into();
        let previous = flat.replace_tail(count, (count..count + 3).map(at).collect());
        let mut next = previous.replace_tail(count + 1, vec![at(count + 4)]);

        assert!(std::ptr::eq(
            previous.iter_range(0..1).next().unwrap(),
            next.iter_range(0..1).next().unwrap(),
        ));
        assert_eq!(
            next.partition_point(|fragment| fragment.bounds.y < count as f32),
            count
        );
        assert_eq!(
            next.iter_range(count - 1..count + 2)
                .rev()
                .map(|f| f.bounds.y as usize)
                .collect::<Vec<_>>(),
            [count + 4, count, count - 1]
        );
        assert_eq!(next.iter_range(next.len()..next.len()).count(), 0);

        // Keep a previously flattened snapshot around while updating the
        // selection geometry of only the new tail.
        let snapshot = next.clone();
        assert_eq!(snapshot[count + 1].bounds.y, (count + 4) as f32);
        for fragment in next.selection_fragments_mut(count + 1) {
            fragment.bounds.y += 2.0;
        }
        assert_eq!(next[count + 1].bounds.y, (count + 6) as f32);
        assert_eq!(snapshot[count + 1].bounds.y, (count + 4) as f32);
        assert_eq!(previous[count + 1].bounds.y, (count + 1) as f32);
    }

    #[test]
    fn link_candidate_range_matches_clipping_after_append_and_geometry_edits() {
        let document =
            StyledText::from_markdown(&"prefix [link](route) suffix\n\n".repeat(325)).unwrap();
        let mut node = Node::new("StyledText", None);
        node.properties.insert("text", document.clone().into());
        let plan = StyledTextLayout::new(
            &node,
            &document,
            Size::new(180.0, f32::INFINITY),
            13.0,
            |text, _| text.len() as f32 * 7.0,
        );
        let fragments = &plan.fragments;
        let seam = 2 * FRAGMENTS_PER_CHUNK;
        assert!(fragments.len() > seam + 2);
        let mut tail: Vec<_> = fragments.iter_range(seam..seam + 2).cloned().collect();
        let updated = fragments.replace_tail(seam, tail.clone());
        tail[0].bounds.y -= 40.0;
        let unordered = fragments.replace_tail(seam, tail);
        let mut edited = fragments.clone();
        edited[0].bounds.y = fragments[seam].bounds.y;

        let origin = -fragments[seam].bounds.y - 0.25;
        let edge = origin + fragments[seam].bounds.y + fragments[seam].bounds.height;
        for (layout, indexed) in [
            (fragments, true),
            (&updated, true),
            (&unordered, false),
            (&edited, false),
        ] {
            for (top, bottom) in [
                (0.0, 60.0),
                (edge, edge),
                (edge.next_up(), edge + 60.0),
                (100_000.0, 101_000.0),
            ] {
                let visible = |(fragment, offset): &(&StyledFragment, f32)| {
                    let y = origin + (fragment.bounds.y + offset);
                    y <= bottom && y + fragment.bounds.height >= top
                };
                let expected: Vec<_> = layout.placed().filter(visible).collect();
                let candidates: Vec<_> = layout.link_candidates(origin, top, bottom).collect();
                assert_eq!(
                    candidates.len(),
                    if indexed {
                        expected.len()
                    } else {
                        layout.len()
                    }
                );
                let found: Vec<_> = candidates.into_iter().filter(visible).collect();
                assert_eq!(found, expected);
            }
        }
    }

    #[test]
    fn paragraph_placement_and_slice_edits_keep_earlier_snapshots_independent() {
        let mut node = Node::new("StyledText", None);
        let document = StyledText::from_plain_text("first");
        node.properties.insert("text", document.clone().into());
        let plan =
            StyledTextLayout::new(&node, &document, Size::new(80.0, 40.0), 12.0, |_, _| 24.0);
        let fragments = Arc::new(plan.fragments.into_vec());
        let height = fragments[0].bounds.height;
        let blocks = StyledFragments::from_blocks(vec![
            StyledFragmentBlock::new(fragments.clone(), 1, 12.0, Some([0.0, height])),
            StyledFragmentBlock::new(fragments.clone(), 1, 84.0, Some([0.0, height])),
        ]);
        let offsets: Vec<_> = blocks
            .placed_in_y_range(Some((80.0, 130.0)))
            .map(|(_, y)| y)
            .collect();
        assert_eq!(offsets, [84.0]);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].bounds.y, 12.0);
        let mut edited = blocks.clone();
        edited[0].bounds.y = 48.0;
        assert_eq!(edited[0].bounds.y, 48.0);
        assert_eq!(blocks[0].bounds.y, 12.0);
        assert_eq!(fragments[0].bounds.y, 0.0);
    }

    #[test]
    fn visible_traversal_only_loads_intersecting_paragraphs() {
        struct CountedSource {
            loads: Arc<AtomicUsize>,
            fragments: OnceLock<Vec<StyledFragment>>,
        }
        impl StyledFragmentSource for CountedSource {
            fn fragments(&self) -> &[StyledFragment] {
                self.fragments.get_or_init(|| {
                    self.loads.fetch_add(1, Ordering::Relaxed);
                    Vec::new()
                })
            }
        }
        let loads = Arc::new(AtomicUsize::new(0));
        let blocks = [0.0, 80.0, 160.0]
            .into_iter()
            .map(|y| {
                let source = Arc::new(CountedSource {
                    loads: loads.clone(),
                    fragments: OnceLock::new(),
                });
                StyledFragmentBlock::deferred(source, y, f32::INFINITY, Some([0.0, 20.0]))
            })
            .collect();
        let fragments = StyledFragments::from_blocks(blocks);
        assert!(fragments.has_shaped_runs());
        assert_eq!(loads.load(Ordering::Relaxed), 0);
        for _ in 0..2 {
            assert_eq!(fragments.placed_in_y_range(Some((81.0, 99.0))).count(), 0);
        }
        assert_eq!(loads.load(Ordering::Relaxed), 1);
        assert_eq!(fragments.len(), 0);
        assert_eq!(loads.load(Ordering::Relaxed), 3);
    }
}
