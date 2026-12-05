fn main() -> Result<(), String> {
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--compression")
    {
        return xrack_platform_winit::run(ktx_compression_ui::KtxCompressionDemo::new());
    }
    if std::env::args_os().skip(1).any(|arg| arg == "--texture-2d") {
        return xrack_platform_winit::run(ktx_orientation_ui::KtxOrientationDemo::new());
    }
    xrack_platform_winit::run(cube_environment_ui::CubeEnvironmentDemo::new())
}
