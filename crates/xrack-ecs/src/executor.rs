//! Persistent Tokio workers for synchronous CPU batches. The coordinator
//! participates in every batch and can claim work that has not started yet.
use std::{
    any::Any,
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

fn width() -> usize {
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
        self.failure = catch_unwind(AssertUnwindSafe(|| {
            for item in &mut self.work {
                f(item);
            }
        }))
        .err();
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
    let size = jobs.len().div_ceil(width());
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
        // A host hook or OS resource limit can prevent a spawn. The slot
        // remains available to the caller, so no column can be lost.
        let task = catch_unwind(AssertUnwindSafe(|| {
            handle.spawn_blocking(move || {
                if let Some(job) = worker.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    job.run(f);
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

/// Run owned independent simulation jobs on the schedule's Tokio pool.
/// The caller participates and gets the original order back after all jobs
/// finish. A panic propagates only after all borrowed worker slots are joined.
pub fn run_batch<T: Send + 'static>(mut items: Vec<T>, job: fn(&mut T)) -> Vec<T> {
    if items.len() > 1
        && let Some(handle) = runtime(None)
    {
        let (items, failure) = execute(&handle, items, job);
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
