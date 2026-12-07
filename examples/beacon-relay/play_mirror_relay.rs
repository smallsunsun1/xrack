fn main() -> Result<(), String> {
    xrack_platform_winit::run(mirror_relay_ui::MirrorRelay::new())
}
