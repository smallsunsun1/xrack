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
        self.run(|| {
            #[cfg(not(target_family = "wasm"))]
            if jobs.len() > 1
                && self.participants() > 1
                && let Some(pool) = crate::batch::pool()
            {
                let permit = claim((jobs.len() - 1).min(pool.current_num_threads()));
                if permit.helpers > 0 {
                    pool.in_place_scope(|scope| {
                        let mut tail = jobs;
                        let f = &run;
                        for lanes in (2..=permit.helpers + 1).rev() {
                            let (chunk, rest) = tail.split_at_mut(tail.len().div_ceil(lanes));
                            tail = rest;
                            scope.spawn(move |_| self.run(|| chunk.iter_mut().for_each(f)));
                        }
                        tail.iter_mut().for_each(f);
                    });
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
