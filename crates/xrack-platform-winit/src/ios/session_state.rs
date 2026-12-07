//! The UIKit representation of a private XRack scene snapshot.

use crate::session_state::{MAX_BYTES, SessionState};
use objc2::{
    ClassType, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use objc2_foundation::{NSData, NSDictionary, NSSet, NSString, NSUserActivity};

const ACTIVITY: &str = "dev.xrack.session-state";
const STATE_KEY: &str = "dev.xrack.session-state.payload";

pub(crate) fn activity(session: &SessionState) -> Option<Retained<NSUserActivity>> {
    let bytes = session.capture()?;
    let tag = NSString::from_str(ACTIVITY);
    let key = NSString::from_str(STATE_KEY);
    let info = NSDictionary::from_vec(&[&*key], vec![NSData::from_vec(bytes)]);
    // SAFETY: Erasing the immutable dictionary's generic types matches
    // Foundation's userInfo signature. Its NSString and NSData are retained.
    let info: Retained<NSDictionary> = unsafe { Retained::cast(info) };
    // SAFETY: UIKit invokes the scene's save hooks on the main thread.
    unsafe {
        let activity = NSUserActivity::initWithActivityType(NSUserActivity::alloc(), &tag);
        activity.setUserInfo(Some(&info));
        activity.setRequiredUserInfoKeys(Some(&NSSet::from_vec(vec![key])));
        activity.setEligibleForHandoff(false);
        activity.setNeedsSave(true);
        Some(activity)
    }
}

pub(crate) fn payload(activity: &NSUserActivity) -> Option<Vec<u8>> {
    let tag = NSString::from_str(ACTIVITY);
    let key = NSString::from_str(STATE_KEY);
    // SAFETY: UIKit retains the activity and the dictionary retains its value.
    unsafe {
        if !activity.activityType().isEqualToString(&tag) {
            return None;
        }
        let value = activity.userInfo()?.objectForKey(&key)?;
        let is_data: Bool = msg_send![&*value, isKindOfClass: NSData::class()];
        if !is_data.as_bool() {
            return None;
        }
        // SAFETY: The runtime class check establishes the NSData downcast.
        let data = &*std::ptr::from_ref::<AnyObject>(&value).cast::<NSData>();
        if data.len() > MAX_BYTES {
            return None;
        }
        Some(data.bytes().to_vec())
    }
}
