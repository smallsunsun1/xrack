use consumer_aot::SystemBarsConsumer;
use xrack_platform_winit::{Desktop, MobileSystemBars, SystemBarContent};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = SystemBarsConsumer::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    window.set_system_bars(options(false, false))?;
    if let Some(mut ui) = weak.upgrade() {
        ui.on_system_bars(move |dark, immersive| {
            if let Err(error) = window.set_system_bars(options(dark, immersive)) {
                eprintln!("{error}");
            }
        });
    }
    Ok(())
}

fn options(dark: bool, immersive: bool) -> MobileSystemBars {
    MobileSystemBars {
        status_bar_visible: !immersive,
        navigation_bar_visible: !immersive,
        content: if dark {
            SystemBarContent::Light
        } else {
            SystemBarContent::Dark
        },
    }
}
