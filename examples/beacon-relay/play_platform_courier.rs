fn main() -> Result<(), String> {
    xrack_platform_winit::run(platform_courier_ui::PlatformCourier::new())
}
