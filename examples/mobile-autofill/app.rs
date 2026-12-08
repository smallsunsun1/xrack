use consumer_aot::AutofillConsumer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    desktop.open(AutofillConsumer::new())?;
    Ok(())
}
