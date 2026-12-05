fn main() -> Result<(), String> {
    if std::env::args().any(|argument| argument == "--diffuse-transmission") {
        return xrack_platform_winit::run(diffuse_transmission_ui::DiffuseTransmissionDemo::new());
    }
    xrack_platform_winit::run(material_sheen_ui::MaterialSheenDemo::new())
}
