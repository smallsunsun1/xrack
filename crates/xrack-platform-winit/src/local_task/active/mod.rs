//! UI work scoped to the active periods of a mobile window.
use super::{LocalExecutor, LocalTask};
#[cfg(test)]
mod tests;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    pin::Pin,
    rc::{Rc, Weak},
};

type Start = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = ()>>>>;

struct Registration {
    start: Start,
    running: Option<LocalTask<()>>,
}

impl Registration {
    fn start(&mut self, executor: &LocalExecutor) -> Result<(), String> {
        let start = self.start.clone();
        // Construct user work on the next executor turn, outside the registry borrow.
        self.running = Some(
            executor
                .spawn(async move { start().await })
                .map_err(|e| e.to_string())?,
        );
        Ok(())
    }
}

/// Cancels future activations as well as the current run. Like a LocalTask,
/// dropping the handle leaves work registered until its window closes.
pub struct ForegroundTask {
    owner: Weak<ActiveTasks>,
    window: u64,
    id: u64,
}

impl ForegroundTask {
    /// Stop this registration permanently. Safe to call more than once.
    pub fn abort(&self) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let removed = owner
            .windows
            .borrow_mut()
            .get_mut(&self.window)
            .and_then(|tasks| tasks.remove(&self.id));
        if let Some(registration) = removed {
            owner.stop(registration.running);
        }
    }
}

pub(crate) struct ActiveTasks {
    executor: Weak<LocalExecutor>,
    active: Cell<bool>,
    next: Cell<u64>,
    windows: RefCell<BTreeMap<u64, BTreeMap<u64, Registration>>>,
}

impl ActiveTasks {
    pub(crate) fn new(executor: &Rc<LocalExecutor>) -> Rc<Self> {
        Rc::new(Self {
            executor: Rc::downgrade(executor),
            active: Cell::new(false),
            next: Cell::new(0),
            windows: RefCell::default(),
        })
    }

    pub(crate) fn open(&self, window: u64) {
        self.windows.borrow_mut().entry(window).or_default();
    }

    pub(crate) fn register<F: Future<Output = ()> + 'static>(
        self: &Rc<Self>,
        window: u64,
        start: impl Fn() -> F + 'static,
    ) -> Result<ForegroundTask, String> {
        let executor = self
            .executor
            .upgrade()
            .filter(|e| !e.closed.get())
            .ok_or("the XRack desktop is closed")?;
        let id = self.next.get();
        self.next
            .set(id.checked_add(1).ok_or("foreground task IDs exhausted")?);
        let mut registration = Registration {
            start: Rc::new(move || Box::pin(start())),
            running: None,
        };
        let mut windows = self.windows.borrow_mut();
        let tasks = windows
            .get_mut(&window)
            .ok_or("the XRack window is closed")?;
        if self.active.get() {
            registration.start(&executor)?;
        }
        tasks.insert(id, registration);
        Ok(ForegroundTask {
            owner: Rc::downgrade(self),
            window,
            id,
        })
    }

    pub(crate) fn set_active(&self, active: bool) {
        if self.active.replace(active) == active {
            return;
        }
        let Some(executor) = self.executor.upgrade() else {
            return;
        };
        let mut stopped = Vec::new();
        for tasks in self.windows.borrow_mut().values_mut() {
            for registration in tasks.values_mut() {
                if active {
                    // Spawning can only fail after executor shutdown.
                    let _ = registration.start(&executor);
                } else if let Some(task) = registration.running.take() {
                    stopped.push(task);
                }
            }
        }
        self.stop(stopped);
    }

    pub(crate) fn close_window(&self, window: u64) {
        let removed = self.windows.borrow_mut().remove(&window);
        if let Some(tasks) = removed {
            self.stop(tasks.into_values().filter_map(|task| task.running));
        }
    }

    fn stop(&self, tasks: impl IntoIterator<Item = LocalTask<()>>) {
        let Some(executor) = self.executor.upgrade() else {
            return;
        };
        // A backgrounded host may stop polling immediately. Drop idle futures
        // now, outside both borrows, so resources are released before suspension.
        // A task aborting itself is on the poll stack and sees the flag on return.
        for task in tasks {
            task.cancelled.set(true);
            let stopped = executor.tasks.borrow_mut().remove(&task.wake.id);
            drop(stopped);
        }
    }
}
