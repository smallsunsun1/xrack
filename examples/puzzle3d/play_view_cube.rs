fn main() -> Result<(), String> {
    xrack_platform_winit::run(view_cube_ui::ViewCubeDemo::new())
}
