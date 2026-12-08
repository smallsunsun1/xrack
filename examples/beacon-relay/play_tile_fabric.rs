use tile_fabric_ui::TileFabric;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(TileFabric::new())
}
