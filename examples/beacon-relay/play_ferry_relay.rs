fn main() -> Result<(), String> {
    xrack_platform_winit::run(ferry_relay_ui::FerryRelay::new())
}
