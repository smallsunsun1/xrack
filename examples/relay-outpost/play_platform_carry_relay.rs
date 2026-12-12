fn main() -> Result<(), String> {
    xrack_platform_winit::run(platform_carry_relay_ui::PlatformCarryRelay::new())
}
