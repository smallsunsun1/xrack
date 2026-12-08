use consumer_aot::ScreenPrivacyConsumer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let component = ScreenPrivacyConsumer::new();
    let weak = component.as_weak();
    let window = desktop.open(component)?;
    let mut component = weak.upgrade().ok_or("The private screen was closed")?;
    component.on_privacy_changed(move |enabled| {
        if let Err(error) = window.set_screen_privacy_enabled(enabled) {
            eprintln!("XRack screen privacy: {error}");
        }
    });
    Ok(())
}
