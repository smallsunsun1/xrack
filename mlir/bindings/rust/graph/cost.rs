//! Bounded hardware priors. These rank legal schedules, never grant capabilities.
//! Use measured GPU intervals in the adaptive selector once they are available.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Memory {
    Tile,
    Unified,
    Discrete,
    Software,
    Unknown,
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
        if work.dispatches == 0 {
            return Route::Fragment;
        }
        let shallow = if work.partial {
            Route::Fragment
        } else {
            Route::Split
        };
        if self.memory == Memory::Software || work.peak > self.shared || self.lanes < 16 {
            return shallow;
        }
        if work.traffic == 0 {
            return Route::Compute;
        }
        if work.replay <= 4 {
            return Route::Fragment;
        }
        let mib = match self.memory {
            Memory::Tile => 64,
            Memory::Unified => 96,
            Memory::Discrete => 192,
            Memory::Unknown => 48,
            Memory::Software => 0,
        };
        // Reduce the starting budget on narrow machines and for groups that
        // waste lanes or consume almost an entire workgroup's storage quota.
        let mut limit = (mib as u64 * 1024 * 1024) * u64::from(self.lanes.clamp(64, 256)) / 256;
        if work.underfilled || u64::from(work.peak) * 4 > u64::from(self.shared) * 3 {
            limit /= 2;
        }
        if work.traffic > limit {
            shallow
        } else {
            Route::Compute
        }
    }
    pub fn bloom_scores(self, mut scores: [f64; 3], shared: u32) -> [f64; 3] {
        let (raster, tile) = match self.memory {
            Memory::Tile => (1., 1.),
            Memory::Unified => (1., 1.06),
            Memory::Discrete => (1.15, 0.9),
            Memory::Software => (0.7, 2.),
            Memory::Unknown => (1., 1.15),
        };
        scores[0] *= raster;
        scores[2] *= tile;
        if shared > self.shared {
            scores[2] = f64::INFINITY;
        } else if shared.saturating_mul(4) > self.shared.saturating_mul(3) {
            scores[2] *= 1.2;
        }
        scores
    }
    pub fn workgroup(self) -> [u32; 2] {
        if self.lanes < 128 || matches!(self.memory, Memory::Software | Memory::Unknown) {
            [8, 8]
        } else if self.wave >= 32 || self.memory == Memory::Discrete {
            [32, 4]
        } else {
            [16, 4]
        }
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
