//! Small, application-defined snapshots carried by the mobile OS.

use std::cell::Cell;

pub(crate) const MAX_BYTES: usize = 64 * 1024;
type Save = dyn Fn() -> Result<Option<Vec<u8>>, String>;
type Restore = dyn Fn(&[u8]) -> Result<(), String>;

pub(crate) struct SessionState {
    save: Box<Save>,
    restore: Box<Restore>,
    startup: Cell<bool>,
}

impl SessionState {
    pub(crate) fn new(
        save: impl Fn() -> Result<Option<Vec<u8>>, String> + 'static,
        restore: impl Fn(&[u8]) -> Result<(), String> + 'static,
    ) -> Self {
        Self {
            save: Box::new(save),
            restore: Box::new(restore),
            startup: Cell::new(true),
        }
    }

    pub(crate) fn capture(&self) -> Option<Vec<u8>> {
        match (self.save)() {
            Ok(Some(state)) if state.len() > MAX_BYTES => {
                eprintln!("XRack session state exceeds {MAX_BYTES} bytes.");
                None
            }
            Ok(state) => state,
            Err(error) => {
                eprintln!("XRack could not save session state: {error}");
                None
            }
        }
    }

    pub(crate) fn restore(&self, state: &[u8]) {
        if !self.startup.replace(false) {
            return;
        }
        if state.len() > MAX_BYTES {
            eprintln!("XRack saved session state exceeds {MAX_BYTES} bytes.");
        } else if let Err(error) = (self.restore)(state) {
            eprintln!("XRack could not restore session state: {error}");
        }
    }

    pub(crate) fn defer_open_request<T>(&self, request: T, pending: &mut Vec<T>) -> Option<T> {
        if self.startup.get() {
            pending.push(request);
            None
        } else {
            Some(request)
        }
    }

    pub(crate) fn finish_startup(&self) {
        self.startup.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn accepts_one_startup_snapshot_and_leaves_live_edits_alone() {
        let result = Rc::new(RefCell::new(Vec::new()));
        let observed = result.clone();
        let state = SessionState::new(
            || Ok(Some(b"snapshot".to_vec())),
            move |bytes| {
                observed.borrow_mut().extend_from_slice(bytes);
                Ok(())
            },
        );
        state.restore(b"first");
        state.restore(b"duplicate");
        assert_eq!(*result.borrow(), b"first");
        assert_eq!(state.capture().as_deref(), Some(b"snapshot".as_slice()));

        let unfinished =
            SessionState::new(|| Ok(None), |_| panic!("late restore changed live state"));
        unfinished.finish_startup();
        unfinished.restore(b"late");
    }

    #[test]
    fn launch_requests_wait_for_restore_and_keep_arrival_order() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let observed = events.clone();
        let state = SessionState::new(
            || Ok(None),
            move |_| {
                observed.borrow_mut().push("snapshot");
                Ok(())
            },
        );
        let mut pending = Vec::new();
        assert_eq!(state.defer_open_request("url", &mut pending), None);
        assert_eq!(state.defer_open_request("document", &mut pending), None);
        assert!(events.borrow().is_empty());

        state.restore(b"draft");
        events.borrow_mut().append(&mut pending);
        assert_eq!(*events.borrow(), ["snapshot", "url", "document"]);
        assert_eq!(
            state.defer_open_request("next URL", &mut pending),
            Some("next URL")
        );

        let no_snapshot = SessionState::new(|| Ok(None), |_| Ok(()));
        assert_eq!(no_snapshot.defer_open_request("url", &mut pending), None);
        no_snapshot.finish_startup();
        assert_eq!(pending, ["url"]);
        assert_eq!(
            no_snapshot.defer_open_request("next URL", &mut pending),
            Some("next URL")
        );
    }

    #[test]
    fn enforces_the_snapshot_size_limit_before_dispatching_state() {
        let state = SessionState::new(
            || Ok(Some(vec![0; MAX_BYTES + 1])),
            |_| panic!("oversized snapshot reached the app"),
        );
        assert!(state.capture().is_none());
        state.restore(&vec![0; MAX_BYTES + 1]);
    }
}
