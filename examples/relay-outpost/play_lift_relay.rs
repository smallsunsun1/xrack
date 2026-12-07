fn main() -> Result<(), String> {
    xrack_platform_winit::run(lift_relay_ui::LiftRelay::new())
}
