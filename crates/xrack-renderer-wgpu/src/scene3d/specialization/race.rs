//! A single incumbent competes with one equivalent program at a time.
//! Policy inputs are GPU timestamps. Submission latency is not GPU time.
const PAIRS: usize = 6;
pub(super) const TIMED_PER_COMPARISON: u64 = (2 * PAIRS) as u64;
const SAMPLES: usize = 2 + 2 * PAIRS;
const PROBE_INTERVAL: u16 = 16;
const HOLD: u16 = 240;
const MAX_RENEWALS: u8 = 2;
const CONFIRMATIONS: u8 = 8;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Sample {
    pub kernel: u64,
    pub frame: u64,
    pub shape: u64,
}
impl Sample {
    pub fn valid(self) -> bool {
        (1..=1_000_000_000).contains(&self.kernel)
            && self.frame <= 1_000_000_000
            && (self.frame == 0 && self.shape == 0 || self.frame >= self.kernel)
    }
    fn same_scene(self, b: Self) -> bool {
        self.shape == b.shape && (self.frame == 0) == (b.frame == 0)
    }
    fn drifted_from(self, old: Self) -> bool {
        if !self.same_scene(old) {
            return true;
        }
        if (old.kernel * 65..=old.kernel * 135).contains(&(self.kernel * 100)) {
            return false;
        }
        if old.frame == 0 || old.shape == 0 {
            return true;
        }
        // A different GPU clock or competing work can stretch the entire
        // frame. Require a material change in this kernel's share as well.
        // Compare ratios by cross multiplication, with room for ns squared.
        let current = u128::from(self.kernel) * u128::from(old.frame);
        let reference = u128::from(old.kernel) * u128::from(self.frame);
        current.abs_diff(reference) * 100 >= reference * 18
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Outcome {
    Sampling,
    Changed,
    Held,
    FrameVeto,
    Stable,
    Invalid,
    Drift,
    Backoff,
}
/// Input-specific concessions to the common paired comparison.
/// Timestamp-only trials have no frame veto and must verify switches on
/// fresh measurements. Whole-frame trials can eliminate a loser early.
#[derive(Clone, Copy, Default)]
struct Criteria {
    frame: bool,
    responsive: bool,
    screen: bool,
}
pub(super) struct Race {
    pub measured: Option<[u64; 3]>,
    medians: [u64; 3],
    eligible: u8,
    remaining: u8,
    challenger: usize,
    pub incumbent: usize,
    pub baseline: Option<Sample>,
    cursor: usize,
    samples: [[Sample; PAIRS]; 2],
    hold: u16,
    stale: u8,
    confirmed: u8,
    renewals: u8,
    failed: u8,
    pub changes: u32,
    pub vetoes: u32,
    pub retests: u32,
    pub valid: u32,
    pub invalid: u32,
    pub saved: u32,
}
impl Race {
    pub fn new(eligible: u8, seed: usize) -> Self {
        let mut race = Self {
            measured: None,
            medians: [0; 3],
            eligible,
            remaining: 0,
            challenger: seed,
            incumbent: seed,
            baseline: None,
            cursor: 0,
            samples: [[Sample::default(); PAIRS]; 2],
            hold: 0,
            stale: 0,
            confirmed: 0,
            renewals: 0,
            failed: 0,
            changes: 0,
            vetoes: 0,
            retests: 0,
            valid: 0,
            invalid: 0,
            saved: 0,
        };
        race.restart();
        race
    }
    #[cfg(xrg_bindings)]
    pub fn prepared_next(&mut self) -> Option<usize> {
        // The standalone encoder has already warmed each of its candidates.
        if self.cursor == 0 && !self.settled() {
            self.cursor = 2;
        }
        self.next()
    }

    #[cfg(xrg_bindings)]
    pub fn restore_hint(&mut self, nanos: u64) -> bool {
        let sample = Sample {
            kernel: nanos,
            ..Default::default()
        };
        if !sample.valid() {
            return false;
        }
        self.baseline = Some(sample);
        self.remaining = 0;
        self.hold = PROBE_INTERVAL * 2 - 1;
        true
    }

    #[cfg(xrg_bindings)]
    pub fn resume_all(&mut self, restore: Option<usize>) {
        self.eligible = 7;
        if let Some(seed) = restore {
            self.incumbent = seed;
            self.baseline = None;
        }
    }

    pub fn recorded(&self) -> [u64; 3] {
        self.medians
    }
    pub fn restore_profile(&mut self, choice: usize, sample: Sample, medians: [u64; 3]) -> bool {
        if choice >= 3
            || !sample.valid()
            || self.eligible & (1 << choice) == 0
            || medians[choice] != sample.kernel
            || medians
                .iter()
                .enumerate()
                .any(|(i, &ns)| ns > 1_000_000_000 || (ns != 0) != (self.eligible & (1 << i) != 0))
        {
            return false;
        }
        self.medians = medians;
        self.incumbent = choice;
        self.baseline = Some(sample);
        self.remaining = 0;
        // Publish a measured profile before the first periodic probe. Cold
        // pipeline creation must not look like drift on the very first draw.
        self.hold = HOLD - 1;
        self.stale = 0;
        self.failed = 0;
        self.confirmed = 0;
        self.renewals = 0;
        self.cursor = 0;
        true
    }
    fn restart(&mut self) {
        self.medians = [0; 3];
        self.remaining = self.eligible & !(1 << self.incumbent);
        self.stale = 0;
        self.confirmed = 0;
        self.renewals = 0;
        self.failed = 0;
        self.advance();
    }
    fn advance(&mut self) {
        self.cursor = 0;
        self.challenger = if self.remaining == 0 {
            self.incumbent
        } else {
            self.remaining.trailing_zeros() as usize
        };
        self.hold = if self.remaining == 0 { HOLD } else { 0 };
    }
    pub fn reject(&mut self, choice: usize) {
        self.eligible &= !(1 << choice);
        if self.eligible == 0 {
            self.remaining = 0;
            self.hold = HOLD;
            return;
        }
        if self.incumbent == choice {
            self.incumbent = self.eligible.trailing_zeros() as usize;
            self.baseline = None;
        }
        self.restart();
    }
    pub fn settled(&self) -> bool {
        self.remaining == 0
    }
    #[cfg(xrg_live)]
    pub fn runner_up(&self) -> Option<usize> {
        (0..3)
            .filter(|&i| {
                i != self.incumbent && self.eligible & (1 << i) != 0 && self.medians[i] > 0
            })
            .min_by_key(|&i| self.medians[i])
    }
    fn arm(&self) -> usize {
        if self.cursor < 2 {
            self.cursor
        } else {
            let i = self.cursor - 2;
            (i ^ (i / 2)) & 1
        }
    }
    /// A due probe, drift confirmation or expired hold always requires
    /// the full policy. The encoder may check this before preparing work.
    pub fn can_reuse(&self) -> bool {
        self.hold != 0
            && self.stale == 0
            && self.settled()
            && self.baseline.is_some()
            && !self.hold.is_multiple_of(PROBE_INTERVAL)
            && self.eligible.count_ones() >= 2
    }

    pub fn reuse(&mut self) -> bool {
        if !self.can_reuse() {
            return false;
        }
        self.hold -= 1;
        true
    }
    /// Called only when the preceding ticket is resolved. One draw per
    /// 16 checks monitors drift without timing every stable frame.
    pub fn next(&mut self) -> Option<usize> {
        if self.eligible.count_ones() < 2 {
            return None;
        }
        if self.settled() {
            // Retest stable programs less often. Renewal requires actual GPU
            // confirmations, never skipped draws or failed timing tickets.
            if self.hold == 0 && self.confirmed >= CONFIRMATIONS && self.renewals < MAX_RENEWALS {
                self.hold = HOLD;
                self.confirmed = 0;
                self.renewals += 1;
            }
            if self.hold == 0 {
                self.retests += 1;
                self.restart();
            } else {
                self.hold -= 1;
                // Once a sample departs from the profile, take the next
                // confirmation promptly instead of waiting another interval.
                return (self.baseline.is_some()
                    && (self.stale != 0 || self.hold % PROBE_INTERVAL == PROBE_INTERVAL - 1))
                    .then_some(self.incumbent);
            }
        }
        Some(if self.arm() == 0 {
            self.incumbent
        } else {
            self.challenger
        })
    }
    pub fn invalid_sample(&mut self) -> Outcome {
        // Keep completed pairs in the same workload. Never compare one
        // arm from before an interruption with the other arm after it.
        // The warm-up visits at indices zero and one are not timed pairs.
        if self.cursor > 2 {
            self.cursor -= self.cursor % 2;
        }
        self.confirmed = 0;
        self.invalid += 1;
        self.failed += 1;
        if self.failed >= 4 {
            self.remaining = 0;
            self.advance();
            self.hold = 64;
            self.failed = 0;
            return Outcome::Backoff;
        }
        Outcome::Invalid
    }
    pub fn accept(&mut self, sample: Sample) -> Outcome {
        self.observe(sample, Criteria::default())
    }
    pub fn accept_frame(&mut self, sample: Sample) -> Outcome {
        self.observe(
            sample,
            Criteria {
                frame: true,
                ..Default::default()
            },
        )
    }
    #[cfg(xrg_bindings)]
    pub fn accept_timestamp(&mut self, ns: u64, responsive: bool, screen: bool) -> Outcome {
        self.observe(
            Sample {
                kernel: ns,
                ..Default::default()
            },
            Criteria {
                responsive,
                screen,
                frame: false,
            },
        )
    }
    fn observe(&mut self, sample: Sample, rule: Criteria) -> Outcome {
        if !sample.valid() {
            return self.invalid_sample();
        }
        if self.settled() {
            self.valid += 1;
            self.failed = 0;
            if let Some(old) = self.baseline {
                if sample.drifted_from(old) {
                    self.stale += 1;
                    self.confirmed = 0;
                } else {
                    self.stale = 0;
                    self.confirmed = self.confirmed.saturating_add(1);
                }
                if self.stale >= 3 {
                    self.retests += 1;
                    self.restart();
                    return Outcome::Drift;
                }
            }
            return Outcome::Stable;
        }
        // Discard the first use of each pipeline, then collect interleaved
        // pairs. Reject a different viewport pass signature mid-experiment.
        if self.cursor > 2 && !self.samples[0][0].same_scene(sample) {
            return self.invalid_sample();
        }
        self.valid += 1;
        if self.cursor >= 2 {
            let arm = self.arm();
            self.samples[arm][(self.cursor - 2) / 2] = sample;
        }
        self.cursor += 1;
        let pairs = self.cursor.saturating_sub(2) / 2;
        if pairs > 0 && self.cursor.is_multiple_of(2) {
            // Only a matched pair counts as progress. Four failures
            // before the next complete pair still trigger backoff.
            self.failed = 0;
        }
        if self.cursor < SAMPLES {
            // Whole-frame challengers require five of six strict wins.
            // Once two pairs have been lost, even winning every remaining
            // pair cannot change the result. Always record at least three
            // pairs for the next drift baseline and finish a complete pair.
            let frame_lost = rule.frame
                && pairs >= 3
                && self.samples[0][..pairs]
                    .iter()
                    .zip(&self.samples[1][..pairs])
                    .filter(|(a, b)| b.frame >= a.frame)
                    .count()
                    >= 2;
            let outlier = rule.screen
                && pairs == 2
                && (0..pairs)
                    .all(|i| self.samples[1][i].kernel * 2 >= self.samples[0][i].kernel * 3);
            if !self.cursor.is_multiple_of(2) || (!frame_lost && !outlier) {
                return Outcome::Sampling;
            }
            self.saved += (SAMPLES - self.cursor) as u32;
        }
        let summary = |row: [Sample; PAIRS]| {
            let stats = |mut values: [u64; PAIRS]| {
                let window = &mut values[..pairs];
                window.sort_unstable();
                (
                    (window[(pairs - 1) / 2] + window[pairs / 2]) / 2,
                    window[pairs - 2],
                )
            };
            let (kernel, _) = stats(row.map(|v| v.kernel));
            let (frame, upper) = stats(row.map(|v| v.frame));
            (
                Sample {
                    kernel,
                    frame,
                    shape: row[0].shape,
                },
                upper,
            )
        };
        let [(prior, prior_upper), (other, trial_upper)] = self.samples.map(summary);
        self.medians[self.incumbent] = prior.kernel;
        self.medians[self.challenger] = other.kernel;
        let wins = self.samples[0]
            .iter()
            .zip(&self.samples[1])
            .take(pairs)
            .filter(|(a, b)| b.kernel < a.kernel)
            .count();
        let mut choice = Outcome::Held;
        let mut winner = prior;
        let frame_wins = self.samples[0]
            .iter()
            .zip(&self.samples[1])
            .take(pairs)
            .filter(|(a, b)| b.frame < a.frame)
            .count();
        if crate::rdg::prefer_specialization(
            prior.kernel,
            other.kernel,
            prior.frame,
            other.frame,
            wins as u32,
            frame_wins as u32,
            rule.responsive,
        ) {
            // One outlier is tolerated. A repeatable end-to-end regression
            // can overrule a local win even when the median stays flat.
            let slower = self.samples[0]
                .iter()
                .zip(&self.samples[1])
                .take(pairs)
                .filter(|(a, b)| b.frame > a.frame)
                .count();
            if crate::rdg::reject_regression(
                prior.frame,
                other.frame,
                prior_upper,
                trial_upper,
                slower as u32,
                false,
            ) {
                self.vetoes += 1;
                choice = Outcome::FrameVeto;
            } else {
                self.incumbent = self.challenger;
                winner = other;
                self.changes += 1;
                choice = Outcome::Changed;
            }
        }
        self.baseline = Some(winner);
        self.remaining &= !(1 << self.challenger);
        if self.remaining == 0 {
            self.measured = Some(self.medians);
        }
        self.advance();
        choice
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(kernel: u64, frame: u64) -> Sample {
        Sample {
            kernel,
            frame,
            shape: 77,
        }
    }
    #[test]
    fn specialization_short_circuit_matches_every_six_pair_outcome() {
        for wins in 0..64u32 {
            let mut fast = Race::new(3, 0);
            let mut reference = Race::new(3, 0);
            for t in 0..SAMPLES {
                let arm = reference.next().unwrap();
                let challenger_wins = (wins >> (t.saturating_sub(2) / 2)) & 1 != 0;
                let cost = if arm == 0 {
                    100000
                } else if challenger_wins {
                    80000
                } else {
                    120000
                };
                let value = sample(cost, cost);
                reference.accept(value);
                if !fast.settled() {
                    assert_eq!(fast.next(), Some(arm));
                    fast.accept_frame(value);
                }
            }
            assert_eq!(fast.incumbent, reference.incumbent);
            assert_eq!(fast.valid + fast.saved, SAMPLES as u32);
            if wins == 0 {
                assert_eq!(fast.saved, 6);
            }
            if wins.count_ones() >= 5 {
                assert_eq!(fast.saved, 0);
            }
        }
    }

    #[test]
    fn specialization_restores_the_measured_alternatives_only() {
        let mut r = Race::new(7, 0);
        let baseline = sample(21000, 85000);
        assert!(!r.restore_profile(3, baseline, [28000, 21000, 30000]));
        assert!(!r.restore_profile(1, baseline, [28000, 22000, 30000]));
        assert!(!r.restore_profile(1, baseline, [28000, 21000, 0]));
        assert!(!r.restore_profile(1, baseline, [28000, 21000, 1_000_000_001]));
        assert!(r.restore_profile(1, baseline, [28000, 21000, 30000]));
        assert_eq!(r.recorded(), [28000, 21000, 30000]);
        #[cfg(xrg_live)]
        assert_eq!(r.runner_up(), Some(0));
        assert!(!r.restore_profile(1, baseline, [0; 3]));
        assert_eq!(r.recorded(), [28000, 21000, 30000]);
    }
    #[test]
    fn specialization_reuse_preserves_every_probe_and_drift_confirmation() {
        let mut fast = Race::new(3, 0);
        let mut slow = Race::new(3, 0);
        let baseline = sample(100_000, 500_000);
        for r in [&mut fast, &mut slow] {
            assert!(r.restore_profile(0, baseline, [100000, 120000, 0]));
        }
        let mut skipped = 0;
        for _ in 1..HOLD {
            let request = if fast.reuse() {
                skipped += 1;
                None
            } else {
                fast.next()
            };
            assert_eq!(request, slow.next());
            if request.is_some() {
                fast.accept(baseline);
                slow.accept(baseline);
            }
        }
        assert_eq!(skipped, HOLD - HOLD / PROBE_INTERVAL);
        assert!(!fast.reuse());
        assert_eq!(fast.next(), slow.next());
        assert!(fast.restore_profile(0, baseline, [100000, 120000, 0]));
        for _ in 1..PROBE_INTERVAL {
            assert_eq!(fast.next(), None);
        }
        assert_eq!(fast.next(), Some(0));
        fast.accept(sample(250_000, 500_000));
        assert!(!fast.reuse());
        assert_eq!(fast.next(), Some(0));
    }
    #[test]
    fn renewals_need_observations_and_still_expire() {
        let base = sample(100000, 500000);
        let mut r = Race::new(3, 0);
        assert!(r.restore_profile(0, base, [100000, 120000, 0]));
        for _ in 1..3 * HOLD {
            if r.next().is_some() {
                assert_eq!(r.accept(base), Outcome::Stable);
            }
        }
        assert_eq!(r.renewals, 2);
        assert_eq!(r.retests, 0);
        r.next();
        assert_eq!(r.retests, 1);
        assert!(r.restore_profile(0, base, [100000, 120000, 0]));
        for _ in 1..HOLD {
            let _ = r.next();
        }
        r.next();
        assert_eq!(r.retests, 2);
        assert!(r.restore_profile(0, base, [100000, 120000, 0]));
        for _ in 1..=HOLD {
            if r.next().is_some() {
                r.accept(base);
            }
        }
        assert_eq!(r.renewals, 1);
        for _ in 0..2 {
            assert_eq!(r.accept(sample(250000, 500000)), Outcome::Stable);
        }
        assert_eq!(r.accept(sample(250000, 500000)), Outcome::Drift);
        assert_eq!(r.retests, 3);
    }
    fn round(r: &mut Race, times: [Sample; 3]) -> Outcome {
        let mut last = Outcome::Invalid;
        for _ in 0..SAMPLES {
            let index = r.next().unwrap();
            last = r.accept(times[index]);
        }
        last
    }
    #[test]
    fn specialization_repeated_slow_frames_veto_a_faster_kernel() {
        for (spikes, expected) in [(1, Outcome::Changed), (2, Outcome::FrameVeto)] {
            let mut race = Race::new(3, 0);
            let mut result = Outcome::Sampling;
            for tick in 0..SAMPLES {
                let choice = race.next().unwrap();
                let frame = if choice == 1 && tick >= 2 && (tick - 2) / 2 < spikes {
                    1_350_000
                } else {
                    1_000_000
                };
                result = race.accept(sample(if choice == 0 { 50_000 } else { 35_000 }, frame));
            }
            assert_eq!(result, expected);
            assert_eq!(race.incumbent, usize::from(spikes == 1));
            assert_eq!(race.vetoes, u32::from(spikes == 2));
            assert_eq!(race.baseline.unwrap().frame, 1_000_000);
        }
    }

    #[test]
    fn render_feature_feedback_frame_regression_vetoes_local_win() {
        let mut r = Race::new(7, 0);
        let times = [
            sample(18000, 90000),
            sample(12000, 106000),
            sample(13000, 80000),
        ];
        assert_eq!(round(&mut r, times), Outcome::FrameVeto);
        assert_eq!(r.incumbent, 0);
        assert_eq!(round(&mut r, times), Outcome::Changed);
        assert!(r.settled());
        assert_eq!((r.incumbent, r.vetoes, r.changes), (2, 1, 1));
    }
    #[test]
    fn render_feature_feedback_preference_recovers_after_drift() {
        let mut r = Race::new(7, 0);
        assert!(r.restore_profile(2, sample(20000, 100000), [30000, 28000, 20000]));
        for _ in 1..PROBE_INTERVAL {
            assert_eq!(r.next(), None);
        }
        for i in 0..3 {
            if let Some(k) = r.next() {
                assert_eq!(k, 2);
                let decision = r.accept(sample(35000, 115000));
                if i == 2 {
                    assert_eq!(decision, Outcome::Drift);
                }
            }
        }
        assert_eq!(r.retests, 1);
        let costs = [
            sample(14000, 90000),
            sample(23000, 100000),
            sample(35000, 115000),
        ];
        round(&mut r, costs);
        round(&mut r, costs);
        assert_eq!(r.incumbent, 0);
        assert_eq!(r.baseline, Some(costs[0]));
    }
    #[test]
    fn specialization_frame_gain_can_pay_for_a_bounded_local_cost() {
        for (kernel, frame, expected) in [
            (21_000, 89_000, 1),
            (25_000, 89_000, 0),
            (21_000, 96_000, 0),
        ] {
            let mut r = Race::new(3, 0);
            round(
                &mut r,
                [
                    sample(20_000, 100_000),
                    sample(kernel, frame),
                    Sample::default(),
                ],
            );
            assert_eq!(r.incumbent, expected);
        }
    }
    #[test]
    fn render_feature_feedback_frame_improvement_can_break_a_kernel_tie() {
        let mut r = Race::new(3, 0);
        assert_eq!(
            round(
                &mut r,
                [
                    sample(20000, 99000),
                    sample(20000, 87000),
                    Sample::default()
                ]
            ),
            Outcome::Changed
        );
        assert_eq!(r.incumbent, 1);
        // A single scheduling spike is insufficient to reopen the decision.
        assert_eq!(r.next(), Some(1));
        r.accept(sample(36000, 116000));
        assert_eq!(r.next(), Some(1));
        r.accept(sample(20000, 87000));
        assert_eq!(r.next(), None);
        assert_eq!(r.retests, 0);
    }
    #[test]
    fn render_feature_feedback_ignores_common_clock_changes() {
        let base = sample(360_000, 540_000);
        assert!(!sample(980_000, 1_350_000).drifted_from(base));
        assert!(!sample(120_000, 180_000).drifted_from(base));
        assert!(sample(980_000, 1_050_000).drifted_from(base));
        assert!(sample(140_000, 500_000).drifted_from(base));
        assert!(Sample { shape: 13, ..base }.drifted_from(base));
        assert!(!sample(900_000_000, 1_000_000_000).drifted_from(sample(450_000_000, 500_000_000)));
    }
    #[test]
    fn specialization_interrupted_pairs_never_mix_scene_shapes() {
        let mut race = Race::new(3, 0);
        let times = [sample(40_000, 100_000), sample(22_000, 76_000)];
        for _ in 0..2 {
            let arm = race.next().unwrap();
            assert_eq!(race.accept(times[arm]), Outcome::Sampling);
        }
        for pair in 0..PAIRS {
            let cursor = race.cursor;
            let first = race.next().unwrap();
            // This expensive half-pair must not survive the interruption.
            assert_eq!(race.accept(sample(900_000, 950_000)), Outcome::Sampling);
            let second = race.next().unwrap();
            assert_ne!(first, second);
            let interruption = if pair % 2 == 0 {
                race.accept(Sample {
                    shape: 79,
                    ..times[second]
                })
            } else {
                race.invalid_sample()
            };
            assert_eq!(interruption, Outcome::Invalid);
            assert_eq!(race.cursor, cursor);
            assert_eq!(race.next(), Some(first));
            assert_eq!(race.accept(times[first]), Outcome::Sampling);
            assert_eq!(race.next(), Some(second));
            let result = race.accept(times[second]);
            if pair + 1 == PAIRS {
                assert_eq!(result, Outcome::Changed);
            } else {
                assert_eq!(result, Outcome::Sampling);
                assert!(!race.settled());
            }
        }
        assert_eq!(race.recorded(), [40_000, 22_000, 0]);
        assert_eq!(race.baseline, Some(times[1]));
        assert_eq!(race.invalid, PAIRS as u32);
    }

    #[test]
    fn specialization_continuous_layout_change_pauses_without_a_winner() {
        let mut race = Race::new(3, 0);
        for _ in 0..6 {
            assert_eq!(race.accept(sample(15_000, 98_000)), Outcome::Sampling);
        }
        let other = Sample {
            shape: 78,
            ..sample(8_000, 67_000)
        };
        for _ in 0..3 {
            assert_eq!(race.accept(other), Outcome::Invalid);
            assert_eq!(race.cursor, 6);
        }
        assert_eq!(race.accept(other), Outcome::Backoff);
        assert_eq!(race.incumbent, 0);
        assert!(race.baseline.is_none());
        assert!(race.next().is_none());
    }

    #[test]
    fn render_feature_feedback_stale_invalid_and_missing_samples() {
        let mut r = Race::new(3, 0);
        assert!(!r.restore_profile(2, sample(8000, 90000), [9000, 10000, 8000]));
        assert!(!r.restore_profile(1, sample(0, 0), [8000, 0, 0]));
        for _ in 0..3 {
            r.accept(sample(10000, 40000));
        }
        let mismatch = Sample {
            shape: 79,
            ..sample(7000, 30000)
        };
        assert_eq!(r.accept(mismatch), Outcome::Invalid);
        assert_eq!(r.cursor, 2);
        for _ in 0..2 {
            r.invalid_sample();
        }
        assert_eq!(r.invalid_sample(), Outcome::Backoff);
        assert!(r.baseline.is_none());
        assert!(r.next().is_none());
        r.reject(0);
        assert_eq!(r.incumbent, 1);
        assert!(r.next().is_none());
    }
}
