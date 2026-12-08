use cargo_grip_ui::CargoGrip;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(CargoGrip::new())
}
