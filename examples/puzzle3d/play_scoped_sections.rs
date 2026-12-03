fn main() -> Result<(), String> {
    xrack_platform_winit::run(scoped_sections_ui::ScopedSectionDemo::new())
}
