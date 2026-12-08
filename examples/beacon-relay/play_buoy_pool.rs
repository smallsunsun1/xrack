use buoy_pool_ui::BuoyPool;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(BuoyPool::new())
}
