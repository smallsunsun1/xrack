fn main() -> Result<(), String> {
    xrack_platform_winit::run(jump_relay_ui::JumpRelay::new())
}
