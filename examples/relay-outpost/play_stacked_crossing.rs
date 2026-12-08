fn main() -> Result<(), String> {
    xrack_platform_winit::run(stacked_crossing_ui::StackedCrossing::new())
}
