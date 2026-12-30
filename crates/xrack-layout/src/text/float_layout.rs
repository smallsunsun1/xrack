//! Lay out text beside images and tables. Each cell has its own pair of
//! exclusions. A floating object keeps its byte offset, without advancing
//! the inline pen or changing the baseline of the adjacent text.
use super::table_grid::TableGrid;
use super::text_area::{grapheme_boundaries, next_soft_break};
use super::typography::LineBox;
use crate::{InlineLineMetrics, ListLayout, Rect, TextAreaLayout, VisualTextLine};
use std::{collections::BTreeMap, ops::Range};
use xrack_runtime::{FloatSide, StyledText, TableCell, TextWrap};

pub(super) fn needed(doc: &StyledText) -> bool {
    doc.inline_images()
        .iter()
        .any(|i| i.image.float().is_some())
        || doc
            .tables()
            .any(|g| g[0].style.cell.is_some_and(|c| c.table.float.is_some()))
}

/// Widths are relative to the current text frame (viewport or cell).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Band {
    pub left: f32,
    pub right: f32,
    pub skip: f32,
    pub picture_height: f32,
    pub above: f32,
}

impl Band {
    pub fn width(self) -> f32 {
        self.left + self.right
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Picture {
    pub at: usize,
    pub line: usize,
    pub bounds: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Floats {
    pub bands: Vec<Band>,
    pub pictures: Vec<Picture>,
    pub clearance: BTreeMap<usize, f32>,
}

pub(super) struct Placed {
    pub grid: TableGrid,
    pub ranges: Vec<Range<usize>>,
    pub boxes: Vec<LineBox>,
}

// The farthest occupied edge is last. A taller neighbor hides all
// shorter insets on its side, so each entry is pushed and popped once.
#[derive(Default)]
struct Edge(Vec<(f32, f32)>);

impl Edge {
    fn width(&self) -> f32 {
        self.0.last().map_or(0., |&(x, _)| x)
    }
    fn bottom(&self) -> f32 {
        self.0.last().map_or(f32::INFINITY, |&(_, y)| y)
    }
    fn push(&mut self, w: f32, bottom: f32) {
        let x = self.width() + w;
        while self.bottom() <= bottom && !self.0.is_empty() {
            self.0.pop();
        }
        self.0.push((x, bottom));
    }
    fn advance(&mut self, y: f32) {
        while self.bottom() <= y && !self.0.is_empty() {
            self.0.pop();
        }
    }
}

#[derive(Default)]
struct Cursor {
    top: f32,
    left: Edge,
    right: Edge,
}

impl Cursor {
    fn occupied(&self) -> f32 {
        self.left.width() + self.right.width()
    }
    fn advance(&mut self, rows: f32) {
        self.top += rows;
        self.left.advance(self.top);
        self.right.advance(self.top);
        if self.occupied() == 0. {
            self.top = 0.;
        }
    }
    fn make_room(&mut self, width: f32, minimum: f32) -> f32 {
        let mut skip = 0.;
        while self.occupied() > 0. && self.occupied() + minimum > width {
            let delta = self.left.bottom().min(self.right.bottom()) - self.top;
            if !delta.is_finite() || delta <= 0. {
                break;
            }
            self.advance(delta);
            skip += delta;
        }
        skip
    }
    fn put(&mut self, side: FloatSide, space: f32, width: f32, height: f32) -> f32 {
        match side {
            FloatSide::Left => {
                let x = self.left.width();
                self.left.push(width, self.top + height);
                x
            }
            FloatSide::Right => {
                self.right.push(width, self.top + height);
                (space - self.right.width()).max(0.)
            }
        }
    }
}

struct Lines<'a, A, M> {
    doc: &'a StyledText,
    wrap: TextWrap,
    advance: &'a A,
    measure: &'a mut M,
    ranges: Vec<Range<usize>>,
    boxes: Vec<LineBox>,
    y: f32,
    floats: Floats,
}

impl<'a, A: Fn(Range<usize>) -> f32, M: FnMut(&Range<usize>) -> InlineLineMetrics> Lines<'a, A, M> {
    fn new(
        doc: &'a StyledText,
        wrap: TextWrap,
        advance: &'a A,
        measure: &'a mut M,
        capacity: usize,
    ) -> Self {
        Self {
            doc,
            wrap,
            advance,
            measure,
            ranges: Vec::with_capacity(capacity),
            boxes: Vec::with_capacity(capacity),
            floats: Floats::default(),
            y: 0.,
        }
    }

    fn append(&mut self, range: Range<usize>, metrics: InlineLineMetrics, band: Band) {
        self.y += self.doc.paragraph_gap_before(range.start);
        self.boxes.push(LineBox {
            top: self.y,
            metrics,
        });
        self.y += metrics.height();
        self.ranges.push(range);
        self.floats.bands.push(band);
    }
    fn push(
        &mut self,
        cursor: &mut Cursor,
        range: Range<usize>,
        skip: f32,
        picture_height: f32,
        edge: bool,
    ) {
        let metrics = (self.measure)(&range);
        self.append(
            range,
            metrics,
            Band {
                left: cursor.left.width(),
                right: cursor.right.width(),
                skip,
                picture_height,
                above: metrics.above,
            },
        );
        if !edge {
            cursor.advance(metrics.height());
        }
    }

    fn paragraph(&mut self, cursor: &mut Cursor, range: Range<usize>, width: f32, edge: bool) {
        cursor.advance(self.doc.paragraph_gap_before(range.start));
        if range.is_empty() {
            self.push(cursor, range, 0., 0., edge);
            return;
        }
        let content = &self.doc.text()[range.clone()];
        let mut pictures = self
            .doc
            .images_in(range.clone())
            .iter()
            .filter_map(|item| Some((item, item.image.float()?)))
            .peekable();
        let wrap = if self.doc.paragraph_style_at(range.start).no_wrap || width <= 0. {
            TextWrap::NoWrap
        } else {
            self.wrap
        };
        let breaks = grapheme_boundaries(content);
        let mut start = 0;
        while start + 1 < breaks.len() {
            let first = range.start + breaks[start];
            let inset = super::paragraph_layout::Insets::at(self.doc, first);
            let space = (width - inset.total()).max(0.);
            let mut skip = 0.;
            let mut height = 0.0f32;
            let mut anchored = start;
            let end = loop {
                if start == anchored && cursor.occupied() > 0. {
                    let required = if wrap == TextWrap::NoWrap {
                        (self.advance)(first..range.end)
                    } else {
                        (self.advance)(first..range.start + breaks[start + 1])
                    };
                    skip += cursor.make_room(space, required.max(0.01));
                }
                let room = (space - cursor.occupied()).max(0.);
                let next = next_soft_break(
                    content,
                    range.start,
                    &breaks,
                    start,
                    room,
                    wrap,
                    self.advance,
                    None,
                );
                let Some(&(item, side)) = pictures
                    .peek()
                    .filter(|(i, _)| i.start < range.start + breaks[next])
                else {
                    break next.max(anchored);
                };
                let at = breaks.partition_point(|p| range.start + *p < item.start);
                let image = &item.image;
                let prefix = if first < item.start {
                    (self.advance)(first..item.start)
                } else {
                    0.
                };
                if first != item.start && image.width() + prefix > room {
                    break at.max(start + 1);
                }
                if at == start {
                    skip += cursor.make_room(space, image.width());
                }
                let x = cursor.put(side, space, image.width(), image.height());
                self.floats.pictures.push(Picture {
                    line: self.ranges.len(),
                    at: item.start,
                    bounds: Rect::new(inset.left + x, 0., image.width(), image.height()),
                });
                height = height.max(image.height());
                anchored = (at + 1).min(breaks.len() - 1);
                pictures.next();
            };
            self.push(
                cursor,
                first..range.start + breaks[end],
                skip,
                height,
                false,
            );
            start = end;
        }
    }
}

// Cache only a paragraph that starts and ends with both sides clear.
// For a picture taller than its paragraph the adjacent text must be
// wrapped against its current physical height, even if the text is equal.
struct Independent {
    bytes: Range<usize>,
    lines: Range<usize>,
    pictures: Range<usize>,
    gutter: f32,
}

pub(super) struct Reuse {
    document: StyledText,
    wrap: TextWrap,
    blocks: Vec<Option<Independent>>,
    layout: TextAreaLayout,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn editor(
    previous: &mut Option<Box<Reuse>>,
    doc: &StyledText,
    area: Rect,
    line_height: f32,
    wrap: TextWrap,
    lists: &ListLayout,
    advance: &impl Fn(Range<usize>) -> f32,
    shape: impl Fn(Range<usize>) -> VisualTextLine,
    mut measure: impl FnMut(&Range<usize>) -> InlineLineMetrics,
) -> TextAreaLayout {
    if doc.tables().next().is_some() || !area.width.is_finite() {
        *previous = None;
        let placed = compose(doc, area.width, line_height / 1.4, wrap, advance, measure);
        let visual = placed.ranges.iter().cloned().map(shape).collect();
        return TextAreaLayout::from_flow(area, line_height, placed, visual)
            .with_lists(lists.clone());
    }
    let old = previous.as_deref().filter(|old| {
        old.wrap == wrap
            && old.layout.line_height == line_height
            && old.layout.area.width == area.width
    });
    let capacity = old.map_or(0, |last| last.blocks.len());
    let mut blocks = Vec::with_capacity(capacity);
    let mut plan = Lines::new(doc, wrap, advance, &mut measure, capacity);
    let mut cursor = Cursor::default();
    let mut visual = Vec::with_capacity(capacity);
    for (i, bytes) in super::text_area::paragraphs(doc.text()).enumerate() {
        let free = cursor.occupied() == 0.;
        let start = plan.ranges.len();
        let pictures = plan.floats.pictures.len();
        let gutter = lists.gutter(bytes.start);
        if free
            && let Some(old) = old
            && let Some(Some(block)) = old.blocks.get(i)
            && block.gutter == gutter
            && let Some(boxes) = old.layout.boxes.as_deref()
            && super::editor_cache::same_contents(
                &old.document,
                block.bytes.clone(),
                doc,
                bytes.clone(),
            )
        {
            for line in block.lines.clone() {
                let range = &old.layout.lines[line];
                let from = bytes.start + (range.start - block.bytes.start);
                let range = from..from + range.len();
                let shaped = old
                    .layout
                    .visual_line(line)
                    .cloned()
                    .unwrap_or_else(|| shape(range.clone()));
                visual.push(shaped);
                plan.append(range, boxes[line].metrics, old.layout.grid.band(line));
            }
            for source in &old.layout.grid.pictures()[block.pictures.clone()] {
                let mut picture = *source;
                picture.line = start + (source.line - block.lines.start);
                picture.at = bytes.start + (source.at - block.bytes.start);
                plan.floats.pictures.push(picture);
            }
        } else {
            plan.paragraph(&mut cursor, bytes.clone(), area.width, false);
            visual.extend(plan.ranges[start..].iter().cloned().map(&shape));
        }
        blocks.push((free && cursor.occupied() == 0.).then_some(Independent {
            bytes,
            gutter,
            lines: start..plan.ranges.len(),
            pictures: pictures..plan.floats.pictures.len(),
        }));
    }
    let mut grid = TableGrid::default();
    grid.place_with_floats(doc, &plan.ranges, &mut plan.boxes, &plan.floats);
    grid.finish_floats(&plan.boxes, plan.floats);
    let placed = Placed {
        ranges: plan.ranges,
        boxes: plan.boxes,
        grid,
    };
    let layout = TextAreaLayout::from_flow(area, line_height, placed, visual.into())
        .with_lists(lists.clone());
    *previous = Some(Box::new(Reuse {
        document: doc.clone(),
        wrap,
        blocks,
        layout: layout.clone(),
    }));
    layout
}

/// A floating table can itself contain a floating table. A measurement
/// pass resolves the innermost heights first. A parent's text is affected
/// only by its children, so the maximum number of passes is depth plus one.
pub(super) fn compose(
    doc: &StyledText,
    width: f32,
    size: f32,
    wrap: TextWrap,
    advance: &impl Fn(Range<usize>) -> f32,
    mut measure: impl FnMut(&Range<usize>) -> InlineLineMetrics,
) -> Placed {
    let width = if width.is_finite() {
        width
    } else {
        // An unconstrained request is measuring intrinsic width. Include
        // the side objects without treating infinity as a coordinate.
        let objects = doc
            .inline_images()
            .iter()
            .filter(|i| i.image.float().is_some())
            .map(|i| i.image.width())
            .sum::<f32>();
        super::text_area::paragraphs(doc.text())
            .map(advance)
            .fold(size, f32::max)
            + objects
    };
    let mut grid = TableGrid::measure(doc, width, size, wrap, advance);
    let mut ranges = Vec::new();
    let mut widths = Vec::new();
    TextAreaLayout::hard_lines(doc.text(), width, Some((doc, &grid)), |line, w| {
        ranges.push(line);
        widths.push(w);
    });
    grid.prepare_edges(doc, &ranges);
    let edges = (0..ranges.len())
        .map(|i| grid.edge_x(i).is_some())
        .collect::<Vec<_>>();
    let mut depth = 0usize;
    let mut tables = doc
        .tables()
        .filter_map(|g| {
            let cell = g[0].style.cell?;
            let side = cell.table.float?;
            depth = depth.max(cell.depth as usize + 1);
            let at = g[0].start;
            Some((at, (side, grid.table_size(at)?)))
        })
        .collect::<BTreeMap<_, _>>();
    loop {
        let mut cursors: [Cursor; TableCell::MAX_DEPTH as usize + 1] =
            std::array::from_fn(|_| Cursor::default());
        let mut plan = Lines::new(doc, wrap, advance, &mut measure, ranges.len());
        for (i, range) in ranges.iter().enumerate() {
            let mut level = 0;
            if let Some(p) = doc.table_cell_at(range.start)
                && let Some(cell) = p.style.cell
            {
                level = cell.depth as usize + 1;
                if p.start == range.start {
                    cursors[level] = Cursor::default();
                    if cell.index() == 0 {
                        let owner = &mut cursors[level - 1];
                        if owner.occupied() > 0. {
                            owner.advance(doc.paragraph_gap_before(p.start));
                            let skip = owner.make_room(0., 1.);
                            if skip > 0. {
                                plan.floats.clearance.insert(p.start, skip);
                            }
                        }
                        if let Some(&(side, [w, h])) = tables.get(&p.start)
                            && h > 0.
                        {
                            owner.put(side, w, w, h);
                        }
                    }
                }
            }
            plan.paragraph(&mut cursors[level], range.clone(), widths[i], edges[i]);
        }
        grid.place_with_floats(doc, &plan.ranges, &mut plan.boxes, &plan.floats);
        let mut changed = false;
        if depth > 0 {
            for (at, (_, extent)) in &mut tables {
                if let Some(updated) = grid.table_size(*at)
                    && (extent[1] - updated[1]).abs() > 0.001
                {
                    *extent = updated;
                    changed = true;
                }
            }
        }
        if !changed {
            grid.finish_floats(&plan.boxes, plan.floats);
            return Placed {
                grid,
                ranges: plan.ranges,
                boxes: plan.boxes,
            };
        }
        depth -= 1;
    }
}
