use super::*;
use std::{future::pending, task::Poll};

struct Guard(Rc<Cell<u32>>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn reactivation_discards_pending_io_and_stale_wakes_before_the_next_poll() -> Result<(), String> {
    let executor = LocalExecutor::new(|| {});
    let tasks = ActiveTasks::new(&executor);
    tasks.open(5);
    let (starts, stops) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let wakers = Rc::new(RefCell::new(Vec::new()));
    let handle = tasks.register(5, {
        let starts = starts.clone();
        let stops = stops.clone();
        let wakers = wakers.clone();
        move || {
            starts.set(starts.get() + 1);
            let guard = Guard(stops.clone());
            let wakers = wakers.clone();
            async move {
                let _guard = guard;
                std::future::poll_fn(|cx| {
                    wakers.borrow_mut().push(cx.waker().clone());
                    Poll::<()>::Pending
                })
                .await;
            }
        }
    })?;
    assert!(!executor.poll_ready());
    tasks.set_active(true);
    tasks.set_active(false);
    executor.poll_ready();
    assert_eq!(starts.get(), 0);
    tasks.set_active(true);
    tasks.set_active(true);
    assert!(executor.poll_ready());
    assert_eq!((starts.get(), stops.get()), (1, 0));
    tasks.set_active(false);
    assert_eq!(stops.get(), 1);
    tasks.set_active(true);
    wakers.borrow()[0].wake_by_ref();
    assert!(executor.poll_ready());
    assert_eq!((starts.get(), wakers.borrow().len()), (2, 2));
    handle.abort();
    handle.abort();
    assert_eq!(stops.get(), 2);
    tasks.set_active(false);
    tasks.set_active(true);
    assert!(!executor.poll_ready());
    Ok(())
}

#[test]
fn windows_are_independent_and_completed_work_waits_for_the_next_activation() -> Result<(), String>
{
    let executor = LocalExecutor::new(|| {});
    let tasks = ActiveTasks::new(&executor);
    tasks.open(1);
    tasks.open(2);
    tasks.set_active(true);
    let completed = Rc::new(Cell::new(0));
    for window in [1, 1, 2] {
        let count = completed.clone();
        tasks.register(window, move || {
            count.set(count.get() + 1);
            std::future::ready(())
        })?;
    }
    assert!(executor.poll_ready());
    assert_eq!(completed.get(), 3);
    tasks.set_active(true);
    assert!(!executor.poll_ready());
    let stops = Rc::new(Cell::new(0));
    let counter = stops.clone();
    tasks.register(1, move || {
        let guard = Guard(counter.clone());
        async move {
            let _guard = guard;
            pending::<()>().await;
        }
    })?;
    executor.poll_ready();
    tasks.close_window(1);
    assert_eq!(stops.get(), 1);
    assert!(tasks.register(1, pending).is_err());
    tasks.set_active(false);
    tasks.set_active(true);
    executor.poll_ready();
    assert_eq!(completed.get(), 4);
    executor.close();
    assert!(tasks.register(2, pending).is_err());
    Ok(())
}

#[test]
fn work_can_cancel_itself_without_rescheduling_or_reborrowing_the_executor() -> Result<(), String> {
    let executor = LocalExecutor::new(|| {});
    let tasks = ActiveTasks::new(&executor);
    tasks.open(1);
    let handle = Rc::new(RefCell::new(None::<ForegroundTask>));
    let owner = handle.clone();
    let work = tasks.register(1, move || {
        let owner = owner.clone();
        async move {
            owner.borrow().as_ref().unwrap().abort();
            pending::<()>().await;
        }
    })?;
    handle.replace(Some(work));
    tasks.set_active(true);
    assert!(executor.poll_ready());
    assert!(executor.tasks.borrow().is_empty());
    tasks.set_active(false);
    tasks.set_active(true);
    assert!(!executor.poll_ready());
    Ok(())
}
