fn main() -> Result<(), String> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--objects")
    {
        xrack_platform_winit::run(imported_platformer_objects_ui::ImportedPlatformStage::new())
    } else {
        xrack_platform_winit::run(imported_platformer_ui::ImportedPlatformStage::new())
    }
}
