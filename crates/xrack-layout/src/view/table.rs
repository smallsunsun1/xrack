use crate::{
    LayoutNode, Point, Rect, ScrollLayout, TextMeasurer, TransformSpace,
    linear::{AxisInfo, fit_axis},
    place_in_direction,
};
use std::rc::{Rc, Weak};
use xrack_runtime::{
    LayoutDirection, ListMetrics, Node, PropertyId as Prop, SharedNodeIdentity, TableColumnOrder,
    TableColumnWidths, TableColumnWindow, TableHeader, resizable_table_column,
};

/// Shared by the row layout, header painting, and header hit testing.
#[derive(Clone, Debug, PartialEq)]
pub struct TableGeometry {
    pub header: Rect,
    pub body: Rect,
    pub row_header: Rect,
    pub columns: Vec<Rect>,
    pub horizontal: ScrollLayout,
    direction: LayoutDirection,
    order: TableColumnOrder,
    viewport_columns: Vec<usize>,
    hidden_positions: Rc<[usize]>,
    frozen_count: usize,
    frozen_end: usize,
    frozen_width: f32,
}

const MAX_COLUMN_WIDTH: f32 = 1_000_000.0;
const GRIP_RADIUS: f32 = 5.0;
const MIN_SCROLLABLE_WIDTH: f32 = 32.0;

pub(crate) struct PaneClip {
    pub bounds: Rect,
    pub space: Option<Rc<TransformSpace>>,
}

// A weak identity tracks the column definitions without keeping the
// underlying nodes alive. The override snapshot contains only numbers.
struct SizingInput {
    definitions: Weak<[Node]>,
    overrides: TableColumnWidths,
    viewport: f32,
}

#[derive(Default)]
pub(crate) struct ColumnSizing {
    input: Option<SizingInput>,
    tracks: Vec<AxisInfo>,
    definitions: Vec<Option<SharedNodeIdentity>>,
    fitted_viewport: Option<f32>,
    fitted: Vec<f32>,
    fitted_hidden: Rc<[usize]>,
    hidden: Rc<[usize]>,
    exact_fitted_total: Option<i32>,
    widths: Vec<f32>,
    overridden: Vec<usize>,
    total: f32,
    geometry: ColumnGeometryCache,
    prepared_nodes: Option<PreparedTableNodes>,
    prepared_rows: Option<PreparedRows>,
    pub(crate) used: bool,
}

struct PreparedTableNodes {
    source: SharedNodeIdentity,
    frames: [Option<Node>; 2],
    next: usize,
    used: bool,
}

pub(crate) struct PreparedRows {
    order: TableColumnOrder,
    scope: u64,
    headers: bool,
    visible: xrack_runtime::RowWindow<PreparedRow>,
    used: bool,
}

struct PreparedRow {
    source: SharedNodeIdentity,
    selection: [bool; 3],
    node: Node,
}

/// Project only the cell flags visible in this row. Selection changes in
/// another row do not invalidate this wrapper or its cell layout.
#[derive(Clone, Copy)]
pub(crate) struct CellSelection<'a> {
    pub view: &'a xrack_runtime::TableSelectionSnapshot,
    pub row: xrack_runtime::RowKey,
    pub current: bool,
}

impl CellSelection<'_> {
    fn flags(self, column: usize) -> [bool; 2] {
        [
            self.view.contains_cell(self.row, column),
            self.current && self.view.current_column() == Some(column),
        ]
    }

    fn matches(self, old: &Node) -> bool {
        old.materialized_children().all(|(index, cell)| {
            !cell.is_visible()
                || self.flags(index)
                    == [
                        cell.boolean(xrack_runtime::scene_key!("table-selected"), false),
                        cell.boolean(xrack_runtime::scene_key!("table-current"), false),
                    ]
        })
    }

    pub(crate) fn project(self, delegate: &mut Node) {
        let columns = delegate.table_columns().window.clone();
        for column in columns.materialized_indices(delegate.children.len()) {
            let [selected, current] = self.flags(column);
            if (selected || current)
                && let Some(cell) = delegate.child_at_mut(column)
                && cell.is_visible()
            {
                if selected {
                    cell.write_input(xrack_runtime::scene_key!("table-selected"), true);
                }
                if current {
                    cell.write_input(xrack_runtime::scene_key!("table-current"), true);
                }
            }
        }
    }
}

impl PreparedRows {
    pub(crate) fn prepare<'a>(
        cache: &'a mut Option<Self>,
        order: &TableColumnOrder,
        scope: u64,
        headers: bool,
        visible: std::ops::Range<usize>,
    ) -> &'a mut Self {
        let rows = cache.get_or_insert_with(|| PreparedRows {
            order: order.clone(),
            scope,
            headers,
            visible: Default::default(),
            used: false,
        });
        if &rows.order != order || rows.scope != scope || rows.headers != headers {
            rows.visible = Default::default();
            rows.order = order.clone();
            rows.scope = scope;
            rows.headers = headers;
        }
        rows.visible.move_to(visible);
        rows.used = true;
        rows
    }

    pub(crate) fn finish(&mut self) -> bool {
        std::mem::take(&mut self.used)
    }

    pub(crate) fn reuse(
        &self,
        position: usize,
        source: &Node,
        selection: [bool; 3],
        cells: Option<CellSelection<'_>>,
    ) -> Option<Node> {
        let row = self.visible.get(position)?;
        (row.selection == selection
            && row.source.matches(source)
            && cells.is_none_or(|state| row.node.child_at(0).is_some_and(|old| state.matches(old))))
        .then(|| row.node.clone())
    }

    pub(crate) fn store(
        &mut self,
        position: usize,
        source: Option<SharedNodeIdentity>,
        selection: [bool; 3],
        node: &Node,
    ) {
        let Some(slot) = self.visible.slot_mut(position) else {
            return;
        };
        *slot = source.map(|source| PreparedRow {
            source,
            selection,
            node: node.clone(),
        });
    }
}

impl ColumnSizing {
    pub(crate) fn begin_frame(&mut self) {
        self.used = false;
        if let Some(pool) = &mut self.prepared_nodes {
            pool.used = false;
        }
        if let Some(rows) = &mut self.prepared_rows {
            rows.used = false;
        }
    }

    pub(crate) fn finish_frame(&mut self) {
        if self.prepared_nodes.as_ref().is_some_and(|pool| !pool.used) {
            self.prepared_nodes = None;
        }
        if let Some(rows) = &mut self.prepared_rows
            && !rows.finish()
        {
            self.prepared_rows = None;
        }
    }

    pub(crate) fn reuse_prepared_node(&mut self, node: &mut Node) -> usize {
        let pool = self
            .prepared_nodes
            .get_or_insert_with(|| PreparedTableNodes {
                source: node.snapshot_identity(),
                frames: [None, None],
                next: 0,
                used: true,
            });
        if !pool.source.matches(node) {
            pool.source = node.snapshot_identity();
            pool.frames = [None, None];
            pool.next = 0;
        }
        let slot = pool
            .frames
            .iter()
            .position(|frame| frame.as_ref().is_none_or(Node::owns_storage))
            .unwrap_or(pool.next);
        if let Some(recycled) = pool.frames[slot].take().filter(Node::owns_storage) {
            // The caller replaces the prepared rows and list metrics. All
            // other fields still belong to the same immutable base node.
            *node = recycled;
        }
        pool.next = (slot + 1) % pool.frames.len();
        pool.used = true;
        slot
    }

    pub(crate) fn remember_prepared_node(&mut self, slot: usize, node: &Node) {
        if let Some(pool) = &mut self.prepared_nodes {
            pool.frames[slot] = Some(node.clone());
        }
    }

    pub(crate) fn prepare_rows(
        &mut self,
        order: &TableColumnOrder,
        scope: u64,
        headers: bool,
        visible: std::ops::Range<usize>,
    ) -> &mut PreparedRows {
        PreparedRows::prepare(&mut self.prepared_rows, order, scope, headers, visible)
    }

    fn resolve(&mut self, header: &TableHeader, width: f32) {
        self.used = true;
        let same_columns = self.input.as_ref().is_some_and(|input| {
            input.viewport == width
                && std::ptr::eq(input.definitions.as_ptr(), Rc::as_ptr(&header.columns))
        });
        let same_overrides = self
            .input
            .as_ref()
            .is_some_and(|input| input.overrides.shares_storage_with(&header.column_widths));
        if !same_columns || !same_overrides {
            if !same_columns && self.fit(&header.columns, width) {
                self.widths.clone_from(&self.fitted);
                self.overridden.clear();
            } else {
                // A drag only changes the manual overrides. Restore the
                // previous ones without copying all column widths.
                for index in self.overridden.drain(..) {
                    self.widths[index] = self.fitted[index];
                }
            }
            let mut total = self.exact_fitted_total;
            let mut hidden_changed = false;
            for (index, width) in width_overrides(header, width) {
                hidden_changed |= (self.fitted[index] == 0.0) != (width == 0.0);
                self.widths[index] = width;
                self.overridden.push(index);
                total = total.and_then(|total| {
                    let next = total - exact_column_width(self.fitted[index])?
                        + exact_column_width(width)?;
                    (next <= MAX_EXACT_COLUMN_TOTAL).then_some(next)
                });
            }
            self.total = total
                .filter(|&total| total > 0)
                .map_or_else(|| self.widths.iter().sum(), |total| total as f32);
            self.hidden = if hidden_changed {
                hidden_columns(&self.widths)
            } else {
                self.fitted_hidden.clone()
            };
            self.input = Some(SizingInput {
                definitions: Rc::downgrade(&header.columns),
                overrides: header.column_widths.clone(),
                viewport: width,
            });
            self.geometry = ColumnGeometryCache::default();
        }
    }

    fn fit(&mut self, columns: &[Node], viewport: f32) -> bool {
        let same_viewport = self.fitted_viewport == Some(viewport);
        let same_count = self.tracks.len() == columns.len();
        let same_column = |identity: &Option<SharedNodeIdentity>, column: &Node| {
            identity
                .as_ref()
                .is_some_and(|identity| identity.matches(column))
        };
        // A resize usually changes only the overrides. Check the packed
        // identities without loading the cached sizing records.
        if same_viewport
            && same_count
            && self
                .definitions
                .iter()
                .zip(columns)
                .all(|(identity, column)| same_column(identity, column))
        {
            return false;
        }
        let mut refit = !same_viewport || !same_count;
        self.tracks.truncate(columns.len());
        self.definitions.truncate(columns.len());
        let existing = self.tracks.len();
        for ((sizing, identity), column) in self
            .tracks
            .iter_mut()
            .zip(&mut self.definitions)
            .zip(columns)
        {
            let shared = same_column(identity, column);
            if !shared || !same_viewport {
                let next = column_track(column, viewport);
                refit |= *sizing != next;
                *sizing = next;
                if !shared {
                    *identity = column.shared_identity();
                }
            }
        }
        self.tracks.extend(
            columns[existing..]
                .iter()
                .map(|column| column_track(column, viewport)),
        );
        self.definitions
            .extend(columns[existing..].iter().map(Node::shared_identity));
        if refit {
            self.fitted = fit_axis(self.tracks.iter().copied(), viewport);
            self.fitted_hidden = hidden_columns(&self.fitted);
            self.exact_fitted_total = self.fitted.iter().try_fold(0, |total, &width| {
                let next = total + exact_column_width(width)?;
                (next <= MAX_EXACT_COLUMN_TOTAL).then_some(next)
            });
            self.fitted_viewport = Some(viewport);
        }
        refit
    }
}

// An ordered f32 sum of nonnegative whole-pixel widths is exact up to 2^24.
// Fractional and large table tracks keep the original ordered sum.
const MAX_EXACT_COLUMN_TOTAL: i32 = 1 << f32::MANTISSA_DIGITS;

fn exact_column_width(width: f32) -> Option<i32> {
    (width >= 0.0 && width <= MAX_EXACT_COLUMN_TOTAL as f32 && width.trunc() == width)
        .then_some(width as i32)
}

pub(crate) fn column_limits(column: &Node, viewport_width: f32) -> (f32, f32) {
    column_limits_with_width(
        column,
        viewport_width,
        column.relative_length(Prop::WIDTH, viewport_width),
    )
}

fn column_limits_with_width(column: &Node, viewport_width: f32, width: Option<f32>) -> (f32, f32) {
    let default_min = width.map_or(24.0, |width| width.clamp(0.0, 24.0));
    let min = column
        .relative_length(Prop::MIN_WIDTH, viewport_width)
        .unwrap_or(default_min)
        .max(0.0);
    let max = column
        .relative_length(Prop::MAX_WIDTH, viewport_width)
        .unwrap_or(MAX_COLUMN_WIDTH)
        .max(min);
    (min, max)
}

fn column_track(column: &Node, viewport: f32) -> AxisInfo {
    if !column.is_visible() {
        return AxisInfo::fixed(0.0);
    }
    let width = column.relative_length(Prop::WIDTH, viewport);
    let (min, max) = column_limits_with_width(column, viewport, width);
    if let Some(width) = width {
        return AxisInfo::fixed(width.clamp(min, max));
    }
    let preferred = column
        .relative_length(Prop::PREFERRED_WIDTH, viewport)
        .unwrap_or(min)
        .clamp(min, max);
    let stretch = column
        .float(Prop::HORIZONTAL_STRETCH)
        .unwrap_or(1.0)
        .max(0.0);
    AxisInfo {
        min,
        preferred,
        max: if stretch == 0.0 { preferred } else { max },
        stretch,
    }
}

fn hidden_columns(widths: &[f32]) -> Rc<[usize]> {
    widths
        .iter()
        .enumerate()
        .filter_map(|(index, &width)| (width == 0.0).then_some(index))
        .collect()
}

fn apply_width_overrides(widths: &mut [f32], header: &TableHeader, viewport: f32) {
    for (index, width) in width_overrides(header, viewport) {
        widths[index] = width;
    }
}

fn width_overrides(header: &TableHeader, viewport: f32) -> impl Iterator<Item = (usize, f32)> + '_ {
    header
        .column_widths
        .as_ref()
        .iter()
        .zip(header.columns.iter())
        .enumerate()
        .filter_map(move |(index, (&width, column))| {
            let width = width?;
            if !column.is_visible() {
                return None;
            }
            let (min, max) = column_limits(column, viewport);
            Some((index, (width as f32).clamp(min, max)))
        })
}

#[doc(hidden)]
pub fn table_heading_font_size(text: &impl TextMeasurer) -> f32 {
    text.font_scale()
        .layout_size(text.default_font_size().unwrap_or(15.0))
}

pub(crate) fn header_height(node: &Node, height: f32, preferred: f32) -> f32 {
    const BASELINE: f32 = 34.0;
    if let Some(explicit) = node.length("header-height") {
        return explicit.clamp(16.0, 128.0).min(height);
    }
    // Keep room for a row when the default header grows in a short viewport.
    let available = if preferred > BASELINE {
        height
            - (height - BASELINE)
                .max(0.0)
                .min(ListMetrics::row_height(node))
    } else {
        height
    };
    preferred.clamp(16.0, 128.0).min(available)
}

#[derive(Default)]
struct ColumnGeometryCache {
    horizontal_offset: Option<f32>,
    placement: Option<TablePlacement>,
    layout: Option<TableGeometry>,
}

#[derive(PartialEq)]
struct TablePlacement {
    header: Rect,
    body: Rect,
    row_header: Rect,
    horizontal: ScrollLayout,
    direction: LayoutDirection,
    frozen_columns: usize,
    frozen_limit: f32,
    order: TableColumnOrder,
}

impl TableGeometry {
    pub fn new(node: &Node, bounds: Rect) -> Option<Self> {
        Self::with_offset(
            node,
            bounds,
            bounds,
            0.0,
            node.layout_direction().unwrap_or_default(),
            header_height(node, bounds.height, 34.0),
            None,
        )
    }

    pub(crate) fn with_offset(
        node: &Node,
        bounds: Rect,
        clip: Rect,
        requested: f32,
        direction: LayoutDirection,
        header_height: f32,
        sizing: Option<&mut ColumnSizing>,
    ) -> Option<Self> {
        let header = node.table_view().header.as_ref()?;
        let rows = Rect::new(
            bounds.x,
            bounds.y + header_height,
            bounds.width,
            bounds.height - header_height,
        );
        let gutter = node
            .relative_length("row-header-width", bounds.width)
            .filter(|width| width.is_finite())
            .unwrap_or_default()
            .clamp(0.0, (bounds.width - MIN_SCROLLABLE_WIDTH).max(0.0));
        let body = place_in_direction(
            Rect::new(rows.x + gutter, rows.y, rows.width - gutter, rows.height),
            rows,
            direction,
        );
        let row_header = place_in_direction(
            Rect::new(rows.x, rows.y, gutter, rows.height),
            rows,
            direction,
        );
        let header_bounds = Rect::new(body.x, bounds.y, body.width, body.y - bounds.y);
        let mut widths;
        let (widths, total_width, cached_hidden, cache) = if let Some(sizing) = sizing {
            sizing.resolve(header, body.width);
            (
                sizing.widths.as_slice(),
                sizing.total,
                Some(sizing.hidden.clone()),
                Some(&mut sizing.geometry),
            )
        } else {
            let tracks = header
                .columns
                .iter()
                .map(|column| column_track(column, body.width));
            widths = fit_axis(tracks, body.width);
            apply_width_overrides(&mut widths, header, body.width);
            (widths.as_slice(), widths.iter().sum(), None, None)
        };
        let horizontal = ScrollLayout::new(requested, total_width - body.width);
        let order = node.table_columns().order.clone();
        let requested_frozen =
            usize::try_from(node.int("frozen-columns").unwrap_or(0)).unwrap_or(0);
        let visible = place_in_direction(body.intersect(clip), body, direction);
        let visible_right = (visible.x + visible.width - body.x).clamp(0.0, body.width);
        let limit = if total_width > visible_right {
            (visible_right - MIN_SCROLLABLE_WIDTH).max(0.0)
        } else {
            visible_right
        };
        // Keep a snapshot once the placement repeats. During continuous
        // horizontal motion, check the offset before constructing a key.
        let cache = cache.and_then(|cache| {
            if cache.horizontal_offset.replace(horizontal.offset) != Some(horizontal.offset) {
                cache.placement = None;
                cache.layout = None;
                return None;
            }
            let placement = TablePlacement {
                header: header_bounds,
                body,
                row_header,
                horizontal,
                direction,
                frozen_columns: requested_frozen,
                frozen_limit: limit,
                order: order.clone(),
            };
            if cache.placement.as_ref() == Some(&placement) {
                Some(cache)
            } else {
                cache.placement = Some(placement);
                cache.layout = None;
                None
            }
        });
        if let Some(layout) = cache.as_ref().and_then(|cache| cache.layout.as_ref()) {
            return Some(layout.clone());
        }
        let mut frozen_width = 0.0;
        let mut frozen_count = 0;
        let mut frozen_end = 0;
        for (visual, column) in order
            .iter(widths.len())
            .enumerate()
            .filter(|&(_, column)| widths[column] > 0.0)
            .take(requested_frozen)
        {
            let end = frozen_width + widths[column];
            if end > limit {
                break;
            }
            frozen_width = end;
            frozen_count += 1;
            frozen_end = visual + 1;
        }
        let mut viewport_columns = Vec::new();
        let mut hidden_positions = Vec::new();
        let permutation = order.as_slice(widths.len());
        let right = body.x + body.width;
        let indexed = permutation.is_none()
            && direction == LayoutDirection::LeftToRight
            && right.is_finite()
            && horizontal.offset.is_finite()
            && (body.x + total_width).is_finite();
        let columns = if indexed {
            let (frozen_widths, scrolling_widths) = widths.split_at(frozen_end);
            let mut columns = Vec::with_capacity(widths.len());
            let mut x = body.x;
            let y = bounds.y;
            let height = header_bounds.height;
            columns.extend(frozen_widths.iter().map(|&width| {
                let column = Rect::new(x, y, width, height);
                x += width;
                column
            }));
            x -= horizontal.offset;
            columns.extend(scrolling_widths.iter().map(|&width| {
                let column = Rect::new(x, y, width, height);
                x += width;
                column
            }));
            // The panes are ordered individually even where scrolling puts
            // the leading edge of the second pane behind the frozen columns.
            let (frozen_columns, scrolling_columns) = columns.split_at(frozen_end);
            for (start, pane) in [(0, frozen_columns), (frozen_end, scrolling_columns)] {
                let first = pane.partition_point(|column| column.x + column.width < body.x);
                let end = pane.partition_point(|column| column.x <= right);
                viewport_columns.extend(
                    (first..end)
                        .filter_map(|index| (pane[index].width > 0.0).then_some(start + index)),
                );
            }
            columns
        } else {
            let mut x = body.x;
            let mut place_column = |visual, index| {
                if visual == frozen_end {
                    x -= horizontal.offset;
                }
                let width = widths[index];
                if width == 0.0 && permutation.is_some() {
                    hidden_positions.push(visual);
                }
                let column = place_in_direction(
                    Rect::new(x, bounds.y, width, header_bounds.height),
                    body,
                    direction,
                );
                if width > 0.0 && column.x <= right && column.x + width >= body.x {
                    viewport_columns.push(index);
                }
                x += width;
                column
            };
            if let Some(permutation) = permutation {
                let mut columns = vec![Rect::default(); widths.len()];
                for (visual, &index) in permutation.iter().enumerate() {
                    columns[index] = place_column(visual, index);
                }
                viewport_columns.sort_unstable();
                columns
            } else {
                (0..widths.len())
                    .map(|index| place_column(index, index))
                    .collect()
            }
        };
        let hidden_positions = if permutation.is_none() {
            cached_hidden.unwrap_or_else(|| hidden_columns(widths))
        } else {
            hidden_positions.into()
        };
        let layout = Self {
            header: header_bounds,
            body,
            row_header,
            columns,
            horizontal,
            direction,
            order,
            viewport_columns,
            hidden_positions,
            frozen_count,
            frozen_end,
            frozen_width,
        };
        if let Some(cache) = cache {
            cache.layout = Some(layout.clone());
        }
        Some(layout)
    }

    pub(crate) fn rows_area(&self) -> Rect {
        Rect::new(
            self.row_header.x.min(self.body.x),
            self.body.y,
            self.row_header.width + self.body.width,
            self.body.height,
        )
    }

    pub(crate) fn column_window(&self, clip: Rect) -> TableColumnWindow {
        let clip = self.body.intersect(clip);
        let columns = self.columns_in_viewport().filter(|&index| {
            let column = self.columns[index];
            if column.width <= 0.0
                || column.x + column.width <= clip.x
                || column.x >= clip.x + clip.width
            {
                return false;
            }
            let cell = Rect::new(column.x, self.body.y, column.width, self.body.height);
            let visible = cell.intersect(self.column_clip(index, clip));
            visible.width > 0.0 && visible.height > 0.0
        });
        TableColumnWindow::from_indices(self.columns.len(), columns.collect())
    }

    /// Heading and cell candidates in declaration order, before pane clipping.
    #[doc(hidden)]
    pub fn columns_in_viewport(&self) -> impl Iterator<Item = usize> + '_ {
        self.viewport_columns
            .iter()
            .copied()
            .take_while(|&index| index < self.columns.len())
    }

    pub fn row_header_cell(&self, row: Rect) -> Rect {
        Rect::new(self.row_header.x, row.y, self.row_header.width, row.height)
    }

    /// Visible part of a column heading, constrained to its table pane.
    #[doc(hidden)]
    pub fn header_cell_bounds(&self, column: usize, clip: Rect) -> Option<Rect> {
        let cell = self
            .columns
            .get(column)?
            .intersect(self.column_clip(column, self.header.intersect(clip)));
        (cell.width > 0.0 && cell.height > 0.0).then_some(cell)
    }

    pub fn visual_columns(&self) -> impl DoubleEndedIterator<Item = usize> + ExactSizeIterator {
        self.order.iter(self.columns.len())
    }

    pub fn visual_index(&self, column: usize) -> Option<usize> {
        self.order.visual_index(self.columns.len(), column)
    }

    pub fn is_column_visible(&self, column: usize) -> bool {
        self.columns
            .get(column)
            .is_some_and(|bounds| bounds.width > 0.0)
    }

    pub fn visible_columns(&self) -> impl DoubleEndedIterator<Item = usize> {
        self.visual_columns()
            .filter(|&column| self.is_column_visible(column))
    }

    pub fn visible_column_count(&self) -> usize {
        self.columns.len() - self.hidden_positions.len()
    }

    pub fn visible_column_index(&self, column: usize) -> Option<usize> {
        if !self.is_column_visible(column) {
            return None;
        }
        let visual = self.visual_index(column)?;
        Some(
            visual
                - self
                    .hidden_positions
                    .partition_point(|&hidden| hidden < visual),
        )
    }

    pub fn is_frozen(&self, column: usize) -> bool {
        self.is_column_visible(column)
            && self
                .visual_index(column)
                .is_some_and(|position| position < self.frozen_end)
    }

    pub fn mirrored(&self) -> bool {
        self.direction == LayoutDirection::RightToLeft
    }

    pub(crate) fn logical_delta(&self, delta: f32) -> f32 {
        if self.mirrored() { -delta } else { delta }
    }

    fn mirror_x(&self, x: f32) -> f32 {
        if self.mirrored() {
            self.body.x + self.body.width - (x - self.body.x)
        } else {
            x
        }
    }

    fn mirror_rect(&self, rect: Rect) -> Rect {
        place_in_direction(rect, self.body, self.direction)
    }

    /// Position row or header content from the logical leading edge of its cell.
    #[doc(hidden)]
    pub fn content_bounds(&self, cell: Rect, start: f32, width: f32) -> Rect {
        place_in_direction(
            Rect::new(cell.x + start, cell.y, width, cell.height),
            cell,
            self.direction,
        )
    }

    fn scrollable_band(&self, band: Rect) -> Rect {
        let width = if self.frozen_count == self.visible_column_count() {
            0.0
        } else {
            (band.width - self.frozen_width).max(0.0)
        };
        self.content_bounds(band, self.frozen_width, width)
    }

    pub fn scrollable_header(&self) -> Rect {
        self.scrollable_band(self.header)
    }

    pub fn scrollable_body(&self) -> Rect {
        self.scrollable_band(self.body)
    }

    pub(crate) fn frozen_body(&self) -> Rect {
        self.content_bounds(self.body, 0.0, self.frozen_width)
    }

    /// Clip a logical column to the pane it currently belongs to.
    pub fn column_clip(&self, column: usize, band: Rect) -> Rect {
        if self.frozen_width == 0.0 {
            return band;
        }
        let pane = if self.is_frozen(column) {
            self.frozen_body()
        } else {
            self.scrollable_body()
        };
        Rect::new(pane.x, band.y, pane.width, band.height).intersect(band)
    }

    pub fn frozen_boundary(&self) -> Option<f32> {
        (self.frozen_width > 0.0 && self.frozen_count < self.visible_column_count())
            .then(|| self.mirror_x(self.header.x + self.frozen_width))
    }

    pub(crate) fn column_scroll_extent(&self, column: usize) -> Option<(f32, f32)> {
        let bounds = self
            .columns
            .get(column)
            .filter(|bounds| bounds.width > 0.0 && !self.is_frozen(column))?;
        let viewport = self.mirror_rect(self.scrollable_body());
        let bounds = self.mirror_rect(*bounds);
        Some((bounds.x - viewport.x + self.horizontal.offset, bounds.width))
    }

    pub(crate) fn reveal_column(&self, column: usize) -> f32 {
        let Some((start, width)) = self.column_scroll_extent(column) else {
            return self.horizontal.offset;
        };
        let available = self.scrollable_body().width;
        self.horizontal
            .revealing(start, width.min(available), available)
            .offset
    }

    pub(crate) fn column_drop(&self, from: usize, point: Point) -> Option<(usize, f32)> {
        if !self.header.contains(point) {
            return None;
        }
        let x = self.mirror_x(point.x);
        let frozen = self.frozen_width > 0.0 && x < self.header.x + self.frozen_width;
        let (start, end, pane) = if frozen {
            (
                0,
                self.frozen_end,
                Rect::new(
                    self.header.x,
                    self.header.y,
                    self.frozen_width,
                    self.header.height,
                ),
            )
        } else {
            (
                self.frozen_end,
                self.columns.len(),
                self.mirror_rect(self.scrollable_header()),
            )
        };
        let mut insertion = None;
        for (visual, column) in self
            .visual_columns()
            .enumerate()
            .skip(start)
            .take(end - start)
        {
            if !self.is_column_visible(column) {
                continue;
            }
            let bounds = self.mirror_rect(self.columns[column]);
            let visible = if self.frozen_width == 0.0 {
                bounds
            } else {
                bounds.intersect(pane)
            };
            if bounds.x >= pane.x + pane.width
                || visible.width > 0.0 && x < visible.x + visible.width * 0.5
            {
                insertion = Some((visual, bounds.x));
                break;
            }
            insertion = Some((visual + 1, bounds.x + bounds.width));
        }
        let (slot, marker) = insertion?;
        let to = slot - usize::from(slot > from);
        if from == to {
            return None;
        }
        Some((to, self.mirror_x(marker.clamp(pane.x, pane.x + pane.width))))
    }

    pub(crate) fn column_at(&self, point: Point) -> Option<usize> {
        if !self.header.contains(point) {
            return None;
        }
        self.columns_in_viewport()
            .filter(|&column| {
                self.columns[column]
                    .intersect(self.column_clip(column, self.header))
                    .contains(point)
            })
            .min_by_key(|&column| self.visual_index(column))
    }

    pub(crate) fn body_column_at(&self, point: Point) -> Option<usize> {
        if !self.body.contains(point) {
            return None;
        }
        self.column_at(Point {
            x: point.x,
            y: self.header.y,
        })
    }

    pub(crate) fn resize_at(&self, node: &Node, clip: Rect, point: Point) -> Option<usize> {
        let visible = clip.intersect(self.header);
        if !visible.contains(point) || !node.boolean("resizable-columns", false) {
            return None;
        }
        let pointer_x = self.mirror_x(point.x);
        // The grip must be inside its pane. The viewport index includes
        // columns touching either viewport edge, even if their handles are
        // the only part reachable from inside the header.
        self.columns_in_viewport()
            .filter_map(|index| {
                let bounds = self.mirror_rect(self.columns[index]);
                let edge = bounds.x + bounds.width;
                let distance = (pointer_x - edge).abs();
                if !(bounds.width > 0.0 && distance <= GRIP_RADIUS) {
                    return None;
                }
                let pane = self.mirror_rect(self.column_clip(index, visible));
                if !(edge > pane.x && edge <= pane.x + pane.width) {
                    return None;
                }
                let column = resizable_table_column(node, index)?;
                let (min, max) = column_limits(column, self.header.width);
                (max > min).then_some((index, distance))
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(index, _)| index)
    }

    pub(crate) fn row_resize_at(
        &self,
        node: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<usize> {
        let visible = self.rows_area().intersect(layout.clip);
        if !visible.contains(point) || !node.boolean("resizable-rows", false) {
            return None;
        }
        node.children
            .iter()
            .zip(&layout.children)
            .enumerate()
            .filter_map(|(slot, (row, item))| {
                row.row_key?;
                let end = item.bounds.y + item.bounds.height;
                let distance = (end - point.y).abs();
                (item.visible
                    && item.bounds.height > 0.0
                    && end > visible.y
                    && end <= visible.y + visible.height
                    && distance <= GRIP_RADIUS)
                    .then_some((slot, distance))
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(slot, _)| slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::Length;

    #[test]
    fn column_sizing_tracks_slice_edits_even_after_releasing_the_previous_frame() {
        let column = Node::builder(xrack_runtime::ItemKind::TableColumn, None)
            .input("width", Length(80.))
            .build();
        let mut header = TableHeader {
            columns: [column; 1].into(),
            sort: None,
            column_widths: vec![Some(95)].into(),
        };
        let mut sizing = ColumnSizing::default();
        sizing.resolve(&header, 500.);
        assert_eq!(sizing.widths, [95.]);
        let previous = header.clone();
        header.sort = Some(xrack_runtime::TableSort {
            column: 0,
            descending: false,
        });
        sizing.begin_frame();
        sizing.resolve(&header, 500.);
        assert_eq!(sizing.widths, [95.]);
        assert!(Rc::ptr_eq(&previous.columns, &header.columns));
        assert!(
            previous
                .column_widths
                .shares_storage_with(&header.column_widths)
        );
        drop(previous);

        // Weak observers must see edits to a uniquely owned slice too.
        header.column_widths.as_mut_slice()[0] = Some(130);
        sizing.resolve(&header, 500.);
        assert_eq!(sizing.widths, [130.]);
        header.columns_mut()[0].write_input("max-width", Length(103.));
        sizing.resolve(&header, 500.);
        assert_eq!(sizing.widths, [103.]);
        header.column_widths.as_mut_slice()[0] = None;
        sizing.resolve(&header, 500.);
        assert_eq!(sizing.widths, [80.]);
        header.columns_mut()[0].write_input("visible", false);
        sizing.resolve(&header, 500.);
        assert_eq!(sizing.widths, [0.]);
    }

    #[test]
    fn cached_column_widths_match_a_fresh_layout_after_dragging() {
        for base_width in [0.0, 73.0, 73.375, 950_000.0] {
            let mut table = Node::new("TableView", None);
            table.write_input("frozen-columns", 2_i64);
            let columns = (0..48)
                .map(|index| {
                    let mut column = Node::new("TableColumn", None);
                    column.write_input("width", Length(base_width));
                    column.write_input("visible", index % 7 != 5);
                    column.into_shared()
                })
                .collect();
            table.table_view_mut().header = Some(TableHeader {
                columns,
                sort: None,
                column_widths: Default::default(),
            });
            let mut cache = ColumnSizing::default();
            for (step, widths) in [
                vec![],
                vec![Some(97)],
                vec![Some(109), None, Some(141)],
                vec![Some(109)],
                vec![None, Some(139)],
                vec![],
            ]
            .into_iter()
            .enumerate()
            {
                let header = table.table_view_mut().header.as_mut().unwrap();
                header.column_widths = widths.into();
                if step == 3 {
                    // This limit changes the override even if the fitted
                    // track itself is unchanged.
                    header.columns_mut()[0].write_input("max-width", Length(103.25));
                } else if step == 4 {
                    header.columns_mut()[5].write_input("visible", true);
                }
                let origin = if base_width.fract() == 0.0 {
                    -19.0
                } else {
                    -19.125
                };
                let width = if step == 5 { 801.25 } else { 800.0 };
                let bounds = Rect::new(origin, 9.0, width, 480.0);
                let direction = LayoutDirection::LeftToRight;
                let offset = [0.0, 78.0, 130.0, 89.25, 93.0, f32::MAX][step];
                let clip = bounds.intersect(Rect::new(0.0, 0.0, 680.0, 600.0));
                cache.begin_frame();
                let cached = TableGeometry::with_offset(
                    &table,
                    bounds,
                    clip,
                    offset,
                    direction,
                    34.0,
                    Some(&mut cache),
                )
                .unwrap();
                let uncached =
                    TableGeometry::with_offset(&table, bounds, clip, offset, direction, 34.0, None)
                        .unwrap();
                assert_eq!(cached, uncached);
                assert_eq!(
                    cached.horizontal.max_offset.to_bits(),
                    uncached.horizontal.max_offset.to_bits()
                );
                let expected = uncached
                    .columns
                    .iter()
                    .enumerate()
                    .filter_map(|(index, bounds)| {
                        (bounds.width > 0.0
                            && bounds.x <= uncached.body.x + uncached.body.width
                            && bounds.x + bounds.width >= uncached.body.x)
                            .then_some(index)
                    });
                assert!(cached.columns_in_viewport().eq(expected));
            }
        }
    }

    #[test]
    fn cached_visibility_follows_zero_width_overrides_in_both_panes() {
        for direction in [LayoutDirection::LeftToRight, LayoutDirection::RightToLeft] {
            for reordered in [false, true] {
                let mut table = Node::new("TableView", None);
                table.write_input("frozen-columns", 2_i64);
                table.table_view_mut().header = Some(TableHeader {
                    columns: [80.0, 0.0, 48.0, 60.0]
                        .into_iter()
                        .map(|width| {
                            let mut column = Node::new("TableColumn", None);
                            column.write_input("width", Length(width));
                            column.write_input("min-width", Length(0.0));
                            column.into_shared()
                        })
                        .collect(),
                    sort: None,
                    column_widths: Default::default(),
                });
                if reordered {
                    table.set_table_column_order(
                        &table.table_columns().order.moved(4, 3, 0).unwrap().1,
                    );
                }
                let mut sizing = ColumnSizing::default();
                let bounds = Rect::new(0.0, 0.0, 512.0, 400.0);
                for widths in [vec![], vec![Some(0), Some(32)], vec![]] {
                    let restored = widths.is_empty();
                    table
                        .table_view_mut()
                        .header
                        .as_mut()
                        .unwrap()
                        .column_widths = widths.into();
                    sizing.begin_frame();
                    let layout = TableGeometry::with_offset(
                        &table,
                        bounds,
                        bounds,
                        0.0,
                        direction,
                        34.0,
                        Some(&mut sizing),
                    )
                    .unwrap();
                    let first = usize::from(!restored);
                    let visible = if reordered {
                        [3, first, 2]
                    } else {
                        [first, 2, 3]
                    };
                    assert!(layout.visible_columns().eq(visible));
                    assert_eq!(layout.visible_column_count(), visible.len());
                    for (position, column) in visible.into_iter().enumerate() {
                        assert_eq!(layout.visible_column_index(column), Some(position));
                        assert_eq!(layout.is_frozen(column), position < 2);
                    }
                    assert!(!layout.is_frozen(1 - first));
                }
            }
        }
    }
}
