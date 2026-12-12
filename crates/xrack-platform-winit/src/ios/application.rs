use super::{native_dialog::ModalQueue, notifications::ResponseRouter};
use crate::{
    ApplicationState, desktop::DesktopEvent, mobile_navigation, native_dialog::until_canceled,
};
use block2::{Block, RcBlock};
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send_id,
    mutability::MainThreadOnly,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol},
};
use objc2_foundation::{
    MainThreadMarker, NSDictionary, NSLocale, NSSet, NSString, NSURL, NSUserActivity,
    NSUserActivityTypeBrowsingWeb,
};
use objc2_ui_kit::{
    UIApplication, UIApplicationOpenNotificationSettingsURLString,
    UIApplicationOpenSettingsURLString, UIOpenURLContext, UIScene, UISceneConnectionOptions,
    UISceneDelegate, UISceneSession, UIWindowScene, UIWindowSceneDelegate,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use tokio::sync::oneshot;
use winit::event_loop::EventLoopProxy;

thread_local! {
    static EVENTS: RefCell<Option<Routing>> = const { RefCell::new(None) };
}

struct Routing {
    proxy: EventLoopProxy<DesktopEvent>,
    documents: bool,
    session: Option<Rc<crate::session_state::SessionState>>,
    notification_responses: Option<ResponseRouter>,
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

pub(crate) fn install(
    proxy: EventLoopProxy<DesktopEvent>,
    documents: bool,
    session: Option<Rc<crate::session_state::SessionState>>,
) -> Registration {
    // UIKit resolves the name in SceneInfo.plist when creating the first scene.
    let _ = ApplicationSceneDelegate::class();
    super::downloads::prepare_application();
    let notification_responses = ResponseRouter::new(proxy.clone());
    let notifications = super::notifications::install(notification_responses.clone());
    EVENTS.with(|events| {
        events.replace(Some(Routing {
            proxy,
            documents,
            session,
            notification_responses: notifications.as_ref().map(|_| notification_responses),
        }))
    });
    Registration {
        _notifications: notifications,
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        EVENTS.with(|events| events.take());
    }
}

fn notify(event: DesktopEvent) {
    EVENTS.with(|events| {
        if let Some(routing) = events.borrow().as_ref() {
            let _ = routing.proxy.send_event(event);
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
            mobile_navigation::Target::NotificationSettings => {
                NSURL::URLWithString(UIApplicationOpenNotificationSettingsURLString)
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
    let documents = EVENTS.with(|events| {
        events
            .borrow()
            .as_ref()
            .is_some_and(|routing| routing.documents)
    });
    let mut files = Vec::new();
    // SAFETY: UIKit keeps the set and contexts valid during the main-thread callback.
    unsafe {
        for context in contexts.allObjects().iter() {
            let url = context.URL();
            if documents && url.isFileURL() {
                files.push(url);
            } else {
                open_url(&url);
            }
        }
    }
    if !files.is_empty() {
        notify(DesktopEvent::OpenDocuments(files));
    }
}

fn session() -> Option<Rc<crate::session_state::SessionState>> {
    EVENTS.with(|events| events.borrow().as_ref()?.session.clone())
}

fn restore_activity(activity: &NSUserActivity) {
    if session().is_some()
        && let Some(bytes) = super::session_state::payload(activity)
    {
        notify(DesktopEvent::RestoreSessionState(bytes));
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
    unsafe impl UIWindowSceneDelegate for ApplicationSceneDelegate {}

    #[allow(non_snake_case)]
    unsafe impl ApplicationSceneDelegate {
        #[method(windowScene:performActionForShortcutItem:completionHandler:)]
        fn perform_shortcut(&self, _: &UIWindowScene, item: &AnyObject, completion: &Block<dyn Fn(Bool)>) {
            let route = super::app_shortcuts::route(item);
            let handled = route.is_some();
            if let Some(url) = route {
                notify(DesktopEvent::OpenUrl(url));
            }
            completion.call((Bool::new(handled),));
        }

        // UIKit can pass nil on a fresh scene. Register the selector with
        // a nullable argument so Objective-C never constructs a null Rust reference.
        #[method(scene:restoreInteractionStateWithUserActivity:)]
        fn restore_interaction_state(&self, _: &UIScene, activity: Option<&NSUserActivity>) {
            if let Some(activity) = activity {
                restore_activity(activity);
            }
        }
        #[method(scene:willConnectToSession:options:)]
        fn scene_willConnectToSession_options(
            &self,
            _: &UIScene,
            scene_session: &UISceneSession,
            options: &UISceneConnectionOptions,
        ) {
            if session().is_some() {
                // SAFETY: UIKit holds the session on its main thread.
                if let Some(activity) = unsafe { scene_session.stateRestorationActivity() } {
                    restore_activity(&activity);
                }
            }
            notify(DesktopEvent::ApplicationState(ApplicationState::Inactive));
            // UIKit can return nil for an empty set on iOS 27. The generated
            // bindings declare these getters non-null.
            // SAFETY: These public selectors return objects held by the scene options.
            unsafe {
                let shortcut: Option<Retained<AnyObject>> = msg_send_id![options, shortcutItem];
                if let Some(url) = shortcut.as_deref().and_then(super::app_shortcuts::route) {
                    notify(DesktopEvent::OpenUrl(url));
                }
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
                let response: Option<Retained<AnyObject>> =
                    msg_send_id![options, notificationResponse];
                if let Some(response) = response {
                    EVENTS.with(|events| {
                        let events = events.borrow();
                        if let Some(router) = events
                            .as_ref()
                            .and_then(|routing| routing.notification_responses.as_ref())
                        {
                            router.open(&response);
                        }
                    });
                }
            }
        }

        #[method(sceneDidBecomeActive:)]
        fn sceneDidBecomeActive(&self, _: &UIScene) {
            notify(DesktopEvent::ApplicationState(ApplicationState::Active));
        }

        #[method(sceneWillResignActive:)]
        fn sceneWillResignActive(&self, scene: &UIScene) {
            if let Some(session) = session() {
                let activity = super::session_state::activity(&session);
                // SAFETY: This gives UIKit the latest private snapshot before backgrounding.
                unsafe { scene.setUserActivity(activity.as_deref()) };
            }
            notify(DesktopEvent::ApplicationState(ApplicationState::Inactive));
        }

        #[method_id(stateRestorationActivityForScene:)]
        fn stateRestorationActivityForScene(&self, _: &UIScene) -> Option<Retained<NSUserActivity>> {
            session().as_deref().and_then(super::session_state::activity)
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

// SAFETY: UIWindowSceneDelegate adopts UISceneDelegate. The class registers the
// derived protocol with UIKit and implements its scene selectors above.
unsafe impl UISceneDelegate for ApplicationSceneDelegate {}
