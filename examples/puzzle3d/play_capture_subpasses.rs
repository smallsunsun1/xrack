fn main() -> Result<(), String> {
    if std::env::args_os().any(|arg| arg == "--materials") {
        xrack_platform_winit::run(capture_subpasses_ui::CaptureMaterialModes::new())
    } else {
        xrack_platform_winit::run(capture_subpasses_ui::CaptureSubpassesDemo::new())
    }
}
