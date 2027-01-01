//! Index the scene by paint bounds and estimate work in a damaged region.

use super::*;

impl Item {
    pub(super) fn same(&self, other: &Self) -> bool {
        self.depth == other.depth
            && self.bounds == other.bounds
            && self.extent == other.extent
            && self.clip == other.clip
            && self.enabled == other.enabled
            && self.direction == other.direction
            && self.direction_override == other.direction_override
            && self.transform == other.transform
            && self.overflow == other.overflow
            && self
                .node
                .same_paint_inputs(&other.node, PaintComparison::Item)
    }
}

impl PaintInput {
    pub(super) fn needs_damage(self, current: Self) -> bool {
        self.editing
            || current.editing
            || self.drop_target
            || current.drop_target
            || self != current
    }

    pub(super) fn capture(node: &Node, path: &[usize], frame: PaintFrame<'_>) -> Self {
        let paint = item_paint(node);
        let button = matches!(paint, ItemPaint::Button(_));
        let editor = matches!(paint, ItemPaint::Entry { .. } | ItemPaint::SearchEntry);
        let split_handle = matches!(paint, ItemPaint::SplitHandle);
        let styled = matches!(paint, ItemPaint::StyledText);
        let input = frame.input;
        Self {
            hovered: (button || split_handle) && input.is_hovered(path),
            pressed: button
                && (input.is_pressed(path)
                    || node
                        .button_press_handle()
                        .as_ref()
                        .is_some_and(xrack_runtime::ButtonPressHandle::is_synthetic_pressed)),
            focused: (editor
                || button
                || split_handle
                || matches!(paint, ItemPaint::FocusScope | ItemPaint::Pane))
                && input.is_focused(path),
            editing: (editor || styled)
                && (input.editor_active(path) || input.displayed_editor(node, path).is_some()),
            focused_link: if styled {
                input
                    .focused
                    .as_ref()
                    .filter(|target| target.path == path)
                    .and_then(xrack_layout::Target::text_link_index)
            } else {
                None
            },
            drop_target: matches!(paint, ItemPaint::DropArea) && input.is_drop_target(node, path),
        }
    }
}

impl PaintCells {
    pub(super) fn count(self) -> usize {
        (self.last[0] - self.first[0] + 1) * (self.last[1] - self.first[1] + 1)
    }

    fn indices(self, bands: usize) -> impl Iterator<Item = usize> {
        (self.first[1]..=self.last[1])
            .flat_map(move |y| (self.first[0]..=self.last[0]).map(move |x| y * bands + x))
    }
}

impl PaintGrid {
    pub(super) fn new(viewport: Rect, entries: &[(Rect, u32)]) -> Self {
        const MAX_BANDS: usize = 32;
        const ENTRIES_PER_CELL: usize = 8;
        let mut bands = 8;
        while bands < MAX_BANDS && entries.len() > bands * bands * ENTRIES_PER_CELL {
            bands *= 2;
        }
        let mut grid = Self {
            bands,
            scale: [
                bands as f32 / viewport.width,
                bands as f32 / viewport.height,
            ],
            buckets: vec![Vec::new(); bands * bands],
            wide: Vec::new(),
        };
        for (index, &(extent, _)) in entries.iter().enumerate() {
            grid.insert(index, grid.membership(extent));
        }
        grid
    }

    pub(super) fn cell(&self, x: f32, y: f32) -> [usize; 2] {
        [
            ((x * self.scale[0]) as usize).min(self.bands - 1),
            ((y * self.scale[1]) as usize).min(self.bands - 1),
        ]
    }

    pub(super) fn covered(&self, rect: Rect) -> PaintCells {
        PaintCells {
            first: self.cell(rect.x, rect.y),
            // Include the boundary cell. Exact intersection below rejects
            // touching edges and keeps fractional bounds conservative.
            last: self.cell(rect.x + rect.width, rect.y + rect.height),
        }
    }

    pub(super) fn membership(&self, extent: Rect) -> Option<PaintCells> {
        let cells = self.covered(extent);
        (cells.count() <= self.bands * 2).then_some(cells)
    }

    pub(super) fn insert(&mut self, index: usize, cells: Option<PaintCells>) {
        if let Some(cells) = cells {
            for cell in cells.indices(self.bands) {
                self.buckets[cell].push(index);
            }
        } else {
            // Large backgrounds and clipped panels would otherwise appear in
            // most cells. Test them once per query, independently of the grid.
            self.wide.push(index);
        }
    }

    pub(super) fn reposition(&mut self, index: usize, before: Rect, after: Rect) {
        let before = self.membership(before);
        let after = self.membership(after);
        if before == after {
            return;
        }
        if let Some(cells) = before {
            for cell in cells.indices(self.bands) {
                self.buckets[cell].retain(|&entry| entry != index);
            }
        } else {
            self.wide.retain(|&entry| entry != index);
        }
        self.insert(index, after);
    }
}

impl PaintIndex {
    pub(super) fn new(viewport: Rect) -> Self {
        Self {
            viewport,
            entries: Vec::new(),
            grid: OnceCell::new(),
            work: 0,
        }
    }

    pub(super) fn add(&mut self, extent: Rect, work: u32) {
        if shadow::nonempty(extent) {
            self.entries.push((extent, work));
            self.work += u64::from(work);
        }
    }

    pub(super) fn reposition(&mut self, entry: usize, extent: Rect) {
        let previous = self.entries[entry].0;
        if previous != extent {
            if let Some(grid) = self.grid.get_mut() {
                grid.reposition(entry, previous, extent);
            }
            self.entries[entry].0 = extent;
        }
    }

    pub(super) fn enable_grid(&self) {
        // Small or one-off layouts are cheaper to scan than to index.
        if self.entries.len() >= 64 {
            self.grid
                .get_or_init(|| PaintGrid::new(self.viewport, &self.entries));
        }
    }

    pub(super) fn visit(
        &self,
        region: Rect,
        mut visit: impl FnMut(usize, Rect, u32) -> bool,
    ) -> bool {
        let Some(grid) = self.grid.get() else {
            return self
                .entries
                .iter()
                .enumerate()
                .all(|(index, &(extent, work))| {
                    !overlap(region, extent) || visit(index, extent, work)
                });
        };
        for &index in &grid.wide {
            let (extent, work) = self.entries[index];
            if overlap(region, extent) && !visit(index, extent, work) {
                return false;
            }
        }
        let coverage = grid.covered(region);
        for y in coverage.first[1]..=coverage.last[1] {
            for x in coverage.first[0]..=coverage.last[0] {
                for &index in &grid.buckets[y * grid.bands + x] {
                    let (extent, work) = self.entries[index];
                    let intersection = region.intersect(extent);
                    // Visit a shared entry only in the first overlap cell.
                    if shadow::nonempty(intersection)
                        && grid.cell(intersection.x, intersection.y) == [x, y]
                        && !visit(index, extent, work)
                    {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub(super) fn paint_work(
        &self,
        regions: Option<&DamageRegions>,
        seen: &mut Vec<u64>,
        mut visit_painter: impl FnMut(usize, usize),
    ) -> (u64, u64) {
        let mut dirty = 0;
        if let Some(regions) = regions {
            let regions = regions.rectangles();
            // Small lists are cheaper to compare than to clear a bitset for.
            let use_bits = regions.len() >= 48;
            if use_bits {
                seen.resize(self.entries.len().div_ceil(64), 0);
                seen.fill(0);
            }
            for (index, region) in regions.iter().enumerate() {
                self.visit(region.as_rect(), |painter, extent, work| {
                    visit_painter(index, painter);
                    let first_visit = if use_bits {
                        let word = &mut seen[painter / 64];
                        let bit = 1u64 << (painter % 64);
                        let first = *word & bit == 0;
                        *word |= bit;
                        first
                    } else {
                        !regions[..index]
                            .iter()
                            .any(|region| overlap(region.as_rect(), extent))
                    };
                    if first_visit {
                        dirty += u64::from(work);
                    }
                    true
                });
            }
        }
        (self.work, dirty)
    }
}

pub(super) fn paint_weight(node: &Node, button: bool, editor: bool) -> u32 {
    let text = || {
        node.text(Prop::TEXT)
            .map_or(0, |text| text.len().min(1024).div_ceil(8) as u32)
    };
    let content = match item_paint(node) {
        ItemPaint::Text | ItemPaint::Label => 3 + text(),
        ItemPaint::StyledText => {
            3 + node.styled_text(Prop::TEXT).map_or(0, |document| {
                document.text().len().min(1024).div_ceil(8) as u32
            })
        }
        ItemPaint::Image { animated: false } => 4,
        _ if button || editor => 8 + text(),
        _ => 1,
    };
    let shadow = node.properties.contains_key("drop-shadow-color");
    content + if shadow { 8 } else { 0 }
}

pub(super) fn device_extent(
    node: &Node,
    layout: &LayoutNode,
    bounds: Rect,
    scale: f32,
    square_fill: Option<bool>,
) -> Rect {
    let paint = item_paint(node);
    let raster = crate::retained_layers::device_bounds(bounds, scale);
    let grouped = is_paint_viewport(paint)
        || is_fractional_canvas_viewport(node, layout, scale)
        || matches!(
            paint,
            ItemPaint::Pane
                | ItemPaint::CustomItem
                | ItemPaint::Button(ButtonStyle::Push | ButtonStyle::Tool | ButtonStyle::Round)
                | ItemPaint::SplitHandle
        )
        || matches!(paint, ItemPaint::Rectangle)
            && (!node.children.is_empty()
                || square_fill.unwrap_or_else(|| {
                    crate::rectangle::Solid::from_node(node, layout, scale)
                        .is_some_and(|rectangle| !rectangle.uses_mask())
                }));
    if grouped
        && node.opacity() == 1.0
        && !node.boolean("cache-rendering-hint", false)
        && !layout.allows_overflow()
        && layout.world_transform().is_identity()
        && !layout.has_ancestor_clip_chain()
        && layout.table_pane_clip().is_none()
        && !node
            .properties
            .keys()
            .any(|name| name.starts_with("drop-shadow-"))
        && crate::pixel_aligned(bounds, scale)
    {
        // These painters clip their whole group with an axis-aligned scissor.
        // At integral edges the first outside pixel has zero coverage.
        raster
    } else {
        // Cover antialiasing and quantization in the general case.
        raster.inset(-2.0)
    }
}

fn has_edge_effect(node: &Node) -> bool {
    node.length(Prop::BORDER_WIDTH)
        .is_some_and(|width| width > 0.0)
        || node
            .properties
            .keys()
            .any(|name| name.starts_with("drop-shadow-") || name.starts_with("inner-shadow-"))
}

pub(super) fn window_uses_only_clear(node: &Node, layout: &LayoutNode, scale: f32) -> bool {
    !has_edge_effect(node)
        && (!node.properties.contains_key(Prop::BACKGROUND)
            || crate::window_clear_background(node, layout, layout.bounds, scale).is_some())
}

pub(super) fn paintless_container(node: &Node) -> bool {
    matches!(
        item_paint(node),
        ItemPaint::Rectangle
            | ItemPaint::DropArea
            | ItemPaint::Container(
                ContainerPaint::Row
                    | ContainerPaint::Horizontal
                    | ContainerPaint::Vertical
                    | ContainerPaint::BoxOrFlow
                    | ContainerPaint::Grid
                    | ContainerPaint::Split
                    | ContainerPaint::ButtonContent
            )
    ) && node.opacity() == 1.0
        && !node.properties.contains_key(Prop::BACKGROUND)
        && !has_edge_effect(node)
}

/// Opaque square container surfaces can be replayed through the damage scissor.
pub(crate) fn can_clip_surface(node: &Node, layout: &LayoutNode, frame: PaintFrame<'_>) -> bool {
    let paint = item_paint(node);
    if !matches!(paint, ItemPaint::Rectangle | ItemPaint::Pane)
        || node.children.is_empty()
        || node.opacity() != 1.0
        || node.boolean("cache-rendering-hint", false)
        || layout.allows_overflow()
        || !layout.world_transform().is_identity()
        || layout.has_ancestor_clip_chain()
        || layout.table_pane_clip().is_some()
        || has_edge_effect(node)
        || xrack_layout::corner_radii(node, layout.bounds) != [0.0; 4]
        || !crate::pixel_aligned(layout.bounds.intersect(layout.clip), frame.scale)
    {
        return false;
    }
    match node.properties.get(Prop::BACKGROUND) {
        Some(xrack_runtime::PropertyRef::Color(color))
        | Some(xrack_runtime::PropertyRef::Brush(&xrack_runtime::Brush::Solid(color))) => {
            color.0 & 0xff == 0xff
        }
        None if matches!(paint, ItemPaint::Pane) => {
            frame.theme.role(Role::Surface).0 & 0xff == 0xff
        }
        _ => false,
    }
}

pub(super) fn paint_extent(node: &Node, layout: &LayoutNode, frame: PaintFrame<'_>) -> Rect {
    if let Some(ink) = crate::vector::canvas_path_extent(node, layout.bounds) {
        return layout.window_bounds(layout.clip.intersect(ink));
    }
    if layout.allows_overflow() {
        return layout.window_bounds(layout.clip);
    }
    let bounds = if node
        .properties
        .keys()
        .any(|name| name.starts_with("drop-shadow-"))
    {
        let scale = frame.scale * layout.world_transform().max_scale();
        shadow::OuterShadow::for_node(node, layout.bounds, scale, frame.theme.role(Role::Border))
            .map_or(layout.bounds, |shadow| {
                shadow::union(layout.bounds, shadow.paint_bounds())
            })
    } else {
        layout.bounds
    };
    // Overflowing children are still inside this parent's paint group.
    // The clip is in the node's local coordinate space.
    layout.window_bounds(layout.clip.intersect(bounds))
}

pub(crate) fn intersects_damage(
    node: &Node,
    layout: &LayoutNode,
    frame: PaintFrame<'_>,
    damage: crate::PaintDamage<'_>,
) -> bool {
    let extent = paint_extent(node, layout, frame);
    shadow::nonempty(extent)
        && damage
            .regions
            .intersects(device_extent(node, layout, extent, frame.scale, None))
}
