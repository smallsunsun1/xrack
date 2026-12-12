use crate::AppShortcut;
use objc2::{
    class, msg_send, msg_send_id,
    rc::{Allocated, Retained},
    runtime::{AnyObject, Bool},
};
use objc2_foundation::{MainThreadMarker, NSArray, NSDictionary, NSString};
use objc2_ui_kit::UIApplication;

const ROUTE_KEY: &str = "dev.xrack.route";

pub(crate) fn replace(actions: &[AppShortcut]) -> Result<(), String> {
    let main = MainThreadMarker::new().ok_or("Updating iOS shortcuts requires the main thread.")?;
    let key = NSString::from_str(ROUTE_KEY);
    let mut items = Vec::with_capacity(actions.len());
    for action in actions {
        let id = NSString::from_str(&action.id);
        let title = NSString::from_str(&action.title);
        let subtitle = action.subtitle.as_deref().map(NSString::from_str);
        let info = NSDictionary::from_vec(&[&*key], vec![NSString::from_str(&action.route)]);
        let icon: Option<&AnyObject> = None;
        // SAFETY: UIKit retains the typed strings and secure-coding dictionary in the new item.
        let item: Option<Retained<AnyObject>> = unsafe {
            let allocated: Allocated<AnyObject> =
                msg_send_id![class!(UIApplicationShortcutItem), alloc];
            msg_send_id![allocated, initWithType: &*id, localizedTitle: &*title,
                localizedSubtitle: subtitle.as_deref(), icon: icon, userInfo: &*info]
        };
        items.push(item.ok_or("iOS could not create a shortcut item.")?);
    }
    let items = NSArray::from_vec(items);
    // SAFETY: The application and its shortcutItems property are main-thread UIKit objects.
    unsafe {
        let application = UIApplication::sharedApplication(main);
        let _: () = msg_send![&*application, setShortcutItems: &*items];
    }
    Ok(())
}

pub(super) fn route(item: &AnyObject) -> Option<String> {
    // SAFETY: The caller supplies a UIKit shortcut item retained by the scene callback.
    unsafe {
        let info: Option<Retained<NSDictionary<NSString, AnyObject>>> =
            msg_send_id![item, userInfo];
        let value = info?.objectForKey(&NSString::from_str(ROUTE_KEY))?;
        let is_string: Bool = msg_send![&*value, isKindOfClass: class!(NSString)];
        if !is_string.as_bool() {
            return None;
        }
        let route = Retained::<AnyObject>::cast::<NSString>(value).to_string();
        crate::mobile_navigation::absolute_external_url(&route).ok()
    }
}
