fn main() -> Result<(), String> {
    xrack_platform_winit::run(chain_drill_ui::ChainDrill::new())
}
