use ember_ui::Emberwatch;
use xrack_platform_winit::Desktop;
mod saves;
xrack_platform_winit::mobile_main!(start);

fn start(desktop: &Desktop) -> Result<(), String> {
    let mut ui = Emberwatch::new();
    saves::connect(
        &mut ui,
        desktop.application_data_dir()?.join("checkpoint.json"),
    );
    desktop.open(ui)?.set_system_bars(Default::default())?;
    Ok(())
}
