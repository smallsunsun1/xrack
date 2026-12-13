use lifecycle_ui::ApplicationLifecycleConsumer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

struct OnStop<F: Fn()>(F);

impl<F: Fn()> Drop for OnStop<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut page = ApplicationLifecycleConsumer::new();
    page.set_show_native_observations(false);
    let weak = page.as_weak();
    let window = desktop.open(page)?;
    let owner = weak.clone();
    let desktop = desktop.clone();
    let task = window.repeat_while_active(move || {
        let weak = owner.clone();
        let desktop = desktop.clone();
        async move {
            let mut monitor = match desktop.watch_power() {
                Ok(monitor) => monitor,
                Err(error) => {
                    if let Some(mut page) = weak.upgrade() {
                        page.set_power_status(error);
                    }
                    return;
                }
            };
            if let Some(mut page) = weak.upgrade() {
                page.set_watch_starts(page.get_watch_starts() + 1);
            }
            let _cleanup = OnStop(|| {
                if let Some(mut page) = weak.upgrade() {
                    page.set_watch_stops(page.get_watch_stops() + 1);
                }
            });
            while let Some(status) = monitor.next().await {
                let Some(mut page) = weak.upgrade() else {
                    break;
                };
                page.set_power_status(
                    if status.low_power_mode {
                        "Saving"
                    } else {
                        "Normal"
                    }
                    .into(),
                );
            }
        }
    })?;
    let mut page = weak.upgrade().ok_or("The lifecycle window was released")?;
    page.on_stop_watching(move || task.abort());
    Ok(())
}
