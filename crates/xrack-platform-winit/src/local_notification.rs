use std::time::Duration;

/// State of the channel that XRack uses for Android reminders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReminderChannel {
    NotCreated,
    Enabled,
    Blocked,
}

/// The presentation preference reported by iOS for one notification feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationPreference {
    Unsupported,
    Disabled,
    Enabled,
}

/// The authorization reported by iOS, including quiet and temporary grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationAuthorization {
    Undetermined,
    Denied,
    Authorized,
    Provisional,
    Ephemeral,
}

/// Notification controls available for the current Android or iOS application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileNotificationSettings {
    Android {
        app_enabled: bool,
        reminder_channel: ReminderChannel,
    },
    Ios {
        authorization: NotificationAuthorization,
        alerts: NotificationPreference,
        sounds: NotificationPreference,
        badges: NotificationPreference,
    },
}

impl MobileNotificationSettings {
    pub fn reminders_enabled(self) -> bool {
        match self {
            Self::Android {
                app_enabled,
                reminder_channel,
            } => app_enabled && reminder_channel != ReminderChannel::Blocked,
            Self::Ios { authorization, .. } => matches!(
                authorization,
                NotificationAuthorization::Authorized
                    | NotificationAuthorization::Provisional
                    | NotificationAuthorization::Ephemeral
            ),
        }
    }
}

/// A reminder delivered by the mobile operating system, including while the app is offscreen.
#[derive(Clone, Debug)]
pub struct LocalNotification {
    /// A stable per-app identifier. Scheduling the same ID replaces a pending reminder.
    pub id: String,
    pub title: String,
    pub body: String,
    /// Time before delivery. Android may defer delivery to batch alarms.
    pub delay: Duration,
    /// An optional application route delivered to `Desktop::on_open_url` on tap.
    pub route: Option<String>,
}

/// A button displayed by the system notification interface.
#[derive(Clone, Debug)]
pub struct LocalNotificationAction {
    pub title: String,
    /// The application route opened when this button is selected.
    pub route: String,
}

pub(crate) fn validate_actions(actions: &[LocalNotificationAction]) -> Result<(), String> {
    if actions.len() > 3 {
        return Err("A notification can show up to three actions.".into());
    }
    if actions
        .iter()
        .any(|action| action.title.trim().is_empty() || action.route.trim().is_empty())
    {
        return Err("Each notification action requires a title and a route.".into());
    }
    Ok(())
}

pub(crate) enum Operation {
    Schedule(LocalNotification, Vec<LocalNotificationAction>),
    Cancel(String),
}

pub(crate) struct Request {
    pub(crate) operation: Operation,
    pub(crate) reply: tokio::sync::oneshot::Sender<Result<(), String>>,
}

pub(crate) fn validate_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err("A local notification requires a nonempty identifier.".into());
    }
    Ok(())
}
