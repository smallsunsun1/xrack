fn main() -> Result<(), String> {
    xrack_platform_winit::run(measure_scene_ui::SceneMeasureDemo::new())
}
