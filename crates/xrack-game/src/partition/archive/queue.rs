//! Snapshot capture stays on the owning ECS thread. A single Tokio blocking
//! worker encodes and publishes these snapshots in order. At most one newer
//! snapshot waits behind an active write. A later save covers all dirty IDs.
use super::{Journal, Registry, World, WorldPartition, invalid};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::{runtime::Handle, sync::oneshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveResult {
    Published { tick: u64, bytes: usize },
    Superseded { tick: u64, by: u64 },
}
#[must_use = "await finish() before closing the game's runtime"]
pub struct PendingSave(oneshot::Receiver<io::Result<SaveResult>>);
impl PendingSave {
    pub async fn finish(self) -> io::Result<SaveResult> {
        self.0
            .await
            .map_err(|_| io::Error::other("world writer stopped"))?
    }
}
struct Write {
    journal: Journal,
    reply: oneshot::Sender<io::Result<SaveResult>>,
}
#[derive(Default)]
struct State {
    running: bool,
    latest: u64,
    pending: Option<Write>,
}
struct Destination {
    path: PathBuf,
    source: String,
    state: Mutex<State>,
}
// Tokio can discard a blocking job that has not started at shutdown. Own
// the notification guard before scheduling, including that cancellation path.
struct Writer {
    target: Arc<Destination>,
    armed: bool,
}
impl Writer {
    fn drain(mut self) {
        loop {
            let job = {
                let Ok(mut queue) = self.target.state.lock() else {
                    return;
                };
                let Some(job) = queue.pending.take() else {
                    queue.running = false;
                    self.armed = false;
                    return;
                };
                job
            };
            let result =
                job.journal
                    .write(&self.target.path, true)
                    .map(|bytes| SaveResult::Published {
                        tick: job.journal.tick,
                        bytes,
                    });
            let _ = job.reply.send(result);
        }
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        if self.armed {
            let mut queue = self
                .target
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            queue.running = false;
            let pending = queue.pending.take();
            drop(queue);
            // Dropping the sender also completes a waiter on another runtime.
            drop(pending);
        }
    }
}
/// Retain one queue per save slot. Clones share ordering and backpressure.
#[derive(Clone)]
pub struct JournalQueue {
    target: Arc<Destination>,
    runtime: Handle,
}
impl JournalQueue {
    pub fn new(
        path: impl AsRef<Path>,
        baseline: &WorldPartition,
        runtime: &Handle,
    ) -> io::Result<Self> {
        if baseline.source.is_empty() || path.as_ref().file_name().is_none() {
            return Err(invalid("invalid world slot"));
        }
        Ok(Self {
            target: Arc::new(Destination {
                path: path.as_ref().into(),
                source: baseline.source.clone(),
                state: Mutex::default(),
            }),
            runtime: runtime.clone(),
        })
    }
    pub fn submit(
        &self,
        partition: &mut WorldPartition,
        w: &mut World,
        reg: &Registry,
    ) -> io::Result<PendingSave> {
        if self.target.source != partition.source {
            return Err(invalid("wrong world save slot"));
        }
        let journal = partition.capture_journal(w, reg)?;
        let (reply, done) = oneshot::channel();
        let mut queue = self
            .target
            .state
            .lock()
            .map_err(|_| invalid("world writer failed"))?;
        let tick = journal.tick;
        if queue.latest > tick {
            return Err(invalid("stale world checkpoint"));
        }
        queue.latest = tick;
        if let Some(old) = queue.pending.replace(Write { journal, reply }) {
            let _ = old.reply.send(Ok(SaveResult::Superseded {
                tick: old.journal.tick,
                by: tick,
            }));
        }
        if !queue.running {
            queue.running = true;
            drop(queue);
            let writer = Writer {
                target: Arc::clone(&self.target),
                armed: true,
            };
            self.runtime.spawn_blocking(move || writer.drain());
        }
        Ok(PendingSave(done))
    }
    /// Load the most recently committed file into an independent catalog.
    /// Await the pending save first to require a particular simulation tick.
    pub async fn restore(
        &self,
        baseline: WorldPartition,
        registry: Registry,
    ) -> io::Result<WorldPartition> {
        if self.target.source != baseline.source {
            return Err(invalid("wrong world save slot"));
        }
        let target = Arc::clone(&self.target);
        self.runtime
            .spawn_blocking(move || {
                let bytes = super::read(&target.path)?;
                baseline.restore(&registry, &bytes)
            })
            .await
            .map_err(io::Error::other)?
    }
}
