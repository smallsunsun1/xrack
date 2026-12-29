//! Per-renderer online calibration for native geometry. Only whole, successful
//! single-viewport GPU samples are eligible. No extra draw or CPU wait.
use super::super::SceneDrawStats;
use std::{collections::VecDeque, sync::mpsc};

const NORMAL: u32 = 1024;
const DENSE: u32 = 128;
const ROUNDS: usize = 6;
const REVISIT: u16 = 240;
const LIMIT: usize = 16;
const ORDERS: [[usize; 3]; ROUNDS] = [
    [0, 1, 2],
    [2, 1, 0],
    [1, 2, 0],
    [0, 2, 1],
    [2, 0, 1],
    [1, 0, 2],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub size: [u32; 2],
    pub scissor: [u32; 4],
    pub mode: u32,
    pub moving: bool,
    pub large: u32,
    pub medium: u32,
    pub complexity: u32,
    pub lights: u32,
}
struct Trial {
    key: Key,
    order: Vec<usize>,
    cursor: usize,
    paths: Vec<usize>,
    samples: [[u64; ROUNDS]; 3],
    incumbent: usize,
    cooldown: u16,
    failures: u8,
}
fn threshold(path: usize) -> u32 {
    [u32::MAX, NORMAL, DENSE][path]
}
impl Trial {
    fn new(key: Key) -> Self {
        let mut paths = vec![0];
        if key.large > 0 {
            paths.push(1);
        }
        if key.medium > 0 {
            paths.push(2);
        }
        let order = ORDERS
            .iter()
            .flatten()
            .copied()
            .filter(|i| paths.contains(i))
            .collect();
        Self {
            key,
            paths,
            order,
            cursor: 0,
            samples: [[0; ROUNDS]; 3],
            incumbent: usize::from(key.large != 0),
            cooldown: 0,
            failures: 0,
        }
    }
    fn next(&self) -> usize {
        if self.cursor < self.paths.len() {
            self.paths[self.cursor]
        } else {
            self.order[self.cursor - self.paths.len()]
        }
    }
    fn record(&mut self, choice: usize, ns: Option<u64>, stats: &mut SceneDrawStats) {
        if choice != self.next() {
            return;
        }
        let Some(time) = ns.filter(|v| (1..=1_000_000_000).contains(v)) else {
            self.failures += 1;
            if self.failures >= 4 {
                self.cooldown = REVISIT;
                self.cursor = 0;
                self.failures = 0;
            }
            return;
        };
        self.failures = 0;
        if self.cursor >= self.paths.len() {
            let round = (self.cursor - self.paths.len()) / self.paths.len();
            self.samples[choice][round] = time;
            stats.triangle_profile_samples += 1;
        }
        self.cursor += 1;
        if self.cursor != self.paths.len() + self.order.len() {
            return;
        }
        let mut medians = [0; 3];
        for &i in &self.paths {
            let mut row = self.samples[i];
            row.sort_unstable();
            medians[i] = (row[2] + row[3]) / 2;
        }
        let old = self.incumbent;
        let mut best = old;
        for &i in &self.paths {
            let wins = (0..ROUNDS)
                .filter(|&j| self.samples[i][j] < self.samples[old][j])
                .count();
            // Do not chase a tiny improvement or a single slow frame.
            if wins >= 5 && medians[i] * 100 <= medians[old] * 96 && medians[i] < medians[best] {
                best = i;
            }
        }
        self.incumbent = best;
        self.cooldown = REVISIT;
        self.cursor = 0;
        stats.triangle_profile_decisions += 1;
        stats.triangle_profile_ns = medians;
        stats.triangle_profile_min_blocks = threshold(best);
        if std::env::var_os("XRACK_TRIANGLE_TRACE").is_some() {
            eprintln!(
                "triangle-profile key={:?} medians_ns={medians:?} prior={} selected={}",
                self.key,
                threshold(old),
                threshold(best)
            );
        }
    }
}
struct Ticket {
    key: Key,
    choice: usize,
    receipt: mpsc::Receiver<Option<u64>>,
    age: u8,
}

#[derive(Default)]
pub(crate) struct Calibration {
    trials: VecDeque<Trial>,
    last: Option<(Key, u64)>,
    prior: Option<(Key, u64)>,
    probe: Option<Ticket>,
    pending: Option<Ticket>,
    views: u32,
}
impl Calibration {
    fn poll(&mut self, stats: &mut SceneDrawStats) {
        let Some(mut job) = self.pending.take() else {
            return;
        };
        let ns = match job.receipt.try_recv() {
            Ok(ns) => ns,
            Err(mpsc::TryRecvError::Empty) if job.age < 120 => {
                job.age += 1;
                self.pending = Some(job);
                return;
            }
            _ => None,
        };
        if let Some(entry) = self.trials.iter_mut().find(|e| e.key == job.key) {
            entry.record(job.choice, ns, stats);
        }
    }
    pub(crate) fn begin(
        &mut self,
        stats: &mut SceneDrawStats,
    ) -> Option<mpsc::SyncSender<Option<u64>>> {
        self.poll(stats);
        self.views = 0;
        self.prior = self.last.take();
        self.probe = None;
        if self.pending.is_some() {
            return None;
        }
        let (key, _) = self.prior?;
        let entry = self.trials.iter_mut().find(|e| e.key == key)?;
        if entry.cooldown > 0 {
            return None;
        }
        let (tx, receipt) = mpsc::sync_channel(1);
        self.probe = Some(Ticket {
            key,
            choice: entry.next(),
            receipt,
            age: 0,
        });
        Some(tx)
    }
    pub(super) fn choose(
        &mut self,
        mut key: Key,
        projection: u64,
        stats: &mut SceneDrawStats,
    ) -> u32 {
        self.views += 1;
        if self.views > 1 {
            self.last = None;
            return NORMAL;
        }
        key.moving = self.prior.is_none_or(|(_, p)| p != projection);
        self.last = Some((key, projection));
        if key.large != 0 || key.medium != 0 {
            // Compare only thresholds that partition this batch differently.
            let hardware = ("hardware", u32::MAX);
            let normal = ("large batches", NORMAL);
            let dense = ("medium batches", DENSE);
            let mut family = crate::specialization::Family::new(
                "geometry",
                1,
                if key.large != 0 { normal } else { hardware },
                if key.large != 0 { hardware } else { dense },
            );
            if key.large != 0 && key.medium != 0 {
                family = family.with_third(dense);
            }
            if let Some(selected) = family.whole(key.size, key) {
                if let Some([a, b, c]) = selected.medians {
                    stats.triangle_profile_ns = if key.large != 0 { [b, a, c] } else { [a, 0, b] };
                    stats.triangle_profile_decisions += 1;
                    stats.triangle_profile_samples += selected.timed_samples();
                }
                stats.triangle_profile_min_blocks = selected.value;
                return selected.value;
            }
        }
        let mut entry = self
            .trials
            .iter()
            .position(|e| e.key == key)
            .and_then(|i| self.trials.remove(i))
            .unwrap_or_else(|| Trial::new(key));
        let path = if let Some(job) = self.probe.as_ref().filter(|t| t.key == key) {
            job.choice
        } else {
            entry.cooldown = entry.cooldown.saturating_sub(1);
            entry.incumbent
        };
        self.trials.push_front(entry);
        self.trials.truncate(LIMIT);
        let limit = threshold(path);
        stats.triangle_profile_min_blocks = limit;
        limit
    }
    pub(crate) fn end(&mut self, submitted: bool) {
        if !submitted || self.views != 1 {
            self.last = None;
        }
        if let Some(probe) = self.probe.take()
            && self.last.is_some_and(|(key, _)| key == probe.key)
        {
            self.pending = Some(probe);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key() -> Key {
        Key {
            size: [900, 600],
            scissor: [0, 0, 900, 600],
            mode: 1,
            moving: false,
            large: 1,
            medium: 1,
            complexity: 2048,
            lights: 16,
        }
    }
    #[test]
    fn rotates_distinct_work_and_rejects_spikes() {
        for (times, winner) in [
            ([80, 100, 125], 0),
            ([99, 100, 120], 1),
            ([140, 100, 85], 2),
        ] {
            let mut stats = SceneDrawStats::default();
            let mut t = Trial::new(key());
            for i in 0..21 {
                let path = t.next();
                t.record(
                    path,
                    Some(if i < 3 { 1000 } else { times[path] }),
                    &mut stats,
                );
            }
            assert_eq!(t.incumbent, winner);
            assert_eq!(stats.triangle_profile_ns, times);
            assert_eq!(stats.triangle_profile_samples, 18);
            assert_eq!(stats.triangle_profile_decisions, 1);
        }
        let mut t = Trial::new(Key { medium: 0, ..key() });
        let mut stats = SceneDrawStats::default();
        for i in 0..14 {
            let p = t.next();
            assert_ne!(p, 2);
            t.record(p, Some(if i == 3 { 10000 } else { 100 }), &mut stats);
        }
        assert_eq!(t.incumbent, 1);
        assert_eq!(stats.triangle_profile_samples, 12);
    }
    #[test]
    fn stale_failed_multiview_and_motion_changes_are_not_samples() {
        let mut t = Calibration::default();
        let mut stats = SceneDrawStats::default();
        for i in 0..12 {
            let tx = t.begin(&mut stats);
            t.choose(key(), i, &mut stats);
            if i % 3 == 0 {
                t.choose(key(), i, &mut stats);
            }
            if let Some(tx) = tx {
                tx.try_send(if i % 3 == 2 { None } else { Some(1) })
                    .unwrap();
            }
            t.end(i % 3 != 1);
        }
        t.begin(&mut stats);
        assert_eq!(stats.triangle_profile_samples, 0);
        assert_eq!(stats.triangle_profile_decisions, 0);
    }
}
