fn main() -> Result<(), String> {
    xrack_platform_winit::run(sentry_relay_ui::SentryRelay::new())
}
