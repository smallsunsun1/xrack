fn main() -> Result<(), String> {
    xrack_platform_winit::run(pulse_rover_ui::PulseRover::new())
}
