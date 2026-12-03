fn main() -> Result<(), String> {
    xrack_platform_winit::run(rotation_drag_ui::RotationDragDemo::new())
}
