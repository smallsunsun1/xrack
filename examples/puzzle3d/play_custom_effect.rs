fn main() -> Result<(), String> {
    if std::env::args().any(|argument| argument == "--effect-clock") {
        return xrack_platform_winit::run(effect_clock_ui::EffectClockDemo::new());
    }
    if std::env::args().any(|argument| argument == "--effect-uniforms") {
        return xrack_platform_winit::run(effect_uniforms_ui::EffectUniformDemo::new());
    }
    if std::env::args().any(|argument| argument == "--effect-vertex") {
        return xrack_platform_winit::run(effect_vertex_ui::EffectVertexDemo::new());
    }
    xrack_platform_winit::run(custom_effect_ui::CustomEffectDemo::new())
}
