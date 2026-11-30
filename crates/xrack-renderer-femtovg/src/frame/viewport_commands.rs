//! Per-viewport command totals and optional named pass counters.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use xrack_runtime::{
    ViewportAssetUse, ViewportCommandStats, ViewportPassCommandStats, ViewportPassKind,
};

use crate::scene3d::viewport_assets::AssetCollector;

const MAX_PASS_GROUPS: usize = 128;

#[derive(Clone)]
pub(crate) struct ViewportCommands(Rc<CommandLog>);

struct CommandLog {
    totals: Cell<ViewportCommandStats>,
    details: Option<Box<RefCell<ViewportDetails>>>,
}

#[derive(Default)]
struct ViewportDetails {
    groups: PassGroups,
    assets: AssetCollector,
}

#[derive(Default)]
struct PassGroups {
    entries: Vec<ViewportPassCommandStats>,
    truncated: bool,
}

impl ViewportCommands {
    pub fn new(detailed: bool) -> Self {
        Self(Rc::new(CommandLog {
            totals: Cell::new(empty_counts()),
            details: detailed.then(Box::default),
        }))
    }

    pub fn totals(&self) -> ViewportCommandStats {
        self.0.totals.get()
    }

    pub fn take_details(&self) -> (Vec<ViewportPassCommandStats>, bool, ViewportAssetUse) {
        self.0.details.as_ref().map_or_else(
            || (Vec::new(), false, ViewportAssetUse::default()),
            |details| {
                let ViewportDetails { groups, assets } = details.take();
                (groups.entries, groups.truncated, assets.finish())
            },
        )
    }

    pub fn mark_incomplete(&self) {
        let mut counts = self.totals();
        counts.complete = false;
        self.0.totals.set(counts);
    }

    pub fn begin_pass(&self, kind: ViewportPassKind, label: Option<&str>) -> PassCommands {
        let mut counts = empty_counts();
        match kind {
            ViewportPassKind::Render => counts.render_passes = 1,
            ViewportPassKind::Compute => counts.compute_passes = 1,
        }
        let group = self.0.details.as_ref().and_then(|details| {
            details
                .borrow_mut()
                .groups
                .index(kind, label.unwrap_or(kind.name()))
        });
        PassCommands {
            viewport: self.clone(),
            group,
            counts,
        }
    }
}

impl PassGroups {
    fn index(&mut self, kind: ViewportPassKind, label: &str) -> Option<usize> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.kind == kind && entry.name == label)
        {
            return Some(index);
        }
        if self.entries.len() == MAX_PASS_GROUPS {
            self.truncated = true;
            return None;
        }
        let index = self.entries.len();
        self.entries.push(ViewportPassCommandStats {
            kind,
            name: label.to_owned(),
            commands: empty_counts(),
        });
        Some(index)
    }
}

pub(crate) struct PassCommands {
    viewport: ViewportCommands,
    group: Option<usize>,
    counts: ViewportCommandStats,
}

impl PassCommands {
    pub fn mesh(
        &self,
        label: &'static str,
        vertices: &wgpu::Buffer,
        indices: Option<&wgpu::Buffer>,
    ) {
        if let Some(details) = &self.viewport.0.details {
            details.borrow_mut().assets.mesh(label, vertices, indices);
        }
    }

    pub fn textures(&self, textures: &[wgpu::Texture]) {
        if let Some(details) = &self.viewport.0.details {
            details.borrow_mut().assets.textures(textures);
        }
    }

    pub fn draw(&mut self, elements: u64, instances: u64) {
        self.counts.draw_calls += 1;
        self.counts.draw_vertex_references = self
            .counts
            .draw_vertex_references
            .saturating_add(elements * instances);
    }

    pub fn dispatch(&mut self) {
        self.counts.compute_dispatches += 1;
    }

    pub fn mark_incomplete(&mut self) {
        self.counts.complete = false;
    }
}

impl Drop for PassCommands {
    fn drop(&mut self) {
        let log = &self.viewport.0;
        let mut totals = log.totals.get();
        merge_counts(&mut totals, self.counts);
        log.totals.set(totals);
        if let Some((details, index)) = log.details.as_ref().zip(self.group)
            && let Some(pass) = details.borrow_mut().groups.entries.get_mut(index)
        {
            merge_counts(&mut pass.commands, self.counts);
        }
    }
}

fn empty_counts() -> ViewportCommandStats {
    ViewportCommandStats {
        complete: true,
        ..Default::default()
    }
}

fn merge_counts(totals: &mut ViewportCommandStats, pass: ViewportCommandStats) {
    totals.complete &= pass.complete;
    totals.render_passes += pass.render_passes;
    totals.compute_passes += pass.compute_passes;
    totals.compute_dispatches += pass.compute_dispatches;
    totals.draw_calls += pass.draw_calls;
    totals.draw_vertex_references = totals
        .draw_vertex_references
        .saturating_add(pass.draw_vertex_references);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_aggregate_by_kind_and_label_and_preserve_known_work_in_raw_passes() {
        let commands = ViewportCommands::new(true);
        commands
            .begin_pass(ViewportPassKind::Render, Some("shared"))
            .draw(4, 3);
        commands
            .begin_pass(ViewportPassKind::Compute, Some("shared"))
            .dispatch();
        {
            let mut pass = commands.begin_pass(ViewportPassKind::Render, Some("shared"));
            pass.draw(3, 1);
            pass.mark_incomplete();
        }
        let (groups, truncated, _) = commands.take_details();
        assert!(!truncated);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].count(), 2);
        assert_eq!(groups[0].commands.draw_calls, 2);
        assert_eq!(groups[0].commands.draw_vertex_references, 15);
        assert!(!groups[0].commands.complete);
        assert_eq!(groups[1].kind, ViewportPassKind::Compute);
        assert_eq!(groups[1].count(), 1);
        assert_eq!(groups[1].commands.compute_dispatches, 1);
        assert!(groups[1].commands.complete);
        assert!(!commands.totals().complete);
    }

    #[test]
    fn report_limits_groups_without_losing_aggregate_counts() {
        let commands = ViewportCommands::new(true);
        for index in 0..=MAX_PASS_GROUPS {
            commands
                .begin_pass(ViewportPassKind::Compute, Some(&index.to_string()))
                .dispatch();
        }
        commands
            .begin_pass(ViewportPassKind::Compute, Some("0"))
            .dispatch();
        let (groups, truncated, _) = commands.take_details();
        assert!(truncated);
        assert_eq!(groups.len(), MAX_PASS_GROUPS);
        assert_eq!(groups[0].count(), 2);
        assert_eq!(commands.totals().compute_passes, MAX_PASS_GROUPS as u64 + 2);
        assert_eq!(
            commands.totals().compute_dispatches,
            MAX_PASS_GROUPS as u64 + 2
        );
        assert!(commands.totals().complete);
    }

    #[test]
    fn revision_samples_can_collect_totals_without_collecting_details() {
        let commands = ViewportCommands::new(false);
        commands
            .begin_pass(ViewportPassKind::Render, None)
            .draw(3, 2);
        commands.mark_incomplete();
        let (groups, truncated, _) = commands.take_details();
        assert!(groups.is_empty());
        assert!(!truncated);
        assert_eq!(commands.totals().draw_vertex_references, 6);
        assert!(!commands.totals().complete);
    }
}
