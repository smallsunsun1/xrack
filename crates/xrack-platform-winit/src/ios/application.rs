use super::native_dialog::ModalQueue;
use crate::{
    ApplicationState, desktop::DesktopEvent, mobile_navigation, native_dialog::until_canceled,
};
use block2::RcBlock;
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send_id,
    mutability::MainThreadOnly,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol},
};
use objc2_foundation::{
    MainThreadMarker, NSDictionary, NSLocale, NSSet, NSString, NSURL, NSUserActivity,
    NSUserActivityTypeBrowsingWeb,
};
use objc2_ui_kit::{
    UIApplication, UIApplicationOpenSettingsURLString, UIOpenURLContext, UIScene,
    UISceneConnectionOptions, UISceneDelegate, UISceneSession,
};
use std::cell::{Cell, RefCell};
use tokio::sync::oneshot;
use winit::event_loop::EventLoopProxy;

thread_local! {
    static EVENTS: RefCell<Option<EventLoopProxy<DesktopEvent>>> = const { RefCell::new(None) };
}

pub(crate) struct Registration {
    _notifications: Option<Retained<super::notifications::NotificationDelegate>>,
}

/// Read the ordered languages selected for this process by Foundation.
#[doc(hidden)]
pub fn preferred_locales() -> Vec<String> {
    // SAFETY: Foundation returns values retained by the array for this call.
    unsafe { NSLocale::preferredLanguages() }
        .iter()
        .map(|language| language.to_string())
        .collect()
}

pub(crate) fn install(proxy: EventLoopProxy<DesktopEvent>) -> Registration {
    // UIKit resolves the name in SceneInfo.plist when creating the first scene.
    let _ = ApplicationSceneDelegate::class();
    EVENTS.with(|events| events.replace(Some(proxy.clone())));
    Registration {
        _notifications: super::notifications::install(proxy),
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        EVENTS.with(|events| events.take());
    }
}

fn notify(event: DesktopEvent) {
    EVENTS.with(|events| {
        if let Some(proxy) = events.borrow().as_ref() {
            let _ = proxy.send_event(event);
        }
    });
}

pub(crate) async fn open_external(mut request: mobile_navigation::Request, queue: ModalQueue) {
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return;
    };
    let result = open_external_target(request.target).await;
    let _ = request.reply.send(result);
}

async fn open_external_target(target: mobile_navigation::Target) -> Result<bool, String> {
    let main = MainThreadMarker::new().ok_or("Opening an iOS app requires the main thread.")?;
    // SAFETY: UIKit provides a process-lifetime string for the app's settings URL.
    let url = unsafe {
        match target {
            mobile_navigation::Target::Url(url) => NSURL::URLWithString(&NSString::from_str(&url)),
            mobile_navigation::Target::AppSettings => {
                NSURL::URLWithString(UIApplicationOpenSettingsURLString)
            }
        }
    }
    .ok_or("iOS could not parse the URL.")?;
    let (reply, result) = oneshot::channel();
    let reply = Cell::new(Some(reply));
    let completion = RcBlock::new(move |opened: objc2::runtime::Bool| {
        if let Some(reply) = reply.take() {
            let _ = reply.send(opened.as_bool());
        }
    });
    // SAFETY: UIKit runs and retains the completion on the main thread.
    unsafe {
        UIApplication::sharedApplication(main).openURL_options_completionHandler(
            &url,
            &NSDictionary::new(),
            Some(&completion),
        );
    }
    result
        .await
        .map_err(|_| "iOS did not return an app launch result.".into())
}

fn open_url(url: &NSURL) {
    // SAFETY: UIKit retains the URL for the scene callback on the main thread.
    if let Some(url) = unsafe { url.absoluteString() } {
        notify(DesktopEvent::OpenUrl(url.to_string()));
    }
}

fn open_contexts(contexts: &NSSet<UIOpenURLContext>) {
    // SAFETY: UIKit keeps the set and contexts valid during the main-thread callback.
    unsafe {
        for context in contexts.allObjects().iter() {
            open_url(&context.URL());
        }
    }
}

fn open_browsing_activity(activity: &NSUserActivity) {
    // SAFETY: UIKit keeps the activity and its properties valid for this callback.
    unsafe {
        if activity
            .activityType()
            .isEqualToString(NSUserActivityTypeBrowsingWeb)
            && let Some(url) = activity.webpageURL()
        {
            open_url(&url);
        }
    }
}

declare_class!(
    struct ApplicationSceneDelegate;

    unsafe impl ClassType for ApplicationSceneDelegate {
        type Super = NSObject;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "XRackApplicationSceneDelegate";
    }

    impl DeclaredClass for ApplicationSceneDelegate {
        type Ivars = ();
    }

    unsafe impl NSObjectProtocol for ApplicationSceneDelegate {}

    #[allow(non_snake_case)]
    unsafe impl UISceneDelegate for ApplicationSceneDelegate {
        #[method(scene:willConnectToSession:options:)]
        fn scene_willConnectToSession_options(
            &self,
            _: &UIScene,
            _: &UISceneSession,
            options: &UISceneConnectionOptions,
        ) {
            notify(DesktopEvent::ApplicationState(ApplicationState::Inactive));
            // UIKit can return nil for an empty set on iOS 27. The generated
            // bindings declare these getters non-null.
            // SAFETY: These public selectors return sets retained by UIKit.
            unsafe {
                let urls: Option<Retained<NSSet<UIOpenURLContext>>> =
                    msg_send_id![options, URLContexts];
                if let Some(urls) = urls {
                    open_contexts(&urls);
                }
                let activities: Option<Retained<NSSet<NSUserActivity>>> =
                    msg_send_id![options, userActivities];
                if let Some(activities) = activities {
                    for activity in activities.allObjects().iter() {
                        open_browsing_activity(&activity);
                    }
                }
            }
        }

        #[method(sceneDidBecomeActive:)]
        fn sceneDidBecomeActive(&self, _: &UIScene) {
            notify(DesktopEvent::ApplicationState(ApplicationState::Active));
        }

        #[method(sceneWillResignActive:)]
        fn sceneWillResignActive(&self, _: &UIScene) {
            notify(DesktopEvent::ApplicationState(ApplicationState::Inactive));
        }

        #[method(sceneWillEnterForeground:)]
        fn sceneWillEnterForeground(&self, _: &UIScene) {
            notify(DesktopEvent::ApplicationState(ApplicationState::Inactive));
        }

        #[method(sceneDidEnterBackground:)]
        fn sceneDidEnterBackground(&self, _: &UIScene) {
            notify(DesktopEvent::ApplicationState(ApplicationState::Background));
        }

        #[method(sceneDidDisconnect:)]
        fn sceneDidDisconnect(&self, _: &UIScene) {
            notify(DesktopEvent::ApplicationState(ApplicationState::Background));
        }

        #[method(scene:openURLContexts:)]
        fn scene_openURLContexts(&self, _: &UIScene, contexts: &NSSet<UIOpenURLContext>) {
            open_contexts(contexts);
        }

        #[method(scene:continueUserActivity:)]
        fn scene_continueUserActivity(&self, _: &UIScene, activity: &NSUserActivity) {
            open_browsing_activity(activity);
        }
    }
);
