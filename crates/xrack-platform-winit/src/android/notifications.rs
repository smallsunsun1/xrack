use super::directory::with_activity;
use crate::local_notification::{Operation, Request};
use crate::{MobileNotificationSettings, ReminderChannel};
use android_activity::AndroidApp;
use jni::{
    jni_sig, jni_str,
    objects::{JObjectArray, JString, JValue},
};

pub(crate) fn settings(app: &AndroidApp) -> Result<MobileNotificationSettings, String> {
    let packed = with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("readNotificationSettings"),
            jni_sig!("()I"),
            &[],
        )?
        .i()
    })?;
    let reminder_channel = match packed >> 1 {
        0 => ReminderChannel::NotCreated,
        1 => ReminderChannel::Enabled,
        2 => ReminderChannel::Blocked,
        _ => return Err("Android returned an unknown reminder channel state.".into()),
    };
    Ok(MobileNotificationSettings::Android {
        app_enabled: packed & 1 != 0,
        reminder_channel,
    })
}

pub(crate) async fn present(request: Request, app: AndroidApp) {
    if request.reply.is_closed() {
        return;
    }
    let result = match request.operation {
        Operation::Schedule(notification, actions) => {
            let delay = notification
                .delay
                .as_millis()
                .max(u128::from(!notification.delay.is_zero()));
            match i64::try_from(delay) {
                Ok(delay) => with_activity(&app, |env, activity| {
                    let id = env.new_string(&notification.id)?;
                    let title = env.new_string(&notification.title)?;
                    let body = env.new_string(&notification.body)?;
                    let route =
                        env.new_string(notification.route.as_deref().unwrap_or_default())?;
                    let action_fields =
                        JObjectArray::<JString>::new(env, actions.len() * 2, JString::null())?;
                    for (index, action) in actions.iter().enumerate() {
                        let title = env.new_string(&action.title)?;
                        let route = env.new_string(&action.route)?;
                        action_fields.set_element(env, index * 2, &title)?;
                        action_fields.set_element(env, index * 2 + 1, &route)?;
                    }
                    env.call_method(
                        activity,
                        jni_str!("scheduleLocalNotificationWithActions"),
                        jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J[Ljava/lang/String;)V"),
                        &[
                            JValue::Object(id.as_ref()),
                            JValue::Object(title.as_ref()),
                            JValue::Object(body.as_ref()),
                            JValue::Object(route.as_ref()),
                            JValue::Long(delay),
                            JValue::Object(action_fields.as_ref()),
                        ],
                    )?;
                    Ok(())
                }),
                Err(_) => Err("The local notification delay is too large.".into()),
            }
        }
        Operation::Cancel(id) => with_activity(&app, |env, activity| {
            let id = env.new_string(id)?;
            env.call_method(
                activity,
                jni_str!("cancelLocalNotification"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(id.as_ref())],
            )?;
            Ok(())
        }),
    };
    let _ = request.reply.send(result);
}
