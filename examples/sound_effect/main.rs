fn main() -> Result<(), String> {
    if std::env::args().any(|argument| argument == "--spatial") {
        xrack_platform_winit::run(sound_ui::SpatialSoundDemo::new())
    } else {
        xrack_platform_winit::run(sound_ui::SoundDemo::new())
    }
}
