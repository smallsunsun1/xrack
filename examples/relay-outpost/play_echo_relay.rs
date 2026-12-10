fn main() -> Result<(), String> {
    xrack_platform_winit::run(echo_relay_ui::EchoRelay::new())
}
