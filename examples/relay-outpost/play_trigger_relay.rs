fn main() -> Result<(), String> {
    xrack_platform_winit::run(trigger_relay_ui::TriggerRelay::new())
}
