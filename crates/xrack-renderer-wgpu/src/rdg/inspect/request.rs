//! UI-thread opt-in inspection of one matching window or snapshot.
//! The weak request list owns neither a renderer nor the inspected scene.
use super::{Insights, active, capture};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use xrack_runtime::Node;

struct Slot {
    anchor: String,
    report: RefCell<Option<Insights>>,
}
thread_local! {
    static WAITING:RefCell<Vec<Weak<Slot>>>=const{RefCell::new(Vec::new())};
}

/// Capture the next draw containing a visible element with this ID.
/// Use the renderer thread that prepares the window. Dropping a pending
/// request cancels it. A worker handoff completes asynchronously.
#[must_use]
pub struct CaptureRequest(Rc<Slot>);
impl CaptureRequest {
    pub fn next(anchor: impl Into<String>) -> Self {
        let slot = Rc::new(Slot {
            anchor: anchor.into(),
            report: Default::default(),
        });
        WAITING.with_borrow_mut(|waiting| waiting.push(Rc::downgrade(&slot)));
        Self(slot)
    }
    /// Nonblocking. Return one result after the window worker has
    /// contributed its actual submission. GPU clocks can still be pending.
    pub fn take(&mut self) -> Option<Insights> {
        let mut report = self.0.report.borrow_mut();
        if report.as_ref()?.pending_workers() != 0 {
            return None;
        }
        let mut result = report.take()?;
        result.timings.poll();
        Some(result)
    }
}
impl Drop for CaptureRequest {
    fn drop(&mut self) {
        let id = Rc::as_ptr(&self.0);
        let _ = WAITING.try_with(|all| all.borrow_mut().retain(|w| w.as_ptr() != id));
    }
}

pub(crate) fn requested<T>(scene: &Node, draw: impl FnOnce() -> T) -> T {
    let selected = WAITING.with_borrow_mut(|pending| {
        if pending.is_empty() || active() {
            return None;
        }
        let index = pending.iter().position(|w| {
            w.upgrade().is_some_and(|s| {
                scene
                    .find(&s.anchor)
                    .is_some_and(|node| node.boolean("visible", true))
            })
        })?;
        pending.remove(index).upgrade()
    });
    if let Some(slot) = selected {
        let (result, report) = capture(draw);
        slot.report.replace(Some(report));
        result
    } else {
        draw()
    }
}

#[test]
fn rdg_capture_request_is_one_shot_scoped_and_cancellable() {
    use xrack_runtime::Value;
    let mut request = CaptureRequest::next("picks-this-window");
    let mut window = Node::new("Window", None);
    requested(&window, || assert!(!active()));
    assert!(request.take().is_none());
    let mut anchor = Node::new("Rectangle", Some("picks-this-window".into()));
    anchor.set_property("visible", Value::Bool(false));
    window.children.push(anchor);
    requested(&window, || assert!(!active()));
    window.children[0].set_property("visible", Value::Bool(true));
    requested(&window, || assert!(active()));
    assert!(request.take().is_some());
    assert!(request.take().is_none());
    drop(CaptureRequest::next("picks-this-window"));
    requested(&window, || assert!(!active()));
}
