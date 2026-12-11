use super::native_dialog::ModalQueue;
use crate::{
    LocalNotificationAction, MobileNotificationSettings, NotificationAuthorization,
    NotificationPreference, PermissionStatus, desktop::DesktopEvent, local_notification,
    native_dialog::until_canceled, notification_delivery::RecentDeliveries, permission,
};
use block2::{Block, RcBlock};
use objc2::{
    ClassType, DeclaredClass, ProtocolType, class, declare_class, extern_protocol, msg_send,
    msg_send_id,
    mutability::Immutable,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{MainThreadMarker, NSArray, NSDictionary, NSError, NSString};
use std::{
    fmt::Write as _,
    ptr::NonNull,
    sync::{Arc, Mutex},
};
use tokio::sync::oneshot;
use winit::event_loop::EventLoopProxy;

const IDENTIFIER_PREFIX: &str = "xrack.local/";
const ROUTE_KEY: &str = "xrack.local.route";
const ACTION_PREFIX: &str = "xrack.local.action/";
const CATEGORY_PREFIX: &str = "xrack.local.category/";
const FOREGROUND_ACTION: usize = 1 << 2;
static CATEGORY_REGISTRATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const AUTHORIZATION_OPTIONS: usize = (1 << 1) | (1 << 2); // sound, alert
const PRESENTATION_OPTIONS: usize = (1 << 1) | (1 << 3) | (1 << 4); // sound, list, banner

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {
    static UNNotificationDefaultActionIdentifier: &'static NSString;
}

fn center() -> Retained<AnyObject> {
    // SAFETY: The process-wide notification center is supplied by UserNotifications.
    unsafe { msg_send_id![class!(UNUserNotificationCenter), currentNotificationCenter] }
}

async fn authorization_status(center: &AnyObject) -> Result<PermissionStatus, String> {
    read_settings(center, |settings| {
        Ok(match authorization(settings)? {
            NotificationAuthorization::Undetermined => PermissionStatus::Undetermined,
            NotificationAuthorization::Denied => PermissionStatus::Denied,
            _ => PermissionStatus::Granted,
        })
    })
    .await
}

pub(crate) async fn settings() -> Result<MobileNotificationSettings, String> {
    read_settings(&center(), |settings| {
        let authorization = authorization(settings)?;
        let preference = |value: isize| match value {
            1 => NotificationPreference::Disabled,
            2 => NotificationPreference::Enabled,
            _ => NotificationPreference::Unsupported,
        };
        // SAFETY: These selectors are UNNotificationSetting scalar properties.
        Ok(unsafe {
            MobileNotificationSettings::Ios {
                authorization,
                alerts: preference(msg_send![settings, alertSetting]),
                sounds: preference(msg_send![settings, soundSetting]),
                badges: preference(msg_send![settings, badgeSetting]),
            }
        })
    })
    .await
}

fn authorization(settings: &AnyObject) -> Result<NotificationAuthorization, String> {
    // SAFETY: The object is a live UNNotificationSettings from UserNotifications.
    let status: isize = unsafe { msg_send![settings, authorizationStatus] };
    match status {
        0 => Ok(NotificationAuthorization::Undetermined),
        1 => Ok(NotificationAuthorization::Denied),
        2 => Ok(NotificationAuthorization::Authorized),
        3 => Ok(NotificationAuthorization::Provisional),
        4 => Ok(NotificationAuthorization::Ephemeral),
        _ => Err(format!(
            "Unexpected iOS notification authorization status {status}."
        )),
    }
}

async fn read_settings<T: Send + 'static>(
    center: &AnyObject,
    read: fn(&AnyObject) -> Result<T, String>,
) -> Result<T, String> {
    let (reply, result) = oneshot::channel();
    let reply = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |settings: NonNull<AnyObject>| {
        // SAFETY: UserNotifications keeps the UNNotificationSettings valid during this callback.
        let status = read(unsafe { settings.as_ref() });
        if let Ok(mut reply) = reply.lock()
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(status);
        }
    });
    // SAFETY: The center retains the block, which only sends a thread-safe result.
    unsafe {
        let _: () = msg_send![center, getNotificationSettingsWithCompletionHandler: &*completion];
    }
    result
        .await
        .map_err(|_| "iOS did not return notification settings.")?
}

pub(crate) async fn permission(
    request: &mut permission::Request,
    queue: ModalQueue,
) -> Result<PermissionStatus, String> {
    let center = center();
    let status = authorization_status(&center).await?;
    if request.operation == permission::Operation::Query || status != PermissionStatus::Undetermined
    {
        return Ok(status);
    }
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Err("The permission request was canceled.".into());
    };
    let status = authorization_status(&center).await?;
    if status != PermissionStatus::Undetermined {
        return Ok(status);
    }

    let (reply, result) = oneshot::channel();
    let reply = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |_: Bool, error: *mut NSError| {
        // SAFETY: UserNotifications retains the optional error during this callback.
        let result = unsafe { error.as_ref() }.map_or(Ok(()), |error| {
            Err(error.localizedDescription().to_string())
        });
        if let Ok(mut reply) = reply.lock()
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(result);
        }
    });
    // SAFETY: The options describe alert and sound access. The block can run on a system queue.
    unsafe {
        let _: () = msg_send![&*center, requestAuthorizationWithOptions: AUTHORIZATION_OPTIONS, completionHandler: &*completion];
    }
    result
        .await
        .map_err(|_| "iOS did not complete the notification permission request.")??;
    authorization_status(&center).await
}

pub(crate) async fn present(request: local_notification::Request) {
    if request.reply.is_closed() {
        return;
    }
    let center = center();
    let result = match request.operation {
        local_notification::Operation::Schedule(notification, actions) => {
            schedule(&center, notification, actions).await
        }
        local_notification::Operation::Cancel(id) => {
            let identifier = NSString::from_str(&format!("{IDENTIFIER_PREFIX}{id}"));
            let identifiers = NSArray::from_vec(vec![identifier]);
            // SAFETY: Both selectors accept arrays of notification identifiers.
            unsafe {
                let _: () = msg_send![&*center, removePendingNotificationRequestsWithIdentifiers: &*identifiers];
                let _: () =
                    msg_send![&*center, removeDeliveredNotificationsWithIdentifiers: &*identifiers];
            }
            Ok(())
        }
    };
    let _ = request.reply.send(result);
}

async fn schedule(
    center: &AnyObject,
    notification: crate::LocalNotification,
    actions: Vec<LocalNotificationAction>,
) -> Result<(), String> {
    let identifier = NSString::from_str(&format!("{IDENTIFIER_PREFIX}{}", notification.id));
    let title = NSString::from_str(&notification.title);
    let body = NSString::from_str(&notification.body);
    let interval = notification.delay.as_secs_f64();
    let mut route_keys = Vec::new();
    let mut routes = Vec::new();
    if let Some(route) = notification.route.filter(|route| !route.is_empty()) {
        route_keys.push(NSString::from_str(ROUTE_KEY));
        routes.push(NSString::from_str(&route));
    }
    for (index, action) in actions.iter().enumerate() {
        route_keys.push(NSString::from_str(&format!("{ACTION_PREFIX}{index}")));
        routes.push(NSString::from_str(&action.route));
    }
    let category = if actions.is_empty() {
        None
    } else {
        Some(register_category(center, actions).await?)
    };
    let (reply, result) = oneshot::channel();
    let reply = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: UserNotifications retains the optional error during this callback.
        let result = unsafe { error.as_ref() }.map_or(Ok(()), |error| {
            Err(error.localizedDescription().to_string())
        });
        if let Ok(mut reply) = reply.lock()
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(result);
        }
    });
    // SAFETY: Content, trigger and request are UserNotifications objects, and the center
    // retains the request and completion for asynchronous scheduling.
    unsafe {
        let content: Retained<AnyObject> = msg_send_id![class!(UNMutableNotificationContent), new];
        let sound: Retained<AnyObject> = msg_send_id![class!(UNNotificationSound), defaultSound];
        let _: () = msg_send![&*content, setTitle: &*title];
        let _: () = msg_send![&*content, setBody: &*body];
        let _: () = msg_send![&*content, setSound: &*sound];
        if !routes.is_empty() {
            let keys = route_keys.iter().map(|key| &**key).collect::<Vec<_>>();
            let user_info = NSDictionary::from_vec(&keys, routes);
            let _: () = msg_send![&*content, setUserInfo: &*user_info];
        }
        if let Some(category) = category {
            let name = NSString::from_str(&category);
            let _: () = msg_send![&*content, setCategoryIdentifier: &*name];
        }
        let trigger: Option<Retained<AnyObject>> = if interval > 0.0 {
            msg_send_id![class!(UNTimeIntervalNotificationTrigger), triggerWithTimeInterval: interval, repeats: Bool::NO]
        } else {
            None
        };
        let request: Retained<AnyObject> = msg_send_id![class!(UNNotificationRequest), requestWithIdentifier: &*identifier, content: &*content, trigger: trigger.as_deref()];
        let _: () = msg_send![center, addNotificationRequest: &*request, withCompletionHandler: &*completion];
    }
    result
        .await
        .map_err(|_| "iOS did not complete notification scheduling.")?
}

async fn register_category(
    center: &AnyObject,
    actions: Vec<LocalNotificationAction>,
) -> Result<String, String> {
    // Categories belong to the application, while routes belong to each delivery.
    // Equal ordered button labels reuse one category across reminders and relaunches.
    let mut identifier = CATEGORY_PREFIX.to_owned();
    for action in &actions {
        let _ = write!(identifier, "{}:{}", action.title.len(), action.title);
    }
    let name = identifier.clone();
    // UserNotifications replaces the full set. Serialize XRack's read and merge.
    let _registration = CATEGORY_REGISTRATION.lock().await;
    let (reply, result) = oneshot::channel();
    let reply = Mutex::new(Some(reply));
    let block = RcBlock::new(move |categories: NonNull<AnyObject>| {
        // SAFETY: The system passes a live NSSet of UNNotificationCategory objects.
        // The Foundation and UserNotifications objects remain in this callback.
        unsafe {
            let categories = categories.as_ref();
            let identifier = NSString::from_str(&name);
            let existing: Retained<NSArray<AnyObject>> = msg_send_id![categories, allObjects];
            let registered = existing.iter().any(|category| {
                let id: Retained<NSString> = msg_send_id![category, identifier];
                id.isEqualToString(&identifier)
            });
            if !registered {
                let mut buttons = Vec::with_capacity(actions.len());
                for (index, action) in actions.iter().enumerate() {
                    let key = NSString::from_str(&format!("{ACTION_PREFIX}{index}"));
                    let title = NSString::from_str(&action.title);
                    let button: Retained<AnyObject> = msg_send_id![class!(UNNotificationAction),
                        actionWithIdentifier: &*key, title: &*title, options: FOREGROUND_ACTION];
                    buttons.push(button);
                }
                let buttons = NSArray::from_vec(buttons);
                let intentions = NSArray::<NSString>::from_vec(Vec::new());
                let category: Retained<AnyObject> = msg_send_id![class!(UNNotificationCategory),
                    categoryWithIdentifier: &*identifier, actions: &*buttons,
                    intentIdentifiers: &*intentions, options: 0usize];
                let updated: Retained<AnyObject> =
                    msg_send_id![categories, setByAddingObject: &*category];
                let notifications = self::center();
                let _: () = msg_send![&*notifications, setNotificationCategories: &*updated];
            }
        }
        if let Ok(mut reply) = reply.lock()
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(());
        }
    });
    // SAFETY: The center copies the block, which owns the action descriptions.
    unsafe {
        let _: () = msg_send![center, getNotificationCategoriesWithCompletionHandler: &*block];
    }
    result
        .await
        .map_err(|_| "iOS did not finish notification action registration.")?;
    Ok(identifier)
}

extern_protocol!(
    unsafe trait UNUserNotificationCenterDelegate: NSObjectProtocol {
        #[method(userNotificationCenter:willPresentNotification:withCompletionHandler:)]
        unsafe fn will_present(
            &self,
            center: &AnyObject,
            notification: &AnyObject,
            complete: &Block<dyn Fn(usize)>,
        );

        #[method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:)]
        unsafe fn did_receive(
            &self,
            center: &AnyObject,
            response: &AnyObject,
            complete: &Block<dyn Fn()>,
        );
    }

    unsafe impl ProtocolType for dyn UNUserNotificationCenterDelegate {}
);

fn local_request(notification: &AnyObject) -> Option<Retained<AnyObject>> {
    // SAFETY: UserNotifications supplies UNNotification instances to both delegate methods.
    unsafe {
        let request: Retained<AnyObject> = msg_send_id![notification, request];
        let id: Retained<NSString> = msg_send_id![&*request, identifier];
        id.to_string()
            .starts_with(IDENTIFIER_PREFIX)
            .then_some(request)
    }
}

declare_class!(
    pub(crate) struct NotificationDelegate;

    unsafe impl ClassType for NotificationDelegate {
        type Super = NSObject;
        type Mutability = Immutable;
        const NAME: &'static str = "XRackNotificationDelegate";
    }

    impl DeclaredClass for NotificationDelegate {
        type Ivars = ResponseRouter;
    }

    unsafe impl NSObjectProtocol for NotificationDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NotificationDelegate {
        #[method(userNotificationCenter:willPresentNotification:withCompletionHandler:)]
        fn will_present(&self, _: &AnyObject, notification: &AnyObject, complete: &Block<dyn Fn(usize)>) {
            let options = if local_request(notification).is_some() { PRESENTATION_OPTIONS } else { 0 };
            complete.call((options,));
        }

        #[method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:)]
        fn did_receive(&self, _: &AnyObject, response: &AnyObject, complete: &Block<dyn Fn()>) {
            self.ivars().open(response);
            complete.call(());
        }
    }
);

#[derive(Clone)]
pub(crate) struct ResponseRouter {
    events: EventLoopProxy<DesktopEvent>,
    recent: Arc<Mutex<RecentDeliveries>>,
}

impl ResponseRouter {
    pub(super) fn new(events: EventLoopProxy<DesktopEvent>) -> Self {
        Self {
            events,
            recent: Arc::default(),
        }
    }

    pub(super) fn open(&self, response: &AnyObject) {
        let Some((id, delivered_at, route)) = response_route(response) else {
            return;
        };
        // A cold tap may reach both the notification center and the UIKit scene.
        if let Ok(mut recent) = self.recent.lock()
            && recent.record(id, delivered_at)
        {
            let _ = self.events.send_event(DesktopEvent::OpenUrl(route));
        }
    }
}

fn response_route(response: &AnyObject) -> Option<(String, f64, String)> {
    // SAFETY: This object is the UNNotificationResponse passed to the delegate.
    unsafe {
        let action: Retained<NSString> = msg_send_id![response, actionIdentifier];
        let action_key = action.to_string();
        let route_key = if action.isEqualToString(UNNotificationDefaultActionIdentifier) {
            ROUTE_KEY
        } else if action_key.starts_with(ACTION_PREFIX) {
            &action_key
        } else {
            return None;
        };
        let notification: Retained<AnyObject> = msg_send_id![response, notification];
        let request = local_request(&notification)?;
        let content: Retained<AnyObject> = msg_send_id![&*request, content];
        let info: Retained<NSDictionary<NSString, AnyObject>> = msg_send_id![&*content, userInfo];
        let route = info.objectForKey(&NSString::from_str(route_key))?;
        let is_string: Bool = msg_send![&*route, isKindOfClass: class!(NSString)];
        if !is_string.as_bool() {
            return None;
        }
        let identifier: Retained<NSString> = msg_send_id![&*request, identifier];
        let delivered: Retained<AnyObject> = msg_send_id![&*notification, date];
        let delivered_at: f64 = msg_send![&*delivered, timeIntervalSinceReferenceDate];
        Some((
            identifier.to_string(),
            delivered_at,
            Retained::<AnyObject>::cast::<NSString>(route).to_string(),
        ))
    }
}

pub(super) fn install(router: ResponseRouter) -> Option<Retained<NotificationDelegate>> {
    let center = center();
    let mtm = MainThreadMarker::new()?;
    // SAFETY: The delegate is installed before UIKit launches the app. Keep an existing native
    // delegate in place when XRack hosts a view inside another application.
    unsafe {
        let previous: Option<Retained<AnyObject>> = msg_send_id![&*center, delegate];
        if previous.is_some() {
            return None;
        }
        let delegate = mtm.alloc::<NotificationDelegate>().set_ivars(router);
        let delegate: Retained<NotificationDelegate> = msg_send_id![super(delegate), init];
        let protocol: &ProtocolObject<dyn UNUserNotificationCenterDelegate> =
            ProtocolObject::from_ref(&*delegate);
        let _: () = msg_send![&*center, setDelegate: protocol];
        Some(delegate)
    }
}
