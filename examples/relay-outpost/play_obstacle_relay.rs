fn main() -> Result<(), String> {
    xrack_platform_winit::run(obstacle_relay_ui::ObstacleRelay::new())
}
