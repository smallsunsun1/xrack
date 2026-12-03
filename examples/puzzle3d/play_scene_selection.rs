fn main() -> Result<(), String> {
    xrack_platform_winit::run(scene_selection_ui::SceneSelectionDemo::new())
}
