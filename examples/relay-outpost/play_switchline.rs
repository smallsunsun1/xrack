fn main() -> Result<(), String> {
    xrack_platform_winit::run(switchline_ui::Switchline::new())
}
