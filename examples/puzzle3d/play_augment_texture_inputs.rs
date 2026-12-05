fn main() -> Result<(), String> {
    if std::env::args_os().any(|arg| arg == "--subpasses") {
        xrack_platform_winit::run(augment_texture_inputs_ui::CaptureSubpassAugmentDemo::new())
    } else {
        xrack_platform_winit::run(augment_texture_inputs_ui::AugmentTextureInputsDemo::new())
    }
}
