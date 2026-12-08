fn main() -> Result<(), String> {
    xrack_platform_winit::run(wall_relay_ui::WallRelay::new())
}
