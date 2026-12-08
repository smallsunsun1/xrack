fn main() -> Result<(), String> {
    xrack_platform_winit::run(maintenance_run_ui::MaintenanceRun::new())
}
