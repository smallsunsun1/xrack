use consumer_aot::BackConsumer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut page = BackConsumer::new();
    page.set_page_transition(240);
    desktop.open(page)?;
    Ok(())
}
