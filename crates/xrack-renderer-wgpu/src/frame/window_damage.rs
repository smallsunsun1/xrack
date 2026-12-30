use crate::{LayoutNode, Node, PaintFrame, Palette, Rect, Renderer, Role, TextMeasurer, shadow};
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
    time::Duration,
};
use web_time::Instant;
use xrack_layout::PaintPath;
use xrack_layout::item::{ButtonStyle, ContainerPaint, ItemPaint, paint as item_paint};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::PropertyId as Prop;
use xrack_runtime::{CAPTURE_TEXTURE_PREFIX, ItemKind, SceneFeature};

/// A nonempty rectangle in physical window pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DamageRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl DamageRect {
    fn from_rect(rect: Rect) -> Self {
        Self {
            x: rect.x as u32,
            y: rect.y as u32,
            width: rect.width as u32,
            height: rect.height as u32,
        }
    }

    pub(crate) fn as_rect(self) -> Rect {
        Rect::new(
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        )
    }
}

const COMPACT_REGIONS: usize = 64;
const MAX_REGIONS: usize = 256;
const MAX_FILL_PIECES: usize = 16;

/// Disjoint rectangles whose contents can be redrawn in one paint traversal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageRegions {
    rects: [DamageRect; MAX_REGIONS],
    len: usize,
    max_height: u32,
    merged_to_fit: bool,
}

impl Default for DamageRegions {
    fn default() -> Self {
        Self {
            rects: [DamageRect::default(); MAX_REGIONS],
            len: 0,
            max_height: 0,
            merged_to_fit: false,
        }
    }
}

impl DamageRegions {
    pub fn rectangles(&self) -> &[DamageRect] {
        &self.rects[..self.len]
    }

    fn intersects(&self, extent: Rect) -> bool {
        self.rectangles()
            .iter()
            .any(|rect| overlap(rect.as_rect(), extent))
    }

    fn extend(&mut self, other: &Self) -> bool {
        self.merged_to_fit |= other.merged_to_fit;
        other
            .rectangles()
            .iter()
            .all(|rect| self.insert(rect.as_rect()))
    }

    fn extend_or_union(&mut self, other: &Self) {
        if self.extend(other) {
            return;
        }
        let extent = self
            .rectangles()
            .iter()
            .chain(other.rectangles())
            .map(|rect| rect.as_rect())
            .reduce(shadow::union)
            .unwrap_or_default();
        *self = Self::default();
        self.insert(extent);
    }

    // Restart when a union grows. That union may reach an earlier rectangle.
    fn insert(&mut self, mut extent: Rect) -> bool {
        if !shadow::nonempty(extent) {
            return true;
        }
        let mut index = self.first_possible_overlap(extent.y);
        while index < self.len {
            let region = self.rects[index].as_rect();
            if region.y >= extent.y + extent.height {
                break;
            }
            if region.y + region.height <= extent.y {
                index += 1;
                continue;
            }
            if overlap(region, extent) {
                if shadow::union(extent, region) == region {
                    return true;
                }
                extent = shadow::union(extent, region);
                self.remove(index);
                index = self.first_possible_overlap(extent.y);
            } else {
                index += 1;
            }
        }
        if matches!(self.len, COMPACT_REGIONS | MAX_REGIONS) {
            if let Some((neighbor, merged)) = self.neighbor_union(extent) {
                self.remove(neighbor);
                extent = merged;
                self.merged_to_fit = true;
            } else if self.merge_existing_neighbors(extent) {
                self.merged_to_fit = true;
            } else if self.len == MAX_REGIONS {
                return false;
            }
        }
        let region = DamageRect::from_rect(extent);
        let index = self
            .rectangles()
            .partition_point(|rect| (rect.y, rect.x) < (region.y, region.x));
        self.insert_at(index, region);
        true
    }

    fn first_possible_overlap(&self, y: f32) -> usize {
        if self.len < COMPACT_REGIONS {
            return 0;
        }
        // Regions are sorted by y. Even the tallest one in this prefix ends
        // above the new rectangle, so none can take part in the merge.
        self.rectangles()
            .partition_point(|rect| rect.y as f32 + self.max_height as f32 <= y)
    }

    fn insert_at(&mut self, index: usize, region: DamageRect) {
        self.rects.copy_within(index..self.len, index + 1);
        self.rects[index] = region;
        self.len += 1;
        self.max_height = self.max_height.max(region.height);
    }

    fn remove(&mut self, index: usize) {
        self.len -= 1;
        self.rects.copy_within(index + 1..=self.len, index);
        self.rects[self.len] = DamageRect::default();
    }

    fn neighbor_union(&self, extent: Rect) -> Option<(usize, Rect)> {
        let mut best: Option<(usize, Rect, f32)> = None;
        for (index, neighbor) in self.rectangles().iter().enumerate() {
            let Some(merged) = bounded_union(extent, neighbor.as_rect()) else {
                continue;
            };
            let size = merged.width * merged.height;
            if best.is_some_and(|(_, _, cost)| cost <= size)
                || self
                    .rectangles()
                    .iter()
                    .enumerate()
                    .any(|(other, rect)| index != other && overlap(rect.as_rect(), merged))
            {
                continue;
            }
            best = Some((index, merged, size));
        }
        best.map(|(index, merged, _)| (index, merged))
    }

    fn merge_existing_neighbors(&mut self, incoming: Rect) -> bool {
        let mut best: Option<(usize, usize, Rect, f32)> = None;
        let mut check = |first: usize, second: usize| {
            let Some(merged) =
                bounded_union(self.rects[first].as_rect(), self.rects[second].as_rect())
            else {
                return;
            };
            let size = merged.width * merged.height;
            if best.is_none_or(|(_, _, _, cost)| size < cost)
                && !overlap(merged, incoming)
                && !self.rectangles().iter().enumerate().any(|(index, rect)| {
                    index != first && index != second && overlap(merged, rect.as_rect())
                })
            {
                best = Some((first, second, merged, size));
            }
        };
        for left in 0..self.len - 1 {
            check(left, left + 1);
        }
        // The row order finds horizontal neighbors. Also look along columns
        // without searching all pairs in an overflowing plan.
        let mut columns: [usize; MAX_REGIONS] = std::array::from_fn(|index| index);
        let columns = &mut columns[..self.len];
        columns.sort_unstable_by_key(|&index| (self.rects[index].x, self.rects[index].y));
        for pair in columns.windows(2) {
            check(pair[0], pair[1]);
        }
        let Some((a, b, merged, _)) = best else {
            return false;
        };
        self.remove(a.max(b));
        self.remove(a.min(b));
        self.insert(merged)
    }
}

fn bounded_union(first: Rect, second: Rect) -> Option<Rect> {
    // Small gaps are cheaper to replay than a complete window. Bound both
    // the absolute and relative increase for each merge.
    const MAX_EXTRA_PIXELS: f32 = 256.0;
    let merged = shadow::union(first, second);
    let sum = first.width * first.height + second.width * second.height;
    let extra = merged.width * merged.height - sum;
    (extra <= MAX_EXTRA_PIXELS.min(sum / 3.0)).then_some(merged)
}

struct SolidUpdate {
    region: DamageRect,
    pixels: SolidPixels,
}

enum SolidPixels {
    Single([u8; 4]),
    Pieces(Vec<(DamageRect, [u8; 4])>),
}

impl SolidUpdate {
    fn write_pixels(&self, destination: &mut [u8], stride: usize, bgra: bool) {
        let texture_color = |mut color: [u8; 4]| {
            if bgra {
                color.swap(0, 2);
            }
            color
        };
        let fill_pixels = |bytes: &mut [u8], color: [u8; 4]| {
            for pixel in bytes.chunks_exact_mut(4) {
                pixel.copy_from_slice(&color);
            }
        };
        let region = self.region;
        let row_bytes = region.width as usize * 4;
        match &self.pixels {
            SolidPixels::Single(color) => {
                let color = texture_color(*color);
                if stride == row_bytes {
                    fill_pixels(destination, color);
                } else {
                    for row in destination.chunks_exact_mut(stride) {
                        fill_pixels(&mut row[..row_bytes], color);
                    }
                }
            }
            SolidPixels::Pieces(fills) => {
                for &(fill, color) in fills {
                    let color = texture_color(color);
                    let left = (fill.x - region.x) as usize * 4;
                    let width = fill.width as usize * 4;
                    let first_row = (fill.y - region.y) as usize;
                    for row in first_row..first_row + fill.height as usize {
                        let start = row * stride + left;
                        fill_pixels(&mut destination[start..start + width], color);
                    }
                }
            }
        }
    }

    fn destination<'a>(&self, texture: &'a wgpu::Texture) -> wgpu::TexelCopyTextureInfo<'a> {
        let rect = self.region;
        wgpu::TexelCopyTextureInfo {
            origin: wgpu::Origin3d {
                x: rect.x,
                y: rect.y,
                z: 0,
            },
            ..texture.as_image_copy()
        }
    }

    fn extent(&self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: self.region.width,
            height: self.region.height,
            depth_or_array_layers: 1,
        }
    }
}

fn split_uncovered(piece: Rect, covered: Rect, rest: &mut Vec<Rect>) {
    let right = covered.x + covered.width;
    let bottom = covered.y + covered.height;
    let pieces = [
        Rect::new(piece.x, piece.y, piece.width, covered.y - piece.y),
        Rect::new(
            piece.x,
            bottom,
            piece.width,
            piece.y + piece.height - bottom,
        ),
        Rect::new(piece.x, covered.y, covered.x - piece.x, covered.height),
        Rect::new(
            right,
            covered.y,
            piece.x + piece.width - right,
            covered.height,
        ),
    ];
    rest.extend(pieces.into_iter().filter(|&piece| shadow::nonempty(piece)));
}

fn overlap(first: Rect, second: Rect) -> bool {
    shadow::nonempty(first.intersect(second))
}

/// Work performed to update the persistent window image, in physical pixels.
// Keep the bounded region list inline so repaint planning and reporting do not allocate.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowDamage {
    Full,
    Partial {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    PartialRegions(DamageRegions),
    Unchanged,
}

impl WindowDamage {
    fn regions(&self) -> Option<DamageRegions> {
        match self {
            Self::Partial {
                x,
                y,
                width,
                height,
            } => {
                let mut regions = DamageRegions::default();
                regions.insert_at(
                    0,
                    DamageRect {
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                    },
                );
                Some(regions)
            }
            Self::PartialRegions(regions) => Some(*regions),
            Self::Full | Self::Unchanged => None,
        }
    }

    fn between(before: &Scene, after: &Scene) -> Self {
        if before.style != after.style {
            return Self::Full;
        }
        let same_geometry = Rc::ptr_eq(&before.geometry, &after.geometry);
        let mut damage = after.paint_updates;
        if !before.viewport_damage(after, &mut damage) {
            return Self::Full;
        }
        if same_geometry {
            // Input-only changes can compare sparse state on retained bounds.
            // Editors and active drop outlines can repaint at an unchanged path.
            if !before.input.iter().chain(&after.input).all(|(&index, _)| {
                !before.input_changed(index, after, index)
                    || damage.insert(after.geometry.items[index].extent)
            }) {
                return Self::Full;
            }
        } else if !damage.extend(&before.paint_since_geometry)
            || !before.changed_geometry(after, &mut damage)
        {
            return Self::Full;
        }
        if same_geometry {
            after.geometry.resolve_stable_damage(damage)
        } else {
            Self::resolve_damage(damage, &after.geometry, &before.geometry.batches)
        }
    }

    fn resolve_damage(
        mut damage: DamageRegions,
        geometry: &Geometry,
        previous_batches: &[Rect],
    ) -> Self {
        if damage.len == 0 {
            return Self::Unchanged;
        }
        // Bound large texture replays independently of the CPU savings
        // estimate used to choose whether an eligible plan is profitable.
        let maximum_area = geometry.index.viewport.width * geometry.index.viewport.height * 0.7;
        // Preserve complete overlapping paint groups and batches, including
        // their original coverage math. A group crossing two regions merges them.
        for _ in 0..4 {
            let old = damage;
            for region in old.rectangles() {
                let query = region.as_rect();
                if !geometry.index.visit(query, |entry, extent, _| {
                    // The plan can only grow. A painter already inside this
                    // region needs no further merge or search of the list.
                    extent.intersect(query) == extent
                        || geometry.replay_index.as_ref().is_some_and(|replay| {
                            replay.children[entry].is_some_and(|child| child.clipped_surface)
                        })
                        || damage.insert(extent)
                }) {
                    return Self::Full;
                }
                if !previous_batches
                    .iter()
                    .filter(|&&extent| overlap(extent, query))
                    .all(|&extent| damage.insert(extent))
                {
                    return Self::Full;
                }
            }
            let area: f32 = damage
                .rectangles()
                .iter()
                .map(|r| r.width as f32 * r.height as f32)
                .sum();
            if area >= maximum_area {
                return Self::Full;
            }
            if damage == old {
                return if let [
                    DamageRect {
                        x,
                        y,
                        width,
                        height,
                    },
                ] = damage.rectangles()
                {
                    Self::Partial {
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                    }
                } else {
                    Self::PartialRegions(damage)
                };
            }
        }
        Self::Full
    }
}

struct Scene {
    root: Node,
    layout: Option<Rc<LayoutNode>>,
    geometry: Rc<Geometry>,
    input: BTreeMap<usize, PaintInput>,
    active_viewports: Vec<usize>,
    style: SceneStyle,
    paint_updates: DamageRegions,
    paint_since_geometry: DamageRegions,
}

struct SceneStyle {
    theme: Palette,
    font_context: Rc<()>,
    font_style: (u16, bool, Option<f32>),
    font_scale: xrack_layout::FontScale,
    generation: u64,
}

impl PartialEq for SceneStyle {
    fn eq(&self, other: &Self) -> bool {
        self.theme == other.theme
            && Rc::ptr_eq(&self.font_context, &other.font_context)
            && self.font_style == other.font_style
            && self.font_scale == other.font_scale
            && self.generation == other.generation
    }
}

impl Scene {
    fn capture(
        renderer: &Renderer,
        scene: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        target: &wgpu::Texture,
        previous: &mut Option<Self>,
    ) -> Option<(Self, Option<WindowDamage>)> {
        let input = frame.input;
        if !matches!(item_paint(scene), ItemPaint::Window)
            || scene.opacity() != 1.0
            || !layout.local_transform().is_identity()
            || !window_uses_only_clear(scene, layout, frame.scale)
            || renderer.inspection_outline.is_some()
            || frame
                .transitions
                .is_some_and(crate::StackTransitions::is_active)
            || input.overlay_layers(layout).next().is_some()
            || input.opening_drawer_preview(scene, layout).is_some()
            || input.table_validation_popup(scene, layout).is_some()
            || input.tooltip_popup(scene, layout).is_some()
            || input.touch_selection_target().is_some()
            || input.choice_menu(scene, layout).is_some()
            || !input.menu_panels(scene, layout).is_empty()
        {
            return None;
        }
        let (_, weight, italic, size) = renderer.text.default_style();
        let style = SceneStyle {
            theme: frame.theme,
            font_context: renderer.text.context_key().clone(),
            font_style: (weight, italic, size),
            font_scale: renderer.text.font_scale(),
            generation: renderer.scene_generation,
        };
        let layout_key = frame.prepared_layout.cloned();
        if let Some(last) = previous.as_mut()
            && last.style == style
            && last.geometry.scale == frame.scale
            && last.geometry.index.viewport.width == target.width() as f32
            && last.geometry.index.viewport.height == target.height() as f32
            && let Some(layout) = frame.prepared_layout
            && let Some(damage) = last.update_rectangles(scene, layout, frame)
        {
            let current = previous.take()?;
            let planned = WindowDamage::resolve_damage(damage, &current.geometry, &[]);
            return Some((current, Some(planned)));
        }
        let previous = previous.as_ref();
        let mut paint_updates = DamageRegions::default();
        let mut paint_since_geometry = DamageRegions::default();
        let can_reuse = previous.filter(|previous| {
            previous.style == style
                && same_layout(previous.layout.as_ref(), layout_key.as_ref())
                && previous.geometry.scale == frame.scale
                && previous.geometry.index.viewport.width == target.width() as f32
                && previous.geometry.index.viewport.height == target.height() as f32
                && (previous.root.shares_storage_with(scene)
                    || collect_local_paint_changes(
                        &previous.root,
                        scene,
                        layout,
                        frame,
                        previous.geometry.index.viewport,
                        &mut paint_updates,
                    ))
        });
        let geometry = if let Some(previous) = can_reuse {
            // This history is replayed only when the index is replaced.
            // Keep the current frame's independently bounded paint updates.
            paint_since_geometry = previous.paint_since_geometry;
            paint_since_geometry.extend_or_union(&paint_updates);
            previous.geometry.index.enable_grid();
            previous.geometry.clone()
        } else {
            paint_updates = DamageRegions::default();
            let viewport = Rect::new(0.0, 0.0, target.width() as f32, target.height() as f32);
            let replay = can_replay_children(scene, layout, frame);
            let mut geometry = Geometry::new(viewport, frame.scale, target.format(), replay);
            let previous = previous.filter(|previous| previous.style == style);
            geometry.capture_item(scene, layout, &mut Vec::new(), 0, frame, previous)?;
            xrack_runtime::update_profile::build_window_geometry();
            Rc::new(geometry)
        };
        Some((
            Self {
                root: scene.clone(),
                layout: layout_key,
                input: geometry.paint_input(frame),
                active_viewports: geometry.active_viewports(scene, layout, frame),
                geometry,
                style,
                paint_updates,
                paint_since_geometry,
            },
            None,
        ))
    }

    fn update_rectangles(
        &mut self,
        scene: &Node,
        layout: &Rc<LayoutNode>,
        frame: PaintFrame<'_>,
    ) -> Option<DamageRegions> {
        // Batch records and root children keep their existing paint order.
        // Validate every change before updating the previous frame.
        let geometry = Rc::get_mut(&mut self.geometry)?;
        let replay = geometry.replay_index.as_ref()?;
        let children = &replay.children;
        let before = self.layout.as_ref()?;
        if Rc::ptr_eq(before, layout)
            || !self.root.same_own_paint_inputs(scene)
            || before.children.len() != layout.children.len()
            || !layout.world_transform().is_identity()
            || before.bounds != layout.bounds
            || before.clip != layout.clip
        {
            return None;
        }
        if children.len() != geometry.index.entries.len() {
            return None;
        }
        let changes = layout.window_child_changes_from(before, &self.root, scene);
        if changes.is_none()
            && (!replay.groups[0].opaque
                || children.len() != scene.children.len()
                || children.len() != self.root.children.len()
                || children.len() + 1 != geometry.items.len()
                || !layout
                    .paint_paths()
                    .eq(children.iter().flatten().map(|child| child.path)))
        {
            return None;
        }
        let projected = changes.into_iter().flatten().filter_map(|(path, _)| {
            let entry = replay.entry_for_path(path);
            if entry.is_none() {
                let clipped = |root: &Node, layout: &LayoutNode| {
                    root.at_path(path)
                        .zip(layout.at_path(path))
                        .is_some_and(|(node, item)| {
                            !shadow::nonempty(paint_extent(node, item, frame))
                        })
                };
                // A leaf wholly outside its ancestor clip has no index record.
                if clipped(&self.root, before) && clipped(scene, layout) {
                    return None;
                }
            }
            Some(entry)
        });
        let scan_count = if changes.is_some() { 0 } else { children.len() };
        let scan = (0..scan_count).map(Some);
        let mut damage = DamageRegions::default();
        let mut updates = Vec::new();
        for entry in projected.chain(scan) {
            let entry = entry?;
            let child = children[entry]?;
            if geometry.items[child.item].opaque_bounds.is_none() {
                return None;
            }
            let item = child.item;
            let parent = &replay.groups[child.group].path;
            let old_node = self.root.at_path(parent)?.at_path(child.path.as_slice())?;
            let new_node = scene.at_path(parent)?.at_path(child.path.as_slice())?;
            let prior = before.at_path(parent)?.at_path(child.path.as_slice())?;
            let placed = layout.at_path(parent)?.at_path(child.path.as_slice())?;
            if prior.visible != placed.visible
                || prior.clip != placed.clip
                || prior.enabled != placed.enabled
            {
                return None;
            }
            if prior.bounds == placed.bounds && old_node.shares_storage_with(new_node) {
                continue;
            }
            if !old_node.same_own_paint_except_position_and_background(new_node)
                || !placed.world_transform().is_identity()
                || can_clip_surface(new_node, placed, frame)
                || updates.len() == MAX_REGIONS
            {
                return None;
            }
            let rectangle = crate::rectangle::Solid::from_node(new_node, placed, frame.scale)?;
            let (opaque, _) = rectangle.opaque_rect()?;
            let opaque = crate::retained_layers::device_bounds(opaque, frame.scale);
            let logical = paint_extent(new_node, placed, frame);
            let extent = device_extent(new_node, placed, logical, frame.scale, Some(true))
                .intersect(geometry.index.viewport);
            if !shadow::nonempty(extent)
                || !damage.insert(geometry.index.entries[entry].0)
                || !damage.insert(extent)
            {
                return None;
            }
            updates.push((entry, item, new_node, placed.bounds, extent, opaque));
        }
        if updates.is_empty() && changes.is_none() {
            return None;
        }
        let input = geometry.paint_input(frame);
        for &index in self.input.keys().chain(input.keys()) {
            let previous = self.input.get(&index).copied().unwrap_or_default();
            let current = input.get(&index).copied().unwrap_or_default();
            if previous.needs_damage(current) && !damage.insert(geometry.items[index].extent) {
                return None;
            }
        }
        let active_viewports = geometry.active_viewports(scene, layout, frame);
        for &position in self.active_viewports.iter().chain(&active_viewports) {
            if !damage.insert(geometry.items[geometry.islands[position].item].extent) {
                return None;
            }
        }
        geometry.index.enable_grid();
        for (entry, item, node, bounds, extent, opaque) in updates {
            geometry.reposition(entry, extent);
            let item = &mut geometry.items[item];
            item.node = node.clone();
            item.bounds = bounds;
            item.extent = extent;
            item.opaque_bounds = Some(opaque);
        }
        self.root = scene.clone();
        self.layout = Some(layout.clone());
        self.input = input;
        self.active_viewports = active_viewports;
        self.paint_updates = damage;
        Some(damage)
    }

    fn viewport_damage(&self, after: &Self, damage: &mut DamageRegions) -> bool {
        let old = &self.geometry.islands;
        let new = &after.geometry.islands;
        if old.len() != new.len() {
            return false;
        }
        let same_layout = same_layout(self.layout.as_ref(), after.layout.as_ref());
        old.iter()
            .zip(new)
            .enumerate()
            .all(|(position, (old, new))| {
                let before = &self.geometry.items[old.item];
                let current = &after.geometry.items[new.item];
                if before.path != current.path {
                    return false;
                }
                let active = self.active_viewports.binary_search(&position).is_ok()
                    || after.active_viewports.binary_search(&position).is_ok();
                // Scrolling changes the viewport's placement even when
                // its large scene subtree is mostly unchanged.
                let unchanged = !active
                    && (Rc::ptr_eq(&old.work, &new.work)
                        || ((same_layout
                            || self.layout.as_ref().zip(after.layout.as_ref()).is_some_and(
                                |(old, new)| {
                                    old.at_path(&before.path) == new.at_path(&current.path)
                                },
                            ))
                            && (before.node.shares_storage_with(&current.node)
                                || before.node == current.node)));
                unchanged || damage.insert(before.extent) && damage.insert(current.extent)
            })
    }

    fn input_changed(&self, old: usize, after: &Self, new: usize) -> bool {
        let old = self.input.get(&old).copied().unwrap_or_default();
        let new = after.input.get(&new).copied().unwrap_or_default();
        old.needs_damage(new)
    }

    fn changed_geometry(&self, after: &Self, damage: &mut DamageRegions) -> bool {
        let old = &self.geometry.items;
        let new = &after.geometry.items;
        let same = |i: usize, j: usize| old[i].same(&new[j]) && !self.input_changed(i, after, j);
        let first = (0..old.len().min(new.len()))
            .take_while(|&i| same(i, i))
            .count();
        if old.len() == new.len() {
            for i in first..old.len() {
                if !same(i, i) && (!damage.insert(old[i].extent) || !damage.insert(new[i].extent)) {
                    return false;
                }
            }
        } else {
            let suffix = (0..old.len().min(new.len()) - first)
                .take_while(|&i| same(old.len() - 1 - i, new.len() - 1 - i))
                .count();
            if !old[first..old.len() - suffix]
                .iter()
                .chain(&new[first..new.len() - suffix])
                .all(|item| damage.insert(item.extent))
            {
                return false;
            }
        }
        let old = &self.geometry.batches;
        let new = &after.geometry.batches;
        let shared = old.len().min(new.len());
        old.iter()
            .zip(new)
            .all(|(&old, &new)| old == new || damage.insert(old) && damage.insert(new))
            && old[shared..]
                .iter()
                .chain(&new[shared..])
                .all(|&extent| damage.insert(extent))
    }
}

// Canvas path nodes carry only their resolved drawing inputs. A brush change
// cannot alter their coverage footprint or participation in a primitive run.
fn same_canvas_path_geometry(before: &Node, after: &Node) -> bool {
    let canvas_path = |node: &Node| {
        matches!(item_paint(node), ItemPaint::Vector)
            && node.boolean("__canvas-path", false)
            && node.children.is_empty()
    };
    let geometry =
        |(name, _): &(&&str, &xrack_runtime::Value)| !matches!(**name, "fill" | "stroke");
    canvas_path(before)
        && canvas_path(after)
        && before
            .properties
            .iter()
            .filter(geometry)
            .eq(after.properties.iter().filter(geometry))
}

fn collect_local_paint_changes(
    before: &Node,
    after: &Node,
    layout: &LayoutNode,
    frame: PaintFrame<'_>,
    viewport: Rect,
    damage: &mut DamageRegions,
) -> bool {
    if is_paint_viewport(item_paint(before))
        || is_fractional_canvas_viewport(before, layout, frame.scale)
        || before.children.len() != after.children.len()
        || after.children.len() != layout.children.len()
    {
        return false;
    }
    if !before.same_own_paint_inputs(after) {
        if before.same_custom_paint_geometry(after) || same_canvas_path_geometry(before, after) {
            let extent = paint_extent(after, layout, frame);
            return damage.insert(
                device_extent(after, layout, extent, frame.scale, None).intersect(viewport),
            );
        }
        if !matches!(item_paint(after), ItemPaint::Rectangle)
            || !after.children.is_empty()
            || !before.same_own_paint_except_background(after)
        {
            return false;
        }
        let (Some(old_color), Some(new_color)) = (
            before.color(Prop::BACKGROUND),
            after.color(Prop::BACKGROUND),
        ) else {
            return false;
        };
        let Some(new) = crate::rectangle::Solid::from_node(after, layout, frame.scale) else {
            return false;
        };
        let old_alpha = old_color.0 & 0xff;
        let new_alpha = new_color.0 & 0xff;
        // The layout and remaining paint inputs already match. With equal
        // alpha, the previous fill has the same coverage and visibility.
        let old = if old_alpha == new_alpha {
            new
        } else {
            let Some(old) = crate::rectangle::Solid::from_node(before, layout, frame.scale) else {
                return false;
            };
            old
        };
        if !old.visible() && !new.visible() {
            return true;
        }
        if !old.visible() || !new.visible() || (old_alpha == 0xff) != (new_alpha == 0xff) {
            return false;
        }
        let bounds = paint_extent(after, layout, frame);
        return damage.insert(
            device_extent(after, layout, bounds, frame.scale, Some(!new.uses_mask()))
                .intersect(viewport),
        );
    }
    before
        .children
        .iter()
        .zip(&after.children)
        .zip(&layout.children)
        .all(|((before, after), layout)| {
            before.shares_storage_with(after)
                || collect_local_paint_changes(before, after, layout, frame, viewport, damage)
        })
}

fn same_layout(old: Option<&Rc<LayoutNode>>, new: Option<&Rc<LayoutNode>>) -> bool {
    old.zip(new).is_some_and(|(old, new)| Rc::ptr_eq(old, new))
}

struct CachedDamage {
    seed: Box<[DamageRect]>,
    merged_to_fit: bool,
    expanded: WindowDamage,
}

struct Geometry {
    // Native nodes draw within their own bounds. Their Rust registration and
    // mount can disappear even when the caller reuses an identical scene.
    custom_items: Vec<xrack_runtime::CustomPaintLifetime>,
    items: Vec<Item>,
    batches: Vec<Rect>,
    paths: BTreeMap<Vec<usize>, usize>,
    // Text state and synthetic button presses can change without a pointer event.
    independent: Vec<usize>,
    islands: Vec<PaintViewport>,
    capture_images: BTreeMap<String, Vec<usize>>,
    index: PaintIndex,
    replay_index: Option<PaintReplayIndex>,
    damage_plans: RefCell<VecDeque<CachedDamage>>,
    scale: f32,
}

pub(crate) type PaintReplay<'a> = BTreeMap<&'a [usize], Vec<crate::PaintChild>>;

/// The layout's bounded consumers, used after offscreen producers report
/// which published attachments actually changed.
pub(crate) struct WindowCaptureDamage<'a> {
    geometry: &'a Geometry,
    work: WindowDamage,
}

impl WindowCaptureDamage<'_> {
    pub(crate) fn resolve(
        &mut self,
        other_textures_changed: bool,
        changed: &BTreeSet<String>,
    ) -> Option<DamageRegions> {
        self.work = if other_textures_changed {
            WindowDamage::Full
        } else {
            self.geometry.with_capture_damage(self.work, changed)
        };
        match self.work {
            WindowDamage::Unchanged => Some(DamageRegions::default()),
            _ => self.work.regions(),
        }
    }

    pub(crate) fn replay(&self, regions: &DamageRegions) -> Option<PaintReplay<'_>> {
        if regions.rectangles().is_empty() {
            return None;
        }
        self.geometry.damaged_children(regions)
    }
}

struct PaintReplayIndex {
    // One entry per spatial index record. Batch bounds have no child.
    children: Vec<Option<IndexedChild>>,
    groups: Vec<ReplayGroup>,
}

struct ReplayGroup {
    path: Vec<usize>,
    opaque: bool,
    first_entry: usize,
}

#[derive(Clone, Copy)]
struct IndexedChild {
    group: usize,
    path: PaintPath,
    item: usize,
    // A panel is selected by its whole bounds, then paints only inside the damage.
    clipped_surface: bool,
}

impl PaintReplayIndex {
    fn entry_for_path(&self, path: &[usize]) -> Option<usize> {
        // The longest matching group owns this item in the paint order.
        // Transparent repeat wrappers stay in the scene path.
        let (group, child) = self
            .groups
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, group)| {
                let child = PaintPath::from_indices(path.strip_prefix(group.path.as_slice())?)?;
                Some((index, child))
            })?;
        let first_entry = self.groups[group].first_entry;
        let matches = |entry: &Option<IndexedChild>| {
            entry.is_some_and(|entry| entry.group == group && entry.path == child)
        };
        let candidate = first_entry.checked_add(child.direct_index().unwrap_or(0))?;
        if self.children.get(candidate).is_some_and(matches) {
            return Some(candidate);
        }
        self.children[first_entry..]
            .iter()
            .position(matches)
            .map(|offset| first_entry + offset)
    }
}

struct PaintViewport {
    item: usize,
    // Sharing this handle across snapshots certifies that the viewport's
    // node and complete layout are unchanged.
    work: Rc<u32>,
}

impl Geometry {
    fn new(viewport: Rect, scale: f32, format: wgpu::TextureFormat, can_replay: bool) -> Self {
        let replay_index = (can_replay
            && matches!(
                format,
                wgpu::TextureFormat::Rgba8Unorm
                    | wgpu::TextureFormat::Rgba8UnormSrgb
                    | wgpu::TextureFormat::Bgra8Unorm
                    | wgpu::TextureFormat::Bgra8UnormSrgb
            ))
        .then(|| PaintReplayIndex {
            children: Vec::new(),
            groups: vec![ReplayGroup {
                path: Vec::new(),
                opaque: true,
                first_entry: 0,
            }],
        });
        Self {
            custom_items: Vec::new(),
            items: Vec::new(),
            batches: Vec::new(),
            paths: BTreeMap::new(),
            independent: Vec::new(),
            islands: Vec::new(),
            capture_images: BTreeMap::new(),
            index: PaintIndex::new(viewport),
            replay_index,
            damage_plans: RefCell::default(),
            scale,
        }
    }

    fn with_capture_damage(&self, work: WindowDamage, changed: &BTreeSet<String>) -> WindowDamage {
        if work == WindowDamage::Full || changed.is_empty() {
            return work;
        }
        let mut damage = work.regions().unwrap_or_default();
        for consumers in changed
            .iter()
            .filter_map(|name| self.capture_images.get(name))
        {
            for &item in consumers {
                if !damage.insert(self.items[item].extent) {
                    return WindowDamage::Full;
                }
            }
        }
        self.resolve_stable_damage(damage)
    }

    fn resolve_stable_damage(&self, damage: DamageRegions) -> WindowDamage {
        // Small plans are cheaper to expand than to retain and look up.
        if damage.len <= 32 {
            return WindowDamage::resolve_damage(damage, self, &[]);
        }
        if let Some(plan) = self.damage_plans.borrow().iter().find(|plan| {
            plan.merged_to_fit == damage.merged_to_fit && plan.seed.as_ref() == damage.rectangles()
        }) {
            return plan.expanded;
        }
        let resolved = WindowDamage::resolve_damage(damage, self, &[]);
        if resolved != WindowDamage::Full {
            const MAX_CACHED_PLANS: usize = 24;
            let mut plans = self.damage_plans.borrow_mut();
            if plans.len() == MAX_CACHED_PLANS {
                plans.pop_front();
            }
            plans.push_back(CachedDamage {
                seed: damage.rectangles().into(),
                merged_to_fit: damage.merged_to_fit,
                expanded: resolved,
            });
        }
        resolved
    }

    fn reposition(&mut self, entry: usize, extent: Rect) {
        if self.index.entries[entry].0 != extent {
            self.damage_plans.get_mut().clear();
            self.index.reposition(entry, extent);
        }
    }

    fn patch_key(&self, scene: &Node, region: DamageRect) -> Option<PatchKey> {
        const MAX_PATCH_PIXELS: u64 = 32_768;
        const MAX_PATCH_FILLS: usize = 256;
        if u64::from(region.width) * u64::from(region.height) > MAX_PATCH_PIXELS {
            return None;
        }
        let replay = self.replay_index.as_ref()?;
        let mut fills = Vec::new();
        let supported = self.index.visit(region.as_rect(), |index, _, _| {
            let Some(entry) = replay.children[index] else {
                return true;
            };
            if entry.clipped_surface {
                return true;
            }
            let Some(node) = scene
                .at_path(&replay.groups[entry.group].path)
                .and_then(|node| node.at_path(entry.path.as_slice()))
            else {
                return false;
            };
            match item_paint(node) {
                ItemPaint::Rectangle => {
                    if let Some(color) = node.color(Prop::BACKGROUND) {
                        fills.push((index, color.0));
                    }
                    fills.len() <= MAX_PATCH_FILLS
                }
                ItemPaint::Label | ItemPaint::Text => true,
                _ => false,
            }
        });
        if !supported || fills.is_empty() {
            return None;
        }
        fills.sort_unstable_by_key(|&(index, _)| index);
        Some(PatchKey { region, fills })
    }

    /// The retained index is in paint order. Only accept a topmost, fully
    /// covering native leaf with undecorated rectangular ancestors. A failed
    /// proof uses the ordinary damage replay, including for any overlap.
    fn native_patch(
        &self,
        renderer: &mut Renderer,
        scene: &Node,
        layout: &LayoutNode,
        region: DamageRect,
    ) -> Option<SolidUpdate> {
        let area = region.as_rect();
        let item = self
            .items
            .iter()
            .rev()
            .find(|item| overlap(item.extent, area))?;
        if item.node.kind != ItemKind::CustomItem || item.path.is_empty() {
            return None;
        }
        let (mut node, mut placed) = (scene, layout);
        for &index in &item.path {
            if node.kind != ItemKind::Window
                && (node.kind != ItemKind::Rectangle
                    || !Renderer::is_unpainted_group(node, placed)
                    || placed.child_clip_shape().is_some()
                    || placed.allows_overflow()
                    || !crate::pixel_aligned(placed.bounds, self.scale))
            {
                return None;
            }
            node = node.child_at(index)?;
            placed = placed.child_at(index)?;
        }
        if node.kind != ItemKind::CustomItem
            || !Renderer::plain_native_leaf(node, placed, self.scale)
            || !placed.world_transform().is_identity()
        {
            return None;
        }
        let clip = placed.bounds.intersect(placed.clip);
        if !crate::pixel_aligned(clip, self.scale)
            || area.intersect(clip.scaled(self.scale)) != area
        {
            return None;
        }
        let color = renderer.native_solid(node, placed, self.scale)?;
        Some(SolidUpdate {
            region,
            pixels: SolidPixels::Single(color),
        })
    }

    fn solid_update(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        rect: DamageRect,
        frame: PaintFrame<'_>,
        top: Option<usize>,
    ) -> Option<SolidUpdate> {
        const MAX_PAINTERS: usize = 64;
        let replay = self.replay_index.as_ref()?;
        let background = || {
            crate::window_clear_background(scene, layout, layout.bounds, frame.scale)
                .or_else(|| {
                    (!scene.is_item_delegate() && !scene.properties.contains_key(Prop::BACKGROUND))
                        .then_some(frame.theme.window)
                })
                .filter(|color| color.0 & 0xff == 0xff)
                .map(|color| color.0.to_be_bytes())
        };
        let opaque_source = |entry: IndexedChild| {
            let path = &replay.groups[entry.group].path;
            let node = scene.at_path(path)?.at_path(entry.path.as_slice())?;
            if let Some(bounds) = self.items[entry.item].opaque_bounds {
                let color = node
                    .color(Prop::BACKGROUND)
                    .filter(|color| color.0 & 0xff == 0xff)?;
                return Some((bounds, color.0.to_be_bytes()));
            }
            let layout = layout.at_path(path)?.at_path(entry.path.as_slice())?;
            let (bounds, color) = if entry.clipped_surface
                && crate::rectangle::plain_surface(node, layout)
                && !node.is_item_delegate()
                && crate::pixel_aligned(layout.bounds, frame.scale)
                && can_clip_surface(node, layout, frame)
            {
                (
                    layout.bounds.intersect(layout.clip),
                    node.color(Prop::BACKGROUND)?.0,
                )
            } else {
                return None;
            };
            Some((
                crate::retained_layers::device_bounds(bounds, self.scale),
                color.to_be_bytes(),
            ))
        };
        let region = rect.as_rect();
        let Some(top) = top else {
            return Some(SolidUpdate {
                region: rect,
                pixels: SolidPixels::Single(background()?),
            });
        };
        let (bounds, color) = opaque_source(replay.children[top]?)?;
        if region.intersect(bounds) == region {
            return Some(SolidUpdate {
                region: rect,
                pixels: SolidPixels::Single(color),
            });
        }
        let mut entries = Vec::new();
        let collected = self.index.visit(region, |index, extent, _| {
            if let Some(child) = replay.children[index] {
                entries.push((index, extent, child));
            }
            entries.len() <= MAX_PAINTERS
        });
        if !collected {
            return None;
        }
        // Only the topmost visible painter contributes to a filled piece.
        entries.sort_unstable_by_key(|(index, _, _)| std::cmp::Reverse(*index));
        let mut pending = vec![region];
        let mut remainder = Vec::new();
        let mut fills = Vec::new();
        for (_, extent, entry) in entries {
            if !pending.iter().any(|&piece| overlap(piece, extent)) {
                continue;
            }
            let (bounds, color) = opaque_source(entry)?;
            for piece in pending.drain(..) {
                let painted = piece.intersect(bounds);
                if !shadow::nonempty(painted) {
                    remainder.push(piece);
                    continue;
                }
                fills.push((DamageRect::from_rect(painted), color));
                split_uncovered(piece, painted, &mut remainder);
            }
            std::mem::swap(&mut pending, &mut remainder);
            if fills.len() + pending.len() > MAX_FILL_PIECES {
                return None;
            }
            if pending.is_empty() {
                break;
            }
        }
        if !pending.is_empty() {
            let color = background()?;
            fills.extend(
                pending
                    .into_iter()
                    .map(|piece| (DamageRect::from_rect(piece), color)),
            );
        }
        Some(SolidUpdate {
            region: rect,
            pixels: SolidPixels::Pieces(fills),
        })
    }

    fn top_painter(&self, region: DamageRect) -> Option<usize> {
        let replay = self.replay_index.as_ref()?;
        let mut top = None;
        self.index.visit(region.as_rect(), |index, _, _| {
            if replay.children[index].is_some() && top.is_none_or(|top| index > top) {
                top = Some(index);
            }
            true
        });
        top
    }

    fn damaged_children(&self, regions: &DamageRegions) -> Option<PaintReplay<'_>> {
        let replay = self.replay_index.as_ref()?;
        if replay.children.len() != self.index.entries.len() {
            return None;
        }
        let mut entries = Vec::new();
        for region in regions.rectangles() {
            self.index.visit(region.as_rect(), |index, _, _| {
                entries.push(index);
                true
            });
        }
        // Grid traversal is in spatial order. Replay the original paint order
        // so overlapping children still occlude each other at the same pixels.
        entries.sort_unstable();
        entries.dedup();
        let mut previous = vec![None; replay.groups.len()];
        let mut selected = PaintReplay::new();
        for entry in entries {
            let Some(child) = replay.children[entry] else {
                continue;
            };
            let group = &replay.groups[child.group];
            // A skipped painter still separates batches in a mixed group.
            let last = &mut previous[child.group];
            let flush_before = !group.opaque && last.is_some_and(|prior| prior + 1 != entry);
            *last = Some(entry);
            selected
                .entry(group.path.as_slice())
                .or_default()
                .push(crate::PaintChild {
                    path: child.path,
                    flush_before,
                });
        }
        Some(selected)
    }

    fn active_viewports(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> Vec<usize> {
        if self.islands.is_empty() {
            return Vec::new();
        }
        let input = frame.input;
        if input.scroll_motion_active()
            || input.scroll_bar_captured()
            || input.table_drag_selection_armed()
            || input.table_column_move_claimed()
            || input.table_row_move_claimed()
            || input.table_resize_drag(scene, layout).is_some()
            || input.table_row_resize_drag(scene, layout).is_some()
        {
            return (0..self.islands.len()).collect();
        }
        self.islands
            .iter()
            .enumerate()
            .filter_map(|(position, viewport)| {
                let item = &self.items[viewport.item];
                let active = input
                    .window_paint_targets()
                    .any(|path| path.starts_with(item.path.as_slice()))
                    || input.pointer_position().is_some_and(|point| {
                        item.extent.contains(crate::Point {
                            x: point.x * self.scale,
                            y: point.y * self.scale,
                        })
                    })
                    || [
                        xrack_runtime::Orientation::Horizontal,
                        xrack_runtime::Orientation::Vertical,
                    ]
                    .into_iter()
                    .any(|axis| input.scroll_bar_highlighted(&item.path, axis));
                active.then_some(position)
            })
            .collect()
    }

    fn paint_input(&self, frame: PaintFrame<'_>) -> BTreeMap<usize, PaintInput> {
        let mut states = BTreeMap::new();
        if self.paths.is_empty() && self.independent.is_empty() {
            return states;
        }
        let targeted = frame
            .input
            .window_paint_targets()
            .filter_map(|path| self.paths.get(path));
        for &index in targeted.chain(&self.independent) {
            let item = &self.items[index];
            let state = PaintInput::capture(&item.node, &item.path, frame);
            if state != PaintInput::default() {
                states.insert(index, state);
            }
        }
        states
    }

    fn record_batch(&mut self, run: Option<Rect>) {
        if let Some(run) = run {
            self.batches.push(run);
            if let Some(root) = &mut self.replay_index
                && shadow::nonempty(run)
            {
                root.children.push(None);
            }
            self.index.add(run, 0);
        }
    }

    fn capture_item(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        group: usize,
        frame: PaintFrame<'_>,
        previous: Option<&Scene>,
    ) -> Option<Batchable> {
        let paint = item_paint(node);
        if !layout.visible
            || node.opacity() == 0.0
            || matches!(paint, ItemPaint::Shortcut)
            || node.scene_texture_only()
        {
            return Some(Batchable::Primitives(None));
        }
        if crate::items::canvas::has_effects(node) {
            return None;
        }
        let viewport =
            is_paint_viewport(paint) || is_fractional_canvas_viewport(node, layout, frame.scale);
        let island_work = if viewport {
            frame.prepared_layout?;
            // A frozen viewport can be skipped only if all its visible content
            // has bounded, non-autonomous paint.
            if layout.allows_overflow() {
                return None;
            }
            let retained = previous.and_then(|previous| {
                let viewport = previous.geometry.islands.get(self.islands.len())?;
                let item = &previous.geometry.items[viewport.item];
                (item.path == *path
                    && item.node.shares_storage_with(node)
                    && previous.layout.as_ref()?.at_path(path)? == layout)
                    .then(|| viewport.work.clone())
            });
            Some(match retained {
                Some(work) => work,
                None => Rc::new(static_viewport_work(node, layout)?),
            })
        } else {
            if layout.scroll.is_some() || layout.table_pane_clip().is_some() {
                return None;
            }
            if matches!(paint, ItemPaint::CustomItem) {
                // Keep arbitrary GPU callbacks and autonomous viewport content
                // on the full redraw path. Only mounted local drawings qualify.
                self.custom_items.push(node.custom_paint_lifetime()?);
            } else if !basic_painter(paint) {
                return None;
            }
            None
        };
        let extent = paint_extent(node, layout, frame);
        let bounds = layout.bounds;
        if ![
            extent.x,
            extent.y,
            extent.width,
            extent.height,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
        ]
        .into_iter()
        .all(f32::is_finite)
        {
            return None;
        }
        let rectangle = if matches!(paint, ItemPaint::Rectangle) {
            crate::rectangle::Solid::from_node(node, layout, frame.scale)
        } else {
            None
        };
        let extent = if shadow::nonempty(extent) {
            let square_fill = rectangle.is_some_and(|rectangle| !rectangle.uses_mask());
            device_extent(node, layout, extent, frame.scale, Some(square_fill))
                .intersect(self.index.viewport)
        } else {
            Rect::default()
        };
        let button = matches!(paint, ItemPaint::Button(_));
        let editor = matches!(paint, ItemPaint::Entry { .. } | ItemPaint::SearchEntry);
        let styled = matches!(paint, ItemPaint::StyledText);
        let drop_area = matches!(paint, ItemPaint::DropArea);
        let tracks_input = button
            || editor
            || styled
            || drop_area
            || matches!(
                paint,
                ItemPaint::FocusScope | ItemPaint::SplitHandle | ItemPaint::Pane
            );
        let index = self.items.len();
        self.items.push(Item {
            node: node.clone(),
            path: if viewport || tracks_input || matches!(paint, ItemPaint::CustomItem) {
                path.clone()
            } else {
                Vec::new()
            },
            depth: path.len(),
            bounds,
            extent,
            opaque_bounds: None,
            clip: layout.clip,
            enabled: layout.enabled,
            direction: layout.layout_direction,
            direction_override: layout.layout_direction_override(),
            transform: layout.world_transform().coefficients(),
            overflow: layout.allows_overflow(),
        });
        let paintless = paintless_container(node);
        let clip_surface = !path.is_empty() && can_clip_surface(node, layout, frame);
        let clipped_surface = clip_surface && self.replay_index.is_some();
        let indexed = !path.is_empty() && !paintless && (!clip_surface || clipped_surface);
        if self.replay_index.is_some()
            && indexed
            && shadow::nonempty(extent)
            && layout.world_transform().is_identity()
            && let Some((bounds, _)) = rectangle.and_then(|rectangle| rectangle.opaque_rect())
        {
            self.items[index].opaque_bounds =
                Some(crate::retained_layers::device_bounds(bounds, self.scale));
        }
        let opaque_fill = self.items[index].opaque_bounds.is_some();
        let mut child_group = group;
        if let Some(replay) = &mut self.replay_index
            && !path.is_empty()
        {
            replay.groups[group].opaque &= opaque_fill;
            if indexed && shadow::nonempty(extent) {
                replay.children.push(Some(IndexedChild {
                    group,
                    path: PaintPath::from_indices(
                        path.strip_prefix(replay.groups[group].path.as_slice())?,
                    )?,
                    item: index,
                    clipped_surface,
                }));
            }
            if clipped_surface {
                child_group = replay.groups.len();
                replay.groups.push(ReplayGroup {
                    path: path.clone(),
                    opaque: true,
                    first_entry: replay.children.len(),
                });
            }
        }
        if indexed {
            self.index.add(
                extent,
                island_work
                    .as_deref()
                    .copied()
                    .unwrap_or_else(|| paint_weight(node, button, editor)),
            );
        }
        if let Some(work) = island_work {
            let native_captures = crate::scene3d::extensions::has_capture_inputs();
            if native_captures || node.contains_scene_feature(SceneFeature::SceneImageTexture) {
                index_capture_consumers(
                    node,
                    layout,
                    index,
                    &mut self.capture_images,
                    true,
                    native_captures,
                );
            }
            self.islands.push(PaintViewport { item: index, work });
            return Some(Batchable::Barrier);
        }
        let has_texture_input = node.sampled_texture_inputs().next().is_some();
        if has_texture_input {
            index_capture_consumers(node, layout, index, &mut self.capture_images, false, false);
        }
        if tracks_input {
            self.paths.insert(path.clone(), index);
        }
        if editor || styled || drop_area || button && node.button_press_handle().is_some() {
            self.independent.push(index);
        }
        let mut run = None;
        let mut has_barrier = false;
        let depth = path.len();
        for (entry, child, item) in layout.paint_entries(node) {
            path.extend_from_slice(entry.as_slice());
            let batchable = self.capture_item(child, item, path, child_group, frame, previous)?;
            path.truncate(depth);
            match batchable {
                Batchable::Primitives(Some(bounds)) => {
                    run = Some(run.map_or(bounds, |rect| shadow::union(rect, bounds)));
                }
                Batchable::Primitives(None) => {}
                Batchable::Barrier => {
                    has_barrier = true;
                    self.record_batch(run.take());
                }
            }
        }
        self.record_batch(run);
        // Retain a superset of each paint run so culling never changes its atlas
        // or glyph batch membership.
        let batchable = if opaque_fill {
            // Pixel-aligned opaque fills preserve their coverage when replayed alone.
            Batchable::Primitives(None)
        } else if paintless
            && !has_barrier
            && layout.child_clip_shape().is_none()
            && Renderer::is_unpainted_group(node, layout)
        {
            Batchable::Primitives(run)
        } else if has_texture_input {
            // Live images use the general painter and separate adjacent
            // primitive batches, including when they show a fallback asset.
            Batchable::Barrier
        } else if matches!(
            paint,
            ItemPaint::Text | ItemPaint::Label | ItemPaint::Image { animated: false }
        ) || rectangle.is_some()
        {
            Batchable::Primitives(shadow::nonempty(extent).then_some(extent))
        } else {
            Batchable::Barrier
        };
        Some(batchable)
    }
}

fn index_capture_consumers(
    node: &Node,
    layout: &LayoutNode,
    item: usize,
    images: &mut BTreeMap<String, Vec<usize>>,
    in_viewport: bool,
    native_captures: bool,
) {
    if !layout.visible || node.opacity() == 0.0 || node.scene_texture_only() {
        return;
    }
    let mut record = |name: &str| {
        let consumers = images.entry(name.to_owned()).or_default();
        if consumers.last() != Some(&item) {
            consumers.push(item);
        }
    };
    for name in node
        .sampled_texture_inputs()
        .filter(|name| name.starts_with(CAPTURE_TEXTURE_PREFIX))
    {
        record(name);
    }
    if native_captures && node.kind == ItemKind::SceneView3D {
        crate::scene3d::item_textures::visit_extension_capture_sources(node, record);
    }
    if in_viewport
        && (node.contains_scene_feature(SceneFeature::SceneImageTexture)
            || native_captures && node.contains_scene_feature(SceneFeature::SceneViewport))
    {
        for (_, child, placed) in layout.children_in_paint_order(node) {
            index_capture_consumers(child, placed, item, images, true, native_captures);
        }
    }
}

fn can_replay_children(node: &Node, layout: &LayoutNode, frame: PaintFrame<'_>) -> bool {
    layout.paint_entries(node).all(|(_, child, placed)| {
        let opacity = child.opacity();
        let paint = item_paint(child);
        if !placed.visible
            || opacity == 0.0
            || child.scene_texture_only()
            || matches!(paint, ItemPaint::Shortcut)
        {
            return true;
        }
        if matches!(paint, ItemPaint::DropArea) && paintless_container(child) {
            // Its drag outline can appear without an indexed fill.
            return false;
        }
        // Shrinking a batch must not switch fractional coverage or an independent
        // opacity between different paint paths.
        opacity == 1.0
            && if child.children.is_empty() {
                !matches!(paint, ItemPaint::Rectangle)
                    || placed.world_transform().is_identity()
                        && crate::pixel_aligned(placed.bounds, frame.scale)
                        && crate::pixel_aligned(placed.bounds.intersect(placed.clip), frame.scale)
            } else {
                can_clip_surface(child, placed, frame) && can_replay_children(child, placed, frame)
            }
    })
}

pub(crate) fn is_paint_viewport(paint: ItemPaint) -> bool {
    matches!(
        paint,
        ItemPaint::ScrollView | ItemPaint::Rows | ItemPaint::TableView
    )
}

pub(crate) fn is_fractional_canvas_viewport(node: &Node, layout: &LayoutNode, scale: f32) -> bool {
    crate::items::canvas::immediate_canvas_drawing_start(node).is_some()
        && (layout.world_transform().axis_scales().is_none()
            || layout.has_ancestor_clip_chain()
            || layout
                .child_clip_shape()
                .is_some_and(|clip| clip.radii != [0.0; 4])
            || !crate::pixel_aligned(
                layout.window_bounds(layout.bounds.intersect(layout.clip)),
                scale,
            ))
}

fn basic_painter(paint: ItemPaint) -> bool {
    matches!(
        paint,
        ItemPaint::Window
            | ItemPaint::Rectangle
            | ItemPaint::LocalDrawing
            | ItemPaint::Text
            | ItemPaint::Label
            | ItemPaint::StyledText
            | ItemPaint::Image { animated: false }
            | ItemPaint::Vector
            | ItemPaint::Pane
            | ItemPaint::DropArea
            | ItemPaint::FocusScope
            | ItemPaint::Container(
                ContainerPaint::Empty
                    | ContainerPaint::Row
                    | ContainerPaint::Horizontal
                    | ContainerPaint::Vertical
                    | ContainerPaint::BoxOrFlow
                    | ContainerPaint::Grid
                    | ContainerPaint::Split
                    | ContainerPaint::ButtonContent
            )
            | ItemPaint::Button(ButtonStyle::Push | ButtonStyle::Tool | ButtonStyle::Round)
            | ItemPaint::SplitHandle
            | ItemPaint::Entry { .. }
            | ItemPaint::SearchEntry
    )
}

fn static_viewport_work(node: &Node, layout: &LayoutNode) -> Option<u32> {
    if !layout.visible || node.opacity() == 0.0 {
        return Some(0);
    }
    let paint = item_paint(node);
    if matches!(paint, ItemPaint::DropArea)
        || node.boolean("__canvas-threaded", false)
        || node.boolean(Prop::PULL_TO_REFRESH, false)
        || node.button_press_handle().is_some()
        || matches!(paint, ItemPaint::Entry { .. } | ItemPaint::SearchEntry)
        || !layout.list_section_headers().is_empty()
        || !(basic_painter(paint)
            || is_paint_viewport(paint)
            || matches!(
                paint,
                ItemPaint::ListRow
                    | ItemPaint::StandardListItem
                    | ItemPaint::ViewportPart
                    | ItemPaint::TableRow
                    | ItemPaint::Cell { .. }
                    | ItemPaint::ScrollBar {
                        interactive: Some(_)
                    }
            ))
    {
        return None;
    }
    // An empty content scissor skips the subtree's paint work. Keep the
    // viewport's painter eligibility checks independent of that estimate.
    if !layout.allows_overflow()
        && crate::is_clipped_out(layout.bounds, layout.clip)
        && !node
            .properties
            .keys()
            .any(|name| name.starts_with("drop-shadow-"))
    {
        return Some(0);
    }
    let weight = paint_weight(node, matches!(paint, ItemPaint::Button(_)), false);
    layout
        .children_in_paint_order(node)
        .try_fold(weight, |total, (_, node, layout)| {
            static_viewport_work(node, layout).map(|work| total.saturating_add(work))
        })
}

enum Batchable {
    Barrier,
    Primitives(Option<Rect>),
}

struct Item {
    node: Node,
    path: Vec<usize>,
    depth: usize,
    bounds: Rect,
    extent: Rect,
    // Device-space coverage, independent of the current background color.
    opaque_bounds: Option<Rect>,
    clip: Rect,
    enabled: bool,
    direction: xrack_runtime::LayoutDirection,
    direction_override: Option<xrack_runtime::LayoutDirection>,
    transform: [f32; 6],
    overflow: bool,
}

impl Item {
    fn same(&self, other: &Self) -> bool {
        self.depth == other.depth
            && self.bounds == other.bounds
            && self.extent == other.extent
            && self.clip == other.clip
            && self.enabled == other.enabled
            && self.direction == other.direction
            && self.direction_override == other.direction_override
            && self.transform == other.transform
            && self.overflow == other.overflow
            && self.node.same_own_paint_inputs(&other.node)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct PaintInput {
    hovered: bool,
    pressed: bool,
    focused: bool,
    editing: bool,
    focused_link: Option<usize>,
    drop_target: bool,
}

impl PaintInput {
    fn needs_damage(self, current: Self) -> bool {
        self.editing
            || current.editing
            || self.drop_target
            || current.drop_target
            || self != current
    }

    fn capture(node: &Node, path: &[usize], frame: PaintFrame<'_>) -> Self {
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct PaintCells {
    first: [usize; 2],
    last: [usize; 2],
}

impl PaintCells {
    fn count(self) -> usize {
        (self.last[0] - self.first[0] + 1) * (self.last[1] - self.first[1] + 1)
    }

    fn indices(self, bands: usize) -> impl Iterator<Item = usize> {
        (self.first[1]..=self.last[1])
            .flat_map(move |y| (self.first[0]..=self.last[0]).map(move |x| y * bands + x))
    }
}

struct PaintGrid {
    bands: usize,
    scale: [f32; 2],
    buckets: Vec<Vec<usize>>,
    wide: Vec<usize>,
}

impl PaintGrid {
    fn new(viewport: Rect, entries: &[(Rect, u32)]) -> Self {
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

    fn cell(&self, x: f32, y: f32) -> [usize; 2] {
        [
            ((x * self.scale[0]) as usize).min(self.bands - 1),
            ((y * self.scale[1]) as usize).min(self.bands - 1),
        ]
    }

    fn covered(&self, rect: Rect) -> PaintCells {
        PaintCells {
            first: self.cell(rect.x, rect.y),
            // Include the boundary cell. Exact intersection below rejects
            // touching edges and keeps fractional bounds conservative.
            last: self.cell(rect.x + rect.width, rect.y + rect.height),
        }
    }

    fn membership(&self, extent: Rect) -> Option<PaintCells> {
        let cells = self.covered(extent);
        (cells.count() <= self.bands * 2).then_some(cells)
    }

    fn insert(&mut self, index: usize, cells: Option<PaintCells>) {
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

    fn reposition(&mut self, index: usize, before: Rect, after: Rect) {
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

/// Physical bounds indexed by viewport cells once the geometry is reused.
struct PaintIndex {
    viewport: Rect,
    entries: Vec<(Rect, u32)>,
    grid: OnceCell<PaintGrid>,
    work: u64,
}

impl PaintIndex {
    fn new(viewport: Rect) -> Self {
        Self {
            viewport,
            entries: Vec::new(),
            grid: OnceCell::new(),
            work: 0,
        }
    }

    fn add(&mut self, extent: Rect, work: u32) {
        if shadow::nonempty(extent) {
            self.entries.push((extent, work));
            self.work += u64::from(work);
        }
    }

    fn reposition(&mut self, entry: usize, extent: Rect) {
        let previous = self.entries[entry].0;
        if previous != extent {
            if let Some(grid) = self.grid.get_mut() {
                grid.reposition(entry, previous, extent);
            }
            self.entries[entry].0 = extent;
        }
    }

    fn enable_grid(&self) {
        // Small or one-off layouts are cheaper to scan than to index.
        if self.entries.len() >= 64 {
            self.grid
                .get_or_init(|| PaintGrid::new(self.viewport, &self.entries));
        }
    }

    fn visit(&self, region: Rect, mut visit: impl FnMut(usize, Rect, u32) -> bool) -> bool {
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

    fn paint_work(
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

#[cfg(test)]
mod paint_index_tests {
    use super::*;

    #[test]
    fn replay_keeps_the_scene_path_and_stacking_order_of_repeat_painters() {
        let bounds = Rect::new(0.0, 0.0, 64.0, 48.0);
        let mut geometry = Geometry::new(bounds, 1.0, wgpu::TextureFormat::Rgba8Unorm, true);
        let paths = [
            PaintPath::Child([0]),
            PaintPath::RepeatItem([1, 0]),
            PaintPath::Child([2]),
            PaintPath::RepeatItem([1, 1]),
        ];
        let replay = geometry.replay_index.as_mut().unwrap();
        for (index, path) in paths.into_iter().enumerate() {
            replay.children.push(Some(IndexedChild {
                group: 0,
                path,
                item: index,
                clipped_surface: false,
            }));
            geometry
                .index
                .add(Rect::new(index as f32 * 4.0, 0.0, 24.0, 24.0), 1);
        }
        assert_eq!(replay.entry_for_path(&[1, 1]), Some(3));
        assert_eq!(replay.entry_for_path(&[2]), Some(2));
        let mut damage = DamageRegions::default();
        assert!(damage.insert(Rect::new(13.0, 3.0, 2.0, 2.0)));
        let replay = geometry.damaged_children(&damage).unwrap();
        let actual: Vec<_> = replay[&[][..]].iter().map(|entry| entry.path).collect();
        assert_eq!(actual, paths);
    }

    #[test]
    fn skipping_earlier_rows_keeps_tall_overlapping_damage() {
        let mut regions = DamageRegions::default();
        assert!(regions.insert(Rect::new(0.0, 0.0, 2.0, 100.0)));
        for row in 0..64 {
            assert!(regions.insert(Rect::new(4.0, row as f32 * 3.0, 2.0, 1.0)));
        }
        assert_eq!(regions.rectangles().len(), 65);
        assert!(regions.insert(Rect::new(1.0, 95.0, 2.0, 2.0)));
        assert_eq!(regions.rectangles().len(), 65);
        assert_eq!(
            regions.rectangles()[0].as_rect(),
            Rect::new(0.0, 0.0, 3.0, 100.0)
        );
    }

    #[test]
    fn full_damage_list_merges_nearby_updates_but_not_sparse_sets() {
        let mut regions = DamageRegions::default();
        for index in 0..COMPACT_REGIONS {
            assert!(regions.insert(Rect::new(index as f32 * 30.0, 0.0, 24.0, 10.0)));
        }
        assert!(regions.insert(Rect::new(COMPACT_REGIONS as f32 * 30.0, 0.0, 24.0, 10.0)));
        assert_eq!(regions.rectangles().len(), COMPACT_REGIONS);
        assert_eq!(regions.rectangles().last().unwrap().width, 54);
        assert!(regions.merged_to_fit);

        assert!(regions.insert(Rect::new(5000.0, 100.0, 24.0, 10.0)));
        assert_eq!(regions.rectangles().len(), COMPACT_REGIONS);
        assert_eq!(regions.rectangles().last().unwrap().x, 5000);

        let mut sparse = DamageRegions::default();
        for index in 0..MAX_REGIONS {
            assert!(sparse.insert(Rect::new(index as f32 * 80.0, 0.0, 24.0, 10.0)));
        }
        assert!(!sparse.merged_to_fit);
        let expected = sparse;
        assert!(!sparse.insert(Rect::new(5100.0, 100.0, 24.0, 10.0)));
        assert_eq!(sparse, expected);
    }

    #[test]
    fn paint_work_reports_a_painter_in_each_region_it_overlaps() {
        let mut index = PaintIndex::new(Rect::new(0.0, 0.0, 100.0, 100.0));
        index.add(Rect::new(0.0, 0.0, 40.0, 12.0), 3);
        index.add(Rect::new(20.0, 0.0, 12.0, 12.0), 5);
        let mut regions = DamageRegions::default();
        assert!(regions.insert(Rect::new(2.0, 2.0, 4.0, 4.0)));
        assert!(regions.insert(Rect::new(20.0, 2.0, 4.0, 4.0)));
        let mut hits = Vec::new();
        let work = index.paint_work(Some(&regions), &mut Vec::new(), |region, painter| {
            hits.push((region, painter))
        });
        assert_eq!(work, (8, 8));
        assert_eq!(hits, [(0, 0), (1, 0), (1, 1)]);
    }

    #[test]
    fn large_work_estimates_count_shared_painters_once_and_clear_scratch() {
        let viewport = Rect::new(0.0, 0.0, 1600.0, 80.0);
        let mut index = PaintIndex::new(viewport);
        index.add(viewport, 7);
        for column in 0..180 {
            index.add(Rect::new(column as f32 * 8.0, 2.0, 4.0, 4.0), 2);
        }
        index.enable_grid();
        let mut seen = Vec::new();
        for offset in 0..2 {
            let mut regions = DamageRegions::default();
            for column in (offset..180).step_by(3) {
                assert!(regions.insert(Rect::new(column as f32 * 8.0, 2.0, 4.0, 4.0)));
            }
            let count = regions.rectangles().len();
            let mut hits = 0;
            let work = index.paint_work(Some(&regions), &mut seen, |_, _| hits += 1);
            assert_eq!(work, (367, 7 + count as u64 * 2));
            assert_eq!(hits, count * 2);
        }
    }

    #[test]
    fn reposition_invalidates_cached_damage() {
        let viewport = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut geometry = Geometry::new(viewport, 1.0, wgpu::TextureFormat::Rgba8Unorm, false);
        geometry.index.add(Rect::new(0.0, 0.0, 32.0, 20.0), 1);
        let mut seed = DamageRegions::default();
        assert!(seed.insert(Rect::new(1.0, 1.0, 2.0, 2.0)));
        for offset in 0..32 {
            assert!(seed.insert(Rect::new((offset * 4) as f32, 50.0, 2.0, 2.0)));
        }
        let expanded = geometry.resolve_stable_damage(seed).regions().unwrap();
        assert_eq!(expanded.rectangles()[0].width, 32);
        assert_eq!(geometry.damage_plans.borrow().len(), 1);

        geometry.reposition(0, Rect::new(64.0, 0.0, 32.0, 20.0));
        assert!(geometry.damage_plans.borrow().is_empty());
        assert_eq!(geometry.resolve_stable_damage(seed).regions(), Some(seed));
    }

    #[test]
    fn dense_grid_matches_linear_queries_after_entries_move() {
        let viewport = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let mut index = PaintIndex::new(viewport);
        for row in 0..64 {
            for column in 0..64 {
                index.add(
                    Rect::new(
                        column as f32 * 30.0 + 2.0,
                        row as f32 * 16.0 + 0.25,
                        24.0,
                        10.0,
                    ),
                    1,
                );
            }
        }
        let background = index.entries.len();
        index.add(viewport, 1);
        index.enable_grid();
        let grid = index.grid.get().unwrap();
        assert_eq!(grid.bands, 32);
        assert_eq!(grid.wide, [background]);

        let check = |index: &PaintIndex| {
            for region in [
                Rect::new(1.0, 0.0, 28.0, 12.0),
                Rect::new(54.0, 29.0, 30.0, 10.0),
                Rect::new(32.5, 16.1, 0.25, 0.25),
                Rect::new(1700.0, 912.0, 68.0, 48.0),
                viewport,
            ] {
                let mut found = Vec::new();
                assert!(index.visit(region, |id, _, _| {
                    found.push(id);
                    true
                }));
                found.sort_unstable();
                let expected: Vec<_> = index
                    .entries
                    .iter()
                    .enumerate()
                    .filter_map(|(id, &(rect, _))| overlap(rect, region).then_some(id))
                    .collect();
                assert_eq!(found, expected, "query {region:?}");
            }
        };
        check(&index);
        index.reposition(0, Rect::new(1720.0, 930.0, 24.0, 10.0));
        index.reposition(background, Rect::new(12.0, 2.0, 18.0, 9.0));
        check(&index);
        index.reposition(background, viewport);
        check(&index);
    }
}

fn paint_weight(node: &Node, button: bool, editor: bool) -> u32 {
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

fn device_extent(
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

fn window_uses_only_clear(node: &Node, layout: &LayoutNode, scale: f32) -> bool {
    !has_edge_effect(node)
        && (!node.properties.contains_key(Prop::BACKGROUND)
            || crate::window_clear_background(node, layout, layout.bounds, scale).is_some())
}

fn paintless_container(node: &Node) -> bool {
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
        Some(xrack_runtime::Value::Color(color))
        | Some(xrack_runtime::Value::Brush(xrack_runtime::Brush::Solid(color))) => {
            color.0 & 0xff == 0xff
        }
        None if matches!(paint, ItemPaint::Pane) => {
            frame.theme.role(Role::Surface).0 & 0xff == 0xff
        }
        _ => false,
    }
}

fn paint_extent(node: &Node, layout: &LayoutNode, frame: PaintFrame<'_>) -> Rect {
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

#[derive(PartialEq, Eq)]
struct PatchKey {
    region: DamageRect,
    fills: Vec<(usize, u32)>,
}

struct PatchEntry {
    key: PatchKey,
    texture: Option<wgpu::Texture>,
}

struct PatchCopy {
    texture: wgpu::Texture,
    region: DamageRect,
    restore: bool,
}

struct WindowBacking {
    texture: wgpu::Texture,
    scale: f32,
    valid: bool,
    transfer: std::sync::Arc<std::sync::Mutex<TransferResources>>,
    patches: std::collections::VecDeque<PatchEntry>,
}

struct TransferResources {
    texture: wgpu::Texture,
    blitter: Option<WindowBlitter>,
    fill: Option<WindowSolidFill>,
    transfer_source: Option<wgpu::BindGroup>,
    upload: Vec<u8>,
    staging: Option<wgpu::util::StagingBelt>,
    solid_fill_target: Option<wgpu::BindGroup>,
}

#[cfg(not(target_family = "wasm"))]
pub(crate) struct WindowTransfer {
    resources: std::sync::Arc<std::sync::Mutex<TransferResources>>,
    target: wgpu::Texture,
    patches: Vec<PatchCopy>,
    updates: Vec<SolidUpdate>,
}

#[cfg(not(target_family = "wasm"))]
impl WindowTransfer {
    pub(crate) fn output(&self) -> Option<&wgpu::Texture> {
        // Patch copies and solid fills modify the backing image inside
        // the packet. Keep that work opaque until split into typed passes.
        (self.patches.is_empty() && self.updates.is_empty()).then_some(&self.target)
    }
    pub(crate) fn encode(self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::CommandBuffer {
        self.resources
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .encode_transfer(device, queue, &self.target, &self.patches, &self.updates)
    }
}

struct WindowSolidFill {
    format: wgpu::TextureFormat,
    pipeline: wgpu::ComputePipeline,
    updates: wgpu::Buffer,
}

impl WindowSolidFill {
    const MAX_RECORDS: usize = MAX_REGIONS * MAX_FILL_PIECES;
    // A WGSL vec4u and a color word, padded to the array element alignment.
    const RECORD_BYTES: usize = 32;

    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = include_str!("solid_damage.wgsl");
        let source = if format == wgpu::TextureFormat::Bgra8Unorm {
            shader.replace("rgba8unorm", "bgra8unorm").into()
        } else {
            shader.into()
        };
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack solid window damage"),
            source: wgpu::ShaderSource::Wgsl(source),
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("XRack solid window damage"),
            layout: None,
            module: &shader,
            entry_point: Some("fill_damage"),
            compilation_options: Default::default(),
            cache: None,
        });
        let updates = Self::new_updates(device, (MAX_REGIONS * Self::RECORD_BYTES) as u64);
        Self {
            format,
            pipeline,
            updates,
        }
    }

    fn new_updates(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("XRack solid damage rectangles"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn bind_target(&self, device: &wgpu::Device, texture: &wgpu::Texture) -> wgpu::BindGroup {
        let view = texture.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack solid damage target"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.updates.as_entire_binding(),
                },
            ],
        })
    }
}

/// Bind the retained viewport once while its physical texture is reused.
#[derive(Default)]
pub(crate) struct ViewportBlit {
    pipeline: Option<WindowBlitter>,
    input: Option<(wgpu::Texture, wgpu::BindGroup)>,
}

impl ViewportBlit {
    pub(crate) fn release_source(&mut self) {
        self.input = None;
    }

    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: wgpu::Texture,
        target: &wgpu::Texture,
    ) -> bool {
        let format = target.format();
        if source.format() == format
            && source.usage().contains(wgpu::TextureUsages::COPY_SRC)
            && target.usage().contains(wgpu::TextureUsages::COPY_DST)
        {
            self.release_source();
            encoder.copy_texture_to_texture(
                source.as_image_copy(),
                target.as_image_copy(),
                target.size(),
            );
            return true;
        }
        if self.pipeline.as_ref().is_some_and(|p| p.format != format) {
            self.pipeline = None;
            self.input = None;
        }
        let pipeline = self
            .pipeline
            .get_or_insert_with(|| WindowBlitter::new(device, format));
        if self.input.as_ref().is_some_and(|(old, _)| *old != source) {
            self.input = None;
        }
        let (_, input) = self.input.get_or_insert_with(|| {
            let input = pipeline.bind_source(device, &source);
            (source, input)
        });
        pipeline.copy(encoder, input, target);
        false
    }
}

struct WindowBlitter {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl WindowBlitter {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack window image input"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("XRack window image transfer"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack window image transfer"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pixel_blit.wgsl").into()),
        });
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack window image transfer"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            format,
            layout,
            pipeline,
        }
    }

    fn bind_source(&self, device: &wgpu::Device, source: &wgpu::Texture) -> wgpu::BindGroup {
        let view = source.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack window image input"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        })
    }

    fn copy(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::BindGroup,
        target: &wgpu::Texture,
    ) {
        let view = target.create_view(&Default::default());
        let mut pass = xrack_painter::renderer::timing::render(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack transfer window image"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // The full-screen triangle replaces the previous image.
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, source, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl TransferResources {
    fn upload_solid_updates(&mut self, queue: &wgpu::Queue, updates: &[SolidUpdate]) {
        let bgra = self.texture.format() == wgpu::TextureFormat::Bgra8Unorm;
        for update in updates {
            let rect = update.region;
            let stride = rect.width as usize * 4;
            let size = stride * rect.height as usize;
            self.upload.resize(size, 0);
            update.write_pixels(&mut self.upload, stride, bgra);
            queue.write_texture(
                update.destination(&self.texture),
                &self.upload,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(rect.width * 4),
                    rows_per_image: None,
                },
                update.extent(),
            );
            xrack_runtime::update_profile::texture_upload(size);
        }
    }

    fn compute_solid_updates(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        fill_pipeline: &mut Option<WindowSolidFill>,
        updates: &[SolidUpdate],
    ) -> bool {
        if !self
            .texture
            .usage()
            .contains(wgpu::TextureUsages::STORAGE_BINDING)
        {
            return false;
        }
        self.upload.clear();
        let mut extent = [0, 0];
        let mut append = |rect: DamageRect, color: [u8; 4]| {
            let DamageRect {
                x,
                y,
                width,
                height,
            } = rect;
            // Keep wasted work bounded when a long strip is mixed with small tiles.
            if width > 128
                || height > 128
                || self.upload.len() == WindowSolidFill::MAX_RECORDS * WindowSolidFill::RECORD_BYTES
            {
                return false;
            }
            extent[0] = extent[0].max(width);
            extent[1] = extent[1].max(height);
            for word in [x, y, width, height, u32::from_le_bytes(color)] {
                self.upload.extend_from_slice(&word.to_le_bytes());
            }
            self.upload.extend_from_slice(&[0; 12]);
            true
        };
        if !updates.iter().all(|update| match &update.pixels {
            SolidPixels::Single(color) => append(update.region, *color),
            SolidPixels::Pieces(pieces) => pieces.iter().all(|&(rect, color)| append(rect, color)),
        }) {
            return false;
        }
        let format = self.texture.format();
        if fill_pipeline
            .as_ref()
            .is_some_and(|fill| fill.format != format)
        {
            *fill_pipeline = None;
        }
        let fill = fill_pipeline.get_or_insert_with(|| WindowSolidFill::new(device, format));
        let bytes = self.upload.len() as u64;
        if bytes > fill.updates.size() {
            let limits = device.limits();
            let limit = limits
                .max_buffer_size
                .min(limits.max_storage_buffer_binding_size)
                .min(
                    u64::from(limits.max_compute_workgroups_per_dimension)
                        * WindowSolidFill::RECORD_BYTES as u64,
                );
            if bytes > limit {
                return false;
            }
            fill.updates =
                WindowSolidFill::new_updates(device, bytes.next_power_of_two().min(limit));
            self.solid_fill_target = None;
        }
        let target = self
            .solid_fill_target
            .get_or_insert_with(|| fill.bind_target(device, &self.texture));
        let data = &self.upload;
        queue.write_buffer(&fill.updates, 0, data);
        xrack_runtime::update_profile::geometry_upload(data.len());
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("XRack solid window damage"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&fill.pipeline);
        pass.set_bind_group(0, &*target, &[]);
        pass.dispatch_workgroups(
            extent[0].div_ceil(8),
            extent[1].div_ceil(8),
            (data.len() / WindowSolidFill::RECORD_BYTES) as u32,
        );
        true
    }

    fn stage_solid_updates(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        updates: &[SolidUpdate],
    ) -> bool {
        let layout = |update: &SolidUpdate| {
            let stride =
                (update.region.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let len = stride as usize * update.region.height as usize;
            (stride, len)
        };
        let len = updates.iter().map(|update| layout(update).1).sum::<usize>();
        let Some(size) = wgpu::BufferSize::new(len as u64) else {
            return false;
        };
        if size.get() > device.limits().max_buffer_size {
            return false;
        }
        self.upload.resize(len, 0);
        let staging = self
            .staging
            .get_or_insert_with(|| wgpu::util::StagingBelt::new(device.clone(), 8192));
        let bgra = self.texture.format() == wgpu::TextureFormat::Bgra8Unorm;
        let encoded = {
            let slice = staging.allocate(size, wgpu::BufferSize::MIN);
            if let Ok(mut bytes) = slice.get_mapped_range_mut() {
                let mut offset = 0;
                for update in updates {
                    let (stride, len) = layout(update);
                    update.write_pixels(
                        &mut self.upload[offset..offset + len],
                        stride as usize,
                        bgra,
                    );
                    encoder.copy_buffer_to_texture(
                        wgpu::TexelCopyBufferInfo {
                            buffer: slice.buffer(),
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: slice.offset() + offset as u64,
                                bytes_per_row: Some(stride),
                                rows_per_image: None,
                            },
                        },
                        update.destination(&self.texture),
                        update.extent(),
                    );
                    xrack_runtime::update_profile::texture_upload(
                        update.region.width as usize * update.region.height as usize * 4,
                    );
                    offset += len;
                }
                bytes.copy_from_slice(&self.upload);
                true
            } else {
                false
            }
        };
        staging.finish_and_recall_on_submit(encoder);
        encoded
    }
}
impl WindowBacking {
    fn new(renderer: &Renderer, target: &wgpu::Texture, scale: f32) -> Option<Self> {
        let format = target.format();
        let allowed = renderer
            .adapter
            .get_texture_format_features(format)
            .allowed_usages;
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        // Non-sRGB formats store the fill's original bytes without conversion.
        if matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
        ) && allowed.contains(wgpu::TextureUsages::COPY_DST)
        {
            usage |= wgpu::TextureUsages::COPY_DST;
        }
        if usage.contains(wgpu::TextureUsages::COPY_DST)
            && allowed.contains(wgpu::TextureUsages::STORAGE_BINDING)
            && (format == wgpu::TextureFormat::Rgba8Unorm
                || renderer
                    .device
                    .features()
                    .contains(wgpu::Features::BGRA8UNORM_STORAGE))
            && renderer
                .adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        {
            usage |= wgpu::TextureUsages::STORAGE_BINDING;
        }
        if !allowed.contains(usage)
            || !matches!(
                format.sample_type(None, Some(renderer.device.features())),
                Some(wgpu::TextureSampleType::Float { .. })
            )
        {
            return None;
        }
        let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack persistent window image"),
            size: target.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        Some(Self {
            transfer: std::sync::Arc::new(std::sync::Mutex::new(TransferResources {
                texture: texture.clone(),
                blitter: None,
                fill: None,
                transfer_source: None,
                upload: Vec::new(),
                staging: None,
                solid_fill_target: None,
            })),
            texture,
            scale,
            valid: false,
            patches: Default::default(),
        })
    }

    fn matches(&self, target: &wgpu::Texture, scale: f32) -> bool {
        self.texture.size() == target.size()
            && self.texture.format() == target.format()
            && self.scale == scale
    }

    fn prepare_patch(&mut self, device: &wgpu::Device, key: PatchKey) -> Option<PatchCopy> {
        const PATCH_COUNT: usize = 8;
        let Some(index) = self.patches.iter().position(|entry| entry.key == key) else {
            // Observe the state twice before reserving GPU memory.
            if self.patches.len() == PATCH_COUNT {
                self.patches.pop_front();
            }
            self.patches.push_back(PatchEntry { key, texture: None });
            return None;
        };
        let mut entry = self.patches.remove(index)?;
        let region = entry.key.region;
        let restore = entry.texture.is_some();
        let texture = entry
            .texture
            .get_or_insert_with(|| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("XRack repeat damage"),
                    size: wgpu::Extent3d {
                        width: region.width,
                        height: region.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.texture.format(),
                    usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            })
            .clone();
        self.patches.push_back(entry);
        Some(PatchCopy {
            texture,
            region,
            restore,
        })
    }
}
impl TransferResources {
    fn encode_transfer(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::Texture,
        patches: &[PatchCopy],
        solid_updates: &[SolidUpdate],
    ) -> wgpu::CommandBuffer {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("XRack transfer window image"),
        });
        let filled = solid_updates.len() >= 12 && {
            let mut fill = self.fill.take();
            let applied =
                self.compute_solid_updates(device, queue, &mut encoder, &mut fill, solid_updates);
            self.fill = fill;
            applied
        };
        // Small batches take the existing texture copy paths.
        if !filled
            && !solid_updates.is_empty()
            && (solid_updates.len() < 8
                || !self.stage_solid_updates(device, &mut encoder, solid_updates))
        {
            self.upload_solid_updates(queue, solid_updates);
        }
        for patch in patches {
            let region = patch.region;
            let window = wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: region.x,
                    y: region.y,
                    z: 0,
                },
                ..self.texture.as_image_copy()
            };
            let patch_source = patch.texture.as_image_copy();
            let (source, destination) = if patch.restore {
                (patch_source, window)
            } else {
                (window, patch_source)
            };
            encoder.copy_texture_to_texture(source, destination, patch.texture.size());
        }
        if target.usage().contains(wgpu::TextureUsages::COPY_DST) {
            encoder.copy_texture_to_texture(
                self.texture.as_image_copy(),
                target.as_image_copy(),
                target.size(),
            );
        } else {
            let format = target.format();
            let transfer_pipeline = &mut self.blitter;
            if transfer_pipeline
                .as_ref()
                .is_some_and(|blitter| blitter.format != format)
            {
                *transfer_pipeline = None;
            }
            let blitter =
                transfer_pipeline.get_or_insert_with(|| WindowBlitter::new(device, format));
            let source = self
                .transfer_source
                .get_or_insert_with(|| blitter.bind_source(device, &self.texture));
            blitter.copy(&mut encoder, source, target);
        }
        encoder.finish()
    }
}

const SAMPLE_INTERVAL: u8 = 8;
const WARMUP_SAMPLE_INTERVAL: u8 = 4;
const RETRY_INTERVAL: u8 = 16;
const MAX_RETRY_INTERVAL: u8 = 128;
const PRIME_AFTER: u8 = 2;
const COST_MISSES_BEFORE_RETRY: u8 = 3;
const MIN_SKIPPED_WORK: u64 = 64;

#[derive(Default)]
pub(crate) struct WindowDamageState {
    forced: bool,
    backing: Option<WindowBacking>,
    solid_updates: Vec<SolidUpdate>,
    canvas_fills: Vec<crate::rectangle::Solid>,
    work_seen: Vec<u64>,
    previous: Option<Scene>,
    direct: DirectPaintCost,
    small_frames: u8,
    retry_in: u8,
    retry_interval: u8,
    analysis: AnalysisCost,
}

#[derive(Default)]
struct DirectPaintCost {
    many_opaque_leaves: bool,
    recent: [Option<Duration>; 2],
    typical: Duration,
    work: Option<u64>,
    sample_in: u8,
}

impl DirectPaintCost {
    fn start_sample(&mut self) -> Option<Instant> {
        if self.sample_in > 0 {
            self.sample_in -= 1;
            return None;
        }
        self.sample_in = if self.recent[0].is_none() {
            WARMUP_SAMPLE_INTERVAL - 1
        } else {
            SAMPLE_INTERVAL - 1
        };
        Some(Instant::now())
    }

    fn observe(&mut self, cost: Duration) {
        // Require repeated expensive direct frames. Startup and a preempted
        // frame must not make an otherwise cheap window allocate a backing.
        self.typical = match self.recent {
            [Some(oldest), Some(last)] => cost.min(oldest).min(last),
            _ => Duration::ZERO,
        };
        self.recent = [self.recent[1], Some(cost)];
        self.work = None;
    }
}

#[derive(Default)]
struct AnalysisCost {
    previous: Option<Duration>,
    misses: u8,
}

impl AnalysisCost {
    fn worthwhile(
        &mut self,
        saved: Duration,
        transfer: Duration,
        analysis: Duration,
        valid_backing: bool,
    ) -> bool {
        let typical = self
            .previous
            .replace(analysis)
            .map_or(analysis, |last| last.min(analysis));
        if saved >= transfer + typical {
            self.misses = 0;
            return true;
        }
        // Cost estimates can be inflated by preemption of the UI thread.
        // With a valid backing, require repeated evidence before discarding it.
        self.misses = self.misses.saturating_add(1);
        valid_backing && self.misses < COST_MISSES_BEFORE_RETRY
    }
}

#[cfg(test)]
mod damage_cost_tests {
    use super::{AnalysisCost, DirectPaintCost};
    use std::time::Duration;

    #[test]
    fn brief_analysis_spikes_keep_a_valid_backing() {
        let mut cost = AnalysisCost::default();
        let saved = Duration::from_micros(500);
        let transfer = Duration::from_micros(215);
        let steady = Duration::from_micros(40);
        let stalled = Duration::from_millis(8);

        assert!(cost.worthwhile(saved, transfer, steady, false));
        for _ in 0..3 {
            assert!(cost.worthwhile(saved, transfer, stalled, true));
        }
        assert!(cost.worthwhile(saved, transfer, steady, true));
        for _ in 0..3 {
            assert!(cost.worthwhile(saved, transfer, stalled, true));
        }
        assert!(!cost.worthwhile(saved, transfer, stalled, true));
        assert!(!AnalysisCost::default().worthwhile(saved, transfer, stalled, false));
    }

    #[test]
    fn small_direct_patches_can_be_measured_without_relaxing_shader_blits() {
        let mut state = super::WindowDamageState::default();
        let transfer = Duration::from_micros(50);
        state.direct.typical = Duration::from_micros(65);
        assert!(state.can_analyze(transfer, true));
        assert!(!state.can_analyze(transfer, false));
        state.direct.typical = Duration::from_micros(45);
        assert!(!state.can_analyze(transfer, true));
        state.defer_analysis();
        state.direct.typical = Duration::from_micros(200);
        assert!(!state.can_analyze(transfer, true));
    }

    #[test]
    fn direct_cost_samples_are_closer_until_the_estimate_is_ready() {
        let mut direct = DirectPaintCost::default();
        let draw = Duration::from_micros(500);
        let mut samples = Vec::new();
        for frame in 0..17 {
            if direct.start_sample().is_some() {
                samples.push(frame);
                direct.observe(draw);
            }
            assert_eq!(
                direct.typical,
                if frame < 8 { Duration::ZERO } else { draw }
            );
        }
        assert_eq!(samples, [0, 4, 8, 16]);
    }
}

impl WindowDamageState {
    pub(crate) fn trim(&mut self) {
        *self = Self {
            forced: self.forced,
            ..Self::default()
        };
    }

    pub(crate) fn invalidate_scene_sources(&mut self) {
        self.previous = None;
        self.invalidate();
    }

    fn invalidate(&mut self) {
        if let Some(backing) = &mut self.backing {
            backing.valid = false;
        }
        self.small_frames = 0;
        self.analysis = AnalysisCost::default();
    }

    fn defer_analysis(&mut self) {
        self.invalidate();
        if !self.forced {
            self.previous = None;
            self.retry_in = self.retry_interval.max(RETRY_INTERVAL);
            self.retry_interval = self.retry_in.saturating_mul(2).min(MAX_RETRY_INTERVAL);
        }
    }

    fn can_analyze(&mut self, transfer_budget: Duration, patch_copy: bool) -> bool {
        if self.forced {
            return true;
        }
        if self.retry_in > 0 {
            self.retry_in -= 1;
            return false;
        }
        // Shared uploads lower the CPU cost of a full batch, even when
        // a small opaque patch still saves most of the GPU work. Let the
        // measured analysis and skipped-work checks decide in that case.
        let minimum = if patch_copy {
            transfer_budget
        } else {
            transfer_budget.mul_f32(1.5)
        };
        self.direct.typical >= minimum
    }

    fn profitable(
        &mut self,
        scene: &Scene,
        damage: Option<&DamageRegions>,
        transfer_budget: Duration,
        analysis_start: Instant,
        valid_backing: bool,
        top_painters: Option<&mut [Option<usize>; MAX_REGIONS]>,
    ) -> bool {
        if self.forced {
            return true;
        }
        let index = &scene.geometry.index;
        let (full, dirty) =
            if let Some((replay, tops)) = scene.geometry.replay_index.as_ref().zip(top_painters) {
                index.paint_work(damage, &mut self.work_seen, |region, painter| {
                    let top = &mut tops[region];
                    if replay.children[painter].is_some() && top.is_none_or(|top| painter > top) {
                        *top = Some(painter);
                    }
                })
            } else {
                index.paint_work(damage, &mut self.work_seen, |_, _| {})
            };
        let skipped = full.saturating_sub(dirty);
        // Timing alone can overestimate the cost of a small window when the
        // UI thread is busy or the driver is still warming its pipelines.
        if skipped < MIN_SKIPPED_WORK {
            return false;
        }
        let reference = *self.direct.work.get_or_insert(full.max(1));
        let ratio = (skipped as f64 / reference as f64).min(1.0);
        let saved = self.direct.typical.mul_f64(ratio);
        self.analysis.worthwhile(
            saved,
            transfer_budget,
            analysis_start.elapsed(),
            valid_backing,
        )
    }

    fn direct_paint(
        &mut self,
        renderer: &mut Renderer,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
    ) -> Result<WindowDamage, String> {
        let start = (!self.forced).then(|| self.direct.start_sample()).flatten();
        renderer.paint_frame(scene, layout, target, frame)?;
        if let Some(start) = start {
            self.direct.observe(start.elapsed());
        }
        Ok(WindowDamage::Full)
    }

    fn paint(
        &mut self,
        renderer: &mut Renderer,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
        transfer_budget: Duration,
    ) -> Result<WindowDamage, String> {
        if self
            .backing
            .as_ref()
            .is_some_and(|backing| !backing.matches(target, frame.scale))
        {
            self.backing = None;
            self.previous = None;
            self.defer_analysis();
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        let analysis_start = Instant::now();
        if self
            .previous
            .as_ref()
            .is_some_and(|old| old.geometry.custom_items.iter().any(|token| !token.alive()))
        {
            // Losing the baseline alone would still leave the old pixels valid.
            self.invalidate_scene_sources();
        }
        renderer.text.set_window(scene);
        let window = Rect::new(
            0.0,
            0.0,
            target.width() as f32 / frame.scale,
            target.height() as f32 / frame.scale,
        );
        let current = (window == layout.bounds)
            .then(|| Scene::capture(renderer, scene, layout, frame, target, &mut self.previous))
            .flatten();
        let Some((current, projected)) = current else {
            self.previous = None;
            self.defer_analysis();
            return self.direct_paint(renderer, scene, layout, target, frame);
        };

        let planned = projected.or_else(|| {
            self.previous
                .as_ref()
                .map(|previous| WindowDamage::between(previous, &current))
        });
        if planned == Some(WindowDamage::Full) {
            if self.forced {
                self.previous = Some(current);
            }
            self.defer_analysis();
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        if planned.is_none() && !self.forced {
            // Establish the scene baseline with a direct frame. The first
            // snapshot does not offer evidence that future damage stays local.
            self.previous = Some(current);
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        let refresh_captures = !current.geometry.capture_images.is_empty()
            && (renderer.needs_redraw
                || planned != Some(WindowDamage::Unchanged)
                || self.previous.as_ref().is_none_or(|previous| {
                    !current.root.shares_storage_with(&previous.root)
                        || !Rc::ptr_eq(&current.geometry, &previous.geometry)
                }));
        if (renderer.scene3d.animated_effects() || renderer.scene3d.extension_redraws.active())
            && !refresh_captures
        {
            self.previous = None;
            self.invalidate();
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        let planned = planned.unwrap_or(WindowDamage::Unchanged);
        // Use the previous frame only to estimate the work. The replay is
        // resolved with the changes reported by the current offscreen passes.
        let estimated = if refresh_captures && !self.forced {
            current
                .geometry
                .with_capture_damage(planned, renderer.scene_item_textures.capture_changes())
        } else {
            planned
        };
        let damage = planned.regions();
        let estimated_damage = estimated.regions();
        let valid = self.backing.as_ref().is_some_and(|backing| backing.valid);
        let native_candidate = !current.geometry.custom_items.is_empty()
            && current.geometry.items.len() <= 2048
            && damage.as_ref().is_some_and(|regions| regions.len == 1)
            && matches!(
                target.format(),
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            );
        let can_update_pixels = !refresh_captures
            && valid
            && damage.is_some()
            && self.backing.as_ref().is_some_and(|backing| {
                backing
                    .texture
                    .usage()
                    .contains(wgpu::TextureUsages::COPY_DST)
            })
            && !renderer.needs_redraw
            && !renderer.cache_opaque_layers
            && !renderer.inspect_scene
            && current.input.is_empty()
            && current.geometry.islands.is_empty()
            && (current.geometry.replay_index.is_some() || native_candidate)
            && renderer.scene_item_textures.is_idle();
        // The cost query already walks the same painters needed for each fill.
        let mut top_painters = (can_update_pixels && !self.forced).then_some([None; MAX_REGIONS]);
        // The first damage query can include building the painter index.
        // Give cheap native updates one more direct frame to measure a warm
        // query before backing off. This does not qualify a backing texture.
        let cold_patch = !valid
            && native_candidate
            && self.direct.many_opaque_leaves
            && self.analysis.previous.is_none()
            && self.direct.typical > transfer_budget;
        if (!self.forced && estimated == WindowDamage::Full)
            || !self.profitable(
                &current,
                estimated_damage.as_ref(),
                transfer_budget,
                analysis_start,
                valid,
                top_painters.as_mut(),
            )
        {
            if cold_patch && self.analysis.misses == 1 {
                self.previous = Some(current);
            } else {
                self.defer_analysis();
            }
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        if !valid && !self.forced {
            self.small_frames += 1;
            if self.small_frames < PRIME_AFTER {
                self.previous = Some(current);
                return self.direct_paint(renderer, scene, layout, target, frame);
            }
        }
        let backing = self
            .backing
            .take()
            .or_else(|| WindowBacking::new(renderer, target, frame.scale));
        let Some(mut backing) = backing else {
            self.defer_analysis();
            return self.direct_paint(renderer, scene, layout, target, frame);
        };
        // A shared index proves that only eligible background values changed.
        // Position updates consume the previous snapshot before we get here.
        let same_geometry = self
            .previous
            .as_ref()
            .is_some_and(|previous| Rc::ptr_eq(&previous.geometry, &current.geometry));
        if !same_geometry {
            backing.patches.clear();
        }
        let mut work = if valid { planned } else { WindowDamage::Full };
        let texture_sources_idle = || {
            !scene.contains_scene_feature(xrack_runtime::SceneFeature::SceneTextureSource)
                && !scene.contains_scene_feature(xrack_runtime::SceneFeature::SceneImageTexture)
        };
        let solid_updates = &mut self.solid_updates;
        let mut patches = Vec::new();
        let mut remaining_damage = None;
        if can_update_pixels
            && let Some(regions) = damage.as_ref()
            && texture_sources_idle()
        {
            let cache_patches = same_geometry && renderer.display_batching;
            let mut remaining = DamageRegions::default();
            // Keep the CPU pixel budget bounded as the rectangle count grows.
            let mut upload_pixels = regions.len.max(16).next_power_of_two() as u64 * 256;
            if regions.merged_to_fit
                && backing
                    .texture
                    .usage()
                    .contains(wgpu::TextureUsages::STORAGE_BINDING)
            {
                // A compute fill uploads small records even when a merged area covers many pixels.
                upload_pixels *= 3;
            }
            for (index, &region) in regions.rectangles().iter().enumerate() {
                let pixels = u64::from(region.width) * u64::from(region.height);
                if native_candidate
                    && pixels <= upload_pixels
                    && let Some(update) = current
                        .geometry
                        .native_patch(renderer, scene, layout, region)
                {
                    solid_updates.push(update);
                    continue;
                }
                if pixels <= upload_pixels
                    && let Some(update) = current.geometry.solid_update(
                        scene,
                        layout,
                        region,
                        frame,
                        top_painters.as_ref().map_or_else(
                            || current.geometry.top_painter(region),
                            |tops| tops[index],
                        ),
                    )
                {
                    solid_updates.push(update);
                    upload_pixels -= pixels;
                    continue;
                }
                if cache_patches
                    && let Some(key) = current.geometry.patch_key(scene, region)
                    && let Some(patch) = backing.prepare_patch(&renderer.device, key)
                {
                    let restore = patch.restore;
                    patches.push(patch);
                    if restore {
                        continue;
                    }
                }
                // Resolved regions are already sorted and disjoint. Each indexed
                // painter fits in one region or clips its writes to the replay.
                remaining.insert_at(remaining.len, region);
            }
            remaining_damage = Some(remaining);
        }
        if valid && damage.is_some() && (!native_candidate || solid_updates.is_empty()) {
            // A changed scene or non-solid update must qualify again.
            self.direct.many_opaque_leaves = false;
        }
        let repaint = remaining_damage.as_ref().or(damage.as_ref());
        let solid_fills = &mut self.canvas_fills;
        solid_fills.clear();
        // Large mixed batches can avoid a separate dispatch or upload pass.
        // Small batches cost less as direct writes.
        if repaint.is_some_and(|regions| regions.len > 0)
            && solid_updates.len() >= 128
            && !renderer.rectangle_batches.disabled
        {
            let clip = Rect::new(
                0.0,
                0.0,
                target.width() as f32 / frame.scale,
                target.height() as f32 / frame.scale,
            );
            let mut push = |rect: DamageRect, color: [u8; 4]| {
                let rect = crate::retained_layers::logical_bounds(rect.as_rect(), frame.scale);
                let color = xrack_runtime::Color(u32::from_be_bytes(color));
                let Some(solid) =
                    crate::rectangle::Solid::from_rect(rect, clip, color, frame.scale)
                else {
                    return false;
                };
                solid_fills.push(solid);
                true
            };
            if !solid_updates.iter().all(|update| match &update.pixels {
                SolidPixels::Single(color) => push(update.region, *color),
                SolidPixels::Pieces(pieces) => {
                    pieces.iter().all(|&(rect, color)| push(rect, color))
                }
            }) {
                solid_fills.clear();
            }
        }
        #[cfg(not(target_family = "wasm"))]
        let defer = renderer.window_handoff;
        #[cfg(target_family = "wasm")]
        let defer = false;
        let transfer = if defer {
            #[cfg(not(target_family = "wasm"))]
            {
                renderer.window_transfer = Some(WindowTransfer {
                    resources: backing.transfer.clone(),
                    target: target.clone(),
                    patches,
                    updates: if solid_fills.is_empty() {
                        std::mem::take(solid_updates)
                    } else {
                        Vec::new()
                    },
                });
            }
            None
        } else {
            Some(
                backing
                    .transfer
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .encode_transfer(
                        &renderer.device,
                        &renderer.queue,
                        target,
                        &patches,
                        if solid_fills.is_empty() {
                            solid_updates
                        } else {
                            &[]
                        },
                    ),
            )
        };
        solid_updates.clear();
        if refresh_captures && valid {
            let mut capture_damage = WindowCaptureDamage {
                geometry: &current.geometry,
                work,
            };
            renderer.paint_frame_with_transfer(
                scene,
                layout,
                &backing.texture,
                frame,
                transfer.map(crate::FrameOutput::Transfer),
                Some(&mut capture_damage),
            )?;
            work = capture_damage.work;
        } else if work == WindowDamage::Unchanged || repaint.is_some_and(|regions| regions.len == 0)
        {
            if renderer.cache_opaque_layers || renderer.inspect_scene {
                renderer.scene_changes = renderer
                    .render_scene
                    .synchronize(scene, renderer.scene_generation);
            }
            xrack_runtime::update_profile::submit_gpu();
            xrack_runtime::update_profile::transfer_window_image();
            if transfer.is_some() {
                crate::render_graph::Submission::one(
                    &renderer.queue,
                    crate::render_graph::Stage::Transfer,
                    transfer,
                );
            }
        } else {
            let damage = repaint.filter(|_| valid);
            let replay = damage.and_then(|regions| current.geometry.damaged_children(regions));
            renderer.paint_frame_with_transfer(
                scene,
                layout,
                &backing.texture,
                PaintFrame {
                    damage: damage.map(|regions| crate::PaintDamage {
                        regions,
                        replay: replay.as_ref(),
                        solid_fills,
                    }),
                    ..frame
                },
                transfer.map(crate::FrameOutput::Transfer),
                None,
            )?;
        }
        backing.valid = true;
        self.retry_interval = RETRY_INTERVAL;
        self.backing = Some(backing);
        self.previous = Some(current);
        Ok(work)
    }
}

impl Renderer {
    /// Bypass the adaptive cost policy for comparison and diagnostics.
    /// All safety checks and direct full-frame fallbacks still apply.
    #[doc(hidden)]
    pub fn set_window_damage_forced(&mut self, forced: bool) {
        if forced != self.window_damage.forced {
            self.window_damage = WindowDamageState {
                forced,
                ..Default::default()
            };
        }
    }

    pub(crate) fn paint_window(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
    ) -> Result<WindowDamage, String> {
        if frame.input.has_system_back_offset() {
            self.window_damage.invalidate_scene_sources();
            self.paint_frame(scene, layout, target, frame)?;
            return Ok(WindowDamage::Full);
        }
        // Require a conservative savings margin for each window size.
        // CPU savings are the signal so the UI thread never waits for GPU timing.
        let pixels = u64::from(target.width()) * u64::from(target.height());
        // Many native fills can join one batch, making a full frame cheap
        // enough to hide the even cheaper single-patch path. On Metal a
        // measured patch needs only a queue write and a direct texture copy.
        // Keep the usual margin for shader blits, other adapters and scenes.
        let patch_copy = self.window_damage.direct.many_opaque_leaves
            && self.backend == wgpu::Backend::Metal
            && frame.prepared_layout.is_some()
            && target.usage().contains(wgpu::TextureUsages::COPY_DST)
            && matches!(
                target.format(),
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            );
        let fixed_us = if patch_copy { 45 } else { 150 };
        let transfer_budget = Duration::from_micros(fixed_us + pixels.div_ceil(32_000));
        if !self.window_damage.can_analyze(transfer_budget, patch_copy) {
            let state = &mut self.window_damage;
            state.previous = None;
            state.invalidate();
            if state.direct.typical < transfer_budget {
                state.backing = None;
            }
            let start = state.direct.start_sample();
            let before = self.paint_node_stats.opaque_leaves;
            self.paint_frame(scene, layout, target, frame)?;
            self.window_damage.direct.many_opaque_leaves =
                self.paint_node_stats.opaque_leaves.saturating_sub(before) >= MIN_SKIPPED_WORK;
            if let Some(start) = start {
                self.window_damage.direct.observe(start.elapsed());
            }
            return Ok(WindowDamage::Full);
        }
        let mut damage = std::mem::take(&mut self.window_damage);
        let result = damage.paint(self, scene, layout, target, frame, transfer_budget);
        if result.is_err() {
            damage.previous = None;
            damage.invalidate();
        }
        self.window_damage = damage;
        result
    }
}
