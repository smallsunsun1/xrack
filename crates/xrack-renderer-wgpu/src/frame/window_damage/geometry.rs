//! Resolve geometry-dependent patches, capture consumers, and stable viewport damage.

use super::*;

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

impl PaintReplayIndex {
    pub(super) fn entry_for_path(&self, path: &[usize]) -> Option<usize> {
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

impl Geometry {
    pub(super) fn new(
        viewport: Rect,
        scale: f32,
        format: wgpu::TextureFormat,
        can_replay: bool,
    ) -> Self {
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
            part_owners: OnceCell::new(),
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

    pub(super) fn with_capture_damage(
        &self,
        work: WindowDamage,
        changed: &BTreeSet<String>,
    ) -> WindowDamage {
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

    pub(super) fn resolve_stable_damage(&self, damage: DamageRegions) -> WindowDamage {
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

    pub(super) fn reposition(&mut self, entry: usize, extent: Rect) {
        if self.index.entries[entry].0 != extent {
            self.damage_plans.get_mut().clear();
            self.index.reposition(entry, extent);
        }
    }

    pub(super) fn patch_key(&self, scene: &Node, region: DamageRect) -> Option<PatchKey> {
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
    pub(super) fn native_patch(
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

    pub(super) fn solid_update(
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

    pub(super) fn top_painter(&self, region: DamageRect) -> Option<usize> {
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

    pub(super) fn damaged_children(&self, regions: &DamageRegions) -> Option<PaintReplay<'_>> {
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

    pub(super) fn active_viewports(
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

    pub(super) fn paint_input(&self, frame: PaintFrame<'_>) -> BTreeMap<usize, PaintInput> {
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

    pub(super) fn capture_item(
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
                self.custom_items
                    .push((self.items.len(), node.custom_paint_lifetime()?));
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

pub(super) fn can_replay_children(node: &Node, layout: &LayoutNode, frame: PaintFrame<'_>) -> bool {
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
