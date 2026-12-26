//! Structural filter proofs and a safe, scoped executor for two systems.
//! Check real ranges for every participating column before lending any row.
use crate::{Column, Commands, Component, Entity, World, filter::Pattern, query::Access};
use std::{
    any::{Any, TypeId},
    thread::ThreadId,
    time::{Duration, Instant},
};

pub(crate) fn eligible(terms: &[Access]) -> bool {
    !cfg!(target_family = "wasm") && terms.iter().all(|a| a.change.is_none())
}

// An array has a concrete TypeId. Erase one full block at a time so each
// borrowed column needs only one virtual call and downcast per block.
// Short tails use a single value, including for zero-sized marker types.
pub(crate) const BLOCK: usize = 64;
pub(crate) trait View: Send {
    fn block(&mut self, start: usize, len: usize) -> (&mut dyn Any, &mut [u64]);
}
struct Data<'a, T> {
    values: &'a mut [T],
    stamps: &'a mut [u64],
}
impl<T: Component> View for Data<'_, T> {
    fn block(&mut self, start: usize, len: usize) -> (&mut dyn Any, &mut [u64]) {
        let values: &mut dyn Any = if len == BLOCK {
            self.values[start..]
                .first_chunk_mut::<BLOCK>()
                .unwrap_or_else(|| unreachable!())
        } else {
            &mut self.values[start]
        };
        (values, &mut self.stamps[start..start + len])
    }
}
pub(crate) struct Block<'a, T>(Data<'a, T>);
impl<'a, T: Component> Block<'a, T> {
    pub(crate) fn open(
        view: &'a mut Option<Box<dyn View + '_>>,
        start: usize,
        len: usize,
    ) -> Option<Self> {
        let (raw, stamps) = view.as_mut()?.block(start, len);
        let values: &mut [T] = if len == BLOCK {
            raw.downcast_mut::<[T; BLOCK]>()
                .unwrap_or_else(|| unreachable!())
        } else {
            std::slice::from_mut(raw.downcast_mut::<T>().unwrap_or_else(|| unreachable!()))
        };
        Some(Self(Data { values, stamps }))
    }
    pub(crate) fn get(&mut self, i: usize) -> (&mut T, &mut u64) {
        (&mut self.0.values[i], &mut self.0.stamps[i])
    }
}

#[doc(hidden)]
pub struct Part<'a> {
    pub(crate) ids: &'a [Entity],
    pub(crate) fields: [Option<Box<dyn View + 'a>>; 8],
}

#[derive(Default)]
#[doc(hidden)]
pub struct Output {
    pub(crate) revision: u64,
    pub(crate) stamps: [u64; 8],
    pub(crate) commands: Commands,
    pub(crate) started: Option<Instant>,
    pub(crate) worker: Option<ThreadId>,
    pub(crate) count: usize,
    pub(crate) parts: usize,
    pub(crate) elapsed: Duration,
}

type Action = dyn Fn(&mut Part<'_>, &mut Output) + Send + Sync;
pub struct Kernel {
    pub(crate) pattern: Pattern,
    apply: Box<Action>,
}
impl Kernel {
    pub(crate) fn new(
        terms: &[Access],
        extra: Option<&Pattern>,
        act: impl Fn(&mut Part<'_>, &mut Output) + Send + Sync + 'static,
    ) -> Option<Self> {
        if !eligible(terms) {
            return None;
        }
        let markers: Vec<_> = terms
            .iter()
            .filter_map(|t| Some((t.id, t.presence?)))
            .collect();
        if markers.is_empty() && extra.is_none() {
            return None;
        }
        let mut pattern = Pattern(vec![markers]);
        if let Some(expr) = extra {
            pattern = pattern.both(expr)?;
        }
        Some(Self {
            pattern,
            apply: Box::new(act),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Request {
    lane: usize,
    part: usize,
    slot: usize,
    start: usize,
    len: usize,
}
#[derive(Default)]
struct Requests {
    slices: Vec<Request>,
    // A column can have a different tuple position in each system.
    writes: [Option<usize>; 2],
}
type Plan = std::collections::BTreeMap<TypeId, Requests>;

fn plan(inputs: [(&[Access], &Kernel); 2], world: &World) -> Option<(Plan, [usize; 2])> {
    let mut result = Plan::new();
    let mut sizes = [0; 2];
    for (lane, (terms, kernel)) in inputs.into_iter().enumerate() {
        let spans = kernel.pattern.spans(world, terms)?;
        if spans.is_empty() {
            return None;
        }
        sizes[lane] = spans.len();
        for (part, range) in spans.iter().enumerate() {
            for (slot, term) in terms.iter().enumerate() {
                let start = range.offsets[slot];
                if start == usize::MAX {
                    continue;
                }
                let column = result.entry(term.id).or_default();
                column.slices.push(Request {
                    lane,
                    part,
                    slot,
                    start,
                    len: range.len,
                });
                if term.writes() {
                    column.writes[lane] = Some(slot);
                }
            }
        }
    }
    for group in result.values_mut() {
        group.slices.sort_unstable_by_key(|s| s.start);
        if group
            .slices
            .windows(2)
            .any(|pair| pair[0].start + pair[0].len > pair[1].start)
        {
            return None;
        }
    }
    Some((result, sizes))
}

pub(crate) fn lend<'a, T: Component>(
    column: &'a mut Column<T>,
    requests: &[Request],
    lanes: &mut [Vec<Part<'a>>; 2],
    revision: Option<u64>,
) -> &'a mut u64 {
    if let Some(rev) = revision {
        column.prepare_write(rev, None);
    }
    let mut offset = 0;
    let mut values = &mut column.data[..];
    let mut stamps = &mut column.changed[..];
    for request in requests {
        let start = request.start - offset;
        let (value, tail) = values[start..].split_at_mut(request.len);
        let (changed, rest) = stamps[start..].split_at_mut(request.len);
        let part = &mut lanes[request.lane][request.part];
        let range = &column.ids[request.start..request.start + request.len];
        if part.ids.is_empty() {
            part.ids = range;
        } else {
            debug_assert_eq!(part.ids, range);
        }
        part.fields[request.slot] = Some(Box::new(Data {
            values: value,
            stamps: changed,
        }));
        offset = request.start + request.len;
        values = tail;
        stamps = rest;
    }
    &mut column.last_write
}

pub(crate) fn execute(
    world: &mut World,
    left: (&[Access], &Kernel),
    right: (&[Access], &Kernel),
    runtime: Option<&tokio::runtime::Handle>,
    profile: bool,
) -> Option<[Output; 2]> {
    let permit = crate::budget::claim(1);
    if permit.helpers == 0 {
        return None;
    }
    #[cfg(not(target_family = "wasm"))]
    let pool = crate::batch::pool()?;
    let (plan, sizes) = plan([left, right], world)?;
    let mut outputs = [left, right].map(|(terms, _)| Output {
        revision: if terms.iter().any(|a| a.writes()) {
            world.advance()
        } else {
            world.revision
        },
        ..Default::default()
    });
    let mut parts = sizes.map(|n| {
        (0..n)
            .map(|_| Part {
                ids: &[],
                fields: std::array::from_fn(|_| None),
            })
            .collect::<Vec<_>>()
    });
    let mut marks = Vec::new();
    for (key, column) in &mut world.columns {
        let Some(requests) = plan.get(key) else {
            continue;
        };
        let rev = requests
            .writes
            .iter()
            .enumerate()
            .filter_map(|(i, x)| x.map(|_| outputs[i].revision))
            .max();
        let high = column.lend(&requests.slices, &mut parts, rev);
        if rev.is_some() {
            marks.push((high, requests.writes));
        }
    }
    let handle = runtime
        .cloned()
        .or_else(|| tokio::runtime::Handle::try_current().ok());
    let apply = |kernel: &Kernel, work: &mut [Part<'_>], out: &mut Output| {
        let _enter = handle.as_ref().map(|h| h.enter());
        if profile {
            out.started = Some(Instant::now());
            out.worker = Some(std::thread::current().id());
        }
        out.parts = work.len();
        for part in work {
            (kernel.apply)(part, out);
        }
        if let Some(at) = out.started {
            out.elapsed = at.elapsed();
        }
    };
    let [first, second] = &mut parts;
    let [a, b] = &mut outputs;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(target_family = "wasm")]
        {
            apply(left.1, first, a);
            apply(right.1, second, b);
        }
        #[cfg(not(target_family = "wasm"))]
        pool.in_place_scope(|scope| {
            scope.spawn(|_| permit.budget.run(|| apply(right.1, second, b)));
            apply(left.1, first, a);
        });
    }));
    for (high, slots) in marks {
        for (lane, slot) in slots.into_iter().enumerate() {
            if let Some(index) = slot {
                *high = (*high).max(outputs[lane].stamps[index]);
            }
        }
    }
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
    Some(outputs)
}
