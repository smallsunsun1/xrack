fn main() -> Result<(), String> {
    xrack_platform_winit::run(wall_chamber_ui::WallChamber::new())
}
