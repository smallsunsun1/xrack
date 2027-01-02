//! Bounded admission hints, independent of cache keys and geometry validation.
use super::{IDLE_FLUSHES, MAX_BYTES, MAX_ROOTS};

#[derive(Default, Debug)]
pub(super) struct Admission {
    high: bool,
    // A tiny history of oversized candidates only. Never keep a mesh alive.
    probes: Vec<(u64, u64)>,
}

impl Admission {
    pub fn observe(&mut self, roots: usize, bytes: usize) {
        if bytes >= MAX_BYTES * 7 / 8 || roots >= MAX_ROOTS * 7 / 8 {
            self.high = true;
        } else if bytes <= MAX_BYTES / 2 && roots <= MAX_ROOTS / 2 {
            self.high = false;
        }
    }

    pub fn lifetime(&self) -> u64 {
        if self.high { 8 } else { IDLE_FLUSHES }
    }

    /// Keep admitting reuse of existing slots. Skip capturing very short new
    /// batches during pressure, where an extra draw can cost more than a copy.
    pub fn defer_stream(&self, vertices: usize) -> bool {
        self.high && vertices < 32
    }

    /// A single cold allocation must not empty a busy cache. On a second
    /// distinct frame the candidate may displace older residents. This
    /// cannot alter draw order or skip validation of a patch predecessor.
    pub fn defer_mesh(&mut self, key: u64, bytes: usize, frame: u64) -> bool {
        let threshold = if self.high {
            MAX_BYTES / 8
        } else {
            MAX_BYTES / 2
        };
        if bytes <= threshold {
            return false;
        }
        self.probes
            .retain(|&(_, seen)| frame.wrapping_sub(seen) <= 8);
        if let Some(slot) = self
            .probes
            .iter()
            .position(|&(candidate, _)| candidate == key)
        {
            if self.probes[slot].1 != frame {
                self.probes.swap_remove(slot);
                return false;
            }
            return true;
        }
        if self.probes.len() == 16 {
            self.probes.remove(0);
        }
        self.probes.push((key, frame));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pressure_requires_a_low_watermark_and_repeated_allocations_can_promote() {
        let mut hint = Admission::default();
        let large = MAX_BYTES / 4;
        assert!(!hint.defer_mesh(7, large, 0));
        hint.observe(1, MAX_BYTES);
        assert!(hint.defer_stream(12));
        assert!(!hint.defer_stream(32));
        assert!(hint.defer_mesh(7, large, 1));
        assert!(hint.defer_mesh(7, large, 1));
        assert!(!hint.defer_mesh(7, large, 2));
        hint.observe(2, MAX_BYTES * 3 / 4);
        assert_eq!(hint.lifetime(), 8);
        hint.observe(2, MAX_BYTES / 3);
        assert_eq!(hint.lifetime(), IDLE_FLUSHES);
        assert!(!hint.defer_stream(12));
        hint.observe(MAX_ROOTS, 0);
        for key in 0..64 {
            assert!(hint.defer_mesh(key, large, 5));
        }
        assert_eq!(hint.probes.len(), 16);
        assert!(hint.defer_mesh(63, large, 14));
    }
}
