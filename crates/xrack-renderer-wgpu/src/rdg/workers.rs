//! A bounded shared recording pool. Work can finish out of order, but
//! encoders and setup results always return in the original order.
use rayon_core::{ThreadPool, ThreadPoolBuilder};
use std::ops::Range;
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};

const MAX: usize = 8;
pub(super) fn pool() -> Option<&'static ThreadPool> {
    static POOL: OnceLock<Option<ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism()
            .ok()?
            .get()
            .saturating_sub(1)
            .min(MAX);
        (n != 0)
            .then(|| {
                ThreadPoolBuilder::new()
                    .num_threads(n)
                    .thread_name(|i| format!("xrack-rdg-{i}"))
                    .build()
                    .ok()
            })
            .flatten()
    })
    .as_ref()
}

/// The origin is local to one preparation or recording call. Each slot
/// has exactly one writer. There is no worker-side lock or thread-name
/// allocation. The normal non-capture path allocates no slots.
pub(crate) struct Timeline {
    start: std::time::Instant,
    binding: Option<(String, Vec<Vec<usize>>)>,
    spans: Vec<OnceLock<(std::thread::ThreadId, u64, u64)>>,
}
pub(crate) struct Span<'a> {
    timeline: &'a Timeline,
    index: usize,
    begin: u64,
}
impl Drop for Span<'_> {
    fn drop(&mut self) {
        let end = self.timeline.elapsed();
        let _ = self.timeline.spans[self.index].set((std::thread::current().id(), self.begin, end));
    }
}
impl Timeline {
    pub(crate) fn new(start: std::time::Instant, count: usize) -> Option<Self> {
        super::capturing().then(|| Self {
            start,
            binding: None,
            spans: (0..count).map(|_| OnceLock::new()).collect(),
        })
    }
    pub(crate) fn bind(
        mut self,
        plan: &super::Plan,
        indices: impl Fn(usize) -> Vec<usize>,
    ) -> Self {
        self.binding = Some((
            plan.trace_key(),
            (0..self.spans.len()).map(indices).collect(),
        ));
        self
    }
    fn elapsed(&self) -> u64 {
        self.start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64
    }
    pub(crate) fn begin(&self, index: usize) -> Span<'_> {
        Span {
            timeline: self,
            index,
            begin: self.elapsed(),
        }
    }
    pub(crate) fn report(
        self,
        kind: &str,
        mode: &str,
        range: impl Fn(usize) -> [usize; 2],
        labels: &[&str],
    ) {
        let elapsed = self.elapsed();
        let offset = super::inspect::frame::offset(self.start);
        super::event(|| {
            let mut threads = Vec::new();
            let mut ranges = Vec::new();
            let mut spans = Vec::new();
            for (i, slot) in self.spans.into_iter().enumerate() {
                let Some((id, start, end)) = slot.into_inner() else {
                    continue;
                };
                let worker = threads.iter().position(|&t| t == id).unwrap_or_else(|| {
                    threads.push(id);
                    threads.len() - 1
                });
                ranges.push(range(i));
                let mut span = serde_json::json!({"worker":worker,"thread_id":format!("{id:?}"),"start_ns":start,"end_ns":end,"name":labels.get(i)});
                if let Some((_, tasks)) = &self.binding {
                    span["tasks"] = serde_json::json!(tasks[i]);
                }
                spans.push(span);
            }
            serde_json::json!({"type":kind,"mode":mode,"offset_ns":offset,"plan_key":self.binding.as_ref().map(|v|&v.0),"threads":threads.len(),
                "elapsed_ns":elapsed,"ranges":ranges,"spans":spans})
        });
    }
}

pub(super) struct Costs {
    passes: Vec<AtomicU64>,
    serial_ns: AtomicU64,
    policy: std::sync::Mutex<Policy>,
}

#[derive(Default)]
struct Policy {
    turn: usize,
    times: [[u64; 4]; 2],
    parallel: bool,
    width: usize,
    generation: u64,
}
impl Policy {
    // The first parallel call initializes thread-local encoder state and
    // wakes the pool. The serial cost is already known at this point.
    // Compare four warm ABBA/BAAB pairs, then hold for 120 calls.
    fn parallel(&self) -> bool {
        match self.turn {
            0 => true,
            1..=8 => [false, true, true, false, true, false, false, true][self.turn - 1],
            _ => self.parallel,
        }
    }
    fn finish(&mut self, ns: u64) {
        if (1..=8).contains(&self.turn) {
            let i = usize::from(self.parallel());
            self.times[i][(self.turn - 1) / 2] = ns;
            if self.turn == 8 {
                let [a, b] = self.times;
                let median = |mut v: [u64; 4]| {
                    v.sort_unstable();
                    (v[1] + v[2]) / 2
                };
                let wins = a.iter().zip(b).filter(|(x, y)| **x > *y).count() as u32;
                self.parallel = super::policy::prefer_parallel(median(a), median(b), wins);
            }
        }
        self.turn += 1;
        if self.turn >= 129 {
            self.turn = 0;
            self.width = 0;
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

pub(super) struct Recording {
    pub ranges: Vec<Range<usize>>,
    trial: Option<(u64, usize)>,
}

impl Costs {
    pub fn new(len: usize) -> Self {
        Self {
            passes: (0..len).map(|_| AtomicU64::new(0)).collect(),
            policy: Default::default(),
            serial_ns: AtomicU64::new(0),
        }
    }
    pub fn observe(&self, i: usize, ns: u64) {
        let ns = ns.clamp(1, 1_000_000_000);
        let cost = &self.passes[i];
        let old = cost.load(Ordering::Relaxed);
        cost.store(
            if old == 0 { ns } else { (3 * old + ns) / 4 },
            Ordering::Relaxed,
        );
    }

    pub fn ranges(&self, workers: usize) -> Vec<Range<usize>> {
        self.schedule(workers).ranges
    }

    pub fn schedule(&self, workers: usize) -> Recording {
        if self.passes.is_empty() {
            return Recording {
                ranges: vec![],
                trial: None,
            };
        }
        let weights: Vec<_> = self
            .passes
            .iter()
            .map(|c| c.load(Ordering::Relaxed))
            .collect();
        let n = if workers == 0 {
            if weights.contains(&0) {
                1
            } else {
                // Encoder finalization can dominate the lightweight per-pass
                // API calls. Use the measured full cost to choose width.
                super::policy::recording_width(
                    weights.iter().sum(),
                    self.serial_ns.load(Ordering::Relaxed),
                ) as usize
            }
        } else {
            workers
        };
        let mut width = n.clamp(1, MAX).min(weights.len());
        if width > 1 {
            width = width.min(pool().map_or(1, |p| 1 + p.current_num_threads()));
        }
        let mut trial = None;
        if workers == 0
            && width > 1
            && let Ok(mut policy) = self.policy.lock()
        {
            trial = Some((policy.generation, policy.turn));
            if policy.width == 0 {
                policy.width = width;
            }
            width = if policy.parallel() { policy.width } else { 1 };
        }
        let ranges = if width == 1 {
            std::iter::once(0..weights.len()).collect()
        } else {
            partition(&weights, width)
        };
        Recording { ranges, trial }
    }
    pub fn finish(&self, r: &Recording, ns: u64) {
        if r.ranges.len() == 1 {
            let old = self.serial_ns.load(Ordering::Relaxed);
            let ns = ns.clamp(1, 1_000_000_000);
            self.serial_ns.store(
                if old == 0 { ns } else { (3 * old + ns) / 4 },
                Ordering::Relaxed,
            );
        }
        if let Some(key) = r.trial
            && let Ok(mut p) = self.policy.lock()
            && key == (p.generation, p.turn)
        {
            p.finish(ns.clamp(1, 1_000_000_000));
        }
    }
}

#[test]
fn rdg_recording_policy_admits_only_repeatable_wins() {
    for (time, accepted) in [(80_000, true), (98_000, false), (160_000, false)] {
        let mut p = Policy::default();
        assert!(p.parallel());
        p.finish(5_000_000);
        assert_eq!(p.times, [[0; 4]; 2]);
        for i in 0..8 {
            p.finish(if p.parallel() {
                if i == 1 { 1_000_000 } else { time }
            } else {
                100_000
            });
        }
        assert_eq!(p.parallel(), accepted);
        for _ in 0..120 {
            p.finish(1);
        }
        assert_eq!((p.generation, p.turn), (1, 0));
    }
}

// Find the smallest achievable maximum cost for contiguous ranges. An item
// with no timing yet receives the mean to avoid starving unobserved tasks.
fn partition(weights: &[u64], limit: usize) -> Vec<Range<usize>> {
    if weights.is_empty() {
        return vec![];
    }
    let count = weights.iter().filter(|&&w| w != 0).count();
    let mean = (weights.iter().sum::<u64>() / count.max(1) as u64).max(1);
    let weights: Vec<_> = weights
        .iter()
        .map(|&v| if v == 0 { mean } else { v })
        .collect();
    let mut low = weights.iter().copied().max().unwrap_or(1);
    let mut high = weights.iter().sum::<u64>();
    let limit = limit.max(1);
    while low < high {
        let cap = low + (high - low) / 2;
        let (mut groups, mut sum) = (1, 0);
        for &w in &weights {
            if sum + w > cap {
                groups += 1;
                sum = 0;
            }
            sum += w;
        }
        if groups > limit {
            low = cap + 1;
        } else {
            high = cap;
        }
    }
    let (mut start, mut sum) = (0, 0);
    let mut ranges = Vec::new();
    for (i, &w) in weights.iter().enumerate() {
        if sum + w > low {
            ranges.push(start..i);
            start = i;
            sum = 0;
        }
        sum += w;
    }
    ranges.push(start..weights.len());
    ranges
}

/// Prepare independent data, PSOs or bindings. Borrowed inputs stay alive
/// until all jobs finish. No GPU submission or scene mutation in callbacks.
pub fn prepare_parallel<T: Send>(
    len: usize,
    prepare: impl Fn(usize) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    let pool = if len > 1 { pool() } else { None };
    let mut output: Vec<_> = (0..len).map(|_| None).collect();
    let run = |i| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prepare(i)))
            .map_err(|_| "render graph worker panicked".to_owned())
            .and_then(|out| out)
    };
    if let Some(pool) = pool {
        pool.in_place_scope(|scope| {
            let f = &run;
            // The calling thread records one chunk. The pool may already be
            // busy with a PSO prewarm or a different window.
            if let Some((first, rest)) = output.split_first_mut() {
                for (i, slot) in rest.iter_mut().enumerate() {
                    scope.spawn(move |_| *slot = Some(f(i + 1)));
                }
                *first = Some(f(0));
            }
        });
    } else {
        for (i, slot) in output.iter_mut().enumerate() {
            *slot = Some(run(i));
        }
    }
    output
        .into_iter()
        .map(|r| r.ok_or("missing setup result")?)
        .collect()
}

#[test]
fn rdg_worker_ranges_respect_cost_and_order() {
    assert_eq!(partition(&[9, 1, 1, 1, 1, 1], 2), [0..1, 1..6]);
    assert_eq!(partition(&[0, 0, 0, 0], 2), [0..2, 2..4]);
    let c = Costs::new(4);
    assert_eq!(c.ranges(0).len(), 1);
    for i in 0..4 {
        c.observe(i, 200);
    }
    assert_eq!(c.ranges(0).len(), 1);
    let inputs = [9, 4, 11, 6];
    for _ in 0..4 {
        let result = prepare_parallel(4, |i| Ok(inputs[i] * 2)).unwrap();
        assert_eq!(result, [18, 8, 22, 12]);
    }
    assert_eq!(
        prepare_parallel(4, |i| if i == 2 { Err("missing".into()) } else { Ok(i) }).unwrap_err(),
        "missing"
    );
}
