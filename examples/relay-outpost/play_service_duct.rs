fn main() -> Result<(), String> {
    xrack_platform_winit::run(service_duct_ui::ServiceDuct::new())
}
