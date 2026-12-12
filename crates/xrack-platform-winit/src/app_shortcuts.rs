use std::collections::BTreeSet;

/// A dynamic action on a mobile app's launcher icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppShortcut {
    pub id: String,
    pub title: String,
    pub route: String,
    pub subtitle: Option<String>,
}

pub(crate) fn validated(actions: &[AppShortcut]) -> Result<Vec<AppShortcut>, String> {
    let mut ids = BTreeSet::new();
    actions
        .iter()
        .map(|action| {
            if action.id.trim().is_empty()
                || action.title.trim().is_empty()
                || !ids.insert(action.id.as_str())
            {
                return Err("Give each shortcut a unique, nonempty ID and a title.".into());
            }
            let mut shortcut = action.clone();
            shortcut.route = crate::mobile_navigation::absolute_external_url(&action.route)?;
            Ok(shortcut)
        })
        .collect()
}

#[cfg(target_os = "android")]
pub(crate) async fn replace_android(
    app: android_activity::AndroidApp,
    actions: Vec<AppShortcut>,
) -> Result<(), String> {
    let (complete, result) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-app-shortcuts".into())
        .spawn(move || {
            let _ = complete.send(publish_android(&app, &actions));
        })
        .map_err(|error| format!("Cannot start the Android shortcut worker: {error}"))?;
    result
        .await
        .map_err(|_| "The Android shortcut worker stopped.".to_string())?
}

#[cfg(target_os = "android")]
fn publish_android(
    app: &android_activity::AndroidApp,
    actions: &[AppShortcut],
) -> Result<(), String> {
    use jni::{
        jni_sig, jni_str,
        objects::{JObjectArray, JString, JValue},
    };

    let field_count = actions.len().checked_mul(4).ok_or("Too many shortcuts.")?;
    let accepted = crate::android::directory::with_activity(app, |env, activity| {
        let fields = JObjectArray::<JString>::new(env, field_count, JString::null())?;
        for (index, action) in actions.iter().enumerate() {
            for (offset, field) in [
                Some(action.id.as_str()),
                Some(action.title.as_str()),
                Some(action.route.as_str()),
                action.subtitle.as_deref(),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(value) = field {
                    let value = env.new_string(value)?;
                    fields.set_element(env, index * 4 + offset, &value)?;
                }
            }
        }
        env.call_method(
            activity,
            jni_str!("replaceXrackAppShortcuts"),
            jni_sig!("([Ljava/lang/String;)Z"),
            &[JValue::Object(fields.as_ref())],
        )?
        .z()
    })?;
    if !accepted {
        return Err("Android could not publish the shortcuts now.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_a_complete_shortcut_snapshot() {
        let action = AppShortcut {
            id: "order-42".into(),
            title: "Order 42".into(),
            route: "xrack-orders://order/42?note=quick%20review".into(),
            subtitle: Some("Resume review".into()),
        };
        assert_eq!(
            validated(std::slice::from_ref(&action)),
            Ok(vec![action.clone()])
        );
        assert!(validated(&[action.clone(), action.clone()]).is_err());
        let blocked = AppShortcut {
            route: "file:///private/document".into(),
            ..action
        };
        assert!(validated(&[blocked]).is_err());
        assert_eq!(validated(&[]), Ok(vec![]));
    }
}
