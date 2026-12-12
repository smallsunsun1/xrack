use library_ui::Library;
use xrack_platform_winit::{Desktop, MobileSystemBars, SystemBarContent};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    desktop
        .open(Library::new())?
        .set_system_bars(MobileSystemBars {
            content: SystemBarContent::Dark,
            ..Default::default()
        })
}
