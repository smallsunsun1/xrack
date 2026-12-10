fn main() -> Result<(), String> {
    xrack_platform_winit::run(phase_relay_ui::PhaseRelay::new())
}
