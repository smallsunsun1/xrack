use super::native_dialog::{DialogHost, IosDialogResult, ModalQueue, present_on};
use crate::local_task::LocalExecutor;
use block2::RcBlock;
use objc2::rc::Weak as WeakView;
use objc2_foundation::NSOperationQueue;
use objc2_ui_kit::UIView;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak},
    sync::atomic::{AtomicU64, Ordering},
};
use tempfile::TempDir;
use xrack_renderer_wgpu::EmbeddedView;
use xrack_runtime::NativeDialogResult;

thread_local! {
    static EXECUTORS: RefCell<BTreeMap<u64, Weak<LocalExecutor>>> = RefCell::default();
}

pub(crate) struct EmbeddedDialogs {
    id: u64,
    host: WeakView<UIView>,
    wake: Rc<dyn Fn()>,
    executor: Rc<LocalExecutor>,
    queue: ModalQueue,
    active: Option<u64>,
    result: Rc<RefCell<Option<IosDialogResult>>>,
}

impl EmbeddedDialogs {
    pub(crate) fn new(host: &UIView, wake: impl Fn() + 'static) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let executor = LocalExecutor::new(move || {
            let callback = RcBlock::new(move || {
                let executor =
                    EXECUTORS.with_borrow(|executors| executors.get(&id).and_then(Weak::upgrade));
                if let Some(executor) = executor {
                    executor.poll_ready();
                }
            });
            // SAFETY: Foundation transfers only the executor's numeric ID to the main thread.
            unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&callback) };
        });
        EXECUTORS.with_borrow_mut(|executors| executors.insert(id, Rc::downgrade(&executor)));
        Self {
            id,
            host: WeakView::new(host),
            wake: Rc::new(wake),
            executor,
            queue: ModalQueue::default(),
            active: None,
            result: Rc::default(),
        }
    }

    pub(crate) fn dispatch(&mut self, view: &mut EmbeddedView, folders: &mut Vec<TempDir>) {
        let Some(result) = self.result.borrow_mut().take() else {
            return;
        };
        let Some(id) = self.active.take() else { return };
        match result {
            IosDialogResult::Ready(result) => {
                view.finish_native_dialog(id, result);
            }
            IosDialogResult::ImportedFolders(copy) => {
                let live = view.native_dialog_is_current(id);
                if view.finish_native_dialog(id, NativeDialogResult::Files(copy.paths)) && live {
                    folders.push(copy.directory);
                }
            }
        }
    }

    pub(crate) fn schedule(&mut self, view: &mut EmbeddedView) {
        if self.active.is_some() {
            return;
        }
        let Some(host) = self.host.load() else { return };
        let Some(request) = view.begin_native_dialog() else {
            return;
        };
        let id = request.id;
        let result = self.result.clone();
        let wake = self.wake.clone();
        let queue = self.queue.clone();
        if self
            .executor
            .spawn(async move {
                let received = present_on(DialogHost::View(&host), &request, queue).await;
                result.replace(Some(received));
                wake();
            })
            .is_ok()
        {
            self.active = Some(id);
        } else {
            view.finish_native_dialog(
                id,
                NativeDialogResult::Failed("The UIKit dialog executor is closed.".into()),
            );
            (self.wake)();
        }
    }

    pub(crate) fn cancel(mut self, view: &mut EmbeddedView) {
        self.executor.close();
        if let Some(id) = self.active.take() {
            view.finish_native_dialog(id, NativeDialogResult::Abandoned);
        }
    }
}

impl Drop for EmbeddedDialogs {
    fn drop(&mut self) {
        EXECUTORS.with_borrow_mut(|executors| executors.remove(&self.id));
        self.executor.close();
    }
}
