use std::time::Duration;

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

pub(crate) enum Operation {
    Schedule(LocalNotification),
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
