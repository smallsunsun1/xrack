fn main() -> Result<(), String> {
    if std::env::args_os().skip(1).any(|arg| arg == "--profiles") {
        return xrack_platform_winit::run(surface_profiles_ui::OpticalStudy::new());
    }
    let mut app = material_layers_ui::SurfaceLab::new();
    app.set_traced(
        std::env::var("XRACK_RT_MODE").as_deref() == Ok("path")
            && !matches!(
                std::env::var("XRACK_RAY_TRACING").as_deref(),
                Ok("off" | "0")
            ),
    );
    xrack_platform_winit::run(app)
}
