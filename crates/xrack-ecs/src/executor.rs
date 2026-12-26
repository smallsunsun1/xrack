//! Persistent Tokio workers for synchronous CPU batches. The coordinator
//! participates in every batch and can claim work that has not started yet.
use std::{
    any::Any,
    num::NonZeroUsize,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::runtime::{Builder, Handle, Runtime};

type Failure = Box<dyn Any + Send>;

pub(crate) fn runtime(explicit: Option<&Handle>) -> Option<Handle> {
    if cfg!(target_family = "wasm") {
        return None;
    }
    if let Some(h) = explicit {
        return Some(h.clone());
    }
    if let Ok(h) = Handle::try_current() {
        return Some(h);
    }
    // A headless caller needs only the blocking pool. This runtime has no
    // driver thread or reactor and is shared by all standalone schedules.
    static SHARED: OnceLock<Option<Runtime>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            Builder::new_current_thread()
                .max_blocking_threads(width())
                .thread_keep_alive(Duration::from_secs(120))
                .thread_name("xrack-ecs")
                .build()
                .ok()
        })
        .as_ref()
        .map(|r| r.handle().clone())
}

pub(crate) fn width() -> usize {
    static WIDTH: OnceLock<usize> = OnceLock::new();
    *WIDTH.get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from))
}

struct Chunk<T> {
    work: Vec<T>,
    done: bool,
    failure: Option<Failure>,
}
impl<T> Chunk<T> {
    fn run(&mut self, f: fn(&mut T)) {
        if self.done {
            return;
        }
        self.done = true;
        let run_error = catch_unwind(AssertUnwindSafe(|| {
            for item in &mut self.work {
                f(item);
            }
        }))
        .err();
        self.failure = self.failure.take().or(run_error);
    }
}

/// The caller owns a slot until the job has completed. A worker holds its
/// mutex throughout execution. Taking the slot joins a running job or steals
/// an unstarted one, even on a saturated or shutting-down host runtime.
pub(crate) fn execute<T: Send + 'static>(
    handle: &Handle,
    jobs: Vec<T>,
    f: fn(&mut T),
) -> (Vec<T>, Option<Failure>) {
    let permits = crate::budget::claim(jobs.len().saturating_sub(1));
    let size = jobs.len().div_ceil(permits.helpers + 1).max(1);
    let mut pending = Vec::new();
    let mut input = jobs.into_iter();
    let mut batch = || Chunk {
        work: input.by_ref().take(size).collect(),
        done: false,
        failure: None,
    };
    let mut local = batch();
    loop {
        let next = batch();
        if next.work.is_empty() {
            break;
        }
        let slot = Arc::new(Mutex::new(Some(next)));
        let worker = slot.clone();
        let budget = permits.budget.clone();
        // A host hook or OS resource limit can prevent a spawn. The slot
        // remains available to the caller, so no column can be lost.
        let task = catch_unwind(AssertUnwindSafe(|| {
            handle.spawn_blocking(move || {
                if let Some(job) = worker.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    budget.run(|| job.run(f));
                }
            })
        }));
        pending.push((slot, task));
    }
    local.run(f);
    for (slot, task) in pending {
        let Some(mut next) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            unreachable!("only the coordinator takes jobs")
        };
        match task {
            Ok(task) => task.abort(),
            Err(error) => {
                local.failure = local.failure.or(Some(error));
            }
        }
        next.run(f);
        local.work.append(&mut next.work);
        local.failure = local.failure.or(next.failure);
    }
    (local.work, local.failure)
}

/// Reserve the first chunk for the coordinator. Other participants claim
/// work on demand. Slot ownership is independent of scheduling order, so a
/// slow capsule sweep cannot strand a whole worker's share of the batch.
struct Batch<T> {
    cursor: std::sync::atomic::AtomicUsize,
    slots: Vec<Mutex<Option<Chunk<T>>>>,
}
impl<T> Batch<T> {
    fn drain(&self, f: fn(&mut T)) {
        loop {
            // The mutex protects slot contents. Only the index must be unique.
            let index = self
                .cursor
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(slot) = self.slots.get(index) else {
                break;
            };
            if let Some(chunk) = slot.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
                chunk.run(f);
            }
        }
    }
}

/// The coordinator can reclaim an unstarted slot even if a worker is
/// suspended after claiming it or its Tokio runtime is shutting down.
fn execute_limited<T: Send + 'static>(
    handle: &Handle,
    jobs: Vec<T>,
    f: fn(&mut T),
    workers: NonZeroUsize,
) -> (Vec<T>, Option<Failure>) {
    let permits = crate::budget::claim(workers.get().min(jobs.len()).saturating_sub(1));
    let lanes = permits.helpers + 1;
    // Keep several pieces per lane for uneven jobs, but bound the number
    // of synchronization slots independently of the number of items.
    let size = jobs.len().div_ceil(lanes.saturating_mul(4)).max(1);
    let mut input = jobs.into_iter();
    let mut chunk = || Chunk {
        work: input.by_ref().take(size).collect(),
        done: false,
        failure: None,
    };
    let mut local = chunk();
    let slots = std::iter::from_fn(|| {
        let work = chunk();
        (!work.work.is_empty()).then(|| Mutex::new(Some(work)))
    })
    .collect::<Vec<_>>();
    let batch = Arc::new(Batch {
        cursor: std::sync::atomic::AtomicUsize::new(0),
        slots,
    });
    let mut pending = Vec::with_capacity(lanes - 1);
    for _ in 1..lanes {
        let worker = batch.clone();
        // A host hook or OS resource limit can prevent a spawn. The
        // coordinator still owns and joins every slot.
        match catch_unwind(AssertUnwindSafe(|| {
            let budget = permits.budget.clone();
            handle.spawn_blocking(move || budget.run(|| worker.drain(f)))
        })) {
            Ok(task) => pending.push(task),
            Err(error) => local.failure = local.failure.or(Some(error)),
        }
    }
    local.run(f);
    batch.drain(f);
    for task in pending {
        task.abort();
    }
    for slot in &batch.slots {
        let Some(mut next) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            unreachable!("only the coordinator takes jobs")
        };
        // Joining in slot order preserves ECS command ordering, including
        // a worker that claimed its slot but had not yet acquired its lock.
        next.run(f);
        local.work.append(&mut next.work);
        local.failure = local.failure.or(next.failure);
    }
    (local.work, local.failure)
}

/// Run owned independent simulation jobs on the schedule's Tokio pool.
/// The caller participates and gets the original order back after all jobs
/// finish. A panic propagates only after all borrowed worker slots are joined.
pub fn run_batch<T: Send + 'static>(items: Vec<T>, job: fn(&mut T)) -> Vec<T> {
    run(items, None, job)
}

/// Limit the number of simultaneous participants including this thread.
/// Workers claim chunks as they finish. Use this for uneven workloads such
/// as character collision when encoding frames on another thread.
/// The limit never expands the Tokio pool. One runs entirely on the caller.
pub fn run_batch_with_limit<T: Send + 'static>(
    items: Vec<T>,
    workers: NonZeroUsize,
    job: fn(&mut T),
) -> Vec<T> {
    run(items, Some(workers), job)
}

fn run<T: Send + 'static>(
    mut items: Vec<T>,
    limit: Option<NonZeroUsize>,
    job: fn(&mut T),
) -> Vec<T> {
    if items.len() > 1
        && limit != Some(NonZeroUsize::MIN)
        && let Some(handle) = runtime(None)
    {
        let (items, failure) = match limit {
            Some(workers) => execute_limited(&handle, items, job, workers),
            None => execute(&handle, items, job),
        };
        if let Some(failure) = failure {
            std::panic::resume_unwind(failure);
        }
        return items;
    }
    for item in &mut items {
        job(item);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn batch_restores_ordinal_order_and_runs_every_slot_once() {
        let calls = Arc::new([const { AtomicUsize::new(0) }; 3]);
        let values = (0..257usize).map(|i| (i, calls.clone())).collect();
        let results = run_batch_with_limit(
            values,
            NonZeroUsize::new(3).unwrap(),
            |(ordinal, counter)| {
                let active = counter[1].fetch_add(1, Ordering::SeqCst) + 1;
                counter[2].fetch_max(active, Ordering::SeqCst);
                if (*ordinal).is_multiple_of(11) {
                    std::thread::yield_now();
                }
                counter[0].fetch_add(1, Ordering::Relaxed);
                *ordinal = 2 * *ordinal + 1;
                counter[1].fetch_sub(1, Ordering::SeqCst);
            },
        );
        assert_eq!(calls[0].load(Ordering::Relaxed), 257);
        assert_eq!(calls[1].load(Ordering::Relaxed), 0);
        assert!((1..=3).contains(&calls[2].load(Ordering::Relaxed)));
        assert!(
            results
                .iter()
                .enumerate()
                .all(|(i, row)| row.0 == 2 * i + 1)
        );
    }

    #[test]
    fn a_saturated_tokio_pool_cannot_strand_a_batch() -> std::io::Result<()> {
        let pool = Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()?;
        let (send, recv) = std::sync::mpsc::channel();
        pool.spawn_blocking(move || {
            let outputs =
                run_batch_with_limit((0..129u32).collect(), NonZeroUsize::new(4).unwrap(), |n| {
                    *n += 1
                });
            let _ = send.send(outputs);
        });
        let outcome = recv.recv_timeout(Duration::from_secs(5));
        pool.shutdown_timeout(Duration::from_secs(1));
        assert_eq!(outcome.unwrap(), (1..=129u32).collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn cancelled_runtime_leaves_every_item_owned_by_the_coordinator() -> std::io::Result<()> {
        let pool = Builder::new_current_thread().build()?;
        let handle = pool.handle().clone();
        drop(pool);
        let (results, error) = execute_limited(
            &handle,
            (0..97usize).collect(),
            |n| *n += 1,
            NonZeroUsize::new(4).unwrap(),
        );
        assert!(error.is_none());
        assert_eq!(results, (1..=97usize).collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn one_worker_executes_on_the_owner_and_accepts_an_empty_queue() {
        let owner = std::thread::current().id();
        let original = vec![None; 25];
        let done = run_batch_with_limit(original, NonZeroUsize::MIN, |slot| {
            *slot = Some(std::thread::current().id());
        });
        assert_eq!(done, vec![Some(owner); 25]);
        let empty: Vec<i32> =
            run_batch_with_limit(Vec::new(), NonZeroUsize::MIN, |_| unreachable!());
        assert!(empty.is_empty());
    }

    #[test]
    fn a_panicking_job_returns_all_temporarily_shared_storage() {
        let records = Arc::new(AtomicUsize::new(0));
        let result = catch_unwind(AssertUnwindSafe(|| {
            let work = (0..36).map(|i| (i, records.clone())).collect();
            run_batch_with_limit(work, NonZeroUsize::new(3).unwrap(), |(i, shared)| {
                shared.fetch_add(1, Ordering::Relaxed);
                assert_ne!(*i, 6, "Injected worker failure");
            });
        }));
        assert!(result.is_err());
        assert_eq!(Arc::strong_count(&records), 1);
    }
}
