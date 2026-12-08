fn main() -> Result<(), String> {
    xrack_platform_winit::run(relay_ladder_ui::RelayLadder::new())
}
