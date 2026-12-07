fn main() -> Result<(), String> {
    xrack_platform_winit::run(cross_dock_ui::CrossDock::new())
}
