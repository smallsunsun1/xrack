use consumer_aot::NetworkConsumer;
use xrack_platform_winit::{Desktop, NetworkAvailability, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = NetworkConsumer::new();
    let owner = ui.as_weak();
    let mut monitor = desktop.watch_network()?;
    let update = owner.clone();
    let task = spawn_local(async move {
        while let Some(status) = monitor.next().await {
            let Some(mut ui) = update.upgrade() else {
                break;
            };
            if !ui.get_monitoring() {
                break;
            }
            let description = match status.availability {
                NetworkAvailability::Unknown => "Unknown",
                NetworkAvailability::Available => "Available",
                NetworkAvailability::Unavailable => "Unavailable",
            };
            ui.set_network_status(description.into());
            ui.set_metered(describe(status.metered).into());
            ui.set_low_data(describe(status.constrained).into());
            ui.set_samples(ui.get_samples() + 1);
        }
    })
    .map_err(|error| error.to_string())?;

    desktop.open(ui)?;
    let mut ui = owner
        .upgrade()
        .ok_or("The network panel has been released")?;
    ui.on_stop_monitoring(move || {
        task.abort();
        if let Some(mut ui) = owner.upgrade() {
            ui.set_monitoring(false);
        }
    });
    Ok(())
}

fn describe(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "Unknown",
    }
}
