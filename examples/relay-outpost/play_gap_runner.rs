fn main() -> Result<(), String> {
    xrack_platform_winit::run(gap_runner_ui::GapRunner::new())
}
