fn main() -> Result<(), String> {
    xrack_platform_winit::run(planar_reflections_ui::PlanarReflectionDemo::new())
}
