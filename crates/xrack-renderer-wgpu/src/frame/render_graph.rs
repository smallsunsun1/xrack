//! UI-thread render graph. One flat arena per fixed declaration tree. Dynamic
//! mounts keep their own path/row based caches; a declaration isn't a RowKey.
use std::{cell::RefCell, collections::BTreeSet, ops::Range, rc::Rc};
use xrack_layout::item::{ItemPaint, ItemPaintSlot, paint};
use xrack_painter::renderer::DirtyRanges;
use xrack_runtime::{Node, RenderPlan};

const MAX_SLOTS: usize = 4096;
const MAX_PAGES: usize = 8;

#[derive(Default, Clone, Copy, Debug)]
pub struct RenderGraphStats {
    pub slots: usize,
    pub compared: usize,
    /// Mounted declarations invalidated by a live property since the last sync.
    pub dependency_invalidations: usize,
    pub skipped: usize,
    /// Dirty declarations before merging gaps in the bounded upload ranges.
    pub dirty: usize,
    pub ranges: usize,
    /// Independent fixed subtrees immediately below the window.
    pub regions: usize,
    /// Regions containing a changed declaration, before upload ranges merge.
    pub dirty_regions: usize,
    pub planned_roots: usize,
    /// Speculative flat batch traversals avoided by the resolved paint route.
    pub scoped_groups: usize,
}

#[derive(Default)]
pub(crate) struct RenderGraph {
    first: u32,
    slots: Vec<Option<Slot>>,
    // Oversized windows split at fixed sibling boundaries. A page never
    // owns a partial subtree or addresses a live row by its declaration.
    pages: Vec<RenderGraph>,
    dirty: DirtyRanges,
    pending: Rc<RefCell<BTreeSet<usize>>>,
    // Preorder produces sorted, nested or disjoint spans. Keep the exact
    // runs separately so merging small gaps for transport cannot evict
    // clean item paint caches. Bounded by MAX_SLOTS, reused each sync.
    invalid: Vec<Range<usize>>,
    stats: RenderGraphStats,
}

struct Slot {
    inputs: Option<xrack_runtime::PropertyTracker>,
    source: Node,
    visual: ItemPaintSlot,
    boundary: bool,
    region: bool,
    scoped: bool,
}

fn watch(
    node: &Node,
    index: usize,
    marks: &Rc<RefCell<BTreeSet<usize>>>,
) -> Option<xrack_runtime::PropertyTracker> {
    let weak = Rc::downgrade(marks);
    node.watch_render_inputs(move || {
        if let Some(dirty) = weak.upgrade() {
            dirty.borrow_mut().insert(index);
        }
    })
}

impl RenderGraph {
    pub fn pending_ranges(&self) -> Vec<Range<usize>> {
        let mut ranges = DirtyRanges::default();
        for &index in self.pending.borrow().iter() {
            ranges.mark(index..index + 1);
        }
        for page in &self.pages {
            let base = (page.first - self.first) as usize;
            for &index in page.pending.borrow().iter() {
                ranges.mark(base + index..base + index + 1);
            }
        }
        ranges.intervals().to_vec()
    }
    fn reset(&mut self) {
        self.pages.clear();
        self.slots.clear();
        self.pending.borrow_mut().clear();
    }
    pub fn stats(&self) -> RenderGraphStats {
        self.stats
    }

    pub fn dirty(&self) -> &[Range<usize>] {
        self.dirty.intervals()
    }

    pub fn synchronize(&mut self, root: &Node) {
        let previous_regions = self.stats.regions;
        self.dirty.clear();
        self.invalid.clear();
        self.stats = RenderGraphStats::default();
        let Some(plan) = root.render_plan() else {
            self.reset();
            return;
        };
        let span = plan.declarations();
        if plan.local() & RenderPlan::STRUCTURE != 0 {
            self.reset();
            return;
        }
        if span.len() > MAX_SLOTS {
            self.sync_pages(root, span);
            return;
        }
        self.pages.clear();
        self.sync_nodes(std::slice::from_ref(root), span);
        if !self.slots.is_empty() {
            if self.stats.skipped == self.slots.len() {
                self.stats.regions = previous_regions;
            } else {
                self.partition(root);
            }
        }
    }

    fn sync_pages(&mut self, root: &Node, span: Range<u32>) {
        self.first = span.start;
        self.slots.clear();
        self.pending.borrow_mut().clear();
        if root.list_view().metrics.is_some() {
            self.pages.clear();
            return;
        }
        let mut i = 0;
        let mut count = 0;
        let mut next = span.start.saturating_add(1);
        while i < root.children.len() && count < MAX_PAGES {
            let Some(plan) = root.children[i].render_plan() else {
                i += 1;
                continue;
            };
            let mut page_span = plan.declarations();
            if page_span.is_empty() || page_span.start < next || page_span.end > span.end {
                self.reset();
                self.dirty.clear();
                self.stats = RenderGraphStats::default();
                return;
            }
            let first = i;
            next = page_span.end;
            i += 1;
            if page_span.len() > MAX_SLOTS {
                continue;
            }
            while let Some(plan) = root.children.get(i).and_then(Node::render_plan) {
                let child = plan.declarations();
                if child.start != next
                    || child.is_empty()
                    || child.end > span.end
                    || (child.end - page_span.start) as usize > MAX_SLOTS
                {
                    break;
                }
                next = child.end;
                page_span.end = next;
                i += 1;
            }
            if count == self.pages.len() {
                self.pages.push(Self::default());
            }
            let page = &mut self.pages[count];
            count += 1;
            page.stats = RenderGraphStats::default();
            page.invalid.clear();
            page.dirty.clear();
            let base = (page_span.start - span.start) as usize;
            page.sync_nodes(&root.children[first..i], page_span);
            for range in page.dirty() {
                self.dirty.mark(base + range.start..base + range.end);
            }
            let stats = page.stats();
            self.stats.slots += stats.slots;
            self.stats.skipped += stats.skipped;
            self.stats.compared += stats.compared;
            self.stats.dependency_invalidations += stats.dependency_invalidations;
            self.stats.dirty += stats.dirty;
            self.stats.regions += usize::from(stats.slots != 0);
            self.stats.dirty_regions += usize::from(stats.dirty != 0);
        }
        self.pages.truncate(count);
        self.stats.ranges = self.dirty.intervals().len();
    }

    fn sync_nodes(&mut self, nodes: &[Node], span: Range<u32>) {
        if span.start != self.first || span.len() != self.slots.len() {
            self.first = span.start;
            self.reset();
            self.slots.resize_with(span.len(), Default::default);
        }
        self.stats.dependency_invalidations = self.pending.borrow().len();
        // Static sharing, delegates and hand-modified trees can invalidate
        // declaration order. Never address an unrelated slot in that case.
        if nodes.iter().try_fold(0, |i, node| self.visit(node, i)) != Some(span.len()) {
            self.reset();
            self.dirty.clear();
            self.stats = RenderGraphStats::default();
            return;
        }
        self.stats.slots = self.slots.len();
        for range in &self.invalid {
            self.dirty.mark(range.clone());
            self.stats.dirty += range.len();
            for slot in self.slots[range.clone()].iter_mut().flatten() {
                // Recompute only the affected draw scopes. Layout, input,
                // theme, resources and clip are still checked at paint time.
                slot.visual.invalidate();
                slot.boundary = planned_root(&slot.source);
            }
        }
        self.stats.ranges = self.dirty.intervals().len();
    }

    // Top-level declaration spans never overlap. Descendants of a dynamic
    // mount belong to the keyed painter. Damage to the window itself affects
    // composition, not every child's local content.
    fn partition(&mut self, root: &Node) {
        if root.list_view().metrics.is_some()
            || root.children.len() + 1 == self.slots.len() && root.children.len() > 64
        {
            return;
        }
        let mut cursor = 0;
        for child in &root.children {
            let Some(plan) = child.render_plan() else {
                continue;
            };
            let span = plan.declarations();
            let start = (span.start - self.first) as usize;
            let end = (span.end - self.first) as usize;
            let Some(slot) = self.slots.get_mut(start).and_then(Option::as_mut) else {
                continue;
            };
            slot.region = false;
            // Ordinary leaves belong to their parent's batch.
            if span.len() == 1
                && !matches!(
                    child.kind,
                    xrack_runtime::ItemKind::SceneView3D | xrack_runtime::ItemKind::TileMap2D
                )
            {
                continue;
            }
            if plan.local() & RenderPlan::STRUCTURE != 0 || child.list_view().metrics.is_some() {
                continue;
            }
            while self.invalid.get(cursor).is_some_and(|r| r.end <= start) {
                cursor += 1;
            }
            let dirty = self.invalid.get(cursor).is_some_and(|r| r.start < end);
            self.stats.regions += 1;
            self.stats.dirty_regions += usize::from(dirty);
            // Keep substantial passive panels out of a changing sibling's
            // batch. The retained painter verifies geometry, clip and pixels.
            slot.region = !slot.scoped
                && child.kind == xrack_runtime::ItemKind::Rectangle
                && span.len() >= 32
                && plan.subtree() & RenderPlan::STRUCTURE == 0;
        }
    }

    fn visit(&mut self, node: &Node, index: usize) -> Option<usize> {
        let plan = node.render_plan()?;
        let span = plan.declarations();
        if span.start.checked_sub(self.first)? as usize != index || index >= MAX_SLOTS {
            return None;
        }
        let end = index.checked_add(span.len())?;
        if end > self.slots.len() {
            return None;
        }
        let mut changed_end = index;
        if let Some(slot) = self.slots.get_mut(index)?.as_mut() {
            if slot.source.shares_storage_with(node) {
                self.stats.skipped += span.len();
                return Some(end);
            }
            self.stats.compared += 1;
            let pending = self.pending.borrow_mut().remove(&index);
            // A property can select a different source at runtime. Replace
            // reverse links only for invalidated or rebound expressions.
            if pending || !slot.source.same_render_inputs(node) {
                slot.inputs = watch(node, index, &self.pending);
            }
            if pending {
                xrack_runtime::update_profile::record(
                    "render-input",
                    node.element_id().unwrap_or("<unnamed>"),
                    None,
                );
            }
            if slot.source.render_plan() != Some(plan)
                || slot.source.kind != node.kind
                || slot.source.element_id() != node.element_id()
                || slot.source.routing_row_key() != node.routing_row_key()
                || slot.source.dynamic_mount_key() != node.dynamic_mount_key()
            {
                slot.region = false;
                slot.visual = ItemPaintSlot::default();
                changed_end = end;
            } else if (pending
                && plan.local() & (RenderPlan::TEXT | RenderPlan::PAINT | RenderPlan::CLIP) != 0)
                || !slot.source.same_own_paint_inputs(node)
            {
                // A table/model may keep the same handle across a mutation.
                // A direct paint dependency therefore invalidates its own slot
                // even when comparing the two handles would report equality.
                changed_end = index + 1;
            }
            slot.source = node.clone();
        } else {
            self.slots[index] = Some(Slot {
                inputs: watch(node, index, &self.pending),
                source: node.clone(),
                visual: ItemPaintSlot::default(),
                boundary: false,
                region: false,
                scoped: false,
            });
            changed_end = end;
        }
        if changed_end > index {
            if let Some(last) = self.invalid.last_mut()
                && index <= last.end
            {
                last.end = last.end.max(changed_end);
            } else {
                self.invalid.push(index..changed_end);
            }
        }
        // Descendants of a Loader, conditional or repeat have live identity.
        // They continue through the keyed path. Fixed siblings remain indexed.
        // A materialized view owns its row wrappers. Its template span
        // describes declarations, not the current visible range. Descending
        // into synthetic ListRows would discard the whole fixed arena.
        if node.list_view().metrics.is_some() || plan.local() & RenderPlan::STRUCTURE != 0 {
            self.slots[index].as_mut()?.scoped = node.list_view().metrics.is_some();
            self.slots[index + 1..end].fill_with(Default::default);
            if end > index + 1 {
                self.pending
                    .borrow_mut()
                    .retain(|&i| i <= index || i >= end);
            }
            return Some(end);
        }
        // The display list accepts a fixed set of leaf roles and passive
        // containers. Propagate mandatory paint scopes once, so a nested
        // control doesn't cause a failed batch attempt at every ancestor.
        let mut scoped = !matches!(
            paint(node),
            ItemPaint::Rectangle
                | ItemPaint::Container(_)
                | ItemPaint::Text
                | ItemPaint::Label
                | ItemPaint::Image { animated: false }
        );
        let mut cursor = index + 1;
        for child in &node.children {
            let child_slot = cursor;
            cursor = self.visit(child, cursor)?;
            scoped |= self.slots[child_slot].as_ref()?.scoped;
        }
        self.slots[index].as_mut()?.scoped =
            scoped && node.is_visible() && !node.scene_texture_only();
        (cursor == end).then_some(end)
    }

    fn slot(&mut self, node: &Node) -> Option<&mut Slot> {
        if !self.pages.is_empty() {
            let start = node.render_plan()?.declarations().start;
            let page = self
                .pages
                .partition_point(|p| p.first <= start)
                .checked_sub(1)?;
            return self.pages[page].slot(node);
        }
        let index = node
            .render_plan()?
            .declarations()
            .start
            .checked_sub(self.first)?;
        self.slots
            .get_mut(index as usize)?
            .as_mut()
            .filter(|s| s.source.shares_storage_with(node))
    }

    pub fn visual(&mut self, node: &Node) -> Option<&mut ItemPaintSlot> {
        Some(&mut self.slot(node)?.visual)
    }

    pub fn requires_scope(&mut self, node: &Node) -> bool {
        let scoped =
            !node.children.is_empty() && self.slot(node).is_some_and(|s| s.scoped || s.region);
        self.stats.scoped_groups += usize::from(scoped);
        scoped
    }

    pub fn boundary(&mut self, node: &Node) -> bool {
        let use_root = self
            .slot(node)
            .map_or_else(|| planned_root(node), |s| s.boundary || s.region);
        self.stats.planned_roots += usize::from(use_root);
        use_root
    }
}

fn planned_root(node: &Node) -> bool {
    node.render_plan().is_some_and(|plan| {
        plan.local() & RenderPlan::TRANSFORM != 0
            && plan.subtree() & RenderPlan::STRUCTURE == 0
            && plan.declarations().len() >= 3
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_windows_keep_sparse_changes_relative_to_the_mount() {
        let mut root = Node::new("Window", None);
        root.set_render_plan(RenderPlan::new(40, 4141, 0, RenderPlan::PAINT));
        for i in 41..4141 {
            let mut node = Node::new("Rectangle", None);
            node.set_render_plan(RenderPlan::new(
                i,
                i + 1,
                RenderPlan::PAINT,
                RenderPlan::PAINT,
            ));
            root.children.push(node);
        }
        let mut graph = RenderGraph::default();
        graph.synchronize(&root);
        assert_eq!(graph.stats().slots, 4100);
        root.children[4097].set_property("opacity", xrack_runtime::Value::Float(0.5));
        graph.synchronize(&root);
        assert_eq!(graph.stats().dirty_regions, 1);
        assert_eq!(graph.dirty(), &[4098..4099]);
        assert!(graph.visual(&root.children[4097]).is_some());
        assert!(graph.visual(&root).is_none());
        root.children.swap(0, 1);
        graph.synchronize(&root);
        assert_eq!(graph.stats().slots, 0);
    }

    #[test]
    fn world_and_hud_keep_independent_paint_regions() {
        let mut scene = Node::new("Window", None);
        scene.set_render_plan(RenderPlan::new(11, 45, 0, RenderPlan::PAINT));
        let mut hud = Node::new("Rectangle", Some("hud"));
        hud.set_render_plan(RenderPlan::new(12, 44, 0, RenderPlan::PAINT));
        for i in 13..44 {
            let mut digit = Node::new("Rectangle", None);
            digit.set_render_plan(RenderPlan::new(
                i,
                i + 1,
                RenderPlan::PAINT,
                RenderPlan::PAINT,
            ));
            hud.children.push(digit);
        }
        let mut world = Node::new("SceneView3D", Some("world"));
        world.set_render_plan(RenderPlan::new(
            44,
            45,
            RenderPlan::PAINT,
            RenderPlan::PAINT,
        ));
        scene.children.extend([hud, world]);
        let mut g = RenderGraph::default();
        g.synchronize(&scene);
        assert_eq!((g.stats().regions, g.stats().dirty_regions), (2, 2));
        assert!(g.requires_scope(&scene.children[0]));
        assert!(g.boundary(&scene.children[0]));
        scene.children[1].set_property("camera-yaw", xrack_runtime::Value::Float(13.));
        g.synchronize(&scene);
        assert_eq!(g.stats().dirty_regions, 1);
        assert_eq!(g.stats().skipped, 32);
        scene.children[0].children[6].set_property("opacity", xrack_runtime::Value::Float(0.7));
        g.synchronize(&scene);
        assert_eq!(g.stats().dirty_regions, 1);
        assert_eq!(g.dirty(), &[8..9]);
        g.synchronize(&scene);
        assert_eq!(g.stats().dirty_regions, 0);
    }

    #[test]
    fn coalesces_out_of_order_ranges_and_bounds_fragmentation() {
        let mut dirty = DirtyRanges::default();
        for span in [6..8, 4..5, 1..3, 2..4, 6..7, 9..9] {
            dirty.mark(span);
        }
        assert_eq!(dirty.intervals(), &[1..5, 6..8]);
        dirty.mark(5..6);
        assert_eq!(dirty.intervals(), std::slice::from_ref(&(1..8)));
        for i in (10..210).step_by(2) {
            dirty.mark(i..i + 1);
        }
        assert!(dirty.intervals().len() <= 32);
        for i in (10..210).step_by(2) {
            assert!(dirty.intervals().iter().any(|span| span.contains(&i)));
        }
    }

    #[test]
    fn observed_properties_schedule_only_the_active_branches() {
        use xrack_runtime::{Property, RenderReadScope};
        let a = Property::<i64>::default();
        let b = Property::<i64>::default();
        let choose = Property::<bool>::default();
        let doubled = Property::<i64>::default();
        let render = || {
            let mut root = Node::new("Window", None);
            root.set_render_plan(RenderPlan::new(11, 14, 0, RenderPlan::TEXT));
            for i in 0..2 {
                let mut label = Node::new("Text", None);
                label.set_render_plan(RenderPlan::new(
                    12 + i,
                    13 + i,
                    RenderPlan::TEXT,
                    RenderPlan::TEXT,
                ));
                let reads = RenderReadScope::begin();
                let value = if i == 0 && choose.get(|| true) {
                    doubled.get(|| a.get(|| 1) * 2)
                } else {
                    b.get(|| 0)
                };
                label.properties.insert("text", value.to_string().into());
                reads.finish(&mut label);
                root.children.push(label);
            }
            root
        };
        let mut graph = RenderGraph::default();
        let old = render();
        graph.synchronize(&old);
        a.set_if_changed(2);
        a.set_if_changed(3);
        assert_eq!(graph.pending_ranges(), vec![1..2]);
        // An old snapshot can be submitted before the new scene is evaluated.
        graph.synchronize(&old);
        assert_eq!(graph.pending_ranges(), vec![1..2]);
        graph.synchronize(&render());
        assert_eq!(graph.dirty(), &[1..2]);
        assert!(graph.pending_ranges().is_empty());
        choose.set(false);
        graph.synchronize(&render());
        a.set(9);
        assert!(graph.pending_ranges().is_empty());
        b.set(11);
        assert_eq!(graph.pending_ranges(), vec![1..3]);
        graph.synchronize(&render());
        assert_eq!(graph.stats().dependency_invalidations, 2);
        assert_eq!(graph.dirty(), &[1..3]);
        graph.synchronize(&Node::new("Window", None));
        b.set(15);
        assert!(graph.pending_ranges().is_empty());
    }

    #[test]
    fn merged_upload_gaps_do_not_invalidate_clean_visuals() {
        let mut root = Node::new("Window", None);
        root.set_render_plan(RenderPlan::new(0, 129, 0, 0));
        for i in 1..129 {
            let mut child = Node::new("Rectangle", None);
            child.set_render_plan(RenderPlan::new(i, i + 1, 0, 0));
            root.children.push(child);
        }
        let mut graph = RenderGraph::default();
        graph.synchronize(&root);
        assert_eq!(graph.stats().dirty, 129);
        for child in root.children.iter_mut().step_by(2) {
            child
                .properties
                .insert("background", xrack_runtime::Color(0xdeadbeff).into());
        }
        graph.synchronize(&root);
        assert_eq!(graph.stats().dirty, 64);
        assert_eq!(graph.invalid.len(), 64);
        assert!(graph.dirty().len() <= 32);
        assert!(graph.dirty().iter().map(|span| span.len()).sum::<usize>() > 64);
        graph.synchronize(&root);
        assert_eq!(graph.stats().dirty, 0);
        assert_eq!(graph.stats().skipped, 129);
    }

    #[test]
    fn dynamic_mount_keeps_its_own_identity_and_fixed_siblings_stay_indexed() {
        let mut root = Node::new("Window", None);
        root.set_render_plan(RenderPlan::new(10, 14, 0, RenderPlan::STRUCTURE));
        let mut loader = Node::new("Loader", None);
        loader.set_render_plan(RenderPlan::new(
            11,
            13,
            RenderPlan::STRUCTURE,
            RenderPlan::STRUCTURE,
        ));
        let mut fixed = Node::new("Rectangle", None);
        fixed.set_render_plan(RenderPlan::new(13, 14, 0, 0));
        root.children.extend([loader, fixed]);
        let mut graph = RenderGraph::default();
        graph.synchronize(&root);
        let mut mounted = Node::new("Rectangle", None);
        mounted.set_render_plan(RenderPlan::new(13, 14, 0, 0));
        root.children[0].children.push(mounted);
        graph.synchronize(&root);
        assert!(graph.visual(&root.children[0].children[0]).is_none());
        assert!(graph.visual(&root.children[1]).is_some());
        assert_eq!(graph.stats().skipped, 1);
        assert_eq!(graph.stats().slots, 4);
    }
}
