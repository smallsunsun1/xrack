use super::ApplicationStateStore;
use std::{
    io,
    panic::{AssertUnwindSafe, UnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

/// Result of a queued snapshot or removal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateWriteOutcome {
    /// The file operation completed successfully.
    Applied,
    /// A newer change replaced this one before the worker started it.
    Superseded,
}

/// A guarded writer no longer owns the version it read. Reload the key and
/// resolve the conflict before creating a writer for that reviewed version.
#[derive(Debug)]
pub struct StateWriteConflict;

impl StateWriteConflict {
    pub fn is(error: &io::Error) -> bool {
        error.get_ref().is_some_and(|source| source.is::<Self>())
    }
}

impl std::fmt::Display for StateWriteConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The saved state changed in another editor")
    }
}

impl std::error::Error for StateWriteConflict {}

type Completion = Box<dyn FnOnce(io::Result<StateWriteOutcome>) + Send>;

// A client callback must not kill the worker or unwind into another producer.
fn complete(callback: Completion, result: io::Result<StateWriteOutcome>) {
    let _ = catch_unwind(AssertUnwindSafe(|| callback(result)));
}

struct Pending {
    encode: Box<dyn FnOnce() -> io::Result<Option<Vec<u8>>> + Send + UnwindSafe>,
    queued_at: Instant,
    completion: Completion,
}

#[derive(Default)]
struct State {
    pending: Option<Pending>,
    flush: bool,
    closed: bool,
    conflicted: bool,
}

#[derive(Default)]
struct Queue {
    state: Mutex<State>,
    ready: Condvar,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn next(&self, interval: Duration) -> Option<Pending> {
        let mut state = self.lock();
        loop {
            if let Some(change) = &state.pending {
                let remaining = interval.saturating_sub(change.queued_at.elapsed());
                if state.flush || state.closed || remaining.is_zero() {
                    state.flush = false;
                    return state.pending.take();
                }
                state = self
                    .ready
                    .wait_timeout(state, remaining)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            } else if state.closed {
                return None;
            } else {
                state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

/// Serializes background writes to one application state key. Share the
/// writer within an editing session. For independent editors, open a
/// [guarded writer](ApplicationStateStore::guarded_writer) for each one.
pub struct ApplicationStateWriter {
    queue: Arc<Queue>,
}

impl ApplicationStateStore {
    /// Create a writer with one in-flight operation and at most one pending
    /// snapshot. The first pending change starts the interval. Further changes
    /// replace that snapshot without postponing the deadline.
    pub fn writer(&self, key: &str, interval: Duration) -> io::Result<ApplicationStateWriter> {
        self.path(key)?;
        let store = self.clone();
        let key = key.to_owned();
        ApplicationStateWriter::start(interval, move |bytes| {
            match bytes {
                Some(bytes) => store.save(&key, &bytes)?,
                None => {
                    store.remove(&key)?;
                }
            }
            Ok(true)
        })
    }

    /// Coalesce edits against the exact value read at the start of editing.
    /// `None` expects a missing key. Each successful write or removal becomes
    /// the base for the next change, even when its receipt has been dropped.
    /// A mismatch fails outstanding and subsequent changes with
    /// [StateWriteConflict]. Reopen after the user has reviewed the new data.
    pub fn guarded_writer(
        &self,
        key: &str,
        mut expected: Option<Vec<u8>>,
        interval: Duration,
    ) -> io::Result<ApplicationStateWriter> {
        self.path(key)?;
        let store = self.clone();
        let key = key.to_owned();
        ApplicationStateWriter::start(interval, move |bytes| {
            let applied = store.compare_exchange(&key, expected.as_deref(), bytes.as_deref())?;
            if applied {
                expected = bytes;
            }
            Ok(applied)
        })
    }
}

impl ApplicationStateWriter {
    fn start(
        interval: Duration,
        mut write: impl FnMut(Option<Vec<u8>>) -> io::Result<bool> + Send + 'static,
    ) -> io::Result<Self> {
        let queue = Arc::new(Queue::default());
        let worker = queue.clone();
        std::thread::Builder::new()
            .name("xrack-state-writer".into())
            .spawn(move || {
                while let Some(change) = worker.next(interval) {
                    // Neither encoding nor filesystem access holds the producer lock.
                    let result = catch_unwind(change.encode)
                        .map_err(|_| io::Error::other("XRack state encoder panicked"))
                        .and_then(|result| result)
                        .and_then(&mut write);
                    match result {
                        Ok(true) => complete(change.completion, Ok(StateWriteOutcome::Applied)),
                        Err(error) => complete(change.completion, Err(error)),
                        Ok(false) => {
                            // Stop accepting changes before notifying observers.
                            // An observer can reenter stage() or close the writer.
                            let pending = {
                                let mut state = worker.lock();
                                state.conflicted = true;
                                state.pending.take()
                            };
                            complete(change.completion, Err(io::Error::other(StateWriteConflict)));
                            if let Some(change) = pending {
                                complete(
                                    change.completion,
                                    Err(io::Error::other(StateWriteConflict)),
                                );
                            }
                            return;
                        }
                    }
                }
            })?;
        Ok(Self { queue })
    }

    /// Queue a snapshot immediately. `None` removes the key, while an empty
    /// vector saves an empty file. Dropping the returned future only stops
    /// observing the result. It does not cancel the change.
    pub fn stage(
        &self,
        bytes: Option<Vec<u8>>,
    ) -> impl Future<Output = io::Result<StateWriteOutcome>> + Send + use<> {
        self.stage_with(move || Ok(bytes))
    }

    /// Encode captured data on the worker. If the change is superseded while
    /// pending, its encoder never runs. Capture only owned, thread-safe data.
    pub fn stage_with<F>(
        &self,
        encode: F,
    ) -> impl Future<Output = io::Result<StateWriteOutcome>> + Send + use<F>
    where
        F: FnOnce() -> io::Result<Option<Vec<u8>>> + Send + UnwindSafe + 'static,
    {
        let (result, receiver) = oneshot::channel();
        self.enqueue(
            encode,
            Box::new(move |outcome| {
                let _ = result.send(outcome);
            }),
        );
        async move { receiver.await.map_err(io::Error::other)? }
    }

    /// Submit a snapshot for native async hosts. The callback runs once, on
    /// the worker or inline for superseded changes and already conflicted writers.
    /// It runs outside the queue lock. Dispatch UI work to the UI thread.
    pub fn stage_with_completion(
        &self,
        bytes: Option<Vec<u8>>,
        completion: impl FnOnce(io::Result<StateWriteOutcome>) + Send + 'static,
    ) {
        self.enqueue(move || Ok(bytes), Box::new(completion));
    }

    fn enqueue(
        &self,
        encode: impl FnOnce() -> io::Result<Option<Vec<u8>>> + Send + UnwindSafe + 'static,
        completion: Completion,
    ) {
        let previous = {
            let mut state = self.queue.lock();
            if state.conflicted {
                drop(state);
                complete(completion, Err(io::Error::other(StateWriteConflict)));
                return;
            }
            let queued_at = state
                .pending
                .as_ref()
                .map_or_else(Instant::now, |p| p.queued_at);
            state.pending.replace(Pending {
                encode: Box::new(encode),
                queued_at,
                completion,
            })
        };
        if let Some(previous) = previous {
            complete(previous.completion, Ok(StateWriteOutcome::Superseded));
        } else {
            self.queue.ready.notify_one();
        }
    }

    /// Bypass the remaining delay, for example when leaving the foreground.
    /// This does not block the UI. Await the staged change for confirmation.
    pub fn request_flush(&self) {
        let mut state = self.queue.lock();
        if state.pending.is_some() {
            state.flush = true;
            self.queue.ready.notify_one();
        }
    }
}

impl Drop for ApplicationStateWriter {
    fn drop(&mut self) {
        self.queue.lock().closed = true;
        self.queue.ready.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pollster::block_on;
    use std::sync::mpsc;

    #[test]
    fn guarded_writer_tracks_its_commits_without_using_the_receipt_as_a_baseline() -> io::Result<()>
    {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        let delay = Duration::from_secs(60);
        let writer = store.guarded_writer("note", None, delay)?;
        let stale = writer.stage_with(|| panic!("superseded input was encoded"));
        let first = writer.stage(Some(vec![]));
        writer.request_flush();
        assert_eq!(block_on(stale)?, StateWriteOutcome::Superseded);
        assert_eq!(block_on(first)?, StateWriteOutcome::Applied);
        assert_eq!(store.load("note")?, Some(vec![]));

        let (started, ready) = mpsc::channel();
        let (send, wait) = mpsc::channel();
        drop(writer.stage_with(move || {
            started.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            Ok(Some(vec![1]))
        }));
        writer.request_flush();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let erase = writer.stage(None);
        writer.request_flush();
        send.send(()).unwrap();
        assert_eq!(block_on(erase)?, StateWriteOutcome::Applied);
        assert_eq!(store.load("note")?, None);
        let create = writer.stage(Some(vec![2]));
        drop(writer);
        assert_eq!(block_on(create)?, StateWriteOutcome::Applied);
        assert_eq!(store.load("note")?, Some(vec![2]));
        Ok(())
    }

    #[test]
    fn conflict_stops_queued_deletion_and_reentrant_writes_even_if_bytes_change_back()
    -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        store.save("note", b"base")?;
        let writer = Arc::new(store.guarded_writer("note", store.load("note")?, Duration::ZERO)?);
        let (started, ready) = mpsc::channel();
        let (send, wait) = mpsc::channel();
        let change = writer.stage_with(move || {
            started.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            Ok(Some(b"mine".to_vec()))
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = writer.clone();
        writer.stage_with_completion(None, move |result| {
            let nested = block_on(handle.stage(Some(b"again".to_vec())));
            tx.send((result, nested)).unwrap();
        });
        store.save("note", b"other")?;
        writer.request_flush();
        send.send(()).unwrap();
        let (pending, nested) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        for result in [block_on(change), pending, nested] {
            assert!(StateWriteConflict::is(&result.unwrap_err()));
        }
        assert_eq!(store.load("note")?.as_deref(), Some(b"other".as_slice()));
        store.save("note", b"base")?;
        let late = writer.stage_with(|| panic!("a conflicted writer must not encode"));
        drop(writer);
        assert!(StateWriteConflict::is(&block_on(late).unwrap_err()));
        let fresh = store.guarded_writer("note", store.load("note")?, Duration::ZERO)?;
        assert_eq!(
            block_on(fresh.stage(Some(vec![9])))?,
            StateWriteOutcome::Applied
        );
        assert_eq!(store.load("note")?, Some(vec![9]));
        Ok(())
    }

    #[test]
    fn a_failed_encode_or_io_does_not_advance_or_poison_the_expected_value() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        let writer = store.guarded_writer("note", None, Duration::ZERO)?;
        let failed = block_on(writer.stage_with(|| Err(io::ErrorKind::InvalidData.into())));
        assert!(!StateWriteConflict::is(&failed.unwrap_err()));
        std::fs::write(&store.directory, b"blocked")?;
        let failed = block_on(writer.stage(Some(vec![1])));
        assert!(!StateWriteConflict::is(&failed.unwrap_err()));
        std::fs::remove_file(&store.directory)?;
        assert_eq!(
            block_on(writer.stage(Some(vec![2])))?,
            StateWriteOutcome::Applied
        );
        store.remove("note")?;
        let last = writer.stage(Some(vec![3]));
        drop(writer);
        assert!(StateWriteConflict::is(&block_on(last).unwrap_err()));
        assert_eq!(store.load("note")?, None);
        Ok(())
    }

    #[test]
    fn snapshots_coalesce_and_deleting_cannot_resurrect_an_older_snapshot() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        assert!(store.writer("", Duration::ZERO).is_err());
        let writer = store.writer("draft", Duration::from_secs(3600))?;
        let first = writer.stage_with(|| panic!("obsolete edit was encoded"));
        let second = writer.stage(Some(b"new".to_vec()));
        assert_eq!(block_on(first)?, StateWriteOutcome::Superseded);
        assert_eq!(store.load("draft")?, None);
        writer.request_flush();
        assert_eq!(block_on(second)?, StateWriteOutcome::Applied);
        assert_eq!(store.load("draft")?.as_deref(), Some(b"new".as_slice()));
        let stale = writer.stage(Some(b"stale".to_vec()));
        let erase = writer.stage(None);
        drop(writer);
        assert_eq!(block_on(stale)?, StateWriteOutcome::Superseded);
        assert_eq!(block_on(erase)?, StateWriteOutcome::Applied);
        assert_eq!(store.load("draft")?, None);
        Ok(())
    }

    #[test]
    fn an_in_flight_write_is_followed_by_only_the_latest_change() -> io::Result<()> {
        let (started, read) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let writer = ApplicationStateWriter::start(Duration::ZERO, move |bytes| {
            let saving = bytes.is_some();
            started.send(bytes).unwrap();
            if saving {
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            Ok(true)
        })?;
        drop(writer.stage(Some(vec![1])));
        assert_eq!(
            read.recv_timeout(Duration::from_secs(5)).unwrap(),
            Some(vec![1])
        );
        let edit = writer.stage(Some(vec![2]));
        let erase = writer.stage(None);
        assert_eq!(block_on(edit)?, StateWriteOutcome::Superseded);
        release.send(()).unwrap();
        assert_eq!(block_on(erase)?, StateWriteOutcome::Applied);
        assert_eq!(read.try_recv().unwrap(), None);
        Ok(())
    }

    #[test]
    fn native_completion_can_flush_the_replacing_future_without_deadlocking() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        let writer = Arc::new(store.writer("draft", Duration::from_secs(60))?);
        let (tx, rx) = mpsc::channel();
        let current = Arc::downgrade(&writer);
        writer.stage_with_completion(Some(vec![1]), move |result| {
            current.upgrade().unwrap().request_flush();
            tx.send(result).unwrap();
        });
        let replace = writer.stage(Some(vec![2]));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap()?,
            StateWriteOutcome::Superseded
        );
        assert_eq!(block_on(replace)?, StateWriteOutcome::Applied);
        let (tx, rx) = mpsc::channel();
        writer.stage_with_completion(None, move |result| tx.send(result).unwrap());
        drop(writer);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap()?,
            StateWriteOutcome::Applied
        );
        assert!(rx.recv().is_err());
        assert_eq!(store.load("draft")?, None);
        Ok(())
    }

    #[test]
    fn encoder_failure_preserves_the_last_snapshot_and_allows_retry() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        store.save("draft", b"old")?;
        let writer = store.writer("draft", Duration::ZERO)?;
        let failed = writer.stage_with(|| Err(io::ErrorKind::InvalidData.into()));
        assert_eq!(
            block_on(failed).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(store.load("draft")?, Some(b"old".to_vec()));
        let producer = std::thread::current().id();
        let next = writer.stage_with(move || {
            assert_ne!(producer, std::thread::current().id());
            Ok(Some(b"new".to_vec()))
        });
        assert_eq!(block_on(next)?, StateWriteOutcome::Applied);
        assert_eq!(store.load("draft")?, Some(b"new".to_vec()));
        Ok(())
    }

    #[test]
    fn failed_write_does_not_kill_the_worker() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let store = ApplicationStateStore::new(root.path());
        let writer = store.writer("note", Duration::from_millis(5))?;
        std::fs::write(&store.directory, b"not a directory")?;
        assert!(block_on(writer.stage(Some(vec![1]))).is_err());
        std::fs::remove_file(&store.directory)?;
        assert_eq!(
            block_on(writer.stage(Some(Vec::new())))?,
            StateWriteOutcome::Applied
        );
        assert_eq!(store.load("note")?, Some(Vec::new()));
        Ok(())
    }
}
