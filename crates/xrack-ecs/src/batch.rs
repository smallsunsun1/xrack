//! Native row parallelism borrows the world's columns for one synchronous
//! dispatch. The Tokio blocking pool continues to handle owned system jobs.
use crate::{Column, Commands, Component, Entity};

/// Bounds on candidate rows per task and task count per participant.
/// A schedule already running systems concurrently avoids nested row jobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchingStrategy {
    minimum: usize,
    per_thread: Option<std::num::NonZeroUsize>,
}
impl Default for BatchingStrategy {
    fn default() -> Self {
        Self {
            minimum: 4096,
            per_thread: None,
        }
    }
}
impl BatchingStrategy {
    /// Require two full batches before dispatching to another thread.
    pub fn min_batch_size(mut self, rows: usize) -> Self {
        self.minimum = rows.max(1);
        self
    }
    pub(crate) fn worth_splitting(self, rows: usize) -> bool {
        !cfg!(target_family = "wasm") && rows / self.minimum >= 2
    }
    /// Extra tasks help balance variable row costs. Clamped to 1..=4.
    pub fn batches_per_thread(mut self, count: usize) -> Self {
        self.per_thread = std::num::NonZeroUsize::new(count.clamp(1, 4));
        self
    }
    #[cfg(not(target_family = "wasm"))]
    fn batches(self, work: usize, width: usize) -> usize {
        if width < 2 {
            return 1;
        }
        (work / self.minimum).clamp(
            1,
            width * self.per_thread.map_or(1, std::num::NonZeroUsize::get),
        )
    }

    // The caller is outside the pool and cannot steal another job. Give it
    // a full share of large multi-column jobs and divide the remaining rows
    // into smaller tasks. Leave one task of slack for an uneven worker mix.
    // Explicit batching and partial pool ownership keep their original split.
    #[cfg(not(target_family = "wasm"))]
    fn packed_split<const N: usize>(
        self,
        len: usize,
        count: usize,
        helpers: usize,
        pool_width: usize,
    ) -> (usize, usize) {
        let participants = helpers + 1;
        if N > 1
            && self.per_thread.is_none()
            && helpers >= 2
            && helpers == pool_width
            && len / self.minimum >= 3 * participants
        {
            let worker_tasks = 3 * helpers - 1;
            (worker_tasks + 1, len - len.div_ceil(participants))
        } else {
            (count, len - len / count)
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn pool() -> Option<&'static rayon_core::ThreadPool> {
    static POOL: std::sync::OnceLock<Option<rayon_core::ThreadPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let width = crate::executor::width().min(8);
        if width < 2 {
            return None;
        }
        rayon_core::ThreadPoolBuilder::new()
            .num_threads(width - 1)
            .thread_name(|i| format!("xrack-rows-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

#[cfg(not(target_family = "wasm"))]
fn parallelism(
    strategy: BatchingStrategy,
    work: usize,
) -> Option<(
    &'static rayon_core::ThreadPool,
    crate::budget::Permit,
    usize,
)> {
    if work / strategy.minimum < 2 {
        return None;
    }
    let width = crate::executor::width().min(8);
    let target = strategy.batches(work, width);
    let permits = crate::budget::claim((target - 1).min(width - 1));
    if permits.helpers == 0 {
        return None;
    }
    let pool = pool()?;
    // Oversubdivide only if this call owns every pool worker. Otherwise
    // more tasks could consume threads reserved for another world.
    let count = if permits.helpers == pool.current_num_threads() {
        target
    } else {
        permits.helpers + 1
    };
    Some((pool, permits, count))
}

/// Optionally initialize the shared row pool at a loading screen. Returns
/// maximum participants including the caller. One means serial execution.
pub fn warm_up_row_pool() -> usize {
    #[cfg(not(target_family = "wasm"))]
    if let Some(pool) = pool() {
        return pool.current_num_threads() + 1;
    }
    1
}

pub(crate) struct Rows<'a, T> {
    ids: &'a [Entity],
    data: &'a mut [T],
    stamps: &'a mut [u64],
    indices: Option<&'a [usize]>,
    offset: usize,
}

impl<T> Rows<'_, T> {
    pub(crate) fn start(&self) -> usize {
        self.offset
    }
    pub fn id(&self, index: usize) -> Entity {
        self.ids[index]
    }
    pub fn len(&self) -> usize {
        self.indices.map_or(self.data.len(), <[usize]>::len)
    }

    // Cut at a candidate boundary even when all matches are clustered at
    // one end of the packed column. Slices never overlap and stay ordered.
    pub fn split(self, n: usize) -> (Self, Self) {
        let (cut, left, right) = match self.indices {
            None => (n, None, None),
            Some(indices) => {
                let (a, b) = indices.split_at(n);
                (b[0] - self.offset, Some(a), Some(b))
            }
        };
        let (a, b) = self.ids.split_at(cut);
        let (x, y) = self.data.split_at_mut(cut);
        let (u, v) = self.stamps.split_at_mut(cut);
        (
            Self {
                ids: a,
                data: x,
                stamps: u,
                indices: left,
                offset: self.offset,
            },
            Self {
                ids: b,
                data: y,
                stamps: v,
                indices: right,
                offset: self.offset + cut,
            },
        )
    }

    fn visit(
        self,
        last: &mut u64,
        commands: &mut Commands,
        f: &impl Fn(Entity, &mut T, &mut u64, &mut u64, &mut Commands) -> bool,
    ) -> usize {
        let mut count = 0;
        if let Some(indices) = self.indices {
            for &index in indices {
                let i = index - self.offset;
                count += usize::from(f(
                    self.ids[i],
                    &mut self.data[i],
                    &mut self.stamps[i],
                    last,
                    commands,
                ));
            }
        } else {
            for ((&id, value), stamp) in self.ids.iter().zip(self.data).zip(self.stamps) {
                count += usize::from(f(id, value, stamp, last, commands));
            }
        }
        count
    }
}

pub(crate) fn dispatch<T: Component>(
    column: &mut Column<T>,
    positions: Option<&[usize]>,
    strategy: BatchingStrategy,
    commands: &mut Commands,
    visit: impl Fn(Entity, &mut T, &mut u64, &mut u64, &mut Commands) -> bool + Sync,
) -> (usize, usize) {
    let rows = Rows {
        ids: &column.ids,
        data: &mut column.data,
        stamps: &mut column.changed,
        indices: positions,
        offset: 0,
    };
    let work = rows.len();
    if work == 0 {
        return (0, 0);
    }
    #[cfg(target_family = "wasm")]
    let _ = strategy;
    #[cfg(not(target_family = "wasm"))]
    if let Some((pool, permits, count)) = parallelism(strategy, work) {
        let budget = &permits.budget;
        let mut results: Vec<_> = (0..count).map(|_| BatchResult::<1>::default()).collect();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.in_place_scope(|scope| {
                let mut remaining = rows;
                let (owner, workers) = results.split_last_mut().unwrap_or_else(|| unreachable!());
                let visit = &visit;
                for (i, out) in workers.iter_mut().enumerate() {
                    let n = remaining.len().div_ceil(count - i);
                    let (task, tail) = remaining.split(n);
                    remaining = tail;
                    scope.spawn(move |_| {
                        out.count =
                            budget.run(|| task.visit(&mut out.stamps[0], &mut out.commands, visit));
                    });
                }
                owner.count = remaining.visit(&mut owner.stamps[0], &mut owner.commands, visit);
            });
        }));
        // The scope joins even on panic. Preserve all direct writes, but
        // publish deferred structural changes only after a successful join.
        for out in &results {
            column.last_write = column.last_write.max(out.stamps[0]);
        }
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
        let mut matched = 0;
        for mut out in results {
            commands.append(&mut out.commands);
            matched += out.count;
        }
        return (matched, count);
    }
    (rows.visit(&mut column.last_write, commands, &visit), 1)
}

// The packed slices use independent offsets because each signature may
// have unrelated neighbours in the other component's storage.
impl<'a, T> Rows<'a, T> {
    pub fn range(col: &'a mut Column<T>, start: usize, len: usize) -> (Self, &'a mut u64) {
        (
            Self {
                ids: &col.ids[start..start + len],
                data: &mut col.data[start..start + len],
                stamps: &mut col.changed[start..start + len],
                indices: None,
                offset: start,
            },
            &mut col.last_write,
        )
    }
    pub fn tracked<'b>(
        &'b mut self,
        i: usize,
        stamp: &'b mut u64,
        revision: u64,
    ) -> crate::Mut<'b, T> {
        crate::Mut::tracked(&mut self.data[i], &mut self.stamps[i], stamp, revision)
    }
}

// Workers write the row count and high-water stamps in the hot loop.
// Keep neighboring outputs off the same cache line, including Apple silicon.
// Only per-task metadata is padded. Component rows keep their original layout.
#[cfg_attr(not(target_family = "wasm"), repr(align(128)))]
pub(crate) struct BatchResult<const N: usize> {
    pub stamps: [u64; N],
    pub count: usize,
    pub commands: Commands,
}
impl<const N: usize> Default for BatchResult<N> {
    fn default() -> Self {
        Self {
            stamps: [0; N],
            count: 0,
            commands: Commands::default(),
        }
    }
}

pub(crate) fn packed<R: Send, const N: usize>(
    rows: R,
    len: usize,
    mut stamps: [&mut u64; N],
    strategy: BatchingStrategy,
    commands: &mut Commands,
    split: impl Fn(R, usize) -> (R, R),
    apply: impl Fn(R, &mut BatchResult<N>) + Sync,
) -> (usize, usize) {
    let mut single = [BatchResult::default()];
    let outputs = &mut single[..];
    #[cfg(target_family = "wasm")]
    let _ = (len, strategy, split);
    #[cfg(not(target_family = "wasm"))]
    let parallel = parallelism(strategy, len).map(|(pool, permit, count)| {
        let (tasks, worker_rows) =
            strategy.packed_split::<N>(len, count, permit.helpers, pool.current_num_threads());
        (pool, permit, tasks, worker_rows)
    });
    #[cfg(not(target_family = "wasm"))]
    let mut many;
    #[cfg(not(target_family = "wasm"))]
    let outputs = if let Some((_, _, count, _)) = &parallel {
        many = (0..*count)
            .map(|_| BatchResult::default())
            .collect::<Vec<_>>();
        &mut many[..]
    } else {
        outputs
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(not(target_family = "wasm"))]
        if let Some((pool, permit, count, worker_rows)) = parallel {
            let apply = &apply;
            let budget = &permit.budget;
            return pool.in_place_scope(|scope| {
                let (owner, workers) = outputs.split_last_mut().unwrap_or_else(|| unreachable!());
                let mut rest = rows;
                let mut left = worker_rows;
                for (part, out) in workers.iter_mut().enumerate() {
                    let n = left.div_ceil(count - 1 - part);
                    let (job, tail) = split(rest, n);
                    rest = tail;
                    left -= n;
                    scope.spawn(move |_| budget.run(|| apply(job, out)));
                }
                apply(rest, owner);
            });
        }
        apply(rows, &mut outputs[0]);
    }));
    for out in outputs.iter() {
        for (column, stamp) in stamps.iter_mut().zip(out.stamps) {
            **column = (**column).max(stamp);
        }
    }
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
    let batches = outputs.len();
    let mut matched = 0;
    for output in outputs {
        matched += output.count;
        commands.append(&mut output.commands);
    }
    (matched, batches)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    #[test]
    fn packed_workers_reserve_the_callers_share_and_honor_explicit_limits() {
        let strategy = BatchingStrategy::default();
        let len = 100003;
        let (count, work) = strategy.packed_split::<3>(len, 8, 7, 7);
        assert_eq!(len - work, len.div_ceil(8));
        assert!(count > 8 && work / (count - 1) >= 4096);
        assert_eq!(strategy.packed_split::<1>(len, 8, 7, 7), (8, len - len / 8));
        assert_eq!(strategy.packed_split::<3>(len, 3, 2, 7), (3, len - len / 3));
        assert_eq!(strategy.packed_split::<3>(32768, 8, 7, 7), (8, 28672));
        for limit in [1, 2, 3] {
            let explicit = strategy.batches_per_thread(limit);
            let n = explicit.batches(len, 8);
            assert_eq!(explicit.packed_split::<3>(len, n, 7, 7), (n, len - len / n));
        }
    }
}
