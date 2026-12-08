fn main() -> Result<(), String> {
    xrack_platform_winit::run(loadout_relay_ui::LoadoutRelay::new())
}
