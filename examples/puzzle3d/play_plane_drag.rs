fn main() -> Result<(), String> {
    xrack_platform_winit::run(plane_drag_ui::PlaneDragDemo::new())
}
