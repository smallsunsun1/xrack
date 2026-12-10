fn main() -> Result<(), String> {
    xrack_platform_winit::run(cover_relay_ui::CoverRelay::new())
}
