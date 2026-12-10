use super::view;
use crate::{UserEvent, desktop::WindowEvents};
use block2::RcBlock;
use objc2::{
    ClassType, msg_send,
    rc::{Retained, Weak},
    runtime::{AnyObject, Bool, NSObject},
};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSNotificationCenter, NSOperationQueue, NSString,
};
use objc2_ui_kit::{
    UIApplication, UICoordinateSpace, UISceneDidActivateNotification,
    UISceneWillConnectNotification, UISceneWillDeactivateNotification, UIWindow, UIWindowScene,
};
use std::ptr::NonNull;
use winit::window::Window;

/// Associates Winit's UIKit window with the single XRack application scene.
pub(crate) struct SceneBinding {
    center: objc2::rc::Retained<NSNotificationCenter>,
    observers: [objc2::rc::Retained<NSObject>; 3],
}

impl SceneBinding {
    pub(crate) fn new(window: &Window, events: WindowEvents) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let window = view(window)?.window()?;
        let weak = Weak::new(&*window);
        let connection_events = events.clone();
        let connected = RcBlock::new(move |notification: NonNull<NSNotification>| {
            // SAFETY: UIKit retains the notification and its object for this callback.
            let Some(object) = (unsafe { notification.as_ref().object() }) else {
                return;
            };
            if let Some(window) = weak.load()
                && let Some(scene) = application_scene(&object)
            {
                connect(&window, scene);
                connection_events.post(UserEvent::IosContentGeometryChanged);
            }
        });
        let activity_callback = |active| {
            let window = Weak::new(&*window);
            let events = events.clone();
            RcBlock::new(move |notification: NonNull<NSNotification>| {
                // SAFETY: UIKit owns both objects while the main-queue callback runs.
                let Some(object) = (unsafe { notification.as_ref().object() }) else {
                    return;
                };
                if let Some(window) = window.load()
                    && let Some(scene) = unsafe { window.windowScene() }
                    && Retained::as_ptr(&scene).cast::<AnyObject>() == Retained::as_ptr(&object)
                {
                    events.post(UserEvent::IosSceneActive(active));
                }
            })
        };
        let became_active = activity_callback(true);
        let became_inactive = activity_callback(false);
        // SAFETY: All observers execute on the main queue and are removed on drop.
        let (center, observers) = unsafe {
            let center = NSNotificationCenter::defaultCenter();
            let queue = NSOperationQueue::mainQueue();
            let observers = [
                (UISceneWillConnectNotification, &*connected),
                (UISceneDidActivateNotification, &*became_active),
                (UISceneWillDeactivateNotification, &*became_inactive),
            ]
            .map(|(name, block)| {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    Some(&queue),
                    block,
                )
            });
            (center, observers)
        };
        // Winit first creates windows during application launch. Later windows
        // can join the already-connected application scene immediately.
        // SAFETY: UIApplication and its scenes belong to the main thread.
        let scenes = unsafe {
            UIApplication::sharedApplication(mtm)
                .connectedScenes()
                .allObjects()
        };
        for scene in scenes.iter() {
            if let Some(scene) = application_scene(&scene) {
                connect(&window, scene);
                break;
            }
        }
        Some(Self { center, observers })
    }
}

impl Drop for SceneBinding {
    fn drop(&mut self) {
        for observer in &self.observers {
            // SAFETY: WindowState is owned and dropped on the UIKit thread.
            unsafe { self.center.removeObserver(observer) };
        }
    }
}

fn application_scene(object: &AnyObject) -> Option<&UIWindowScene> {
    // SAFETY: UIKit objects implement NSObject's runtime class query.
    let is_window_scene: Bool = unsafe { msg_send![object, isKindOfClass: UIWindowScene::class()] };
    if !is_window_scene.as_bool() {
        return None;
    }
    // SAFETY: The runtime class check establishes the downcast and the
    // scene borrows the same UIKit object as the returned reference.
    let scene = unsafe { &*std::ptr::from_ref(object).cast::<UIWindowScene>() };
    // SAFETY: The scene owns its session and role and the comparison is synchronous.
    let application = unsafe {
        scene
            .session()
            .role()
            .isEqualToString(&NSString::from_str("UIWindowSceneSessionRoleApplication"))
    };
    application.then_some(scene)
}

fn connect(window: &UIWindow, scene: &UIWindowScene) {
    // SAFETY: Both objects are owned by UIKit on its main thread.
    unsafe {
        if window.windowScene().is_some() {
            return;
        }
        let visible = !window.isHidden();
        let controller = window.rootViewController();
        window.setWindowScene(Some(scene));
        window.setFrame(scene.coordinateSpace().bounds());
        if let Some(controller) = controller {
            // Winit installs its root controller before UIKit connects the scene.
            // Reinstall it in the scene so the native keyboard follows scene rotations.
            window.setRootViewController(None);
            window.setRootViewController(Some(&controller));
        }
        if visible {
            window.makeKeyAndVisible();
        }
    }
}
