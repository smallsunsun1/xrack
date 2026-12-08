use consumer_aot::OrientationConsumer;
use xrack_platform_winit::{Desktop, ScreenOrientation};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = OrientationConsumer::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    if let Some(mut ui) = weak.upgrade() {
        ui.on_orientation_policy(move |policy| {
            let orientation = match policy {
                0 => ScreenOrientation::System,
                1 => ScreenOrientation::Portrait,
                2 => ScreenOrientation::Landscape,
                _ => return,
            };
            if let Err(error) = window.set_screen_orientation(orientation) {
                eprintln!("{error}");
            }
        });
    }
    Ok(())
}
