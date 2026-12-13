use consumer_aot::KeyboardActionsConsumer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    desktop
        .open(KeyboardActionsConsumer::new())?
        .set_system_bars(Default::default())
}
