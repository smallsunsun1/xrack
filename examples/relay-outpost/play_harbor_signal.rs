fn main() -> Result<(), String> {
    xrack_platform_winit::run(harbor_signal_ui::HarborSignal::new())
}
