use super::file_drop::{FileDropBridge, FileReceiver};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::NSOperationQueue;
use objc2_ui_kit::UIView;
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tempfile::TempDir;
use xrack_layout::FileDragInput;
use xrack_renderer_wgpu::EmbeddedView;

type Notice = (FileDragInput, Option<Arc<TempDir>>);

thread_local! {
    static WAKERS: RefCell<BTreeMap<u64, Rc<dyn Fn()>>> = RefCell::default();
}

pub(super) struct Inbox {
    id: u64,
    pending: Mutex<VecDeque<Notice>>,
}

impl Inbox {
    pub(super) fn send(&self, input: FileDragInput, directory: Option<Arc<TempDir>>) {
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };
        let wake = pending.is_empty();
        if let (
            Some((
                FileDragInput::Offered {
                    sequence: previous, ..
                },
                _,
            )),
            FileDragInput::Offered { sequence, .. },
        ) = (pending.back(), &input)
            && previous == sequence
        {
            pending.pop_back();
        }
        pending.push_back((input, directory));
        drop(pending);
        if wake {
            let id = self.id;
            let callback = RcBlock::new(move || {
                let wake = WAKERS.with_borrow(|wakers| wakers.get(&id).cloned());
                if let Some(wake) = wake {
                    wake()
                }
            });
            // SAFETY: Foundation copies the block. Only its numeric key crosses threads.
            unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&callback) };
        }
    }
}

pub(crate) struct EmbeddedFileDrop {
    bridge: FileDropBridge,
    inbox: Arc<Inbox>,
}

impl EmbeddedFileDrop {
    pub(crate) fn new(host: Retained<UIView>, wake: impl Fn() + 'static) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let inbox = Arc::new(Inbox {
            id,
            pending: Mutex::default(),
        });
        let bridge = FileDropBridge::attach(host, FileReceiver::Embedded(Arc::downgrade(&inbox)))?;
        WAKERS.with_borrow_mut(|wakers| wakers.insert(id, Rc::new(wake)));
        Ok(Self { bridge, inbox })
    }

    pub(crate) fn sync(&mut self, view: &EmbeddedView) {
        if let Some((frame, input, _)) = view.frame_context() {
            self.bridge
                .sync(frame, input.file_drop_scope(frame.layout()));
        }
    }

    pub(crate) fn dispatch(&self, view: &mut EmbeddedView, copies: &mut Vec<Arc<TempDir>>) {
        let pending = self
            .inbox
            .pending
            .lock()
            .map(|mut pending| std::mem::take(&mut *pending))
            .unwrap_or_default();
        for (event, directory) in pending {
            if view.native_file_drag(event)
                && let Some(directory) = directory
            {
                copies.push(directory);
            }
        }
    }
}

impl Drop for EmbeddedFileDrop {
    fn drop(&mut self) {
        WAKERS.with_borrow_mut(|wakers| wakers.remove(&self.inbox.id));
    }
}
