fn main() -> Result<(), String> {
    xrack_platform_winit::run(audio_console_ui::AudioConsole::new())
}
