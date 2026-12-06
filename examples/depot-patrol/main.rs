fn main() -> Result<(), String> {
    xrack_platform_winit::run(patrol_ui::DepotPatrol::new())
}
