use lifecycle_ui::ApplicationLifecycleConsumer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut page = ApplicationLifecycleConsumer::new();
    page.set_show_native_observations(false);
    desktop.open(page)?;
    Ok(())
}
