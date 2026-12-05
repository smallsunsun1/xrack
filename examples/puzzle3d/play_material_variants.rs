fn main() -> Result<(), String> {
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--material-properties")
    {
        return xrack_platform_winit::run(
            optical_material_transfer_ui::MaterialPropertiesEditor::new(),
        );
    }
    if std::env::args_os().skip(1).any(|arg| arg == "--map-editor") {
        return xrack_platform_winit::run(material_map_reuse_ui::MaterialMapEditor::new());
    }
    if std::env::args_os().skip(1).any(|arg| arg == "--uv-slots") {
        return xrack_platform_winit::run(stable_uv_slots_ui::StableUvSlots::new());
    }
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--cross-model-optics")
    {
        return xrack_platform_winit::run(
            optical_material_transfer_ui::CrossModelOpticalTransfer::new(),
        );
    }
    if std::env::args_os().skip(1).any(|arg| arg == "--optics") {
        return xrack_platform_winit::run(
            optical_material_transfer_ui::OpticalMaterialTransfer::new(),
        );
    }
    if std::env::args_os().skip(1).any(|arg| arg == "--maps") {
        return xrack_platform_winit::run(material_map_reuse_ui::MaterialMapReuse::new());
    }
    if std::env::args_os().skip(1).any(|arg| arg == "--inspector") {
        return xrack_platform_winit::run(material_inspector_ui::MaterialInspector::new());
    }
    xrack_platform_winit::run(material_variants_ui::MaterialVariantsDemo::new())
}
