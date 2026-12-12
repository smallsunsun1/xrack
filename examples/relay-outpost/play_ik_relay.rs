fn main() -> Result<(), String> {
    xrack_platform_winit::run(ik_relay_ui::IKRelay::new())
}
