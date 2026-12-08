use fade_relay_ui::FadeRelay;

fn main() -> Result<(), String> {
    xrack_platform_winit::run(FadeRelay::new())
}
