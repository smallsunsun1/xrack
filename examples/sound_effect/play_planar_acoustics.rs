fn main() -> Result<(), String> {
    xrack_platform_winit::run(planar_acoustics_ui::PlanarAcoustics::new())
}
