fn main() -> Result<(), String> {
    if std::env::args_os().skip(1).any(|arg| arg == "--textures") {
        xrack_platform_winit::run(resource_preload_ui::TexturePreloadDemo::new())
    } else {
        xrack_platform_winit::run(resource_preload_ui::ResourcePreloadDemo::new())
    }
}
