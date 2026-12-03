fn main() -> Result<(), String> {
    xrack_platform_winit::run(decals_ui::DecalDemo::new())
}
