fn main() -> Result<(), String> {
    xrack_platform_winit::run(airlock_relay_ui::AirlockRelay::new())
}
