use crate::{UserEvent, desktop::WindowEvents};
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send_id,
    mutability::MainThreadOnly,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol},
    sel,
};
use objc2_foundation::{MainThreadMarker, NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::CADisplayLink;

declare_class!(
    struct DisplayTarget;

    unsafe impl ClassType for DisplayTarget {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackWindowDisplayTarget";
    }

    impl DeclaredClass for DisplayTarget {
        type Ivars = WindowEvents;
    }

    unsafe impl NSObjectProtocol for DisplayTarget {}

    unsafe impl DisplayTarget {
        #[method(xrackRefresh:)]
        fn refresh(&self, link: &CADisplayLink) {
            // SAFETY: Core Animation delivers this on the owning main run loop.
            unsafe { link.setPaused(true) };
            self.ivars().post(UserEvent::IosDisplayFrame);
        }
    }
);

/// A one-shot request for a window's next display refresh.
pub(crate) struct FrameClock(Retained<CADisplayLink>);

impl FrameClock {
    pub(crate) fn new(events: WindowEvents) -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let target = main.alloc::<DisplayTarget>().set_ivars(events);
        // SAFETY: The target is an NSObject with a selector matching the display-link callback.
        let target: Retained<DisplayTarget> = unsafe { msg_send_id![super(target), init] };
        let link = unsafe {
            let link = CADisplayLink::displayLinkWithTarget_selector(&target, sel!(xrackRefresh:));
            link.setPaused(true);
            link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
            link
        };
        Some(Self(link))
    }

    pub(crate) fn request(&self) {
        // SAFETY: This clock belongs to the UIKit window on the main thread.
        unsafe { self.0.setPaused(false) };
    }

    pub(crate) fn pause(&self) {
        // SAFETY: This clock belongs to the UIKit window on the main thread.
        unsafe { self.0.setPaused(true) };
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        // SAFETY: The owning window state is dropped on the main thread.
        unsafe { self.0.invalidate() };
    }
}
