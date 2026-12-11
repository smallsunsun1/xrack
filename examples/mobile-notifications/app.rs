use reminders_ui::RemindersDemo;
use std::{cell::Cell, rc::Rc, time::Duration};
use xrack_platform_winit::{
    Desktop, LocalNotification, LocalNotificationAction, MobileNotificationSettings,
    MobilePermission, NotificationPreference, PermissionStatus, ReminderChannel, spawn_local,
};

const ID: &str = "plant-watering";
const ROUTE: &str = "xrack-reminders://plants";
const INSTRUCTIONS: &str = "xrack-reminders://plants/instructions";
const WATERING_LOG: &str = "xrack-reminders://plants/log";

#[derive(Clone, Copy)]
enum Action {
    Enable,
    Schedule(Duration),
    Cancel,
}

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = RemindersDemo::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The reminders window was released.")?;
    let mut settings = window.observe_notification_settings()?;
    let settings_ui = weak.clone();
    spawn_local(async move {
        while let Some(result) = settings.next().await {
            let Some(mut ui) = settings_ui.upgrade() else {
                break;
            };
            match result {
                Ok(settings) => ui.set_settings_detail(settings_detail(settings)),
                Err(error) => ui.set_status(error),
            }
        }
    })
    .map_err(|error| error.to_string())?;
    let settings_window = window.clone();
    let settings_ui = weak.clone();
    ui.on_open_notification_settings(move || {
        let window = settings_window.clone();
        let weak = settings_ui.clone();
        let _ = spawn_local(async move {
            if let Err(error) = window.open_notification_settings().await
                && let Some(mut ui) = weak.upgrade()
            {
                ui.set_status(error);
            }
        });
    });
    let route_ui = weak.clone();
    let delivery_count = Cell::new(0u32);
    desktop.on_open_url(move |url| {
        let Some(mut ui) = route_ui.upgrade() else {
            return;
        };
        let opened = match url {
            ROUTE => "Opened plant reminder",
            INSTRUCTIONS => "Opened care instructions",
            WATERING_LOG => "Opened watering log",
            _ => return,
        };
        let count = delivery_count.get().saturating_add(1);
        delivery_count.set(count);
        let status = if count == 1 {
            opened.to_owned()
        } else {
            format!("{opened} ({count})")
        };
        ui.set_opened(status.into());
    })?;
    let perform = Rc::new(move |action| {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        let window = window.clone();
        let weak = weak.clone();
        let task = spawn_local(async move {
            let result = match action {
                Action::Enable => window
                    .request_permission(MobilePermission::Notifications)
                    .await
                    .map(|status| {
                        if status == PermissionStatus::Granted {
                            "Notifications enabled"
                        } else {
                            "Notifications unavailable"
                        }
                    }),
                Action::Schedule(delay) => window
                    .schedule_local_notification_with_actions(
                        LocalNotification {
                            id: ID.into(),
                            title: "Water the plants".into(),
                            body: "Review the care instructions or open your watering log.".into(),
                            delay,
                            route: Some(ROUTE.into()),
                        },
                        vec![
                            LocalNotificationAction {
                                title: "Care instructions".into(),
                                route: INSTRUCTIONS.into(),
                            },
                            LocalNotificationAction {
                                title: "Watering log".into(),
                                route: WATERING_LOG.into(),
                            },
                        ],
                    )
                    .await
                    .map(|()| {
                        if delay.is_zero() {
                            "Reminder requested"
                        } else {
                            "Reminder scheduled"
                        }
                    }),
                Action::Cancel => window
                    .cancel_local_notification(ID)
                    .await
                    .map(|()| "Reminder canceled"),
            };
            if let Some(mut ui) = weak.upgrade() {
                ui.set_status(result.map_or_else(|error| error, str::to_owned));
                ui.set_busy(false);
            }
        });
        if let Err(error) = task {
            ui.set_busy(false);
            ui.set_status(error.to_string());
        }
    });
    let enable = perform.clone();
    ui.on_enable_notifications(move || enable(Action::Enable));
    let immediate = perform.clone();
    ui.on_show_now(move || immediate(Action::Schedule(Duration::ZERO)));
    let schedule = perform.clone();
    ui.on_schedule_reminder(move |seconds| {
        if let Ok(seconds) = u64::try_from(seconds) {
            schedule(Action::Schedule(Duration::from_secs(seconds)));
        }
    });
    ui.on_cancel_reminder(move || perform(Action::Cancel));
    Ok(())
}

fn settings_detail(settings: MobileNotificationSettings) -> String {
    match settings {
        MobileNotificationSettings::Android {
            app_enabled,
            reminder_channel,
        } => {
            let app = if app_enabled { "on" } else { "off" };
            let channel = match reminder_channel {
                ReminderChannel::NotCreated => "not created",
                ReminderChannel::Enabled => "enabled",
                ReminderChannel::Blocked => "blocked",
            };
            format!("Application notifications {app} · Reminder channel {channel}")
        }
        MobileNotificationSettings::Ios { sounds, .. } => {
            if sounds == NotificationPreference::Enabled {
                "Notification sounds on".into()
            } else {
                "Notification sounds off".into()
            }
        }
    }
}
