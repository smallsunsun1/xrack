fn main() -> Result<(), String> {
    xrack_platform_winit::run(signal_vault_ui::SignalVault::new())
}
