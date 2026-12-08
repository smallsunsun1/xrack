use block2::RcBlock;
use objc2::{
    ClassType, class, msg_send, msg_send_id,
    rc::{Retained, Weak},
    runtime::{AnyObject, NSObject, ProtocolObject},
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSNotification, NSNotificationCenter, NSOperationQueue, NSString,
};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAccessibilityIdentification, UIApplication,
    UIApplicationDidBecomeActiveNotification, UIApplicationState,
    UIApplicationWillResignActiveNotification, UIColor, UISceneActivationState,
    UISceneDidActivateNotification, UISceneWillDeactivateNotification, UITraitChangeHandler,
    UITraitCollection, UITraitEnvironment, UIView, UIViewAutoresizing,
};
use std::{cell::Cell, ptr::NonNull, rc::Rc};

/// A UIKit cover scoped to an XRack view. It is installed on the main thread.
#[doc(hidden)]
pub struct IosScreenPrivacy {
    state: Rc<PrivacyState>,
    center: Retained<NSNotificationCenter>,
    observers: [Retained<NSObject>; 4],
    capture_observer: Retained<NSObject>,
}

struct PrivacyState {
    host: Weak<UIView>,
    cover: Retained<UIView>,
    // A will-deactivate event can be delivered before activationState changes.
    resigning: Cell<Option<NonNull<AnyObject>>>,
    previous_accessibility: Cell<Option<bool>>,
}

impl IosScreenPrivacy {
    pub(crate) fn new(host: &UIView, mtm: MainThreadMarker) -> Self {
        // SAFETY: All views are created, observed, and mutated on the UIKit main thread.
        unsafe {
            let cover = UIView::initWithFrame(mtm.alloc(), host.bounds());
            cover.setBackgroundColor(Some(&UIColor::blackColor()));
            cover.setAutoresizingMask(
                UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
            );
            cover.setAccessibilityIdentifier(Some(&NSString::from_str("xrack-screen-privacy")));
            let layer: Retained<AnyObject> = msg_send_id![&*cover, layer];
            let _: () = msg_send![&*layer, setZPosition: 1_000_000.0_f64];
            let state = Rc::new(PrivacyState {
                host: Weak::new(host),
                cover,
                resigning: Cell::new(None),
                previous_accessibility: Cell::new(None),
            });
            let lifecycle = |active, scene_event| {
                let state = Rc::downgrade(&state);
                RcBlock::new(move |notification: NonNull<NSNotification>| {
                    if let Some(state) = state.upgrade() {
                        state.lifecycle(notification, active, scene_event);
                    }
                })
            };
            let scene_inactive = lifecycle(false, true);
            let scene_active = lifecycle(true, true);
            let app_inactive = lifecycle(false, false);
            let app_active = lifecycle(true, false);
            let center = NSNotificationCenter::defaultCenter();
            let queue = NSOperationQueue::mainQueue();
            let observers = [
                (UISceneWillDeactivateNotification, &*scene_inactive),
                (UISceneDidActivateNotification, &*scene_active),
                (UIApplicationWillResignActiveNotification, &*app_inactive),
                (UIApplicationDidBecomeActiveNotification, &*app_active),
            ]
            .map(|(name, callback)| {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    Some(&queue),
                    callback,
                )
            });
            let weak = Rc::downgrade(&state);
            let update_capture = RcBlock::new(
                move |_: NonNull<ProtocolObject<dyn UITraitEnvironment>>,
                      _: NonNull<UITraitCollection>| {
                    if let Some(state) = weak.upgrade() {
                        state.update();
                    }
                },
            );
            let traits: Retained<NSArray<NSObject>> = msg_send_id![NSArray::<NSObject>::class(), arrayWithObject: class!(UITraitSceneCaptureState)];
            let handler: UITraitChangeHandler = std::ptr::from_ref(&*update_capture).cast_mut();
            let capture_observer =
                msg_send_id![host, registerForTraitChanges: &*traits withHandler: handler];
            state.update();
            Self {
                state,
                center,
                observers,
                capture_observer,
            }
        }
    }

    /// # Safety
    /// The host pointer must refer to a live UIView on the calling UIKit main thread.
    pub unsafe fn from_native_view(host: NonNull<std::ffi::c_void>) -> Result<Self, String> {
        let mtm =
            MainThreadMarker::new().ok_or("XRack iOS screen privacy requires the main thread")?;
        // SAFETY: The caller provides a valid borrowed UIView.
        Ok(Self::new(unsafe { host.cast::<UIView>().as_ref() }, mtm))
    }

    #[doc(hidden)]
    pub fn refresh(&self) {
        self.state.update();
    }
}

impl Drop for IosScreenPrivacy {
    fn drop(&mut self) {
        // SAFETY: The owner drops the cover and cancels observers on the UIKit main thread.
        unsafe {
            for observer in &self.observers {
                self.center.removeObserver(observer);
            }
            if let Some(host) = self.state.host.load() {
                let _: () = msg_send![&*host, unregisterForTraitChanges: &*self.capture_observer];
                self.state.show_cover(&host, false);
            }
        }
    }
}

impl PrivacyState {
    fn lifecycle(&self, notification: NonNull<NSNotification>, active: bool, scene_event: bool) {
        let Some(host) = self.host.load() else {
            return;
        };
        // SAFETY: UIKit provides the notification and its owner on the main queue.
        unsafe {
            let object = notification.as_ref().object();
            let scene = host.window().and_then(|window| window.windowScene());
            if scene_event {
                if !scene
                    .as_ref()
                    .zip(object.as_ref())
                    .is_some_and(|(scene, object)| {
                        Retained::as_ptr(scene).cast::<AnyObject>() == Retained::as_ptr(object)
                    })
                {
                    return;
                }
            } else if scene.is_some() {
                return;
            }
            self.resigning.set(if active {
                None
            } else {
                object.as_ref().map(|object| NonNull::from(&**object))
            });
            self.update();
        }
    }

    fn update(&self) {
        let Some(host) = self.host.load() else {
            return;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: Inspect the currently mounted UIKit view on the main thread.
        unsafe {
            let Some(window) = host.window() else {
                self.resigning.set(None);
                self.show_cover(&host, false);
                return;
            };
            let mut active = UIApplication::sharedApplication(mtm).applicationState()
                == UIApplicationState::Active;
            let owner = if let Some(scene) = window.windowScene() {
                active = scene.activationState() == UISceneActivationState::ForegroundActive;
                NonNull::from(&*scene).cast::<AnyObject>()
            } else {
                NonNull::from(&*UIApplication::sharedApplication(mtm)).cast::<AnyObject>()
            };
            if self
                .resigning
                .get()
                .is_some_and(|previous| previous != owner)
            {
                self.resigning.set(None);
            }
            let traits = host.traitCollection();
            // UISceneCaptureStateActive is 1 in UIKit's public NSInteger enum.
            let captured: isize = msg_send![&*traits, sceneCaptureState];
            self.show_cover(
                &host,
                !active || self.resigning.get().is_some() || captured == 1,
            );
        }
    }

    fn show_cover(&self, host: &UIView, covered: bool) {
        // SAFETY: Both views belong to UIKit and the caller is on the main thread.
        unsafe {
            if covered {
                if self.previous_accessibility.get().is_none() {
                    self.previous_accessibility
                        .set(Some(host.accessibilityElementsHidden()));
                    host.setAccessibilityElementsHidden(true);
                    self.cover.setFrame(host.bounds());
                    host.addSubview(&self.cover);
                }
            } else if let Some(previous) = self.previous_accessibility.take() {
                self.cover.removeFromSuperview();
                host.setAccessibilityElementsHidden(previous);
            }
        }
    }
}
