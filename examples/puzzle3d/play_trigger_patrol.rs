fn main() -> Result<(), String> {
    xrack_platform_winit::run(trigger_patrol_ui::TriggerPatrol::new())
}
