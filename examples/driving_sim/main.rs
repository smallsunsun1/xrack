fn main() -> Result<(), String> {
    xrack_platform_winit::run(driving_sim_ui::DrivingSimulator::new())
}
