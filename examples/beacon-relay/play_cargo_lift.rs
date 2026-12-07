fn main() -> Result<(), String> {
    xrack_platform_winit::run(cargo_lift_ui::CargoLift::new())
}
