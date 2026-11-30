fn main() -> Result<(), String> {
    xrack_platform_winit::run(probe_background_ui::ProbeBackgroundDemo::new())
}
