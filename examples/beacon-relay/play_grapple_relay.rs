fn main() -> Result<(), String> {
    xrack_platform_winit::run(grapple_relay_ui::GrappleRelay::new())
}
