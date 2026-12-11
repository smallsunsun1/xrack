use power_ui::PowerDemo;
use xrack_platform_winit::{Desktop, ThermalState, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut ui = PowerDemo::new();
    let owner = ui.as_weak();
    let update = owner.clone();
    let mut monitor = desktop.watch_power()?;
    let task = spawn_local(async move {
        while let Some(status) = monitor.next().await {
            let Some(mut ui) = update.upgrade() else {
                break;
            };
            let thermal = match status.thermal_state {
                None => "Unknown",
                Some(ThermalState::Nominal) => "Nominal",
                Some(ThermalState::Fair) => "Fair",
                Some(ThermalState::Serious) => "Serious",
                Some(ThermalState::Critical) => "Critical",
            };
            ui.set_low_power_mode(status.low_power_mode);
            ui.set_thermal_state(thermal.into());
        }
    })
    .map_err(|error| error.to_string())?;
    ui.on_stop_monitoring(move || {
        task.abort();
        if let Some(mut ui) = owner.upgrade() {
            ui.set_monitor_status("Monitoring stopped".into());
        }
    });
    desktop.open(ui)?;
    Ok(())
}
