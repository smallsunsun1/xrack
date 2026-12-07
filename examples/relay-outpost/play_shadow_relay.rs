fn main() -> Result<(), String> {
    xrack_platform_winit::run(shadow_relay_ui::ShadowRelay::new())
}
