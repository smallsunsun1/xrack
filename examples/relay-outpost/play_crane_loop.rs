fn main() -> Result<(), String> {
    xrack_platform_winit::run(crane_loop_ui::CraneLoop::new())
}
