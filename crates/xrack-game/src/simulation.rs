//! A dedicated fixed-step owner. Both the simulation and any non-Send ECS
//! state are constructed on the worker. Only commands and snapshots cross it.
use std::{io, num::NonZeroUsize, sync::mpsc, thread};

/// Rejected inputs remain owned by the producer, so it can retry a full queue.
#[derive(Debug, PartialEq, Eq)]
pub enum SubmitError<I> {
    Full(I),
    Closed(I),
}

pub struct SimulationThread<I, S> {
    input: Option<mpsc::Sender<I>>,
    output: mpsc::Receiver<S>,
    worker: Option<thread::JoinHandle<()>>,
    outstanding: usize,
    limit: usize,
}

impl<I: Send + 'static, S: Send + 'static> SimulationThread<I, S> {
    /// Each accepted input executes exactly one step. The limit covers both
    /// queued inputs and unread snapshots. No UI or GPU resource crosses it.
    pub fn spawn<F: FnMut(I) -> S + 'static>(
        limit: NonZeroUsize,
        create: impl FnOnce() -> io::Result<F> + Send + 'static,
    ) -> io::Result<Self> {
        let (input, requests) = mpsc::channel();
        let (results, output) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("xrack-simulation".into())
            .spawn(move || {
                let mut step = match create() {
                    Ok(step) => step,
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while let Ok(request) = requests.recv() {
                    if results.send(step(request)).is_err() {
                        break;
                    }
                }
            })?;
        started
            .recv()
            .map_err(|_| io::Error::other("simulation exited during startup"))??;
        Ok(Self {
            input: Some(input),
            output,
            worker: Some(worker),
            outstanding: 0,
            limit: limit.get(),
        })
    }
    pub fn outstanding(&self) -> usize {
        self.outstanding
    }
    pub fn try_step(&mut self, input: I) -> Result<(), SubmitError<I>> {
        let Some(send) = self.input.as_ref() else {
            return Err(SubmitError::Closed(input));
        };
        if self.outstanding == self.limit {
            return Err(SubmitError::Full(input));
        }
        send.send(input).map_err(|e| SubmitError::Closed(e.0))?;
        self.outstanding += 1;
        Ok(())
    }
    /// Poll on a display tick. Keep rendering the last snapshot if not ready.
    pub fn poll(&mut self) -> Result<Option<S>, mpsc::TryRecvError> {
        match self.output.try_recv() {
            Ok(value) => {
                self.outstanding -= 1;
                Ok(Some(value))
            }
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// Blocking variant for replay and headless validation.
    pub fn receive(&mut self) -> Result<S, mpsc::RecvError> {
        if self.outstanding == 0 {
            return Err(mpsc::RecvError);
        }
        let value = self.output.recv()?;
        self.outstanding -= 1;
        Ok(value)
    }
    /// Finish accepted commands in order. Snapshots can still be drained.
    pub fn finish(&mut self) -> thread::Result<()> {
        self.input.take();
        self.worker.take().map_or(Ok(()), |worker| worker.join())
    }
}

impl<I, S> Drop for SimulationThread<I, S> {
    fn drop(&mut self) {
        self.input.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_owner_runs_locally_and_drains_in_order() {
        let mut sim = SimulationThread::spawn(NonZeroUsize::new(2).unwrap(), || {
            let state = std::rc::Rc::new(std::cell::Cell::new(0));
            Ok(move |delta: i32| {
                state.set(state.get() + delta);
                (state.get(), thread::current().id())
            })
        })
        .unwrap();
        sim.try_step(2).unwrap();
        sim.try_step(5).unwrap();
        assert_eq!(sim.try_step(9), Err(SubmitError::Full(9)));
        sim.finish().unwrap();
        let (v, id) = sim.receive().unwrap();
        assert_eq!(v, 2);
        assert_ne!(id, thread::current().id());
        assert_eq!(sim.poll().unwrap(), Some((7, id)));
        assert_eq!(sim.outstanding(), 0);
        assert_eq!(sim.try_step(1), Err(SubmitError::Closed(1)));
    }
    #[test]
    fn reports_startup_failure() {
        let fail = SimulationThread::<(), ()>::spawn::<fn(())>(NonZeroUsize::MIN, || {
            Err(io::Error::other("offline"))
        });
        assert_eq!(fail.err().unwrap().to_string(), "offline");
    }
}
