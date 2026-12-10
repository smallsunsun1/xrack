fn main() -> Result<(), String> {
    xrack_platform_winit::run(traverse_relay_ui::TraverseRelay::new())
}
