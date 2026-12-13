use app_ui::PermissionsDemo;
use std::rc::Rc;
use xrack_platform_winit::{Desktop, MobilePermission, PermissionStatus, spawn_local};

xrack_platform_winit::mobile_main!(setup);

const HELP_URL: &str = "https://smallsunsun1.github.io/xrack/";

fn setup(desktop: &Desktop) -> Result<(), String> {
    #[cfg(feature = "xrack-mobile-live")]
    xrack_preview::initialize(desktop.application_cache_dir()?)?;
    #[cfg(feature = "xrack-mobile-live")]
    let ui = PermissionsDemo::try_new()?;
    #[cfg(not(feature = "xrack-mobile-live"))]
    let ui = PermissionsDemo::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    window.set_system_bars(Default::default())?;
    let mut ui = weak
        .upgrade()
        .ok_or("The permissions window was released.")?;
    for permission in [MobilePermission::Camera, MobilePermission::Microphone] {
        let mut updates = window.observe_permission(permission)?;
        let weak = weak.clone();
        spawn_local(async move {
            while let Some(result) = updates.next().await {
                let Some(mut ui) = weak.upgrade() else { break };
                apply_status(&mut ui, permission, result);
            }
        })
        .map_err(|error| error.to_string())?;
    }
    let permission_ui = weak.clone();
    let permission_window = window.clone();
    let operation = Rc::new(move |request: Option<MobilePermission>| {
        let Some(mut ui) = permission_ui.upgrade() else {
            return;
        };
        if ui.get_busy() {
            return;
        }
        ui.set_error(String::new());
        ui.set_busy(true);
        let weak = permission_ui.clone();
        let window = permission_window.clone();
        let task = spawn_local(async move {
            let permissions = match &request {
                Some(permission) => std::slice::from_ref(permission),
                None => &[MobilePermission::Camera, MobilePermission::Microphone][..],
            };
            for &permission in permissions {
                let result = if request.is_some() {
                    window.request_permission(permission).await
                } else {
                    window.permission_status(permission).await
                };
                let Some(mut ui) = weak.upgrade() else { return };
                apply_status(&mut ui, permission, result);
            }
            if let Some(mut ui) = weak.upgrade() {
                ui.set_busy(false);
            }
        });
        if let Err(error) = task {
            ui.set_busy(false);
            ui.set_error(error.to_string());
        }
    });
    let check = operation.clone();
    ui.on_check_access(move || check(None));
    let camera = operation.clone();
    ui.on_request_camera(move || camera(Some(MobilePermission::Camera)));
    ui.on_request_microphone(move || operation(Some(MobilePermission::Microphone)));

    let open = Rc::new(move |settings: bool| {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_busy() {
            return;
        }
        ui.set_error(String::new());
        ui.set_busy(true);
        let weak = weak.clone();
        let window = window.clone();
        if let Err(error) = spawn_local(async move {
            let result = if settings {
                window.open_app_settings().await
            } else {
                window.open_external_url(HELP_URL).await
            };
            if let Some(mut ui) = weak.upgrade() {
                ui.set_busy(false);
                match result {
                    Ok(true) => {}
                    Ok(false) if settings => ui.set_error("App settings are unavailable.".into()),
                    Ok(false) => ui.set_error("No app can open the website.".into()),
                    Err(error) => ui.set_error(error),
                }
            }
        }) {
            ui.set_busy(false);
            ui.set_error(error.to_string());
        }
    });
    let open_settings = open.clone();
    ui.on_open_settings(move || open_settings(true));
    ui.on_open_help(move || open(false));
    Ok(())
}

fn apply_status(
    ui: &mut PermissionsDemo,
    permission: MobilePermission,
    result: Result<PermissionStatus, String>,
) {
    match result {
        Ok(status) => match permission {
            MobilePermission::Camera => ui.set_camera_access(status_label(status).into()),
            MobilePermission::Microphone => ui.set_microphone_access(status_label(status).into()),
            MobilePermission::Location | MobilePermission::Notifications => {}
        },
        Err(error) => ui.set_error(error),
    }
}

fn status_label(status: PermissionStatus) -> &'static str {
    match status {
        PermissionStatus::Undetermined => "Undetermined",
        PermissionStatus::Granted => "Granted",
        PermissionStatus::Denied => "Denied",
        PermissionStatus::Restricted => "Restricted",
    }
}
