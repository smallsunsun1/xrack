fn main() -> Result<(), String> {
    if std::env::args().any(|argument| argument == "--spatial") {
        xrack_platform_winit::run(spatial_model_blend_ui::SpatialModelBlendDemo::new())
    } else {
        xrack_platform_winit::run(model_blend_ui::ModelBlendDemo::new())
    }
}
