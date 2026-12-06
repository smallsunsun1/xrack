use reminders_ui::RemindersDemo;
use std::{rc::Rc, time::Duration};
use xrack_platform_winit::{
    Desktop, LocalNotification, MobilePermission, PermissionStatus, spawn_local,
};

const ID: &str = "plant-watering";
const ROUTE: &str = "xrack-reminders://plants";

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
    let route_ui = weak.clone();
    desktop.on_open_url(move |url| {
        if url == ROUTE
            && let Some(mut ui) = route_ui.upgrade()
        {
            ui.set_opened("Opened plant reminder".into());
        }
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
                    .schedule_local_notification(LocalNotification {
                        id: ID.into(),
                        title: "Water the plants".into(),
                        body: "Tap to open the plant reminder in XRack.".into(),
                        delay,
                        route: Some(ROUTE.into()),
                    })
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
