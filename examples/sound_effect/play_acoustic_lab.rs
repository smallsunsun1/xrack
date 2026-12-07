fn main() -> Result<(), String> {
    xrack_platform_winit::run(acoustic_lab_ui::AcousticLab::new())
}
