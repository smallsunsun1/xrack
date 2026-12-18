use delegates_ui::SwipeDemo;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut inbox = SwipeDemo::new();
    inbox.set_full_swipe_enabled(true);
    inbox.set_messages((1..=24).map(|index| format!("Email {index:02}")).collect());
    desktop.open(inbox)?;
    Ok(())
}
