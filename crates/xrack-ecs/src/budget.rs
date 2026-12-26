//! One non-blocking limit on CPU helpers across row and system executors.
//! The caller always runs, even when all permits are in use.
use std::{
    cell::RefCell,
    num::NonZeroUsize,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

struct State {
    limit: usize,
    busy: AtomicUsize,
    #[cfg(not(target_family = "wasm"))]
    history: std::sync::Mutex<Vec<(Workload, Feedback)>>,
}
// Keep timings local to a budget, call site and order of magnitude. A
// handful of cheap rows must not suppress parallelism for a path search.
#[cfg(not(target_family = "wasm"))]
type Workload = (&'static std::panic::Location<'static>, u32);

#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
struct Feedback {
    misses: u8,
    serial_left: u8,
}
#[cfg(not(target_family = "wasm"))]
impl Feedback {
    fn probe(&mut self) -> bool {
        if self.serial_left == 0 {
            return true;
        }
        self.serial_left -= 1;
        false
    }
    fn observe(&mut self, elapsed: u64, useful: u64, latest_start: u64) {
        // Sum of time *inside* job bodies, compared to wall clock including
        // scheduling and joining. A late worker can stall the entire frame.
        if useful < elapsed.saturating_add(elapsed / 5) || latest_start > elapsed / 2 {
            self.misses = (self.misses + 1).min(6);
            if self.misses >= 2 {
                self.serial_left = 1 << self.misses;
            }
        } else {
            self.misses = 0;
            self.serial_left = 0;
        }
    }
}

#[derive(Clone)]
pub struct ComputeBudget(Arc<State>);
thread_local! { static LOCAL:RefCell<Option<ComputeBudget>> = const {RefCell::new(None)}; }

impl Default for ComputeBudget {
    fn default() -> Self {
        static DEFAULT: OnceLock<ComputeBudget> = OnceLock::new();
        DEFAULT
            .get_or_init(|| {
                Self::new(NonZeroUsize::new(crate::executor::width()).unwrap_or(NonZeroUsize::MIN))
            })
            .clone()
    }
}

impl ComputeBudget {
    /// Requested participants include the caller. Clone the same budget
    /// for independent worlds that must share a limit.
    pub fn new(participants: NonZeroUsize) -> Self {
        let width = if cfg!(target_family = "wasm") {
            1
        } else {
            crate::executor::width()
        };
        Self(Arc::new(State {
            limit: participants.get().min(width) - 1,
            busy: AtomicUsize::new(0),
            #[cfg(not(target_family = "wasm"))]
            history: Default::default(),
        }))
    }
    /// Inherit the budget of an enclosing schedule or parallel world wave.
    pub fn current() -> Self {
        LOCAL.with(|slot| slot.borrow().clone()).unwrap_or_default()
    }
    pub fn participants(&self) -> usize {
        self.0.limit + 1
    }
    pub fn busy_helpers(&self) -> usize {
        self.0.busy.load(Ordering::Relaxed)
    }
    /// Run disjoint, borrowed jobs on the shared row pool. The caller takes
    /// one chunk and the same helper budget follows each nested ECS schedule.
    pub fn for_each_scoped<T: Send>(&self, jobs: &mut [T], run: impl Fn(&mut T) + Sync) {
        self.dispatch(jobs, run, None)
    }

    /// Like for_each_scoped, but periodically probe whether the worker pool
    /// overlaps useful work. Use for independent CPU jobs, never barriers.
    #[track_caller]
    pub fn for_each_adaptive<T: Send>(&self, jobs: &mut [T], run: impl Fn(&mut T) + Sync) {
        self.dispatch(jobs, run, Some(std::panic::Location::caller()))
    }

    #[cfg(not(target_family = "wasm"))]
    fn feedback<R>(&self, key: Workload, apply: impl FnOnce(&mut Feedback) -> R) -> R {
        let mut entries = self.0.history.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, record)) = entries.iter_mut().find(|(k, _)| *k == key) {
            return apply(record);
        }
        let mut record = Feedback::default();
        let value = apply(&mut record);
        if entries.len() == 64 {
            entries.remove(0);
        }
        entries.push((key, record));
        value
    }

    fn dispatch<T: Send>(
        &self,
        jobs: &mut [T],
        run: impl Fn(&mut T) + Sync,
        site: Option<&'static std::panic::Location<'static>>,
    ) {
        #[cfg(target_family = "wasm")]
        let _ = site;
        self.run(|| {
            #[cfg(not(target_family = "wasm"))]
            if jobs.len() > 1
                && self.participants() > 1
                && let Some(pool) = crate::batch::pool()
            {
                let key = site.map(|s| (s, jobs.len().ilog2()));
                if key.is_some_and(|k| !self.feedback(k, Feedback::probe)) {
                    jobs.iter_mut().for_each(run);
                    return;
                }
                let permit = claim((jobs.len() - 1).min(pool.current_num_threads()));
                if permit.helpers > 0 {
                    let start = key.map(|_| std::time::Instant::now());
                    let useful = AtomicUsize::new(0);
                    let latest = AtomicUsize::new(0);
                    let chunk = |slice: &mut [T]| {
                        let begin = start.map(|_| std::time::Instant::now());
                        slice.iter_mut().for_each(&run);
                        if let (Some(t), Some(b)) = (start, begin) {
                            useful.fetch_add(b.elapsed().as_nanos() as usize, Ordering::Relaxed);
                            latest.fetch_max(
                                b.duration_since(t).as_nanos() as usize,
                                Ordering::Relaxed,
                            );
                        }
                    };
                    pool.in_place_scope(|scope| {
                        let mut tail = jobs;
                        let f = &chunk;
                        for lanes in (2..=permit.helpers + 1).rev() {
                            let (slice, rest) = tail.split_at_mut(tail.len().div_ceil(lanes));
                            tail = rest;
                            scope.spawn(move |_| self.run(|| f(slice)));
                        }
                        f(tail);
                    });
                    if let (Some(k), Some(t)) = (key, start) {
                        let elapsed = t.elapsed().as_nanos() as u64;
                        self.feedback(k, |r| {
                            r.observe(
                                elapsed,
                                useful.into_inner() as u64,
                                latest.into_inner() as u64,
                            )
                        });
                    }
                    return;
                }
            }
            jobs.iter_mut().for_each(run);
        });
    }
    pub fn run<R>(&self, work: impl FnOnce() -> R) -> R {
        struct Reset(Option<ComputeBudget>);
        impl Drop for Reset {
            fn drop(&mut self) {
                LOCAL.with(|l| l.replace(self.0.take()));
            }
        }
        let _reset = Reset(LOCAL.with(|l| l.replace(Some(self.clone()))));
        work()
    }
}

pub(crate) struct Permit {
    pub budget: ComputeBudget,
    pub helpers: usize,
}
impl Drop for Permit {
    fn drop(&mut self) {
        if self.helpers > 0 {
            self.budget
                .0
                .busy
                .fetch_sub(self.helpers, Ordering::Relaxed);
        }
    }
}
pub(crate) fn claim(wanted: usize) -> Permit {
    let budget = ComputeBudget::current();
    let mut used = budget.busy_helpers();
    let helpers = loop {
        let n = wanted.min(budget.0.limit - used);
        if n == 0 {
            break 0;
        }
        match budget.0.busy.compare_exchange_weak(
            used,
            used + n,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => break n,
            Err(current) => used = current,
        }
    };
    Permit { budget, helpers }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(not(target_family = "wasm"))]
    fn adaptive_backoff_retries_and_recovers_after_pressure() {
        let mut state = Feedback::default();
        state.observe(100, 95, 5);
        assert!(state.probe());
        state.observe(100, 170, 65);
        for _ in 0..4 {
            assert!(!state.probe());
        }
        assert!(state.probe());
        state.observe(100, 250, 10);
        assert_eq!(state.misses, 0);
        assert!(state.probe());
        for _ in 0..20 {
            state.observe(100, 90, 20);
        }
        assert_eq!(state.serial_left, 64);
    }

    #[test]
    fn adaptive_batches_preserve_indices_and_release_the_budget() {
        let budget = ComputeBudget::new(NonZeroUsize::new(4).unwrap());
        let mut jobs = [0; 65];
        for _ in 0..80 {
            budget.for_each_adaptive(&mut jobs, |n| *n += 1);
            assert_eq!(budget.busy_helpers(), 0);
        }
        assert_eq!(jobs, [80; 65]);
    }
    #[test]
    fn pools_share_a_limit_and_release_on_unwind() {
        let budget = ComputeBudget::new(NonZeroUsize::new(3).unwrap());
        let limit = budget.participants() - 1;
        let caught = std::panic::catch_unwind(|| {
            budget.run(|| {
                let _lease = claim(20);
                assert_eq!(budget.busy_helpers(), limit);
                let other = budget.clone();
                std::thread::spawn(move || other.run(|| assert_eq!(claim(3).helpers, 0)))
                    .join()
                    .unwrap();
                let owner = std::thread::current().id();
                let result =
                    crate::run_batch(vec![None; 10], |id| *id = Some(std::thread::current().id()));
                assert!(result.iter().all(|id| *id == Some(owner)));
                panic!("release");
            })
        });
        assert!(caught.is_err());
        assert_eq!(budget.busy_helpers(), 0);
    }
}
