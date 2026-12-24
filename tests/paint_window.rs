//! Self-closing native scroll probe. Run with XRACK_FRAME_PROFILE_DIR.
use xrack_platform_winit::{FrameProfileOptions, PresentationProfile, run_with_frame_profile};

fn main() -> Result<(), String> {
    let mut window = window_damage_ui::PaintScrollWindow::new();
    let mut args = std::env::args().skip(1);
    if args.any(|arg| arg == "--soak-seconds") {
        let seconds = args
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|seconds| *seconds > 0)
            .ok_or("expected a positive duration after --soak-seconds")?;
        if std::env::args().any(|s| s == "--input") {
            return Err("--soak-seconds is incompatible with --input".into());
        }
        window.set_soak_seconds(f64::from(seconds));
    }
    #[cfg(target_os = "macos")]
    if std::env::args().any(|s| s == "--input") {
        unsafe extern "C" {
            fn startLocalClicks();
        }
        window.set_input_probe(true);
        // SAFETY: schedules main-queue events only in this standalone test app.
        unsafe { startLocalClicks() };
    }
    window.set_resize_probe(std::env::args().any(|s| s == "--resize"));
    let presentation = if std::env::args().any(|s| s == "--surface") {
        PresentationProfile::Disabled
    } else {
        PresentationProfile::Presented
    };
    run_with_frame_profile(
        window,
        FrameProfileOptions {
            presentation,
            ..Default::default()
        },
    )
}
