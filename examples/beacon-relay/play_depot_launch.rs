use depot_launch_ui::DepotLaunch;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(DepotLaunch::new())
}
