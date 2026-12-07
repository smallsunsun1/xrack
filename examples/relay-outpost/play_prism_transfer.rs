fn main() -> Result<(), String> {
    xrack_platform_winit::run(prism_transfer_ui::PrismTransfer::new())
}
