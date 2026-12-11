use remote_image_ui::ImageViewer;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    desktop.open(ImageViewer::new())?;
    Ok(())
}
