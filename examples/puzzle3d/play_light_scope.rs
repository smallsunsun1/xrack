fn main() -> Result<(), String> {
    if std::env::args().any(|arg| arg == "--ambient") {
        return xrack_platform_winit::run(light_ambient_ui::LightAmbientDemo::new());
    }
    xrack_platform_winit::run(light_scope_ui::LightScopeDemo::new())
}
