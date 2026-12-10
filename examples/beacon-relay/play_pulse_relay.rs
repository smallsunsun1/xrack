fn main() -> Result<(), String> {
    xrack_platform_winit::run(pulse_relay_ui::PulseRelay::new())
}
