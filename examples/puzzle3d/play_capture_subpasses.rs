fn main() -> Result<(), String> {
    xrack_platform_winit::run(capture_subpasses_ui::CaptureSubpassesDemo::new())
}
