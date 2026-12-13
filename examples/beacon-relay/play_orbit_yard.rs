use orbit_yard_ui::OrbitYard;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(OrbitYard::new())
}
