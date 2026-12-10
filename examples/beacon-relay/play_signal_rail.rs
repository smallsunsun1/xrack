fn main() -> Result<(), String> {
    xrack_platform_winit::run(signal_rail_ui::SignalRail::new())
}
