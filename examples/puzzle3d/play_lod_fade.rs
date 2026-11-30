fn main() -> Result<(), String> {
    if std::env::args_os().skip(1).any(|arg| arg == "--distance") {
        xrack_platform_winit::run(lod_fade_ui::DistanceLodDemo::new())
    } else {
        xrack_platform_winit::run(lod_fade_ui::LodFadeDemo::new())
    }
}
