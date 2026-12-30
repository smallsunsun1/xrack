//! Ticket adapter for standalone encoders. Stage, queue and shader timings
//! all enter the same Race. Only GPU clocks can advance a comparison.
use super::race::{Outcome, Race};
use std::collections::VecDeque;
use xrg_plans::graph::bloom::Path;

const MAX_KEYS: usize = 16;
const WARM: usize = 3;

pub(crate) trait Candidate: Copy + Eq {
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
pub(crate) struct Decision<C = Path> {
    pub path: C,
    pub ticket: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Report<K, C = Path> {
    pub key: K,
    pub previous: C,
    pub selected: C,
    pub medians_ns: [u64; 3],
    /// New measurements of the incumbent and challenger, if a switch was proposed.
    pub verification: Option<(C, [u64; 2])>,
}

#[derive(Clone, Copy, Default)]
enum Schedule {
    #[default]
    Standard,
    Responsive,
    Screened,
}

struct Entry<K, C> {
    key: K,
    published: C,
    warm: usize,
    pending: Option<(u64, C)>,
    race: Race,
    verify: Option<(C, [u64; 3])>,
}

impl<K: Copy, C: Candidate> Entry<K, C> {
    fn new(key: K, seed: C) -> Self {
        Self {
            key,
            published: seed,
            warm: 0,
            pending: None,
            race: Race::new(7, seed.index()),
            verify: None,
        }
    }
    fn next(&mut self, available: bool, serial: &mut u64) -> Decision<C> {
        let mut decision = Decision {
            path: self.published,
            ticket: None,
        };
        if !available || self.pending.is_some() {
            return decision;
        }
        if self.warm < WARM {
            decision.path = C::ALL[(self.published.index() + self.warm) % 3];
            self.warm += 1;
        } else if let Some(index) = self.race.prepared_next() {
            *serial = serial.wrapping_add(1);
            decision.path = C::ALL[index];
            self.pending = Some((*serial, decision.path));
            decision.ticket = Some(*serial);
        }
        decision
    }
    fn complete(&mut self, ns: Option<u64>, mode: Schedule) -> Option<Report<K, C>> {
        self.pending.take()?;
        let responsive = !matches!(mode, Schedule::Standard);
        let screen = matches!(mode, Schedule::Screened) && self.verify.is_none();
        let result = match ns {
            Some(ns) => self.race.accept_timestamp(ns, responsive, screen),
            None => self.race.invalid_sample(),
        };
        if result == Outcome::Backoff {
            self.verify = None;
            self.race.resume_all(Some(self.published.index()));
            return None;
        }
        if !self.race.settled() || !matches!(result, Outcome::Held | Outcome::Changed) {
            return None;
        }
        let winner = C::ALL[self.race.incumbent];
        let previous = self.published;
        let times = self.race.recorded();
        let (medians_ns, verification) = if let Some((nominee, initial)) = self.verify.take() {
            self.race.resume_all(None);
            (
                initial,
                Some((nominee, [times[previous.index()], times[nominee.index()]])),
            )
        } else if winner != previous {
            // Selection and confirmation never share samples. Keep the
            // published program until a fresh head-to-head trial completes.
            self.verify = Some((winner, times));
            self.race = Race::new(
                (1 << previous.index()) | (1 << winner.index()),
                previous.index(),
            );
            return None;
        } else {
            (times, None)
        };
        self.published = winner;
        Some(Report {
            key: self.key,
            previous,
            selected: winner,
            medians_ns,
            verification,
        })
    }
}

pub(crate) struct Selector<K, C = Path> {
    entries: VecDeque<Entry<K, C>>,
    serial: u64,
    mode: Schedule,
}
impl<K, C> Default for Selector<K, C> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            serial: 0,
            mode: Schedule::Standard,
        }
    }
}
impl<K: Copy + Eq, C: Candidate> Selector<K, C> {
    pub fn responsive() -> Self {
        Self {
            mode: Schedule::Responsive,
            ..Self::default()
        }
    }
    #[cfg(any(test, xrg_live))]
    pub fn screened() -> Self {
        Self {
            mode: Schedule::Screened,
            ..Self::default()
        }
    }
    pub fn choose(&mut self, key: K, seed: C, available: bool) -> Decision<C> {
        let mut e = self
            .entries
            .iter()
            .position(|e| e.key == key)
            .and_then(|i| self.entries.remove(i))
            .unwrap_or_else(|| Entry::new(key, seed));
        let d = e.next(available, &mut self.serial);
        self.entries.push_front(e);
        self.entries.truncate(MAX_KEYS);
        d
    }
    pub fn defer(&mut self, key: K, decision: Decision<C>) {
        let Some(e) = self.entries.front_mut().filter(|e| e.key == key) else {
            return;
        };
        if let Some(id) = decision.ticket {
            if e.pending == Some((id, decision.path)) {
                e.pending = None;
            }
        } else if e.pending.is_none()
            && e.race.valid == 0
            && e.verify.is_none()
            && !e.race.settled()
            && (1..=WARM).contains(&e.warm)
            && C::ALL[(e.published.index() + e.warm - 1) % 3] == decision.path
        {
            e.warm -= 1;
        }
    }
    pub fn complete(&mut self, ticket: u64, ns: Option<u64>) -> Option<Report<K, C>> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.pending.is_some_and(|(id, _)| id == ticket))?;
        let report = entry.complete(ns, self.mode)?;
        crate::rdg::event(|| {
            serde_json::json!({
                "type":"decision","family":"Standalone GPU timing",
                "outcome":if report.previous==report.selected{"held"}else{"changed"},
                "previous":report.previous.index(),"selected":report.selected.index(),
                "medians_ns":report.medians_ns,
                "verification":report.verification.map(|(choice,pair)|(choice.index(),pair))
            })
        });
        Some(report)
    }
    pub fn restore(&mut self, key: K, winner: C, baseline: u64) -> bool {
        if self.winner(key).is_some() {
            return false;
        }
        let mut entry = Entry::new(key, winner);
        if !entry.race.restore_hint(baseline) {
            return false;
        }
        entry.warm = WARM;
        self.entries.push_front(entry);
        self.entries.truncate(MAX_KEYS);
        true
    }
    pub fn stable(&self, key: K) -> Option<(C, u64)> {
        let e = self
            .entries
            .iter()
            .find(|e| e.key == key && e.verify.is_none() && e.race.settled())?;
        Some((e.published, e.race.baseline?.kernel))
    }
    pub fn winner(&self, key: K) -> Option<C> {
        self.entries
            .iter()
            .find(|e| e.key == key)
            .map(|e| e.published)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use Path::*;
    #[test]
    fn screened_selection_requires_two_losses_and_verifies_switches() {
        for (spike, challenger, expected) in [(true, 100, 24), (false, 100, 16), (false, 75, 28)] {
            let mut s = Selector::screened();
            let mut count = 0;
            let mut measured = 0;
            let report = loop {
                let next = s.choose(0, Raster, true);
                let Some(ticket) = next.ticket else { continue };
                count += 1;
                assert!(count <= 28);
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
        assert_eq!(selector.entries[0].race.invalid, 0);
        assert!(selector.entries[0].pending.is_some());
    }
    #[test]
    fn small_switches_require_unanimous_independent_samples() {
        for noise in [None, Some(4), Some(28)] {
            let mut s = Selector::<u32>::responsive();
            let mut report = None;
            for round in 0..WARM + 3 * super::super::race::TIMED_PER_COMPARISON as usize {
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
        for ns in [160, 50, 100, 60, 55, 55] {
            let mut pending = None;
            for _ in 0..=16 {
                pending = selector.choose(7, Raster, true).ticket;
                if pending.is_some() {
                    break;
                }
            }
            assert!(selector.stable(7).is_some());
            selector.complete(pending.unwrap(), Some(ns));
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
        for _ in 0..16 {
            let d = s.choose(1, Raster, true);
            assert_eq!(d.path, Tile);
            if let Some(t) = d.ticket {
                checks += 1;
                s.complete(t, Some(120));
                if s.stable(1).is_none() {
                    break;
                }
            }
        }
        assert_eq!(checks, 3);
        let r = run(&mut s, 1, [150, 60, 120]);
        assert_eq!(r.selected, Split);
        assert_eq!(run(&mut s, 2, [100, 99, 96]).selected, Raster);
        assert_eq!(s.winner(1), Some(Split));
    }
    #[test]
    fn recovered_incumbent_survives_a_temporary_spike() {
        let mut s = Selector::default();
        for i in 0..WARM + 3 * super::super::race::TIMED_PER_COMPARISON as usize {
            let d = s.choose(7, Raster, true);
            if let Some(t) = d.ticket {
                let values = if i < WARM + 2 * super::super::race::TIMED_PER_COMPARISON as usize {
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
        for invalid in [None, Some(0), Some(1_000_000_001), None] {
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
        for _ in 0..31 {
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
