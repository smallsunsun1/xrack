//! Synchronous UI-thread attribution for an opt-in embedded display callback.
//! Nested spans pause the outer timer: layout does not also count as scene work.
use std::cell::Cell;
use web_time::Instant;

#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Phase {
    Scene,
    Layout,
    Acquire,
    Paint,
    Encode,
    Submit,
    Present,
    Bridge,
}

#[derive(Clone, Copy)]
struct Clock {
    phases: [u64; 8],
    phase: Phase,
    since: Instant,
}

thread_local! {
    static ACTIVE: Cell<Option<Clock>> = const { Cell::new(None) };
}

impl Clock {
    fn switch(&mut self, to: Phase, now: Instant) -> Phase {
        let nanos = now
            .duration_since(self.since)
            .as_nanos()
            .min(u64::MAX as u128) as u64;
        let duration = &mut self.phases[self.phase as usize];
        *duration = duration.saturating_add(nanos);
        self.since = now;
        std::mem::replace(&mut self.phase, to)
    }
}

struct Restore(Option<Clock>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.set(self.0.take());
    }
}

/// Wall time on the calling thread in nanoseconds, in Phase order. Calling
/// present is asynchronous and does not establish when the screen changed.
#[doc(hidden)]
pub fn measure_embedded_frame<T>(draw: impl FnOnce() -> T) -> (T, [u64; 8]) {
    let _restore = Restore(ACTIVE.replace(Some(Clock {
        phases: [0; 8],
        phase: Phase::Bridge,
        since: Instant::now(),
    })));
    let result = draw();
    let times = ACTIVE
        .take()
        .map(|mut clock| {
            clock.switch(Phase::Bridge, Instant::now());
            clock.phases
        })
        .unwrap_or_default();
    (result, times)
}

#[must_use]
pub(crate) struct Span(Option<Phase>);

#[inline]
pub(crate) fn span(phase: Phase) -> Span {
    Span(switch(phase))
}

fn switch(to: Phase) -> Option<Phase> {
    let mut clock = ACTIVE.get()?;
    let previous = clock.switch(to, Instant::now());
    ACTIVE.set(Some(clock));
    Some(previous)
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            switch(previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn nested_phases_charge_exactly_one_bucket() {
        let start = Instant::now();
        let mut clock = Clock {
            since: start,
            phase: Phase::Scene,
            phases: [0; 8],
        };
        for (phase, time) in [
            (Phase::Layout, 12),
            (Phase::Scene, 37),
            (Phase::Acquire, 40),
            (Phase::Paint, 48),
        ] {
            clock.switch(phase, start + Duration::from_nanos(time));
        }
        assert_eq!(clock.phases, [15, 25, 8, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn profiles_are_scoped_and_reentrant() {
        assert!(span(Phase::Paint).0.is_none());
        let (inner, outside) = measure_embedded_frame(|| {
            let _frame = span(Phase::Scene);
            let (_, inner) = measure_embedded_frame(|| {
                let _draw = span(Phase::Submit);
                std::thread::sleep(Duration::from_millis(1));
            });
            inner
        });
        assert!(inner[Phase::Submit as usize] > 0);
        assert_eq!(outside[Phase::Submit as usize], 0);
        assert!(ACTIVE.get().is_none());
    }
}
