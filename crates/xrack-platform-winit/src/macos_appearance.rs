//! AppKit display accessibility preferences. Notifications belong to the
//! workspace's own notification center, not the process default center.
use super::{UserEvent, WindowEvents};
use block2::RcBlock;
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use objc2_foundation::NSString;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification: &'static NSString;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DisplayOptions {
    pub contrast: bool,
    pub reduce_motion: bool,
    pub differentiate: bool,
}

fn workspace() -> Retained<AnyObject> {
    // SAFETY: NSWorkspace.sharedWorkspace returns the shared AppKit workspace.
    unsafe { msg_send![class!(NSWorkspace), sharedWorkspace] }
}

pub(super) fn display_options() -> DisplayOptions {
    let workspace = workspace();
    // SAFETY: All three NSWorkspace accessibility getters return Objective-C BOOL.
    unsafe {
        let contrast: Bool = msg_send![&*workspace, accessibilityDisplayShouldIncreaseContrast];
        let reduce_motion: Bool = msg_send![&*workspace, accessibilityDisplayShouldReduceMotion];
        let differentiate: Bool = msg_send![
            &*workspace,
            accessibilityDisplayShouldDifferentiateWithoutColor
        ];
        DisplayOptions {
            contrast: contrast.as_bool(),
            reduce_motion: reduce_motion.as_bool(),
            differentiate: differentiate.as_bool(),
        }
    }
}

pub(super) struct Observer {
    center: Retained<AnyObject>,
    token: Retained<AnyObject>,
}

impl Observer {
    pub(super) fn new(events: WindowEvents) -> Self {
        // SAFETY: NSWorkspace owns a separate NSNotificationCenter. Deliver on
        // the main queue and only enqueue work for the owning window here.
        unsafe {
            let center: Retained<AnyObject> = msg_send![&*workspace(), notificationCenter];
            let queue: Retained<AnyObject> = msg_send![class!(NSOperationQueue), mainQueue];
            Self::register(center, Some(&queue), move || {
                events.post(UserEvent::MacDisplayOptionsChanged);
            })
        }
    }

    fn register(
        center: Retained<AnyObject>,
        queue: Option<&AnyObject>,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let block = RcBlock::new(move |_: *mut AnyObject| notify());
        // SAFETY: The center copies this notification block. Its only argument
        // is an NSNotification and the observer owns the token until drop.
        unsafe {
            let token: Retained<AnyObject> = msg_send![&*center,
                addObserverForName: NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
                object: std::ptr::null::<AnyObject>(),
                queue: queue,
                usingBlock: &*block];
            Self { center, token }
        }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        // SAFETY: This token was registered on this retained center exactly once.
        unsafe { msg_send![&*self.center, removeObserver:&*self.token] }
    }
}

#[test]
fn each_window_unregisters_its_own_display_notifications() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    // SAFETY: Use an isolated center and synchronous delivery. No system
    // notification is posted and the user's accessibility settings stay intact.
    let center: Retained<AnyObject> = unsafe { msg_send![class!(NSNotificationCenter), new] };
    let post = || unsafe {
        let _: () = msg_send![&*center,
            postNotificationName: NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            object: std::ptr::null::<AnyObject>()];
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let subscribe = || {
        let calls = Arc::clone(&calls);
        Observer::register(center.clone(), None, move || {
            calls.fetch_add(1, Ordering::Relaxed);
        })
    };
    let first = subscribe();
    let second = subscribe();
    post();
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    drop(first);
    post();
    assert_eq!(calls.load(Ordering::Relaxed), 3);
    drop(second);
    post();
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}
