use authentication_ui::DeviceLock;
use xrack_platform_winit::{Desktop, DeviceAuthentication, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = DeviceLock::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak
        .upgrade()
        .ok_or("The authentication window was released.")?;
    let lock = weak.clone();
    ui.on_lock(move || {
        if let Some(mut ui) = lock.upgrade() {
            ui.set_unlocked(false);
            ui.set_status("Locked".into());
        }
    });
    ui.on_verify(move || {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_busy() || ui.get_unlocked() {
            return;
        }
        ui.set_busy(true);
        ui.set_status("Waiting for system verification".into());
        let weak = weak.clone();
        let window = window.clone();
        if let Err(error) = spawn_local(async move {
            let result = window.authenticate_device("Unlock the private note").await;
            let Some(mut ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            ui.set_unlocked(matches!(result, Ok(DeviceAuthentication::Authenticated)));
            ui.set_status(match result {
                Ok(DeviceAuthentication::Authenticated) => "Verified".into(),
                Ok(DeviceAuthentication::Canceled) => "Verification canceled".into(),
                Ok(DeviceAuthentication::Unavailable) => "Set a device screen lock first".into(),
                Err(error) => error,
            });
        }) {
            ui.set_busy(false);
            ui.set_status(error.to_string());
        }
    });
    Ok(())
}
