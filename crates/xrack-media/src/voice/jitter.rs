//! Sequence scheduling for 10 ms voice packets. The caller retains PCM slots.
//! The fixed-size backing array can be owned by Rust, Kotlin or Swift. No
//! allocator, object handle, or sample copies are required across the ABI.

pub const MAX_JITTER_CAPACITY: usize = 512;
pub const JITTER_HEADER: usize = 4;

#[derive(Debug, PartialEq, Eq)]
pub enum Playout {
    Pending,
    Frame(usize),
    Silence(u64),
}

/// A zeroed backing slice has no cursor and no packets. After each offer the
/// caller replaces the PCM in the returned slot. A missing slot is silence.
pub struct JitterWindow<'a> {
    cursor: &'a mut u64,
    // 0 before first packet, 1 after resynchronization, 2 + consecutive gaps while playing.
    phase: &'a mut u64,
    concealed: &'a mut u64,
    dropped: &'a mut u64,
    slots: &'a mut [u64],
    prefill: usize,
    end: u64,
}

impl<'a> JitterWindow<'a> {
    pub fn new(words: &'a mut [u64], prefill: usize, end: u64) -> Option<Self> {
        let [cursor, phase, concealed, dropped, slots @ ..] = words else {
            return None;
        };
        if !(1..=slots.len()).contains(&prefill) || slots.len() > MAX_JITTER_CAPACITY {
            return None;
        }
        Some(Self {
            cursor,
            phase,
            concealed,
            dropped,
            slots,
            prefill,
            end,
        })
    }

    fn pending(&self) -> impl Iterator<Item = u64> + '_ {
        self.slots.iter().filter_map(|tag| tag.checked_sub(1))
    }

    /// A duplicate or late packet has no slot. Before playout begins, allow
    /// an earlier packet only when the entire pending range still fits.
    pub fn offer(&mut self, sequence: u64) -> Option<usize> {
        let capacity = self.slots.len() as u64;
        let cursor = if *self.phase == 0 {
            self.pending().min().unwrap_or(sequence)
        } else {
            *self.cursor
        };
        let index = (sequence % capacity) as usize;
        if sequence >= self.end
            || self.slots[index].checked_sub(1) == Some(sequence)
            || (sequence < cursor
                && (*self.phase != 0
                    || self
                        .pending()
                        .any(|v| v.saturating_sub(sequence) >= capacity)))
        {
            *self.dropped = self.dropped.saturating_add(1);
            return None;
        }
        if sequence.saturating_sub(cursor) >= capacity {
            *self.dropped = self.dropped.saturating_add(self.pending().count() as u64);
            self.slots.fill(0);
            *self.cursor = sequence;
            *self.phase = 1;
        }
        self.slots[index] = sequence + 1;
        Some(index)
    }

    pub fn next_frame(&mut self) -> Playout {
        if *self.phase < 2 {
            if self.pending().count() < self.prefill {
                return Playout::Pending;
            }
            if *self.phase == 0 {
                let Some(first) = self.pending().min() else {
                    return Playout::Pending;
                };
                *self.cursor = first;
            }
            *self.phase = 2;
        }
        let sequence = *self.cursor;
        if sequence >= self.end {
            return Playout::Pending;
        }
        *self.cursor += 1;
        let index = (sequence % self.slots.len() as u64) as usize;
        if self.slots[index] == sequence + 1 {
            self.slots[index] = 0;
            *self.phase = 2;
            return Playout::Frame(index);
        }
        *self.concealed = self.concealed.saturating_add(1);
        *self.phase = self.phase.saturating_add(1);
        if *self.phase >= self.prefill as u64 + 2 && self.pending().next().is_none() {
            *self.phase = 1;
        }
        Playout::Silence(sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorder_replay_and_refill() {
        let mut words = [0; JITTER_HEADER + 4];
        let mut q = JitterWindow::new(&mut words, 2, u64::MAX).unwrap();
        assert_eq!(q.offer(7), Some(3));
        assert_eq!(q.next_frame(), Playout::Pending);
        assert_eq!(q.offer(3), None);
        assert_eq!(q.offer(5), Some(1));
        assert_eq!(q.offer(5), None);
        assert_eq!(q.next_frame(), Playout::Frame(1));
        assert_eq!(q.next_frame(), Playout::Silence(6));
        assert_eq!(q.next_frame(), Playout::Frame(3));
        assert_eq!(q.offer(6), None);
        assert_eq!(q.next_frame(), Playout::Silence(8));
        assert_eq!(q.next_frame(), Playout::Silence(9));
        assert_eq!(q.next_frame(), Playout::Pending);
        assert_eq!(q.offer(10), Some(2));
        assert_eq!(q.offer(14), Some(2));
        assert_eq!(q.offer(13), None);
        assert_eq!(q.next_frame(), Playout::Pending);
        assert_eq!(q.offer(15), Some(3));
        assert_eq!(q.next_frame(), Playout::Frame(2));
        assert_eq!(words[2..4], [3, 5]);
    }

    #[test]
    fn limits_and_value_copy() {
        let mut words = [0; JITTER_HEADER + 2];
        assert!(JitterWindow::new(&mut words, 0, 1).is_none());
        assert!(JitterWindow::new(&mut words, 3, 1).is_none());
        for end in [u64::MAX, i64::MAX as u64] {
            words.fill(0);
            let mut q = JitterWindow::new(&mut words, 1, end).unwrap();
            assert_eq!(q.offer(end - 1), Some(0));
            let mut copy = words;
            for buffer in [&mut words, &mut copy] {
                let mut q = JitterWindow::new(buffer, 1, end).unwrap();
                assert_eq!(q.next_frame(), Playout::Frame(0));
                assert_eq!(q.next_frame(), Playout::Pending);
                assert_eq!(q.offer(end), None);
            }
        }
    }
}
