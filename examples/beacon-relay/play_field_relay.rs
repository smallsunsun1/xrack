fn main() -> Result<(), String> {
    xrack_platform_winit::run(field_relay_ui::FieldRelay::new())
}
