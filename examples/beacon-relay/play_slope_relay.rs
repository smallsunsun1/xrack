fn main() -> Result<(), String> {
    xrack_platform_winit::run(slope_relay_ui::SlopeRelay::new())
}
