//! Bounded hardware priors. These rank legal schedules, never grant capabilities.
//! Use measured GPU intervals in the adaptive selector once they are available.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u32)]
pub enum Memory {
    Tile = 0,
    Unified = 1,
    Discrete = 2,
    Software = 3,
    Unknown = 4,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Device {
    pub memory: Memory,
    pub shared: u32,
    pub lanes: u32,
    /// A guaranteed subgroup width, or zero for a variable/unknown width.
    pub wave: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Split,
    Fragment,
    Compute,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Work {
    pub traffic: u64,
    pub peak: u32,
    pub replay: usize,
    pub partial: bool,
    pub dispatches: u32,
    pub underfilled: bool,
}
impl Work {
    pub fn add(&mut self, device: Device, size: [u32; 2], group: [u32; 2], shared: u32) {
        let [x, y] = group;
        if x == 0 || y == 0 {
            self.underfilled = true;
            return;
        }
        let groups = u64::from(size[0].div_ceil(x)) * u64::from(size[1].div_ceil(y));
        self.traffic = self
            .traffic
            .saturating_add(groups.saturating_mul(u64::from(shared)));
        self.peak = self.peak.max(shared);
        self.dispatches += 1;
        let lanes = x.saturating_mul(y);
        self.underfilled |= device.wave != 0 && !lanes.is_multiple_of(device.wave);
    }
}
impl Device {
    pub fn initial(self, work: Work) -> Route {
        match crate::policy::initial_route(
            self.memory as u32,
            self.shared,
            self.lanes,
            work.traffic,
            work.peak,
            work.replay as u64,
            work.partial,
            work.dispatches,
            work.underfilled,
        ) {
            1 => Route::Fragment,
            2 => Route::Compute,
            _ => Route::Split,
        }
    }
    pub fn bloom_scores(self, mut scores: [f64; 3], shared: u32) -> [f64; 3] {
        let (raster, tile) = crate::policy::bloom_weights(self.memory as u32, shared, self.shared);
        scores[0] *= f64::from(raster) / 10_000.;
        scores[2] = if tile == 0 {
            f64::INFINITY
        } else {
            scores[2] * (f64::from(tile) / 10_000.)
        };
        scores
    }
    pub fn workgroup(self) -> [u32; 2] {
        let (x, y) = crate::policy::workgroup(self.memory as u32, self.lanes, self.wave);
        [x, y]
    }
    pub fn supports_overlap(self) -> bool {
        matches!(
            self.memory,
            Memory::Tile | Memory::Discrete | Memory::Unified
        )
    }
}

/// Per-renderer confidence for related but previously unseen graph keys.
/// Never transfer a winner between monitors/adapters via a global table.
#[derive(Default)]
pub struct Prior {
    cells: [[Option<(usize, u8)>; 3]; 3],
}
impl Prior {
    fn bucket(partial: bool, bytes: u64) -> (usize, usize) {
        let class = if bytes == 0 {
            0
        } else if partial {
            2
        } else {
            1
        };
        let size = usize::from(bytes >= 8 << 20) + usize::from(bytes >= 64 << 20);
        (class, size)
    }
    pub fn learn(&mut self, partial: bool, bytes: u64, selected: usize, times: [u64; 3]) {
        let (c, s) = Self::bucket(partial, bytes);
        if selected >= 3 || times.iter().any(|&t| !(1..=1_000_000_000).contains(&t)) {
            return;
        }
        let cell = &mut self.cells[c][s];
        // A noisy tie must not become a transferable decision.
        if times
            .iter()
            .enumerate()
            .any(|(i, &t)| i != selected && t * 95 < times[selected] * 100)
        {
            *cell = None;
            return;
        }
        let count = cell
            .filter(|(i, _)| *i == selected)
            .map_or(1, |(_, n)| n.saturating_add(1));
        *cell = Some((selected, count));
    }
    pub fn seed(&self, partial: bool, bytes: u64) -> Option<usize> {
        let (c, s) = Self::bucket(partial, bytes);
        self.cells[c][s]
            .filter(|(_, count)| *count >= 2)
            .map(|(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exported_policy_respects_limits_and_preserves_exact_ties() {
        use crate::policy::*;
        assert_eq!(queue_setup_width(1, 0), 1);
        assert_eq!(queue_setup_width(8, 8), 1);
        assert_eq!(queue_setup_width(32, 12), 2);
        assert_eq!(queue_setup_width(5000, 3), 3);
        assert_eq!(queue_setup_width(u64::MAX, u64::MAX), 8);
        for x in [15, 16, 17] {
            for y in [7, 8, 9] {
                assert_eq!(queue_covers_image(x, y, 16, 8, true), x >= 16 && y >= 8);
                assert_eq!(queue_covers_image(x, y, 16, 8, false), x == 16 && y == 8);
            }
        }
        for from in [(false, false), (false, true), (true, true)] {
            for to in [(false, false), (false, true), (true, true)] {
                for gap in [0, 1, 7] {
                    let change = from.1 != to.1;
                    assert_eq!(
                        queue_image_barrier(from.0, to.0, from.1, to.1, gap),
                        (change || from.0 || to.0, change && gap > 0)
                    );
                }
            }
        }
        assert_eq!(recording_width(1, 159_999), 1);
        assert_eq!(recording_width(160_000, 1), 2);
        assert_eq!(recording_width(0, u64::MAX), 8);
        assert!(prefer_parallel(100_000, 94_999, 3));
        assert!(!prefer_parallel(100_000, 95_000, 4));
        assert!(!prefer_parallel(100_000, 51_000, 2));
        assert_eq!(order_search(64, 256, true), (12, false, true));
        assert_eq!(order_search(65, 256, false), (0, true, false));
        assert_eq!(order_search(32, 257, true), (0, true, true));
        assert_eq!(order_search(1, 1, true), (0, false, false));
        assert!(beam_key(7, u64::MAX, u128::MAX) < beam_key(8, 0, 0));
        assert!(release_key(4, 9) > release_key(9, 4));
        assert!(release_key(7, 9) > release_key(2, 4));
        assert!(recording_key(0, 0, 2) > recording_key(0, 0, 1));
        assert!(recording_key(8, 2, 0) > recording_key(0, 0, 3));
        assert!(recording_key(1, 2, 0) > recording_key(2, 2, 9));
        assert_eq!(recording_key(1, 0, 0), recording_key(1, 0, 1));
        assert!(!prefer_queue_plan(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1024));
        assert!(prefer_queue_plan(2, 10, 256, 1, 2, 3, 12, 512, 2, 3, 512));
        assert!(!prefer_queue_plan(2, 10, 256, 1, 2, 3, 12, 512, 2, 3, 511));
        assert!(!prefer_queue_plan(2, 10, 256, 1, 2, 2, 10, 256, 2, 1, 512));
        assert!(prefer_queue_plan(2, 10, 256, 1, 2, 2, 9, 512, 2, 1, 512));
        assert!(!prefer_order(1, 2, 2, 3, 1, 2, 2, 3, 4));
        assert!(!prefer_order(5, 2, 2, 3, 1, 4, 1, 3, 3));
        assert!(prefer_order(1, 4, 2, 1, 9, 2, 2, 3, 3));
        assert!(prefer_order(1, 2, 2, 4, 1, 2, 2, 3, 2));
        assert!(prefer_order(1, 2, 4, 0, 1, 2, 2, 1, 2));
        assert!(!prefer_order(1, 2, 2, 0, 1, 3, 1, 0, 3));
        assert!(!prefer_order(1, 2, 2, 0, 2, 1, 1, 0, 3));
        assert!(prefer_specialization(60_000, 50_000, 0, 0, 5, 0, false));
        assert!(!prefer_specialization(60_000, 50_000, 0, 0, 4, 0, false));
        assert!(reject_regression(
            100_000, 104_000, 100_000, 105_000, 4, false
        ));
        assert!(!reject_regression(
            100_000, 104_000, 100_000, 105_000, 4, true
        ));
        assert!(reject_regression(
            100_000, 98_000, 100_000, 165_000, 2, true
        ));
        assert!(!reject_regression(
            100_000, 98_000, 100_000, 165_000, 1, false
        ));
        assert_eq!(frontier_budget(true, true, false), 32);
        assert_eq!(frontier_budget(false, true, true), 48);
        assert!(!prefer_fused(u32::MAX, 0, 1, u32::MAX, 0));
        assert!(prefer_fused(u32::MAX, u32::MAX, u32::MAX, 0, u32::MAX));
    }

    #[test]
    fn priors_need_consensus_and_never_cross_device_or_traffic_classes() {
        let mut a = Prior::default();
        a.learn(true, 99 << 20, 1, [125, 90, 200]);
        assert_eq!(a.seed(true, 80 << 20), None);
        a.learn(true, 89 << 20, 1, [115, 89, 210]);
        assert_eq!(a.seed(true, 80 << 20), Some(1));
        assert_eq!(Prior::default().seed(true, 80 << 20), None);
        assert_eq!(a.seed(false, 80 << 20), None);
        assert_eq!(a.seed(true, 8 << 20), None);
        a.learn(true, 99 << 20, 1, [99, 97, 250]);
        assert_eq!(a.seed(true, 80 << 20), None);
    }
    #[test]
    fn same_graph_device_constraints_change_the_seed() {
        let mut device = Device {
            memory: Memory::Tile,
            lanes: 256,
            shared: 16384,
            wave: 0,
        };
        let mut work = Work {
            replay: 32,
            partial: true,
            ..Default::default()
        };
        work.add(device, [1920, 1080], [16, 16], 11520);
        assert_eq!(work.traffic, 120 * 68 * 11520);
        assert_eq!(device.initial(work), Route::Fragment);
        device.memory = Memory::Discrete;
        assert_eq!(device.initial(work), Route::Compute);
        device.shared = 4096;
        assert_eq!(device.initial(work), Route::Fragment);
        assert!(device.bloom_scores([1., 2., 3.], 8192)[2].is_infinite());
        for memory in [Memory::Unknown, Memory::Software, Memory::Unified] {
            device.memory = memory;
            device.lanes = 64;
            assert_eq!(device.workgroup(), [8, 8]);
            assert_ne!(device.initial(work), Route::Compute);
        }
    }
}
