//! Two filtered systems can borrow nonoverlapping pieces of one column.
//! Planning checks the predicates. Execution independently checks the live
//! packed intervals, then splits the actual storage using safe slices.
use crate::{
    Commands, Component, Entity, Mut, World,
    query::{Access, Span},
};
#[cfg(not(target_family = "wasm"))]
use std::any::Any;
use std::{
    thread::ThreadId,
    time::{Duration, Instant},
};

pub(crate) fn eligible(terms: &[Access]) -> bool {
    !cfg!(target_family = "wasm")
        && !terms[1..].iter().any(|a| a.writes())
        && terms.iter().any(|t| t.presence.is_some())
        && terms.iter().all(|t| t.change.is_none())
}

pub(crate) fn complementary(a: &[Access], b: &[Access]) -> bool {
    if a[0].id != b[0].id || !(a[0].writes() || b[0].writes()) || !eligible(a) || !eligible(b) {
        return false;
    }
    a.iter().any(|term| {
        term.presence.is_some_and(|present| {
            b.iter()
                .any(|peer| peer.id == term.id && peer.presence == Some(!present))
        })
    })
}

pub(crate) struct Slice<'a, T> {
    pub ids: &'a [Entity],
    data: &'a mut [T],
    stamps: &'a mut [u64],
    pub offsets: [usize; 8],
}
impl<T> Slice<'_, T> {
    pub fn tracked<'b>(&'b mut self, i: usize, last: &'b mut u64, rev: u64) -> Mut<'b, T> {
        Mut::tracked(&mut self.data[i], &mut self.stamps[i], last, rev)
    }
}

#[derive(Default)]
pub(crate) struct Output {
    pub revision: u64,
    pub stamp: u64,
    pub commands: Commands,
    pub started: Option<Instant>,
    pub worker: Option<ThreadId>,
    pub count: usize,
    pub parts: usize,
    pub elapsed: Duration,
}

#[cfg(not(target_family = "wasm"))]
type Action<T> = dyn Fn(&World, Slice<'_, T>, &mut Output) + Send + Sync;
#[cfg(not(target_family = "wasm"))]
struct Callback<T>(Box<Action<T>>);
type Dispatch = fn(
    &mut World,
    [&Kernel; 2],
    Vec<(usize, Span)>,
    Option<&tokio::runtime::Handle>,
    bool,
) -> Option<[Output; 2]>;

pub struct Kernel {
    #[cfg(not(target_family = "wasm"))]
    lead: std::any::TypeId,
    #[cfg(not(target_family = "wasm"))]
    callback: Box<dyn Any + Send + Sync>,
    dispatch: Dispatch,
}
impl Kernel {
    pub(crate) fn new<T: Component>(
        f: impl Fn(&World, Slice<'_, T>, &mut Output) + Send + Sync + 'static,
    ) -> Self {
        #[cfg(target_family = "wasm")]
        let _ = f;
        Self {
            #[cfg(not(target_family = "wasm"))]
            lead: std::any::TypeId::of::<T>(),
            #[cfg(not(target_family = "wasm"))]
            callback: Box::new(Callback::<T>(Box::new(f))),
            dispatch: dispatch::<T>,
        }
    }
}
pub(crate) fn execute(
    world: &mut World,
    left: (&[Access], &Kernel),
    right: (&[Access], &Kernel),
    runtime: Option<&tokio::runtime::Handle>,
    profile: bool,
) -> Option<[Output; 2]> {
    let a = world.query_spans(left.0)?;
    let b = world.query_spans(right.0)?;
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let mut spans: Vec<_> = a
        .into_iter()
        .map(|span| (0, span))
        .chain(b.into_iter().map(|span| (1, span)))
        .collect();
    spans.sort_unstable_by_key(|(_, run)| run.offsets[0]);
    if spans
        .windows(2)
        .any(|p| p[0].1.offsets[0] + p[0].1.len > p[1].1.offsets[0])
    {
        return None;
    }
    (left.1.dispatch)(world, [left.1, right.1], spans, runtime, profile)
}

#[cfg(target_family = "wasm")]
fn dispatch<T: Component>(
    _: &mut World,
    _: [&Kernel; 2],
    _: Vec<(usize, Span)>,
    _: Option<&tokio::runtime::Handle>,
    _: bool,
) -> Option<[Output; 2]> {
    let _ = std::any::TypeId::of::<T>();
    None
}

#[cfg(not(target_family = "wasm"))]
fn dispatch<T: Component>(
    world: &mut World,
    kernels: [&Kernel; 2],
    spans: Vec<(usize, Span)>,
    runtime: Option<&tokio::runtime::Handle>,
    profile: bool,
) -> Option<[Output; 2]> {
    let permit = crate::budget::claim(1);
    if permit.helpers == 0 {
        return None;
    }
    let pool = crate::batch::pool()?;
    let ops = [
        kernels[0].callback.downcast_ref::<Callback<T>>()?,
        kernels[1].callback.downcast_ref::<Callback<T>>()?,
    ];
    let mut outputs = [
        Output {
            revision: world.advance(),
            ..Default::default()
        },
        Output {
            revision: world.advance(),
            ..Default::default()
        },
    ];
    let ty = kernels[0].lead;
    let mut owned = world.columns.remove(&ty)?;
    let column = (owned.as_mut() as &mut dyn Any)
        .downcast_mut::<crate::Column<T>>()
        .unwrap_or_else(|| unreachable!());
    column.prepare_write(outputs[1].revision, None);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut pieces = [Vec::new(), Vec::new()];
        let mut offset = 0;
        let mut values = &mut column.data[..];
        let mut stamps = &mut column.changed[..];
        for (lane, run) in spans {
            let start = run.offsets[0];
            let (data, tail) = values[start - offset..].split_at_mut(run.len);
            let (changed, rest) = stamps[start - offset..].split_at_mut(run.len);
            pieces[lane].push(Slice {
                ids: &column.ids[start..start + run.len],
                data,
                stamps: changed,
                offsets: run.offsets,
            });
            offset = start + run.len;
            values = tail;
            stamps = rest;
        }
        let handle = runtime
            .cloned()
            .or_else(|| tokio::runtime::Handle::try_current().ok());
        let apply = |op: &Callback<T>, work: Vec<Slice<'_, T>>, out: &mut Output| {
            let _enter = handle.as_ref().map(|h| h.enter());
            if profile {
                out.started = Some(Instant::now());
                out.worker = Some(std::thread::current().id());
            }
            out.parts = work.len();
            for part in work {
                (op.0)(world, part, out);
            }
            if let Some(at) = out.started {
                out.elapsed = at.elapsed();
            }
        };
        let [first, second] = pieces;
        let [a, b] = &mut outputs;
        let budget = &permit.budget;
        let apply = &apply;
        pool.in_place_scope(|scope| {
            scope.spawn(move |_| budget.run(|| apply(ops[1], second, b)));
            apply(ops[0], first, a);
        });
    }));
    // A panic keeps actual writes and their stamps. Commands only escape on success.
    column.last_write = column
        .last_write
        .max(outputs[0].stamp)
        .max(outputs[1].stamp);
    world.columns.insert(ty, owned);
    if let Err(err) = result {
        std::panic::resume_unwind(err);
    }
    Some(outputs)
}
