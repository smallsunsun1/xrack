//! Native row parallelism borrows the world's columns for one synchronous
//! dispatch. The Tokio blocking pool continues to handle owned system jobs.
use crate::{Column, Commands, Component, Entity};

/// Bounds on candidate rows per task and task count per participant.
/// A schedule already running systems concurrently avoids nested row jobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchingStrategy {
    minimum: usize,
    per_thread: usize,
}
impl Default for BatchingStrategy {
    fn default() -> Self {
        Self {
            minimum: 4096,
            per_thread: 1,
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
        self.per_thread = count.clamp(1, 4);
        self
    }
    #[cfg(not(target_family = "wasm"))]
    fn batches(self, work: usize, width: usize) -> usize {
        if width < 2 {
            return 1;
        }
        (work / self.minimum).clamp(1, width * self.per_thread)
    }
}

#[cfg(not(target_family = "wasm"))]
fn pool() -> Option<&'static rayon_core::ThreadPool> {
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

struct Rows<'a, T> {
    ids: &'a [Entity],
    data: &'a mut [T],
    stamps: &'a mut [u64],
    indices: Option<&'a [usize]>,
    offset: usize,
}

impl<T> Rows<'_, T> {
    fn len(&self) -> usize {
        self.indices.map_or(self.data.len(), <[usize]>::len)
    }

    // Cut at a candidate boundary even when all matches are clustered at
    // one end of the packed column. Slices never overlap and stay ordered.
    #[cfg(not(target_family = "wasm"))]
    fn split(self, n: usize) -> (Self, Self) {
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
        let mut results: Vec<_> = (0..count)
            .map(|_| (0u64, Commands::default(), 0usize))
            .collect();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.in_place_scope(|scope| {
                let mut remaining = rows;
                let (owner, workers) = results.split_last_mut().unwrap_or_else(|| unreachable!());
                let visit = &visit;
                for (i, (stamp, buffer, matched)) in workers.iter_mut().enumerate() {
                    let n = remaining.len().div_ceil(count - i);
                    let (task, tail) = remaining.split(n);
                    remaining = tail;
                    scope
                        .spawn(move |_| *matched = budget.run(|| task.visit(stamp, buffer, visit)));
                }
                owner.2 = remaining.visit(&mut owner.0, &mut owner.1, visit);
            });
        }));
        // The scope joins even on panic. Preserve all direct writes, but
        // publish deferred structural changes only after a successful join.
        for (stamp, _, _) in &results {
            column.last_write = column.last_write.max(*stamp);
        }
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
        let mut matched = 0;
        for (_, mut buffer, rows) in results {
            commands.append(&mut buffer);
            matched += rows;
        }
        return (matched, count);
    }
    (rows.visit(&mut column.last_write, commands, &visit), 1)
}

// The packed slices use independent offsets because each signature may
// have unrelated neighbours in the other component's storage.
impl<'a, T> Rows<'a, T> {
    fn range(col: &'a mut Column<T>, start: usize, len: usize) -> Self {
        Self {
            ids: &col.ids[start..start + len],
            data: &mut col.data[start..start + len],
            stamps: &mut col.changed[start..start + len],
            indices: None,
            offset: start,
        }
    }
    fn tracked<'b>(&'b mut self, i: usize, stamp: &'b mut u64, revision: u64) -> crate::Mut<'b, T> {
        crate::Mut::tracked(&mut self.data[i], &mut self.stamps[i], stamp, revision)
    }
}

#[derive(Default)]
struct PairResult {
    first: u64,
    second: u64,
    count: usize,
    commands: Commands,
}

pub(crate) fn pair<A: Component, B: Component>(
    (a, b): (&mut Column<A>, &mut Column<B>),
    spans: &[(usize, usize, usize)],
    revision: u64,
    strategy: BatchingStrategy,
    commands: &mut Commands,
    visit: impl Fn(Entity, crate::Mut<'_, A>, crate::Mut<'_, B>, &mut Commands) -> bool + Sync,
) -> (usize, usize) {
    let mut matches = 0;
    let mut batches = 0;
    #[cfg(target_family = "wasm")]
    let _ = strategy;
    for &(i, j, len) in spans {
        if len == 0 {
            continue;
        }
        let left = Rows::range(a, i, len);
        let right = Rows::range(b, j, len);
        let apply = |mut x: Rows<'_, A>, mut y: Rows<'_, B>, output: &mut PairResult| {
            for n in 0..x.len() {
                let id = x.ids[n];
                debug_assert_eq!(id, y.ids[n]);
                let first = x.tracked(n, &mut output.first, revision);
                let second = y.tracked(n, &mut output.second, revision);
                output.count += usize::from(visit(id, first, second, &mut output.commands));
            }
        };
        let mut single = [PairResult::default()];
        #[cfg(not(target_family = "wasm"))]
        let mut many;
        let outputs = &mut single[..];
        #[cfg(not(target_family = "wasm"))]
        let parallel = parallelism(strategy, len);
        #[cfg(not(target_family = "wasm"))]
        let outputs = if let Some((_, _, count)) = &parallel {
            many = (0..*count)
                .map(|_| PairResult::default())
                .collect::<Vec<_>>();
            &mut many[..]
        } else {
            outputs
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[cfg(not(target_family = "wasm"))]
            if let Some((pool, permit, count)) = parallel {
                let apply = &apply;
                let budget = &permit.budget;
                return pool.in_place_scope(|scope| {
                    let (owner, workers) =
                        outputs.split_last_mut().unwrap_or_else(|| unreachable!());
                    let (mut x, mut y) = (left, right);
                    for (part, out) in workers.iter_mut().enumerate() {
                        let n = x.len().div_ceil(count - part);
                        let (first, tx) = x.split(n);
                        let (second, ty) = y.split(n);
                        x = tx;
                        y = ty;
                        scope.spawn(move |_| budget.run(|| apply(first, second, out)));
                    }
                    apply(x, y, owner);
                });
            }
            apply(left, right, &mut outputs[0]);
        }));
        batches += outputs.len();
        for out in outputs.iter() {
            a.last_write = a.last_write.max(out.first);
            b.last_write = b.last_write.max(out.second);
        }
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
        for out in outputs {
            matches += out.count;
            commands.append(&mut out.commands);
        }
    }
    (matches, batches)
}
