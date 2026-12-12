fn main() -> Result<(), String> {
    xrack_platform_winit::run(biped_gait_relay_ui::BipedGaitRelay::new())
}
