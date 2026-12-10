fn main() -> Result<(), String> {
    xrack_platform_winit::run(command_relay_ui::CommandRelay::new())
}
