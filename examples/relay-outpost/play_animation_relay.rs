fn main() -> Result<(), String> {
    if std::env::args().any(|argument| argument == "--root-motion") {
        xrack_platform_winit::run(animation_relay_ui::RootMotionRelay::new())
    } else if std::env::args().any(|argument| argument == "--blend-space") {
        xrack_platform_winit::run(animation_relay_ui::BlendSpaceRelay::new())
    } else {
        xrack_platform_winit::run(animation_relay_ui::AnimationRelay::new())
    }
}
