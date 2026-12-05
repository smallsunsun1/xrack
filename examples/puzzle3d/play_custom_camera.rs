fn main() -> Result<(), String> {
    if std::env::args().any(|arg| arg == "--effect-camera") {
        return xrack_platform_winit::run(effect_camera_ui::EffectCameraDemo::new());
    }
    xrack_platform_winit::run(custom_camera_ui::CustomCameraDemo::new())
}
