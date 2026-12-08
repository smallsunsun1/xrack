use consumer_aot::ContactAutofillConsumer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    desktop.open(ContactAutofillConsumer::new())?;
    Ok(())
}
