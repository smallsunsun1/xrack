fn main() -> Result<(), String> {
    xrack_platform_winit::run(relay_watch_ui::RelayWatch::new())
}
