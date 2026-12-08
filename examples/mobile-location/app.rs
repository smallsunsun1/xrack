use location_ui::LocationDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_platform_winit::{
    Desktop, LocalTask, LocationAuthorization, LocationFix, MobilePermission, PermissionStatus,
    spawn_local,
};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = LocationDemo::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The location window was closed.")?;
    let mut authorization = window.observe_location_authorization()?;
    let authorization_ui = weak.clone();
    spawn_local(async move {
        while let Some(result) = authorization.next().await {
            let Some(mut ui) = authorization_ui.upgrade() else {
                break;
            };
            match result {
                Ok(value) => {
                    let detail = match value {
                        LocationAuthorization::Precise => "Location accuracy: Precise",
                        LocationAuthorization::Approximate => "Location accuracy: Approximate",
                        _ => "Location accuracy: Unavailable",
                    };
                    ui.set_permission_detail(detail.into());
                    ui.set_allowed(matches!(
                        value,
                        LocationAuthorization::Precise | LocationAuthorization::Approximate
                    ));
                }
                Err(error) => ui.set_status(error),
            }
        }
    })
    .map_err(|error| error.to_string())?;

    let settings_window = window.clone();
    let settings_ui = weak.clone();
    ui.on_open_location_settings(move || {
        let window = settings_window.clone();
        let weak = settings_ui.clone();
        let _ = spawn_local(async move {
            if let Err(error) = window.open_app_settings().await
                && let Some(mut ui) = weak.upgrade()
            {
                ui.set_status(error);
            }
        });
    });
    let action_window = window.clone();
    let action_ui = weak.clone();
    let run = Rc::new(move |locate: bool| {
        let Some(mut ui) = action_ui.upgrade() else {
            return;
        };
        if ui.get_busy() || ui.get_tracking() {
            return;
        }
        ui.set_busy(true);
        let weak = action_ui.clone();
        let window = action_window.clone();
        if let Err(error) = spawn_local(async move {
            if locate {
                if let Some(mut ui) = weak.upgrade() {
                    ui.set_status("Getting location".into());
                    ui.set_coordinates(String::new());
                    ui.set_accuracy(String::new());
                }
                let result = window.current_location().await;
                if let Some(mut ui) = weak.upgrade() {
                    match result {
                        Ok(fix) => {
                            show_fix(&mut ui, fix);
                            ui.set_status("Location received".into());
                        }
                        Err(error) => ui.set_status(error),
                    }
                    ui.set_busy(false);
                }
            } else {
                let permission = window.request_permission(MobilePermission::Location).await;
                if let Some(mut ui) = weak.upgrade() {
                    ui.set_allowed(permission == Ok(PermissionStatus::Granted));
                    ui.set_status(match permission {
                        Ok(PermissionStatus::Granted) => "Location access granted".into(),
                        Ok(_) => "Location access is unavailable".into(),
                        Err(error) => error,
                    });
                    ui.set_busy(false);
                }
            }
        }) {
            ui.set_status(error.to_string());
            ui.set_busy(false);
        }
    });
    let permission = run.clone();
    ui.on_check_access(move || permission(false));
    ui.on_get_location(move || run(true));
    let task = RefCell::new(None::<LocalTask<()>>);
    ui.on_toggle_tracking(move || {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_tracking() {
            if let Some(active) = task.borrow_mut().take() {
                active.abort();
            }
            ui.set_tracking(false);
            ui.set_status("Location tracking stopped".into());
            return;
        }

        let mut updates = match window.watch_location(0.0) {
            Ok(updates) => updates,
            Err(error) => {
                ui.set_status(error);
                return;
            }
        };
        let weak = weak.clone();
        match spawn_local(async move {
            loop {
                let update = updates.next_fix().await;
                let Some(mut ui) = weak.upgrade() else { break };
                match update {
                    Ok(fix) => show_fix(&mut ui, fix),
                    Err(error) => {
                        ui.set_status(error);
                        ui.set_tracking(false);
                        break;
                    }
                }
            }
        }) {
            Ok(active) => {
                task.replace(Some(active));
                ui.set_tracking(true);
                ui.set_status("Tracking location".into());
                ui.set_coordinates(String::new());
                ui.set_accuracy(String::new());
            }
            Err(error) => ui.set_status(error.to_string()),
        }
    });
    Ok(())
}

fn show_fix(ui: &mut LocationDemo, fix: LocationFix) {
    ui.set_coordinates(format!("{:.6}, {:.6}", fix.latitude, fix.longitude));
    ui.set_accuracy(format!(
        "Horizontal accuracy: {:.0} m",
        fix.horizontal_accuracy_meters
    ));
}
