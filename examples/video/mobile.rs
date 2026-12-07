use mobile_video_ui::MobileVideo;
use std::fs;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let cache = desktop.application_cache_dir()?;
    fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
    let path = cache.join("sync.mp4");
    fs::write(
        &path,
        include_bytes!("../../crates/xrack-media/tests/sync.mp4"),
    )
    .map_err(|error| error.to_string())?;
    let mut ui = MobileVideo::new();
    ui.set_source(path.to_str().ok_or("The video path must be UTF-8")?.into());
    desktop.open(ui)?;
    Ok(())
}
