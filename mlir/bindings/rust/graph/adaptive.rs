//! Asynchronous, bounded selection across equivalent rendering strategies.
//! One real execution per invocation. The caller owns timestamp queries and
//! a device-local instance of this table. No wall-clock fallback.
use super::bloom::Path;
use std::collections::VecDeque;

const MAX_KEYS: usize = 16;
const ROUNDS: usize = 6;
const WARM: usize = 3;
const PAIRS: usize = 4;
const CHECK: u32 = 60;
const REFRESH: u32 = 600;
const ORDERS: [[usize; 3]; ROUNDS] = [
    [0, 1, 2],
    [2, 1, 0],
    [1, 2, 0],
    [0, 2, 1],
    [2, 0, 1],
    [1, 0, 2],
];

pub trait Candidate: Copy + Eq {
    const ALL: [Self; 3];
    fn index(self) -> usize;
}

impl Candidate for Path {
    const ALL: [Self; 3] = Path::ALL;
    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Copy, Clone)]
pub struct Decision<C = Path> {
    pub path: C,
    pub ticket: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Report<K, C = Path> {
    pub key: K,
    pub previous: C,
    pub selected: C,
    pub medians_ns: [u64; 3],
    /// New measurements of the incumbent and challenger, if a switch was proposed.
    pub verification: Option<(C, [u64; 2])>,
}

fn median<const N: usize>(mut values: [u64; N]) -> u64 {
    values.sort_unstable();
    (values[N / 2 - 1] + values[N / 2]) / 2
}

struct Challenge<C> {
    path: C,
    cursor: usize,
    pairs: [[u64; PAIRS]; 2],
}

struct Entry<K, C> {
    key: K,
    winner: C,
    samples: [[u64; ROUNDS]; 3],
    challenge: Option<Challenge<C>>,
    cursor: usize,
    pending: Option<(u64, C)>,
    cooldown: u32,
    errors: u8,
    slow: u8,
    baseline: u64,
}

impl<K: Copy, C: Candidate> Entry<K, C> {
    fn new(key: K, seed: C) -> Self {
        Self {
            key,
            winner: seed,
            samples: [[0; ROUNDS]; 3],
            challenge: None,
            cursor: 0,
            pending: None,
            cooldown: 0,
            errors: 0,
            slow: 0,
            baseline: 0,
        }
    }
    fn next(&mut self, available: bool, serial: &mut u64) -> Decision<C> {
        let steady = Decision {
            path: self.winner,
            ticket: None,
        };
        if !available || self.pending.is_some() {
            return steady;
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
            if self.cooldown == 0 {
                self.cursor = WARM;
                self.slow = 0;
                self.errors = 0;
            } else if self.baseline == 0 || !self.cooldown.is_multiple_of(CHECK) {
                return steady;
            }
        }
        let path = if self.cooldown > 0 {
            self.winner
        } else if let Some(c) = &self.challenge {
            // A/B, B/A: do not reuse the observations that picked the challenger.
            if (c.cursor / 2 + c.cursor) % 2 == 0 {
                self.winner
            } else {
                c.path
            }
        } else if self.cursor < WARM {
            let p = C::ALL[(self.winner.index() + self.cursor) % 3];
            self.cursor += 1;
            return Decision {
                path: p,
                ticket: None,
            };
        } else {
            let n = self.cursor - WARM;
            C::ALL[ORDERS[n / 3][n % 3]]
        };
        *serial = serial.wrapping_add(1);
        self.pending = Some((*serial, path));
        Decision {
            path,
            ticket: Some(*serial),
        }
    }

    fn complete(&mut self, path: C, ns: Option<u64>) -> Option<Report<K, C>> {
        let Some(ns) = ns.filter(|&x| (1..=1_000_000_000).contains(&x)) else {
            self.errors += 1;
            if self.errors >= 3 {
                self.cooldown = CHECK;
                self.baseline = 0;
                self.challenge = None;
            }
            return None;
        };
        self.errors = 0;
        if self.cooldown > 0 {
            // Two consecutive slow checks trigger a new comparison. A
            // periodic comparison also detects an improved alternative.
            self.slow = if ns * 4 > self.baseline * 5 {
                self.slow + 1
            } else {
                0
            };
            if self.slow >= 2 {
                self.cooldown = 0;
                self.cursor = WARM;
                self.slow = 0;
            }
            return None;
        }
        if let Some(c) = &mut self.challenge {
            c.pairs[usize::from(path == c.path)][c.cursor / 2] = ns;
            c.cursor += 1;
            if c.cursor < PAIRS * 2 {
                return None;
            }
            let before = self.winner;
            let check = c.pairs.map(median);
            let wins = (0..PAIRS)
                .filter(|&i| c.pairs[1][i] < c.pairs[0][i])
                .count();
            if wins > PAIRS / 2 && check[1] * 100 < check[0] * 95 {
                self.winner = c.path;
            }
            self.baseline = check[usize::from(before != self.winner)];
            self.cooldown = REFRESH;
            let verification = Some((c.path, check));
            self.challenge = None;
            return Some(Report {
                key: self.key,
                previous: before,
                selected: self.winner,
                medians_ns: self.samples.map(median),
                verification,
            });
        }
        self.samples[path.index()][(self.cursor - WARM) / 3] = ns;
        self.cursor += 1;
        if self.cursor < WARM + 3 * ROUNDS {
            return None;
        }
        let medians = self.samples.map(median);
        let previous = self.winner;
        let mut best = previous;
        for p in C::ALL {
            if medians[p.index()] < medians[best.index()] {
                best = p;
            }
        }
        // Keep the incumbent when the gap is within the noise floor or
        // a challenger did not win the majority of matched rounds.
        let wins = (0..ROUNDS)
            .filter(|&i| self.samples[best.index()][i] < self.samples[previous.index()][i])
            .count();
        if wins > ROUNDS / 2 && medians[best.index()] * 100 < medians[previous.index()] * 95 {
            self.challenge = Some(Challenge {
                path: best,
                cursor: 0,
                pairs: [[0; PAIRS]; 2],
            });
            return None;
        }
        self.baseline = medians[self.winner.index()];
        self.cooldown = REFRESH;
        Some(Report {
            key: self.key,
            previous,
            selected: self.winner,
            medians_ns: medians,
            verification: None,
        })
    }
}

pub struct Selector<K, C = Path> {
    entries: VecDeque<Entry<K, C>>,
    serial: u64,
}

impl<K, C> Default for Selector<K, C> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            serial: 0,
        }
    }
}

impl<K: Copy + Eq, C: Candidate> Selector<K, C> {
    pub fn choose(&mut self, key: K, seed: C, available: bool) -> Decision<C> {
        let mut e = self
            .entries
            .iter()
            .position(|c| c.key == key)
            .and_then(|i| self.entries.remove(i))
            .unwrap_or_else(|| Entry::new(key, seed));
        let next = e.next(available, &mut self.serial);
        self.entries.push_front(e);
        self.entries.truncate(MAX_KEYS);
        next
    }
    /// The selected pipeline was still compiling. The caller must invoke
    /// this immediately after choose with the same key and decision.
    /// Don't charge a missing timestamp or consume this warm-up.
    pub fn defer(&mut self, key: K, decision: Decision<C>) {
        let Some(e) = self.entries.front_mut().filter(|e| e.key == key) else {
            return;
        };
        if let Some(id) = decision.ticket {
            if e.pending == Some((id, decision.path)) {
                e.pending = None;
            }
        } else if e.pending.is_none()
            && e.cooldown == 0
            && e.baseline == 0
            && (1..=WARM).contains(&e.cursor)
            && C::ALL[(e.winner.index() + e.cursor - 1) % 3] == decision.path
        {
            e.cursor -= 1;
        }
    }
    pub fn complete(&mut self, ticket: u64, ns: Option<u64>) -> Option<Report<K, C>> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.pending.is_some_and(|(id, _)| id == ticket))?;
        let (_, path) = entry.pending.take()?;
        entry.complete(path, ns)
    }
    /// A persisted winner is a time-limited prior. Recheck it after two
    /// normal sampling intervals and never replace an active calibration.
    pub fn restore(&mut self, key: K, winner: C, baseline: u64) -> bool {
        if !(1..=1_000_000_000).contains(&baseline) || self.winner(key).is_some() {
            return false;
        }
        let mut entry = Entry::new(key, winner);
        entry.baseline = baseline;
        entry.cooldown = 2 * CHECK;
        self.entries.push_front(entry);
        self.entries.truncate(MAX_KEYS);
        true
    }
    pub fn stable(&self, key: K) -> Option<(C, u64)> {
        self.entries
            .iter()
            .find(|e| e.key == key && e.cooldown > 0 && e.baseline > 0)
            .map(|e| (e.winner, e.baseline))
    }
    pub fn winner(&self, key: K) -> Option<C> {
        self.entries.iter().find(|e| e.key == key).map(|e| e.winner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Path::*;
    fn run(s: &mut Selector<u32>, key: u32, times: [u64; 3]) -> Report<u32> {
        let mut first = true;
        for _ in 0..100 {
            let d = s.choose(key, Raster, true);
            if let Some(ticket) = d.ticket {
                let ns = if d.path == Tile && first {
                    first = false;
                    999999
                } else {
                    times[d.path as usize]
                };
                if let Some(report) = s.complete(ticket, Some(ns)) {
                    return report;
                }
            }
        }
        panic!("calibration did not finish")
    }
    #[test]
    fn compilation_does_not_spend_the_warmup_or_measurement_budget() {
        let mut selector = Selector::<u32>::default();
        for expected in [Path::Raster, Path::Split, Path::Tile, Path::Raster] {
            for _ in 0..12 {
                let decision = selector.choose(1, Path::Raster, true);
                assert_eq!(decision.path, expected);
                selector.defer(1, decision);
                if let Some(ticket) = decision.ticket {
                    assert!(selector.complete(ticket, Some(5)).is_none());
                }
            }
            let step = selector.choose(1, Path::Raster, true);
            assert_eq!(step.path, expected);
        }
        assert_eq!(selector.entries[0].errors, 0);
        assert!(selector.entries[0].pending.is_some());
    }
    #[test]
    fn noisy_measurements_override_a_wrong_seed_and_follow_drift() {
        let mut s = Selector::default();
        let r = run(&mut s, 1, [150, 100, 60]);
        assert_eq!(r.selected, Tile);
        assert_eq!(r.medians_ns, [150, 100, 60]);
        let mut checks = 0;
        for _ in 0..120 {
            let d = s.choose(1, Raster, true);
            assert_eq!(d.path, Tile);
            if let Some(t) = d.ticket {
                checks += 1;
                s.complete(t, Some(120));
            }
        }
        assert_eq!(checks, 2);
        let r = run(&mut s, 1, [150, 60, 120]);
        assert_eq!(r.selected, Split);
        assert_eq!(run(&mut s, 2, [100, 99, 96]).selected, Raster);
        assert_eq!(s.winner(1), Some(Split));
    }
    #[test]
    fn recovered_incumbent_survives_a_temporary_spike() {
        let mut s = Selector::default();
        for i in 0..WARM + 3 * ROUNDS + 2 * PAIRS {
            let d = s.choose(7, Raster, true);
            if let Some(t) = d.ticket {
                let values = if i < WARM + 3 * ROUNDS {
                    [200, 120, 180]
                } else {
                    [98, 106, 180]
                };
                if let Some(report) = s.complete(t, Some(values[d.path as usize])) {
                    assert_eq!(report.verification, Some((Split, [98, 106])));
                    assert_eq!(report.selected, Raster);
                    return;
                }
            }
        }
        panic!("no decision after verification")
    }

    #[test]
    fn missing_queries_stale_tickets_and_cache_pressure_are_safe() {
        let mut s = Selector::default();
        for _ in 0..6 {
            assert_eq!(s.choose(0, Split, false).path, Split);
        }
        for _ in 0..3 {
            s.choose(0, Split, true);
        }
        let old = s.choose(0, Split, true).ticket.unwrap();
        assert_eq!(s.choose(0, Split, true).ticket, None);
        for k in 1..=MAX_KEYS {
            s.choose(k, Tile, true);
        }
        assert_eq!(s.winner(0), None);
        assert!(s.complete(old, Some(1)).is_none());
        for _ in 0..3 {
            s.choose(0, Split, true);
        }
        for invalid in [None, Some(0), Some(1_000_000_001)] {
            let d = s.choose(0, Split, true);
            s.complete(d.ticket.unwrap(), invalid);
        }
        assert_eq!(s.choose(0, Split, true).ticket, None);
        assert_eq!(s.winner(0), Some(Split));
    }

    #[test]
    fn restored_profiles_are_bounded_and_revalidated() {
        let mut s = Selector::default();
        assert!(!s.restore(1, Tile, 0));
        assert!(s.restore(1, Tile, 500));
        assert!(!s.restore(1, Split, 50));
        for _ in 0..119 {
            let d = s.choose(1, Raster, true);
            assert_eq!(d.path, Tile);
            if let Some(t) = d.ticket {
                s.complete(t, Some(500));
            }
        }
        assert!(s.choose(1, Raster, true).ticket.is_some());
        assert!(s.stable(1).is_none());
    }
}
