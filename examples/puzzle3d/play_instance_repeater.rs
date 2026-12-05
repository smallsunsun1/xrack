fn main() -> Result<(), String> {
    if std::env::args().any(|argument| argument == "--model") {
        return xrack_platform_winit::run(instance_model_ui::InstanceModelDemo::new());
    }
    xrack_platform_winit::run(instance_repeater_ui::InstanceRepeaterDemo::new())
}
