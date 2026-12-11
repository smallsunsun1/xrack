fn main() -> Result<(), String> {
    xrack_platform_winit::run(sensor_patrol_ui::SensorPatrol::new())
}
