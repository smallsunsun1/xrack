fn main() -> Result<(), String> {
    xrack_platform_winit::run(outpost_ui::RelayOutpost::new())
}
