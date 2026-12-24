//! UI-thread render graph. One flat arena per fixed declaration tree. Dynamic
//! mounts keep their own path/row based caches; a declaration isn't a RowKey.
use std::ops::Range;
use xrack_layout::item::{ItemPaint, ItemPaintSlot, paint};
use xrack_painter::renderer::DirtyRanges;
use xrack_runtime::{Node, RenderPlan};

const MAX_SLOTS: usize = 4096;

#[derive(Default, Clone, Copy, Debug)]
pub struct RenderGraphStats {
    pub slots: usize,
    pub compared: usize,
    pub skipped: usize,
    pub dirty: usize,
    pub ranges: usize,
    pub planned_roots: usize,
    /// Speculative flat batch traversals avoided by the resolved paint route.
    pub scoped_groups: usize,
}

#[derive(Default)]
pub(crate) struct RenderGraph {
    first: u32,
    slots: Vec<Option<Slot>>,
    dirty: DirtyRanges,
    stats: RenderGraphStats,
}

struct Slot {
    source: Node,
    visual: ItemPaintSlot,
    boundary: bool,
    scoped: bool,
}

impl RenderGraph {
    pub fn stats(&self) -> RenderGraphStats {
        self.stats
    }

    pub fn dirty(&self) -> &[Range<usize>] {
        self.dirty.intervals()
    }

    pub fn synchronize(&mut self, root: &Node) {
        self.dirty.clear();
        self.stats = RenderGraphStats::default();
        let Some(plan) = root.render_plan() else {
            self.slots.clear();
            return;
        };
        let span = plan.declarations();
        if span.len() > MAX_SLOTS || plan.local() & RenderPlan::STRUCTURE != 0 {
            self.slots.clear();
            return;
        }
        if span.start != self.first || span.len() != self.slots.len() {
            self.first = span.start;
            self.slots.clear();
            self.slots.resize_with(span.len(), Default::default);
        }
        // Static sharing, delegates and hand-modified trees can invalidate
        // declaration order. Never address an unrelated slot in that case.
        if self.visit(root, 0) != Some(span.len()) {
            self.slots.clear();
            self.dirty.clear();
            self.stats = RenderGraphStats::default();
            return;
        }
        self.stats.slots = self.slots.len();
        self.stats.ranges = self.dirty.intervals().len();
        for range in self.dirty.intervals() {
            self.stats.dirty += range.len();
            for slot in self.slots[range.clone()].iter_mut().flatten() {
                // Recompute only the affected draw scopes. Layout, input,
                // theme, resources and clip are still checked at paint time.
                slot.visual.invalidate();
                slot.boundary = planned_root(&slot.source);
            }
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
        if let Some(slot) = self.slots.get_mut(index)?.as_mut() {
            if slot.source.shares_storage_with(node) {
                self.stats.skipped += span.len();
                return Some(end);
            }
            self.stats.compared += 1;
            if slot.source.render_plan() != Some(plan)
                || slot.source.kind != node.kind
                || slot.source.element_id() != node.element_id()
                || slot.source.routing_row_key() != node.routing_row_key()
                || slot.source.dynamic_mount_key() != node.dynamic_mount_key()
            {
                slot.visual = ItemPaintSlot::default();
                self.dirty.mark(index..end);
            } else if !slot.source.same_own_paint_inputs(node) {
                self.dirty.mark(index..index + 1);
            }
            slot.source = node.clone();
        } else {
            self.slots[index] = Some(Slot {
                source: node.clone(),
                visual: ItemPaintSlot::default(),
                boundary: false,
                scoped: false,
            });
            self.dirty.mark(index..end);
        }
        // Descendants of a Loader, conditional or repeat have live identity.
        // They continue through the keyed path. Fixed siblings remain indexed.
        // A materialized view owns its row wrappers. Its template span
        // describes declarations, not the current visible range. Descending
        // into synthetic ListRows would discard the whole fixed arena.
        if node.list.is_some() || plan.local() & RenderPlan::STRUCTURE != 0 {
            self.slots[index].as_mut()?.scoped = node.list.is_some();
            self.slots[index + 1..end].fill_with(Default::default);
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
        let scoped = !node.children.is_empty() && self.slot(node).is_some_and(|s| s.scoped);
        self.stats.scoped_groups += usize::from(scoped);
        scoped
    }

    pub fn boundary(&mut self, node: &Node) -> bool {
        let use_root = self
            .slot(node)
            .map_or_else(|| planned_root(node), |s| s.boundary);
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
