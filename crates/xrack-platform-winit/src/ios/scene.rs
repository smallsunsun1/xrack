use super::view;
use crate::{UserEvent, desktop::WindowEvents};
use block2::RcBlock;
use objc2::{
    ClassType, class, msg_send, msg_send_id,
    rc::{Retained, Weak},
    runtime::{AnyObject, Bool, NSObject},
};
use objc2_foundation::{
    MainThreadMarker, NSBundle, NSNotification, NSNotificationCenter, NSOperationQueue, NSString,
};
use objc2_ui_kit::{
    UIApplication, UICoordinateSpace, UISceneDidActivateNotification,
    UISceneWillConnectNotification, UISceneWillDeactivateNotification, UIView, UIViewAutoresizing,
    UIViewController, UIWindow, UIWindowScene,
};
use std::ptr::NonNull;
use winit::window::Window;

/// Associates Winit's UIKit window with the single XRack application scene.
pub(crate) struct SceneBinding {
    center: objc2::rc::Retained<NSNotificationCenter>,
    observers: [objc2::rc::Retained<NSObject>; 3],
    launch: Option<Retained<UIView>>,
    launch_ticks: u8,
}

impl SceneBinding {
    pub(crate) fn new(window: &Window, events: WindowEvents, game: bool) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let content = view(window)?;
        let window = content.window()?;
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
        let launch = if game {
            Self::launch_cover(&window)
        } else {
            None
        };
        Some(Self {
            center,
            observers,
            launch_ticks: if launch.is_some() { 2 } else { 0 },
            launch,
        })
    }
    // UIKit normally retires its launch snapshot before the first Metal
    // pipelines finish. Keep the same view above the drawable until present.
    fn launch_cover(content: &UIView) -> Option<Retained<UIView>> {
        // SAFETY: Called on the window main thread. Check the bundle's
        // storyboard name and class before passing it to UIKit.
        unsafe {
            let bundle = NSBundle::mainBundle();
            let name =
                bundle.objectForInfoDictionaryKey(&NSString::from_str("UILaunchStoryboardName"))?;
            let valid: Bool = msg_send![&*name,isKindOfClass:class!(NSString)];
            if !valid.as_bool() {
                return None;
            }
            let board: Retained<AnyObject> =
                msg_send_id![class!(UIStoryboard),storyboardWithName:&*name bundle:&*bundle];
            let controller: Option<Retained<UIViewController>> =
                msg_send_id![&*board, instantiateInitialViewController];
            let cover = controller?.view()?;
            cover.setFrame(content.bounds());
            cover.setAutoresizingMask(
                UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
            );
            cover.setUserInteractionEnabled(false);
            content.addSubview(&cover);
            cover.layoutIfNeeded();
            Some(cover)
        }
    }
    pub(crate) fn showing_launch(&self) -> bool {
        self.launch_ticks != 0
    }
    pub(crate) fn display_tick(&mut self) -> bool {
        self.launch_ticks = self.launch_ticks.saturating_sub(1);
        self.showing_launch()
    }
    pub(crate) fn finish_launch(&mut self) {
        if let Some(cover) = self.launch.take() {
            // SAFETY: The presentation and window teardown paths run on the UIKit thread.
            unsafe {
                cover.removeFromSuperview();
            }
        }
    }
}

impl Drop for SceneBinding {
    fn drop(&mut self) {
        self.finish_launch();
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
