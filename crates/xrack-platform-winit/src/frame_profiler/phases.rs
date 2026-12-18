//! Exclusive host intervals between consecutive window submissions. Only
//! instantiated when streaming. All times belong to the window thread.
use std::{
    cell::RefCell,
    io::{self, Write},
    rc::Rc,
    time::Instant,
};
use xrack_renderer_wgpu::thread_cpu_time_ns;

macro_rules! phases {
    ($($stage:ident => $name:literal),+) => {
        #[derive(Clone, Copy)]
        pub(crate) enum Phase { $($stage),+ }
        const NAMES: &[&str]=&[$($name),+];
    }
}
phases! {
    Events=>"events", Tick=>"tick", Redraw=>"redraw", Gate=>"gate", Callback=>"callback",
    Refresh=>"refresh", Drawable=>"drawable", Acquire=>"acquire", EncodeSetup=>"encode_setup",
    Encode=>"encode", Present=>"present", Tail=>"tail"
}
const N: usize = NAMES.len();

#[derive(Default)]
pub(super) struct Intervals {
    wall: [u64; N],
    cpu: Option<[u64; N]>,
}
impl Intervals {
    pub(super) fn header(out: &mut impl Write) -> io::Result<()> {
        write!(out, "frame,time_us")?;
        for suffix in ["_ns", "_cpu_ns"] {
            for name in NAMES {
                write!(out, ",{name}{suffix}")?;
            }
        }
        writeln!(out)
    }
    pub(super) fn write(&self, out: &mut impl Write, frame: u64, at: u64) -> io::Result<()> {
        write!(out, "{frame},{at}")?;
        for t in self.wall {
            write!(out, ",{t}")?;
        }
        for i in 0..N {
            write!(out, ",")?;
            if let Some(cpu) = &self.cpu {
                write!(out, "{}", cpu[i])?;
            }
        }
        writeln!(out)
    }
}

struct Timeline {
    start: Instant,
    cpu: Option<u64>,
    phase: Phase,
    totals: Intervals,
}
impl Timeline {
    fn switch(&mut self, phase: Phase, at: Instant, cpu: Option<u64>) -> Phase {
        let old = std::mem::replace(&mut self.phase, phase);
        let slot = old as usize;
        self.totals.wall[slot] += at.saturating_duration_since(self.start).as_nanos() as u64;
        if let Some(delta) = self.cpu.zip(cpu).and_then(|(a, b)| b.checked_sub(a)) {
            if let Some(totals) = &mut self.totals.cpu {
                totals[slot] += delta;
            }
        } else {
            self.totals.cpu = None;
        }
        self.start = at;
        self.cpu = cpu;
        old
    }
    fn finish(&mut self, at: Instant, cpu: Option<u64>) -> Intervals {
        self.switch(Phase::Tail, at, cpu);
        std::mem::replace(
            &mut self.totals,
            Intervals {
                cpu: cpu.map(|_| [0; N]),
                ..Default::default()
            },
        )
    }
}
#[derive(Clone)]
pub(super) struct Clock(Rc<RefCell<Timeline>>);
impl Clock {
    pub(super) fn new(at: Instant) -> Self {
        let cpu = thread_cpu_time_ns();
        Self(Rc::new(RefCell::new(Timeline {
            start: at,
            cpu,
            phase: Phase::Events,
            totals: Intervals {
                cpu: cpu.map(|_| [0; N]),
                ..Default::default()
            },
        })))
    }
    pub(super) fn finish(&self, at: Instant) -> Intervals {
        self.0.borrow_mut().finish(at, thread_cpu_time_ns())
    }
    fn begin(&self, phase: Phase) -> Span {
        let prior = self
            .0
            .borrow_mut()
            .switch(phase, Instant::now(), thread_cpu_time_ns());
        Span {
            clock: self.clone(),
            prior,
        }
    }
}
pub(crate) struct Span {
    clock: Clock,
    prior: Phase,
}
impl Span {
    pub(crate) fn next(&mut self, phase: Phase) {
        self.clock
            .0
            .borrow_mut()
            .switch(phase, Instant::now(), thread_cpu_time_ns());
    }
    pub(crate) fn resume_in(&mut self, phase: Phase) {
        self.prior = phase;
    }
}
impl Drop for Span {
    fn drop(&mut self) {
        self.next(self.prior);
    }
}
impl super::WindowProfiler {
    pub(crate) fn phase(&self, phase: Phase) -> Option<Span> {
        Some(self.phases.as_ref()?.begin(phase))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intervals_are_exclusive_across_nested_work_and_submissions() {
        let t = Instant::now();
        let at = |n| t + std::time::Duration::from_nanos(n);
        let mut clock = Timeline {
            start: t,
            cpu: Some(20),
            phase: Phase::Events,
            totals: Intervals {
                cpu: Some([0; N]),
                ..Default::default()
            },
        };
        clock.switch(Phase::Callback, at(5), Some(21));
        let prior = clock.switch(Phase::Refresh, at(15), Some(30));
        clock.switch(prior, at(25), Some(35));
        let first = clock.finish(at(29), Some(36));
        assert_eq!(first.wall.iter().sum::<u64>(), 29);
        assert_eq!(first.wall[Phase::Callback as usize], 14);
        assert_eq!(first.cpu.unwrap().iter().sum::<u64>(), 16);
        clock.switch(Phase::Events, at(31), None);
        let second = clock.finish(at(40), Some(40));
        assert_eq!(second.wall[Phase::Tail as usize], 2);
        assert_eq!(second.wall.iter().sum::<u64>(), 11);
        assert!(second.cpu.is_none());
    }
}
