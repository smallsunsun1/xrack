use consumer_aot::FramePacingConsumer;
use std::path::PathBuf;
use xrack_platform_winit::{Desktop, FrameProfileOptions};

fn start(desktop: &Desktop) -> Result<(), String> {
    let mut ui = FramePacingConsumer::new();
    ui.set_profile_enabled(true);
    ui.set_frame_rate_control(true);
    let reference = ui.as_weak();
    let window = desktop.open(ui)?;
    if let Some(mut ui) = reference.upgrade() {
        let animation_window = window.clone();
        ui.on_update_frame_rate(move |rate| {
            if let Ok(rate) = u16::try_from(rate)
                && let Err(error) = animation_window.set_animation_frame_rate(rate)
            {
                eprintln!("XRack animation frame rate: {error}");
            }
        });
        ui.on_finish_capture(move || {
            if let Err(error) = window.close() {
                eprintln!("XRack frame capture: {error}");
            }
        });
    }
    Ok(())
}

fn profile_options(folder: Option<PathBuf>) -> FrameProfileOptions {
    FrameProfileOptions {
        output: folder.map(|path| path.join("xrack-frame-profile")),
        ..FrameProfileOptions::default()
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: xrack_platform_winit::AndroidApp) {
    let options = profile_options(
        app.external_data_path()
            .or_else(|| app.internal_data_path()),
    );
    if let Err(error) = xrack_platform_winit::run_android_with_frame_profile(app, options, start) {
        eprintln!("XRack application failed: {error}");
    }
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub extern "C" fn xrack_ios_main() -> i32 {
    let documents = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Documents"));
    match xrack_platform_winit::run_desktop_with_frame_profile(profile_options(documents), start) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("XRack application failed: {error}");
            1
        }
    }
}
