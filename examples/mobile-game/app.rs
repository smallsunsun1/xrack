use app_ui::Switchyard;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(start);

fn start(desktop: &Desktop) -> Result<(), String> {
    desktop
        .open(Switchyard::new())?
        .set_system_bars(Default::default())?;
    Ok(())
}
