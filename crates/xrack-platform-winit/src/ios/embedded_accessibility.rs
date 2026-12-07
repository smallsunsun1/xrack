use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};
use accesskit_ios::SubclassingAdapter;
use std::{cell::RefCell, collections::VecDeque, ffi::c_void, ptr::NonNull, rc::Rc};

struct State {
    tree: RefCell<Option<TreeUpdate>>,
    actions: RefCell<VecDeque<ActionRequest>>,
    wake: Box<dyn Fn()>,
}

#[derive(Clone)]
struct Handler(Rc<State>);

impl ActivationHandler for Handler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let tree = self.0.tree.borrow().clone();
        if tree.is_none() {
            (self.0.wake)()
        }
        tree
    }
}

impl ActionHandler for Handler {
    fn do_action(&mut self, request: ActionRequest) {
        self.0.actions.borrow_mut().push_back(request);
        (self.0.wake)();
    }
}

impl DeactivationHandler for Handler {
    fn deactivate_accessibility(&mut self) {
        self.0.actions.borrow_mut().clear();
    }
}

pub(crate) struct EmbeddedAdapter {
    adapter: SubclassingAdapter,
    state: Rc<State>,
}

impl EmbeddedAdapter {
    /// # Safety
    /// `host` must be a valid UIKit view on the main thread, with no existing adapter.
    pub(crate) unsafe fn new(host: NonNull<c_void>, wake: impl Fn() + 'static) -> Self {
        let state = Rc::new(State {
            tree: RefCell::new(None),
            actions: RefCell::new(VecDeque::new()),
            wake: Box::new(wake),
        });
        let handler = Handler(state.clone());
        // SAFETY: The caller owns a UIKit view on the main thread; AccessKit retains it.
        let adapter = unsafe {
            SubclassingAdapter::new(host.as_ptr(), handler.clone(), handler.clone(), handler)
        };
        Self { adapter, state }
    }

    pub(crate) fn publish(&mut self, tree: &TreeUpdate) {
        self.state.tree.replace(Some(tree.clone()));
        if let Some(events) = self.adapter.update_if_active(|| tree.clone()) {
            events.raise();
        }
    }

    pub(crate) fn take_actions(&self) -> VecDeque<ActionRequest> {
        self.state.actions.take()
    }
}
