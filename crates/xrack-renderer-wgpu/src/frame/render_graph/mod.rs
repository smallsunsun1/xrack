//! UI-thread render graph. One flat arena per fixed declaration tree. Dynamic
//! mounts keep their own path/row based caches; a declaration isn't a RowKey.
mod schedule;
use std::{cell::RefCell, collections::BTreeSet, ops::Range, rc::Rc};
use xrack_layout::item::{ItemPaint, ItemPaintSlot, paint};
use xrack_painter::renderer::DirtyRanges;
use xrack_runtime::{Node, PaintComparison, RenderPlan};

const MAX_SLOTS: usize = 4096;
const MAX_PAGES: usize = 8;

#[derive(Default, Clone, Copy, Debug)]
pub struct RenderGraphStats {
    pub slots: usize,
    pub compared: usize,
    /// Slots visited directly through validated change paths.
    pub scheduled: usize,
    pub scheduled_frames: usize,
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
    previous: Option<(xrack_runtime::SharedNodeIdentity, RenderPlan)>,
    regions: Vec<Range<usize>>,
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
    /// Formula invalidations wake a tracker before the next value is known.
    /// Drop only entries proved clean by an actual evaluation. An older scene
    /// submitted before its replacement must leave live writes pending.
    fn retire_equal_inputs(&self) {
        self.pending.borrow_mut().retain(|&i| {
            self.slots
                .get(i)
                .and_then(Option::as_ref)
                .and_then(|slot| slot.inputs.as_ref())
                .is_none_or(xrack_runtime::PropertyTracker::is_dirty)
        });
    }

    pub fn pending_ranges(&self) -> Vec<Range<usize>> {
        self.retire_equal_inputs();
        let mut ranges = DirtyRanges::default();
        for &index in self.pending.borrow().iter() {
            ranges.mark(index..index + 1);
        }
        for page in &self.pages {
            page.retire_equal_inputs();
            let base = (page.first - self.first) as usize;
            for &index in page.pending.borrow().iter() {
                ranges.mark(base + index..base + index + 1);
            }
        }
        ranges.intervals().to_vec()
    }
    fn reset(&mut self) {
        self.previous = None;
        self.regions.clear();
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

    #[cfg(test)]
    pub fn synchronize(&mut self, root: &Node) {
        self.synchronize_delta(root, &xrack_runtime::SceneDelta::default());
    }

    pub fn synchronize_delta(&mut self, root: &Node, delta: &xrack_runtime::SceneDelta) {
        self.retire_equal_inputs();
        for page in &self.pages {
            page.retire_equal_inputs();
        }
        if !self.schedule(root, delta) {
            self.synchronize_tree(root);
        }
        self.previous = root
            .render_plan()
            .filter(|_| self.stats.slots != 0)
            .map(|plan| (root.snapshot_identity(), plan));
    }

    fn synchronize_tree(&mut self, root: &Node) {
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
        self.finish_slots();
    }

    fn finish_slots(&mut self) {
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
        self.regions.clear();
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
            self.regions.push(start..end);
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

    fn update_slot(
        &mut self,
        node: &Node,
        index: usize,
        end: usize,
        plan: RenderPlan,
    ) -> Option<bool> {
        let span = plan.declarations();
        let mut changed_end = index;
        if let Some(slot) = self.slots.get_mut(index)?.as_mut() {
            if slot.source.shares_storage_with(node) {
                self.stats.skipped += span.len();
                return Some(false);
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
                || !slot.source.same_paint_inputs(node, PaintComparison::Item)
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
        Some(true)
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
        if !self.update_slot(node, index, end, plan)? {
            return Some(end);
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
        let mut scoped = scope_required(node);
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
mod tests;

fn scope_required(node: &Node) -> bool {
    !matches!(
        paint(node),
        ItemPaint::Rectangle
            | ItemPaint::Container(_)
            | ItemPaint::Text
            | ItemPaint::Label
            | ItemPaint::Image { animated: false }
    )
}
