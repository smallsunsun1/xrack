fn main() -> Result<(), String> {
    xrack_platform_winit::run(tempo_relay_ui::TempoRelay::new())
}
