//! A sparse schedule is valid only for the graph's last committed root.
//! A changed projection, mount or scope goes through the full routing walk.
use super::*;
use xrack_runtime::SceneDelta;

impl RenderGraph {
    pub(super) fn schedule(&mut self, root: &Node, delta: &SceneDelta) -> bool {
        let Some((old, prior)) = &self.previous else {
            return false;
        };
        if !delta.matches_source(old, root)
            || root.render_plan() != Some(*prior)
            || (!self.pages.is_empty() && root.list_view().metrics.is_some())
        {
            return false;
        }
        let mut agenda = Vec::with_capacity(delta.updates().len());
        let mut last = None;
        for update in delta.updates() {
            if update.path.is_empty() && !self.pages.is_empty() {
                continue;
            }
            let Some(node) = root.at_path(update.path) else {
                return false;
            };
            let Some(plan) = node.render_plan() else {
                return false;
            };
            let id = plan.declarations().start;
            if last.is_some_and(|prev| prev >= id) {
                return false;
            }
            last = Some(id);
            let (page, graph) = if self.pages.is_empty() {
                (None, &*self)
            } else {
                let Some(page) = self.pages.partition_point(|p| p.first <= id).checked_sub(1)
                else {
                    return false;
                };
                (Some(page), &self.pages[page])
            };
            let Some(index) = id.checked_sub(graph.first).map(|i| i as usize) else {
                return false;
            };
            let Some(slot) = graph.slots.get(index).and_then(Option::as_ref) else {
                return false;
            };
            let previous = &slot.source;
            if !update.replaces_slot(previous)
                || previous.render_plan() != Some(plan)
                || previous.is_visible() != node.is_visible()
                || previous.scene_texture_only() != node.scene_texture_only()
                || previous.list_view().metrics.is_some() != node.list_view().metrics.is_some()
                || scope_required(previous) != scope_required(node)
            {
                return false;
            }
            agenda.push((page, index, plan, node));
        }
        // The slot addresses have been checked while the old graph is
        // intact. A failed proof above cannot partially consume live marks.
        self.start_schedule();
        for page in &mut self.pages {
            page.start_schedule();
        }
        for (page, index, plan, node) in agenda {
            let graph = match page {
                None => &mut *self,
                Some(i) => &mut self.pages[i],
            };
            let end = index + plan.declarations().len();
            if graph.update_slot(node, index, end, plan).is_none() {
                return false;
            }
            graph.stats.scheduled += 1;
        }
        if self.pages.is_empty() {
            self.finish_schedule();
        } else {
            self.stats.regions = self.pages.len();
            for page in &mut self.pages {
                page.finish_schedule();
                let base = (page.first - self.first) as usize;
                for interval in page.dirty() {
                    self.dirty.mark(base + interval.start..base + interval.end);
                }
                let stats = page.stats();
                self.stats.compared += stats.compared;
                self.stats.scheduled += stats.scheduled;
                self.stats.skipped += stats.skipped;
                self.stats.dirty += stats.dirty;
                self.stats.slots += stats.slots;
                self.stats.dependency_invalidations += stats.dependency_invalidations;
                self.stats.dirty_regions += usize::from(stats.dirty != 0);
            }
            self.stats.ranges = self.dirty.intervals().len();
        }
        true
    }

    fn start_schedule(&mut self) {
        self.dirty.clear();
        self.invalid.clear();
        self.stats = RenderGraphStats {
            scheduled_frames: 1,
            dependency_invalidations: self.pending.borrow().len(),
            ..Default::default()
        };
    }

    fn finish_schedule(&mut self) {
        self.finish_slots();
        self.stats.skipped = self.stats.slots.saturating_sub(self.stats.compared);
        self.stats.regions = self.regions.len();
        let mut first = 0;
        for dirty in &self.invalid {
            first += self.regions[first..].partition_point(|region| region.end <= dirty.start);
            while first < self.regions.len() && self.regions[first].start < dirty.end {
                self.stats.dirty_regions += 1;
                first += 1;
            }
        }
    }
}
