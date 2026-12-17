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

// A bidirectional policy also notices a cheaper workload, e.g. when most
// lanes start returning early. Keep the existing Bloom cadence by default.
#[derive(Clone, Copy)]
struct Cadence {
    check: u32,
    refresh: u32,
    track_content: bool,
    screen: bool,
}
const STANDARD: Cadence = Cadence {
    check: CHECK,
    refresh: REFRESH,
    track_content: false,
    screen: false,
};
const RESPONSIVE: Cadence = Cadence {
    check: 12,
    refresh: 240,
    track_content: true,
    screen: false,
};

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
    medians: [u64; 3],
    path: C,
    close: bool,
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
    drift: i8,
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
            drift: 0,
            baseline: 0,
        }
    }
    fn next(&mut self, available: bool, serial: &mut u64, cadence: Cadence) -> Decision<C> {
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
                self.drift = 0;
                self.errors = 0;
            } else if self.baseline == 0 || !self.cooldown.is_multiple_of(cadence.check) {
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

    fn complete(&mut self, path: C, ns: Option<u64>, cadence: Cadence) -> Option<Report<K, C>> {
        let Some(ns) = ns.filter(|&x| (1..=1_000_000_000).contains(&x)) else {
            self.drift = 0;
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
            // Require two changes in the same direction. An isolated stall
            // followed by a light frame is not evidence of a stable shift.
            let direction = if ns * 4 > self.baseline * 5 {
                1
            } else if cadence.track_content && ns * 4 < self.baseline * 3 {
                -1
            } else {
                0
            };
            if direction != 0 && direction == self.drift {
                self.cooldown = 0;
                self.cursor = WARM;
                self.drift = 0;
            } else {
                self.drift = direction;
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
            let confirmed = if c.close {
                wins == PAIRS && check[1] * 100 < check[0] * 98
            } else {
                wins > PAIRS / 2 && check[1] * 100 < check[0] * 95
            };
            if confirmed {
                self.winner = c.path;
            }
            self.baseline = check[usize::from(before != self.winner)];
            self.cooldown = cadence.refresh;
            let verification = Some((c.path, check));
            let medians_ns = c.medians;
            self.challenge = None;
            return Some(Report {
                key: self.key,
                previous: before,
                selected: self.winner,
                medians_ns,
                verification,
            });
        }
        self.samples[path.index()][(self.cursor - WARM) / 3] = ns;
        self.cursor += 1;
        let previous = self.winner;
        // Only the effect graph opts into a shorter screen. Two complete
        // rounds in opposite order must agree about a >=50% regression.
        // Never report missing observations as zero or switch on this
        // evidence alone. Switching still requires fresh verification.
        let screen = cadence.screen
            && self.cursor == WARM + 6
            && self
                .samples
                .iter()
                .any(|s| (0..2).all(|i| s[i] * 2 >= self.samples[previous.index()][i] * 3));
        if !screen && self.cursor < WARM + 3 * ROUNDS {
            return None;
        }
        let rounds = if screen { 2 } else { ROUNDS };
        let medians = if screen {
            self.samples.map(|a| median([a[0], a[1]]))
        } else {
            self.samples.map(median)
        };
        let mut best = previous;
        for p in C::ALL {
            if medians[p.index()] < medians[best.index()] {
                best = p;
            }
        }
        // Keep the incumbent when the gap is within the noise floor or
        // a challenger did not win the majority of matched rounds.
        let wins = (0..rounds)
            .filter(|&i| self.samples[best.index()][i] < self.samples[previous.index()][i])
            .count();
        let trial = medians[best.index()] * 100;
        let current = medians[previous.index()];
        // A small gain is only actionable when all six matched trials AND
        // all four independent verification pairs agree. Keep the original
        // threshold for the normal policy and less consistent observations.
        let close = trial >= current * 95
            && cadence.track_content
            && wins == ROUNDS
            && trial < current * 98;
        if close || (wins > rounds / 2 && trial < current * 95) {
            self.challenge = Some(Challenge {
                medians,
                path: best,
                close,
                cursor: 0,
                pairs: [[0; PAIRS]; 2],
            });
            return None;
        }
        self.baseline = medians[self.winner.index()];
        self.cooldown = cadence.refresh;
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
    cadence: Cadence,
}

impl<K, C> Default for Selector<K, C> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            serial: 0,
            cadence: STANDARD,
        }
    }
}

impl<K: Copy + Eq, C: Candidate> Selector<K, C> {
    /// Re-evaluate changing content without rebuilding the specialized shader.
    pub fn responsive() -> Self {
        Self {
            cadence: RESPONSIVE,
            ..Default::default()
        }
    }
    /// Screen expensive outliers before committing to a full calibration.
    pub fn screened() -> Self {
        Self {
            cadence: Cadence {
                screen: true,
                ..RESPONSIVE
            },
            ..Default::default()
        }
    }
    pub fn choose(&mut self, key: K, seed: C, available: bool) -> Decision<C> {
        let mut e = self
            .entries
            .iter()
            .position(|c| c.key == key)
            .and_then(|i| self.entries.remove(i))
            .unwrap_or_else(|| Entry::new(key, seed));
        let next = e.next(available, &mut self.serial, self.cadence);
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
        entry.complete(path, ns, self.cadence)
    }
    /// A persisted winner is a time-limited prior. Recheck it after two
    /// normal sampling intervals and never replace an active calibration.
    pub fn restore(&mut self, key: K, winner: C, baseline: u64) -> bool {
        if !(1..=1_000_000_000).contains(&baseline) || self.winner(key).is_some() {
            return false;
        }
        let mut entry = Entry::new(key, winner);
        entry.baseline = baseline;
        entry.cooldown = 2 * self.cadence.check;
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
    #[test]
    fn screened_selection_requires_two_losses_and_verifies_switches() {
        for (spike, challenger, expected) in [(true, 100, 18), (false, 100, 6), (false, 75, 14)] {
            let mut s = Selector::screened();
            let mut count = 0;
            let mut measured = 0;
            let report = loop {
                let next = s.choose(0, Raster, true);
                let Some(ticket) = next.ticket else { continue };
                count += 1;
                assert!(count <= 26);
                let ns = match next.path {
                    Tile => {
                        measured += 1;
                        if spike && measured > 1 { 120 } else { 220 }
                    }
                    Raster => 100,
                    Split => challenger,
                };
                if let Some(report) = s.complete(ticket, Some(ns)) {
                    break report;
                }
            };
            assert_eq!(count, expected);
            assert_eq!(report.verification.is_some(), challenger == 75);
            assert_eq!(
                report.selected,
                if challenger == 75 { Split } else { Raster }
            );
            assert_eq!(
                report.medians_ns[Tile.index()],
                if spike { 120 } else { 220 }
            );
        }
    }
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
    fn small_switches_require_unanimous_independent_samples() {
        for noise in [None, Some(4), Some(21)] {
            let mut s = Selector::<u32>::responsive();
            let mut report = None;
            for round in 0..WARM + 3 * ROUNDS + PAIRS * 2 {
                let decision = s.choose(0, Raster, true);
                if let Some(t) = decision.ticket {
                    let ns = if noise == Some(round) {
                        if decision.path == Raster { 900 } else { 1100 }
                    } else {
                        [1000, 970, 1200][decision.path.index()]
                    };
                    report = s.complete(t, Some(ns));
                    if report.is_some() {
                        break;
                    }
                }
            }
            assert_eq!(
                report.unwrap().selected,
                if noise.is_none() { Split } else { Raster }
            );
        }
    }
    #[test]
    fn responsive_revisits_faster_workloads_only_after_consistent_feedback() {
        let mut selector = Selector::responsive();
        assert_eq!(run(&mut selector, 7, [100, 150, 130]).selected, Raster);
        for ns in [160, 50, 100, 60, 55] {
            for _ in 1..RESPONSIVE.check {
                assert!(selector.choose(7, Raster, true).ticket.is_none());
            }
            assert!(selector.stable(7).is_some());
            let t = selector.choose(7, Raster, true).ticket.unwrap();
            selector.complete(t, Some(ns));
        }
        assert!(selector.stable(7).is_none());
        assert_eq!(run(&mut selector, 7, [60, 55, 35]).selected, Tile);
        assert_eq!(selector.stable(7), Some((Tile, 35)));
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
