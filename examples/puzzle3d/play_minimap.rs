fn main() -> Result<(), String> {
    xrack_platform_winit::run(minimap_ui::MinimapDemo::new())
}
