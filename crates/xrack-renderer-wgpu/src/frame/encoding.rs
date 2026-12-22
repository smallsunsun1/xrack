//! Exclusive CPU-side record times, distinct from GPU timestamps.
//! The scope lives on the recording thread. In particular background
//! compilation never contributes to its thread clock.
use std::cell::Cell;
use web_time::Instant;
pub(crate) const STAGES: usize = 7;
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Phase {
    Other,
    Poll,
    Scene,
    SceneSubmit,
    Ui,
    Encode,
    Submit,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EncodingSample {
    pub wall_ns: [u64; STAGES],
    pub thread_ns: Option<[u64; STAGES]>,
}
impl EncodingSample {
    pub const COLUMNS: &'static str = "other_ns,poll_ns,scene_ns,scene_submit_ns,ui_ns,encode_ns,submit_ns,other_cpu_ns,poll_cpu_ns,scene_cpu_ns,scene_submit_cpu_ns,ui_cpu_ns,encode_cpu_ns,submit_cpu_ns";
}
impl std::fmt::Display for EncodingSample {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, t) in self.wall_ns.iter().enumerate() {
            if i > 0 {
                write!(f, ",")?;
            }
            write!(f, "{t}")?;
        }
        for i in 0..STAGES {
            write!(f, ",")?;
            if let Some(cpu) = &self.thread_ns {
                write!(f, "{}", cpu[i])?;
            }
        }
        Ok(())
    }
}

/// Current thread CPU time, when the host exposes a nanosecond clock.
#[doc(hidden)]
pub fn cpu_time() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn clock_gettime_nsec_np(id: std::ffi::c_uint) -> u64;
        }
        // SAFETY: Darwin's _time.h defines CLOCK_THREAD_CPUTIME_ID as 16.
        // The call takes a scalar, queries only this thread and has no pointers.
        let ns = unsafe { clock_gettime_nsec_np(16) };
        (ns != 0).then_some(ns)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}
#[derive(Clone, Copy)]
struct Clock {
    wall: Instant,
    cpu: Option<u64>,
    phase: Phase,
    sample: EncodingSample,
}
thread_local! {static ACTIVE:Cell<Option<Clock>>=const{Cell::new(None)};}
impl Clock {
    fn advance(&mut self, phase: Phase, wall: Instant, cpu: Option<u64>) -> Phase {
        let slot = self.phase as usize;
        self.sample.wall_ns[slot] += wall.saturating_duration_since(self.wall).as_nanos() as u64;
        match (
            &mut self.sample.thread_ns,
            self.cpu.zip(cpu).and_then(|(a, b)| b.checked_sub(a)),
        ) {
            (Some(times), Some(elapsed)) => times[slot] += elapsed,
            _ => self.sample.thread_ns = None,
        }
        self.wall = wall;
        self.cpu = cpu;
        std::mem::replace(&mut self.phase, phase)
    }
}
struct Restore(Option<Clock>);
impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.set(self.0.take());
    }
}
pub fn measure_encoding<T>(work: impl FnOnce() -> T) -> (T, EncodingSample) {
    let cpu = cpu_time();
    let timer = Clock {
        wall: Instant::now(),
        cpu,
        phase: Phase::Other,
        sample: EncodingSample {
            thread_ns: cpu.map(|_| [0; STAGES]),
            ..Default::default()
        },
    };
    let _restore = Restore(ACTIVE.replace(Some(timer)));
    let result = work();
    let mut clock = ACTIVE.take().unwrap_or(timer);
    clock.advance(Phase::Other, Instant::now(), cpu_time());
    (result, clock.sample)
}
fn switch(phase: Phase) -> Option<Phase> {
    let mut clock = ACTIVE.get()?;
    let previous = clock.advance(phase, Instant::now(), cpu_time());
    ACTIVE.set(Some(clock));
    Some(previous)
}
#[must_use]
pub(crate) struct Span(Option<Phase>);
pub(crate) fn span(phase: Phase) -> Span {
    Span(switch(phase))
}
impl Drop for Span {
    fn drop(&mut self) {
        if let Some(prior) = self.0 {
            switch(prior);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusive_stages_and_unavailable_clocks() {
        let t = Instant::now();
        let mut c = Clock {
            wall: t,
            cpu: Some(11),
            phase: Phase::Other,
            sample: EncodingSample {
                thread_ns: Some([0; STAGES]),
                ..Default::default()
            },
        };
        let mut tick =
            |stage, ns, cpu| c.advance(stage, t + std::time::Duration::from_nanos(ns), Some(cpu));
        tick(Phase::Scene, 5, 14);
        tick(Phase::Submit, 17, 21);
        tick(Phase::Scene, 39, 28);
        tick(Phase::Other, 42, 30);
        assert_eq!(c.sample.wall_ns, [5, 0, 15, 0, 0, 0, 22]);
        assert_eq!(c.sample.thread_ns, Some([3, 0, 9, 0, 0, 0, 7]));
        c.advance(Phase::Ui, t + std::time::Duration::from_nanos(43), None);
        assert!(c.sample.thread_ns.is_none());
        assert_eq!(
            c.sample.to_string().split(',').count(),
            EncodingSample::COLUMNS.split(',').count()
        );
        assert!(span(Phase::Scene).0.is_none());
        let _ = measure_encoding(|| {
            let _ui = span(Phase::Ui);
            let _ = measure_encoding(|| ());
            assert!(matches!(ACTIVE.get().unwrap().phase, Phase::Ui));
        });
        assert!(ACTIVE.get().is_none());
    }
}
