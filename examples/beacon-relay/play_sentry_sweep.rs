fn main() -> Result<(), String> {
    xrack_platform_winit::run(sentry_sweep_ui::SentrySweep::new())
}
