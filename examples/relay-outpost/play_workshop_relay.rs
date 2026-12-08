fn main() -> Result<(), String> {
    xrack_platform_winit::run(workshop_relay_ui::WorkshopRelay::new())
}
