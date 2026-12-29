//! Measure equivalent offline kernels on the actual device. Key observations by
//! both shader identities, grid and extent. A failed candidate never gets the
//! fallback draw's time. A bounded cache keeps old resolutions from accumulating.
use super::*;
use crate::viewport_gpu_timing::profile::{Pair, Probe};
use std::sync::Arc;
struct Entry {
    draw: Arc<str>,
    tile: Arc<str>,
    size: [u32; 2],
    pair: Pair,
    prefer_tile: bool,
}
pub(super) struct Trials {
    entries: VecDeque<Entry>,
    pub(super) enabled: bool,
}
impl Default for Trials {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            enabled: crate::rdg::adaptive(),
        }
    }
}
impl Trials {
    pub fn select(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        size: [u32; 2],
        run: &CompiledRun,
    ) -> (bool, Option<Probe>) {
        let Some(tile) = run.alternate.as_deref() else {
            return (false, None);
        };
        let initial = prefer_compute(d, size, tile);
        if !self.enabled
            || !d.features().contains(wgpu::Features::TIMESTAMP_QUERY)
            || tile.shared > d.limits().max_compute_workgroup_storage_size
            // Avoid paying for expensive fragment replay when the hardware
            // model already selects tiling for a deep neighborhood. Explicit
            // profile mode still explores both implementations.
            || (initial && tile.replay>=16 && crate::RenderOptimizer::configured()!=crate::RenderOptimizer::Profile)
        {
            return (initial, None);
        }
        let pos = self
            .entries
            .iter()
            .position(|v| v.size == size && v.draw == run.wgsl && v.tile == tile.wgsl);
        let mut entry = pos
            .and_then(|i| self.entries.remove(i))
            .unwrap_or_else(|| Entry {
                draw: run.wgsl.clone(),
                tile: tile.wgsl.clone(),
                size,
                pair: Pair::default(),
                prefer_tile: initial,
            });
        let (choice, probe, median) = entry.pair.choose(d, q.get_timestamp_period(), [1, 1]);
        let dispatch = entry.prefer_tile ^ (choice == 1);
        if median.is_some() {
            crate::feature_profile::decision(
                "offline selection",
                if dispatch { "compute" } else { "raster" },
            );
        }
        self.entries.truncate(7);
        self.entries.push_front(entry);
        (dispatch, probe)
    }
}
