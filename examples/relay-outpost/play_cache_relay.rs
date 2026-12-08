fn main() -> Result<(), String> {
    xrack_platform_winit::run(cache_relay_ui::CacheRelay::new())
}
