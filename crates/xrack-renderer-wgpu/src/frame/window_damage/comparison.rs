//! Compare prepared scene snapshots and collect local damage.

use super::*;

impl Scene {
    pub(super) fn capture(
        renderer: &mut Renderer,
        scene: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        target: &wgpu::Texture,
        previous: &mut Option<Self>,
        force_regions: bool,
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
        let mut clipped_parts = LocalReplay {
            force_regions,
            enabled: renderer.subtree_geometry && !renderer.rectangle_batches.disabled,
            stats: &mut renderer.paint_node_stats,
            items: Vec::new(),
        };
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
                        &previous.geometry,
                        &mut paint_updates,
                        &mut clipped_parts,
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
        let current = Self {
            root: scene.clone(),
            layout: layout_key,
            input: geometry.paint_input(frame),
            active_viewports: geometry.active_viewports(scene, layout, frame),
            geometry,
            style,
            paint_updates,
            paint_since_geometry,
        };
        let planned = can_reuse
            .filter(|_| !clipped_parts.items.is_empty())
            .map(|old| WindowDamage::between_clipped(old, &current, &clipped_parts.items));
        Some((current, planned))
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
            || !self.root.same_paint_inputs(scene, PaintComparison::Item)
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
            if !old_node.same_paint_inputs(new_node, PaintComparison::PositionAndBackgroundResolved)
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

    pub(super) fn viewport_damage(&self, after: &Self, damage: &mut DamageRegions) -> bool {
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

    pub(super) fn input_changed(&self, old: usize, after: &Self, new: usize) -> bool {
        let old = self.input.get(&old).copied().unwrap_or_default();
        let new = after.input.get(&new).copied().unwrap_or_default();
        old.needs_damage(new)
    }

    pub(super) fn changed_geometry(&self, after: &Self, damage: &mut DamageRegions) -> bool {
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

fn same_canvas_path_geometry(before: &Node, after: &Node) -> bool {
    let canvas_path = |node: &Node| {
        matches!(item_paint(node), ItemPaint::Vector)
            && node.boolean("__canvas-path", false)
            && node.children.is_empty()
    };
    let geometry =
        |(name, _): &(&str, xrack_runtime::PropertyRef<'_>)| !matches!(*name, "fill" | "stroke");
    canvas_path(before)
        && canvas_path(after)
        && before
            .properties
            .iter()
            .filter(geometry)
            .eq(after.properties.iter().filter(geometry))
}

struct LocalReplay<'a> {
    force_regions: bool,
    stats: &'a mut crate::PaintNodeStats,
    enabled: bool,
    items: Vec<usize>,
}

fn collect_local_paint_changes(
    before: &Node,
    after: &Node,
    layout: &LayoutNode,
    frame: PaintFrame<'_>,
    geometry: &Geometry,
    damage: &mut DamageRegions,
    clipped_parts: &mut LocalReplay<'_>,
) -> bool {
    let viewport = geometry.index.viewport;
    if is_paint_viewport(item_paint(before))
        || is_fractional_canvas_viewport(before, layout, frame.scale)
        || before.children.len() != after.children.len()
        || after.children.len() != layout.children.len()
    {
        return false;
    }
    if !before.same_paint_inputs(after, PaintComparison::Item) {
        let native = before.same_custom_paint_geometry(after);
        if native
            && clipped_parts.enabled
            && clipped_parts.items.len() < 16
            && let Some(item) = parts::collect(
                before,
                after,
                layout,
                geometry,
                damage,
                clipped_parts.stats,
                clipped_parts.force_regions,
            )
        {
            clipped_parts.items.push(item);
            return true;
        }
        if native || same_canvas_path_geometry(before, after) {
            let extent = paint_extent(after, layout, frame);
            return damage.insert(
                device_extent(after, layout, extent, frame.scale, None).intersect(viewport),
            );
        }
        if !matches!(item_paint(after), ItemPaint::Rectangle)
            || !after.children.is_empty()
            || !before.same_paint_inputs(after, PaintComparison::BackgroundResolved)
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
                || collect_local_paint_changes(
                    before,
                    after,
                    layout,
                    frame,
                    geometry,
                    damage,
                    clipped_parts,
                )
        })
}

fn same_layout(old: Option<&Rc<LayoutNode>>, new: Option<&Rc<LayoutNode>>) -> bool {
    old.zip(new).is_some_and(|(old, new)| Rc::ptr_eq(old, new))
}
