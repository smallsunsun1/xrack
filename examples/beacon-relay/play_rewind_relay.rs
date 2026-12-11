fn main() -> Result<(), String> {
    xrack_platform_winit::run(rewind_relay_ui::RewindRelay::new())
}
