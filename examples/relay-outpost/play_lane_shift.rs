fn main() -> Result<(), String> {
    xrack_platform_winit::run(lane_shift_ui::LaneShift::new())
}
