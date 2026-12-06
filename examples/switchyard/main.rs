fn main() -> Result<(), String> {
    xrack_platform_winit::run(switchyard_ui::Switchyard::new())
}
