fn main() -> Result<(), String> {
    xrack_platform_winit::run(signal_works_ui::SignalWorks::new())
}
