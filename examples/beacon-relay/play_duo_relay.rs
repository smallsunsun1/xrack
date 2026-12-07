fn main() -> Result<(), String> {
    xrack_platform_winit::run(duo_relay_ui::DuoRelay::new())
}
