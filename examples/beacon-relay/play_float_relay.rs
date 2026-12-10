fn main() -> Result<(), String> {
    xrack_platform_winit::run(float_relay_ui::FloatRelay::new())
}
