//! Offsets for immutable text styles. A plain edit in a gap shifts all
//! later runs by the same number of bytes. Keep a single pending suffix,
//! never a chain of documents. Editing another gap or requesting the public
//! contiguous slice can materialize the new positions once.
use super::styled_text::{StyledRun, TextStyle};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, Default)]
pub(super) struct StyleRuns {
    base: Arc<[StyledRun]>,
    shift: Option<Arc<Shift>>,
}

#[derive(Debug)]
struct Shift {
    first: usize,
    delta: isize,
    materialized: OnceLock<Arc<[StyledRun]>>,
}

impl From<Vec<StyledRun>> for StyleRuns {
    fn from(value: Vec<StyledRun>) -> Self {
        Self {
            base: value.into(),
            shift: None,
        }
    }
}

impl From<&[StyledRun]> for StyleRuns {
    fn from(value: &[StyledRun]) -> Self {
        Self {
            base: value.into(),
            shift: None,
        }
    }
}

impl StyleRuns {
    pub(super) fn view(&self) -> RunView<'_> {
        RunView {
            base: &self.base,
            shift: self.shift.as_deref(),
        }
    }

    pub(super) fn slice(&self) -> &Arc<[StyledRun]> {
        let Some(shift) = &self.shift else {
            return &self.base;
        };
        shift.materialized.get_or_init(|| {
            let mut runs = self.base.clone();
            for run in &mut Arc::make_mut(&mut runs)[shift.first..] {
                run.start = run.start.strict_add_signed(shift.delta);
                run.end = run.end.strict_add_signed(shift.delta);
            }
            runs
        })
    }

    /// Only the validated gap splice calls this. Every suffix endpoint is
    /// at or beyond the deleted bytes, so the signed shift fits the new text.
    pub(super) fn shift_suffix(&mut self, first: usize, mut delta: isize) {
        if first == self.base.len() || delta == 0 {
            return;
        }
        if let Some(previous) = &self.shift {
            if previous.first == first {
                delta += previous.delta;
            } else {
                self.base = self.slice().clone();
            }
        }
        self.shift = (delta != 0).then(|| {
            Arc::new(Shift {
                first,
                delta,
                materialized: OnceLock::new(),
            })
        });
    }

    /// For grouped undo, prove the unchanged prefix and the one uniform
    /// suffix shift against the start of the group, not just the last key.
    pub(super) fn suffix_from(&self, old: &Self, delta: isize) -> Option<usize> {
        if !Arc::ptr_eq(&self.base, &old.base) {
            return None;
        }
        let (first, change) = match (self.shift.as_deref(), old.shift.as_deref()) {
            (None, None) => return Some(self.base.len()),
            (Some(new), None) => (new.first, new.delta),
            (None, Some(prev)) => (prev.first, -prev.delta),
            (Some(new), Some(prev)) if new.first == prev.first => {
                (new.first, new.delta.checked_sub(prev.delta)?)
            }
            _ => return None,
        };
        if change == 0 {
            return Some(self.base.len());
        }
        (change == delta).then_some(first)
    }

    #[cfg(test)]
    pub(super) fn deferred(&self) -> bool {
        self.shift
            .as_ref()
            .is_some_and(|s| s.materialized.get().is_none())
    }
}

#[derive(Clone, Copy)]
pub(super) struct RunView<'a> {
    base: &'a [StyledRun],
    shift: Option<&'a Shift>,
}

pub(super) struct RunRef<'a> {
    pub start: usize,
    pub end: usize,
    pub style: &'a TextStyle,
}

impl<'a> RunView<'a> {
    pub(super) fn compiled(base: &'a [StyledRun]) -> Self {
        Self { base, shift: None }
    }

    pub(super) fn len(self) -> usize {
        self.base.len()
    }

    pub(super) fn get(self, index: usize) -> Option<RunRef<'a>> {
        let run = self.base.get(index)?;
        let delta = self
            .shift
            .filter(|s| index >= s.first)
            .map_or(0, |s| s.delta);
        Some(RunRef {
            start: run.start.strict_add_signed(delta),
            end: run.end.strict_add_signed(delta),
            style: &run.style,
        })
    }

    pub(super) fn partition_end(self, before: impl Fn(usize) -> bool) -> usize {
        let Some(s) = self.shift else {
            return self.base.partition_point(|r| before(r.end));
        };
        let (head, tail) = self.base.split_at(s.first);
        if head.last().is_some_and(|r| !before(r.end)) {
            head.partition_point(|r| before(r.end))
        } else {
            head.len() + tail.partition_point(|r| before(r.end.strict_add_signed(s.delta)))
        }
    }
}
