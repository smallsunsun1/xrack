use pose_echo_ui::PoseEcho;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(PoseEcho::new())
}
